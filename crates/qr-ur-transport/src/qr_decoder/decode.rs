//! ISO/IEC 18004 QR Code grid decoding: format/version BCH, unmasking,
//! Reed-Solomon de-interleaving & error correction, and bitstream decoding.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::error::QrDecodeError;
use crate::qr_decoder::perspective::BitGrid;
use crate::qr_decoder::reed_solomon::correct_block;
use crate::qr_decoder::tables::{
    ALPHANUMERIC_CHARSET, FormatInfo, alignment_pattern_positions, block_layout, char_count_bits,
    decode_format_info, decode_version_info, num_raw_data_modules, version_size,
};
use crate::qr_encoder::QrEcc;

/// Successfully decoded QR symbol metadata and raw byte payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrDecoded {
    /// Decoded QR version (`1..=40`).
    pub version: u8,
    /// Decoded error correction level.
    pub ecc: QrEcc,
    /// Decoded mask pattern (`0..=7`).
    pub mask: u8,
    /// Total Reed-Solomon symbol errors corrected across all blocks.
    pub rs_errors_corrected: usize,
    /// Raw decoded payload bytes.
    pub bytes: Vec<u8>,
}

impl QrDecoded {
    /// Interpret the decoded QR payload as UTF-8 text (e.g. a UR 2.0 string).
    pub fn into_text(self) -> Result<String, QrDecodeError> {
        String::from_utf8(self.bytes).map_err(|_| QrDecodeError::InvalidUtf8)
    }

    /// Borrow the decoded QR payload as UTF-8 `&str`.
    pub fn as_str(&self) -> Result<&str, QrDecodeError> {
        core::str::from_utf8(&self.bytes).map_err(|_| QrDecodeError::InvalidUtf8)
    }
}

/// Read both copies of the 18-bit version info for symbols with `dim >= 45` (Version >= 7).
pub fn read_version_info(grid: &BitGrid) -> Option<u8> {
    let size = grid.size();
    if size < 45 {
        return None;
    }
    let mut copy1 = 0u32;
    let mut copy2 = 0u32;
    for i in 0..18usize {
        let a = size - 11 + (i % 3);
        let b = i / 3;
        if grid.get(a, b) {
            copy1 |= 1u32 << i;
        }
        if grid.get(b, a) {
            copy2 |= 1u32 << i;
        }
    }
    match (decode_version_info(copy1), decode_version_info(copy2)) {
        (Some((v1, d1)), Some((v2, d2))) => {
            if d1 <= d2 {
                Some(v1)
            } else {
                Some(v2)
            }
        }
        (Some((v, _)), None) | (None, Some((v, _))) => Some(v),
        (None, None) => None,
    }
}

/// Read and BCH(15,5)-decode both copies of format info from a sampled QR grid.
pub fn read_format_info(grid: &BitGrid) -> Result<FormatInfo, QrDecodeError> {
    let size = grid.size();
    if size < 21 {
        return Err(QrDecodeError::UnsupportedVersion);
    }

    let mut copy1 = 0u32;
    for i in 0..6usize {
        if grid.get(8, i) {
            copy1 |= 1u32 << i;
        }
    }
    if grid.get(8, 7) {
        copy1 |= 1u32 << 6;
    }
    if grid.get(8, 8) {
        copy1 |= 1u32 << 7;
    }
    if grid.get(7, 8) {
        copy1 |= 1u32 << 8;
    }
    for i in 9..15usize {
        if grid.get(14 - i, 8) {
            copy1 |= 1u32 << i;
        }
    }

    let mut copy2 = 0u32;
    for i in 0..8usize {
        if grid.get(size - 1 - i, 8) {
            copy2 |= 1u32 << i;
        }
    }
    for i in 8..15usize {
        if grid.get(8, size - 15 + i) {
            copy2 |= 1u32 << i;
        }
    }

    match (decode_format_info(copy1), decode_format_info(copy2)) {
        (Ok(f1), Ok(f2)) => Ok(if f1.bit_errors <= f2.bit_errors { f1 } else { f2 }),
        (Ok(f), Err(_)) | (Err(_), Ok(f)) => Ok(f),
        (Err(_), Err(_)) => Err(QrDecodeError::InvalidFormatInfo),
    }
}

/// Decode a sampled `N x N` [`BitGrid`] into verified QR payload bytes.
pub fn decode_grid(grid: &BitGrid, version: u8) -> Result<QrDecoded, QrDecodeError> {
    if !(1..=40).contains(&version) || grid.size() != version_size(version) {
        return Err(QrDecodeError::UnsupportedVersion);
    }

    let format = read_format_info(grid)?;
    let layout = block_layout(version, format.ecc)?;

    // 1. Extract unmasked raw codewords in ISO/IEC 18004 zigzag order.
    let raw_codewords = extract_codewords(grid, version, format.mask, layout.total_codewords)?;

    // 2. De-interleave RS blocks into a reusable 255-byte stack buffer and error-correct.
    let total_data_bytes =
        layout.short_data_len * layout.num_blocks + layout.num_long_blocks;
    let mut data_bytes = Vec::with_capacity(total_data_bytes);
    let mut rs_errors_corrected = 0usize;
    let mut block_buf = [0u8; 255];

    for b in 0..layout.num_blocks {
        let is_long = b >= layout.num_short_blocks;
        let data_len = layout.short_data_len + usize::from(is_long);
        let block_len = data_len + layout.ec_per_block;
        if block_len > 255 {
            return Err(QrDecodeError::UnsupportedVersion);
        }

        for i in 0..layout.short_data_len {
            block_buf[i] = raw_codewords[i * layout.num_blocks + b];
        }
        if is_long {
            block_buf[layout.short_data_len] =
                raw_codewords[layout.short_data_len * layout.num_blocks + (b - layout.num_short_blocks)];
        }
        for e in 0..layout.ec_per_block {
            block_buf[data_len + e] =
                raw_codewords[total_data_bytes + e * layout.num_blocks + b];
        }

        let corrected = correct_block(&mut block_buf[..block_len], layout.ec_per_block)?;
        rs_errors_corrected = rs_errors_corrected.saturating_add(corrected);
        data_bytes.extend_from_slice(&block_buf[..data_len]);
    }

    // 3. Parse ISO/IEC 18004 data segments (Numeric / Alphanumeric / Byte / ECI).
    let payload = decode_bitstream(&data_bytes, version)?;

    Ok(QrDecoded {
        version,
        ecc: format.ecc,
        mask: format.mask,
        rs_errors_corrected,
        bytes: payload,
    })
}

/// Evaluate ISO/IEC 18004 data mask `0..=7` at module coordinate `(x, y)`.
#[inline]
const fn mask_bit(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => ((x / 3) + (y / 2)).is_multiple_of(2),
        5 => ((x * y) % 2) + ((x * y) % 3) == 0,
        6 => (((x * y) % 2) + ((x * y) % 3)).is_multiple_of(2),
        _ => (((x + y) % 2) + ((x * y) % 3)).is_multiple_of(2),
    }
}

/// Determine whether module `(x, y)` is a fixed QR function module (excluded from data zigzag).
pub(crate) fn is_function_module(
    x: usize,
    y: usize,
    version: u8,
    size: usize,
    align_pos: &[u8],
) -> bool {
    // Finder patterns + separators + format information + dark module.
    if (y <= 8 && (x <= 8 || x >= size - 8)) || (x <= 8 && y >= size - 8) {
        return true;
    }
    // Timing patterns.
    if x == 6 || y == 6 {
        return true;
    }
    // Version information blocks (Version >= 7).
    if version >= 7 && ((x >= size - 11 && y < 6) || (x < 6 && y >= size - 11)) {
        return true;
    }
    // Alignment patterns (Version >= 2).
    for &ay_u8 in align_pos {
        let ay = ay_u8 as usize;
        if y.abs_diff(ay) > 2 {
            continue;
        }
        for &ax_u8 in align_pos {
            let ax = ax_u8 as usize;
            // Skip the three alignment slots that overlap finder patterns.
            if (ax == 6 && (ay == 6 || ay == size - 7)) || (ax == size - 7 && ay == 6) {
                continue;
            }
            if x.abs_diff(ax) <= 2 {
                return true;
            }
        }
    }
    false
}

fn extract_codewords(
    grid: &BitGrid,
    version: u8,
    mask: u8,
    total_codewords: usize,
) -> Result<Vec<u8>, QrDecodeError> {
    let size = grid.size();
    let (align_arr, align_len) = alignment_pattern_positions(version);
    let align_slice = &align_arr[..align_len];

    let total_bits = total_codewords * 8;
    let mut codewords = vec![0u8; total_codewords];
    let mut bit_idx = 0usize;

    let mut right = (size as i32) - 1;
    while right >= 1 {
        if right == 6 {
            right = 5;
        }
        let upward = ((right + 1) & 2) == 0;
        for vert in 0..size {
            let y = if upward { size - 1 - vert } else { vert };
            for j in 0..2i32 {
                let x = (right - j) as usize;
                if !is_function_module(x, y, version, size, align_slice) {
                    if bit_idx < total_bits {
                        let bit = grid.get(x, y) ^ mask_bit(mask, x, y);
                        if bit {
                            codewords[bit_idx >> 3] |= 1u8 << (7 - (bit_idx & 7));
                        }
                    }
                    bit_idx += 1;
                }
            }
        }
        right -= 2;
    }

    if bit_idx != num_raw_data_modules(version) {
        return Err(QrDecodeError::UnsupportedVersion);
    }
    Ok(codewords)
}

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    #[inline]
    const fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    #[inline]
    const fn remaining(&self) -> usize {
        self.data.len() * 8 - self.bit_pos
    }

    fn read_bits(&mut self, count: usize) -> Result<u32, QrDecodeError> {
        if count > 24 || count > self.remaining() {
            return Err(QrDecodeError::InvalidBitstream);
        }
        let mut val = 0u32;
        for _ in 0..count {
            let byte = self.data[self.bit_pos >> 3];
            let bit = (byte >> (7 - (self.bit_pos & 7))) & 1;
            val = (val << 1) | u32::from(bit);
            self.bit_pos += 1;
        }
        Ok(val)
    }
}

fn decode_bitstream(data: &[u8], version: u8) -> Result<Vec<u8>, QrDecodeError> {
    let mut reader = BitReader::new(data);
    let mut out = Vec::with_capacity(data.len());

    while reader.remaining() >= 4 {
        let mode = reader.read_bits(4)? as u8;
        match mode {
            // Terminator (0000)
            0b0000 => break,

            // Numeric (0001)
            0b0001 => {
                let mut count = reader.read_bits(char_count_bits(mode, version))? as usize;
                while count >= 3 {
                    let v = reader.read_bits(10)?;
                    if v >= 1000 {
                        return Err(QrDecodeError::InvalidBitstream);
                    }
                    out.push(b'0' + (v / 100) as u8);
                    out.push(b'0' + ((v / 10) % 10) as u8);
                    out.push(b'0' + (v % 10) as u8);
                    count -= 3;
                }
                if count == 2 {
                    let v = reader.read_bits(7)?;
                    if v >= 100 {
                        return Err(QrDecodeError::InvalidBitstream);
                    }
                    out.push(b'0' + (v / 10) as u8);
                    out.push(b'0' + (v % 10) as u8);
                } else if count == 1 {
                    let v = reader.read_bits(4)?;
                    if v >= 10 {
                        return Err(QrDecodeError::InvalidBitstream);
                    }
                    out.push(b'0' + v as u8);
                }
            }

            // Alphanumeric (0010) — primary high-density mode for uppercase UR 2.0 frames
            0b0010 => {
                let mut count = reader.read_bits(char_count_bits(mode, version))? as usize;
                while count >= 2 {
                    let v = reader.read_bits(11)? as usize;
                    let c1 = v / 45;
                    let c2 = v % 45;
                    if c1 >= 45 || c2 >= 45 {
                        return Err(QrDecodeError::InvalidBitstream);
                    }
                    out.push(ALPHANUMERIC_CHARSET[c1]);
                    out.push(ALPHANUMERIC_CHARSET[c2]);
                    count -= 2;
                }
                if count == 1 {
                    let v = reader.read_bits(6)? as usize;
                    if v >= 45 {
                        return Err(QrDecodeError::InvalidBitstream);
                    }
                    out.push(ALPHANUMERIC_CHARSET[v]);
                }
            }

            // Byte mode (0100)
            0b0100 => {
                let count = reader.read_bits(char_count_bits(mode, version))? as usize;
                if count * 8 > reader.remaining() {
                    return Err(QrDecodeError::InvalidBitstream);
                }
                for _ in 0..count {
                    out.push(reader.read_bits(8)? as u8);
                }
            }

            // ECI assignment header (0111)
            0b0111 => {
                let first = reader.read_bits(8)?;
                if (first & 0x80) == 0 {
                    // 1-byte ECI
                } else if (first & 0xC0) == 0x80 {
                    let _ = reader.read_bits(8)?;
                } else if (first & 0xE0) == 0xC0 {
                    let _ = reader.read_bits(16)?;
                } else {
                    return Err(QrDecodeError::InvalidBitstream);
                }
            }

            // FNC1 first position (0101)
            0b0101 => {}

            // FNC1 second position (1001)
            0b1001 => {
                let _ = reader.read_bits(8)?;
            }

            // Structured append (0011)
            0b0011 => {
                let _ = reader.read_bits(16)?;
            }

            // Unsupported/invalid segment mode
            _ => return Err(QrDecodeError::InvalidBitstream),
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_function_module_count_matches_iso18004_all_40_versions() {
        for v in 1..=40u8 {
            let size = version_size(v);
            let (align_arr, align_len) = alignment_pattern_positions(v);
            let align_slice = &align_arr[..align_len];
            let mut non_func = 0usize;
            for y in 0..size {
                for x in 0..size {
                    if !is_function_module(x, y, v, size, align_slice) {
                        non_func += 1;
                    }
                }
            }
            assert_eq!(
                non_func,
                num_raw_data_modules(v),
                "version {v} non-function module count mismatch"
            );
        }
    }
}
