//! Pure-Rust `#![no_std] + alloc` ISO/IEC 18004 QR pixel image decoder.
//!
//! Designed specifically for STM32U585 QVGA (`320x240`, `76,800`-byte) grayscale camera frames:
//! - Zero C cross-compiler / `quirc` FFI fragility across Windows & `thumbv8m.main-none-eabihf`.
//! - Zero `unsafe` code (`#![forbid(unsafe_code)]`).
//! - Bounded working set: `~11 KB` binarization, `< 2 KB` finder clusters, `<= 4 KB` module grid,
//!   and stack-only RS(255) error correction -> total decoder RAM overhead `~20 KB`, keeping total
//!   working set including the `76.8 KB` camera framebuffer strictly `< 120 KB`.

pub mod binarize;
pub mod decode;
pub mod finder;
pub mod perspective;
pub mod reed_solomon;
pub mod tables;

use alloc::string::String;

use crate::error::QrDecodeError;
use crate::qr_decoder::binarize::BitImage;
use crate::qr_decoder::decode::{decode_grid, read_version_info};
use crate::qr_decoder::finder::{FinderTriplet, find_alignment_candidates, find_finder_triplets};
use crate::qr_decoder::perspective::Homography;
use crate::qr_decoder::tables::version_size;
use crate::qr_encoder::{CAMERA_FRAMEBUFFER_BYTES, CAMERA_HEIGHT, CAMERA_WIDTH, QrMatrix};

pub use crate::qr_decoder::decode::QrDecoded;

/// Static & peak dynamic RAM footprint budget report for `320x240` grayscale QR decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecoderMemoryBudget {
    /// Caller-owned `320x240` 8-bit grayscale DCMI camera framebuffer (`76,800` bytes).
    pub framebuffer_bytes: usize,
    /// Packed 1-bit binarized image (`320 * 240 / 8 = 9,600` bytes).
    pub bit_image_bytes: usize,
    /// Local adaptive 8x8 tile threshold table (`40 * 30 = 1,200` bytes).
    pub adaptive_tile_bytes: usize,
    /// Finder candidate buffer + sampled module grid + codeword extraction upper bound (V20).
    pub grid_and_codec_bytes: usize,
    /// Total peak working set (`framebuffer + decoder`), guaranteed `< 120 KB`.
    pub total_working_set_bytes: usize,
}

impl DecoderMemoryBudget {
    /// Analytical worst-case RAM budget for `320x240` grayscale frames up to QR Version 20.
    #[must_use]
    pub const fn qvga_320x240_v20() -> Self {
        let framebuffer_bytes = CAMERA_FRAMEBUFFER_BYTES; // 76,800
        let bit_image_bytes = (CAMERA_WIDTH * CAMERA_HEIGHT).div_ceil(8); // 9,600
        let adaptive_tile_bytes = CAMERA_WIDTH.div_ceil(8) * CAMERA_HEIGHT.div_ceil(8); // 1,200
        // 32 finder candidates (~512 B) + V20 97x97 BitGrid (1,177 B) + V20 codewords + data (~2,200 B)
        // + small alignment/sort scratch (~2 KB) <= 8,192 B.
        let grid_and_codec_bytes = 8_192;
        let total_working_set_bytes =
            framebuffer_bytes + bit_image_bytes + adaptive_tile_bytes + grid_and_codec_bytes;
        Self {
            framebuffer_bytes,
            bit_image_bytes,
            adaptive_tile_bytes,
            grid_and_codec_bytes,
            total_working_set_bytes,
        }
    }
}

/// Pure-Rust `#![no_std] + alloc` QR Code pixel decoder.
#[derive(Debug, Clone, Copy, Default)]
pub struct QrDecoder;

impl QrDecoder {
    /// Create a new stateless QR pixel decoder.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Return the analytical RAM footprint report for STM32U585 `320x240` operation.
    #[must_use]
    pub const fn memory_budget() -> DecoderMemoryBudget {
        DecoderMemoryBudget::qvga_320x240_v20()
    }

    /// Decode a QR symbol directly from an 8-bit grayscale pixel buffer (`width * height` bytes).
    ///
    /// Runs local adaptive thresholding first (handles uneven lighting, low contrast, and
    /// sensor noise), falling back to global Otsu thresholding if needed.
    pub fn decode_grayscale(
        &self,
        pixels: &[u8],
        width: usize,
        height: usize,
    ) -> Result<QrDecoded, QrDecodeError> {
        let adaptive_img = BitImage::from_grayscale_adaptive(pixels, width, height)?;
        let first_err = match decode_bit_image(&adaptive_img) {
            Ok(decoded) => return Ok(decoded),
            Err(err) => err,
        };
        drop(adaptive_img);

        let otsu_img = BitImage::from_grayscale_otsu(pixels, width, height)?;
        match decode_bit_image(&otsu_img) {
            Ok(decoded) => Ok(decoded),
            Err(_) => Err(first_err),
        }
    }

    /// Decode a QR symbol from an 8-bit grayscale pixel buffer and return its UTF-8 text.
    pub fn decode_grayscale_text(
        &self,
        pixels: &[u8],
        width: usize,
        height: usize,
    ) -> Result<String, QrDecodeError> {
        self.decode_grayscale(pixels, width, height)?.into_text()
    }

    /// Decode directly from a [`QrMatrix`] (useful for unit-testing ISO 18004 codec tables).
    pub fn decode_matrix(&self, matrix: &QrMatrix) -> Result<QrDecoded, QrDecodeError> {
        let size = matrix.size();
        let mut grid = perspective::BitGrid::new(size);
        for y in 0..size {
            for x in 0..size {
                if matrix.get_module(x, y) {
                    grid.set(x, y, true);
                }
            }
        }
        decode_grid(&grid, matrix.version())
    }
}

fn decode_bit_image(img: &BitImage) -> Result<QrDecoded, QrDecodeError> {
    let triplets = find_finder_triplets(img)?;
    let mut last_err = QrDecodeError::FindersNotFound;

    for triplet in &triplets {
        match decode_from_triplet(img, triplet) {
            Ok(decoded) => return Ok(decoded),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn decode_from_triplet(img: &BitImage, triplet: &FinderTriplet) -> Result<QrDecoded, QrDecodeError> {
    let est_ver = triplet.estimate_version();

    // Candidate version probe order: est, est-1, est+1, est-2, est+2.
    let mut candidates = [0u8; 6];
    let mut cand_len = 0usize;
    let offsets = [0i16, -1, 1, -2, 2];
    for &delta in &offsets {
        let v = (est_ver as i16) + delta;
        if (1..=40).contains(&v) {
            candidates[cand_len] = v as u8;
            cand_len += 1;
        }
    }

    // If geometric estimate suggests Version >= 6, also check Version Info Golay bits to
    // jump straight to the exact version if estimate was off by > 2 due to strong perspective.
    if est_ver >= 6 {
        let dim = version_size(est_ver);
        if let Ok(h) = Homography::from_affine_triplet(triplet, dim) {
            if let Ok(grid) = h.sample_grid(img, dim, 0.0, 0.0) {
                if let Some(golay_ver) = read_version_info(&grid) {
                    if !candidates[..cand_len].contains(&golay_ver) && cand_len < candidates.len() {
                        candidates[cand_len] = golay_ver;
                        cand_len += 1;
                    }
                }
            }
        }
    }

    let mut last_err = QrDecodeError::ReedSolomonFailed;

    for &ver in &candidates[..cand_len] {
        let dim = version_size(ver);

        // Strategy 1: 4-point projective homography via detected bottom-right alignment pattern.
        if ver >= 2 {
            for align in find_alignment_candidates(img, triplet, ver) {
                if let Ok(h) = Homography::from_triplet_and_alignment(triplet, align, dim) {
                    if let Ok(decoded) = try_sample_and_decode(img, &h, ver, dim) {
                        return Ok(decoded);
                    }
                }
            }
        }

        // Strategy 2: 3-point affine transform from the finder patterns.
        if let Ok(h) = Homography::from_affine_triplet(triplet, dim) {
            match try_sample_and_decode(img, &h, ver, dim) {
                Ok(decoded) => return Ok(decoded),
                Err(e) => last_err = e,
            }
        }
    }

    Err(last_err)
}

/// Try sampling at nominal center `(0.0, 0.0)` first, and if RS fails under sub-pixel tilt
/// or quantization drift, probe tiny `±0.18`-module shifts.
fn try_sample_and_decode(
    img: &BitImage,
    h: &Homography,
    ver: u8,
    dim: usize,
) -> Result<QrDecoded, QrDecodeError> {
    const SHIFTS: [(f64, f64); 5] = [
        (0.0, 0.0),
        (0.18, 0.0),
        (-0.18, 0.0),
        (0.0, 0.18),
        (0.0, -0.18),
    ];

    let mut last_err = QrDecodeError::ReedSolomonFailed;
    for &(su, sv) in &SHIFTS {
        let grid = h.sample_grid(img, dim, su, sv)?;
        match decode_grid(&grid, ver) {
            Ok(decoded) => return Ok(decoded),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}
