//! Bare-metal CMSDK APB UART0 driver for ARM MPS2-AN505 (Secure alias 0x5020_0000).
//!
//! Uses direct integer/hex output helpers to avoid pulling `core::fmt` formatting tables
//! into Cortex-M33 Flash.

use core::ptr::{read_volatile, write_volatile};

/// MPS2-AN505 CMSDK UART0 base address in Secure world (aliased from 0x4020_0000).
const UART0_BASE: usize = 0x5020_0000;
const UART_DATA: usize = UART0_BASE;
const UART_STATE: usize = UART0_BASE + 0x04;
const UART_CTRL: usize = UART0_BASE + 0x08;
const UART_BAUDDIV: usize = UART0_BASE + 0x10;

const STATE_TX_FULL: u32 = 1 << 0;
const CTRL_TX_ENABLE: u32 = 1 << 0;

pub struct CmsdkUart0;

impl CmsdkUart0 {
    pub fn init() {
        // SAFETY: UART0 MMIO registers exist at 0x5020_0000 on MPS2-AN505 in Secure state.
        unsafe {
            write_volatile(UART_BAUDDIV as *mut u32, 16);
            write_volatile(UART_CTRL as *mut u32, CTRL_TX_ENABLE);
        }
    }

    #[inline(never)]
    pub fn write_byte(byte: u8) {
        // SAFETY: Polling TX full status bit and writing DATA register on MPS2-AN505 UART0.
        unsafe {
            while (read_volatile(UART_STATE as *const u32) & STATE_TX_FULL) != 0 {
                core::hint::spin_loop();
            }
            write_volatile(UART_DATA as *mut u32, u32::from(byte));
        }
    }

    #[inline(never)]
    pub fn write_str(s: &str) {
        for b in s.bytes() {
            if b == b'\n' {
                Self::write_byte(b'\r');
            }
            Self::write_byte(b);
        }
    }

    #[inline(never)]
    pub fn writeln(s: &str) {
        Self::write_str(s);
        Self::write_byte(b'\r');
        Self::write_byte(b'\n');
    }

    #[inline(never)]
    pub fn write_usize(mut val: usize) {
        let mut buf = [0u8; 20];
        let mut idx = 0usize;
        if val == 0 {
            Self::write_byte(b'0');
            return;
        }
        while val > 0 {
            buf[idx] = b'0' + (val % 10) as u8;
            val /= 10;
            idx += 1;
        }
        while idx > 0 {
            idx -= 1;
            Self::write_byte(buf[idx]);
        }
    }

    #[inline(never)]
    pub fn write_hex_u32(val: u32) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        Self::write_str("0x");
        for shift in (0..8).rev() {
            let nib = ((val >> (shift * 4)) & 0x0F) as usize;
            Self::write_byte(HEX[nib]);
        }
    }

    #[inline(never)]
    pub fn write_hex_bytes(bytes: &[u8]) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for &b in bytes {
            Self::write_byte(HEX[(b >> 4) as usize]);
            Self::write_byte(HEX[(b & 0x0F) as usize]);
        }
    }
}
