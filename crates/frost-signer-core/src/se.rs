//! Secure Element (`SeTransport`) abstraction, AEAD share wrapping, and device attestation.
//!
//! # Honest Cryptographic Boundary
//! Commercial-off-the-shelf Secure Elements (`TROPIC01`, `Infineon OPTIGA Trust M`) do NOT
//! natively accelerate Pasta / Pallas elliptic curve arithmetic or RedPallas FROST signing.
//! Instead, the Secure Element enforces three hardware security guarantees:
//! 1. **PIN brute-force lockout & auto-wipe** before releasing the 256-bit share-wrapping KEK.
//! 2. **Hardware monotonic nonce-epoch counter** binding each FROST Round-1 signing session so
//!    a flash-rollback attack on the MCU can NEVER replay a prior epoch or reuse a FROST nonce.
//! 3. **Encrypted host-to-SE bus channel** (`Noise_XX` over SPI for TROPIC01; Shielded I2C for
//!    OPTIGA Trust M) and hardware device attestation.
//!
//! Constant-time RedPallas FROST signing runs in STM32U585 internal TrustZone SRAM and
//! immediately `zeroize`s all secret shares, nonces, and the ephemeral KEK.

use alloc::vec::Vec;
use core::fmt;

use blake2b_simd::Params as Blake2bParams;
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Key, Nonce,
};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use minicbor::{Decode, Encode};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{SeError, SignerError};

/// Default NVM slot for the AEAD-wrapped FROST `KeyPackage` + epoch record.
pub const SHARE_SLOT_KEY_PACKAGE: u16 = 1;
/// Default NVM slot for the Orchard Full Viewing Key & group metadata.
pub const SHARE_SLOT_FVK_METADATA: u16 = 2;

/// Domain tag for AEAD share wrapping AAD.
const SHARE_WRAP_AAD_DOMAIN: &[u8; 16] = b"ZcashFROSTWrapV1";
/// Personalization for hardware attestation transcript digest.
const ATTEST_PERSONAL: &[u8; 16] = b"ZcashHWSeAttest1";
/// Personalization for epoch-bound Round-1 nonce salt derivation.
const EPOCH_SALT_PERSONAL: &[u8; 16] = b"ZcashFROSTEpoch1";

/// Supported Secure Element hardware families.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum SeKind {
    /// Tropic Square TROPIC01 (primary open RISC-V SE, SPI + Noise_XX).
    #[n(0)]
    Tropic01,
    /// Infineon OPTIGA Trust M (fallback SE, I2C + Shielded Connection).
    #[n(1)]
    OptigaTrustM,
}

impl SeKind {
    /// Single-byte canonical domain tag for transcript binding.
    pub const fn tag_byte(self) -> u8 {
        match self {
            SeKind::Tropic01 => 0x01,
            SeKind::OptigaTrustM => 0x02,
        }
    }
}

/// Encrypted MCU-to-SE bus protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelProtocol {
    /// Noise_XX handshake with X25519 + HKDF-SHA256 + ChaCha20Poly1305 over SPI (TROPIC01).
    NoiseXxX25519ChaCha20Poly1305,
    /// Shielded I2C session with ECDH/PSK + HKDF-SHA256 + ChaCha20Poly1305 (OPTIGA Trust M).
    OptigaShieldedI2c,
}

/// Static capability descriptor reported by a Secure Element implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeCapabilities {
    pub kind: SeKind,
    pub max_pin_attempts: u8,
    pub nvm_bytes: u32,
    pub has_hardware_monotonic_counter: bool,
    pub encrypted_channel_protocol: ChannelProtocol,
}

/// Summary of an active encrypted MCU-to-SE bus session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeSessionInfo {
    pub kind: SeKind,
    pub session_id: [u8; 32],
    pub device_pubkey: [u8; 32],
    pub monotonic_epoch: u64,
    pub pin_retries_remaining: u8,
    pub vault_wiped: bool,
}

/// Hardware attestation statement signed by the Secure Element's device identity key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeAttestation {
    pub kind: SeKind,
    pub device_pubkey: [u8; 32],
    pub challenge: [u8; 32],
    pub monotonic_epoch: u64,
    pub firmware_digest: [u8; 32],
    pub signature: [u8; 64],
}

impl SeAttestation {
    /// Computes the canonical 32-byte BLAKE2b-256 attestation transcript digest.
    pub fn transcript_digest(
        kind: SeKind,
        device_pubkey: &[u8; 32],
        challenge: &[u8; 32],
        monotonic_epoch: u64,
        firmware_digest: &[u8; 32],
    ) -> [u8; 32] {
        let mut state = Blake2bParams::new()
            .hash_length(32)
            .personal(ATTEST_PERSONAL)
            .to_state();
        state.update(&[kind.tag_byte()]);
        state.update(device_pubkey);
        state.update(challenge);
        state.update(&monotonic_epoch.to_le_bytes());
        state.update(firmware_digest);
        let hash = state.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(hash.as_bytes());
        out
    }

    /// Cryptographically verifies the Ed25519 attestation signature and challenge binding.
    pub fn verify(&self, expected_challenge: &[u8; 32]) -> Result<(), SeError> {
        if !bool::from(self.challenge.ct_eq(expected_challenge)) {
            return Err(SeError::AttestationFailed);
        }
        let vk = VerifyingKey::from_bytes(&self.device_pubkey)
            .map_err(|_| SeError::AttestationFailed)?;
        let sig = Signature::from_bytes(&self.signature);
        let digest = Self::transcript_digest(
            self.kind,
            &self.device_pubkey,
            &self.challenge,
            self.monotonic_epoch,
            &self.firmware_digest,
        );
        vk.verify(&digest, &sig)
            .map_err(|_| SeError::AttestationFailed)
    }
}

/// Ephemeral 256-bit Share Key Encryption Key (KEK) released by the SE after PIN unlock.
///
/// Automatically zeroized on drop; `Debug` never prints key material.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct ShareKek([u8; 32]);

impl ShareKek {
    /// Wraps raw 32-byte KEK material in a zeroizing guard.
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Borrows the 32-byte KEK material.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for ShareKek {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ShareKek([REDACTED])")
    }
}

/// AEAD-encrypted FROST share / key blob bound to a slot ID and SE monotonic epoch.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode, Zeroize, ZeroizeOnDrop)]
pub struct WrappedKeyBlob {
    #[n(0)]
    pub version: u8,
    #[n(1)]
    pub slot_id: u16,
    #[n(2)]
    pub epoch_bound: u64,
    #[n(3)]
    #[cbor(with = "minicbor::bytes")]
    pub nonce: [u8; 12],
    #[n(4)]
    #[cbor(with = "minicbor::bytes")]
    pub ciphertext: Vec<u8>,
}

impl WrappedKeyBlob {
    /// Current binary format version for wrapped blobs.
    pub const CURRENT_VERSION: u8 = 1;

    /// Encodes this wrapped blob to deterministic CBOR.
    pub fn encode_cbor(&self) -> Result<Vec<u8>, SignerError> {
        minicbor::to_vec(self)
            .map_err(|_| SignerError::SerializationError("wrapped blob CBOR encode"))
    }

    /// Decodes a wrapped blob from CBOR, rejecting trailing smuggled bytes.
    pub fn decode_cbor(bytes: &[u8]) -> Result<Self, SignerError> {
        let mut decoder = minicbor::Decoder::new(bytes);
        let blob: Self = decoder
            .decode()
            .map_err(|_| SignerError::SerializationError("wrapped blob CBOR decode"))?;
        if decoder.position() != bytes.len() {
            return Err(SignerError::SerializationError(
                "trailing bytes after wrapped blob CBOR",
            ));
        }
        if blob.version != Self::CURRENT_VERSION {
            return Err(SignerError::UnsupportedProtocolVersion(u16::from(
                blob.version,
            )));
        }
        Ok(blob)
    }
}

/// Hardware-agnostic `#![no_std]` Secure Element transport trait.
///
/// Implemented by:
/// - `se-sim::Tropic01Simulator` and `se-sim::OptigaTrustMSimulator` for PC & QEMU testing.
/// - `firmware-stm32u5` SPI TROPIC01 and I2C OPTIGA Trust M HAL drivers on real hardware.
pub trait SeTransport {
    /// Returns static capabilities of this Secure Element backend.
    fn capabilities(&self) -> SeCapabilities;

    /// Establishes an encrypted MCU-to-SE bus channel (`Noise_XX` / Shielded I2C).
    fn open_secure_channel(
        &mut self,
        host_ephemeral_seed: &[u8; 32],
    ) -> Result<SeSessionInfo, SeError>;

    /// Returns `true` if an authenticated encrypted bus session is currently active.
    fn is_channel_open(&self) -> bool;

    /// Tears down the active encrypted bus session and zeroizes ephemeral session keys.
    fn close_secure_channel(&mut self);

    /// Initializes the SE vault with a user PIN and 256-bit master entropy.
    ///
    /// Requires an open secure channel. Resets PIN retry counter to `max_pin_attempts`.
    fn provision_vault(
        &mut self,
        initial_pin: &[u8],
        master_entropy: &[u8; 32],
    ) -> Result<(), SeError>;

    /// Authenticates `pin` over the encrypted channel and releases the 256-bit `ShareKek`.
    ///
    /// Security invariant:
    /// - Wrong PIN decrements the hardware retry counter in NVM.
    /// - When retries reach 0, the SE permanently wipes the KEK and all NVM key slots
    ///   and returns `Err(SeError::PinLockedOutAndWiped)`.
    fn unlock_and_derive_kek(&mut self, pin: &[u8]) -> Result<ShareKek, SeError>;

    /// Reads the current hardware monotonic nonce-epoch counter.
    fn current_monotonic_epoch(&self) -> Result<u64, SeError>;

    /// Atomically checks `hw_counter == expected_prev_epoch` and increments `hw_counter` by 1.
    ///
    /// If `hw_counter != expected_prev_epoch` (e.g. MCU flash was rolled back to an older
    /// snapshot), returns `Err(SeError::RollbackDetected { .. })` WITHOUT incrementing.
    fn advance_monotonic_epoch(&mut self, expected_prev_epoch: u64) -> Result<u64, SeError>;

    /// Writes an encrypted blob into a Secure Element NVM slot over the active channel.
    fn store_nvm_slot(&mut self, slot_id: u16, data: &[u8]) -> Result<(), SeError>;

    /// Reads a blob from a Secure Element NVM slot over the active channel.
    fn read_nvm_slot(&self, slot_id: u16) -> Result<Vec<u8>, SeError>;

    /// Permanently erases a Secure Element NVM slot.
    fn erase_nvm_slot(&mut self, slot_id: u16) -> Result<(), SeError>;

    /// Produces a hardware-signed attestation binding `challenge`, current monotonic epoch,
    /// and SE firmware/chip digest.
    fn attest(&self, challenge: &[u8; 32]) -> Result<SeAttestation, SeError>;

    /// Hardware tamper wipe (`TAMP_IN` active tamper): immediately zeroizes KEK, erases all
    /// NVM slots, closes the channel, and locks the vault as wiped.
    fn emergency_tamper_wipe(&mut self) -> Result<(), SeError>;
}

/// Builds the 26-byte AAD binding `slot_id` and `epoch_bound` to the AEAD tag.
fn build_wrap_aad(slot_id: u16, epoch_bound: u64) -> [u8; 26] {
    let mut aad = [0u8; 26];
    aad[..16].copy_from_slice(SHARE_WRAP_AAD_DOMAIN);
    aad[16..18].copy_from_slice(&slot_id.to_le_bytes());
    aad[18..26].copy_from_slice(&epoch_bound.to_le_bytes());
    aad
}

/// Encrypts a secret payload (e.g. serialized FROST `KeyPackage`) using ChaCha20Poly1305
/// under the SE-released `ShareKek`, authenticating `slot_id` and `epoch_bound`.
pub fn wrap_secret_with_kek(
    kek: &ShareKek,
    slot_id: u16,
    epoch_bound: u64,
    nonce: [u8; 12],
    plaintext: &[u8],
) -> Result<WrappedKeyBlob, SignerError> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(kek.as_bytes()));
    let aad = build_wrap_aad(slot_id, epoch_bound);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| SignerError::AeadError)?;

    Ok(WrappedKeyBlob {
        version: WrappedKeyBlob::CURRENT_VERSION,
        slot_id,
        epoch_bound,
        nonce,
        ciphertext,
    })
}

/// Decrypts and authenticates a `WrappedKeyBlob` into a `Zeroizing<Vec<u8>>` buffer.
pub fn unwrap_secret_with_kek(
    kek: &ShareKek,
    blob: &WrappedKeyBlob,
) -> Result<Zeroizing<Vec<u8>>, SignerError> {
    if blob.version != WrappedKeyBlob::CURRENT_VERSION {
        return Err(SignerError::UnsupportedProtocolVersion(u16::from(
            blob.version,
        )));
    }
    let cipher = ChaCha20Poly1305::new(Key::from_slice(kek.as_bytes()));
    let aad = build_wrap_aad(blob.slot_id, blob.epoch_bound);
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&blob.nonce),
            Payload {
                msg: &blob.ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| SignerError::Se(SeError::AeadDecryptFailed))?;

    Ok(Zeroizing::new(plaintext))
}

/// Decrypts and authenticates a `WrappedKeyBlob` while enforcing that its AAD-bound
/// `slot_id` matches `expected_slot_id` (prevents cross-slot ciphertext substitution).
pub fn unwrap_secret_for_slot(
    kek: &ShareKek,
    expected_slot_id: u16,
    blob: &WrappedKeyBlob,
) -> Result<Zeroizing<Vec<u8>>, SignerError> {
    if blob.slot_id != expected_slot_id {
        return Err(SignerError::Se(SeError::AeadDecryptFailed));
    }
    unwrap_secret_with_kek(kek, blob)
}

/// Derives a 32-byte epoch-bound nonce mixing salt from the SE KEK, hardware monotonic
/// epoch, and transaction ZIP-244 sighash.
///
/// Mixed with hardware TRNG entropy before calling `reddsa::frost::redpallas::round1::commit`
/// so every monotonic epoch yields cryptographically domain-separated nonce entropy.
pub fn derive_epoch_nonce_salt(
    kek: &ShareKek,
    epoch: u64,
    sighash: &[u8; 32],
) -> Zeroizing<[u8; 32]> {
    let mut state = Blake2bParams::new()
        .hash_length(32)
        .personal(EPOCH_SALT_PERSONAL)
        .to_state();
    state.update(kek.as_bytes());
    state.update(&epoch.to_le_bytes());
    state.update(sighash);
    let hash = state.finalize();
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(hash.as_bytes());
    out
}

/// Validates PIN policy (4..=32 ASCII/UTF-8 bytes, non-empty).
pub fn validate_pin_format(pin: &[u8]) -> Result<(), SeError> {
    if (4..=32).contains(&pin.len()) {
        Ok(())
    } else {
        Err(SeError::InvalidPinFormat)
    }
}
