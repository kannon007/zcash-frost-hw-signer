//! Projective 3x3 homography solver and packed QR module-grid sampler.

use alloc::vec;
use alloc::vec::Vec;

use crate::error::QrDecodeError;
use crate::math::{abs_f64, floor_to_i32};
use crate::qr_decoder::binarize::BitImage;
use crate::qr_decoder::finder::FinderTriplet;

/// Packed `N x N` sampled QR module grid (`true` = dark, `false` = light).
#[derive(Debug, Clone)]
pub struct BitGrid {
    size: usize,
    bits: Vec<u8>,
}

impl BitGrid {
    /// Allocate an empty `size x size` grid (`<= 3,917` bytes even for Version 40).
    #[must_use]
    pub fn new(size: usize) -> Self {
        let total = size.saturating_mul(size);
        Self {
            size,
            bits: vec![0u8; total.div_ceil(8)],
        }
    }

    /// Grid side length `N = 4 * version + 17`.
    #[inline]
    #[must_use]
    pub const fn size(&self) -> usize {
        self.size
    }

    /// Returns `true` if module `(x, y)` is dark.
    #[inline]
    #[must_use]
    pub fn get(&self, x: usize, y: usize) -> bool {
        if x >= self.size || y >= self.size {
            return false;
        }
        let idx = y * self.size + x;
        (self.bits[idx >> 3] & (1u8 << (idx & 7))) != 0
    }

    /// Set module `(x, y)` dark/light.
    #[inline]
    pub fn set(&mut self, x: usize, y: usize, dark: bool) {
        if x >= self.size || y >= self.size {
            return;
        }
        let idx = y * self.size + x;
        let mask = 1u8 << (idx & 7);
        if dark {
            self.bits[idx >> 3] |= mask;
        } else {
            self.bits[idx >> 3] &= !mask;
        }
    }
}

/// 3x3 projective transformation mapping QR module coordinates `(u, v)` to image pixels `(x, y)`.
#[derive(Debug, Clone, Copy)]
pub struct Homography {
    h: [f64; 9],
}

impl Homography {
    /// Build a projective homography from 4 source->destination point correspondences
    /// using partial-pivoting Gaussian elimination on an 8x8 linear system.
    pub fn from_quad(src: [(f64, f64); 4], dst: [(f64, f64); 4]) -> Result<Self, QrDecodeError> {
        let mut a = [[0.0f64; 9]; 8];
        for i in 0..4 {
            let (u, v) = src[i];
            let (x, y) = dst[i];
            a[2 * i] = [u, v, 1.0, 0.0, 0.0, 0.0, -u * x, -v * x, x];
            a[2 * i + 1] = [0.0, 0.0, 0.0, u, v, 1.0, -u * y, -v * y, y];
        }

        // Gaussian elimination with partial pivoting.
        for col in 0..8 {
            let mut pivot_row = col;
            let mut max_val = abs_f64(a[col][col]);
            for (r, row) in a.iter().enumerate().skip(col + 1) {
                let val = abs_f64(row[col]);
                if val > max_val {
                    max_val = val;
                    pivot_row = r;
                }
            }
            if max_val < 1e-10 {
                return Err(QrDecodeError::PerspectiveTransformFailed);
            }
            if pivot_row != col {
                a.swap(col, pivot_row);
            }

            let pivot = a[col][col];
            for entry in &mut a[col][col..=8] {
                *entry /= pivot;
            }
            for r in 0..8 {
                if r == col {
                    continue;
                }
                let factor = a[r][col];
                if abs_f64(factor) > 1e-15 {
                    let pivot_row_vals = a[col];
                    for (dst_cell, &src_cell) in a[r][col..=8].iter_mut().zip(&pivot_row_vals[col..=8]) {
                        *dst_cell -= factor * src_cell;
                    }
                }
            }
        }

        Ok(Self {
            h: [
                a[0][8], a[1][8], a[2][8], a[3][8], a[4][8], a[5][8], a[6][8], a[7][8], 1.0,
            ],
        })
    }

    /// Build an affine transform (projective with `h6 = h7 = 0`) from the 3 finder patterns.
    pub fn from_affine_triplet(triplet: &FinderTriplet, dim: usize) -> Result<Self, QrDecodeError> {
        let span = (dim as f64) - 7.0;
        if span <= 0.0 {
            return Err(QrDecodeError::UnsupportedVersion);
        }
        let tl = (triplet.top_left.x as f64, triplet.top_left.y as f64);
        let tr = (triplet.top_right.x as f64, triplet.top_right.y as f64);
        let bl = (triplet.bottom_left.x as f64, triplet.bottom_left.y as f64);
        // Synthetic 4th corner by parallelogram rule.
        let br = (tr.0 + bl.0 - tl.0, tr.1 + bl.1 - tl.1);
        let max_c = (dim as f64) - 3.5;
        Self::from_quad(
            [(3.5, 3.5), (max_c, 3.5), (3.5, max_c), (max_c, max_c)],
            [tl, tr, bl, br],
        )
    }

    /// Build a 4-point projective homography using the 3 finders plus the bottom-right
    /// alignment pattern center at `(dim - 6.5, dim - 6.5)`.
    pub fn from_triplet_and_alignment(
        triplet: &FinderTriplet,
        alignment: (f32, f32),
        dim: usize,
    ) -> Result<Self, QrDecodeError> {
        if dim < 25 {
            return Self::from_affine_triplet(triplet, dim);
        }
        let max_c = (dim as f64) - 3.5;
        let align_c = (dim as f64) - 6.5;
        Self::from_quad(
            [(3.5, 3.5), (max_c, 3.5), (3.5, max_c), (align_c, align_c)],
            [
                (triplet.top_left.x as f64, triplet.top_left.y as f64),
                (triplet.top_right.x as f64, triplet.top_right.y as f64),
                (triplet.bottom_left.x as f64, triplet.bottom_left.y as f64),
                (alignment.0 as f64, alignment.1 as f64),
            ],
        )
    }

    /// Map QR module coordinate `(u, v)` to pixel coordinate `(x, y)`.
    #[inline]
    #[must_use]
    pub fn map(&self, u: f64, v: f64) -> Option<(f32, f32)> {
        let w = self.h[6] * u + self.h[7] * v + self.h[8];
        if abs_f64(w) < 1e-9 {
            return None;
        }
        let x = (self.h[0] * u + self.h[1] * v + self.h[2]) / w;
        let y = (self.h[3] * u + self.h[4] * v + self.h[5]) / w;
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        Some((x as f32, y as f32))
    }

    /// Sample an `N x N` QR module grid from `img`, optionally using sub-pixel offsets.
    pub fn sample_grid(
        &self,
        img: &BitImage,
        dim: usize,
        shift_u: f64,
        shift_v: f64,
    ) -> Result<BitGrid, QrDecodeError> {
        let mut grid = BitGrid::new(dim);
        let w = img.width() as i32;
        let h = img.height() as i32;
        for row in 0..dim {
            let v = (row as f64) + 0.5 + shift_v;
            for col in 0..dim {
                let u = (col as f64) + 0.5 + shift_u;
                let (px, py) = self
                    .map(u, v)
                    .ok_or(QrDecodeError::PerspectiveTransformFailed)?;
                let ix = floor_to_i32(px);
                let iy = floor_to_i32(py);
                if ix >= 0 && iy >= 0 && ix < w && iy < h && img.is_dark(ix as usize, iy as usize) {
                    grid.set(col, row, true);
                }
            }
        }
        Ok(grid)
    }
}
