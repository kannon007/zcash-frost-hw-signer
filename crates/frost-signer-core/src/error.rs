//! Error types for the `#![no_std]` Zcash Shielded FROST hardware signer core.

use core::fmt;

/// Errors returned by a Secure Element (`TROPIC01` or `OPTIGA Trust M`) transport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeError {
    /// No encrypted bus session (Noise_XX / Shielded I2C) has been established yet.
    ChannelNotEstablished,
    /// Secure channel authentication or MAC verification failed.
    ChannelAuthFailed,
    /// PIN retry limit reached; the Secure Element has permanently wiped the vault.
    PinLockedOutAndWiped,
    /// Incorrect PIN supplied; `retries_remaining` attempts remain before auto-wipe.
    WrongPin { retries_remaining: u8 },
    /// Vault has not been provisioned with a PIN and master entropy yet.
    VaultNotProvisioned,
    /// Vault was previously wiped (PIN lockout or physical `TAMP_IN` tamper event).
    VaultWiped,
    /// PIN length or characters failed policy check (must be 4..=32 bytes).
    InvalidPinFormat,
    /// Hardware monotonic counter is ahead of the host/MCU expected epoch, indicating
    /// a flash snapshot rollback or replay attempt that could cause FROST nonce reuse.
    RollbackDetected {
        expected_min_epoch: u64,
        observed_epoch: u64,
    },
    /// Hardware monotonic counter reached `u64::MAX`.
    MonotonicCounterExhausted,
    /// Requested Secure Element NVM slot is empty.
    SlotEmpty(u16),
    /// Payload exceeds the Secure Element slot capacity.
    SlotOverflow { max_len: usize, actual_len: usize },
    /// AEAD decryption or authentication tag verification failed.
    AeadDecryptFailed,
    /// Device attestation signature or challenge binding failed verification.
    AttestationFailed,
    /// Underlying SPI/I2C transport I/O failure.
    TransportIo,
}

impl fmt::Display for SeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SeError::ChannelNotEstablished => write!(f, "secure element channel not established"),
            SeError::ChannelAuthFailed => write!(f, "secure element channel authentication failed"),
            SeError::PinLockedOutAndWiped => {
                write!(f, "PIN retry cap reached: secure element vault wiped")
            }
            SeError::WrongPin { retries_remaining } => {
                write!(f, "wrong PIN ({retries_remaining} retries remaining)")
            }
            SeError::VaultNotProvisioned => write!(f, "secure element vault not provisioned"),
            SeError::VaultWiped => write!(f, "secure element vault has been wiped"),
            SeError::InvalidPinFormat => write!(f, "invalid PIN format (expected 4..=32 bytes)"),
            SeError::RollbackDetected {
                expected_min_epoch,
                observed_epoch,
            } => write!(
                f,
                "anti-rollback violation: SE epoch is {expected_min_epoch}, caller expected {observed_epoch}"
            ),
            SeError::MonotonicCounterExhausted => {
                write!(f, "secure element monotonic counter exhausted")
            }
            SeError::SlotEmpty(slot) => write!(f, "secure element NVM slot {slot} is empty"),
            SeError::SlotOverflow {
                max_len,
                actual_len,
            } => write!(
                f,
                "secure element slot overflow ({actual_len} bytes > max {max_len})"
            ),
            SeError::AeadDecryptFailed => write!(f, "AEAD share unwrap authentication failed"),
            SeError::AttestationFailed => write!(f, "secure element attestation check failed"),
            SeError::TransportIo => write!(f, "secure element bus I/O error"),
        }
    }
}

impl core::error::Error for SeError {}

/// Top-level error type for PCZT verification, FROST ceremony, SE wrapping, and CBOR envelopes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignerError {
    /// Secure Element error.
    Se(SeError),
    /// Malformed or invalid CBOR / Khadim #490 interop envelope.
    InvalidEnvelope(&'static str),
    /// Interop envelope exceeded bounded SRAM size limit.
    EnvelopeTooLarge { max_len: usize, actual_len: usize },
    /// Unsupported interop envelope protocol version.
    UnsupportedProtocolVersion(u16),
    /// Envelope BLAKE2b integrity checksum mismatch.
    EnvelopeChecksumMismatch,
    /// Malformed or structurally invalid ZIP-374 PCZT.
    InvalidPczt(&'static str),
    /// Transaction version is unsupported (v5 required for NU5/NU6 Orchard signing).
    UnsupportedTxVersion(u32),
    /// Consensus branch ID is unrecognized or invalid.
    UnsupportedConsensusBranchId(u32),
    /// PCZT contains a `dummy_sk` (ZIP-374 requires Signers to reject).
    PcztContainsDummySk,
    /// Sum of spends minus outputs disagrees with declared Orchard value balance.
    PcztValueBalanceMismatch { computed: i128, declared: i128 },
    /// Implied transaction fee is negative or overflows.
    PcztNegativeFee(i128),
    /// Action's randomized spend validating key `rk` does not match `ak.randomize(alpha)`.
    PcztRkMismatch { action_index: usize },
    /// Action's spent note nullifier does not match the note & FVK.
    PcztNullifierMismatch { action_index: usize },
    /// Action's output note commitment `cmx` does not match `(recipient, value, rho, rseed)`.
    PcztNoteCommitmentMismatch { action_index: usize },
    /// Action's value commitment `cv_net` does not match `(spend.value - output.value, rcv)`.
    PcztValueCommitmentMismatch { action_index: usize },
    /// Bundle violates Orchard cross-address restriction.
    PcztCrossAddressViolation,
    /// Recomputed ZIP-244 sighash does not match the expected sighash.
    PcztSighashMismatch,
    /// Requested action index is out of bounds for this PCZT's Orchard bundle.
    ActionIndexOutOfRange {
        action_index: usize,
        total_actions: usize,
    },
    /// Required spend authorization randomizer `alpha` is missing from action.
    MissingRandomizerAlpha { action_index: usize },
    /// Spend authorization randomizer scalar or seed is invalid.
    InvalidRandomizer,
    /// Round-2 signing attempted with no active Round-1 nonce session in SRAM.
    NoActiveRound1Session,
    /// Round-2 parameters (sighash, action index, or SE epoch) do not match active Round-1 session.
    Round1SessionMismatch,
    /// Underlying FROST(Pallas, BLAKE2b-512) protocol error.
    FrostProtocol(&'static str),
    /// Invalid key material or malformed cryptographic encoding.
    InvalidKeyMaterial(&'static str),
    /// Aggregated RedPallas signature failed verification.
    SignatureVerificationFailed,
    /// Authenticated encryption / decryption failure.
    AeadError,
    /// Deterministic serialization / deserialization failure.
    SerializationError(&'static str),
}

impl From<SeError> for SignerError {
    fn from(value: SeError) -> Self {
        Self::Se(value)
    }
}

impl fmt::Display for SignerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SignerError::Se(e) => write!(f, "SE error: {e}"),
            SignerError::InvalidEnvelope(msg) => write!(f, "invalid interop envelope: {msg}"),
            SignerError::EnvelopeTooLarge {
                max_len,
                actual_len,
            } => write!(
                f,
                "interop envelope too large ({actual_len} bytes > max {max_len})"
            ),
            SignerError::UnsupportedProtocolVersion(v) => {
                write!(f, "unsupported interop protocol version: {v}")
            }
            SignerError::EnvelopeChecksumMismatch => {
                write!(f, "interop envelope BLAKE2b checksum mismatch")
            }
            SignerError::InvalidPczt(msg) => write!(f, "invalid PCZT: {msg}"),
            SignerError::UnsupportedTxVersion(v) => write!(f, "unsupported tx version: {v}"),
            SignerError::UnsupportedConsensusBranchId(id) => {
                write!(f, "unsupported consensus branch id: 0x{id:08x}")
            }
            SignerError::PcztContainsDummySk => {
                write!(f, "PCZT rejected: contains unfinalized dummy_sk")
            }
            SignerError::PcztValueBalanceMismatch { computed, declared } => write!(
                f,
                "PCZT value balance mismatch: computed {computed} != declared {declared}"
            ),
            SignerError::PcztNegativeFee(fee) => {
                write!(f, "PCZT rejected: negative implied fee ({fee} zatoshis)")
            }
            SignerError::PcztRkMismatch { action_index } => {
                write!(
                    f,
                    "PCZT action {action_index}: rk does not match ak.randomize(alpha)"
                )
            }
            SignerError::PcztNullifierMismatch { action_index } => {
                write!(
                    f,
                    "PCZT action {action_index}: nullifier does not match note and FVK"
                )
            }
            SignerError::PcztNoteCommitmentMismatch { action_index } => {
                write!(
                    f,
                    "PCZT action {action_index}: output cmx does not match note plaintext fields"
                )
            }
            SignerError::PcztValueCommitmentMismatch { action_index } => {
                write!(
                    f,
                    "PCZT action {action_index}: cv_net does not match spend/output values and rcv"
                )
            }
            SignerError::PcztCrossAddressViolation => {
                write!(f, "PCZT violates Orchard cross-address restriction")
            }
            SignerError::PcztSighashMismatch => {
                write!(f, "PCZT recomputed ZIP-244 sighash does not match expected")
            }
            SignerError::ActionIndexOutOfRange {
                action_index,
                total_actions,
            } => write!(
                f,
                "action index {action_index} out of range (total actions: {total_actions})"
            ),
            SignerError::MissingRandomizerAlpha { action_index } => {
                write!(f, "PCZT action {action_index}: missing spend randomizer alpha")
            }
            SignerError::InvalidRandomizer => write!(f, "invalid ZIP-312 spend randomizer"),
            SignerError::NoActiveRound1Session => {
                write!(f, "no active FROST Round-1 nonce session in SRAM")
            }
            SignerError::Round1SessionMismatch => {
                write!(f, "FROST Round-2 request does not match active Round-1 session")
            }
            SignerError::FrostProtocol(msg) => write!(f, "FROST protocol error: {msg}"),
            SignerError::InvalidKeyMaterial(msg) => write!(f, "invalid key material: {msg}"),
            SignerError::SignatureVerificationFailed => {
                write!(f, "RedPallas spend authorization signature verification failed")
            }
            SignerError::AeadError => write!(f, "AEAD encryption/decryption failed"),
            SignerError::SerializationError(msg) => write!(f, "serialization error: {msg}"),
        }
    }
}

impl core::error::Error for SignerError {}
