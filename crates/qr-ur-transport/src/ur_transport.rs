//! Bounded-memory Blockchain Commons UR 2.0 (`BCR-2020-005` / `BCR-2020-012`)
//! animated fountain transport for Zcash PCZT and FROST 2-of-3 co-signing.
//!
//! # Security & STM32U585 Memory Guarantees
//! Untrusted QR frames are pre-validated **before** handing them to the Luby-transform
//! fountain decoder so a malicious animated QR cannot trigger OOM panics via forged
//! `seq_len`, huge `message_len`, oversized fragments, or unbounded frame floods.

use alloc::string::String;
use alloc::vec::Vec;

use crate::error::{LimitKind, UrError};

/// CBOR overhead for top-level `{ 1: bstr(payload) }` (1 byte map header + 1 byte key +
/// up to 5 bytes bstr length prefix).
const CBOR_ENVELOPE_MAX_OVERHEAD: usize = 16;

/// Supported Zcash air-gapped UR 2.0 payload types aligned with Keystone `ur:zcash-pczt`
/// and Khadim ZCG #490 interoperable FROST co-signing envelopes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UrType {
    /// `ur:zcash-pczt` — ZIP-374 Partially Constructed Zcash Transaction.
    ZcashPczt,
    /// `ur:zcash-frost-dkg` — FROST 2-of-3 Distributed Key Generation package.
    ZcashFrostDkg,
    /// `ur:zcash-frost-r1` — FROST Round-1 nonce commitments envelope.
    ZcashFrostR1,
    /// `ur:zcash-frost-r2` — FROST Round-2 signature share envelope.
    ZcashFrostR2,
    /// `ur:zcash-fvk` — Unified Full Viewing Key (UFVK) / account export.
    ZcashFvk,
}

impl UrType {
    /// Canonical lowercase Blockchain Commons UR type identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ZcashPczt => "zcash-pczt",
            Self::ZcashFrostDkg => "zcash-frost-dkg",
            Self::ZcashFrostR1 => "zcash-frost-r1",
            Self::ZcashFrostR2 => "zcash-frost-r2",
            Self::ZcashFvk => "zcash-fvk",
        }
    }

    /// Registry CBOR tag when nested inside compound UR structures.
    ///
    /// Note: per BCR-2020-005, top-level UR bodies omit this outer tag because the
    /// URI type prefix (`ur:<type>/...`) already identifies the top-level type.
    #[must_use]
    pub const fn cbor_tag(self) -> u64 {
        match self {
            Self::ZcashPczt => 49_202,
            Self::ZcashFrostDkg => 49_203,
            Self::ZcashFrostR1 => 49_204,
            Self::ZcashFrostR2 => 49_205,
            Self::ZcashFvk => 49_206,
        }
    }

    /// Parse a UR type string case-insensitively against the strict Zcash allowlist.
    pub fn parse_str(s: &str) -> Result<Self, UrError> {
        if s.eq_ignore_ascii_case("zcash-pczt") {
            Ok(Self::ZcashPczt)
        } else if s.eq_ignore_ascii_case("zcash-frost-dkg") {
            Ok(Self::ZcashFrostDkg)
        } else if s.eq_ignore_ascii_case("zcash-frost-r1") {
            Ok(Self::ZcashFrostR1)
        } else if s.eq_ignore_ascii_case("zcash-frost-r2") {
            Ok(Self::ZcashFrostR2)
        } else if s.eq_ignore_ascii_case("zcash-fvk") {
            Ok(Self::ZcashFvk)
        } else {
            Err(UrError::UnsupportedUrType)
        }
    }
}

/// Hard memory and DoS limits for UR reception on STM32U585 (786 KB total SRAM).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportLimits {
    /// Maximum raw UR ASCII string length accepted per QR frame.
    pub max_qr_string_bytes: usize,
    /// Maximum reconstructed application payload bytes (e.g. PCZT or FROST envelope).
    pub max_payload_bytes: usize,
    /// Maximum single fountain fragment payload bytes.
    pub max_fragment_bytes: usize,
    /// Maximum multipart sequence length (`K` fragments) accepted before allocating fountain state.
    pub max_seq_len: usize,
    /// Maximum total valid frames accepted in a single decode session before rejecting floods.
    pub max_fountain_frames: usize,
    /// Maximum estimated live heap bytes permitted inside the UR fountain decoder state
    /// (defends STM32U585 against degree >= 2 unresolved complex-part OOM floods).
    pub max_decoder_heap_bytes: usize,
}

impl Default for TransportLimits {
    fn default() -> Self {
        Self::stm32u585_default()
    }
}

impl TransportLimits {
    /// STM32U585 production defaults aligned with `frost_signer_core::interop::MAX_ENVELOPE_BYTES`
    /// (`64 KiB` max payload, `<= 512` fragments, `<= 1,024` frames, `<= 160 KiB` fountain heap).
    #[must_use]
    pub const fn stm32u585_default() -> Self {
        Self {
            max_qr_string_bytes: 1_536,
            max_payload_bytes: 65_536,
            max_fragment_bytes: 512,
            max_seq_len: 512,
            max_fountain_frames: 1_024,
            max_decoder_heap_bytes: 163_840,
        }
    }

    /// Tighter 32 KiB payload / 96 KiB fountain heap cap for constrained memory profiles.
    #[must_use]
    pub const fn strict_32k() -> Self {
        Self {
            max_payload_bytes: 32_768,
            max_fountain_frames: 768,
            max_decoder_heap_bytes: 98_304,
            ..Self::stm32u585_default()
        }
    }

    /// Maximum serialized CBOR message length permitted inside the UR layer.
    #[inline]
    pub(crate) const fn max_cbor_bytes(&self) -> usize {
        self.max_payload_bytes.saturating_add(CBOR_ENVELOPE_MAX_OVERHEAD)
    }
}

/// Optional zero-dependency bridge trait allowing higher-level typed envelopes (such as
/// `frost_signer_core::interop::InteropEnvelope`) to round-trip directly through UR 2.0.
pub trait UrPayloadCodec: Sized {
    /// Serialization or deserialization error type.
    type Error;

    /// Target UR type string (`"zcash-pczt"`, `"zcash-frost-dkg"`, `"zcash-frost-r1"`,
    /// `"zcash-frost-r2"`, or `"zcash-fvk"`).
    fn ur_type(&self) -> UrType;

    /// Serialize payload bytes to carry inside the UR envelope.
    fn encode_payload(&self) -> Result<Vec<u8>, Self::Error>;

    /// Deserialize from verified UR envelope bytes.
    fn decode_payload(ur_type: UrType, bytes: &[u8]) -> Result<Self, Self::Error>;
}

/// Decoded air-gapped UR envelope carrying a typed Zcash PCZT, FROST, or FVK payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrEnvelope {
    /// Validated Zcash UR type.
    pub ur_type: UrType,
    /// Raw application payload bytes (unwrapped from the UR CBOR envelope).
    pub payload: Vec<u8>,
}

impl UrEnvelope {
    /// Construct a new typed UR envelope.
    #[must_use]
    pub fn new(ur_type: UrType, payload: Vec<u8>) -> Self {
        Self { ur_type, payload }
    }

    /// Wrap payload bytes in deterministic BCR-2020-005 / Keystone Zcash CBOR format:
    /// `map(1) { 1: bytes(payload) }`.
    pub fn encode_cbor_body(payload: &[u8]) -> Result<Vec<u8>, UrError> {
        if payload.is_empty() {
            return Err(UrError::EmptyPayload);
        }
        let mut buf = Vec::with_capacity(payload.len().saturating_add(8));
        let mut enc = minicbor::Encoder::new(&mut buf);
        enc.map(1)
            .and_then(|e| e.u8(1))
            .and_then(|e| e.bytes(payload))
            .map_err(|_| UrError::InvalidCbor)?;
        Ok(buf)
    }

    /// Unwrap a CBOR body from either Keystone map format (`{ 1: bstr }`) or raw CBOR `bstr`,
    /// enforcing `max_payload_bytes` strictly.
    pub fn decode_cbor_body(cbor: &[u8], max_payload_bytes: usize) -> Result<Vec<u8>, UrError> {
        let mut dec = minicbor::Decoder::new(cbor);
        let ty = dec.datatype().map_err(|_| UrError::InvalidCbor)?;
        let raw_bytes: &[u8] = match ty {
            minicbor::data::Type::Map => {
                let len = dec
                    .map()
                    .map_err(|_| UrError::InvalidCbor)?
                    .ok_or(UrError::InvalidCbor)?;
                if len == 0 || len > 16 {
                    return Err(UrError::InvalidCbor);
                }
                let mut found: Option<&[u8]> = None;
                for _ in 0..len {
                    let key = dec.u64().map_err(|_| UrError::InvalidCbor)?;
                    if key == 1 {
                        if found.is_some() {
                            return Err(UrError::InvalidCbor);
                        }
                        found = Some(dec.bytes().map_err(|_| UrError::InvalidCbor)?);
                    } else {
                        dec.skip().map_err(|_| UrError::InvalidCbor)?;
                    }
                }
                found.ok_or(UrError::InvalidCbor)?
            }
            minicbor::data::Type::Bytes => dec.bytes().map_err(|_| UrError::InvalidCbor)?,
            _ => return Err(UrError::InvalidCbor),
        };

        // Reject trailing unparsed bytes to prevent smuggling.
        if dec.position() != cbor.len() {
            return Err(UrError::InvalidCbor);
        }
        if raw_bytes.is_empty() {
            return Err(UrError::EmptyPayload);
        }
        if raw_bytes.len() > max_payload_bytes {
            return Err(UrError::LimitExceeded {
                kind: LimitKind::PayloadBytes,
                actual: raw_bytes.len(),
                max: max_payload_bytes,
            });
        }
        Ok(raw_bytes.to_vec())
    }
}

/// Configuration for the UR 2.0 fountain encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UrEncoderConfig {
    /// Maximum CBOR fragment bytes per animated QR frame.
    ///
    /// Recommended `100..=160` bytes for QVGA (`320x240`) camera scanning off a 2.4" LCD,
    /// which yields compact QR Versions 6–10 (~41x41 to 57x57 modules) in uppercase
    /// Alphanumeric mode.
    pub max_fragment_bytes: usize,
    /// Emit uppercase UR strings (`UR:ZCASH-PCZT/...`) so QR encoders automatically
    /// select Alphanumeric mode (11 bits per 2 chars instead of 16 bits in Byte mode).
    pub uppercase_qr: bool,
    /// If true and the CBOR body fits inside `max_fragment_bytes`, emit single-part URs
    /// (`UR:<TYPE>/<BODY>`) instead of `1-1` multi-part URs.
    pub allow_single_part: bool,
}

impl Default for UrEncoderConfig {
    fn default() -> Self {
        Self {
            max_fragment_bytes: 120,
            uppercase_qr: true,
            allow_single_part: true,
        }
    }
}

enum EncoderInner {
    SinglePart(String),
    MultiPart(ur::Encoder<'static>),
}

/// Animated UR 2.0 Luby-transform fountain encoder.
pub struct UrFountainEncoder {
    ur_type: UrType,
    uppercase_qr: bool,
    inner: EncoderInner,
}

impl UrFountainEncoder {
    /// Create a new UR 2.0 encoder for `ur_type` and raw application `payload`.
    pub fn new(
        ur_type: UrType,
        payload: &[u8],
        config: UrEncoderConfig,
        limits: TransportLimits,
    ) -> Result<Self, UrError> {
        if payload.is_empty() {
            return Err(UrError::EmptyPayload);
        }
        if payload.len() > limits.max_payload_bytes {
            return Err(UrError::LimitExceeded {
                kind: LimitKind::PayloadBytes,
                actual: payload.len(),
                max: limits.max_payload_bytes,
            });
        }
        if config.max_fragment_bytes == 0 || config.max_fragment_bytes > limits.max_fragment_bytes {
            return Err(UrError::InvalidFragmentSize);
        }

        let cbor_body = UrEnvelope::encode_cbor_body(payload)?;
        let inner = if config.allow_single_part && cbor_body.len() <= config.max_fragment_bytes {
            let mut s = ur::try_encode(&cbor_body, &ur::Type::Custom(ur_type.as_str()))
                .map_err(|_| UrError::FountainCodecError)?;
            if config.uppercase_qr {
                s.make_ascii_uppercase();
            }
            EncoderInner::SinglePart(s)
        } else {
            let enc = ur::Encoder::new(&cbor_body, config.max_fragment_bytes, ur_type.as_str())
                .map_err(|_| UrError::FountainCodecError)?;
            if enc.fragment_count() > limits.max_seq_len {
                return Err(UrError::LimitExceeded {
                    kind: LimitKind::SequenceLen,
                    actual: enc.fragment_count(),
                    max: limits.max_seq_len,
                });
            }
            EncoderInner::MultiPart(enc)
        };

        Ok(Self {
            ur_type,
            uppercase_qr: config.uppercase_qr,
            inner,
        })
    }

    /// UR type being encoded.
    #[must_use]
    pub const fn ur_type(&self) -> UrType {
        self.ur_type
    }

    /// True when the entire payload fits in a single-part UR frame.
    #[must_use]
    pub const fn is_single_part(&self) -> bool {
        matches!(self.inner, EncoderInner::SinglePart(_))
    }

    /// Total number of source fragments (`1` for single-part URs).
    #[must_use]
    pub const fn fragment_count(&self) -> usize {
        match &self.inner {
            EncoderInner::SinglePart(_) => 1,
            EncoderInner::MultiPart(enc) => enc.fragment_count(),
        }
    }

    /// Number of fountain parts emitted so far (`0` for single-part before emission).
    #[must_use]
    pub const fn current_index(&self) -> usize {
        match &self.inner {
            EncoderInner::SinglePart(_) => 1,
            EncoderInner::MultiPart(enc) => enc.current_index(),
        }
    }

    /// Emit the next animated QR UR string (rateless infinite stream for multi-part).
    pub fn next_part(&mut self) -> Result<String, UrError> {
        match &mut self.inner {
            EncoderInner::SinglePart(s) => Ok(s.clone()),
            EncoderInner::MultiPart(enc) => {
                let mut part = enc.next_part().map_err(|_| UrError::FountainCodecError)?;
                if self.uppercase_qr {
                    part.make_ascii_uppercase();
                }
                Ok(part)
            }
        }
    }
}

/// Progress snapshot reported by [`UrFountainDecoder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeProgress {
    /// Active UR type once at least one valid frame has been accepted.
    pub ur_type: Option<UrType>,
    /// Number of source fragments resolved so far.
    pub resolved_fragments: usize,
    /// Total source fragments expected (`0` before first valid frame).
    pub total_fragments: usize,
    /// Total valid frames processed in this session.
    pub frames_accepted: usize,
    /// Completion percentage in `0..=100`.
    pub percent_complete: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SessionHeader {
    ur_type: UrType,
    seq_count: usize,
    message_length: usize,
    checksum: u32,
    fragment_length: usize,
}

/// Bounded-memory UR 2.0 fountain decoder supporting single-part and multi-part streams.
pub struct UrFountainDecoder {
    limits: TransportLimits,
    fountain: ur::fountain::Decoder,
    session: Option<SessionHeader>,
    completed: Option<UrEnvelope>,
    frames_accepted: usize,
    estimated_decoder_bytes: usize,
}

impl Default for UrFountainDecoder {
    fn default() -> Self {
        Self::new(TransportLimits::default())
    }
}

impl UrFountainDecoder {
    /// Create a fresh bounded UR decoder enforcing `limits`.
    #[must_use]
    pub fn new(limits: TransportLimits) -> Self {
        Self {
            limits,
            fountain: ur::fountain::Decoder::default(),
            session: None,
            completed: None,
            frames_accepted: 0,
            estimated_decoder_bytes: 0,
        }
    }

    /// Reset the decoder to receive a new UR message while retaining its DoS limits.
    pub fn reset(&mut self) {
        self.fountain = ur::fountain::Decoder::default();
        self.session = None;
        self.completed = None;
        self.frames_accepted = 0;
        self.estimated_decoder_bytes = 0;
    }

    /// Configured bounded-memory limits.
    #[must_use]
    pub const fn limits(&self) -> TransportLimits {
        self.limits
    }

    /// Returns `true` when the complete message has been reconstructed and verified.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.completed.is_some()
    }

    /// Return the reconstructed [`UrEnvelope`] if decoding is complete.
    #[must_use]
    pub fn envelope(&self) -> Option<&UrEnvelope> {
        self.completed.as_ref()
    }

    /// Take ownership of the completed [`UrEnvelope`], resetting decoder state.
    pub fn take_envelope(&mut self) -> Option<UrEnvelope> {
        let env = self.completed.take();
        if env.is_some() {
            self.reset();
        }
        env
    }

    /// Current decoding progress for driving the signer LCD progress bar.
    #[must_use]
    pub fn progress(&self) -> DecodeProgress {
        if let Some(env) = &self.completed {
            let total = self.session.map_or(1, |s| s.seq_count.max(1));
            return DecodeProgress {
                ur_type: Some(env.ur_type),
                resolved_fragments: total,
                total_fragments: total,
                frames_accepted: self.frames_accepted,
                percent_complete: 100,
            };
        }
        let Some(sess) = self.session else {
            return DecodeProgress {
                ur_type: None,
                resolved_fragments: 0,
                total_fragments: 0,
                frames_accepted: self.frames_accepted,
                percent_complete: 0,
            };
        };
        let resolved = self.fountain.resolved_fragment_count().unwrap_or(0);
        let total = sess.seq_count.max(1);
        let pct = ((resolved.saturating_mul(100)) / total).min(100) as u8;
        DecodeProgress {
            ur_type: Some(sess.ur_type),
            resolved_fragments: resolved,
            total_fragments: sess.seq_count,
            frames_accepted: self.frames_accepted,
            percent_complete: pct,
        }
    }

    /// Feed a single scanned UR string (case-insensitive, single-part or multi-part).
    ///
    /// Returns `Ok(true)` if the message is now complete, `Ok(false)` if more frames are
    /// needed, or `Err(UrError)` on malformed UR, CRC failure, type mismatch, or DoS limit.
    pub fn receive(&mut self, raw_ur: &str) -> Result<bool, UrError> {
        let trimmed = raw_ur.trim();

        // 1. Pre-allocation DoS string length check.
        if trimmed.len() > self.limits.max_qr_string_bytes {
            return Err(UrError::LimitExceeded {
                kind: LimitKind::QrStringBytes,
                actual: trimmed.len(),
                max: self.limits.max_qr_string_bytes,
            });
        }

        // 2. Parse scheme `ur:` case-insensitively without heap allocation.
        if trimmed.len() < 4 || !trimmed.as_bytes()[..3].eq_ignore_ascii_case(b"ur:") {
            return Err(UrError::MalformedUri);
        }
        let after_scheme = &trimmed[3..];
        let (type_str, remainder) = after_scheme.split_once('/').ok_or(UrError::MalformedUri)?;
        let ur_type = UrType::parse_str(type_str)?;

        // Already completed: verify consistency or ignore duplicate frames cleanly.
        if let Some(env) = &self.completed {
            if env.ur_type != ur_type {
                return Err(UrError::SessionMismatch);
            }
            return Ok(true);
        }

        if self.frames_accepted >= self.limits.max_fountain_frames {
            return Err(UrError::LimitExceeded {
                kind: LimitKind::FountainFrames,
                actual: self.frames_accepted.saturating_add(1),
                max: self.limits.max_fountain_frames,
            });
        }

        // 3. Distinguish single-part (`ur:<type>/<bytewords>`) vs multi-part (`ur:<type>/<seq>-<len>/<bytewords>`).
        match remainder.split_once('/') {
            None => self.receive_single_part(ur_type, remainder),
            Some((seq_header, body)) => {
                // Reject extra slashes (e.g. `ur:zcash-pczt/1-2/extra/body`).
                if body.contains('/') {
                    return Err(UrError::MalformedUri);
                }
                self.receive_multi_part(ur_type, seq_header, body)
            }
        }
    }

    fn receive_single_part(&mut self, ur_type: UrType, body: &str) -> Result<bool, UrError> {
        if self.session.is_some() {
            return Err(UrError::SessionMismatch);
        }
        let lower_body = body.to_ascii_lowercase();
        let cbor_bytes = ur::bytewords::decode(&lower_body, ur::bytewords::Style::Minimal)
            .map_err(|_| UrError::InvalidBytewordsOrCrc)?;
        if cbor_bytes.len() > self.limits.max_cbor_bytes() {
            return Err(UrError::LimitExceeded {
                kind: LimitKind::PayloadBytes,
                actual: cbor_bytes.len(),
                max: self.limits.max_payload_bytes,
            });
        }
        let payload = UrEnvelope::decode_cbor_body(&cbor_bytes, self.limits.max_payload_bytes)?;
        self.frames_accepted = self.frames_accepted.saturating_add(1);
        self.completed = Some(UrEnvelope { ur_type, payload });
        Ok(true)
    }

    fn receive_multi_part(
        &mut self,
        ur_type: UrType,
        seq_header: &str,
        body: &str,
    ) -> Result<bool, UrError> {
        let (seq_s, seq_len_s) = seq_header
            .split_once('-')
            .ok_or(UrError::InvalidSequenceHeader)?;
        let seq_num = parse_positive_usize(seq_s)?;
        let seq_len = parse_positive_usize(seq_len_s)?;

        // Enforce `seq_len` BEFORE calling `ur::fountain` (prevents `choose_fragments` OOM!).
        if seq_len > self.limits.max_seq_len {
            return Err(UrError::LimitExceeded {
                kind: LimitKind::SequenceLen,
                actual: seq_len,
                max: self.limits.max_seq_len,
            });
        }

        // Decode bytewords + CRC-32 and pre-inspect the 5-element CBOR fountain part header.
        let lower_body = body.to_ascii_lowercase();
        let part_cbor = ur::bytewords::decode(&lower_body, ur::bytewords::Style::Minimal)
            .map_err(|_| UrError::InvalidBytewordsOrCrc)?;

        let meta = inspect_fountain_part_cbor(&part_cbor)?;
        if meta.seq_num != seq_num || meta.seq_len != seq_len {
            return Err(UrError::InvalidSequenceHeader);
        }
        if meta.message_length == 0 || meta.fragment_length == 0 {
            return Err(UrError::InvalidCbor);
        }
        if meta.message_length > self.limits.max_cbor_bytes() {
            return Err(UrError::LimitExceeded {
                kind: LimitKind::PayloadBytes,
                actual: meta.message_length,
                max: self.limits.max_payload_bytes,
            });
        }
        if meta.fragment_length > self.limits.max_fragment_bytes {
            return Err(UrError::LimitExceeded {
                kind: LimitKind::FragmentBytes,
                actual: meta.fragment_length,
                max: self.limits.max_fragment_bytes,
            });
        }

        // Enforce exact padding invariant: `total = seq_len * fragment_length` must hold
        // `message_length <= total < message_length + fragment_length`.
        let total_padded = meta
            .seq_len
            .checked_mul(meta.fragment_length)
            .ok_or(UrError::InvalidCbor)?;
        if total_padded < meta.message_length
            || total_padded.saturating_sub(meta.message_length) >= meta.fragment_length
        {
            return Err(UrError::InvalidCbor);
        }

        let header = SessionHeader {
            ur_type,
            seq_count: meta.seq_len,
            message_length: meta.message_length,
            checksum: meta.checksum,
            fragment_length: meta.fragment_length,
        };
        if let Some(existing) = self.session {
            if existing != header {
                return Err(UrError::SessionMismatch);
            }
        }

        // Decode `ur::fountain::Part` once and charge a conservative upper-bound heap estimate
        // for `received` + `buffer`/`decoded` BEFORE admitting the part into `self.fountain`.
        let part: ur::fountain::Part =
            minicbor::decode(&part_cbor).map_err(|_| UrError::InvalidCbor)?;
        let deg = part.indexes().len().max(1);
        let word = core::mem::size_of::<usize>();
        let frame_heap_cost = if deg == 1 {
            meta.fragment_length.saturating_add(word).saturating_add(256)
        } else {
            meta.fragment_length
                .saturating_add(deg.saturating_mul(word).saturating_mul(2))
                .saturating_add(384)
        };
        let next_estimated_bytes = self.estimated_decoder_bytes.saturating_add(frame_heap_cost);
        if next_estimated_bytes > self.limits.max_decoder_heap_bytes {
            return Err(UrError::LimitExceeded {
                kind: LimitKind::DecoderMemoryBytes,
                actual: next_estimated_bytes,
                max: self.limits.max_decoder_heap_bytes,
            });
        }

        // All bounds, types, CRCs, metadata, and heap budgets verified -> advance fountain decoder.
        let was_new = self
            .fountain
            .receive(part)
            .map_err(|_| UrError::FountainCodecError)?;
        if self.session.is_none() {
            self.session = Some(header);
        }
        self.frames_accepted = self.frames_accepted.saturating_add(1);
        if was_new {
            self.estimated_decoder_bytes = next_estimated_bytes;
        }

        if self.fountain.complete() {
            let cbor_msg = self
                .fountain
                .message()
                .map_err(|_| UrError::FountainCodecError)?
                .ok_or(UrError::FountainCodecError)?;
            let payload = UrEnvelope::decode_cbor_body(&cbor_msg, self.limits.max_payload_bytes)?;
            self.completed = Some(UrEnvelope { ur_type, payload });
            return Ok(true);
        }

        Ok(false)
    }
}

struct FountainPartMeta {
    seq_num: usize,
    seq_len: usize,
    message_length: usize,
    checksum: u32,
    fragment_length: usize,
}

fn parse_positive_usize(s: &str) -> Result<usize, UrError> {
    if s.is_empty() || s.len() > 10 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UrError::InvalidSequenceHeader);
    }
    let val = s
        .parse::<usize>()
        .map_err(|_| UrError::InvalidSequenceHeader)?;
    if val == 0 {
        return Err(UrError::InvalidSequenceHeader);
    }
    Ok(val)
}

fn inspect_fountain_part_cbor(cbor: &[u8]) -> Result<FountainPartMeta, UrError> {
    let mut dec = minicbor::Decoder::new(cbor);
    match dec.array().map_err(|_| UrError::InvalidCbor)? {
        Some(5) => {}
        _ => return Err(UrError::InvalidCbor),
    }
    let seq_num = dec.u32().map_err(|_| UrError::InvalidCbor)? as usize;
    let seq_len = dec.u32().map_err(|_| UrError::InvalidCbor)? as usize;
    let message_length = dec.u32().map_err(|_| UrError::InvalidCbor)? as usize;
    let checksum = dec.u32().map_err(|_| UrError::InvalidCbor)?;
    let data = dec.bytes().map_err(|_| UrError::InvalidCbor)?;
    if dec.position() != cbor.len() {
        return Err(UrError::InvalidCbor);
    }
    Ok(FountainPartMeta {
        seq_num,
        seq_len,
        message_length,
        checksum,
        fragment_length: data.len(),
    })
}
