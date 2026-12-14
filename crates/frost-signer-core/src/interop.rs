//! Khadim ZCG #490-aligned Interoperable FROST Co-Signing Envelopes (`minicbor`, `#![no_std]`).
//!
//! Provides compact deterministic CBOR framing for air-gapped QR / UR 2.0 transport across:
//! - `ur:zcash-pczt`
//! - `ur:zcash-frost-dkg`
//! - `ur:zcash-frost-r1`
//! - `ur:zcash-frost-r2`
//! - `ur:zcash-fvk`

use alloc::{string::String, vec::Vec};

use blake2b_simd::Params as Blake2bParams;
use minicbor::{Decode, Encode};
use subtle::ConstantTimeEq;

use crate::error::SignerError;

/// Current CBOR interop envelope schema version.
pub const INTEROP_PROTOCOL_VERSION: u16 = 1;

/// Canonical protocol identifier aligned with Khadim ZCG #490 (`frost-zec`) Orchard FROST v1.
pub const INTEROP_PROTOCOL_TAG: &str = "zcash-frost-orchard-v1";

/// Strict upper bound on decoded envelope size (64 KiB) to prevent OOM DoS on Cortex-M33 SRAM.
pub const MAX_ENVELOPE_BYTES: usize = 64 * 1024;

/// Personalization string for the 4-byte envelope BLAKE2b integrity tag.
const ENVELOPE_CHECKSUM_PERSONAL: &[u8; 16] = b"ZcashFrostEnvV01";

/// UR 2.0 type identifiers shared with `qr-ur-transport`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrMessageType {
    ZcashPczt,
    ZcashFrostDkg,
    ZcashFrostR1,
    ZcashFrostR2,
    ZcashFvk,
}

impl UrMessageType {
    /// Returns the lowercase Blockchain Commons UR 2.0 type string.
    pub const fn as_ur_type(self) -> &'static str {
        match self {
            UrMessageType::ZcashPczt => "zcash-pczt",
            UrMessageType::ZcashFrostDkg => "zcash-frost-dkg",
            UrMessageType::ZcashFrostR1 => "zcash-frost-r1",
            UrMessageType::ZcashFrostR2 => "zcash-frost-r2",
            UrMessageType::ZcashFvk => "zcash-fvk",
        }
    }

    /// Parses a lowercase UR 2.0 type string.
    pub fn from_ur_type(ur_type: &str) -> Option<Self> {
        match ur_type {
            "zcash-pczt" => Some(UrMessageType::ZcashPczt),
            "zcash-frost-dkg" => Some(UrMessageType::ZcashFrostDkg),
            "zcash-frost-r1" => Some(UrMessageType::ZcashFrostR1),
            "zcash-frost-r2" => Some(UrMessageType::ZcashFrostR2),
            "zcash-fvk" => Some(UrMessageType::ZcashFvk),
            _ => None,
        }
    }
}

/// ZIP-374 PCZT transport payload (`ur:zcash-pczt`).
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct PcztEnvelope {
    #[n(0)]
    #[cbor(with = "minicbor::bytes")]
    pub session_id: [u8; 16],
    #[n(1)]
    #[cbor(with = "minicbor::bytes")]
    pub pczt_bytes: Vec<u8>,
}

/// FROST DKG Round-1 broadcast package (`ur:zcash-frost-dkg`).
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct DkgRound1Envelope {
    #[n(0)]
    #[cbor(with = "minicbor::bytes")]
    pub session_id: [u8; 16],
    #[n(1)]
    pub participant_id: u16,
    #[n(2)]
    pub min_signers: u16,
    #[n(3)]
    pub max_signers: u16,
    #[n(4)]
    #[cbor(with = "minicbor::bytes")]
    pub package_bytes: Vec<u8>,
}

/// FROST DKG Round-2 pairwise share package (`ur:zcash-frost-dkg`).
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct DkgRound2Envelope {
    #[n(0)]
    #[cbor(with = "minicbor::bytes")]
    pub session_id: [u8; 16],
    #[n(1)]
    pub sender_id: u16,
    #[n(2)]
    pub recipient_id: u16,
    #[n(3)]
    #[cbor(with = "minicbor::bytes")]
    pub package_bytes: Vec<u8>,
}

/// FROST Signing Round-1 commitment package (`ur:zcash-frost-r1`), bound to SE monotonic epoch.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct SigningRound1Envelope {
    #[n(0)]
    #[cbor(with = "minicbor::bytes")]
    pub session_id: [u8; 16],
    #[n(1)]
    pub participant_id: u16,
    #[n(2)]
    #[cbor(with = "minicbor::bytes")]
    pub sighash: [u8; 32],
    #[n(3)]
    pub action_index: u32,
    #[n(4)]
    pub se_epoch: u64,
    #[n(5)]
    #[cbor(with = "minicbor::bytes")]
    pub commitments_bytes: Vec<u8>,
}

/// FROST Signing Round-2 randomized signature share package (`ur:zcash-frost-r2`).
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct SigningRound2Envelope {
    #[n(0)]
    #[cbor(with = "minicbor::bytes")]
    pub session_id: [u8; 16],
    #[n(1)]
    pub participant_id: u16,
    #[n(2)]
    #[cbor(with = "minicbor::bytes")]
    pub sighash: [u8; 32],
    #[n(3)]
    pub action_index: u32,
    #[n(4)]
    pub se_epoch: u64,
    /// Optional ZIP-312 randomizer seed (preferred) or serialized randomizer scalar.
    #[n(5)]
    #[cbor(with = "minicbor::bytes")]
    pub randomizer_bytes: [u8; 32],
    #[n(6)]
    #[cbor(with = "minicbor::bytes")]
    pub signature_share_bytes: Vec<u8>,
}

/// Orchard Full Viewing Key export payload (`ur:zcash-fvk`) for watch-only coordinator sync.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct FvkExportEnvelope {
    #[n(0)]
    #[cbor(with = "minicbor::bytes")]
    pub session_id: [u8; 16],
    #[n(1)]
    pub participant_id: u16,
    #[n(2)]
    pub threshold: u16,
    #[n(3)]
    pub total_signers: u16,
    #[n(4)]
    #[cbor(with = "minicbor::bytes")]
    pub ak_bytes: [u8; 32],
    #[n(5)]
    #[cbor(with = "minicbor::bytes")]
    pub nk_bytes: [u8; 32],
    #[n(6)]
    #[cbor(with = "minicbor::bytes")]
    pub rivk_bytes: [u8; 32],
    #[n(7)]
    #[cbor(with = "minicbor::bytes")]
    pub fvk_bytes: [u8; 96],
}

/// Typed payload variants carried inside an [`InteropEnvelope`].
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub enum InteropPayload {
    #[n(0)]
    Pczt(#[n(0)] PcztEnvelope),
    #[n(1)]
    DkgRound1(#[n(0)] DkgRound1Envelope),
    #[n(2)]
    DkgRound2(#[n(0)] DkgRound2Envelope),
    #[n(3)]
    SigningRound1(#[n(0)] SigningRound1Envelope),
    #[n(4)]
    SigningRound2(#[n(0)] SigningRound2Envelope),
    #[n(5)]
    ViewingKeyExport(#[n(0)] FvkExportEnvelope),
}

impl InteropPayload {
    /// Maps this payload variant to its Blockchain Commons UR 2.0 type.
    pub const fn ur_type(&self) -> UrMessageType {
        match self {
            InteropPayload::Pczt(_) => UrMessageType::ZcashPczt,
            InteropPayload::DkgRound1(_) | InteropPayload::DkgRound2(_) => {
                UrMessageType::ZcashFrostDkg
            }
            InteropPayload::SigningRound1(_) => UrMessageType::ZcashFrostR1,
            InteropPayload::SigningRound2(_) => UrMessageType::ZcashFrostR2,
            InteropPayload::ViewingKeyExport(_) => UrMessageType::ZcashFvk,
        }
    }
}

/// Integrity-checked Khadim #490-aligned CBOR transport envelope for air-gapped QR exchange.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct InteropEnvelope {
    #[n(0)]
    pub version: u16,
    #[n(1)]
    pub protocol_tag: String,
    #[n(2)]
    pub payload: InteropPayload,
    #[n(3)]
    #[cbor(with = "minicbor::bytes")]
    pub checksum: [u8; 4],
}

impl InteropEnvelope {
    /// Constructs a versioned, checksum-authenticated envelope for `payload`.
    pub fn new(payload: InteropPayload) -> Result<Self, SignerError> {
        let protocol_tag = String::from(INTEROP_PROTOCOL_TAG);
        let checksum = compute_envelope_checksum(INTEROP_PROTOCOL_VERSION, &protocol_tag, &payload)?;
        Ok(Self {
            version: INTEROP_PROTOCOL_VERSION,
            protocol_tag,
            payload,
            checksum,
        })
    }

    /// Returns the UR 2.0 type corresponding to this envelope's payload.
    pub const fn ur_type(&self) -> UrMessageType {
        self.payload.ur_type()
    }

    /// Returns the lowercase UR 2.0 type string (e.g. `"zcash-frost-r1"`).
    pub const fn ur_type_str(&self) -> &'static str {
        self.payload.ur_type().as_ur_type()
    }

    /// Encodes this envelope into deterministic CBOR bytes (capped at `MAX_ENVELOPE_BYTES`).
    pub fn encode_cbor(&self) -> Result<Vec<u8>, SignerError> {
        let bytes = minicbor::to_vec(self)
            .map_err(|_| SignerError::SerializationError("interop envelope CBOR encode"))?;
        if bytes.len() > MAX_ENVELOPE_BYTES {
            return Err(SignerError::EnvelopeTooLarge {
                max_len: MAX_ENVELOPE_BYTES,
                actual_len: bytes.len(),
            });
        }
        Ok(bytes)
    }

    /// Decodes and strictly validates an untrusted CBOR envelope from QR / UR reassembly.
    ///
    /// Never panics on malformed, truncated, or oversized input.
    pub fn decode_cbor(bytes: &[u8]) -> Result<Self, SignerError> {
        if bytes.is_empty() {
            return Err(SignerError::InvalidEnvelope("empty buffer"));
        }
        if bytes.len() > MAX_ENVELOPE_BYTES {
            return Err(SignerError::EnvelopeTooLarge {
                max_len: MAX_ENVELOPE_BYTES,
                actual_len: bytes.len(),
            });
        }

        let mut decoder = minicbor::Decoder::new(bytes);
        let env: Self = decoder
            .decode()
            .map_err(|_| SignerError::InvalidEnvelope("malformed CBOR"))?;
        if decoder.position() != bytes.len() {
            return Err(SignerError::InvalidEnvelope(
                "trailing bytes after CBOR envelope",
            ));
        }

        if env.version != INTEROP_PROTOCOL_VERSION {
            return Err(SignerError::UnsupportedProtocolVersion(env.version));
        }
        if env.protocol_tag != INTEROP_PROTOCOL_TAG {
            return Err(SignerError::InvalidEnvelope("unexpected protocol tag"));
        }

        let expected = compute_envelope_checksum(env.version, &env.protocol_tag, &env.payload)?;
        if !bool::from(env.checksum.ct_eq(&expected)) {
            return Err(SignerError::EnvelopeChecksumMismatch);
        }

        Ok(env)
    }
}

fn compute_envelope_checksum(
    version: u16,
    protocol_tag: &str,
    payload: &InteropPayload,
) -> Result<[u8; 4], SignerError> {
    let payload_cbor = minicbor::to_vec(payload)
        .map_err(|_| SignerError::SerializationError("payload CBOR encode for checksum"))?;
    let mut state = Blake2bParams::new()
        .hash_length(32)
        .personal(ENVELOPE_CHECKSUM_PERSONAL)
        .to_state();
    state.update(&version.to_le_bytes());
    state.update(&(protocol_tag.len() as u32).to_le_bytes());
    state.update(protocol_tag.as_bytes());
    state.update(&payload_cbor);
    let digest = state.finalize();
    let mut out = [0u8; 4];
    out.copy_from_slice(&digest.as_bytes()[..4]);
    Ok(out)
}
