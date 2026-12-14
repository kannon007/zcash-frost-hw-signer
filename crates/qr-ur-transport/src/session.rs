//! High-level air-gapped optical QR + UR 2.0 animated fountain sender & receiver sessions.

use alloc::string::String;
use alloc::vec::Vec;

use crate::error::TransportError;
use crate::qr_decoder::{QrDecoded, QrDecoder};
use crate::qr_encoder::{
    CAMERA_HEIGHT, CAMERA_WIDTH, GrayscaleRenderOptions, QrEcc, QrMatrix, QrRenderLayout,
};
use crate::ur_transport::{
    DecodeProgress, TransportLimits, UrEncoderConfig, UrEnvelope, UrFountainDecoder,
    UrFountainEncoder, UrType,
};

/// Configuration for [`QrUrSender`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QrSenderConfig {
    /// UR 2.0 fountain framing parameters.
    pub ur: UrEncoderConfig,
    /// QR Code error correction level.
    pub ecc: QrEcc,
    /// Maximum QR version permitted for display/camera density (`<= 20` recommended for QVGA).
    pub max_qr_version: u8,
    /// Bounded-memory safety limits.
    pub limits: TransportLimits,
}

impl Default for QrSenderConfig {
    fn default() -> Self {
        Self {
            ur: UrEncoderConfig::default(),
            ecc: QrEcc::Low,
            max_qr_version: 20,
            limits: TransportLimits::default(),
        }
    }
}

/// One animated QR frame produced by [`QrUrSender`].
#[derive(Debug, Clone)]
pub struct AnimatedQrFrame {
    /// Sequence index emitted by the fountain encoder (`1`-based).
    pub sequence_index: usize,
    /// Total source fragments (`1` for single-part URs).
    pub fragment_count: usize,
    /// Uppercase UR 2.0 string encoded inside `matrix`.
    pub ur_string: String,
    /// Encoded QR module matrix ready for ST7789 RGB565 or grayscale rasterization.
    pub matrix: QrMatrix,
}

/// Air-gapped animated QR sender turning typed Zcash payloads into a stream of QR matrices.
pub struct QrUrSender {
    encoder: UrFountainEncoder,
    ecc: QrEcc,
    max_qr_version: u8,
}

impl QrUrSender {
    /// Construct a new animated QR sender for `(ur_type, payload)`.
    pub fn new(
        ur_type: UrType,
        payload: &[u8],
        config: QrSenderConfig,
    ) -> Result<Self, TransportError> {
        let encoder = UrFountainEncoder::new(ur_type, payload, config.ur, config.limits)?;
        Ok(Self {
            encoder,
            ecc: config.ecc,
            max_qr_version: config.max_qr_version,
        })
    }

    /// UR type being transmitted.
    #[must_use]
    pub const fn ur_type(&self) -> UrType {
        self.encoder.ur_type()
    }

    /// Number of source fragments the payload was partitioned into.
    #[must_use]
    pub const fn fragment_count(&self) -> usize {
        self.encoder.fragment_count()
    }

    /// Emit the next animated QR frame (UR 2.0 string + encoded [`QrMatrix`]).
    pub fn next_frame(&mut self) -> Result<AnimatedQrFrame, TransportError> {
        let ur_string = self.encoder.next_part()?;
        let matrix = QrMatrix::encode_text(&ur_string, self.ecc, self.max_qr_version)?;
        Ok(AnimatedQrFrame {
            sequence_index: self.encoder.current_index(),
            fragment_count: self.encoder.fragment_count(),
            ur_string,
            matrix,
        })
    }

    /// Emit the next animated QR frame directly rendered into a `320x240` grayscale buffer.
    pub fn next_grayscale_320x240(
        &mut self,
        opts: &GrayscaleRenderOptions,
    ) -> Result<(AnimatedQrFrame, Vec<u8>), TransportError> {
        let frame = self.next_frame()?;
        let pixels = frame.matrix.render_grayscale_320x240(opts)?;
        Ok((frame, pixels))
    }

    /// Emit the next animated QR frame rendered into a caller-supplied RGB565 display buffer.
    pub fn next_rgb565(
        &mut self,
        width: usize,
        height: usize,
        quiet_zone: usize,
        fg: u16,
        bg: u16,
        out: &mut [u16],
    ) -> Result<(AnimatedQrFrame, QrRenderLayout), TransportError> {
        let frame = self.next_frame()?;
        let layout = frame
            .matrix
            .render_rgb565(width, height, quiet_zone, fg, bg, out)?;
        Ok((frame, layout))
    }
}

/// Result of feeding one scanned camera frame or UR string into [`QrUrReceiver`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiveStatus {
    /// Frame was valid; more fountain frames are still needed.
    InProgress(DecodeProgress),
    /// Full payload reconstructed, CBOR-validated, and CRC-verified.
    Complete(UrEnvelope),
}

/// Air-gapped optical QR receiver combining the `#![no_std]` pixel QR decoder with the
/// bounded-memory UR 2.0 Luby-transform fountain reassembler.
pub struct QrUrReceiver {
    qr_decoder: QrDecoder,
    ur_decoder: UrFountainDecoder,
}

impl Default for QrUrReceiver {
    fn default() -> Self {
        Self::new(TransportLimits::default())
    }
}

impl QrUrReceiver {
    /// Construct a new optical QR + UR receiver with STM32U585-safe `limits`.
    #[must_use]
    pub fn new(limits: TransportLimits) -> Self {
        Self {
            qr_decoder: QrDecoder::new(),
            ur_decoder: UrFountainDecoder::new(limits),
        }
    }

    /// Reset active UR fountain session state while retaining configured limits.
    pub fn reset(&mut self) {
        self.ur_decoder.reset();
    }

    /// Current UR decoding progress snapshot.
    #[must_use]
    pub fn progress(&self) -> DecodeProgress {
        self.ur_decoder.progress()
    }

    /// Decode a raw 8-bit grayscale camera image (`width * height` pixels) and feed the
    /// recovered UR string into the bounded fountain decoder.
    pub fn receive_grayscale_frame(
        &mut self,
        pixels: &[u8],
        width: usize,
        height: usize,
    ) -> Result<(QrDecoded, ReceiveStatus), TransportError> {
        let decoded = self.qr_decoder.decode_grayscale(pixels, width, height)?;
        let ur_text = decoded.as_str()?;
        let status = self.receive_ur_str(ur_text)?;
        Ok((decoded, status))
    }

    /// Convenience wrapper for standard `320x240` QVGA DCMI camera frames (`76,800` bytes).
    pub fn receive_qvga_frame(
        &mut self,
        pixels: &[u8],
    ) -> Result<(QrDecoded, ReceiveStatus), TransportError> {
        self.receive_grayscale_frame(pixels, CAMERA_WIDTH, CAMERA_HEIGHT)
    }

    /// Feed an already-decoded UR string directly into the bounded UR 2.0 fountain decoder.
    pub fn receive_ur_str(&mut self, ur_str: &str) -> Result<ReceiveStatus, TransportError> {
        let done = self.ur_decoder.receive(ur_str)?;
        if done {
            if let Some(envelope) = self.ur_decoder.take_envelope() {
                return Ok(ReceiveStatus::Complete(envelope));
            }
        }
        Ok(ReceiveStatus::InProgress(self.ur_decoder.progress()))
    }
}
