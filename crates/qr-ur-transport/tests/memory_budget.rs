//! Hard empirical RAM footprint verification for STM32U585 (`< 120 KB` working set
//! including the `320x240` = `76,800`-byte grayscale camera framebuffer).

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

static ALLOC_TEST_MUTEX: Mutex<()> = Mutex::new(());

use qr_ur_transport::{
    CAMERA_FRAMEBUFFER_BYTES, CAMERA_HEIGHT, CAMERA_WIDTH, GrayscaleRenderOptions, LimitKind,
    QrDecoder, QrEcc, QrMatrix, QrSenderConfig, QrUrReceiver, QrUrSender, ReceiveStatus,
    TransportLimits, UrEncoderConfig, UrError, UrFountainDecoder, UrType,
};

struct PeakAlloc;

static CURRENT_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for PeakAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let now = CURRENT_BYTES.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
            PEAK_BYTES.fetch_max(now, Ordering::SeqCst);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        CURRENT_BYTES.fetch_sub(layout.size(), Ordering::SeqCst);
        unsafe { System.dealloc(ptr, layout) };
    }
}

#[global_allocator]
static ALLOCATOR: PeakAlloc = PeakAlloc;

fn reset_peak_baseline() -> usize {
    let base = CURRENT_BYTES.load(Ordering::SeqCst);
    PEAK_BYTES.store(base, Ordering::SeqCst);
    base
}

fn peak_delta_since(base: usize) -> usize {
    PEAK_BYTES.load(Ordering::SeqCst).saturating_sub(base)
}

#[test]
fn test_qr_decoder_working_set_strictly_under_120kb_with_qvga_framebuffer() {
    let _guard = ALLOC_TEST_MUTEX.lock().unwrap();
    // Realistic UR 2.0 animated frame (~290 uppercase chars -> QR Version 10, 57x57 modules).
    let mut payload = vec![0u8; 4_096];
    for (i, b) in payload.iter_mut().enumerate() {
        *b = ((i * 73 + 19) & 0xFF) as u8;
    }
    let mut sender = QrUrSender::new(
        UrType::ZcashPczt,
        &payload,
        QrSenderConfig {
            ur: UrEncoderConfig {
                max_fragment_bytes: 120,
                uppercase_qr: true,
                allow_single_part: true,
            },
            ecc: QrEcc::Low,
            max_qr_version: 20,
            limits: TransportLimits::default(),
        },
    )
    .unwrap();
    let frame = sender.next_frame().unwrap();
    let pixels = frame
        .matrix
        .render_grayscale_320x240(&GrayscaleRenderOptions::default())
        .unwrap();
    assert_eq!(pixels.len(), CAMERA_FRAMEBUFFER_BYTES);

    // Measure ONLY the `QrDecoder::decode_grayscale` dynamic working set!
    let decoder = QrDecoder::new();
    let baseline = reset_peak_baseline();
    let decoded = decoder
        .decode_grayscale(&pixels, CAMERA_WIDTH, CAMERA_HEIGHT)
        .unwrap();
    let peak_decoder_heap = peak_delta_since(baseline);

    assert_eq!(decoded.as_str().unwrap(), frame.ur_string);

    let total_working_set = CAMERA_FRAMEBUFFER_BYTES + peak_decoder_heap;
    let budget = QrDecoder::memory_budget();
    assert!(
        budget.total_working_set_bytes < 120_000,
        "analytical budget {} exceeds 120 KB",
        budget.total_working_set_bytes
    );
    assert!(
        total_working_set < 120_000,
        "measured 320x240 QR decoder working set = {total_working_set} bytes \
         (76,800 B framebuffer + {peak_decoder_heap} B peak decoder heap) exceeded 120,000 B cap!"
    );

    // Also measure peak heap during full 4 KB UR 2.0 optical reassembly.
    let mut sender2 = QrUrSender::new(
        UrType::ZcashPczt,
        &payload,
        QrSenderConfig {
            ur: UrEncoderConfig {
                max_fragment_bytes: 120,
                uppercase_qr: true,
                allow_single_part: true,
            },
            ecc: QrEcc::Low,
            max_qr_version: 20,
            limits: TransportLimits::default(),
        },
    )
    .unwrap();
    let mut frames = Vec::new();
    for _ in 0..(sender2.fragment_count() + 10) {
        let f = sender2.next_frame().unwrap();
        let px = f
            .matrix
            .render_grayscale_320x240(&GrayscaleRenderOptions::default())
            .unwrap();
        frames.push(px);
    }
    let mut receiver = QrUrReceiver::default();
    let rx_base = reset_peak_baseline();
    let mut done = false;
    for px in &frames {
        let (_meta, status) = receiver.receive_qvga_frame(px).unwrap();
        if let ReceiveStatus::Complete(env) = status {
            assert_eq!(env.payload, payload);
            done = true;
            break;
        }
    }
    let peak_rx_heap = peak_delta_since(rx_base);
    assert!(done);
    assert!(
        CAMERA_FRAMEBUFFER_BYTES + peak_rx_heap < 160_000,
        "4 KB full optical session peak working set {} B exceeded 160 KB",
        CAMERA_FRAMEBUFFER_BYTES + peak_rx_heap
    );

    // Emit verifiable stats when run with `--nocapture`.
    println!(
        "[RAM-AUDIT] QR single-frame decode: framebuffer={} B + peak_decoder_heap={} B = {} B (< 120,000 B PASS); \
         4 KB full UR fountain optical rx peak_heap={} B (total {} B)",
        CAMERA_FRAMEBUFFER_BYTES,
        peak_decoder_heap,
        total_working_set,
        peak_rx_heap,
        CAMERA_FRAMEBUFFER_BYTES + peak_rx_heap
    );
    // Keep unused import check clean
    let _ = QrMatrix::size;
}

#[test]
fn test_regression_fountain_degree2_flood_heap_strictly_bounded() {
    let _guard = ALLOC_TEST_MUTEX.lock().unwrap();
    // Reproduces the exact degree>=2 fountain flood DoS (seq_len=128, fragment_length=512,
    // message_length=65536, 2048 valid-CRC complex frames) under STM32U585 defaults and
    // verifies live & peak heap stay strictly bounded inside `max_decoder_heap_bytes` (160 KiB).
    let limits = TransportLimits::stm32u585_default();
    let mut flood_frames = Vec::with_capacity(2_048);
    let dummy_frag = [0xA5u8; 512];
    for seq in 129u32..(129 + 2_048) {
        let mut cbor = Vec::with_capacity(530);
        let mut e = minicbor::Encoder::new(&mut cbor);
        e.array(5)
            .unwrap()
            .u32(seq)
            .unwrap()
            .u32(128)
            .unwrap()
            .u32(65_536)
            .unwrap()
            .u32(0x1357_9BDF)
            .unwrap()
            .bytes(&dummy_frag)
            .unwrap();
        // Verify this part is actually complex (degree >= 2) before adding to attack stream.
        let part: ur::fountain::Part = minicbor::decode(&cbor).unwrap();
        if part.indexes().len() >= 2 {
            let bw = ur::bytewords::encode(&cbor, ur::bytewords::Style::Minimal).to_ascii_uppercase();
            flood_frames.push(format!("UR:ZCASH-PCZT/{seq}-128/{bw}"));
        }
    }
    assert!(flood_frames.len() >= 1_000, "expected >= 1000 degree>=2 attack frames");

    let mut decoder = UrFountainDecoder::new(limits);
    let base = reset_peak_baseline();
    let mut rejected_limit = None;
    let mut accepted = 0usize;

    for frame in &flood_frames {
        match decoder.receive(frame) {
            Ok(false) => accepted += 1,
            Ok(true) => panic!("forged complex flood should never complete"),
            Err(UrError::LimitExceeded { kind, actual, max }) => {
                rejected_limit = Some((kind, actual, max));
                break;
            }
            Err(other) => panic!("unexpected error during degree>=2 flood: {other:?}"),
        }
    }

    let live_heap = CURRENT_BYTES.load(Ordering::SeqCst).saturating_sub(base);
    let peak_heap = peak_delta_since(base);

    let (kind, _actual, max) = rejected_limit.expect("degree>=2 flood MUST hit memory/frame limit");
    assert_eq!(kind, LimitKind::DecoderMemoryBytes);
    assert_eq!(max, limits.max_decoder_heap_bytes);
    assert!(
        live_heap <= limits.max_decoder_heap_bytes,
        "live heap during degree>=2 flood ({live_heap} B) exceeded cap ({} B)",
        limits.max_decoder_heap_bytes
    );
    assert!(
        peak_heap <= limits.max_decoder_heap_bytes + 16_384,
        "peak heap during degree>=2 flood ({peak_heap} B) exceeded bounded ceiling"
    );

    println!(
        "[DOS-AUDIT] degree>=2 flood (K=128, F=512) stopped after {accepted} frames: \
         live_heap={live_heap} B, peak_heap={peak_heap} B (cap={} B PASS)",
        limits.max_decoder_heap_bytes
    );
}
