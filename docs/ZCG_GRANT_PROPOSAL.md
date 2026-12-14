# Zcash Community Grants (ZCG) Proposal — Stage-1 Hardware Prototype & Interoperable FROST Signer

> **Project Title:** Open-Hardware Air-Gapped QR Shielded FROST 2-of-3 Signer (`STM32U585` + `TROPIC01`)  
> **Repository:** [https://github.com/kannon007/zcash-frost-hw-signer](https://github.com/kannon007/zcash-frost-hw-signer)  
> **Stage-1 Funding Request:** **$26,500 USD** (Milestone-Gated across 3 Milestones / 13 Weeks)  
> **Prerequisites Already Completed (Stage-0, $0 Requested):** Verified `#![no_std]` Rust `ZIP-374` PCZT + `ZIP-312` RedPallas FROST 2-of-3 firmware executing in ARM Cortex-M33 QEMU (`42/42` host tests, `6/6` QEMU tests), virtual optical QR loopback, Dual-Track 4-layer open-source PCB (KiCad 8/9 `145/145` PASS + live EasyEDA Pro Web V4 `0-DRC` build with complete JLCPCB Gerber/CPL/BOM/3D/PDF/`.epro2` manufacturing package already committed), dual-SE BOM (`$30.580` / `$27.473` < `$35`), extreme-tolerance 3D enclosure CAD, and automated GitHub Actions CI.  
> **License:** Dual MIT / Apache-2.0 (Firmware & Protocol) + CERN-OHL-S v2 (Open Hardware Schematics, PCB & Enclosure)

---

## 1. Executive Summary & Problem Statement

Zcash's shielded custody stack has reached an inflection point: **ZIP-374 (PCZT)** cleanly decouples transaction proving from signing, **ZIP-312** standardizes unlinkable re-randomized **FROST RedPallas** threshold signatures for Orchard, and recent ZCG-funded software initiatives—most notably **Khadim (`ZCG #490`, $16,500 approved Nov 2026)** alongside software vaults such as **Konclave**, **Zafu**, **NoirWallet**, and **Zenith**—are delivering software FROST co-signing workflows.

Yet **one critical layer remains completely missing** from the Zcash ecosystem:

> **There is currently NO open-hardware, Secure-Element-backed, air-gapped QR signing device capable of native 2-of-3 Orchard shielded FROST custody.**

High-value individual holders, Zcash DAOs, grant committees, and family treasuries face an unacceptable binary today:
1. **Commercial Single-Sig Hardware Wallets** (Keystone 3 Pro + Zodl, OneKey, Ledger): closed-source PCB/schematics and **single-sig only**—zero native Zcash FROST 2-of-3 threshold support.
2. **Software-Only FROST Vaults** (Khadim `frost-zec`, Zafe, Zkool, Konclave, Zafu, NoirWallet, Zenith): excellent protocol orchestration, but key shares sit on general-purpose connected phones/laptops vulnerable to malware and OS compromises.
3. **Hobbyist / Radio-Equipped DIY Signers** (ESP32 / Flipper Zero / Raspberry Pi Zero concepts): carry Wi-Fi/BLE radios, lack a shipped Secure Element, or remain single-sig only.

This proposal closes that gap with **zero speculative R&D risk**. Before asking ZCG for a single dollar, we built and verified **Stage-0** locally on PC, bare-metal ARM Cortex-M33 QEMU (`mps2-an505`), live EasyEDA Pro Web V4 (`4.1.128`), and automated GitHub Actions CI: real upstream `pczt` + `reddsa` + `frost-rerandomized` cryptography (`42/42` host + `6/6` QEMU PASS), real `320×240` pixel QR encode/decode loopback, a **Dual-Track 4-layer open-hardware PCB** (`STM32U585VIT6` + `TROPIC01` with `OPTIGA Trust M` fallback) verified both in KiCad 8/9 (`145/145` automated checks) and live in EasyEDA Pro (`pcb drc: passed: true / 0 violations`, `71/71` multi-pin nets routed, complete JLCPCB Gerber/CPL/BOM/3D/PDF/`.epro2` package already in `hardware/easyeda/fab/`), dual BOMs under `$35` (`$30.580` / `$27.473` @ 100u), and a tolerance-verified 3D enclosure.

**Stage-1 ($26,500 over 13 weeks)** turns this tape-out-ready Stage-0 engineering baseline into **physical Rev-A/Rev-B assembled hardware prototypes** (ordered directly from the already-published `hardware/easyeda/fab/` package on Week 1), real `STM32U585` + `TROPIC01` / `OPTIGA Trust M` silicon validation, camera/LCD optical tuning, and live air-gapped QR interoperability with Khadim `#490` (`frost-zec`) and `ur:zcash-pczt` coordinators.

---

## 2. Competitive Landscape & Lessons Learned from ZCG Precedents (Verified Dec 2026)

Every design choice in this proposal directly incorporates technical feedback from prior ZCG and CDRG reviews:

| Project / Ecosystem Precedent | Status / Funding (Verified Dec 2026) | Hardware & Air-Gap Profile | Secure Element (SE) | Native Orchard FROST 2-of-3 | Key Gap Addressed by This Project |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Zcash SeedSigner** (Biglup Labs) | ZCG `#411` ($65,000) & `#429` ($30,000) **DECLINED Sept 2026** | Raspberry Pi Zero hobbyist SBC, camera/LCD | **None** | No (single-sig only) | ZCG rejected lack of SE, hobbyist SBC model, premature Zodl dependency, and high upfront ask. We deliver custom 4-layer MCU+SE PCB, zero radio, Stage-0 code first, and $26.5k ask. |
| **LeekWallet Zcash** (`0xOucan`) | Community DIY (~$25–$30) | ESP32-S3 (on-chip Wi-Fi/BLE radio), QR/USB/BLE | None shipped (bench-testing OPTIGA Trust M) | No (single-sig PCZT) | Removes all wireless silicon (`STM32U585`), ships primary open `TROPIC01` SE + `OPTIGA` fallback, adds native 2-of-3 FROST. |
| **ZFirm/ZFlip** (`zlab.cash`) & **FlipZcash / Open-Source HW SDK** (`wh00hw`) | Q4 2026 CDRG `#28` ($16,875) | Flipper Zero over BLE/USB (no QR camera) | **None** | No (single-sig only) | Adds optical QR air-gap, power-only USB-C (no data lines), dedicated SE, and 2-of-3 FROST. |
| **Keystone 3 Pro** (`Cypherpunk` + Zodl, formerly Zashi) | Commercial shipping | Air-gapped QR (`ur:zcash-pczt`), closed PCB/schematics | Triple SE (closed design) | No (single-sig only) | Delivers 100% open-source KiCad/EasyEDA PCB + open RISC-V SE (`TROPIC01`) + native 2-of-3 FROST while preserving `ur:zcash-pczt` compatibility. |
| **OneKey / Ledger / KeepKey** | OneKey `#228` ($45,000 approved Mar 2026); KeepKey declined Jul 2026 | Commercial closed hardware, USB/BLE | Commercial SE | No (single-sig Orchard/Transparent) | Open-hardware + air-gapped QR + native shielded FROST 2-of-3. |
| **Frostsnap** | Bitcoin Taproot hardware | ESP32, USB/serial daisy-chained (no QR) | Deliberately **NO SE** & **NO PIN** | Bitcoin Taproot only | Adds Zcash Orchard RedPallas, dedicated SE PIN lockout + monotonic anti-rollback, and air-gapped QR. |
| **Khadim** (`frost-zec`) & Software Vaults (`Konclave`, `Zafu`, `NoirWallet`, `Zenith`) | Khadim ZCG `#490` ($16,500 approved Nov 2026), tested with `Zafe`/`Zkool` | Software-only (phones/laptops) | Host OS only | **Yes (Software)** | **Complementary partner:** Khadim `#490` defines interoperable shielded FROST co-signing; we provide the dedicated SE-backed air-gapped hardware signer it plugs into! |
| **On-Device Constant-Time Halo2 Proving Research** | **DECLINED Sept 2026** by ZCG | N/A | N/A | N/A | ZCG explicitly confirmed proving belongs on the host coordinator via `ZIP-374` PCZT. Our firmware does **zero** Halo2 proving on device. |

### Directly Answering ZCG's Top 4 Historical Objections
1. **"No Secure Element / Hobbyist Toy":** We ship a custom 4-layer JLCPCB-manufacturable PCB centered on `STM32U585` (TrustZone-M, hardware `TAMP` active tamper erase, zero RF silicon) paired with Tropic Square **`TROPIC01`** (openly auditable RISC-V SE, QFN32, encrypted Noise SPI channel) plus an **`OPTIGA Trust M`** (`SLS32AIA010MH`) fallback behind our `#![no_std]` `SeTransport` trait.
2. **"Premature Dependency on Third-Party Wallet Integration (e.g., Zodl)":** We ship our own standalone open-source `host-coordinator-cli` in Stage-0 and align directly with **Khadim `#490` (`frost-zec`)** and standard **`ur:zcash-pczt`** so the device is 100% usable on day one without requiring any upstream wallet team to block our milestones.
3. **"Unverified Paperware / High Upfront Budget":** Stage-0 is already built, compiled for `thumbv8m.main-none-eabihf`, and executed end-to-end inside ARM Cortex-M33 QEMU **before** grant submission. Stage-1 requests a disciplined **$26,500** strictly for real PCB fabrication, hardware bring-up, silicon SE integration, and live optical interop.
4. **"Unrealistic Security Claims about Secure Elements":** We state the cryptographic boundary with complete technical honesty (Section 3 below).

---

## 3. Technical Architecture & Honest Cryptographic Security Boundary

### Honest Security Boundary (Zero Over-Claiming)
COTS Secure Elements (`TROPIC01` and `OPTIGA Trust M`) do **not** implement native Pasta (`Pallas`/`Vesta`) or RedPallas elliptic curve acceleration. We never pretend otherwise. Instead, the SE enforces the **three critical hardware security invariants that an MCU alone cannot guarantee**:
1. **Hardware PIN Brute-Force Lockout & Auto-Wipe:** The 256-bit share-wrapping KEK never leaves SE NVM until a valid PIN is verified inside the SE; exceeding the retry ceiling permanently wipes the KEK.
2. **Hardware Monotonic Nonce-Epoch Anti-Rollback Counter:** FROST Schnorr signatures suffer catastrophic secret-share recovery if a Round-1 nonce is ever reused across two messages (e.g., via MCU flash snapshot rollback). Before emitting any Round-1 commitment, our signer atomically advances the SE's hardware monotonic counter (`TROPIC01` 16×32-bit / `OPTIGA Trust M` 4×32-bit) and binds Round-2 signing strictly to that epoch. Rolling back MCU flash cannot roll back the SE counter, defeating nonce-reuse extraction deterministically.
3. **Encrypted MCU–SE Bus & Hardware Attestation:** `TROPIC01` communicates over an encrypted Noise SPI session (`OPTIGA Trust M` over Shielded I²C), preventing passive logic-analyzer bus sniffing, while factory-provisioned SE keys attest device authenticity.

Meanwhile, **constant-time RedPallas FROST signing** (`reddsa` + `frost-rerandomized`) and **`ZIP-374` PCZT / `ZIP-244` sighash verification** execute inside `STM32U585`'s internal TrustZone-M SRAM (786 KB internal SRAM, zero external RAM), immediately scrubbing secret shares, KEKs, and Round-1 nonces via `zeroize` upon completion or error. Full formal analysis is provided in [SECURITY_THREAT_MODEL.md](./SECURITY_THREAT_MODEL.md).

### Hardware Architecture Summary
- **MCU:** **`STM32U585VIT6`** (LQFP100, non-SMPS `STM32U585VITx`, LCSC `C5270985`, ARM Cortex-M33 @ 160 MHz, 2 MB Flash, 786 KB SRAM, TrustZone-M, hardware DCMI, active `TAMP`, **zero Wi-Fi/BLE radio**; upgraded from LQFP64 after DS13086 datasheet verification identified unresolvable DCMI/I²C/SPI collisions, achieving 0 pin conflicts and 0 EXTI conflicts across 4 isolated serial buses).
- **Secure Element:** Primary **`TROPIC01`** (QFN32, dedicated `SPI2` `Noise_XX` encrypted channel, ~237 KiB NVM, 16×32-bit monotonic counters, `Q2` `AO3401A` rail-reset on `PE15` `SE_PWR_EN_N` active-LOW with `R6` tied to `SE_3V3`) + fallback **`Infineon OPTIGA Trust M`** (`SLS32AIA010MH`, USON-10, dedicated `I2C3` Shielded Connection) via `#![no_std]` `SeTransport`.
- **Optical Air-Gap:** `OV2640`/`GC0308` 8-bit DVP camera (`320×240` grayscale via `DCMI`+`GPDMA` + `I2C4` SCCB) + `2.4"` `ST7789` IPS `SPI1` LCD (`240×320` clear-sign UI + animated UR QR output via zero-framebuffer scanline streaming, low-profile `PZ254-1-08-Z-8.5` `C2894931` header).
- **Power-Only USB-C & Tamper:** `J1` (`TYPE-C-31-M-12`, `+0.80 mm` overhang into `1.80 mm` dual-shell boot pocket) with `5.1 kΩ` `R1`/`R2` CC1/CC2 pull-downs, `D+`/`D-`/`SBU` and MCU `PA11`/`PA12` physically NC; input protection chain `F1` (`1206L050/15YR` `500 mA` PPTC) $\rightarrow$ `D1` (`SMBJ5.0A` 600 W TVS) $\rightarrow$ `Q1` (`AO3401A` P-MOS with `R3` `100 kΩ` + `D2` `BZT52C6V8` Zener gate clamp) $\rightarrow$ `U2` `AP2112K-3.3` (`3.3V`), `U3` `ME6211C28` (`2.8V` Cam), `U4` `ME6211C15` (`1.5V` Cam from `3V3`); internal enclosure detector switch `SW6` (C&K `HDT0001` `SPST-NO` held closed by solid molded boss) on `TAMP_IN1` (`PC13`) + default active excitation `TAMP_OUT1` (`PA0`, optional DNP `R24` passive GND).
- **Dual-Track Open PCB & Enclosure:** REV 1.1 4-layer JLCPCB `JLC04161H-7628` ENIG PCB (`56.00 × 108.00 mm`, `99` footprints, `73/73` nets matched across KiCad 8/9 and EasyEDA Pro Web V4 `4.1.128`) maintained under a **Web3 Dual-Track Open Hardware** model: (1) plain-text Git-auditable **KiCad 8/9** (`hardware/kicad/`, `CERN-OHL-S v2`, `637` routed segments, `74` vias, `0` `< 0.127 mm` DRC violations, `B.Cu` mirrored, `145/145` PASS in `verify_hardware.py`) and (2) live-verified **EasyEDA Pro Web V4 (`4.1.128`)** (`hardware/easyeda/fab/`, **`pcb drc: passed: true / 0 violations`**, **`pcb check: ERROR=0`**, `71/71` multi-pin nets routed, `3,586` pure-orthogonal tracks, `445` vias `0.25/0.45 mm`, `4` solid copper pours, complete JLCPCB Gerber/CPL/BOM/3D/PDF/`.epro2` package ready for Week-1 EVT-0 fabrication). Housed inside a 2-piece MJF PA12 enclosure (`61.00 × 113.00 × 16.00 mm`) verified at extreme positive PCB tolerance (`1.72 mm` thickness, `+0.10 mm` per edge) + `±0.15 mm` MJF shell tolerance.

---

## 4. Stage-0 Completed Proof-of-Work Evidence (Verified Locally)

Before requesting ZCG funding, the following engineering artifacts were built, cross-compiled for `thumbv8m.main-none-eabihf`, executed in real QEMU Cortex-M33 emulation, and independently audited in this repository:

| Verification Dimension | Target Constraint | Measured Stage-0 Result | Evidence / Command |
| :--- | :--- | :--- | :--- |
| **Upstream Cryptography & Security Tests** | 100% real `pczt 0.10.0`, `orchard 0.16.0`, `reddsa 0.5.2`, `frost-rerandomized 3.0.0`, `zcash_address 0.14.1`, `zeroize 1.8.2` (`#![no_std]`) | **15/15 PASS** (`4/4` `frost-signer-core` + `11/11` `se-sim`, 0 warnings, `thumbv8m.main-none-eabihf` check & clippy PASS; fail-closed against redacted drains, spoofed UAs, deshielding drains, rollback & PIN brute-force) | `cargo test -p frost-signer-core -p se-sim` |
| **Virtual Optical QR Loopback (`320×240` pixels)** | Real pixel rasterize + `#![no_std]` pixel decode + UR fountain (`< 120 KiB` single-frame RAM, bounded flood heap) | **22/22 PASS** (`#![forbid(unsafe_code)]`, `86.1 KiB` single decode / `96.6 KiB` 4 KiB multi-part RX, hostile `deg>=2` flood capped at `145.2 KiB <= 160 KiB`, 0 warnings, Cortex-M33 release PASS) | `cargo test -p qr-ur-transport` |
| **QEMU Cortex-M33 (`mps2-an505`) Execution** | Full 2-of-3 DKG + PCZT + R1/R2 + optical QR + Ed25519 attestation + Rollback / PIN Wipe Rejection | **6/6 PASS (Exit Code 0)** in QEMU 6.2.0 `mps2-an505` (real `4,666 B` v5 Orchard PCZT, heterogeneous `TROPIC01`+`OPTIGA` w/ Ed25519 `SeAttestation::verify`, `30`-frag optical QR, dual `SpendAuth` verify, rollback & 5-retry PIN wipe verified) | `qemu-system-arm -M mps2-an505 ... firmware-qemu` |
| **Cortex-M33 ELF Flash Footprint (`firmware-qemu`)** | `< 512 KiB` `.text + .rodata` (inside `2,048 KiB` STM32U585 Flash) | **`509.21 KiB`** (`.text = 416,472 B`, `.rodata = 104,964 B` $\rightarrow$ `521,436 B`; total Flash incl. `.vector_table = 511.15 KiB` / `25.0%` of STM32U585 Flash) | `llvm-size -A crates/firmware-qemu/.../firmware-qemu` |
| **Cortex-M33 Total RAM (`firmware-qemu`)** | `< 380 KiB` (inside `786 KiB` STM32U585 SRAM) | **`202.96 KiB` (`207,832 B` — `25.8%` of STM32U585 SRAM)**: `324 B` static (excl. heap arena) + `147.21 KiB` (`150,744 B`) peak heap + `55.43 KiB` (`56,764 B`) stack-paint watermark | Real `TrackingAllocator` + `0xA5A5_A5A5` watermark in QEMU |
| **STM32U585VIT6 Bare-Metal Firmware Compile** | Clean `--release` build for `thumbv8m.main-none-eabihf` (`embassy-stm32 0.6.0`, Route A & Route B, hardware `p.RNG` TRNG, X25519 ECDH, static camera DMA) | **Route A (`se-tropic01`): `454.38 KiB`** `.text+.rodata` (`465,288 B`; `256 KiB` heap + `150 KiB` / `153,600 B` static camera DMA + `9,344 B` static) / **Route B (`se-optiga`): `454.58 KiB`** (`465,488 B`; `8,592 B` static); `--features passive-tamper` PASS; 0 warnings | `(cd crates/firmware-stm32u5 && cargo build --release --target thumbv8m.main-none-eabihf)` |
| **Host Coordinator E2E 2-of-3 Shielded Ceremony** | Valid RedPallas SpendAuth sig over real `ZIP-374` PCZT via optical QR | **5/5 PASS (`0.35s`, 0 warnings)** — 33% QR frame loss (`61` emitted, `20` dropped, `41` decoded), bit-for-bit `ZIP-244` sighash `fc5495b4...c5cd`, `SpendAuth` sig `244b65d0...0a927` accepted by upstream `pczt::Signer` (`4,730 B` signed PCZT) | `cargo test --release -p host-coordinator-cli` |
| **Open PCB (KiCad Track), Pinmux & Tolerance** | 0 pin conflicts, 0 copper DRC violations, power protection verified, `1.72 mm` / `+0.10 mm` + `±0.15 mm` MJF fit | **145/145 PASS** (`STM32U585VIT6` LQFP100, `0` pin/EXTI conflicts, `637` segments / `74` vias `0` `<0.127 mm` DRC shorts, `B.Cu` mirrored, `+0.15 mm` inlay / `+0.06 mm` axial play, 3D STL ray-cast verified) | `python -B hardware/scripts/verify_hardware.py` |
| **Live EasyEDA Pro Web V4 (`4.1.128`) `0-DRC` Fab Package** | Live native `pcb drc` 0 violations, 100% net parity, unmodified JLCPCB manufacturing package ready to order | **`pcb drc: passed: true` (`0` violations)** · **`pcb check: ERROR=0`** · `71/71` multi-pin nets routed (`73/73` nets matched, `3,586` pure-orthogonal tracks, `445` vias `0.25/0.45 mm`, `4` pours) · Official `hardware/easyeda/fab/`: Gerber (`18` files, `409 KB`), CPL (`99/99`), Official BOM (`34` rows / `83` parts, `34/34` LCSC C-numbers), 3D OBJ+MTL (`2.73 MB`) + board STEP (`2.19 MB`), `4` single + `1` combined schematic PDF, native `.epro2` (`989 KB`) | [`hardware/easyeda/EASYEDA_BUILD_REPORT.md`](../hardware/easyeda/EASYEDA_BUILD_REPORT.md) & [`EXPORT_MANIFEST.md`](../hardware/easyeda/fab/EXPORT_MANIFEST.md) |
| **Unit BOM Cost @ 100 pcs (Route A / Route B)** | `< $35.00` USD turnkey (incl. 4L ENIG PCB, PCBA, LCD, Camera, Enclosure) | **Route A (`TROPIC01`): `$30.580 USD`** (`$16.530` elec + `$14.050` fab/mech) / **Route B (`OPTIGA Trust M`): `$27.473 USD`** (`$13.423` elec + `$14.050` fab/mech) | [`BOM_routeA_tropic01.csv`](../hardware/bom/BOM_routeA_tropic01.csv) & [`BOM_routeB_optiga.csv`](../hardware/bom/BOM_routeB_optiga.csv) |
| **Automated CI & Reproducible Builds** | Continuous zero-warning verification across host, QEMU Cortex-M33, STM32U585 & hardware checks | **GitHub Actions CI (`.github/workflows/ci.yml`)** + pinned `Dockerfile.reproducible` (`rust:1.92.0`) covering `42/42` host tests, `6/6` QEMU, dual-SE STM32U585 builds, `145/145` HW checks & `hardware/easyeda/fab/` audit | [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) & [`Dockerfile.reproducible`](../Dockerfile.reproducible) |

> **Hardware Tape-Out Readiness Note:** Unlike paperware proposals that begin schematic capture after grant approval, our JLCPCB 4-layer Gerber (`gerber_zcash_frost_signer.zip`), pick-and-place (`CPL_easyeda_official.csv`), official BOM (`BOM_easyeda_official.csv`), native `.epro2`, and bilingual EVT-0 ordering/bring-up SOP ([`EVT0_ORDER_AND_BRINGUP_GUIDE.md`](./EVT0_ORDER_AND_BRINGUP_GUIDE.md)) are **already verified at `0` native DRC violations and committed in this repository**—enabling Rev-A EVT-0 fabrication orders on Day 1 of Stage-1 Milestone 1.

---

## 5. Stage-1 Grant Budget & Milestone Schedule ($26,500 USD / 13 Weeks)

All Stage-1 funds are strictly milestone-gated and paid **only upon public, reproducible verification** of each milestone's deliverables on GitHub (open KiCad/Gerbers, reproducible firmware hashes, video demos, and hardware unit delivery to ZCG/community reviewers).

### Milestone Breakdown

| Milestone | Duration | Payout (USD) | Core Objectives & Verifiable Deliverables | Acceptance Criteria |
| :--- | :--- | :---: | :--- | :--- |
| **M1: Rev-A Hardware Fabrication, Bring-Up & Physical SE Driver Validation** | Weeks 1–4 (4 weeks) | **$8,500** | 1. Fabricate & assemble 10× Rev-A 4-layer PCBA boards (5× Route A `TROPIC01` + 5× Route B `OPTIGA Trust M` validation units) directly from the already-verified Stage-0 `hardware/easyeda/fab/` JLCPCB package + MJF PA12 enclosures.<br>2. Electrical bring-up & oscilloscope verification of `PPTC + TVS + AO3401A` input protection, `3.3V`/`2.8V`/`1.5V` power rails, and zero USB `D+`/`D-` continuity.<br>3. Validate real silicon **`TROPIC01` Noise SPI session** (and `OPTIGA Trust M` I²C fallback): live hardware PIN retry lockout/wipe, live hardware monotonic counter increment, and hardware attestation verification on real `STM32U585` silicon.<br>4. Verify physical `TAMP_IN1` enclosure switch erasure of Backup SRAM on real boards. | Verified Rev-A fabrication lot + lab test report & oscilloscope captures, open-source silicon `SeTransport` integration test logs passing on physical `STM32U585` + `TROPIC01`/`OPTIGA` hardware, video demo of real PIN wipe & tamper trigger. |
| **M2: Optical Air-Gap Pipeline, Clear-Sign UI & On-Hardware 2-of-3 FROST Ceremony** | Weeks 5–9 (5 weeks) | **$9,500** | 1. Tune real `GC0308`/`OV2640` DCMI+GPDMA exposure/contrast and optimize `#![no_std]` QR pixel decoder for fast animated UR scanning (`>= 4 fps` steady-state) under indoor/daylight lighting.<br>2. Complete `ST7789` `240×320` Clear-Sign UI (PIN keypad, 2-of-3 DKG progress & Group VK fingerprint check, Orchard Unified Address / amount / fee / memo inspection, animated QR emitter, tamper/wipe alerts).<br>3. Execute complete **physical 3-device air-gapped 2-of-3 Orchard FROST DKG + shielded spend signing ceremony** (2 real hardware signers + 1 coordinator) producing a live **Zcash Testnet** broadcast shielded transaction.<br>4. Address Rev-A hardware errata into **Rev-B release-candidate PCB & enclosure** files. | Live video + Zcash Testnet TXID signed purely via animated QR across 2 physical hardware units; measured on-hardware signing latency & QR decode throughput benchmark; Rev-B KiCad & OpenSCAD updates committed. |
| **M3: Ecosystem Interop (`Khadim #490` & `ur:zcash-pczt`), Reproducible Builds & Community Dev-Kit Handoff** | Weeks 10–13 (4 weeks) | **$8,500** | 1. Interoperability verification with **Khadim (`ZCG #490` `frost-zec`)** co-signing envelopes and standard **`ur:zcash-pczt`** (compatibility matrix tested against `host-coordinator-cli` + open-source Zcash coordinator tools).<br>2. Finalize deterministic reproducible build pipeline (`Dockerfile.reproducible`), signed firmware release manifest, and TrustZone + RDP Level 2 production hardening guide.<br>3. Ship **5× assembled Rev-B developer evaluation units** (3-signer 2-of-3 kit + 2 reviewer units) to ZCG-designated community reviewers / Zcash ecosystem engineers for independent hands-on verification.<br>4. Publish updated Rev-B Dual-Track open-hardware manufacturing release (KiCad 8/9 `CERN-OHL-S v2` + EasyEDA Pro `.epro2` & JLCPCB Gerber/BOM/CPL, updated assembly/rework SOP, user & developer documentation). | Independent reviewer confirmation of reproducible SHA-256 firmware build + successful 2-of-3 Testnet ceremony on shipped physical units; complete public GitHub release under MIT/Apache-2.0 & CERN-OHL-S v2. |
| **Total Stage-1** | **13 Weeks** | **$26,500** | **Production-ready Open-Hardware Air-Gapped FROST 2-of-3 Zcash Signer Reference Design + 5 Shipped Eval Units** | All 3 milestones verified publicly on GitHub & Testnet. |

### Transparent Stage-1 Cost Allocation ($26,500)
- **Embedded Rust Firmware, SE Silicon Drivers, Optical Tuning & Interop Engineering** (~390 hrs @ ~$50/hr discounted open-source rate): **$19,500**
- **Rev-A + Rev-B 4-Layer PCBA Prototyping, `TROPIC01`/`OPTIGA` Silicon Sourcing, Stencils & CNC/SLA Enclosures (2 spins, ~15 boards total):** **$4,200**
- **Test Rig, Logic Analyzer / Power-Glitch Bench Fixtures & International Shipping of 5 Eval Units to ZCG Reviewers:** **$1,800**
- **Documentation, Reproducible CI Release Infrastructure & Manufacturing DFM Packaging:** **$1,000**

---

## 6. Stage-2 Roadmap (Post-Stage-1, Separate Future Decision)

Stage-1 deliberately stops at **verified Rev-B open hardware + live Testnet 2-of-3 FROST interoperability + community reviewer units**. Upon successful Stage-1 acceptance, Stage-2 (funded via follow-on ZCG / Coinholder-Directed Retroactive Grants and/or self-sustaining open-hardware kit sales) will cover:
1. **Independent Third-Party Security & Cryptography Audit:** External hardware fault-injection (FI) + Rust firmware audit (e.g., Quarkslab / NCC / Trail of Bits / Least Authority) covering TrustZone boundaries, `TROPIC01` Noise channel, and RedPallas constant-time execution.
2. **Ecosystem Wallet Co-Integration:** Coordinate opt-in `ur:zcash-frost-*` / `ur:zcash-pczt` testing with Zodl, Zafe, Zkool, and Konclave maintainers once physical units are in their hands.
3. **Self-Sustaining Open-Hardware Distribution:** Small-batch (250–500 unit) DIY kits and pre-assembled units on Tindie / Crowd Supply at transparent BOM + modest assembly margin, eliminating perpetual grant dependence.
4. **Protocol Forward-Compatibility:** Track Zcash NU7 / Orchard-successor ZIPs and multi-threshold configurations (`t`-of-`n`, e.g., 3-of-5 organizational treasuries).

---

## 7. Risk Register & Mitigations

| Risk | Likelihood | Impact | Mitigation |
| :--- | :---: | :---: | :--- |
| **`TROPIC01` sample/lead-time delay** | Medium | Medium | Dual-SE `SeTransport` abstraction + Route B **`OPTIGA Trust M`** (`SLS32AIA010MH`, in-stock at DigiKey/Mouser/LCSC) PCB footprint ensures M1/M2 proceed with zero schedule slip regardless of single-vendor lead times. |
| **Camera QR focus/lighting variance on `320×240` DVP sensor** | Medium | Medium | Standardized 24-pin 0.5mm FPC supports drop-in `GC0308` or `OV2640` fixed-focus macro modules (10–25 cm focal plane); UR 2.0 fountain coding tolerates dropped frames cleanly. |
| **FPC connector solder defects during prototype rework** | Low | Medium | Enforced DFM/rework SOP (`HARDWARE_DFM_AND_ASSEMBLY.md`) requiring bottom preheater plate rather than hot-air rework on 0.5 mm FPC sockets. |
| **Coordinator protocol drift in Khadim `#490` (`frost-zec`)** | Low | Low | Versioned CBOR envelopes (`version: 1`) and isolated adapter layer in `frost-signer-core` allow zero-disruption wire alignment during M3. |
