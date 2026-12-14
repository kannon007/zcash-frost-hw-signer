# ZCG Proposal — Stage-1 Open-Hardware Air-Gapped QR Orchard FROST 2-of-3 Signer

- **Repository:** https://github.com/kannon007/zcash-frost-hw-signer (`4/4` GitHub Actions CI green)
- **Stage-1 Request:** **$26,500 USD** (3 milestones, 13 weeks)
- **Stage-0 Status ($0 requested):** Complete — `no_std` Rust ZIP-374 PCZT + ZIP-312 RedPallas FROST firmware tested in bare-metal ARM Cortex-M33 QEMU (`42/42` host, `6/6` QEMU), dual-SE `STM32U585VIT6` builds, KiCad 8/9 (`145/145` checks), live EasyEDA Pro `0-DRC` 4-layer PCB + JLCPCB fab package (`hardware/easyeda/fab/`), and 3D enclosure CAD.
- **License:** MIT OR Apache-2.0 (firmware/protocol), CERN-OHL-S v2 (hardware/enclosure)

---

## 1. Problem & Scope

Zcash has `ZIP-374` (PCZT) for separating proving from signing and `ZIP-312` for re-randomized Orchard FROST signatures, with active software work across `frost-zec` (Khadim `#490`), Zkool, Zafu, Konclave, NoirWallet, and Zenith.

What does not exist yet is an **open-hardware, Secure-Element-backed, radio-free QR signer built for 2-of-3 Orchard FROST**:
- **Commercial hardware wallets** (Keystone 3 Pro + Zodl, OneKey, Ledger): closed PCBs/schematics and single-sig only for Zcash.
- **Software FROST wallets**: shares live on internet-connected phones or desktops.
- **DIY hobby signers** (ESP32 / Flipper Zero / RPi Zero): carry wireless radios, omit a shipped SE, or only do single-sig.

Stage-0 is already built, tested in QEMU, and routed to `0` native DRC violations in EasyEDA Pro before asking ZCG for funding. **Stage-1 ($26,500)** covers physical Rev-A/Rev-B PCBA fabrication, real `TROPIC01` / `OPTIGA Trust M` silicon bring-up, optical camera/LCD tuning, Testnet 2-of-3 signing, and shipping 5 Rev-B units to community reviewers.

---

## 2. Prior ZCG Context (Dec 2026)

| Precedent | Status | Relevance to This Design |
| :--- | :--- | :--- |
| **Zcash SeedSigner** (`#411` $65k / `#429` $30k) | Declined (Sept 2026) | Declined over missing SE, RPi Zero hobbyist form factor, Zodl dependency, and budget. We use a custom 4-layer `STM32U585` + SE PCB, ship a standalone `host-coordinator-cli`, finish Stage-0 first, and request `$26.5k`. |
| **On-device CT Halo2 proving** | Declined (Sept 2026) | ZCG confirmed proving belongs on the host coordinator via PCZT. Zero Halo2 proving runs on our hardware. |
| **LeekWallet** (`ESP32-S3`) / **ZFirm & FlipZcash** (`CDRG #28`, $16,875) | Community / CDRG | Single-sig only, no shipped SE, ESP32/BLE/USB attack surface. We remove all RF silicon and add SE + 2-of-3 FROST. |
| **Keystone 3 Pro** / **OneKey (`#228`, $45k)** / **Ledger** | Commercial / Approved | Closed PCB hardware, single-sig Orchard only. We keep `ur:zcash-pczt` compatibility while adding open PCB + native 2-of-3 FROST. |
| **Frostsnap** | Bitcoin only | ESP32, USB-chained, no SE/PIN, Bitcoin Taproot only. |
| **Khadim `frost-zec` (`#490`, $16.5k)** | Approved (Nov 2026) | Complementary software co-signing spec. Our `InteropEnvelope` and `ur:zcash-frost-*` frames target direct compatibility. |

---

## 3. Architecture & Honest Security Boundary

### What the Secure Element Does and Does Not Do
Neither `TROPIC01` nor `OPTIGA Trust M` accelerates Pasta/Pallas curves. Constant-time RedPallas FROST math (`reddsa` + `frost-rerandomized`) and fail-closed `ZIP-374` PCZT / `ZIP-244` verification run inside `STM32U585VIT6` internal SRAM (`786 KiB`, no external RAM) and immediately `zeroize` secret shares, KEKs, and nonces.

The SE enforces three properties an MCU alone cannot:
1. **PIN brute-force lockout & wipe:** 5 failed PIN attempts wipe the 256-bit share-wrapping KEK in SE NVM.
2. **Monotonic anti-rollback counter for FROST nonces:** Every Round-1 commit increments the SE hardware monotonic counter (`TROPIC01` 16×32-bit / `OPTIGA` 4×32-bit) and binds Round-2 to that epoch. Rolling back MCU flash cannot force nonce reuse (`SeError::RollbackDetected`).
3. **Encrypted MCU–SE bus & attestation:** `Noise_XX` over `SPI2` (`TROPIC01`) or Shielded I²C over `I2C3` (`OPTIGA`), plus factory attestation keys.

See [SECURITY_THREAT_MODEL.md](./SECURITY_THREAT_MODEL.md) for the full STRIDE and fault-injection analysis.

### Hardware Summary
- **MCU:** `STM32U585VIT6` (LQFP100, `C5270985`, Cortex-M33 @ 160 MHz, 2 MB Flash, 786 KB SRAM, TrustZone-M, DCMI, hardware `RNG`, active `TAMP`, zero Wi-Fi/BLE radio). Upgraded from LQFP64 after DS13086 pinmux check revealed DCMI/SPI/I²C collisions; `0` pin/EXTI conflicts across 4 isolated buses.
- **SE:** Primary `TROPIC01` (QFN32, `SPI2`, rail-switched via `Q2 AO3401A` on active-LOW `PE15`, `R6` tied to `SE_3V3`); fallback `OPTIGA Trust M` (`SLS32AIA010MH`, `I2C3`) behind the same `SeTransport` trait.
- **Optical & UI:** `OV2640`/`GC0308` 8-bit DVP camera (`320×240` grayscale into static `150 KiB` DMA buffer), `2.4"` `ST7789` SPI LCD (`C2894931` 2.50 mm header, zero-framebuffer scanline QR rendering), 5-way tactile D-pad, 2 status LEDs.
- **Power & Tamper:** Power-only USB-C (`J1`, `5.1 kΩ` CC1/CC2, `D+/D-/SBU` and MCU `PA11/PA12` NC), `F1` (`500 mA` PPTC) -> `D1` (`SMBJ5.0A` TVS) -> `Q1` (`AO3401A` reverse-polarity P-MOS + `R3`/`D2`) -> `3.3V` / `2.8V` / `1.5V` LDOs; `SW6` (`C&K HDT0001`) wired `PA0 (TAMP_OUT1) -> PC13 (TAMP_IN1)` (optional DNP `R24` passive GND). Default build is battery-free with an optional DNP `VBAT` retention pad.
- **Dual-Track PCB & Enclosure:** `56.00 × 108.00 mm` 4-layer `JLC04161H-7628` PCB in both plain-text Git-auditable **KiCad 8/9** (`hardware/kicad/`, `145/145` checks) and live-verified **EasyEDA Pro Web V4** (`hardware/easyeda/fab/`, `pcb drc: 0` violations, `71/71` multi-pin nets routed, `3,586` orthogonal tracks, `445` vias `0.25/0.45 mm`, Gerbers/CPL/BOM/3D/PDFs/`.epro2` ready). 2-piece MJF PA12 enclosure (`61 × 113 × 16 mm`) verified at extreme positive PCB tolerance (`1.72 mm` thickness, `+0.10 mm` per edge) + `±0.15 mm` MJF.

---

## 4. Stage-0 Measured Results (Reproducible via CI)

| Check | Result |
| :--- | :--- |
| Host crypto, SE sim, optical QR & coordinator (`cargo test --workspace`) | **`42/42` PASS**, `0` clippy warnings (`pczt 0.10`, `orchard 0.16`, `reddsa 0.5.2`, `frost-rerandomized 3.0`, `zcash_address 0.14`, `zeroize 1.8.2`) |
| Bare-metal Cortex-M33 QEMU (`mps2-an505`, `firmware-qemu`) | **`6/6` PASS** (`QEMU_EXIT=0`): **`509.21 KiB`** `.text+.rodata` (`511.15 KiB` total Flash), **`202.96 KiB`** peak RAM (`25.8%` of `786 KiB` SRAM) |
| `STM32U585VIT6` release builds (`embassy-stm32 0.6`, `firmware-stm32u5`) | Route A (`se-tropic01`): **`454.38 KiB`** / Route B (`se-optiga`): **`454.58 KiB`** `.text+.rodata`; `--features passive-tamper` PASS; `0` warnings |
| Optical QR & UR 2.0 (`320×240`, `#![forbid(unsafe_code)]`) | `86.1 KiB` single decode, `96.6 KiB` 4 KiB multi-part RX, 2,048-frame `deg>=2` flood capped at `145.2 KiB <= 160 KiB`; 33% drop E2E passes in `0.35s` |
| Hardware verification & live EasyEDA Pro fab package | KiCad `verify_hardware.py`: **`145/145` PASS**; EasyEDA Pro native `pcb drc`: **`passed: true`, `0` violations**, `pcb check`: `ERROR=0`; all `hardware/easyeda/fab/` files verified in CI |
| 100-unit turnkey BOM (incl. 4L PCB, PCBA, LCD, camera, MJF enclosure) | **Route A (`TROPIC01`): `$30.580`** (`$16.530` elec) / **Route B (`OPTIGA`): `$27.473`** (`$13.423` elec) |

---

## 5. Stage-1 Milestones & Budget ($26,500 USD / 13 Weeks)

All payouts are milestone-gated on public GitHub verification (code, lab logs, Testnet TXID, video, and shipped units).

| Milestone | Weeks | Payout | Deliverables & Acceptance |
| :--- | :---: | :---: | :--- |
| **M1: Rev-A Fab, Bring-Up & Silicon SE Drivers** | 1–4 | **$8,500** | Order & assemble 10× Rev-A boards (5× Route A `TROPIC01` + 5× Route B `OPTIGA`) from `hardware/easyeda/fab/` + MJF enclosures; verify power rails, protection chain, zero USB `D+/D-` continuity, active `TAMP_IN1` wipe, and real silicon SE PIN lockout + monotonic counter + attestation on `STM32U585`. |
| **M2: Optical QR Tuning, Clear-Sign UI & Testnet Ceremony** | 5–9 | **$9,500** | Tune `OV2640`/`GC0308` DCMI QR capture (`>= 4 fps` steady-state), finish `ST7789` Clear-Sign UI, execute a live physical air-gapped 2-of-3 Orchard FROST ceremony broadcasting a real Zcash Testnet shielded TXID (with raw video), fold Rev-A errata into Rev-B files. |
| **M3: Interop (`#490` & `ur:zcash-pczt`), Reproducible Builds & Eval Units** | 10–13 | **$8,500** | Verify wire/QR interop with `frost-zec` (`#490`) and `ur:zcash-pczt`, finalize `Dockerfile.reproducible` signed release manifest + TrustZone/RDP2 hardening guide, ship **5× assembled Rev-B units** (3-signer kit + 2 reviewer units) to ZCG-designated reviewers. |

### Cost Breakdown ($26,500)
- Engineering (firmware, silicon SE drivers, optical tuning, interop — ~390 hrs @ ~$50/hr): **$19,500**
- Rev-A + Rev-B 4-layer PCBA, `TROPIC01`/`OPTIGA` sourcing, stencils & MJF enclosures (~15 boards across 2 spins): **$4,200**
- Bench fixtures & international shipping of 5 eval units to ZCG reviewers: **$1,800**
- CI/reproducible release infrastructure & updated Rev-B DFM docs: **$1,000**

---

## 6. Post-Stage-1 Path (Separate Future Scope)

Not part of this grant request. After Stage-1 Rev-B units are validated by community reviewers:
1. External security audit (hardware fault-injection + Rust firmware audit via follow-on ZCG or Coinholder-Directed Retroactive Grants).
2. Opt-in co-integration with Zodl, Zkool, Zafu, and Konclave once physical units are in maintainers' hands.
3. Small-batch DIY/assembled kit sales (Tindie / Crowd Supply) to keep hardware distribution self-sustaining.
