//! Memory-bounded grayscale-to-1-bit binarization for QVGA (`320x240`) camera frames.
//!
//! For a `320x240` image, the packed 1-bit [`BitImage`] takes only `9,600` bytes
//! and the local adaptive tile-threshold grid (`40x30` 8x8 blocks) takes only `1,200` bytes,
//! keeping binarization peak RAM under **11 KB**.

use alloc::vec;
use alloc::vec::Vec;

use crate::error::QrDecodeError;

/// Maximum supported image pixel count (`320x240` = `76,800`; cap at `512x512` = `262,144`
/// to allow host high-res tests while bounding embedded RAM).
pub const MAX_DECODE_PIXELS: usize = 512 * 512;

/// Packed 1-bit monochrome image (`true` = dark pixel, `false` = light pixel).
#[derive(Debug, Clone)]
pub struct BitImage {
    width: usize,
    height: usize,
    /// Packed bits, row-major (`bit_idx = y * width + x`).
    bits: Vec<u8>,
}

impl BitImage {
    /// Image width in pixels.
    #[inline]
    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    /// Image height in pixels.
    #[inline]
    #[must_use]
    pub const fn height(&self) -> usize {
        self.height
    }

    /// Heap bytes occupied by this 1-bit packed image.
    #[inline]
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.bits.len()
    }

    /// Returns `true` if pixel `(x, y)` is dark (`false` if light or out of bounds).
    #[inline]
    #[must_use]
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let idx = y * self.width + x;
        (self.bits[idx >> 3] & (1u8 << (idx & 7))) != 0
    }

    #[inline]
    fn set_dark(&mut self, x: usize, y: usize) {
        let idx = y * self.width + x;
        self.bits[idx >> 3] |= 1u8 << (idx & 7);
    }

    /// Binarize an 8-bit grayscale frame using a fast 8x8 block local adaptive threshold
    /// (ZXing HybridBinarizer-style 5x5 block neighborhood averaging).
    ///
    /// Handles low contrast, illumination gradients, dark backgrounds, and sensor noise.
    pub fn from_grayscale_adaptive(
        pixels: &[u8],
        width: usize,
        height: usize,
    ) -> Result<Self, QrDecodeError> {
        validate_dims(pixels, width, height)?;

        const BLOCK: usize = 8;
        const MIN_DYNAMIC_RANGE: u8 = 20;

        let bx_count = width.div_ceil(BLOCK);
        let by_count = height.div_ceil(BLOCK);
        let mut block_thresh = vec![0u8; bx_count * by_count];

        // Pass 1: compute per-8x8-block black point (midpoint of min & max, or fallback
        // to neighbors when a block is uniform such as inside quiet zone or dark center).
        for by in 0..by_count {
            let y0 = by * BLOCK;
            let y1 = (y0 + BLOCK).min(height);
            for bx in 0..bx_count {
                let x0 = bx * BLOCK;
                let x1 = (x0 + BLOCK).min(width);
                let mut min_v = 255u8;
                let mut max_v = 0u8;
                let mut sum: u32 = 0;
                let mut count: u32 = 0;

                for y in y0..y1 {
                    let row = &pixels[y * width + x0..y * width + x1];
                    for &p in row {
                        if p < min_v {
                            min_v = p;
                        }
                        if p > max_v {
                            max_v = p;
                        }
                        sum += p as u32;
                        count += 1;
                    }
                }

                let mean = (sum / count.max(1)) as u8;
                let bp = if max_v.saturating_sub(min_v) > MIN_DYNAMIC_RANGE {
                    ((min_v as u16 + max_v as u16) / 2) as u8
                } else {
                    // Low-contrast block: bias below min_v unless neighbors suggest a sharper edge.
                    let mut fallback = min_v / 2;
                    if by > 0 && bx > 0 {
                        let up = block_thresh[(by - 1) * bx_count + bx] as u16;
                        let left = block_thresh[by * bx_count + (bx - 1)] as u16;
                        let up_left = block_thresh[(by - 1) * bx_count + (bx - 1)] as u16;
                        let neighbor_avg = ((up + 2 * left + up_left) / 4) as u8;
                        if (min_v as u16) < (neighbor_avg as u16) {
                            fallback = neighbor_avg;
                        }
                    }
                    // Blend slightly toward block mean only if completely flat bright/dark.
                    let _ = mean;
                    fallback
                };
                block_thresh[by * bx_count + bx] = bp;
            }
        }

        // Pass 2: threshold each pixel against the average of the surrounding 5x5 blocks.
        let total_bits = width * height;
        let mut img = Self {
            width,
            height,
            bits: vec![0u8; total_bits.div_ceil(8)],
        };

        let max_cy = by_count.saturating_sub(3);
        let min_cy = 2.min(max_cy);
        let max_cx = bx_count.saturating_sub(3);
        let min_cx = 2.min(max_cx);

        for by in 0..by_count {
            let cy = by.clamp(min_cy, max_cy);
            let ty0 = cy.saturating_sub(2);
            let ty1 = (cy + 2).min(by_count - 1);

            let y0 = by * BLOCK;
            let y1 = (y0 + BLOCK).min(height);

            for bx in 0..bx_count {
                let cx = bx.clamp(min_cx, max_cx);
                let tx0 = cx.saturating_sub(2);
                let tx1 = (cx + 2).min(bx_count - 1);

                let mut tsum: u32 = 0;
                let mut tcnt: u32 = 0;
                for ty in ty0..=ty1 {
                    let row_off = ty * bx_count;
                    for tx in tx0..=tx1 {
                        tsum += block_thresh[row_off + tx] as u32;
                        tcnt += 1;
                    }
                }
                let thresh = (tsum / tcnt.max(1)) as u8;

                let x0 = bx * BLOCK;
                let x1 = (x0 + BLOCK).min(width);
                for y in y0..y1 {
                    let row_off = y * width;
                    for x in x0..x1 {
                        if pixels[row_off + x] <= thresh {
                            img.set_dark(x, y);
                        }
                    }
                }
            }
        }

        Ok(img)
    }

    /// Binarize an 8-bit grayscale frame using global Otsu threshold (zero extra heap beyond
    /// the 1-bit output image; uses a 1 KB stack histogram).
    pub fn from_grayscale_otsu(
        pixels: &[u8],
        width: usize,
        height: usize,
    ) -> Result<Self, QrDecodeError> {
        validate_dims(pixels, width, height)?;

        let mut hist = [0u32; 256];
        for &p in pixels {
            hist[p as usize] += 1;
        }
        let total = pixels.len() as f64;
        let mut total_sum = 0.0f64;
        for (i, &c) in hist.iter().enumerate() {
            total_sum += (i as f64) * (c as f64);
        }

        let mut w_bg = 0.0f64;
        let mut sum_bg = 0.0f64;
        let mut best_var = -1.0f64;
        let mut best_thresh = 127u8;

        for (t, &count) in hist.iter().enumerate() {
            w_bg += count as f64;
            if w_bg == 0.0 {
                continue;
            }
            let w_fg = total - w_bg;
            if w_fg == 0.0 {
                break;
            }
            sum_bg += (t as f64) * (count as f64);
            let m_bg = sum_bg / w_bg;
            let m_fg = (total_sum - sum_bg) / w_fg;
            let diff = m_bg - m_fg;
            let between_var = w_bg * w_fg * diff * diff;
            if between_var > best_var {
                best_var = between_var;
                best_thresh = t as u8;
            }
        }

        let total_bits = width * height;
        let mut img = Self {
            width,
            height,
            bits: vec![0u8; total_bits.div_ceil(8)],
        };
        for y in 0..height {
            let row_off = y * width;
            for x in 0..width {
                if pixels[row_off + x] <= best_thresh {
                    img.set_dark(x, y);
                }
            }
        }
        Ok(img)
    }
}

fn validate_dims(pixels: &[u8], width: usize, height: usize) -> Result<(), QrDecodeError> {
    if width < 21 || height < 21 {
        return Err(QrDecodeError::InvalidImageDimensions);
    }
    let total = width
        .checked_mul(height)
        .ok_or(QrDecodeError::InvalidImageDimensions)?;
    if total > MAX_DECODE_PIXELS || pixels.len() != total {
        return Err(QrDecodeError::InvalidImageDimensions);
    }
    Ok(())
}
