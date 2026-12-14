//! Automated End-to-End Integration Tests for `host-coordinator-cli`.

use std::process::Command;

use frost_signer_core::{SeError, SignerError};
use host_coordinator_cli::{
    build_real_orchard_pczt, provision_tropic_signer, run_2_of_3_dkg, run_e2e_ceremony,
    CeremonyConfig,
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;

#[test]
fn test_e2e_2_of_3_orchard_frost_ceremony_over_real_optical_qr() {
    let cfg = CeremonyConfig::default();
    let report = run_e2e_ceremony(&cfg).expect("full 2-of-3 optical QR ceremony must succeed");

    assert_eq!(report.external_output_zatoshis, 150_000);
    assert_eq!(report.change_zatoshis, 840_000);
    assert_eq!(report.fee_zatoshis, 10_000);
    assert_eq!(
        report.verified_memo.as_deref(),
        Some("ZCG FROST 2-of-3 Air-Gapped Signer")
    );
    assert_eq!(report.signer1_epoch, 1);
    assert_eq!(report.signer3_epoch, 1);
    assert!(report.pczt_qr_stats.fragment_count >= 10);
    assert_eq!(report.pczt_qr_stats.frames_dropped, 0);
    assert!(report.upstream_pczt_signed_bytes_len >= report.pczt_bytes_len);
}

#[test]
fn test_e2e_optical_qr_ceremony_with_dropped_frames_fountain_recovery() {
    let cfg = CeremonyConfig {
        drop_every_nth_frame: Some(3), // Drop 33% of animated QR camera frames!
        memo_text: String::from("Fountain Loss Recovery OK"),
        ..CeremonyConfig::default()
    };
    let report =
        run_e2e_ceremony(&cfg).expect("UR 2.0 Luby fountain must recover with 33% dropped frames");

    assert!(report.pczt_qr_stats.frames_dropped > 0);
    assert_eq!(
        report.verified_memo.as_deref(),
        Some("Fountain Loss Recovery OK")
    );
    assert_eq!(report.signer1_epoch, 1);
    assert_eq!(report.signer3_epoch, 1);
}

#[test]
fn test_e2e_tampered_pczt_rejected_before_epoch_advance() {
    let cfg = CeremonyConfig::default();
    let setup = run_2_of_3_dkg(cfg.dkg_seed, cfg.group_salt).expect("DKG must succeed");
    let mut rng = ChaCha20Rng::from_seed([0x22; 32]);
    let signer = provision_tropic_signer(1, &setup, b"246810", &mut rng).expect("provision ok");

    let (pczt, _spend_idx) = build_real_orchard_pczt(
        &setup.group_fvk.fvk,
        cfg.spend_value_zats,
        cfg.recipient_value_zats,
        cfg.change_value_zats,
        &cfg.memo_text,
        cfg.pczt_rng_seed,
    )
    .expect("build PCZT ok");
    let mut tampered = pczt.serialize().expect("serialize ok");
    // Flip a byte inside the serialized PCZT payload.
    let mid = tampered.len() / 2;
    tampered[mid] ^= 0xFF;

    let res = signer.inspect_pczt(&tampered, None);
    assert!(res.is_err(), "tampered PCZT must be rejected");
    assert_eq!(
        signer.last_known_epoch(),
        0,
        "rejected PCZT must never advance SE monotonic epoch"
    );
}

#[test]
fn test_e2e_flash_rollback_rejected_by_se_monotonic_counter() {
    let cfg = CeremonyConfig::default();
    let setup = run_2_of_3_dkg(cfg.dkg_seed, cfg.group_salt).expect("DKG must succeed");
    let mut rng = ChaCha20Rng::from_seed([0x33; 32]);
    let pin = b"246810";
    let mut signer = provision_tropic_signer(1, &setup, pin, &mut rng).expect("provision ok");

    let (pczt, spend_idx) = build_real_orchard_pczt(
        &setup.group_fvk.fvk,
        cfg.spend_value_zats,
        cfg.recipient_value_zats,
        cfg.change_value_zats,
        &cfg.memo_text,
        cfg.pczt_rng_seed,
    )
    .expect("build PCZT ok");
    let pczt_bytes = pczt.serialize().expect("serialize ok");
    let summary = signer
        .inspect_pczt(&pczt_bytes, None)
        .expect("inspect PCZT ok");

    // Round 1 succeeds and increments TROPIC01 hardware monotonic counter 0 -> 1.
    let r1 = signer
        .round1_commit(pin, summary.sighash, spend_idx, &mut rng)
        .expect("initial Round-1 commit must succeed");
    assert_eq!(r1.se_epoch, 1);

    // Simulate evil-maid MCU flash snapshot rollback: flash epoch reset to 0 while TROPIC01 stays at 1!
    signer.restore_public_state(
        setup.public_key_package.clone(),
        setup.group_fvk.fvk.clone(),
        0,
    );
    let rollback_attempt = signer.round1_commit(pin, summary.sighash, spend_idx, &mut rng);
    assert_eq!(
        rollback_attempt,
        Err(SignerError::Se(SeError::RollbackDetected {
            expected_min_epoch: 1,
            observed_epoch: 0,
        }))
    );
}

#[test]
fn test_e2e_cli_binary_ceremony_exits_zero() {
    let bin = env!("CARGO_BIN_EXE_zcash-frost-coordinator");
    let output = Command::new(bin)
        .args(["ceremony", "--drop-every", "4"])
        .output()
        .expect("failed to execute zcash-frost-coordinator binary");

    assert!(
        output.status.success(),
        "CLI failed: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("ZCASH SHIELDED FROST 2-OF-3 AIR-GAPPED QR CEREMONY — VERIFIED"));
    assert!(stdout.contains("[PASS] End-to-end 2-of-3 Zcash Orchard FROST ceremony verified."));
}
