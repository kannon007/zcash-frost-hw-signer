//! Error types for the `#![no_std]` UR 2.0 and QR optical transport crate.

use core::fmt;

/// Errors returned by the UR 2.0 fountain encoder and bounded decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrError {
    /// The UR string did not start with `ur:` (case-insensitive) or lacked required path segments.
    MalformedUri,
    /// The UR type string is not in the supported Zcash FROST/PCZT allowlist.
    UnsupportedUrType,
    /// The UR payload or metadata violates configured STM32U585 bounded-memory DoS caps.
    LimitExceeded {
        /// Which bound was exceeded.
        kind: LimitKind,
        /// Actual observed value.
        actual: usize,
        /// Configured maximum permitted value.
        max: usize,
    },
    /// Invalid bytewords alphabet, length, or CRC-32 checksum.
    InvalidBytewordsOrCrc,
    /// Invalid CBOR structure inside a single-part or multi-part UR frame.
    InvalidCbor,
    /// Multipart sequence metadata (`seq_num-seq_len`) was malformed or zero.
    InvalidSequenceHeader,
    /// A subsequent frame disagreed with the active session's UR type, checksum, or fragment count.
    SessionMismatch,
    /// Underlying UR fountain codec rejected the part or failed reconstruction.
    FountainCodecError,
    /// Empty payload was supplied where non-empty data is required.
    EmptyPayload,
    /// Fragment size configuration was invalid (e.g. zero).
    InvalidFragmentSize,
}

/// Specific bounded-memory limit exceeded during UR parsing or decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitKind {
    /// Raw UR text string length exceeded `max_qr_string_bytes`.
    QrStringBytes,
    /// Decoded payload size exceeded `max_payload_bytes`.
    PayloadBytes,
    /// Single fountain fragment size exceeded `max_fragment_bytes`.
    FragmentBytes,
    /// Declared multipart sequence count (`seq_len`) exceeded `max_seq_len`.
    SequenceLen,
    /// Total frames accepted in one decoder session exceeded `max_fountain_frames`.
    FountainFrames,
    /// Estimated fountain decoder heap footprint exceeded `max_decoder_heap_bytes`.
    DecoderMemoryBytes,
}

impl fmt::Display for LimitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QrStringBytes => f.write_str("qr_string_bytes"),
            Self::PayloadBytes => f.write_str("payload_bytes"),
            Self::FragmentBytes => f.write_str("fragment_bytes"),
            Self::SequenceLen => f.write_str("sequence_len"),
            Self::FountainFrames => f.write_str("fountain_frames"),
            Self::DecoderMemoryBytes => f.write_str("decoder_memory_bytes"),
        }
    }
}

impl fmt::Display for UrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedUri => f.write_str("malformed UR URI"),
            Self::UnsupportedUrType => f.write_str("unsupported UR type"),
            Self::LimitExceeded { kind, actual, max } => {
                write!(f, "UR DoS limit exceeded ({kind}): {actual} > {max}")
            }
            Self::InvalidBytewordsOrCrc => f.write_str("invalid bytewords encoding or CRC32"),
            Self::InvalidCbor => f.write_str("invalid CBOR payload or multipart header"),
            Self::InvalidSequenceHeader => f.write_str("invalid UR multipart sequence header"),
            Self::SessionMismatch => f.write_str("UR frame mismatched active session metadata"),
            Self::FountainCodecError => f.write_str("UR fountain codec error"),
            Self::EmptyPayload => f.write_str("UR payload cannot be empty"),
            Self::InvalidFragmentSize => f.write_str("invalid UR fragment size"),
        }
    }
}

impl core::error::Error for UrError {}

/// Errors returned by the QR encoder or display renderer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrEncodeError {
    /// Payload exceeds the maximum capacity of the configured QR version / ECC level.
    DataTooLong,
    /// Target buffer dimensions are too small for the QR code plus quiet zone.
    BufferTooSmall,
    /// Invalid QR version bounds.
    InvalidVersion,
}

impl fmt::Display for QrEncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DataTooLong => f.write_str("data exceeds QR version capacity"),
            Self::BufferTooSmall => f.write_str("render buffer too small for QR and quiet zone"),
            Self::InvalidVersion => f.write_str("invalid QR version"),
        }
    }
}

impl core::error::Error for QrEncodeError {}

/// Errors returned by the pure-Rust `#![no_std]` QR pixel image decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrDecodeError {
    /// Image dimensions are zero, exceed configured pixel cap, or do not match buffer length.
    InvalidImageDimensions,
    /// Fewer than 3 valid QR finder patterns were detected in the image.
    FindersNotFound,
    /// Perspective homography matrix was singular or degenerate.
    PerspectiveTransformFailed,
    /// QR version estimated from geometry or decoded from version info is out of range (`1..=40`).
    UnsupportedVersion,
    /// Both copies of the 15-bit format information failed BCH(15,5) error correction.
    InvalidFormatInfo,
    /// Reed-Solomon GF(256) error correction failed (too many corrupted symbols).
    ReedSolomonFailed,
    /// Decoded QR bitstream had malformed segment mode, length, or truncated bits.
    InvalidBitstream,
    /// QR payload was not valid UTF-8 when text output was requested.
    InvalidUtf8,
}

impl fmt::Display for QrDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidImageDimensions => f.write_str("invalid grayscale image dimensions"),
            Self::FindersNotFound => f.write_str("QR finder patterns not found"),
            Self::PerspectiveTransformFailed => {
                f.write_str("failed to solve QR perspective homography")
            }
            Self::UnsupportedVersion => f.write_str("unsupported or invalid QR version"),
            Self::InvalidFormatInfo => f.write_str("corrupted QR format information"),
            Self::ReedSolomonFailed => f.write_str("Reed-Solomon error correction failed"),
            Self::InvalidBitstream => f.write_str("malformed QR data bitstream"),
            Self::InvalidUtf8 => f.write_str("QR payload is not valid UTF-8"),
        }
    }
}

impl core::error::Error for QrDecodeError {}

/// Unified transport error across optical QR decoding, QR encoding, and UR 2.0 reassembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// UR framing / fountain layer error.
    Ur(UrError),
    /// QR encoding / rendering error.
    QrEncode(QrEncodeError),
    /// QR pixel decoding error.
    QrDecode(QrDecodeError),
}

impl From<UrError> for TransportError {
    fn from(err: UrError) -> Self {
        Self::Ur(err)
    }
}

impl From<QrEncodeError> for TransportError {
    fn from(err: QrEncodeError) -> Self {
        Self::QrEncode(err)
    }
}

impl From<QrDecodeError> for TransportError {
    fn from(err: QrDecodeError) -> Self {
        Self::QrDecode(err)
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ur(e) => write!(f, "UR transport error: {e}"),
            Self::QrEncode(e) => write!(f, "QR encode error: {e}"),
            Self::QrDecode(e) => write!(f, "QR decode error: {e}"),
        }
    }
}

impl core::error::Error for TransportError {}
