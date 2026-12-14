//! Cortex-M33 hardware stack watermark measurement via 0xA5A5_A5A5 stack painting.

use core::ptr::{read_volatile, write_volatile};

const STACK_CANARY: u32 = 0xA5A5_A5A5;
const SP_GUARD_BYTES: usize = 512;

extern "C" {
    static mut __sdata: u32;
    static mut __ebss: u32;
    static _stack_start: u32;
}

#[derive(Clone, Copy, Debug)]
pub struct MemoryMapStats {
    pub ram_origin: usize,
    pub stack_top: usize,
    pub ebss_addr: usize,
    /// Total static `.data + .bss` including the static heap backing array.
    pub static_data_bss_total: usize,
    /// Available stack ceiling between `__ebss` and `_stack_start`.
    pub stack_region_capacity: usize,
}

pub fn memory_map_stats() -> MemoryMapStats {
    let ram_origin = core::ptr::addr_of!(__sdata) as usize;
    let ebss_addr = core::ptr::addr_of!(__ebss) as usize;
    let stack_top = core::ptr::addr_of!(_stack_start) as usize;
    MemoryMapStats {
        ram_origin,
        stack_top,
        ebss_addr,
        static_data_bss_total: ebss_addr.saturating_sub(ram_origin),
        stack_region_capacity: stack_top.saturating_sub(ebss_addr),
    }
}

/// Paint the unused stack region from `__ebss` up to `(MSP - SP_GUARD_BYTES)` with `0xA5A5_A5A5`.
/// Must be called early in `main()` before invoking heavy cryptographic / QR workloads.
#[inline(never)]
pub fn paint_stack() -> usize {
    let sp = cortex_m::register::msp::read() as usize;
    let start = ((core::ptr::addr_of!(__ebss) as usize) + 3) & !3;
    let end = sp.saturating_sub(SP_GUARD_BYTES) & !3;
    if end <= start {
        return 0;
    }
    let mut addr = start;
    while addr < end {
        // SAFETY: `[start, end)` lies strictly between `__ebss` and the active stack pointer.
        unsafe {
            write_volatile(addr as *mut u32, STACK_CANARY);
        }
        addr += 4;
    }
    end - start
}

/// Scan upward from `__ebss` to locate the lowest word overwritten by stack growth.
/// Returns exact peak stack bytes consumed (`stack_top - lowest_touched_addr`).
#[inline(never)]
pub fn measure_peak_stack_bytes() -> usize {
    let start = ((core::ptr::addr_of!(__ebss) as usize) + 3) & !3;
    let stack_top = core::ptr::addr_of!(_stack_start) as usize;
    let mut addr = start;
    while addr < stack_top {
        // SAFETY: Scanning valid RAM region `[start, stack_top)`.
        let word = unsafe { read_volatile(addr as *const u32) };
        if word != STACK_CANARY {
            return stack_top.saturating_sub(addr);
        }
        addr += 4;
    }
    0
}
