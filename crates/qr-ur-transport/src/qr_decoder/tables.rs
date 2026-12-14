//! ISO/IEC 18004 QR Code Model 2 static lookup tables and BCH/Golay decoders.

use crate::error::QrDecodeError;
use crate::qr_encoder::QrEcc;

/// ECC codewords per Reed-Solomon block for `[ecc_ordinal][version]` (versions `1..=40`).
/// Ordinals: `0 = Low, 1 = Medium, 2 = Quartile, 3 = High`.
#[rustfmt::skip]
const EC_CODEWORDS_PER_BLOCK: [[u8; 40]; 4] = [
    // Low
    [ 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28,
     28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    // Medium
    [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26,
     26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
    // Quartile
    [13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30,
     28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    // High
    [17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28,
     30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];

/// Number of Reed-Solomon blocks for `[ecc_ordinal][version]` (versions `1..=40`).
#[rustfmt::skip]
const NUM_EC_BLOCKS: [[u8; 40]; 4] = [
    // Low
    [ 1,  1,  1,  1,  1,  2,  2,  2,  2,  4,  4,  4,  4,  4,  6,  6,  6,  6,  7,  8,
      8,  9,  9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
    // Medium
    [ 1,  1,  1,  2,  2,  4,  4,  4,  5,  5,  5,  8,  9,  9, 10, 10, 11, 13, 14, 16,
     17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
    // Quartile
    [ 1,  1,  2,  2,  4,  4,  6,  6,  8,  8,  8, 10, 12, 16, 12, 17, 16, 18, 21, 20,
     23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
    // High
    [ 1,  1,  2,  4,  4,  4,  5,  6,  8,  8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25,
     25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 69, 74, 77, 81],
];

/// ISO/IEC 18004 Alphanumeric mode character table (45 symbols).
pub const ALPHANUMERIC_CHARSET: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

/// Format information decoded from a QR symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatInfo {
    /// Error correction level.
    pub ecc: QrEcc,
    /// Mask pattern (`0..=7`).
    pub mask: u8,
    /// Hamming distance corrected during BCH(15,5) decoding (`0..=3`).
    pub bit_errors: u32,
}

/// Reed-Solomon block interleaving geometry for a `(version, ecc)` pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockLayout {
    /// Total raw codewords (data + ECC) in the symbol.
    pub total_codewords: usize,
    /// Total RS blocks (`num_short_blocks + num_long_blocks`).
    pub num_blocks: usize,
    /// Number of shorter RS blocks.
    pub num_short_blocks: usize,
    /// Number of longer RS blocks (`data_len = short_data_len + 1`).
    pub num_long_blocks: usize,
    /// Data codewords per short block.
    pub short_data_len: usize,
    /// ECC codewords per block (identical for short and long blocks).
    pub ec_per_block: usize,
}

/// Convert `QrEcc` to table index (`0..=3`).
#[inline]
pub const fn ecc_ordinal(ecc: QrEcc) -> usize {
    match ecc {
        QrEcc::Low => 0,
        QrEcc::Medium => 1,
        QrEcc::Quartile => 2,
        QrEcc::High => 3,
    }
}

/// Decode 2-bit ISO 18004 ECC indicator (`L=01, M=00, Q=11, H=10`).
#[inline]
pub const fn ecc_from_format_bits(bits: u8) -> QrEcc {
    match bits & 0b11 {
        0b01 => QrEcc::Low,
        0b00 => QrEcc::Medium,
        0b11 => QrEcc::Quartile,
        _ => QrEcc::High,
    }
}

/// Side length in modules for QR version `1..=40`.
#[inline]
pub const fn version_size(version: u8) -> usize {
    (version as usize) * 4 + 17
}

/// Compute alignment pattern coordinate list for `version` (`1..=40`).
/// Returns `(positions_array, count)` in ascending order.
pub fn alignment_pattern_positions(version: u8) -> ([u8; 7], usize) {
    let mut out = [0u8; 7];
    if version <= 1 || version > 40 {
        return (out, 0);
    }
    let size = version_size(version) as u8;
    let num_align = (version / 7 + 2) as usize;
    let step = if version == 32 {
        26u8
    } else {
        ((version as u16 * 4 + num_align as u16 * 2 + 1) / (num_align as u16 * 2 - 2) * 2) as u8
    };
    out[0] = 6;
    for i in 0..(num_align - 1) {
        out[num_align - 1 - i] = size - 7 - (i as u8) * step;
    }
    (out, num_align)
}

/// Total number of raw non-function data+ECC modules (including remainder bits) for `version`.
pub const fn num_raw_data_modules(version: u8) -> usize {
    let v = version as usize;
    let mut result = (16 * v + 128) * v + 64;
    if v >= 2 {
        let num_align = v / 7 + 2;
        result -= (25 * num_align - 10) * num_align - 55;
        if v >= 7 {
            result -= 36;
        }
    }
    result
}

/// Compute Reed-Solomon block layout for `version` (`1..=40`) and `ecc`.
pub fn block_layout(version: u8, ecc: QrEcc) -> Result<BlockLayout, QrDecodeError> {
    if !(1..=40).contains(&version) {
        return Err(QrDecodeError::UnsupportedVersion);
    }
    let ord = ecc_ordinal(ecc);
    let idx = (version - 1) as usize;
    let total_codewords = num_raw_data_modules(version) / 8;
    let ec_per_block = EC_CODEWORDS_PER_BLOCK[ord][idx] as usize;
    let num_blocks = NUM_EC_BLOCKS[ord][idx] as usize;
    if num_blocks == 0 || total_codewords / num_blocks <= ec_per_block {
        return Err(QrDecodeError::UnsupportedVersion);
    }
    let num_long_blocks = total_codewords % num_blocks;
    let num_short_blocks = num_blocks - num_long_blocks;
    let short_total = total_codewords / num_blocks;
    let short_data_len = short_total - ec_per_block;

    Ok(BlockLayout {
        total_codewords,
        num_blocks,
        num_short_blocks,
        num_long_blocks,
        short_data_len,
        ec_per_block,
    })
}

/// Compute exact 15-bit masked BCH(15,5) format codeword for 5-bit data (`0..32`).
#[inline]
const fn encode_format_bch(data5: u32) -> u32 {
    let mut rem = data5;
    let mut i = 0;
    while i < 10 {
        rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        i += 1;
    }
    ((data5 << 10) | rem) ^ 0x5412
}

/// Decode a raw 15-bit format info reading via nearest-codeword BCH(15,5) (corrects <= 3 bits).
pub fn decode_format_info(raw15: u32) -> Result<FormatInfo, QrDecodeError> {
    let masked = raw15 & 0x7FFF;
    let mut best_dist = u32::MAX;
    let mut best_data = 0u32;
    for data5 in 0..32u32 {
        let code = encode_format_bch(data5);
        let dist = (masked ^ code).count_ones();
        if dist < best_dist {
            best_dist = dist;
            best_data = data5;
            if dist == 0 {
                break;
            }
        }
    }
    if best_dist <= 3 {
        let ecc = ecc_from_format_bits(((best_data >> 3) & 0b11) as u8);
        let mask = (best_data & 0b111) as u8;
        Ok(FormatInfo {
            ecc,
            mask,
            bit_errors: best_dist,
        })
    } else {
        Err(QrDecodeError::InvalidFormatInfo)
    }
}

/// Compute exact 18-bit Golay(18,6) version codeword for version `7..=40`.
#[inline]
const fn encode_version_golay(ver: u32) -> u32 {
    let mut rem = ver;
    let mut i = 0;
    while i < 12 {
        rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
        i += 1;
    }
    (ver << 12) | rem
}

/// Decode a raw 18-bit version info reading via nearest-codeword Golay(18,6) (corrects <= 3 bits).
pub fn decode_version_info(raw18: u32) -> Option<(u8, u32)> {
    let masked = raw18 & 0x3_FFFF;
    let mut best_dist = u32::MAX;
    let mut best_ver = 0u8;
    for ver in 7..=40u32 {
        let code = encode_version_golay(ver);
        let dist = (masked ^ code).count_ones();
        if dist < best_dist {
            best_dist = dist;
            best_ver = ver as u8;
            if dist == 0 {
                break;
            }
        }
    }
    if best_dist <= 3 {
        Some((best_ver, best_dist))
    } else {
        None
    }
}

/// Character count indicator bit-width for ISO/IEC 18004 segment modes.
pub const fn char_count_bits(mode: u8, version: u8) -> usize {
    let tier = if version <= 9 {
        0
    } else if version <= 26 {
        1
    } else {
        2
    };
    match mode {
        0b0001 => [10, 12, 14][tier], // Numeric
        0b0010 => [9, 11, 13][tier],  // Alphanumeric
        0b0100 => [8, 16, 16][tier],  // Byte
        0b1000 => [8, 10, 12][tier],  // Kanji
        _ => 0,
    }
}
