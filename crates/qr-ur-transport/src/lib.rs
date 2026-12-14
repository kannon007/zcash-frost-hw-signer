//! `#![no_std] + alloc` Air-Gapped Animated QR & UR 2.0 Transport for the
//! Zcash Shielded FROST 2-of-3 Hardware Signer.
//!
//! # Architecture
//! - **UR 2.0 Fountain Transport** ([`ur_transport`]): Blockchain Commons `BCR-2020-005` /
//!   `BCR-2020-012` Bytewords + Luby-transform fountain codec with strict pre-allocation
//!   DoS / OOM bounds for STM32U585 (`786 KB` SRAM). Supports `zcash-pczt`, `zcash-frost-dkg`,
//!   `zcash-frost-r1`, `zcash-frost-r2`, and `zcash-fvk`.
//! - **Zero-Heap QR Encoder & Renderers** ([`qr_encoder`]): `qrcodegen-no-heap` module encoder
//!   plus zero-framebuffer ST7789 `240x320` RGB565 scanline streaming, 1-bit monochrome export,
//!   and `320x240` grayscale virtual camera simulation.
//! - **Pure-Rust `#![no_std]` Pixel QR Decoder** ([`qr_decoder`]): End-to-end ISO/IEC 18004
//!   pixel-buffer QR decoder (local adaptive 8x8 thresholding + Otsu fallback, `1:1:3:1:1` finder
//!   & alignment detection, 3x3 projective homography, BCH(15,5)/Golay(18,6) metadata recovery,
//!   and full GF(256) Berlekamp-Massey/Chien/Forney Reed-Solomon error correction) operating in
//!   `< 120 KB` total working set including the `76.8 KB` QVGA framebuffer.
//! - **Optical Session API** ([`session`]): High-level [`QrUrSender`] and [`QrUrReceiver`].

#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

extern crate alloc;

pub mod error;
pub mod math;
pub mod qr_decoder;
pub mod qr_encoder;
pub mod session;
pub mod ur_transport;

pub use error::{LimitKind, QrDecodeError, QrEncodeError, TransportError, UrError};
pub use qr_decoder::{DecoderMemoryBudget, QrDecoded, QrDecoder};
pub use qr_encoder::{
    CAMERA_FRAMEBUFFER_BYTES, CAMERA_HEIGHT, CAMERA_WIDTH, GrayscaleRenderOptions, QrEcc,
    QrMatrix, QrRenderLayout, RGB565_BLACK, RGB565_WHITE, ST7789_HEIGHT, ST7789_WIDTH,
};
pub use session::{AnimatedQrFrame, QrSenderConfig, QrUrReceiver, QrUrSender, ReceiveStatus};
pub use ur_transport::{
    DecodeProgress, TransportLimits, UrEncoderConfig, UrEnvelope, UrFountainDecoder,
    UrFountainEncoder, UrPayloadCodec, UrType,
};
