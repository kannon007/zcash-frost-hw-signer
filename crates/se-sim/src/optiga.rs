//! Behavioral simulator for the Infineon `OPTIGA Trust M` (`SLS32AIA010MH`) fallback Secure Element.
//!
//! Models the I2C Shielded Connection (pre-shared platform binding secret + ephemeral X25519 DH +
//! HKDF-SHA256 + ChaCha20Poly1305 authenticated bus frames), 10 KiB NVM data objects, hardware
//! monotonic counter object, PIN retry auto-wipe, and Ed25519 attestation behind [`SeTransport`].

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

/// Default OPTIGA Trust M PIN retry cap before permanent vault wipe.
pub const OPTIGA_DEFAULT_MAX_PIN_ATTEMPTS: u8 = 5;
/// OPTIGA Trust M user NVM object budget (~10 KiB).
pub const OPTIGA_NVM_BYTES: u32 = 10 * 1024;
/// Maximum individual OPTIGA data object size (1.5 KiB matches SLS32AIA010MH arbitrary data object).
pub const OPTIGA_MAX_SLOT_BYTES: usize = 1536;

const OPTIGA_PIN_PERSONAL: &[u8; 16] = b"OptigaTrMPinV001";
const OPTIGA_KEK_PERSONAL: &[u8; 16] = b"OptigaTrMKekV001";
const SHIELDED_I2C_INFO: &[u8] = b"OPTIGA-TRUST-M-SHIELDED-I2C-V1";

#[derive(Zeroize, ZeroizeOnDrop)]
struct ShieldedI2cSession {
    session_key: [u8; 32],
    session_id: [u8; 32],
    frame_counter: u64,
}

impl ShieldedI2cSession {
    fn roundtrip_i2c_frame(&mut self, aad: &[u8], data: &[u8]) -> Result<Zeroizing<Vec<u8>>, SeError> {
        let mut nonce = [0u8; 12];
        nonce[0] = 0xA5;
        nonce[4..12].copy_from_slice(&self.frame_counter.to_le_bytes());
        self.frame_counter = self
            .frame_counter
            .checked_add(1)
            .ok_or(SeError::ChannelAuthFailed)?;

        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.session_key));
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: data, aad })
            .map_err(|_| SeError::ChannelAuthFailed)?;
        let pt = cipher
            .decrypt(Nonce::from_slice(&nonce), Payload { msg: &ct, aad })
            .map_err(|_| SeError::ChannelAuthFailed)?;
        Ok(Zeroizing::new(pt))
    }
}

/// Behavioral simulator of Infineon `OPTIGA Trust M` implementing [`SeTransport`].
pub struct OptigaTrustMSimulator {
    binding_psk: [u8; 32],
    se_x25519: X25519StaticSecret,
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
    nvm_objects: BTreeMap<u16, Vec<u8>>,
    session: Option<ShieldedI2cSession>,
    bus_frames_encrypted: u64,
}

impl Drop for OptigaTrustMSimulator {
    fn drop(&mut self) {
        self.binding_psk.zeroize();
        self.master_kek.zeroize();
        self.pin_hash.zeroize();
        self.pin_salt.zeroize();
        for (_, buf) in self.nvm_objects.iter_mut() {
            buf.zeroize();
        }
        self.nvm_objects.clear();
        self.session = None;
    }
}

impl OptigaTrustMSimulator {
    /// Creates an OPTIGA Trust M simulator with deterministic chip seed and platform binding secret.
    pub fn new(chip_seed: [u8; 32], binding_psk: [u8; 32]) -> Self {
        let mut rng = ChaCha20Rng::from_seed(chip_seed);
        let mut x_bytes = [0u8; 32];
        rng.fill_bytes(&mut x_bytes);
        let se_x25519 = X25519StaticSecret::from(x_bytes);
        x_bytes.zeroize();

        let mut ed_bytes = [0u8; 32];
        rng.fill_bytes(&mut ed_bytes);
        let attest_signing_key = Ed25519SigningKey::from_bytes(&ed_bytes);
        ed_bytes.zeroize();

        Self {
            binding_psk,
            se_x25519,
            attest_signing_key,
            firmware_digest: [0x5A; 32],
            internal_rng: rng,
            max_pin_attempts: OPTIGA_DEFAULT_MAX_PIN_ATTEMPTS,
            pin_retries_remaining: OPTIGA_DEFAULT_MAX_PIN_ATTEMPTS,
            pin_salt: [0u8; 16],
            pin_hash: [0u8; 32],
            master_kek: [0u8; 32],
            provisioned: false,
            vault_wiped: false,
            monotonic_epoch: 0,
            nvm_objects: BTreeMap::new(),
            session: None,
            bus_frames_encrypted: 0,
        }
    }

    pub fn is_wiped(&self) -> bool {
        self.vault_wiped
    }

    pub fn is_kek_zeroized(&self) -> bool {
        self.master_kek.iter().all(|&b| b == 0)
    }

    pub fn pin_retries_remaining(&self) -> u8 {
        self.pin_retries_remaining
    }

    pub fn bus_frames_encrypted(&self) -> u64 {
        self.bus_frames_encrypted
    }

    pub fn device_pubkey(&self) -> [u8; 32] {
        self.attest_signing_key.verifying_key().to_bytes()
    }

    fn hash_pin(salt: &[u8; 16], pin: &[u8]) -> [u8; 32] {
        let hash = Blake2bParams::new()
            .hash_length(32)
            .personal(OPTIGA_PIN_PERSONAL)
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
        for (_, buf) in self.nvm_objects.iter_mut() {
            buf.zeroize();
        }
        self.nvm_objects.clear();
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
        self.nvm_objects.values().map(Vec::len).sum()
    }
}

impl SeTransport for OptigaTrustMSimulator {
    fn capabilities(&self) -> SeCapabilities {
        SeCapabilities {
            kind: SeKind::OptigaTrustM,
            max_pin_attempts: self.max_pin_attempts,
            nvm_bytes: OPTIGA_NVM_BYTES,
            has_hardware_monotonic_counter: true,
            encrypted_channel_protocol: ChannelProtocol::OptigaShieldedI2c,
        }
    }

    fn open_secure_channel(
        &mut self,
        host_ephemeral_seed: &[u8; 32],
    ) -> Result<SeSessionInfo, SeError> {
        if self.vault_wiped {
            return Err(SeError::VaultWiped);
        }

        let host_e = X25519StaticSecret::from(*host_ephemeral_seed);
        let se_pub = X25519PublicKey::from(&self.se_x25519);
        let dh = host_e.diffie_hellman(&se_pub);
        if !dh.was_contributory() {
            return Err(SeError::ChannelAuthFailed);
        }

        let mut ikm = Zeroizing::new([0u8; 64]);
        ikm[..32].copy_from_slice(&self.binding_psk);
        ikm[32..].copy_from_slice(dh.as_bytes());

        let hkdf = Hkdf::<Sha256>::new(Some(se_pub.as_bytes()), &*ikm);
        let mut okm = Zeroizing::new([0u8; 64]);
        hkdf.expand(SHIELDED_I2C_INFO, &mut *okm)
            .map_err(|_| SeError::ChannelAuthFailed)?;

        let mut session_key = [0u8; 32];
        let mut session_id = [0u8; 32];
        session_key.copy_from_slice(&okm[..32]);
        session_id.copy_from_slice(&okm[32..]);

        self.session = Some(ShieldedI2cSession {
            session_key,
            session_id,
            frame_counter: 0,
        });

        Ok(SeSessionInfo {
            kind: SeKind::OptigaTrustM,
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
        let pin_in = session.roundtrip_i2c_frame(b"OPTIGA_PROVISION", initial_pin)?;
        self.bus_frames_encrypted += 1;

        self.internal_rng.fill_bytes(&mut self.pin_salt);
        self.pin_hash = Self::hash_pin(&self.pin_salt, &pin_in);

        let mut chip_rand = Zeroizing::new([0u8; 32]);
        self.internal_rng.fill_bytes(&mut *chip_rand);
        let kek_hash = Blake2bParams::new()
            .hash_length(32)
            .personal(OPTIGA_KEK_PERSONAL)
            .to_state()
            .update(master_entropy)
            .update(&*chip_rand)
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
        let pin_in = session.roundtrip_i2c_frame(b"OPTIGA_UNLOCK", pin)?;
        self.bus_frames_encrypted += 1;

        let candidate_hash = Self::hash_pin(&self.pin_salt, &pin_in);
        if bool::from(candidate_hash.ct_eq(&self.pin_hash)) {
            self.pin_retries_remaining = self.max_pin_attempts;
            let kek_buf = session.roundtrip_i2c_frame(b"OPTIGA_KEK", &self.master_kek)?;
            self.bus_frames_encrypted += 1;
            let mut out = [0u8; 32];
            out.copy_from_slice(&kek_buf);
            Ok(ShareKek::new(out))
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
        if data.len() > OPTIGA_MAX_SLOT_BYTES {
            return Err(SeError::SlotOverflow {
                max_len: OPTIGA_MAX_SLOT_BYTES,
                actual_len: data.len(),
            });
        }
        let existing_len = self.nvm_objects.get(&slot_id).map_or(0, Vec::len);
        let projected = self
            .total_nvm_used()
            .saturating_sub(existing_len)
            .saturating_add(data.len());
        if projected > OPTIGA_NVM_BYTES as usize {
            return Err(SeError::SlotOverflow {
                max_len: OPTIGA_NVM_BYTES as usize,
                actual_len: projected,
            });
        }

        let session = self.session.as_mut().ok_or(SeError::ChannelNotEstablished)?;
        let verified = session.roundtrip_i2c_frame(b"OPTIGA_NVM_WRITE", data)?;
        self.bus_frames_encrypted += 1;

        if let Some(mut prev) = self.nvm_objects.insert(slot_id, verified.to_vec()) {
            prev.zeroize();
        }
        Ok(())
    }

    fn read_nvm_slot(&self, slot_id: u16) -> Result<Vec<u8>, SeError> {
        self.ensure_channel_and_active()?;
        self.nvm_objects
            .get(&slot_id)
            .cloned()
            .ok_or(SeError::SlotEmpty(slot_id))
    }

    fn erase_nvm_slot(&mut self, slot_id: u16) -> Result<(), SeError> {
        self.ensure_channel_and_active()?;
        if let Some(mut prev) = self.nvm_objects.remove(&slot_id) {
            prev.zeroize();
        }
        Ok(())
    }

    fn attest(&self, challenge: &[u8; 32]) -> Result<SeAttestation, SeError> {
        self.ensure_channel_and_active()?;
        let device_pubkey = self.device_pubkey();
        let digest = SeAttestation::transcript_digest(
            SeKind::OptigaTrustM,
            &device_pubkey,
            challenge,
            self.monotonic_epoch,
            &self.firmware_digest,
        );
        let sig = self.attest_signing_key.sign(&digest);
        Ok(SeAttestation {
            kind: SeKind::OptigaTrustM,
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
