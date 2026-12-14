<!--
  Zcash Community Forum RFC — Ready to Post
  Target: https://forum.zcashcommunity.com/ (Category: Technology or Grants)
  Tags: frost, pczt, orchard, hardware-wallet, zcg
  Attachments: docs/assets/pcb_review_3panel.png, docs/assets/stage0_terminal_demo.gif
-->

# [RFC] Air-gapped QR Orchard FROST 2-of-3 hardware signer (STM32U585 + TROPIC01 / OPTIGA Trust M)

Hi all,

Before submitting a `$26,500` ZCG proposal for Rev-A/Rev-B boards and silicon bring-up, I built and open-sourced the Stage-0 firmware, QEMU test harness, and 4-layer PCB first so there is concrete code and hardware to critique.

Repo (MIT / Apache-2.0 firmware, CERN-OHL-S v2 hardware, 4/4 CI green):
https://github.com/kannon007/zcash-frost-hw-signer

### What works today (Stage-0)
- **`no_std` Rust crypto (`frost-signer-core`, `se-sim`)**: real `pczt 0.10`, `orchard 0.16`, `reddsa 0.5.2`, `frost-rerandomized 3.0`, `zcash_address 0.14`, `zeroize`. Fail-closed Orchard-only PCZT verifier (rejects stripped fields, dummy spends, spoofed Unified Addresses, hidden transparent/Sapling drains) + ZIP-244 sighash check + 2-of-3 RedPallas DKG/R1/R2 (`42/42` workspace tests pass).
- **Bare-metal Cortex-M33 QEMU (`firmware-qemu`, `mps2-an505`)**: runs `6/6` end-to-end tests in QEMU (2-of-3 DKG, SE Ed25519 attestation, `320x240` pixel QR decode/encode loopback, ZIP-374 PCZT check, 2-of-3 signing, flash-rollback and PIN-wipe negative tests). Measured: `509.21 KiB` `.text+.rodata`, `202.96 KiB` peak RAM (out of `STM32U585`'s `786 KiB` SRAM).
- **STM32U585VIT6 BSP (`firmware-stm32u5`)**: compiles for `thumbv8m.main-none-eabihf` (`454 KiB` Flash) for both `se-tropic01` and `se-optiga`, hardware `RNG`, static `150 KiB` camera DMA buffer, zero USB data driver (`PA11/PA12` NC).
- **Optical QR (`qr-ur-transport`)**: pure-Rust `no_std` `320x240` grayscale QR decoder + `qrcodegen` + UR 2.0 fountain (`ur:zcash-pczt`, `ur:zcash-frost-dkg/r1/r2`, `ur:zcash-fvk`), flood heap capped at `<= 160 KiB`. Coordinator CLI completes a 2-of-3 ceremony with 33% frame drop and applies the aggregated RedPallas sig cleanly via `pczt::Signer`.
- **4-layer PCB + enclosure**: `56x108 mm`, `STM32U585VIT6` (LQFP100, no Wi-Fi/BLE), `TROPIC01` (`SPI2`) + `OPTIGA Trust M` (`I2C3`) BOM variants, `OV2640/GC0308` DVP camera, `2.4"` ST7789 LCD, power-only USB-C (`PPTC -> SMBJ5.0A -> AO3401A`), `SW6` (`HDT0001`) tamper switch (`PA0 -> PC13`). Both KiCad 8/9 (`hardware/kicad/`, `145/145` script checks) and EasyEDA Pro (`hardware/easyeda/fab/`, native `pcb drc` 0 violations, `71/71` multi-pin nets routed, Gerbers/CPL/BOM/PDFs/`.epro2` committed). 100-unit BOM: `$30.58` (TROPIC01) / `$27.47` (OPTIGA).

### Security boundary (no hand-waving)
Neither `TROPIC01` nor `OPTIGA Trust M` accelerates Pasta/Pallas. RedPallas scalar math runs inside `STM32U585` internal SRAM and zeroizes right after signing. The SE handles what an MCU alone cannot:
1. Hardware PIN retry limit (`5` tries) + wipe before releasing the share-wrapping KEK.
2. Hardware monotonic counter incremented on every FROST Round-1 commit so rolling back MCU flash cannot force nonce reuse (`SeError::RollbackDetected`).
3. Encrypted MCU-SE bus (`Noise_XX` / Shielded I2C) + hardware attestation.

Halo2 proving stays off-device on the coordinator via ZIP-374 PCZT.

### Planned Stage-1 ZCG scope ($26,500 / 13 weeks)
- **M1 ($8,500, 4w)**: fab 10x Rev-A boards (5 TROPIC01 + 5 OPTIGA) from `hardware/easyeda/fab/`, bench-test power protection, active tamper, and real SE silicon drivers.
- **M2 ($9,500, 5w)**: tune DCMI optical QR scanning (`>= 4 fps`) + ST7789 clear-sign UI, run a live physical 2-of-3 Testnet shielded spend, roll errata into Rev-B.
- **M3 ($8,500, 4w)**: wire/QR interop testing with `frost-zec` (#490) and `ur:zcash-pczt`, reproducible builds, ship 5 assembled Rev-B units to community reviewers.

### Open questions before Rev-A tape-out
1. **@Khadim (`frost-zec` #490), Zkool, Zafu, Konclave**: does our CBOR `InteropEnvelope` (`docs/PROTOCOL_INTEROP_SPEC.md`) fit your co-signing flow? For multi-action Orchard PCZTs, do you prefer one batched R1/R2 message per signer or per-`action_index` envelopes?
2. **Zodl**: any upcoming `ur:zcash-pczt` redaction/encoding changes we should account for? (Our milestones stay standalone via `host-coordinator-cli` and do not depend on upstream Zodl work.)
3. **Hardware/security reviewers**: we keep the default build battery-free (USB-C power-only) with a DNP `VBAT` pad for optional powered-off tamper retention. Any objections to that default, and anyone interested in reviewing one of the 5 Rev-B units in M3?

Critique welcome on the firmware, threat model (`docs/SECURITY_THREAT_MODEL.md`), or PCB (`hardware/easyeda/fab/schematic_complete.pdf`) before we order Rev-A boards.
