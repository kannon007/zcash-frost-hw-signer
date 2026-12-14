//! Behavioral simulator for the Tropic Square `TROPIC01` Secure Element (`#![no_std] + alloc`).
//!
//! Models the real hardware security boundaries enforced by TROPIC01 over SPI:
//! - Encrypted `Noise_XX`-style bus session (`X25519` static+ephemeral DH + `HKDF-SHA256` +
//!   `ChaCha20Poly1305` per-frame authenticated encryption with incrementing frame nonces).
//! - Hardware PIN retry counter (default max 5 attempts) with irreversible auto-wipe of the
//!   256-bit Share KEK and all NVM key slots on exhaustion.
//! - Hardware monotonic nonce-epoch counter preventing MCU flash-rollback FROST nonce reuse.
//! - ~237 KiB user R-Memory NVM slots.
//! - Real Ed25519 hardware attestation over `(SeKind, device_pubkey, challenge, epoch, firmware_digest)`.

use alloc::{collections::BTreeMap, vec::Vec};

use blake2b_simd::Params as Blake2bParams;
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Key, Nonce,
};
use ed25519_dalek::{Signer as Ed25519Signer, SigningKey as Ed25519SigningKey};
use hkdf::Hkdf;
use rand_chacha::ChaCha20Rng;
use rand_core::{RngCore, SeedableRng};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret as X25519StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use frost_signer_core::se::{
    validate_pin_format, ChannelProtocol, SeAttestation, SeCapabilities, SeKind, SeSessionInfo,
    SeTransport, ShareKek,
};
use frost_signer_core::SeError;

/// Default TROPIC01 PIN retry threshold before permanent vault wipe.
pub const TROPIC01_DEFAULT_MAX_PIN_ATTEMPTS: u8 = 5;
/// TROPIC01 R-Memory user NVM capacity (~237 KiB).
pub const TROPIC01_NVM_BYTES: u32 = 237 * 1024;
/// Maximum single NVM slot size (bounded to keep MCU SRAM & SPI transfers predictable).
pub const TROPIC01_MAX_SLOT_BYTES: usize = 16 * 1024;

const PIN_HASH_PERSONAL: &[u8; 16] = b"Tropic01PinHash1";
const KEK_DERIVE_PERSONAL: &[u8; 16] = b"Tropic01KekDerV1";
const NOISE_INFO_TX: &[u8] = b"TROPIC01-NOISE-XX-HOST-TO-SE-V1";
const NOISE_INFO_RX: &[u8] = b"TROPIC01-NOISE-XX-SE-TO-HOST-V1";
const NOISE_INFO_ID: &[u8] = b"TROPIC01-NOISE-XX-SESSION-ID-V1";

#[derive(Zeroize, ZeroizeOnDrop)]
struct NoiseChannelSession {
    tx_key: [u8; 32],
    rx_key: [u8; 32],
    session_id: [u8; 32],
    tx_counter: u64,
    rx_counter: u64,
}

impl NoiseChannelSession {
    fn make_nonce(direction: u8, counter: u64) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[0] = direction;
        nonce[4..12].copy_from_slice(&counter.to_le_bytes());
        nonce
    }

    /// Simulates a full authenticated host->SE encrypted SPI frame round-trip.
    fn protect_and_verify_host_cmd(&mut self, aad: &[u8], payload: &[u8]) -> Result<Zeroizing<Vec<u8>>, SeError> {
        let nonce_bytes = Self::make_nonce(0x01, self.tx_counter);
        self.tx_counter = self
            .tx_counter
            .checked_add(1)
            .ok_or(SeError::ChannelAuthFailed)?;

        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.tx_key));
        let wire_ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload { msg: payload, aad },
            )
            .map_err(|_| SeError::ChannelAuthFailed)?;

        // SE side decrypts and authenticates the SPI frame before executing.
        let plaintext = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload { msg: &wire_ct, aad },
            )
            .map_err(|_| SeError::ChannelAuthFailed)?;
        Ok(Zeroizing::new(plaintext))
    }

    /// Simulates a full authenticated SE->host encrypted SPI response frame.
    fn protect_and_verify_se_resp(&mut self, aad: &[u8], payload: &[u8]) -> Result<Zeroizing<Vec<u8>>, SeError> {
        let nonce_bytes = Self::make_nonce(0x02, self.rx_counter);
        self.rx_counter = self
            .rx_counter
            .checked_add(1)
            .ok_or(SeError::ChannelAuthFailed)?;

        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.rx_key));
        let wire_ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload { msg: payload, aad },
            )
            .map_err(|_| SeError::ChannelAuthFailed)?;

        let plaintext = cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload { msg: &wire_ct, aad },
            )
            .map_err(|_| SeError::ChannelAuthFailed)?;
        Ok(Zeroizing::new(plaintext))
    }
}

/// Behavioral simulator of Tropic Square `TROPIC01` Secure Element.
pub struct Tropic01Simulator {
    se_static_x25519: X25519StaticSecret,
    attest_signing_key: Ed25519SigningKey,
    firmware_digest: [u8; 32],
    internal_rng: ChaCha20Rng,

    max_pin_attempts: u8,
    pin_retries_remaining: u8,
    pin_salt: [u8; 16],
    pin_hash: [u8; 32],
    master_kek: [u8; 32],
    provisioned: bool,
    vault_wiped: bool,

    monotonic_epoch: u64,
    nvm_slots: BTreeMap<u16, Vec<u8>>,
    session: Option<NoiseChannelSession>,
    bus_frames_encrypted: u64,
}

impl Drop for Tropic01Simulator {
    fn drop(&mut self) {
        self.master_kek.zeroize();
        self.pin_hash.zeroize();
        self.pin_salt.zeroize();
        for (_, buf) in self.nvm_slots.iter_mut() {
            buf.zeroize();
        }
        self.nvm_slots.clear();
        self.session = None;
    }
}

impl Tropic01Simulator {
    /// Creates a fresh unprovisioned TROPIC01 simulator from deterministic chip provisioning seed.
    pub fn new(chip_seed: [u8; 32]) -> Self {
        Self::new_with_config(chip_seed, TROPIC01_DEFAULT_MAX_PIN_ATTEMPTS, [0xA5; 32])
    }

    /// Creates a TROPIC01 simulator with custom PIN retry limit and firmware digest.
    pub fn new_with_config(
        chip_seed: [u8; 32],
        max_pin_attempts: u8,
        firmware_digest: [u8; 32],
    ) -> Self {
        let mut rng = ChaCha20Rng::from_seed(chip_seed);
        let mut x_bytes = [0u8; 32];
        rng.fill_bytes(&mut x_bytes);
        let se_static_x25519 = X25519StaticSecret::from(x_bytes);
        x_bytes.zeroize();

        let mut ed_bytes = [0u8; 32];
        rng.fill_bytes(&mut ed_bytes);
        let attest_signing_key = Ed25519SigningKey::from_bytes(&ed_bytes);
        ed_bytes.zeroize();

        let max_attempts = max_pin_attempts.max(1);

        Self {
            se_static_x25519,
            attest_signing_key,
            firmware_digest,
            internal_rng: rng,
            max_pin_attempts: max_attempts,
            pin_retries_remaining: max_attempts,
            pin_salt: [0u8; 16],
            pin_hash: [0u8; 32],
            master_kek: [0u8; 32],
            provisioned: false,
            vault_wiped: false,
            monotonic_epoch: 0,
            nvm_slots: BTreeMap::new(),
            session: None,
            bus_frames_encrypted: 0,
        }
    }

    /// Returns `true` if the vault has been wiped due to PIN exhaustion or tamper.
    pub fn is_wiped(&self) -> bool {
        self.vault_wiped
    }

    /// White-box verification hook confirming internal KEK memory is all zero after wipe.
    pub fn is_kek_zeroized(&self) -> bool {
        self.master_kek.iter().all(|&b| b == 0)
    }

    /// Returns the number of populated NVM slots.
    pub fn nvm_slot_count(&self) -> usize {
        self.nvm_slots.len()
    }

    /// Returns remaining PIN retry attempts before auto-wipe.
    pub fn pin_retries_remaining(&self) -> u8 {
        self.pin_retries_remaining
    }

    /// Returns total number of ChaCha20Poly1305 encrypted bus frames processed.
    pub fn bus_frames_encrypted(&self) -> u64 {
        self.bus_frames_encrypted
    }

    /// Returns the SE's Ed25519 public attestation verifying key bytes.
    pub fn device_pubkey(&self) -> [u8; 32] {
        self.attest_signing_key.verifying_key().to_bytes()
    }

    fn hash_pin(salt: &[u8; 16], pin: &[u8]) -> [u8; 32] {
        let hash = Blake2bParams::new()
            .hash_length(32)
            .personal(PIN_HASH_PERSONAL)
            .to_state()
            .update(salt)
            .update(pin)
            .finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(hash.as_bytes());
        out
    }

    fn wipe_internal(&mut self) {
        self.master_kek.zeroize();
        self.pin_hash.zeroize();
        self.pin_salt.zeroize();
        for (_, buf) in self.nvm_slots.iter_mut() {
            buf.zeroize();
        }
        self.nvm_slots.clear();
        self.pin_retries_remaining = 0;
        self.provisioned = false;
        self.vault_wiped = true;
        self.session = None;
    }

    fn ensure_channel_and_active(&self) -> Result<(), SeError> {
        if self.vault_wiped {
            return Err(SeError::VaultWiped);
        }
        if self.session.is_none() {
            return Err(SeError::ChannelNotEstablished);
        }
        Ok(())
    }

    fn total_nvm_used(&self) -> usize {
        self.nvm_slots.values().map(Vec::len).sum()
    }
}

impl SeTransport for Tropic01Simulator {
    fn capabilities(&self) -> SeCapabilities {
        SeCapabilities {
            kind: SeKind::Tropic01,
            max_pin_attempts: self.max_pin_attempts,
            nvm_bytes: TROPIC01_NVM_BYTES,
            has_hardware_monotonic_counter: true,
            encrypted_channel_protocol: ChannelProtocol::NoiseXxX25519ChaCha20Poly1305,
        }
    }

    fn open_secure_channel(
        &mut self,
        host_ephemeral_seed: &[u8; 32],
    ) -> Result<SeSessionInfo, SeError> {
        if self.vault_wiped {
            return Err(SeError::VaultWiped);
        }

        // Noise_XX-aligned X25519 handshake: ee = DH(e_host, e_se), es = DH(e_host, s_se).
        let host_e = X25519StaticSecret::from(*host_ephemeral_seed);
        let mut se_e_bytes = Zeroizing::new([0u8; 32]);
        self.internal_rng.fill_bytes(&mut *se_e_bytes);
        let se_e = X25519StaticSecret::from(*se_e_bytes);

        let se_e_pub = X25519PublicKey::from(&se_e);
        let se_s_pub = X25519PublicKey::from(&self.se_static_x25519);

        let dh_ee = host_e.diffie_hellman(&se_e_pub);
        let dh_es = host_e.diffie_hellman(&se_s_pub);
        if !dh_ee.was_contributory() || !dh_es.was_contributory() {
            return Err(SeError::ChannelAuthFailed);
        }

        let mut ikm = Zeroizing::new([0u8; 64]);
        ikm[..32].copy_from_slice(dh_ee.as_bytes());
        ikm[32..].copy_from_slice(dh_es.as_bytes());

        let hkdf = Hkdf::<Sha256>::new(Some(se_s_pub.as_bytes()), &*ikm);
        let mut tx_key = [0u8; 32];
        let mut rx_key = [0u8; 32];
        let mut session_id = [0u8; 32];
        hkdf.expand(NOISE_INFO_TX, &mut tx_key)
            .map_err(|_| SeError::ChannelAuthFailed)?;
        hkdf.expand(NOISE_INFO_RX, &mut rx_key)
            .map_err(|_| SeError::ChannelAuthFailed)?;
        hkdf.expand(NOISE_INFO_ID, &mut session_id)
            .map_err(|_| SeError::ChannelAuthFailed)?;

        self.session = Some(NoiseChannelSession {
            tx_key,
            rx_key,
            session_id,
            tx_counter: 0,
            rx_counter: 0,
        });

        Ok(SeSessionInfo {
            kind: SeKind::Tropic01,
            session_id,
            device_pubkey: self.device_pubkey(),
            monotonic_epoch: self.monotonic_epoch,
            pin_retries_remaining: self.pin_retries_remaining,
            vault_wiped: self.vault_wiped,
        })
    }

    fn is_channel_open(&self) -> bool {
        self.session.is_some()
    }

    fn close_secure_channel(&mut self) {
        self.session = None;
    }

    fn provision_vault(
        &mut self,
        initial_pin: &[u8],
        master_entropy: &[u8; 32],
    ) -> Result<(), SeError> {
        self.ensure_channel_and_active()?;
        if self.provisioned {
            return Err(SeError::ChannelAuthFailed);
        }
        validate_pin_format(initial_pin)?;

        let session = self.session.as_mut().ok_or(SeError::ChannelNotEstablished)?;
        let pin_in = session.protect_and_verify_host_cmd(b"TROPIC01_PROVISION_PIN", initial_pin)?;
        self.bus_frames_encrypted += 1;

        self.internal_rng.fill_bytes(&mut self.pin_salt);
        self.pin_hash = Self::hash_pin(&self.pin_salt, &pin_in);

        let mut se_internal_entropy = Zeroizing::new([0u8; 32]);
        self.internal_rng.fill_bytes(&mut *se_internal_entropy);
        let kek_hash = Blake2bParams::new()
            .hash_length(32)
            .personal(KEK_DERIVE_PERSONAL)
            .to_state()
            .update(master_entropy)
            .update(&*se_internal_entropy)
            .update(&self.device_pubkey())
            .finalize();
        self.master_kek.copy_from_slice(kek_hash.as_bytes());
        self.pin_retries_remaining = self.max_pin_attempts;
        self.provisioned = true;
        Ok(())
    }

    fn unlock_and_derive_kek(&mut self, pin: &[u8]) -> Result<ShareKek, SeError> {
        self.ensure_channel_and_active()?;
        if !self.provisioned {
            return Err(SeError::VaultNotProvisioned);
        }
        validate_pin_format(pin)?;

        let session = self.session.as_mut().ok_or(SeError::ChannelNotEstablished)?;
        let pin_in = session.protect_and_verify_host_cmd(b"TROPIC01_UNLOCK_PIN", pin)?;
        self.bus_frames_encrypted += 1;

        let candidate_hash = Self::hash_pin(&self.pin_salt, &pin_in);
        if bool::from(candidate_hash.ct_eq(&self.pin_hash)) {
            self.pin_retries_remaining = self.max_pin_attempts;
            let kek_resp = session.protect_and_verify_se_resp(b"TROPIC01_KEK", &self.master_kek)?;
            self.bus_frames_encrypted += 1;
            let mut kek_bytes = [0u8; 32];
            kek_bytes.copy_from_slice(&kek_resp);
            Ok(ShareKek::new(kek_bytes))
        } else {
            self.pin_retries_remaining = self.pin_retries_remaining.saturating_sub(1);
            if self.pin_retries_remaining == 0 {
                self.wipe_internal();
                Err(SeError::PinLockedOutAndWiped)
            } else {
                Err(SeError::WrongPin {
                    retries_remaining: self.pin_retries_remaining,
                })
            }
        }
    }

    fn current_monotonic_epoch(&self) -> Result<u64, SeError> {
        self.ensure_channel_and_active()?;
        Ok(self.monotonic_epoch)
    }

    fn advance_monotonic_epoch(&mut self, expected_prev_epoch: u64) -> Result<u64, SeError> {
        self.ensure_channel_and_active()?;
        if self.monotonic_epoch != expected_prev_epoch {
            return Err(SeError::RollbackDetected {
                expected_min_epoch: self.monotonic_epoch,
                observed_epoch: expected_prev_epoch,
            });
        }
        let next = self
            .monotonic_epoch
            .checked_add(1)
            .ok_or(SeError::MonotonicCounterExhausted)?;
        self.monotonic_epoch = next;
        Ok(next)
    }

    fn store_nvm_slot(&mut self, slot_id: u16, data: &[u8]) -> Result<(), SeError> {
        self.ensure_channel_and_active()?;
        if data.len() > TROPIC01_MAX_SLOT_BYTES {
            return Err(SeError::SlotOverflow {
                max_len: TROPIC01_MAX_SLOT_BYTES,
                actual_len: data.len(),
            });
        }
        let existing_len = self.nvm_slots.get(&slot_id).map_or(0, Vec::len);
        let projected_total = self
            .total_nvm_used()
            .saturating_sub(existing_len)
            .saturating_add(data.len());
        if projected_total > TROPIC01_NVM_BYTES as usize {
            return Err(SeError::SlotOverflow {
                max_len: TROPIC01_NVM_BYTES as usize,
                actual_len: projected_total,
            });
        }

        let session = self.session.as_mut().ok_or(SeError::ChannelNotEstablished)?;
        let verified_data = session.protect_and_verify_host_cmd(b"TROPIC01_NVM_WRITE", data)?;
        self.bus_frames_encrypted += 1;

        if let Some(mut prev) = self.nvm_slots.insert(slot_id, verified_data.to_vec()) {
            prev.zeroize();
        }
        Ok(())
    }

    fn read_nvm_slot(&self, slot_id: u16) -> Result<Vec<u8>, SeError> {
        self.ensure_channel_and_active()?;
        self.nvm_slots
            .get(&slot_id)
            .cloned()
            .ok_or(SeError::SlotEmpty(slot_id))
    }

    fn erase_nvm_slot(&mut self, slot_id: u16) -> Result<(), SeError> {
        self.ensure_channel_and_active()?;
        if let Some(mut prev) = self.nvm_slots.remove(&slot_id) {
            prev.zeroize();
        }
        Ok(())
    }

    fn attest(&self, challenge: &[u8; 32]) -> Result<SeAttestation, SeError> {
        self.ensure_channel_and_active()?;
        let device_pubkey = self.device_pubkey();
        let digest = SeAttestation::transcript_digest(
            SeKind::Tropic01,
            &device_pubkey,
            challenge,
            self.monotonic_epoch,
            &self.firmware_digest,
        );
        let sig = self.attest_signing_key.sign(&digest);
        Ok(SeAttestation {
            kind: SeKind::Tropic01,
            device_pubkey,
            challenge: *challenge,
            monotonic_epoch: self.monotonic_epoch,
            firmware_digest: self.firmware_digest,
            signature: sig.to_bytes(),
        })
    }

    fn emergency_tamper_wipe(&mut self) -> Result<(), SeError> {
        self.wipe_internal();
        Ok(())
    }
}
