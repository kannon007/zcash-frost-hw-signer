//! Reed-Solomon GF(256) error correction decoder (primitive polynomial `x^8+x^4+x^3+x^2+1 = 0x11D`).
//!
//! Uses stack-allocated fixed arrays (max ECC length in QR ISO/IEC 18004 is 30 codewords)
//! for zero heap allocation during error correction.

use crate::error::QrDecodeError;

/// Maximum ECC codewords in any single ISO/IEC 18004 QR Reed-Solomon block.
const MAX_EC_LEN: usize = 30;

/// Compile-time GF(256) exponential (`alpha^i`) and logarithm (`log_alpha(x)`) tables.
struct Gf256Tables {
    exp: [u8; 512],
    log: [u8; 256],
}

const GF: Gf256Tables = {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut x: u16 = 1;
    let mut i = 0;
    while i < 255 {
        exp[i] = x as u8;
        exp[i + 255] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if (x & 0x100) != 0 {
            x ^= 0x11D;
        }
        i += 1;
    }
    exp[510] = exp[0];
    exp[511] = exp[1];
    Gf256Tables { exp, log }
};

#[inline]
const fn gf_mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        GF.exp[GF.log[a as usize] as usize + GF.log[b as usize] as usize]
    }
}

#[inline]
const fn gf_div(a: u8, b: u8) -> u8 {
    if a == 0 {
        0
    } else {
        let diff = (GF.log[a as usize] as usize + 255) - (GF.log[b as usize] as usize);
        GF.exp[diff]
    }
}

#[inline]
const fn gf_pow_alpha(exp_idx: usize) -> u8 {
    GF.exp[exp_idx % 255]
}

/// Evaluate polynomial `cw[0]*x^{n-1} + ... + cw[n-1]` at `x` via Horner's method.
#[inline]
fn eval_codeword(cw: &[u8], x: u8) -> u8 {
    let mut acc = 0u8;
    for &b in cw {
        acc = gf_mul(acc, x) ^ b;
    }
    acc
}

/// Correct up to `ec_len / 2` symbol errors in-place inside a single QR RS block `cw`.
///
/// `cw` contains `data_len` data bytes followed by `ec_len` error-correction bytes
/// (`cw.len() <= 255`, `1 <= ec_len <= 30`). Returns the number of corrected symbols.
pub fn correct_block(cw: &mut [u8], ec_len: usize) -> Result<usize, QrDecodeError> {
    let n = cw.len();
    if n == 0 || n > 255 || ec_len == 0 || ec_len > MAX_EC_LEN || ec_len >= n {
        return Err(QrDecodeError::ReedSolomonFailed);
    }

    // 1. Compute syndromes S_j = R(alpha^j) for j = 0..ec_len.
    let mut syndromes = [0u8; MAX_EC_LEN];
    let mut has_error = false;
    for (j, slot) in syndromes.iter_mut().enumerate().take(ec_len) {
        let s = eval_codeword(cw, gf_pow_alpha(j));
        *slot = s;
        if s != 0 {
            has_error = true;
        }
    }
    if !has_error {
        return Ok(0);
    }

    // 2. Berlekamp-Massey algorithm to find error locator polynomial Lambda(x).
    let mut lambda = [0u8; MAX_EC_LEN + 1];
    let mut prev_lambda = [0u8; MAX_EC_LEN + 1];
    lambda[0] = 1;
    prev_lambda[0] = 1;
    let mut err_count = 0usize; // L
    let mut shift = 1usize; // m
    let mut prev_disc = 1u8; // b

    for k in 0..ec_len {
        // Discrepancy d = S_k + sum_{i=1..=L} lambda[i] * S_{k-i}
        let mut disc = syndromes[k];
        for i in 1..=err_count {
            disc ^= gf_mul(lambda[i], syndromes[k - i]);
        }

        if disc == 0 {
            shift += 1;
        } else {
            let saved = lambda;
            let coef = gf_div(disc, prev_disc);
            for i in 0..=(ec_len - shift) {
                lambda[i + shift] ^= gf_mul(coef, prev_lambda[i]);
            }
            if 2 * err_count <= k {
                err_count = k + 1 - err_count;
                prev_lambda = saved;
                prev_disc = disc;
                shift = 1;
            } else {
                shift += 1;
            }
        }
    }

    // Cannot correct more than floor(ec_len / 2) symbol errors.
    if err_count == 0 || err_count > ec_len / 2 {
        return Err(QrDecodeError::ReedSolomonFailed);
    }

    // 3. Chien search: find all error positions p in 0..n where Lambda(alpha^{-(n-1-p)}) == 0.
    let mut err_positions = [0usize; MAX_EC_LEN];
    let mut err_powers = [0usize; MAX_EC_LEN];
    let mut found = 0usize;

    for p in 0..n {
        let power = n - 1 - p;
        let x_inv = gf_pow_alpha((255 - (power % 255)) % 255);
        // Evaluate Lambda(x_inv) = sum_{i=0..=L} lambda[i] * x_inv^i
        let mut val = 0u8;
        let mut x_pow = 1u8;
        for &coeff in lambda.iter().take(err_count + 1) {
            val ^= gf_mul(coeff, x_pow);
            x_pow = gf_mul(x_pow, x_inv);
        }
        if val == 0 {
            if found >= err_count {
                return Err(QrDecodeError::ReedSolomonFailed);
            }
            err_positions[found] = p;
            err_powers[found] = power;
            found += 1;
        }
    }

    if found != err_count {
        return Err(QrDecodeError::ReedSolomonFailed);
    }

    // 4. Forney algorithm: compute Omega(x) = (S(x) * Lambda(x)) mod x^{ec_len}.
    let mut omega = [0u8; MAX_EC_LEN];
    for (i, slot) in omega.iter_mut().enumerate().take(ec_len) {
        let mut acc = 0u8;
        let max_j = i.min(err_count);
        for j in 0..=max_j {
            acc ^= gf_mul(lambda[j], syndromes[i - j]);
        }
        *slot = acc;
    }

    // Apply error magnitudes at each located symbol position.
    for idx in 0..found {
        let p = err_positions[idx];
        let power = err_powers[idx];
        let x_loc = gf_pow_alpha(power);
        let x_inv = gf_pow_alpha((255 - (power % 255)) % 255);

        // Evaluate Omega(x_inv).
        let mut omega_val = 0u8;
        let mut x_pow = 1u8;
        for &coeff in omega.iter().take(ec_len) {
            omega_val ^= gf_mul(coeff, x_pow);
            x_pow = gf_mul(x_pow, x_inv);
        }

        // Formal derivative Lambda'(x_inv) in GF(2^8): sum over odd i of lambda[i] * x_inv^{i-1}.
        let mut deriv_val = 0u8;
        let x_inv_sq = gf_mul(x_inv, x_inv);
        let mut even_pow = 1u8;
        let mut i = 1usize;
        while i <= err_count {
            deriv_val ^= gf_mul(lambda[i], even_pow);
            even_pow = gf_mul(even_pow, x_inv_sq);
            i += 2;
        }

        if deriv_val == 0 {
            return Err(QrDecodeError::ReedSolomonFailed);
        }

        // For generator roots starting at alpha^0, error magnitude Y = X * Omega(X^{-1}) / Lambda'(X^{-1}).
        let magnitude = gf_div(gf_mul(x_loc, omega_val), deriv_val);
        cw[p] ^= magnitude;
    }

    // 5. Mandatory post-correction syndrome verification to reject miscorrections.
    for j in 0..ec_len {
        if eval_codeword(cw, gf_pow_alpha(j)) != 0 {
            return Err(QrDecodeError::ReedSolomonFailed);
        }
    }

    Ok(found)
}
