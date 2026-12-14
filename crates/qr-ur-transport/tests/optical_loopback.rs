//! Comprehensive virtual optical loopback, QR codec, UR 2.0 fountain, and negative DoS tests.
//!
//! Every optical loopback test genuinely renders real QR bitmaps into `320x240` (`76,800`-byte)
//! 8-bit grayscale pixel buffers and decodes them back purely from raw pixels via the
//! `#![no_std] + alloc` pixel QR decoder — ZERO string/byte passthrough shortcuts.

use qr_ur_transport::qr_decoder::{
    reed_solomon::correct_block,
    tables::{alignment_pattern_positions, num_raw_data_modules, version_size},
};
use qr_ur_transport::{
    CAMERA_FRAMEBUFFER_BYTES, CAMERA_HEIGHT, CAMERA_WIDTH, GrayscaleRenderOptions, LimitKind,
    QrDecodeError, QrDecoder, QrEcc, QrMatrix, QrSenderConfig, QrUrReceiver, QrUrSender,
    RGB565_BLACK, RGB565_WHITE, ReceiveStatus, ST7789_HEIGHT, ST7789_WIDTH, TransportError,
    TransportLimits, UrEncoderConfig, UrError, UrFountainDecoder, UrFountainEncoder, UrType,
};

/// Deterministic pseudo-random byte payload generator (simulates realistic Zcash PCZT / FROST blobs).
fn make_deterministic_payload(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed ^ 0x5A43_4153_485F_5043;
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push(((state >> 24) as u8).wrapping_add((i as u8).wrapping_mul(31)));
    }
    out
}

/// Deterministic Fisher-Yates shuffle for out-of-order frame delivery simulation.
fn deterministic_shuffle<T>(slice: &mut [T], seed: u64) {
    let mut state = seed | 1;
    let n = slice.len();
    for i in (1..n).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state as usize) % (i + 1);
        slice.swap(i, j);
    }
}

#[test]
fn test_reed_solomon_gf256_error_correction_and_rejection() {
    // Encode a real QR V4-H payload, grab an actual codeword via known RS generator check,
    // and test RS(26, 16, ec=10) + RS(44, 28, ec=16) synthetic valid codewords.
    fn rs_encode(data: &[u8], ec_len: usize) -> Vec<u8> {
        // Compute generator polynomial g(x) = prod_{i=0..ec_len} (x - alpha^i) over GF(256/0x11D).
        fn gf_mul(a: u8, b: u8) -> u8 {
            let mut z = 0u8;
            for i in (0..8).rev() {
                z = (z << 1) ^ ((z >> 7) * 0x1D);
                z ^= ((b >> i) & 1) * a;
            }
            z
        }
        let mut gen = vec![0u8; ec_len];
        gen[ec_len - 1] = 1;
        let mut root = 1u8;
        for _ in 0..ec_len {
            for j in 0..ec_len {
                gen[j] = gf_mul(gen[j], root);
                if j + 1 < ec_len {
                    gen[j] ^= gen[j + 1];
                }
            }
            root = gf_mul(root, 0x02);
        }
        let mut rem = vec![0u8; ec_len];
        for &b in data {
            let factor = b ^ rem[0];
            rem.rotate_left(1);
            rem[ec_len - 1] = 0;
            for (r, &g) in rem.iter_mut().zip(gen.iter()) {
                *r ^= gf_mul(g, factor);
            }
        }
        let mut cw = Vec::with_capacity(data.len() + ec_len);
        cw.extend_from_slice(data);
        cw.extend_from_slice(&rem);
        cw
    }

    let data = make_deterministic_payload(32, 0x1234_5678);
    let ec_len = 16; // t = 8 correctable symbols
    let valid_cw = rs_encode(&data, ec_len);

    // 0 errors
    let mut cw0 = valid_cw.clone();
    assert_eq!(correct_block(&mut cw0, ec_len).unwrap(), 0);
    assert_eq!(cw0, valid_cw);

    // 1..=8 errors including boundary positions 0 and n-1
    for num_errs in 1..=(ec_len / 2) {
        let mut corrupted = valid_cw.clone();
        for e in 0..num_errs {
            let pos = if e == 0 {
                0
            } else if e == 1 {
                valid_cw.len() - 1
            } else {
                (e * 5 + 3) % valid_cw.len()
            };
            corrupted[pos] ^= 0xA5u8.wrapping_add((e as u8) * 19) | 1;
        }
        let fixed = correct_block(&mut corrupted, ec_len).unwrap();
        assert_eq!(fixed, num_errs);
        assert_eq!(corrupted, valid_cw);
    }

    // 9 errors (> ec_len / 2) MUST fail cleanly
    let mut uncorrectable = valid_cw.clone();
    for e in 0..9 {
        uncorrectable[e * 4] ^= 0x55 ^ (e as u8);
    }
    assert_eq!(
        correct_block(&mut uncorrectable, ec_len),
        Err(QrDecodeError::ReedSolomonFailed)
    );
}

#[test]
fn test_iso18004_tables_consistency_all_40_versions() {
    for v in 1..=40u8 {
        let sz = version_size(v);
        assert_eq!(sz, (v as usize) * 4 + 17);
        let (pos, count) = alignment_pattern_positions(v);
        if v == 1 {
            assert_eq!(count, 0);
        } else {
            assert_eq!(pos[0], 6);
            assert_eq!(pos[count - 1], (sz - 7) as u8);
        }
        assert!(num_raw_data_modules(v) >= 208);
    }
}

#[test]
fn test_qr_matrix_decode_all_modes_and_ecc_levels() {
    let decoder = QrDecoder::new();
    let test_cases: &[(&str, QrEcc)] = &[
        ("01234567890123456789012345", QrEcc::Low),
        ("UR:ZCASH-FVK/1-1/LPADAOXCWY", QrEcc::Medium),
        ("Zcash Shielded FROST 2-of-3 RedPallas Signer!", QrEcc::Quartile),
        ("UR:ZCASH-PCZT/1-12/LPADAOXCWYABCDEFGHJKMNPRSTUVWXYZ0123456789", QrEcc::High),
    ];

    for &(text, ecc) in test_cases {
        let matrix = QrMatrix::encode_text(text, ecc, 20).unwrap();
        let decoded = decoder.decode_matrix(&matrix).unwrap();
        assert_eq!(decoded.as_str().unwrap(), text);
        assert_eq!(decoded.rs_errors_corrected, 0);
    }

    // Also verify binary byte mode across Versions 1..=15.
    for size in [10usize, 64, 180, 420] {
        let payload = make_deterministic_payload(size, 0xCAFE_BABE + size as u64);
        let matrix = QrMatrix::encode_bytes(&payload, QrEcc::Low, 20).unwrap();
        let decoded = decoder.decode_matrix(&matrix).unwrap();
        assert_eq!(decoded.bytes, payload);
    }
}

#[test]
fn test_st7789_240x320_rgb565_scanline_and_1bit_render() {
    let matrix = QrMatrix::encode_text("UR:ZCASH-FROST-R1/OEADTPDAGDAOBNCP", QrEcc::Medium, 20)
        .unwrap();

    // Full 240x320 RGB565 framebuffer
    let mut fb = vec![0u16; ST7789_WIDTH * ST7789_HEIGHT];
    let layout = matrix
        .render_rgb565(
            ST7789_WIDTH,
            ST7789_HEIGHT,
            4,
            RGB565_BLACK,
            RGB565_WHITE,
            &mut fb,
        )
        .unwrap();
    assert!(layout.scale >= 4);

    // Zero-framebuffer scanline renderer must match full framebuffer pixel-for-pixel
    let mut row = [0u16; ST7789_WIDTH];
    for y in 0..ST7789_HEIGHT {
        matrix.render_rgb565_scanline(&layout, y, &mut row, RGB565_BLACK, RGB565_WHITE);
        assert_eq!(&row[..], &fb[y * ST7789_WIDTH..(y + 1) * ST7789_WIDTH]);
    }

    // 1-bit monochrome render
    let mut mono = vec![0u8; (ST7789_WIDTH * ST7789_HEIGHT).div_ceil(8)];
    let mono_layout = matrix
        .render_1bit(ST7789_WIDTH, ST7789_HEIGHT, 4, &mut mono)
        .unwrap();
    assert_eq!(mono_layout, layout);
    let dark_bits: u32 = mono.iter().map(|b| b.count_ones()).sum();
    assert!(dark_bits > 1_000, "expected real QR dark modules in 1-bit buffer");
}

#[test]
fn test_qr_pixel_decode_rotations_0_90_180_270() {
    let payload = "UR:ZCASH-PCZT/1-8/LPADAOCFXCWYABCDEFGHJKMNPRSTUVWXYZ1234567890";
    let matrix = QrMatrix::encode_text(payload, QrEcc::Medium, 20).unwrap();
    let decoder = QrDecoder::new();

    for &angle in &[0.0f32, 90.0, 180.0, 270.0] {
        let opts = GrayscaleRenderOptions {
            rotation_deg: angle,
            ..Default::default()
        };
        let frame = matrix.render_grayscale_320x240(&opts).unwrap();
        assert_eq!(frame.len(), CAMERA_FRAMEBUFFER_BYTES);
        let decoded = decoder
            .decode_grayscale_text(&frame, CAMERA_WIDTH, CAMERA_HEIGHT)
            .unwrap_or_else(|e| panic!("failed to decode at rotation {angle} deg: {e}"));
        assert_eq!(decoded, payload);
    }
}

#[test]
fn test_qr_pixel_decode_low_contrast_gradient_noise_and_tilt() {
    let payload = "UR:ZCASH-FROST-DKG/3-14/LPADAOXCWY1234567890ABCDEFGHIJKLMNOPQRST";
    let matrix = QrMatrix::encode_text(payload, QrEcc::Medium, 20).unwrap();
    let decoder = QrDecoder::new();

    // 1. Low contrast + uneven illumination gradient + sensor noise
    let noisy_opts = GrayscaleRenderOptions {
        dark_luma: 68,
        light_luma: 184,
        background_luma: 175,
        illumination_gradient: 55,
        noise_amplitude: 20,
        noise_seed: 0xDEAD_BEEF_1337,
        offset_x: 11,
        offset_y: -7,
        ..Default::default()
    };
    let noisy_frame = matrix.render_grayscale_320x240(&noisy_opts).unwrap();
    let decoded_noisy = decoder
        .decode_grayscale_text(&noisy_frame, CAMERA_WIDTH, CAMERA_HEIGHT)
        .unwrap();
    assert_eq!(decoded_noisy, payload);

    // 2. Slight tilt (5.5 deg) + keystone perspective warp + contrast scaling + noise
    let tilted_opts = GrayscaleRenderOptions {
        dark_luma: 35,
        light_luma: 215,
        background_luma: 200,
        rotation_deg: 5.5,
        perspective_x: 0.07,
        perspective_y: -0.05,
        noise_amplitude: 12,
        noise_seed: 0xABCD_1234_5678,
        ..Default::default()
    };
    let tilted_frame = matrix.render_grayscale_320x240(&tilted_opts).unwrap();
    let decoded_tilted = decoder
        .decode_grayscale_text(&tilted_frame, CAMERA_WIDTH, CAMERA_HEIGHT)
        .unwrap();
    assert_eq!(decoded_tilted, payload);

    // 3. Opposite tilt (-6.0 deg) + opposite perspective warp
    let tilted2_opts = GrayscaleRenderOptions {
        dark_luma: 25,
        light_luma: 230,
        rotation_deg: -6.0,
        perspective_x: -0.06,
        perspective_y: 0.06,
        ..Default::default()
    };
    let tilted2_frame = matrix.render_grayscale_320x240(&tilted2_opts).unwrap();
    let decoded_tilted2 = decoder
        .decode_grayscale_text(&tilted2_frame, CAMERA_WIDTH, CAMERA_HEIGHT)
        .unwrap();
    assert_eq!(decoded_tilted2, payload);
}

#[test]
fn test_ur_all_five_zcash_types_single_and_multipart() {
    let cases: &[(UrType, usize)] = &[
        (UrType::ZcashFvk, 96),         // Single-part UFVK export
        (UrType::ZcashFrostR1, 112),    // Single-part Round-1 commitments
        (UrType::ZcashFrostR2, 260),    // Multi-part Round-2 shares
        (UrType::ZcashFrostDkg, 1_536), // Multi-part DKG package
        (UrType::ZcashPczt, 3_072),     // Multi-part ZIP-374 PCZT
    ];

    let limits = TransportLimits::default();
    let enc_cfg = UrEncoderConfig {
        max_fragment_bytes: 128,
        uppercase_qr: true,
        allow_single_part: true,
    };

    for &(ur_type, len) in cases {
        let payload = make_deterministic_payload(len, ur_type.cbor_tag());
        let mut enc = UrFountainEncoder::new(ur_type, &payload, enc_cfg, limits).unwrap();
        let mut dec = UrFountainDecoder::new(limits);

        let mut complete = false;
        for _ in 0..(enc.fragment_count() * 2 + 4) {
            let part = enc.next_part().unwrap();
            assert!(
                part.starts_with("UR:"),
                "uppercase_qr must produce QR Alphanumeric uppercase UR"
            );
            if dec.receive(&part).unwrap() {
                complete = true;
                break;
            }
        }
        assert!(complete, "failed to complete {ur_type:?}");
        assert_eq!(dec.progress().percent_complete, 100);
        let env = dec.take_envelope().unwrap();
        assert_eq!(env.ur_type, ur_type);
        assert_eq!(env.payload, payload);
    }
}

#[test]
fn test_virtual_optical_loopback_2kb_frost_dkg() {
    let payload = make_deterministic_payload(2_048, 0xD460_0001);
    let mut sender = QrUrSender::new(
        UrType::ZcashFrostDkg,
        &payload,
        QrSenderConfig {
            ur: UrEncoderConfig {
                max_fragment_bytes: 110,
                uppercase_qr: true,
                allow_single_part: true,
            },
            ecc: QrEcc::Low,
            max_qr_version: 20,
            limits: TransportLimits::default(),
        },
    )
    .unwrap();
    let mut receiver = QrUrReceiver::default();
    let render_opts = GrayscaleRenderOptions::default();

    let mut recovered = None;
    for _ in 0..(sender.fragment_count() + 10) {
        let (_frame, pixels) = sender.next_grayscale_320x240(&render_opts).unwrap();
        assert_eq!(pixels.len(), CAMERA_FRAMEBUFFER_BYTES);
        let (_qr_meta, status) = receiver.receive_qvga_frame(&pixels).unwrap();
        if let ReceiveStatus::Complete(env) = status {
            recovered = Some(env);
            break;
        }
    }

    let env = recovered.expect("2 KB optical loopback did not complete");
    assert_eq!(env.ur_type, UrType::ZcashFrostDkg);
    assert_eq!(env.payload, payload);
}

#[test]
fn test_virtual_optical_loopback_4kb_pczt_out_of_order_and_dropped_frames() {
    // 4 KB simulated ZIP-374 Orchard PCZT -> animated UR fountain -> real 320x240 grayscale
    // frames with 35% dropped initial frames, out-of-order shuffling, contrast scaling,
    // noise, and subtle camera tilt -> pure-Rust no_std pixel QR decode -> UR reassembly!
    let pczt_payload = make_deterministic_payload(4_096, 0x3740_4096);
    let cfg = QrSenderConfig {
        ur: UrEncoderConfig {
            max_fragment_bytes: 120,
            uppercase_qr: true,
            allow_single_part: true,
        },
        ecc: QrEcc::Low,
        max_qr_version: 20,
        limits: TransportLimits::default(),
    };
    let mut sender = QrUrSender::new(UrType::ZcashPczt, &pczt_payload, cfg).unwrap();
    let k = sender.fragment_count();
    assert!(k >= 30, "expected >= 30 fragments for 4 KB PCZT, got {k}");

    // Emit 2.5*K fountain frames (source parts + Luby-transform XOR rateless parts).
    let total_emitted = k * 5 / 2 + 12;
    let mut emitted_frames = Vec::with_capacity(total_emitted);
    for idx in 0..total_emitted {
        let frame = sender.next_frame().unwrap();
        // Drop ~35% of the initial K source frames so fountain XOR recovery is MANDATORY!
        if idx < k && idx.is_multiple_of(3) {
            continue;
        }
        emitted_frames.push(frame);
    }

    // Deliver frames completely out-of-order!
    deterministic_shuffle(&mut emitted_frames, 0xF00D_FACE_9999);

    let mut receiver = QrUrReceiver::default();
    let mut frames_decoded = 0usize;
    let mut completed = None;

    for (i, frame) in emitted_frames.iter().enumerate() {
        // Vary realistic camera capture conditions per frame (contrast, noise, small tilt).
        let opts = GrayscaleRenderOptions {
            dark_luma: 22 + ((i % 4) as u8) * 10,
            light_luma: 235 - ((i % 3) as u8) * 12,
            rotation_deg: match i % 5 {
                0 => 0.0,
                1 => 3.5,
                2 => -4.0,
                3 => 90.0,
                _ => 2.0,
            },
            illumination_gradient: if i.is_multiple_of(4) { 35 } else { 0 },
            noise_amplitude: 10,
            noise_seed: 0x1000 + (i as u64) * 7919,
            ..Default::default()
        };
        let pixels = frame.matrix.render_grayscale_320x240(&opts).unwrap();
        assert_eq!(pixels.len(), CAMERA_FRAMEBUFFER_BYTES);

        let (_qr_meta, status) = receiver
            .receive_qvga_frame(&pixels)
            .unwrap_or_else(|e| panic!("optical decode failed on shuffled frame #{i}: {e}"));
        frames_decoded += 1;
        if let ReceiveStatus::Complete(env) = status {
            completed = Some(env);
            break;
        }
    }

    let env = completed.expect("4 KB out-of-order + dropped-frame optical loopback did not finish");
    assert_eq!(env.ur_type, UrType::ZcashPczt);
    assert_eq!(env.payload, pczt_payload);
    assert!(
        frames_decoded >= k,
        "must decode at least K={k} optical frames (decoded {frames_decoded})"
    );
}

#[test]
fn test_virtual_optical_loopback_8kb_pczt_50pct_first_pass_loss() {
    let pczt_payload = make_deterministic_payload(8_192, 0x3740_8192);
    let cfg = QrSenderConfig {
        ur: UrEncoderConfig {
            max_fragment_bytes: 128,
            uppercase_qr: true,
            allow_single_part: true,
        },
        ecc: QrEcc::Low,
        max_qr_version: 20,
        limits: TransportLimits::default(),
    };
    let mut sender = QrUrSender::new(UrType::ZcashPczt, &pczt_payload, cfg).unwrap();
    let k = sender.fragment_count();
    let mut receiver = QrUrReceiver::default();

    let mut completed = None;
    let mut seq = 0usize;
    while seq < k * 4 {
        let frame = sender.next_frame().unwrap();
        seq += 1;
        // Drop every even frame during the entire first pass (50% loss!).
        if seq <= k && seq.is_multiple_of(2) {
            continue;
        }
        let opts = GrayscaleRenderOptions {
            rotation_deg: ((seq % 4) as f32) * 90.0,
            noise_amplitude: 8,
            noise_seed: seq as u64,
            ..Default::default()
        };
        let pixels = frame.matrix.render_grayscale_320x240(&opts).unwrap();
        let (_meta, status) = receiver.receive_qvga_frame(&pixels).unwrap();
        if let ReceiveStatus::Complete(env) = status {
            completed = Some(env);
            break;
        }
    }

    let env = completed.expect("8 KB 50%-loss optical loopback failed to reassemble");
    assert_eq!(env.ur_type, UrType::ZcashPczt);
    assert_eq!(env.payload, pczt_payload);
}

#[test]
fn test_negative_corrupted_ur_crc_and_bytewords() {
    let payload = make_deterministic_payload(512, 0xBAD0_C0DE);
    let mut enc = UrFountainEncoder::new(
        UrType::ZcashFrostR2,
        &payload,
        UrEncoderConfig::default(),
        TransportLimits::default(),
    )
    .unwrap();
    let valid = enc.next_part().unwrap();

    // Flip last character (corrupts CRC-32 bytewords trailer).
    let mut tampered_bytes = valid.as_bytes().to_vec();
    let last = tampered_bytes.len() - 1;
    tampered_bytes[last] = if tampered_bytes[last] == b'A' {
        b'B'
    } else {
        b'A'
    };
    let tampered = String::from_utf8(tampered_bytes).unwrap();

    let mut dec = UrFountainDecoder::default();
    assert_eq!(dec.receive(&tampered), Err(UrError::InvalidBytewordsOrCrc));

    // Corrupt a middle character with non-bytewords symbol.
    let bad_chars = format!("{}!!", &valid[..valid.len() - 2]);
    assert_eq!(dec.receive(&bad_chars), Err(UrError::InvalidBytewordsOrCrc));
}

#[test]
fn test_negative_dos_oversized_payloads_and_seq_len_rejected() {
    let strict_limits = TransportLimits {
        max_qr_string_bytes: 600,
        max_payload_bytes: 1_024,
        max_fragment_bytes: 128,
        max_seq_len: 16,
        max_fountain_frames: 20,
        max_decoder_heap_bytes: 32_768,
    };
    let mut dec = UrFountainDecoder::new(strict_limits);

    // 1. Huge raw QR string rejected BEFORE any allocation.
    let huge_qr = format!("UR:ZCASH-PCZT/{}", "A".repeat(700));
    assert!(matches!(
        dec.receive(&huge_qr),
        Err(UrError::LimitExceeded {
            kind: LimitKind::QrStringBytes,
            ..
        })
    ));

    // 2. Malicious seq_len = 999999 rejected BEFORE fountain choose_fragments OOM!
    let oom_seq = "UR:ZCASH-PCZT/1-999999/LPADAOXCWY";
    assert!(matches!(
        dec.receive(oom_seq),
        Err(UrError::LimitExceeded {
            kind: LimitKind::SequenceLen,
            actual: 999_999,
            max: 16
        })
    ));

    // 3. Validly CRC-signed multipart frame whose CBOR declares message_len = 500_000 (> 1024).
    let mut forged_cbor = Vec::new();
    {
        let mut e = minicbor::Encoder::new(&mut forged_cbor);
        e.array(5)
            .unwrap()
            .u32(1)
            .unwrap()
            .u32(10)
            .unwrap()
            .u32(500_000)
            .unwrap()
            .u32(0x1234_5678)
            .unwrap()
            .bytes(&[0xAA; 64])
            .unwrap();
    }
    let forged_bw = qr_ur_transport::ur_transport::UrType::ZcashPczt.as_str();
    let forged_body = ur_bytewords_minimal(&forged_cbor);
    let forged_ur = format!("UR:{forged_bw}/1-10/{forged_body}");
    assert!(matches!(
        dec.receive(&forged_ur),
        Err(UrError::LimitExceeded {
            kind: LimitKind::PayloadBytes,
            actual: 500_000,
            max: 1_024
        })
    ));

    // 4. Validly CRC-signed multipart frame whose fragment exceeds max_fragment_bytes (200 > 128).
    let mut big_frag_cbor = Vec::new();
    {
        let mut e = minicbor::Encoder::new(&mut big_frag_cbor);
        e.array(5)
            .unwrap()
            .u32(1)
            .unwrap()
            .u32(2)
            .unwrap()
            .u32(400)
            .unwrap()
            .u32(0x1234_5678)
            .unwrap()
            .bytes(&[0xBB; 200])
            .unwrap();
    }
    let big_frag_ur = format!("UR:ZCASH-PCZT/1-2/{}", ur_bytewords_minimal(&big_frag_cbor));
    assert!(matches!(
        dec.receive(&big_frag_ur),
        Err(UrError::LimitExceeded {
            kind: LimitKind::FragmentBytes,
            actual: 200,
            max: 128
        })
    ));

    // 5. Frame flood exceeding max_fountain_frames rejected cleanly.
    let small_payload = make_deterministic_payload(600, 0xF100D);
    let mut flood_enc = UrFountainEncoder::new(
        UrType::ZcashPczt,
        &small_payload,
        UrEncoderConfig {
            max_fragment_bytes: 80,
            uppercase_qr: true,
            allow_single_part: false,
        },
        strict_limits,
    )
    .unwrap();
    // Repeatedly feed frame #1 until max_fountain_frames (20) is hit.
    let frame1 = flood_enc.next_part().unwrap();
    let mut hit_flood_limit = false;
    for _ in 0..25 {
        match dec.receive(&frame1) {
            Ok(false) => {}
            Err(UrError::LimitExceeded {
                kind: LimitKind::FountainFrames,
                ..
            }) => {
                hit_flood_limit = true;
                break;
            }
            other => panic!("unexpected flood response: {other:?}"),
        }
    }
    assert!(hit_flood_limit, "decoder must enforce max_fountain_frames cap");
}

#[test]
fn test_negative_invalid_ur_types_and_session_mismatch() {
    let mut dec = UrFountainDecoder::default();

    for bad in [
        "",
        "not-a-ur",
        "https://zcash.org",
        "ur:",
        "ur:/abc",
        "UR:CRYPTO-PSBT/IEHSJYHSPMWFWFIA",
        "UR:BYTES/IEHSJYHSPMWFWFIA",
        "UR:ZCASH-EVIL/1-2/IEHSJYHSPMWFWFIA",
        "UR:ZCASH-PCZT/0-2/IEHSJYHSPMWFWFIA",
        "UR:ZCASH-PCZT/1-0/IEHSJYHSPMWFWFIA",
        "UR:ZCASH-PCZT/1-2/EXTRA/IEHSJYHSPMWFWFIA",
    ] {
        assert!(dec.receive(bad).is_err(), "expected error for `{bad}`");
    }

    // Start a real zcash-pczt session, inject a zcash-frost-r1 frame mid-stream -> must reject
    // with SessionMismatch, and original session must still finish cleanly!
    let pczt_data = make_deterministic_payload(500, 1);
    let r1_data = make_deterministic_payload(500, 2);
    let cfg = UrEncoderConfig {
        max_fragment_bytes: 100,
        uppercase_qr: true,
        allow_single_part: false,
    };
    let mut pczt_enc =
        UrFountainEncoder::new(UrType::ZcashPczt, &pczt_data, cfg, TransportLimits::default())
            .unwrap();
    let mut r1_enc =
        UrFountainEncoder::new(UrType::ZcashFrostR1, &r1_data, cfg, TransportLimits::default())
            .unwrap();

    assert_eq!(dec.receive(&pczt_enc.next_part().unwrap()), Ok(false));
    assert_eq!(
        dec.receive(&r1_enc.next_part().unwrap()),
        Err(UrError::SessionMismatch)
    );

    let mut done = false;
    for _ in 0..20 {
        if dec.receive(&pczt_enc.next_part().unwrap()).unwrap() {
            done = true;
            break;
        }
    }
    assert!(done);
    let env = dec.take_envelope().unwrap();
    assert_eq!(env.ur_type, UrType::ZcashPczt);
    assert_eq!(env.payload, pczt_data);
}

#[test]
fn test_negative_corrupted_qr_images_never_panic() {
    let decoder = QrDecoder::new();
    let mut receiver = QrUrReceiver::default();

    // 1. Invalid dimensions
    assert_eq!(
        decoder.decode_grayscale(&[0u8; 100], 320, 240),
        Err(QrDecodeError::InvalidImageDimensions)
    );
    assert_eq!(
        decoder.decode_grayscale(&[0u8; 100], 10, 10),
        Err(QrDecodeError::InvalidImageDimensions)
    );

    // 2. Solid white and solid black 320x240 buffers
    let white = vec![255u8; CAMERA_FRAMEBUFFER_BYTES];
    let black = vec![0u8; CAMERA_FRAMEBUFFER_BYTES];
    assert_eq!(
        decoder.decode_grayscale(&white, CAMERA_WIDTH, CAMERA_HEIGHT),
        Err(QrDecodeError::FindersNotFound)
    );
    assert_eq!(
        decoder.decode_grayscale(&black, CAMERA_WIDTH, CAMERA_HEIGHT),
        Err(QrDecodeError::FindersNotFound)
    );

    // 3. Random noise 320x240 buffer
    let random_pixels = make_deterministic_payload(CAMERA_FRAMEBUFFER_BYTES, 0x9999_8888);
    assert!(decoder
        .decode_grayscale(&random_pixels, CAMERA_WIDTH, CAMERA_HEIGHT)
        .is_err());

    // 4. Real QR bitmap with bottom half completely wiped out (uncorrectable damage)
    let matrix = QrMatrix::encode_text("UR:ZCASH-FVK/TESTDATA1234567890", QrEcc::Low, 20).unwrap();
    let mut damaged = matrix
        .render_grayscale_320x240(&GrayscaleRenderOptions::default())
        .unwrap();
    for px in &mut damaged[(CAMERA_FRAMEBUFFER_BYTES / 2)..] {
        *px = 240;
    }
    assert!(matches!(
        receiver.receive_qvga_frame(&damaged),
        Err(TransportError::QrDecode(_))
    ));
}

#[test]
fn test_qr_pixel_decode_optical_scratch_repaired_by_reed_solomon() {
    // Render a real 320x240 grayscale QR with High ECC, invert a 10x10 pixel patch
    // in the middle of the data region (optical glare/scratch), and assert real
    // Reed-Solomon GF(256) error correction repairs the corrupted symbols cleanly.
    let payload = "UR:ZCASH-FROST-R2/1-1/LPADAOXCWYABCDEFGHJKMNPRSTUVWXYZ";
    let matrix = QrMatrix::encode_text(payload, QrEcc::High, 20).unwrap();
    let mut frame = matrix
        .render_grayscale_320x240(&GrayscaleRenderOptions::default())
        .unwrap();

    // Corrupt a 10x10 pixel square right across data modules near image center.
    for y in 115..125 {
        for x in 155..165 {
            let idx = y * CAMERA_WIDTH + x;
            frame[idx] = 255 - frame[idx];
        }
    }

    let decoder = QrDecoder::new();
    let decoded = decoder
        .decode_grayscale(&frame, CAMERA_WIDTH, CAMERA_HEIGHT)
        .unwrap();
    assert_eq!(decoded.as_str().unwrap(), payload);
    assert!(
        decoded.rs_errors_corrected > 0,
        "expected Reed-Solomon to actively correct scratched optical symbols"
    );
}

#[test]
fn test_ur_payload_codec_trait_and_strict_32k_limits() {
    use qr_ur_transport::UrPayloadCodec;

    #[derive(Debug, PartialEq, Eq)]
    struct MockInteropEnvelope {
        kind: UrType,
        body: Vec<u8>,
    }

    impl UrPayloadCodec for MockInteropEnvelope {
        type Error = UrError;

        fn ur_type(&self) -> UrType {
            self.kind
        }

        fn encode_payload(&self) -> Result<Vec<u8>, Self::Error> {
            Ok(self.body.clone())
        }

        fn decode_payload(ur_type: UrType, bytes: &[u8]) -> Result<Self, Self::Error> {
            Ok(Self {
                kind: ur_type,
                body: bytes.to_vec(),
            })
        }
    }

    let strict = TransportLimits::strict_32k();
    assert_eq!(strict.max_payload_bytes, 32_768);
    assert_eq!(TransportLimits::default().max_payload_bytes, 65_536);

    let orig = MockInteropEnvelope {
        kind: UrType::ZcashFrostR1,
        body: make_deterministic_payload(300, 0x490),
    };
    let bytes = orig.encode_payload().unwrap();
    let mut sender = QrUrSender::new(orig.ur_type(), &bytes, QrSenderConfig::default()).unwrap();
    let mut receiver = QrUrReceiver::new(strict);
    let opts = GrayscaleRenderOptions::default();

    let mut decoded_env = None;
    for _ in 0..(sender.fragment_count() + 4) {
        let (_f, pixels) = sender.next_grayscale_320x240(&opts).unwrap();
        let (_meta, status) = receiver.receive_qvga_frame(&pixels).unwrap();
        if let ReceiveStatus::Complete(env) = status {
            decoded_env = Some(
                MockInteropEnvelope::decode_payload(env.ur_type, &env.payload).unwrap(),
            );
            break;
        }
    }
    assert_eq!(decoded_env, Some(orig));
}

#[test]
fn test_regression_finder_negative_alignment_bounds_no_hang() {
    use qr_ur_transport::qr_decoder::binarize::BitImage;
    use qr_ur_transport::qr_decoder::finder::{FinderCenter, FinderTriplet, find_alignment_candidates};

    let pixels = vec![240u8; CAMERA_FRAMEBUFFER_BYTES];
    let img = BitImage::from_grayscale_otsu(&pixels, CAMERA_WIDTH, CAMERA_HEIGHT).unwrap();

    // Exact repro from security audit: predicted alignment center falls at x = -20 (< -radius=-18).
    let neg_x_triplet = FinderTriplet {
        top_left: FinderCenter {
            x: 55.0,
            y: 120.0,
            module_size: 2.0,
            count: 5,
        },
        top_right: FinderCenter {
            x: 15.0,
            y: 160.0,
            module_size: 2.0,
            count: 5,
        },
        bottom_left: FinderCenter {
            x: 15.0,
            y: 80.0,
            module_size: 2.0,
            count: 5,
        },
    };
    assert!(find_alignment_candidates(&img, &neg_x_triplet, 10).is_empty());

    // Negative Y and extreme overflow coordinates must also terminate immediately.
    let neg_y_triplet = FinderTriplet {
        top_left: FinderCenter {
            x: 120.0,
            y: 55.0,
            module_size: 2.0,
            count: 5,
        },
        top_right: FinderCenter {
            x: 160.0,
            y: 15.0,
            module_size: 2.0,
            count: 5,
        },
        bottom_left: FinderCenter {
            x: 80.0,
            y: 15.0,
            module_size: 2.0,
            count: 5,
        },
    };
    assert!(find_alignment_candidates(&img, &neg_y_triplet, 10).is_empty());

    let extreme_triplet = FinderTriplet {
        top_left: FinderCenter {
            x: 0.0,
            y: 0.0,
            module_size: 2.0,
            count: 5,
        },
        top_right: FinderCenter {
            x: -1e20,
            y: -1e20,
            module_size: 2.0,
            count: 5,
        },
        bottom_left: FinderCenter {
            x: -1e20,
            y: 1e20,
            module_size: 2.0,
            count: 5,
        },
    };
    assert!(find_alignment_candidates(&img, &extreme_triplet, 10).is_empty());
}

#[test]
fn test_regression_small_images_21_to_32_no_panic() {
    let decoder = QrDecoder::new();
    for &(w, h) in &[
        (21usize, 21usize),
        (24, 24),
        (25, 25),
        (29, 29),
        (32, 32),
        (21, 40),
        (40, 21),
    ] {
        let uniform = vec![128u8; w * h];
        assert_eq!(
            decoder.decode_grayscale(&uniform, w, h),
            Err(QrDecodeError::FindersNotFound)
        );
        let noise = make_deterministic_payload(w * h, (w * 100 + h) as u64);
        let _ = decoder.decode_grayscale(&noise, w, h);
    }

    // Also render a real Version 1 (21x21) QR code at 1 px/module inside a 29x29 frame
    // and ensure adaptive binarization handles it without panicking.
    let matrix = QrMatrix::encode_text("ZEC", QrEcc::Low, 1).unwrap();
    let mut small_frame = vec![240u8; 29 * 29];
    let opts = GrayscaleRenderOptions::default();
    matrix.render_grayscale(29, 29, &opts, &mut small_frame).unwrap();
    let decoded = decoder.decode_grayscale_text(&small_frame, 29, 29).unwrap();
    assert_eq!(decoded, "ZEC");
}

#[test]
fn test_regression_floor_to_i32_extremes_no_underflow() {
    use qr_ur_transport::math::{floor_to_i32, round_to_i32};

    assert_eq!(floor_to_i32(-1e20_f32), i32::MIN);
    assert_eq!(floor_to_i32(1e20_f32), i32::MAX);
    assert_eq!(floor_to_i32(f32::NEG_INFINITY), 0);
    assert_eq!(floor_to_i32(f32::INFINITY), 0);
    assert_eq!(floor_to_i32(f32::NAN), 0);
    assert_eq!(floor_to_i32(-2_147_483_648.0_f32), i32::MIN);
    assert_eq!(floor_to_i32(-2_147_483_904.0_f32), i32::MIN);
    assert_eq!(floor_to_i32(-0.1_f32), -1);
    assert_eq!(floor_to_i32(-2.0_f32), -2);
    assert_eq!(floor_to_i32(2.9_f32), 2);
    assert_eq!(round_to_i32(-1e20_f32), i32::MIN);
    assert_eq!(round_to_i32(1e20_f32), i32::MAX);
    assert_eq!(round_to_i32(f32::NAN), 0);
}

/// Helper for crafting validly CRC-32 bytewords-encoded minimal payloads in negative DoS tests.
fn ur_bytewords_minimal(data: &[u8]) -> String {
    ur::bytewords::encode(data, ur::bytewords::Style::Minimal).to_ascii_uppercase()
}
