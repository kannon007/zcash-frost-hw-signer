//! CLI entry point for the Zcash Shielded FROST 2-of-3 Air-Gapped QR Hardware Signer Coordinator.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use host_coordinator_cli::{
    build_real_orchard_pczt, encode_hex, render_ascii_qr, run_2_of_3_dkg, run_e2e_ceremony,
    CeremonyConfig,
};

fn print_usage() {
    println!("zcash-frost-coordinator — Zcash Orchard 2-of-3 Air-Gapped FROST QR Coordinator");
    println!();
    println!("USAGE:");
    println!("  zcash-frost-coordinator ceremony [--drop-every N] [--ascii-qr] [--memo TEXT]");
    println!("  zcash-frost-coordinator dkg");
    println!("  zcash-frost-coordinator export-qemu-vector <OUT_BIN_PATH>");
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let subcmd = args.first().map(String::as_str).unwrap_or("ceremony");

    match subcmd {
        "-h" | "--help" | "help" => {
            print_usage();
            ExitCode::SUCCESS
        }
        "dkg" => match run_2_of_3_dkg([0x01; 32], [0x77; 32]) {
            Ok(setup) => {
                println!("=== 2-of-3 FROST RedPallas DKG Complete ===");
                println!("Participants:   3 (threshold = 2)");
                println!("Group ak:       {}", encode_hex(&setup.group_fvk.ak_bytes));
                println!("Group nk:       {}", encode_hex(&setup.group_fvk.nk_bytes));
                println!("Group rivk:     {}", encode_hex(&setup.group_fvk.rivk_bytes));
                println!("Orchard FVK:    {} bytes", setup.group_fvk.fvk_bytes.len());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[ERROR] DKG failed: {e}");
                ExitCode::FAILURE
            }
        },
        "export-qemu-vector" => {
            let Some(path_str) = args.get(1) else {
                eprintln!("[ERROR] missing output path for export-qemu-vector");
                print_usage();
                return ExitCode::FAILURE;
            };
            let cfg = CeremonyConfig::default();
            match run_2_of_3_dkg(cfg.dkg_seed, cfg.group_salt).and_then(|setup| {
                let (pczt, spend_idx) = build_real_orchard_pczt(
                    &setup.group_fvk.fvk,
                    cfg.spend_value_zats,
                    cfg.recipient_value_zats,
                    cfg.change_value_zats,
                    &cfg.memo_text,
                    cfg.pczt_rng_seed,
                )?;
                let bytes = pczt
                    .serialize()
                    .map_err(|_| host_coordinator_cli::CoordinatorError::PcztBuild("serialize"))?;
                Ok((bytes, spend_idx))
            }) {
                Ok((bytes, spend_idx)) => {
                    let path = PathBuf::from(path_str);
                    if let Some(parent) = path.parent() {
                        if let Err(e) = fs::create_dir_all(parent) {
                            eprintln!("[ERROR] failed to create dir: {e}");
                            return ExitCode::FAILURE;
                        }
                    }
                    if let Err(e) = fs::write(&path, &bytes) {
                        eprintln!("[ERROR] failed to write vector: {e}");
                        return ExitCode::FAILURE;
                    }
                    println!(
                        "Exported deterministic Zcash v5 Orchard PCZT vector: {} bytes (spend_idx={})",
                        bytes.len(),
                        spend_idx
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("[ERROR] vector generation failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "ceremony" => {
            let mut cfg = CeremonyConfig::default();
            let mut show_ascii_qr = false;
            let mut idx = 1usize;
            while idx < args.len() {
                match args[idx].as_str() {
                    "--drop-every" => {
                        idx += 1;
                        if let Some(val) = args.get(idx) {
                            match val.parse::<usize>() {
                                Ok(n) if n >= 2 => cfg.drop_every_nth_frame = Some(n),
                                _ => {
                                    eprintln!("[ERROR] --drop-every expects an integer >= 2");
                                    return ExitCode::FAILURE;
                                }
                            }
                        }
                    }
                    "--ascii-qr" => show_ascii_qr = true,
                    "--memo" => {
                        idx += 1;
                        if let Some(val) = args.get(idx) {
                            cfg.memo_text = val.clone();
                        }
                    }
                    other => {
                        eprintln!("[ERROR] unknown option: {other}");
                        print_usage();
                        return ExitCode::FAILURE;
                    }
                }
                idx += 1;
            }

            match run_e2e_ceremony(&cfg) {
                Ok(report) => {
                    println!("================================================================");
                    println!("ZCASH SHIELDED FROST 2-OF-3 AIR-GAPPED QR CEREMONY — VERIFIED");
                    println!("================================================================");
                    println!("FROST Group ak:        {}", report.group_ak_hex);
                    println!("ZIP-374 PCZT size:     {} bytes (real spend action #{})", report.pczt_bytes_len, report.real_spend_action_index);
                    println!("ZIP-244 Sighash:       {}", encode_hex(&report.sighash));
                    println!("Clear-Sign Send:       {} zatoshis", report.external_output_zatoshis);
                    println!("Clear-Sign Change:     {} zatoshis", report.change_zatoshis);
                    println!("Clear-Sign Fee:        {} zatoshis (ZIP-317)", report.fee_zatoshis);
                    println!(
                        "Clear-Sign Memo:       {}",
                        report.verified_memo.as_deref().unwrap_or("<none>")
                    );
                    println!(
                        "SE Monotonic Epochs:   Signer #1 (TROPIC01) = {}, Signer #3 (OPTIGA) = {}",
                        report.signer1_epoch, report.signer3_epoch
                    );
                    println!("Optical 320x240 QR Transfers:");
                    println!(
                        "  ur:zcash-pczt     -> {}B, {} frags, emitted={}, dropped={}, decoded={}",
                        report.pczt_qr_stats.payload_bytes,
                        report.pczt_qr_stats.fragment_count,
                        report.pczt_qr_stats.frames_emitted,
                        report.pczt_qr_stats.frames_dropped,
                        report.pczt_qr_stats.frames_decoded
                    );
                    println!(
                        "  ur:zcash-frost-r1 -> S1({}B/{} frames), S3({}B/{} frames)",
                        report.r1_s1_qr_stats.payload_bytes,
                        report.r1_s1_qr_stats.frames_decoded,
                        report.r1_s3_qr_stats.payload_bytes,
                        report.r1_s3_qr_stats.frames_decoded
                    );
                    println!(
                        "  ur:zcash-frost-r2 -> S1({}B/{} frames), S3({}B/{} frames)",
                        report.r2_s1_qr_stats.payload_bytes,
                        report.r2_s1_qr_stats.frames_decoded,
                        report.r2_s3_qr_stats.payload_bytes,
                        report.r2_s3_qr_stats.frames_decoded
                    );
                    println!("Randomized rk:         {}", encode_hex(&report.randomized_rk));
                    println!("RedPallas SpendAuth:   {}", encode_hex(&report.aggregated_signature));
                    println!(
                        "Signed PCZT Output:    {} bytes (accepted by upstream pczt::Signer)",
                        report.upstream_pczt_signed_bytes_len
                    );
                    if show_ascii_qr {
                        println!("\nSample First Animated UR QR Frame (ur:zcash-pczt):");
                        print!("{}", render_ascii_qr(&report.pczt_qr_stats.first_qr_matrix));
                    }
                    println!("[PASS] End-to-end 2-of-3 Zcash Orchard FROST ceremony verified.");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("[FAIL] Ceremony failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        other => {
            eprintln!("[ERROR] unknown subcommand: {other}");
            print_usage();
            ExitCode::FAILURE
        }
    }
}
