//! Minimal zero-dependency `#![no_std]` floating-point helpers.
//!
//! Avoids pulling in `std` or `libm` for the handful of scalar math operations
//! needed by QR finder geometry and perspective homography on Cortex-M33.

/// Absolute value of an `f32`.
#[inline]
pub fn abs_f32(x: f32) -> f32 {
    if x < 0.0 {
        -x
    } else {
        x
    }
}

/// Absolute value of an `f64`.
#[inline]
pub fn abs_f64(x: f64) -> f64 {
    if x < 0.0 {
        -x
    } else {
        x
    }
}

/// Floor of an `f32` to `i32`, saturating on out-of-range inputs.
#[inline]
pub fn floor_to_i32(x: f32) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    let truncated = x as i32;
    if (truncated as f32) > x {
        truncated.saturating_sub(1)
    } else {
        truncated
    }
}

/// Round an `f32` to the nearest `i32` (half away from zero).
#[inline]
pub fn round_to_i32(x: f32) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    if x >= 0.0 {
        (x + 0.5) as i32
    } else {
        (x - 0.5) as i32
    }
}

/// Square root of a non-negative `f64` via Newton-Raphson iteration.
pub fn sqrt_f64(x: f64) -> f64 {
    if !x.is_finite() || x <= 0.0 {
        return 0.0;
    }
    // Bit-level initial estimate (half exponent) guarantees rapid convergence
    // across the full f64 dynamic range within 6 Newton-Raphson steps.
    let bits = x.to_bits();
    let approx_bits = ((bits >> 1) + (0x3ff0_0000_0000_0000_u64 >> 1)) & 0x7fff_ffff_ffff_ffff;
    let mut g = f64::from_bits(approx_bits);
    if g == 0.0 || !g.is_finite() {
        g = x;
    }
    for _ in 0..8 {
        g = 0.5 * (g + x / g);
    }
    g
}

/// Square root of a non-negative `f32`.
#[inline]
pub fn sqrt_f32(x: f32) -> f32 {
    sqrt_f64(x as f64) as f32
}

/// Sine and cosine of an angle in radians (accurate to < 1e-6 for test transforms).
pub fn sin_cos_f32(radians: f32) -> (f32, f32) {
    const PI: f64 = core::f64::consts::PI;
    const TWO_PI: f64 = 2.0 * PI;
    let mut x = radians as f64;
    // Range-reduce to [-pi, pi].
    x -= ((x + PI) / TWO_PI) as i64 as f64 * TWO_PI;
    if x > PI {
        x -= TWO_PI;
    } else if x < -PI {
        x += TWO_PI;
    }
    // Fold into [-pi/2, pi/2] for fast Taylor convergence.
    let cos_sign = if x > PI * 0.5 {
        x = PI - x;
        -1.0
    } else if x < -PI * 0.5 {
        x = -PI - x;
        -1.0
    } else {
        1.0
    };
    let x2 = x * x;
    let sin_val = x
        * (1.0
            - x2 / 6.0
                * (1.0
                    - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0 * (1.0 - x2 / 110.0)))));
    let cos_val = cos_sign
        * (1.0
            - x2 / 2.0
                * (1.0
                    - x2 / 12.0 * (1.0 - x2 / 30.0 * (1.0 - x2 / 56.0 * (1.0 - x2 / 90.0)))));
    (sin_val as f32, cos_val as f32)
}
