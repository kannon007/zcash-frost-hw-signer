# Zcash Shielded FROST 2-of-3 Air-Gapped QR Hardware Signer

[![CI](https://github.com/kannon007/zcash-frost-hw-signer/actions/workflows/ci.yml/badge.svg)](https://github.com/kannon007/zcash-frost-hw-signer/actions/workflows/ci.yml)

An open-hardware, `#![no_std]` Rust, Secure-Element-backed **air-gapped QR hardware multisig signer** for **Zcash Orchard (`ZIP-374` PCZT + `ZIP-312` Re-Randomized FROST 2-of-3 RedPallas)**.

Built on **`STM32U585VIT6`** (LQFP100, ARM Cortex-M33, TrustZone-M, hardware `TAMP` active tamper erase, zero Wi-Fi/BLE radio) paired with **`TROPIC01`** (openly auditable RISC-V Secure Element, `SPI2` `Noise_XX` encrypted channel) and **`Infineon OPTIGA Trust M`** (`SLS32AIA010MH`, `I2C3` Shielded Connection) fallback behind a `#![no_std]` `SeTransport` trait.

> [!IMPORTANT]
> **Honest Security Boundary:** Commercial off-the-shelf Secure Elements (`TROPIC01` / `OPTIGA Trust M`) do **not** natively accelerate Zcash Pasta (`Pallas`/`Vesta`) or RedPallas elliptic-curve math. Instead, the Secure Element enforces **(1) hardware PIN brute-force lockout & auto-wipe** of the 256-bit share-wrapping KEK, **(2) a hardware monotonic nonce-epoch counter** preventing flash-rollback FROST nonce reuse (which leaks secret shares), and **(3) an encrypted MCU–SE bus channel + hardware attestation**. Constant-time RedPallas FROST signing executes inside `STM32U585` internal TrustZone-M SRAM and immediately scrubs secrets via `zeroize`. Halo2 zero-knowledge proving stays strictly on the host coordinator via `ZIP-374` PCZT.

---

## Stage-0 Live Proof (QEMU Cortex-M33 + 0-DRC 4-Layer PCB)

![Bare-metal ARM Cortex-M33 QEMU 6/6 and 2-of-3 Orchard FROST ceremony with 33% optical QR frame loss](./docs/assets/stage0_terminal_demo.gif)

![4-Layer PCB 3-panel review: Top, Bottom, and All 4 Layers with 0 DRC violations](./docs/assets/pcb_review_3panel.png)

---

## System Architecture

```mermaid
flowchart TB
    subgraph Host["Online Watch-Only Coordinator (Zero Spend Keys)"]
        Coord["host-coordinator-cli / Khadim frost-zec / PCZT Wallet\n(ZIP-374 Creator + IO Finalizer + Halo2 Prover)"]
    end

    subgraph AirGap["Optical Air-Gap (Animated UR 2.0 QR Frames)"]
        QRIn["ur:zcash-pczt / ur:zcash-frost-dkg / ur:zcash-frost-r1"]
        QROut["ur:zcash-fvk / ur:zcash-frost-dkg / ur:zcash-frost-r1 / ur:zcash-frost-r2"]
    end

    subgraph Hardware["Air-Gapped Hardware Signer (Zero Wi-Fi/BLE, Power-Only USB-C)"]
        MCU["STM32U585VIT6 (LQFP100, Cortex-M33 @ 160 MHz, 786 KB SRAM, 2 MB Flash)\nTrustZone-M + Active TAMP + DCMI"]
        SE["Secure Element (TROPIC01 SPI2 Noise_XX / OPTIGA Trust M I2C3 Shielded)\nPIN Lockout/Wipe + Monotonic Nonce-Epoch Counter + KEK"]
        Cam["OV2640 / GC0308 DVP Camera (320x240 Grayscale, DCMI + I2C4)"]
        LCD["2.4 in ST7789 IPS LCD (240x320 Clear-Sign UI, SPI1)"]
        Tamper["Enclosure TAMP_IN1 (PC13) Switch + 5-Way Tactile Buttons (EXTI7/8/9/11/12)"]
        Pwr["Power-Only USB-C (D+/D- NC, 5.1k CC)\nPPTC -> SMBJ5.0A TVS -> AO3401A PMOS -> 3.3V / 2.8V / 1.5V LDOs"]
    end

    Coord --> QRIn --> Cam --> MCU
    MCU --> LCD --> QROut --> Coord
    MCU <-->|"Encrypted Session"| SE
    Tamper --> MCU
    Pwr --> MCU
```

---

## Stage-0 Verified Engineering Metrics

| Subsystem | Verification Target | Measured Stage-0 Result |
| :--- | :--- | :--- |
| **Core Crypto & SE Simulator** | Real `pczt 0.10.0` + `orchard 0.16.0` + `reddsa 0.5.2` + `frost-rerandomized 3.0.0` + `zcash_address 0.14.1` + `zeroize 1.8.2` (`#![no_std]`) | **15/15 PASS** (`4/4` core + `11/11` `se-sim`, 0 clippy warnings, `thumbv8m.main-none-eabihf` check & clippy PASS) |
| **Optical QR & UR 2.0 Transport** | `320×240` pixel encode/decode + Luby fountain loopback (`#![no_std]`, `< 120 KiB` single-frame RAM, bounded flood heap) | **22/22 PASS** (`86.1 KiB` single decode / `96.6 KiB` 4 KiB multi-part RX, hostile `deg>=2` flood capped at `145.2 KiB <= 160 KiB`, `#![forbid(unsafe_code)]`, Cortex-M33 release PASS) |
| **QEMU Cortex-M33 (`mps2-an505`)** | Full 2-of-3 DKG + PCZT + R1/R2 + optical QR + Ed25519 attestation + Rollback / PIN Wipe Rejection | **6/6 PASS** (Exit 0 in QEMU 6.2.0 `mps2-an505`; 0 clippy warnings) |
| **Cortex-M33 Flash / Total RAM** | `< 512 KiB` Flash / `< 380 KiB` Total RAM (`786 KiB` STM32U585 SRAM budget) | **Flash `.text + .rodata`: `509.21 KiB`** (`521,436 B`; total Flash `511.15 KiB`) / **Measured Peak RAM: `202.96 KiB`** (`207,832 B`: `324 B` static + `147.21 KiB` peak heap + `55.43 KiB` peak stack — `25.8%` of `786 KiB` SRAM) |
| **STM32U585VIT6 Bare-Metal Firmware** | `embassy-stm32 0.6.0` `thumbv8m.main-none-eabihf --release` (Route A & Route B, hardware `p.RNG` TRNG, X25519 ECDH, static in-place camera DMA) | **Route A (`se-tropic01`): `454.38 KiB`** `.text+.rodata` (`465,288 B`; `150 KiB` / `153,600 B` static camera DMA + `256 KiB` heap + `9,344 B` static) / **Route B (`se-optiga`): `454.58 KiB`** (`465,488 B`; `8,592 B` static); `--features passive-tamper` PASS; 0 clippy warnings |
| **Host Coordinator E2E CLI** | Real 2-of-3 Orchard FROST ceremony over `320×240` optical QR (33% frame loss) | **5/5 PASS** (`zcash-frost-coordinator`, `0.35s`, signed PCZT accepted by upstream `pczt::Signer`, 0 clippy warnings) |
| **Open Hardware (KiCad 8/9 Track)** | REV 1.1 4-layer KiCad PCB, 0 pin/DRC conflicts, `1.72 mm` / `+0.10 mm` fit, BOM `< $35` | **145/145 PASS** (`STM32U585VIT6` LQFP100, `56.00×108.00 mm` PCB, `637` segs / `74` vias `0` DRC shorts, Route A `TROPIC01` **`$30.580`** / Route B `OPTIGA` **`$27.473`** @ 100u, `+0.15 mm` inlay / `+0.06 mm` axial play) |
| **Live EasyEDA Pro Fab Track (`4.1.128`)** | Live 4-layer schematic/PCB DRC + official JLCPCB manufacturing package (`hardware/easyeda/fab/`) | **`pcb drc: passed: true` (`0` violations)** · **`pcb check: 0` errors** · **`71/71` multi-pin nets routed** (`73/73` total nets matched, `3,586` pure-orthogonal tracks, `445` vias `0.25/0.45 mm`, `4` copper pours) · Official Gerber (`18` files), CPL (`99/99`), BOM (`34` rows / `83` parts), 3D OBJ+MTL + board STEP, `4` single + `1` combined schematic PDF, native `.epro2` (`989 KB`) |

---

## Web3 Dual-Track Open Hardware & Visual Previews

To serve both security auditors who require plain-text Git-diffable EDA sources and builders who want zero-friction JLCPCB turnkey fabrication, this repository maintains a **Dual-Track Open Hardware** baseline (`REV 1.1`, `100%` net-for-net parity across all `73/73` nets and `99/99` footprints):

1. **Primary Open-Source Audit Track — KiCad 8/9 ([`hardware/kicad/`](./hardware/kicad/)):** Plain-text S-expression schematics, PCB, netlist, and OpenSCAD enclosure CAD licensed under **`CERN-OHL-S v2`**, programmatically audited by [`hardware/scripts/verify_hardware.py`](./hardware/scripts/verify_hardware.py) (`145/145` PASS).
2. **Live Turnkey Manufacturing Track — EasyEDA Pro Web V4 (`4.1.128`) ([`hardware/easyeda/`](./hardware/easyeda/)):** Built and verified live against the EasyEDA Pro System Library with **`pcb drc: passed: true` (`0` violations)**, **`pcb check: ERROR=0`**, and complete unmodified JLCPCB fabrication exports in [`hardware/easyeda/fab/`](./hardware/easyeda/fab/) (indexed with SHA-256 digests in [`EXPORT_MANIFEST.md`](./hardware/easyeda/fab/EXPORT_MANIFEST.md) and [`EASYEDA_BUILD_REPORT.md`](./hardware/easyeda/EASYEDA_BUILD_REPORT.md)).

### Live EasyEDA Pro 4-Layer PCB & 4-Page Schematic Previews

| Artifact | Preview / Link | Verified Scope |
| :--- | :--- | :--- |
| **4-Layer PCB — Routed TOP** | [![PCB Routed Top](./hardware/easyeda/snapshots/pcb_r2_routed_top.png)](./hardware/easyeda/snapshots/pcb_r2_routed_top.png) | `56.00 × 108.00 mm` (`R=2.50 mm`), `12` Top parts (`J1` `+0.80 mm` overhang air-gap USB-C, `J3` LCD header, `SW1–SW5` D-pad, `SW6` `HDT0001` tamper, `LED1/2`), upright silkscreen |
| **4-Layer PCB — Routed BOTTOM** | [![PCB Routed Bottom](./hardware/easyeda/snapshots/pcb_r2_routed_bottom.png)](./hardware/easyeda/snapshots/pcb_r2_routed_bottom.png) | `87` Bottom parts (`U1` `STM32U585VIT6`, `U5` `TROPIC01` Left, `U6` `OPTIGA` Right, `J2` 24p camera FPC, `F1/D1/Q1` + LDOs, `14` internal `TP_*` pogo pads), `0` overlaps |
| **4-Layer PCB — Combined All Layers** | [![PCB Routed All Layers](./hardware/easyeda/snapshots/pcb_r2_routed_all.png)](./hardware/easyeda/snapshots/pcb_r2_routed_all.png) | `71/71` multi-pin nets routed (`3,586` pure-orthogonal tracks, `445` vias `0.25/0.45 mm`, `4` solid pours: `Inner1=GND`, `Inner2=3V3`, `TOP/BOT=GND`), **`pcb drc: 0` violations** |
| **Schematic `P1` — Power & USB-C** | [`sch_P1.png`](./hardware/easyeda/snapshots/sch_P1.png) · [`schematic_P1.pdf`](./hardware/easyeda/fab/schematic_P1.pdf) | `25` parts, `60` wired pins, `9` explicit NC (`J1` `D+/D-/SBU` physically NC), `PPTC -> TVS -> AO3401A -> 3.3V/2.8V/1.5V` |
| **Schematic `P2` — MCU Core & Clocks** | [`sch_P2.png`](./hardware/easyeda/snapshots/sch_P2.png) · [`schematic_P2.pdf`](./hardware/easyeda/fab/schematic_P2.pdf) | `23` parts, `115` wired pins, `32` explicit NC (`PA11/PA12` NC), `STM32U585VIT6` LQFP100, `16 MHz` HSE & `32.768 kHz` LSE |
| **Schematic `P3` — Dual SE, Tamper & Debug** | [`sch_P3.png`](./hardware/easyeda/snapshots/sch_P3.png) · [`schematic_P3.pdf`](./hardware/easyeda/fab/schematic_P3.pdf) | `23` parts, `55` wired pins, `25` explicit NC (`U5` `TROPIC01` `SPI2` + `Q2/R6` on `SE_3V3`, `U6` `OPTIGA` `I2C3`, `SW6` `TAMP_IN1`, `14` `TP_*`) |
| **Schematic `P4` — Camera, LCD & 5-Way UI** | [`sch_P4.png`](./hardware/easyeda/snapshots/sch_P4.png) · [`schematic_P4.pdf`](./hardware/easyeda/fab/schematic_P4.pdf) | `28` parts, `93` wired pins, `3` explicit NC (`J2` 24p DCMI + `I2C4`, `J3` `ST7789` `SPI1`, `SW1–SW5` `EXTI7/8/9/11/12`, `LED1/2`) |
| **Complete 4-Page Schematic & Fab Bundle** | [`schematic_complete.pdf`](./hardware/easyeda/fab/schematic_complete.pdf) · [`EXPORT_MANIFEST.md`](./hardware/easyeda/fab/EXPORT_MANIFEST.md) | Combined 4-page PDF (`364 KB`), Gerber ZIP (`18` files), CPL (`99/99`), Official BOM (`34` rows / `83` parts), 3D OBJ+MTL + board STEP, native `.epro2` (`989 KB`) |

---

## Continuous Integration (GitHub Actions)

All software, bare-metal ARM Cortex-M33 firmware, QEMU execution, hardware verification, and EasyEDA fab package integrity checks are automated in **[`.github/workflows/ci.yml`](./.github/workflows/ci.yml)**:

- **Host Rust Workspace & Security Suite:** Runs `cargo test --workspace` (`42/42` PASS) and `cargo clippy --workspace --all-targets -- -D warnings`.
- **Bare-Metal ARM Cortex-M33 QEMU Verification:** Cross-compiles `crates/firmware-qemu` for `thumbv8m.main-none-eabihf --release`, executes all `6/6` tests live in `qemu-system-arm -M mps2-an505`, and enforces the `< 512 KiB` Flash threshold.
- **STM32U585VIT6 Dual-Route Firmware Builds:** Verifies `--release` builds and `-D warnings` clippy across Route A (`se-tropic01`), Route B (`se-optiga`), and `--features passive-tamper`.
- **Open Hardware & Fab Package Verification:** Executes `python -B hardware/scripts/verify_hardware.py` (`145/145` PASS) and verifies presence and integrity of the `hardware/easyeda/fab/` manufacturing artifacts.

---

## Repository Layout

```text
zcash-frost-hw-signer/
├── .github/workflows/ci.yml           # Automated CI: host tests, QEMU Cortex-M33, STM32U585 builds, 145 HW checks & fab audit
├── Cargo.toml                         # Unified Rust workspace (host-testable members; bare-metal firmware in exclude)
├── rust-toolchain.toml                # Toolchain config & thumbv8m.main-none-eabihf target
├── Dockerfile.reproducible            # Pinned rust:1.92.0 deterministic Cortex-M33 release firmware builder
├── crates/
│   ├── frost-signer-core/             # #![no_std] ZIP-374 PCZT verifier, ZIP-244 sighash, ZIP-312 FROST RedPallas, SeTransport
│   ├── se-sim/                        # #![no_std] TROPIC01 & OPTIGA Trust M behavioral simulator + security negative tests
│   ├── qr-ur-transport/               # #![no_std] UR 2.0 fountain codec + pixel QR encoder/decoder + optical loopback tests
│   ├── firmware-qemu/                 # Standalone bare-metal Cortex-M33 binary runnable on qemu-system-arm -M mps2-an505
│   └── firmware-stm32u5/              # Standalone bare-metal embassy-stm32 firmware for STM32U585VIT6 + TROPIC01/OPTIGA
├── tools/
│   └── host-coordinator-cli/          # zcash-frost-coordinator E2E 2-of-3 Orchard shielded FROST ceremony CLI & tests
├── hardware/
│   ├── PINMUX.md & pinmux.json        # Datasheet-verified STM32U585VIT6 LQFP100 pin assignments (1:1 with firmware-stm32u5)
│   ├── kicad/                         # Primary CERN-OHL-S v2 KiCad 8/9 4-layer schematic, PCB layout, netlist & previews
│   ├── easyeda/                       # Live EasyEDA Pro Web V4 (4.1.128) 0-DRC build report, snapshots & JLCPCB fab/ package
│   │   ├── fab/                       # Gerber (18 files), CPL (99/99), BOM (34 rows/83 parts), 3D OBJ+STEP, PDFs & .epro2 (989 KB)
│   │   └── snapshots/                 # Board-fitted Round-2 PCB views (top/bottom/all) & 4 schematic page PNGs (P1..P4)
│   ├── bom/                           # JLCPCB-ready BOMs (Route A TROPIC01 & Route B OPTIGA Trust M) + CPL
│   ├── enclosure/                     # Parametric OpenSCAD 2-piece enclosure, STLs & extreme-tolerance stackup analysis
│   └── scripts/verify_hardware.py     # Automated 145-check pinmux, copper DRC, BOM & 1.72mm/+0.10mm enclosure verifier
└── docs/
    ├── assets/                        # High-res 3-panel 0-DRC PCB review render & live QEMU/CLI terminal demo GIF
    ├── ZCG_GRANT_PROPOSAL.md          # Stage-1 ($26,500 / 13-week) ZCG grant proposal & Stage-2 roadmap
    ├── FORUM_RFC_POST.md              # Ready-to-post English Zcash Community Forum RFC for pre-grant ecosystem review
    ├── EVT0_ORDER_AND_BRINGUP_GUIDE.md # Bilingual JLCPCB EVT-0 ordering checklist, Route A/B DNP split & 8-step bring-up SOP
    ├── SECURITY_THREAT_MODEL.md       # Formal STRIDE + physical fault-injection & rollback threat model
    ├── PROTOCOL_INTEROP_SPEC.md       # Wire/QR spec (ur:zcash-pczt, ur:zcash-frost-*, Khadim #490 alignment, FSM)
    └── HARDWARE_DFM_AND_ASSEMBLY.md   # 4-layer stackup, EasyEDA fab manifest, BOM comparison, FPC rework & reproducible build SOP
```

---

## Quickstart (100% Local PC & QEMU Verification)

### Prerequisites
- Rust `1.92.0` (matching `Dockerfile.reproducible` and `rust-toolchain.toml`) with Cortex-M33 target:
  ```bash
  rustup target add thumbv8m.main-none-eabihf
  ```
- `qemu-system-arm` (tested on QEMU 6.2.0 `mps2-an505`)
- Python 3.9+ (for `hardware/scripts/verify_hardware.py`)
- Docker (optional, for bit-for-bit reproducible Cortex-M33 firmware hashes)

### Clone the Repository
```bash
git clone https://github.com/kannon007/zcash-frost-hw-signer.git
cd zcash-frost-hw-signer
```

### 1. Run All Host Crypto, SE Simulator, Optical QR & Coordinator E2E Tests
```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

### 2. Run Interactive 2-of-3 Shielded Orchard FROST Ceremony CLI (with Simulated 33% QR Drop)
```bash
cargo run --release -p host-coordinator-cli -- ceremony --drop-every 3
```

### 3. Cross-Compile & Execute Bare-Metal Cortex-M33 Firmware in QEMU (`mps2-an505`)
*(Run from each bare-metal firmware directory so Cargo loads its target-specific `.cargo/config.toml`, `memory.x`, and `Cargo.lock`.)*
```bash
# Build and run QEMU Cortex-M33 firmware (6/6 bare-metal verification tests)
(cd crates/firmware-qemu && cargo build --release --target thumbv8m.main-none-eabihf)
qemu-system-arm -M mps2-an505 -cpu cortex-m33 -nographic \
  -semihosting-config enable=on,target=native \
  -kernel crates/firmware-qemu/target/thumbv8m.main-none-eabihf/release/firmware-qemu

# Build STM32U585VIT6 bare-metal firmware — Route A (TROPIC01 default) & Route B (OPTIGA Trust M)
(cd crates/firmware-stm32u5 && cargo build --release --target thumbv8m.main-none-eabihf)
(cd crates/firmware-stm32u5 && cargo build --release --target thumbv8m.main-none-eabihf --no-default-features --features se-optiga)
```

### 4. Verify Open Hardware PCB, Copper DRC, Pinmux, BOM & Extreme-Tolerance Enclosure
```bash
python -B hardware/scripts/verify_hardware.py
```

### 5. Reproduce Deterministic Cortex-M33 Firmware Hashes
```bash
docker build --output type=local,dest=./repro-artifacts -f Dockerfile.reproducible .
cat ./repro-artifacts/SHA256SUMS.txt
```

---

## Documentation Index

- **[ZCG Stage-1 Grant Proposal](./docs/ZCG_GRANT_PROPOSAL.md):** Verified competitive landscape (Dec 2026), Stage-0 proof-of-work metrics (including live EasyEDA Pro `0-DRC` fab package), `$26,500` 3-milestone / 13-week Stage-1 plan, and Stage-2 roadmap.
- **[Zcash Community Forum RFC Post](./docs/FORUM_RFC_POST.md):** Publication-ready English RFC for `forum.zcashcommunity.com` inviting protocol and hardware review from Khadim (`#490`), Zkool, Zafu (`Rotko`), Konclave, and Zodl maintainers prior to ZCG grant submission.
- **[JLCPCB EVT-0 Order & Bench Bring-Up SOP](./docs/EVT0_ORDER_AND_BRINGUP_GUIDE.md):** Practical bilingual (CN/EN) JLCPCB 4-layer PCB/SMT ordering guide, exact Route B (`OPTIGA`) vs Route A (`TROPIC01`) DNP splits, off-board parts list, and 8-step smoke-free bench bring-up procedure.
- **[Security Threat Model](./docs/SECURITY_THREAT_MODEL.md):** Honest SE/MCU boundary, STRIDE analysis, flash-rollback nonce-reuse defense, physical FI/tamper analysis, and Stage-0 invariants.
- **[Protocol & Interop Specification](./docs/PROTOCOL_INTEROP_SPEC.md):** `ur:zcash-pczt`, `ur:zcash-frost-dkg/r1/r2`, `ur:zcash-fvk`, `ZIP-312` + `ZIP-374` + Khadim `#490` alignment, signer FSM, error codes, and test vectors.
- **[Hardware DFM, Tolerance & Assembly SOP](./docs/HARDWARE_DFM_AND_ASSEMBLY.md):** 4-layer stackup, verified EasyEDA Pro Web V4 `0-DRC` manufacturing package ([`hardware/easyeda/fab/`](./hardware/easyeda/fab/)), KiCad + EasyEDA dual-track workflow, Route A vs Route B BOM comparison, `PPTC + TVS + AO3401A` power analysis, FPC bottom-preheater rework SOP, extreme positive tolerance (`1.72 mm` / `+0.10 mm`) check, and reproducible build SOP.
- **[EasyEDA Pro Live Build Report](./hardware/easyeda/EASYEDA_BUILD_REPORT.md) & [Official Fab Export Manifest](./hardware/easyeda/fab/EXPORT_MANIFEST.md):** Live EasyEDA Pro Web V4 (`4.1.128`) schematic/PCB DRC readback (`0` violations) and SHA-256 inventory of all 11 official manufacturing artifacts.

---

## License

- **Firmware, Cryptography & Host Tools:** Dual-licensed under MIT OR Apache-2.0.
- **Hardware Schematics, PCB Layouts, BOM & Enclosure CAD:** CERN Open Hardware Licence Version 2 — Strongly Reciprocal (`CERN-OHL-S v2`).
