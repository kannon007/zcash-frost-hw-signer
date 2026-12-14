//! Bounded embedded heap allocator with exact live & peak allocation telemetry.

use core::alloc::{GlobalAlloc, Layout};
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicUsize, Ordering};
use embedded_alloc::LlffHeap;

/// Hard upper bound for heap arena inside STM32U585 SRAM.
/// Kept conservative (224 KiB) so total RAM (static + heap + stack) stays well under 380 KiB.
pub const HEAP_CAPACITY: usize = 224 * 1024;

static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_CAPACITY] = [MaybeUninit::uninit(); HEAP_CAPACITY];

pub struct TrackingAllocator {
    inner: LlffHeap,
    current_bytes: AtomicUsize,
    peak_bytes: AtomicUsize,
    alloc_ops: AtomicUsize,
    dealloc_ops: AtomicUsize,
}

#[derive(Clone, Copy, Debug)]
pub struct HeapStats {
    pub capacity_bytes: usize,
    pub current_bytes: usize,
    pub peak_bytes: usize,
    pub alloc_ops: usize,
    pub dealloc_ops: usize,
}

impl TrackingAllocator {
    pub const fn empty() -> Self {
        Self {
            inner: LlffHeap::empty(),
            current_bytes: AtomicUsize::new(0),
            peak_bytes: AtomicUsize::new(0),
            alloc_ops: AtomicUsize::new(0),
            dealloc_ops: AtomicUsize::new(0),
        }
    }

    /// Initialize the bounded heap arena. Must be called exactly once before any heap allocation.
    pub unsafe fn init(&self) {
        let start = core::ptr::addr_of_mut!(HEAP_MEM) as usize;
        self.inner.init(start, HEAP_CAPACITY);
    }

    pub fn stats(&self) -> HeapStats {
        HeapStats {
            capacity_bytes: HEAP_CAPACITY,
            current_bytes: self.current_bytes.load(Ordering::SeqCst),
            peak_bytes: self.peak_bytes.load(Ordering::SeqCst),
            alloc_ops: self.alloc_ops.load(Ordering::SeqCst),
            dealloc_ops: self.dealloc_ops.load(Ordering::SeqCst),
        }
    }
}

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = self.inner.alloc(layout);
        if !ptr.is_null() {
            let now = self.current_bytes.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
            self.alloc_ops.fetch_add(1, Ordering::SeqCst);
            let mut prev = self.peak_bytes.load(Ordering::SeqCst);
            while now > prev {
                match self.peak_bytes.compare_exchange_weak(
                    prev,
                    now,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                ) {
                    Ok(_) => break,
                    Err(actual) => prev = actual,
                }
            }
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.inner.dealloc(ptr, layout);
        self.current_bytes.fetch_sub(layout.size(), Ordering::SeqCst);
        self.dealloc_ops.fetch_add(1, Ordering::SeqCst);
    }
}
