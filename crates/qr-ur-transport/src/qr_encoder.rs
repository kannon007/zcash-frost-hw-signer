//! `#![no_std]` QR Code encoder (`qrcodegen-no-heap`) plus ST7789 `240x320` RGB565/1-bit
//! display renderers and `320x240` 8-bit grayscale virtual-camera rasterizer.

use alloc::vec;
use alloc::vec::Vec;

use qrcodegen_no_heap::{QrCode, QrCodeEcc, Version};

use crate::error::QrEncodeError;
use crate::math::{floor_to_i32, sin_cos_f32};

/// Default ST7789 IPS LCD width in pixels (portrait).
pub const ST7789_WIDTH: usize = 240;
/// Default ST7789 IPS LCD height in pixels (portrait).
pub const ST7789_HEIGHT: usize = 320;
/// Default QVGA camera frame width in pixels.
pub const CAMERA_WIDTH: usize = 320;
/// Default QVGA camera frame height in pixels.
pub const CAMERA_HEIGHT: usize = 240;
/// Exact byte size of a `320x240` 8-bit grayscale DCMI camera framebuffer (`76,800` bytes).
pub const CAMERA_FRAMEBUFFER_BYTES: usize = CAMERA_WIDTH * CAMERA_HEIGHT;

/// RGB565 black pixel.
pub const RGB565_BLACK: u16 = 0x0000;
/// RGB565 white pixel.
pub const RGB565_WHITE: u16 = 0xFFFF;

/// Stack workspace upper bound for common embedded QR versions (`<= 20`, 97x97 modules).
const STACK_MAX_VERSION: u8 = 20;
const STACK_BUF_LEN: usize = Version::new(STACK_MAX_VERSION).buffer_len();

/// QR Code error correction level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrEcc {
    /// ~7% codeword recovery (highest density for animated UR frames).
    Low,
    /// ~15% codeword recovery.
    Medium,
    /// ~25% codeword recovery.
    Quartile,
    /// ~30% codeword recovery.
    High,
}

impl QrEcc {
    #[inline]
    const fn to_qrcodegen(self) -> QrCodeEcc {
        match self {
            Self::Low => QrCodeEcc::Low,
            Self::Medium => QrCodeEcc::Medium,
            Self::Quartile => QrCodeEcc::Quartile,
            Self::High => QrCodeEcc::High,
        }
    }
}

/// Compact 1-bit packed QR module matrix (`dark = 1`, `light = 0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    version: u8,
    size: usize,
    /// Bit-packed modules in row-major order (`bit_idx = y * size + x`).
    bits: Vec<u8>,
}

impl QrMatrix {
    /// Encode a UTF-8 text string (automatically uses Numeric / Alphanumeric / Byte mode).
    ///
    /// Uses caller-stack zero-heap working buffers for `max_version <= 20`.
    pub fn encode_text(text: &str, ecc: QrEcc, max_version: u8) -> Result<Self, QrEncodeError> {
        if !(1..=40).contains(&max_version) {
            return Err(QrEncodeError::InvalidVersion);
        }
        let max_v = Version::new(max_version);
        if max_version <= STACK_MAX_VERSION {
            let mut temp = [0u8; STACK_BUF_LEN];
            let mut out = [0u8; STACK_BUF_LEN];
            let qr = QrCode::encode_text(
                text,
                &mut temp[..max_v.buffer_len()],
                &mut out[..max_v.buffer_len()],
                ecc.to_qrcodegen(),
                Version::MIN,
                max_v,
                None,
                true,
            )
            .map_err(|_| QrEncodeError::DataTooLong)?;
            Ok(Self::from_qrcode(&qr))
        } else {
            let len = max_v.buffer_len();
            let mut temp = vec![0u8; len];
            let mut out = vec![0u8; len];
            let qr = QrCode::encode_text(
                text,
                &mut temp,
                &mut out,
                ecc.to_qrcodegen(),
                Version::MIN,
                max_v,
                None,
                true,
            )
            .map_err(|_| QrEncodeError::DataTooLong)?;
            Ok(Self::from_qrcode(&qr))
        }
    }

    /// Encode arbitrary binary bytes (Byte mode).
    pub fn encode_bytes(data: &[u8], ecc: QrEcc, max_version: u8) -> Result<Self, QrEncodeError> {
        if !(1..=40).contains(&max_version) {
            return Err(QrEncodeError::InvalidVersion);
        }
        let max_v = Version::new(max_version);
        let buf_len = max_v.buffer_len();
        if data.len() > buf_len {
            return Err(QrEncodeError::DataTooLong);
        }
        if max_version <= STACK_MAX_VERSION {
            let mut data_and_temp = [0u8; STACK_BUF_LEN];
            let mut out = [0u8; STACK_BUF_LEN];
            data_and_temp[..data.len()].copy_from_slice(data);
            let qr = QrCode::encode_binary(
                &mut data_and_temp[..buf_len],
                data.len(),
                &mut out[..buf_len],
                ecc.to_qrcodegen(),
                Version::MIN,
                max_v,
                None,
                true,
            )
            .map_err(|_| QrEncodeError::DataTooLong)?;
            Ok(Self::from_qrcode(&qr))
        } else {
            let mut data_and_temp = vec![0u8; buf_len];
            let mut out = vec![0u8; buf_len];
            data_and_temp[..data.len()].copy_from_slice(data);
            let qr = QrCode::encode_binary(
                &mut data_and_temp,
                data.len(),
                &mut out,
                ecc.to_qrcodegen(),
                Version::MIN,
                max_v,
                None,
                true,
            )
            .map_err(|_| QrEncodeError::DataTooLong)?;
            Ok(Self::from_qrcode(&qr))
        }
    }

    fn from_qrcode(qr: &QrCode<'_>) -> Self {
        let size = qr.size().max(0) as usize;
        let version = qr.version().value();
        let total_bits = size.saturating_mul(size);
        let mut bits = vec![0u8; total_bits.div_ceil(8)];
        for y in 0..size {
            for x in 0..size {
                if qr.get_module(x as i32, y as i32) {
                    let idx = y * size + x;
                    bits[idx >> 3] |= 1u8 << (idx & 7);
                }
            }
        }
        Self {
            version,
            size,
            bits,
        }
    }

    /// QR version number (`1..=40`).
    #[must_use]
    pub const fn version(&self) -> u8 {
        self.version
    }

    /// Side length of the square QR symbol in modules (`version * 4 + 17`).
    #[must_use]
    pub const fn size(&self) -> usize {
        self.size
    }

    /// Returns `true` if module `(x, y)` is dark, or `false` if light or out of bounds.
    #[inline]
    #[must_use]
    pub fn get_module(&self, x: usize, y: usize) -> bool {
        if x >= self.size || y >= self.size {
            return false;
        }
        let idx = y * self.size + x;
        (self.bits[idx >> 3] & (1u8 << (idx & 7))) != 0
    }

    /// Compute the centered integer pixel layout for rendering inside `width x height`.
    pub fn compute_layout(
        &self,
        width: usize,
        height: usize,
        quiet_zone: usize,
    ) -> Result<QrRenderLayout, QrEncodeError> {
        let total_modules = self
            .size
            .checked_add(quiet_zone.saturating_mul(2))
            .ok_or(QrEncodeError::BufferTooSmall)?;
        if total_modules == 0 {
            return Err(QrEncodeError::BufferTooSmall);
        }
        let min_dim = width.min(height);
        let scale = min_dim / total_modules;
        if scale == 0 {
            return Err(QrEncodeError::BufferTooSmall);
        }
        let rendered_px = total_modules * scale;
        let origin_x = (width - rendered_px) / 2;
        let origin_y = (height - rendered_px) / 2;
        Ok(QrRenderLayout {
            width,
            height,
            scale,
            quiet_zone,
            origin_x,
            origin_y,
            rendered_px,
        })
    }

    /// Stream a single horizontal RGB565 scanline (`y`) for zero-framebuffer ST7789 DMA transfer.
    pub fn render_rgb565_scanline(
        &self,
        layout: &QrRenderLayout,
        y: usize,
        row_out: &mut [u16],
        fg: u16,
        bg: u16,
    ) {
        let len = row_out.len().min(layout.width);
        for px in &mut row_out[..len] {
            *px = bg;
        }
        let qr_start_y = layout.origin_y + layout.quiet_zone * layout.scale;
        let qr_end_y = qr_start_y + self.size * layout.scale;
        if y < qr_start_y || y >= qr_end_y {
            return;
        }
        let mod_y = (y - qr_start_y) / layout.scale;
        let qr_start_x = layout.origin_x + layout.quiet_zone * layout.scale;
        for mod_x in 0..self.size {
            if self.get_module(mod_x, mod_y) {
                let px_start = qr_start_x + mod_x * layout.scale;
                let px_end = (px_start + layout.scale).min(len);
                if px_start < px_end {
                    for px in &mut row_out[px_start..px_end] {
                        *px = fg;
                    }
                }
            }
        }
    }

    /// Render the QR matrix into an RGB565 framebuffer (e.g. `240x320` ST7789 display).
    pub fn render_rgb565(
        &self,
        width: usize,
        height: usize,
        quiet_zone: usize,
        fg: u16,
        bg: u16,
        out: &mut [u16],
    ) -> Result<QrRenderLayout, QrEncodeError> {
        let needed = width
            .checked_mul(height)
            .ok_or(QrEncodeError::BufferTooSmall)?;
        if out.len() < needed {
            return Err(QrEncodeError::BufferTooSmall);
        }
        let layout = self.compute_layout(width, height, quiet_zone)?;
        for y in 0..height {
            let row = &mut out[y * width..(y + 1) * width];
            self.render_rgb565_scanline(&layout, y, row, fg, bg);
        }
        Ok(layout)
    }

    /// Render the QR matrix into a packed 1-bit monochrome bitmap (`dark = 1`, MSB-first per byte).
    pub fn render_1bit(
        &self,
        width: usize,
        height: usize,
        quiet_zone: usize,
        out: &mut [u8],
    ) -> Result<QrRenderLayout, QrEncodeError> {
        let total_px = width
            .checked_mul(height)
            .ok_or(QrEncodeError::BufferTooSmall)?;
        let needed_bytes = total_px.div_ceil(8);
        if out.len() < needed_bytes {
            return Err(QrEncodeError::BufferTooSmall);
        }
        let layout = self.compute_layout(width, height, quiet_zone)?;
        for b in &mut out[..needed_bytes] {
            *b = 0;
        }
        let qr_start_x = layout.origin_x + layout.quiet_zone * layout.scale;
        let qr_start_y = layout.origin_y + layout.quiet_zone * layout.scale;
        for mod_y in 0..self.size {
            for mod_x in 0..self.size {
                if !self.get_module(mod_x, mod_y) {
                    continue;
                }
                for dy in 0..layout.scale {
                    let py = qr_start_y + mod_y * layout.scale + dy;
                    let row_base = py * width;
                    for dx in 0..layout.scale {
                        let px = qr_start_x + mod_x * layout.scale + dx;
                        let bit_idx = row_base + px;
                        out[bit_idx >> 3] |= 0x80u8 >> (bit_idx & 7);
                    }
                }
            }
        }
        Ok(layout)
    }

    /// Render the QR matrix into an 8-bit grayscale camera buffer with optional contrast scaling,
    /// rotation, perspective tilt, illumination gradient, and deterministic noise.
    pub fn render_grayscale(
        &self,
        width: usize,
        height: usize,
        opts: &GrayscaleRenderOptions,
        out: &mut [u8],
    ) -> Result<QrRenderLayout, QrEncodeError> {
        let needed = width
            .checked_mul(height)
            .ok_or(QrEncodeError::BufferTooSmall)?;
        if out.len() < needed {
            return Err(QrEncodeError::BufferTooSmall);
        }
        let layout = self.compute_layout(width, height, opts.quiet_zone)?;

        let cx = (width as f32) * 0.5 + (opts.offset_x as f32);
        let cy = (height as f32) * 0.5 + (opts.offset_y as f32);
        let rad = -opts.rotation_deg * (core::f32::consts::PI / 180.0);
        let (sin_a, cos_a) = sin_cos_f32(rad);

        let qr_half_px = (self.size as f32) * (layout.scale as f32) * 0.5;
        let total_half_px =
            ((self.size + opts.quiet_zone * 2) as f32) * (layout.scale as f32) * 0.5;
        let inv_scale = 1.0 / (layout.scale as f32);
        let inv_half_w = if width > 1 {
            2.0 / (width as f32)
        } else {
            0.0
        };
        let inv_half_h = if height > 1 {
            2.0 / (height as f32)
        } else {
            0.0
        };

        let mut rng = if opts.noise_seed == 0 {
            0x9E37_79B9_7F4A_7C15_u64
        } else {
            opts.noise_seed
        };

        for py in 0..height {
            let row_off = py * width;
            let dy_screen = (py as f32 + 0.5) - cy;
            for px in 0..width {
                let dx_screen = (px as f32 + 0.5) - cx;

                // Apply inverse perspective projection (screen -> camera-plane QR coords).
                let nx = dx_screen * inv_half_w;
                let ny = dy_screen * inv_half_h;
                let denom = 1.0 + opts.perspective_x * nx + opts.perspective_y * ny;
                let (ux, uy) = if denom > 0.15 {
                    let sx = dx_screen / denom;
                    let sy = dy_screen / denom;
                    (sx * cos_a - sy * sin_a, sx * sin_a + sy * cos_a)
                } else {
                    (total_half_px * 4.0, total_half_px * 4.0)
                };

                let base_luma = if ux >= -qr_half_px
                    && ux < qr_half_px
                    && uy >= -qr_half_px
                    && uy < qr_half_px
                {
                    let mx = floor_to_i32((ux + qr_half_px) * inv_scale);
                    let my = floor_to_i32((uy + qr_half_px) * inv_scale);
                    if mx >= 0
                        && my >= 0
                        && (mx as usize) < self.size
                        && (my as usize) < self.size
                        && self.get_module(mx as usize, my as usize)
                    {
                        opts.dark_luma
                    } else {
                        opts.light_luma
                    }
                } else if ux >= -total_half_px
                    && ux < total_half_px
                    && uy >= -total_half_px
                    && uy < total_half_px
                {
                    opts.light_luma
                } else {
                    opts.background_luma
                };

                let mut val = base_luma as i32;

                // Optional linear illumination gradient across X+Y.
                if opts.illumination_gradient != 0 {
                    let grad_f = ((px as f32) / (width as f32) - 0.5)
                        + 0.5 * ((py as f32) / (height as f32) - 0.5);
                    val += (grad_f * (opts.illumination_gradient as f32)) as i32;
                }

                // Optional deterministic xorshift64 pixel sensor noise.
                if opts.noise_amplitude > 0 {
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    let span = (opts.noise_amplitude as u64) * 2 + 1;
                    let delta = (rng % span) as i32 - (opts.noise_amplitude as i32);
                    val += delta;
                }

                out[row_off + px] = val.clamp(0, 255) as u8;
            }
        }

        Ok(layout)
    }

    /// Convenience helper rendering directly into a fresh `320x240` (`76,800`-byte) grayscale buffer.
    pub fn render_grayscale_320x240(
        &self,
        opts: &GrayscaleRenderOptions,
    ) -> Result<Vec<u8>, QrEncodeError> {
        let mut buf = vec![opts.background_luma; CAMERA_FRAMEBUFFER_BYTES];
        self.render_grayscale(CAMERA_WIDTH, CAMERA_HEIGHT, opts, &mut buf)?;
        Ok(buf)
    }
}

/// Geometry of a rendered QR code inside a pixel framebuffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QrRenderLayout {
    /// Target buffer width in pixels.
    pub width: usize,
    /// Target buffer height in pixels.
    pub height: usize,
    /// Integer pixel size of one QR module.
    pub scale: usize,
    /// Quiet zone width in modules around each side.
    pub quiet_zone: usize,
    /// Top-left X pixel coordinate of the quiet-zone box.
    pub origin_x: usize,
    /// Top-left Y pixel coordinate of the quiet-zone box.
    pub origin_y: usize,
    /// Total square pixel width including quiet zones.
    pub rendered_px: usize,
}

/// Realistic camera rendering parameters for `320x240` grayscale QR rasterization.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrayscaleRenderOptions {
    /// Quiet zone in modules (ISO/IEC 18004 recommends >= 4).
    pub quiet_zone: usize,
    /// Grayscale luma for dark modules (`0..=255`).
    pub dark_luma: u8,
    /// Grayscale luma for light modules & quiet zone (`0..=255`).
    pub light_luma: u8,
    /// Grayscale luma outside the quiet zone (`0..=255`).
    pub background_luma: u8,
    /// In-plane rotation in degrees (clockwise).
    pub rotation_deg: f32,
    /// Horizontal keystone perspective coefficient (`0.0` = orthographic).
    pub perspective_x: f32,
    /// Vertical keystone perspective coefficient (`0.0` = orthographic).
    pub perspective_y: f32,
    /// Linear illumination gradient magnitude across the frame (`-100..=100`).
    pub illumination_gradient: i16,
    /// Uniform random pixel noise half-amplitude (`0` = noiseless).
    pub noise_amplitude: u8,
    /// Deterministic PRNG seed for noise injection.
    pub noise_seed: u64,
    /// Horizontal pixel shift of the QR center.
    pub offset_x: i16,
    /// Vertical pixel shift of the QR center.
    pub offset_y: i16,
}

impl Default for GrayscaleRenderOptions {
    fn default() -> Self {
        Self {
            quiet_zone: 4,
            dark_luma: 18,
            light_luma: 238,
            background_luma: 224,
            rotation_deg: 0.0,
            perspective_x: 0.0,
            perspective_y: 0.0,
            illumination_gradient: 0,
            noise_amplitude: 0,
            noise_seed: 0x5A43_4153_485F_5152,
            offset_x: 0,
            offset_y: 0,
        }
    }
}
