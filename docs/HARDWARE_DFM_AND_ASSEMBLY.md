# Hardware DFM, Tolerance Stackup, Assembly & Reproducible Build SOP

**Document Status:** Stage-0 Manufacturing & Engineering Standard (REV 1.1, Live EasyEDA Pro `0-DRC` Verified)  
**Dual-Track EDA Source Files:** [`hardware/kicad/`](../hardware/kicad/) (KiCad 8/9 native, `CERN-OHL-S v2` plain-text Git-auditable primary source) & [`hardware/easyeda/`](../hardware/easyeda/) (Live EasyEDA Pro Web V4 `4.1.128` `0-DRC` JLCPCB manufacturing package) & [`hardware/enclosure/`](../hardware/enclosure/) (OpenSCAD parametric CAD)  
**Automated Verification:** `python -B hardware/scripts/verify_hardware.py` (`145/145` PASS) + EasyEDA Pro native `pcb drc` (`passed: true`, `0` violations)

---

## 1. MCU Selection, 4-Layer PCB Stackup & JLCPCB / EasyEDA Pro DFM Specification

### 1.1 MCU Package Selection (`STM32U585VIT6` LQFP100)
Datasheet verification against STMicroelectronics **DS13086** and `embassy-rs/stm32-data-generated` (`STM32U585RI.json` vs. `STM32U585VI.json`) revealed unresolvable peripheral pin collisions on the 64-pin `STM32U585RIT6` (`DCMI_D5/VSYNC/D6/D7` on `PB6..PB9` wipe out `I2C1`/`I2C4`, `DCMI_D4` on `PC11` collides with `SPI3`, `DCMI_PIXCLK`/`HSYNC` collide with `SPI1`, and `I2C2` overlaps `SPI2`). Consequently, the hardware locks on **`STM32U585VIT6` (LQFP100, `14 × 14 mm`, `0.5 mm` pitch, non-SMPS `STM32U585VITx`, LCSC `C5270985`)**, delivering **0 pin conflicts and 0 EXTI conflicts** across 4 physically isolated serial buses:
- **Camera (`OV2640` / `GC0308`):** `DCMI` 8-bit parallel (`PC6..PC9`, `PE4..PE6`, `PD3`, `PD8`, `PD9`, `PB7`), `RCC_MCO` (`PA8`), and `I2C4` SCCB (`PD12`, `PD13`).
- **Display (`2.4"` `ST7789` IPS LCD):** Dedicated `SPI1` (`PA5`, `PA7`, `PA4`, `PC4`, `PC5`, `PB0` `TIM3_CH3` PWM).
- **Primary SE (`TROPIC01` QFN32):** Dedicated `SPI2` (`PB12..PB15`, `PB10` `EXTI10` GPO, `PE15` **`SE_PWR_EN_N`** active-LOW rail-enable via `Q2` `AO3401A` with `R6` `SE_SPI_CS_N` pull-up tied to `SE_3V3` to prevent back-powering).
- **Fallback SE (`OPTIGA Trust M` `SLS32AIA010MH` USON-10):** Dedicated `I2C3` (`PC0`, `PC1`, `PC2`).
- **Navigation, Tamper & Debug:** 5-way buttons on unique EXTI lines (`PE7/8/9/11/12`, skipping `PE10` to isolate `EXTI10`), `TAMP_IN1` (`PC13`) + default active excitation `TAMP_OUT1` (`PA0` via `R19` `0 Ω`, optional DNP `R24` `0 Ω` to `GND` for passive mode), internal pogo SWD/USART1 (`PA13/14/PB3/PA9/PA10`), and physically air-gapped USB pins (`PA11`/`PA12` NC). Full pin table is authoritative in [`hardware/PINMUX.md`](../hardware/PINMUX.md) and [`hardware/pinmux.json`](../hardware/pinmux.json).

### 1.2 4-Layer PCB Stackup (`JLC04161H-7628`)
To achieve high signal integrity for the `STM32U585VIT6` 160 MHz core, 8-bit parallel DCMI camera bus, encrypted SPI/I²C SE traces, and minimal electromagnetic emission, the REV 1.1 `56.00 × 108.00 mm` board (99 schematic symbols, 637 routed copper segments, 74 vias, 82 SMT placements, 0 track/pad/via `< 0.127 mm` DRC violations, all `B.Cu` footprints horizontally mirrored) uses a standard **4-layer FR-4 ENIG** stackup compatible with JLCPCB **`JLC04161H-7628`**:

| Layer | Copper Weight | Role & Routing Rules |
| :--- | :--- | :--- |
| **L1 (`F.Cu` Top)** | `1 oz` (`35 µm`) | Top-side UI & interconnect components (`J3` low-profile `PZ254-1-08-Z-8.5` `C2894931` LCD header, 5-way tactile switches `SW1–SW5`, C&K `HDT0001` `TAMP_IN1` switch `SW6`, status/tamper LEDs, `J1` USB-C with `+0.80 mm` edge overhang). |
| **L2 (`In1.Cu` Inner 1)** | `0.5 oz` (`17.5 µm`) | **Solid unbroken GND reference plane.** Zero signal cuts under MCU, SE, crystals, or DCMI clock/data lines. Minimizes EM loop area and provides low-impedance return path. |
| **L3 (`In2.Cu` Inner 2)** | `0.5 oz` (`17.5 µm`) | **Split Power planes** (`3V3`, `2V8_CAM`, `5V_PROT`) with local star-filtered `1V5_CAM` island from `U4` (`ME6211C15M5G-N`). |
| **L4 (`B.Cu` Bottom)** | `1 oz` (`35 µm`) | Horizontally mirrored primary silicon (`STM32U585VIT6`, `TROPIC01` Left / `OPTIGA Trust M` Right, LDOs `U2–U4`, `F1`/`D1`/`Q1` protection, crystals `Y1`/`Y2`), rear-facing 24-pin `0.5 mm` camera FPC connector (`J2`, `AFC01-S24FCC-00`, LCSC `C262276`), internal SWD/UART pogo test pads (`TP_SWDIO`, `TP_SWCLK`, `TP_SWO`, `TP_NRST`, `TP_UART_TX/RX`, `TP_BOOT0`, `TP_5V`, `TP_3V3`, `TP_2V8`, `TP_1V5`, `TP_GND`), and stitched GND pour. |

### Fabrication & SMT DFM Rules
- **Nominal PCB Thickness:** `1.60 mm` (JLCPCB tolerance $\pm 10\%$ $\rightarrow$ **worst-case positive tolerance `1.72 mm`** used for all mechanical enclosure checks).
- **Board Outline Tolerance:** CNC routing $\pm 0.10\text{ mm}$ $\rightarrow$ **worst-case positive outline `+0.10 mm` per edge** used for enclosure pocket checks.
- **Minimum Trace / Space:** `0.127 mm / 0.127 mm` (`5 mil / 5 mil`), safely inside JLCPCB standard 4-layer capability (`3.5 mil`).
- **Minimum Via Drill / Annular Pad:** **`0.25 mm` drill / `0.45 mm` pad** (`Default` netclass, matching all `74/74` routed vias in `zcash-frost-signer.kicad_pcb`; `Power` netclass specifies `0.30 mm` drill / `0.60 mm` pad; zero microvias or blind/buried vias, keeping fabrication cost low).
- **Passive Package Policy:** `0805` preferred for general resistors, protection parts, and bulk decoupling (simplifies inspection and manual rework); `0603` used selectively for tight QFN32 / LQFP decoupling pins.
- **Silkscreen & Assembly Clarity:**
  - Mandatory **Pin-1 dot** outside component courtyard for MCU (`U1`), SE (`U5`/`U6`), LDOs (`U2–U4`), and FPC connector (`J2`).
  - Explicit cathode bar markings (`K`) on TVS (`D1` `SMBJ5.0A`) and Zener (`D2` `BZT52C6V8`).
  - Labeled probe test points (`TP_5V`, `TP_3V3`, `TP_2V8`, `TP_1V5`, `TP_GND`, `TP_SWDIO`, `TP_SWCLK`, `TP_SWO`, `TP_NRST`, `TP_UART_TX`, `TP_UART_RX`, `TP_BOOT0`) accessible on the bottom face without removing the LCD.
- **Dual-Track Open Hardware Workflow (`KiCad 8/9` + `EasyEDA Pro Web V4`):** Standard KiCad 8/9 `.kicad_sch` and `.kicad_pcb` files live in [`hardware/kicad/`](../hardware/kicad/) as the plain-text, Git-diffable **`CERN-OHL-S v2`** primary open-hardware source (see [`hardware/kicad/EASYEDA_PRO_IMPORT.md`](../hardware/kicad/EASYEDA_PRO_IMPORT.md)), while the live-verified EasyEDA Pro Web V4 (`4.1.128`) native build and unmodified JLCPCB turnkey manufacturing package live in [`hardware/easyeda/fab/`](../hardware/easyeda/fab/) (Section 1.3 below). Both tracks maintain **100% net-for-net parity (`73/73` nets, `99/99` footprints)** and identical `BOM_routeA_tropic01.csv` / `BOM_routeB_optiga.csv` costing (`$30.580` / `$27.473` @ 100u).

### 1.3 Verified EasyEDA Pro Web V4 (`4.1.128`) `0-DRC` Manufacturing Package (`hardware/easyeda/fab/`)

In addition to the KiCad 8/9 primary open-source track (`145/145` automated checks), the complete REV 1.1 hardware design was built natively, routed, DRC-verified, and exported live in **EasyEDA Pro Web V4 (`4.1.128`)** via strictly typed `easyeda-agent v1.26.0` CLI commands (zero GUI automation, zero `debug.exec_js`; full build log in [`hardware/easyeda/EASYEDA_BUILD_REPORT.md`](../hardware/easyeda/EASYEDA_BUILD_REPORT.md) and metadata in [`hardware/easyeda/PROJECT_META.json`](../hardware/easyeda/PROJECT_META.json)):

- **Live Schematic Parity (`P1..P4`, `Schematic1` `c63136ecb69e6266`):** `99` parts, `323` wired pins, `69` explicit NC pins, `0` floating pins, **`73/73` nets matched** against `hardware/kicad/zcash-frost-signer.net` and `hardware/pinmux.json` (`0` electrical errors, `0` bridge-check errors; native `sch drc`: `0` fatal / `0` error / `2` intentional `SHOWDANDLING` advisories for the single-pin DNP pads `VBAT_CAP_OPT` and `VBAT_EXT_DNP`).
- **Live 4-Layer PCB Readback (`PCB1` `031ddce73bf3cd5e`, Post-Reload):**
  - **Outline & Stackup:** `56.00 × 108.00 mm` (`R = 2.50 mm` corners), 4 copper layers (`Top`, `Inner1 = GND`, `Inner2 = 3V3`, `Bottom`), `99/99` footprints (`12` Top, `87` Bottom, `0` same-side bbox overlaps).
  - **Routing & Copper:** **`71/71` multi-pin nets routed** (`73/73` total nets matched; `2` single-pin DNP pads at `0` length), **`3,586` pure-orthogonal (`0°/90°`) tracks**, **`445` vias** (`0.25 mm` drill / `0.45 mm` pad), and **`4` rebuilt solid copper pours** (`Inner1 = GND`, `Inner2 = 3V3`, `TOP = GND`, `BOTTOM = GND`).
  - **Native EasyEDA Pro DRC (`pcb_drc_final.json`):** **`passed: true` / `0` violations** (`0` connection errors, `0` clearance errors, `0` short/slot/hole/netlist errors).
  - **Post-Reload DFM Check (`pcb_check_final.txt`):** **`ERROR=0`**, `clearance=0`, `acute=0`, `nonOrtho=0`, `singleLayerVia=0`, `overlapVia=0`, `silkFlipped=0`, `silkOverPad=0`, `silkOffBoard=0`, `copperNearEdge=0`, `plugClearance=0`, `matingBlocked=0`, `openingInward=0`.
  - **Visual Snapshots (`hardware/easyeda/snapshots/`):** [`pcb_r2_routed_top.png`](../hardware/easyeda/snapshots/pcb_r2_routed_top.png), [`pcb_r2_routed_bottom.png`](../hardware/easyeda/snapshots/pcb_r2_routed_bottom.png), [`pcb_r2_routed_all.png`](../hardware/easyeda/snapshots/pcb_r2_routed_all.png), and schematic pages [`sch_P1.png`](../hardware/easyeda/snapshots/sch_P1.png)–[`sch_P4.png`](../hardware/easyeda/snapshots/sch_P4.png).

#### Official Manufacturing Artifact Index ([`hardware/easyeda/fab/EXPORT_MANIFEST.md`](../hardware/easyeda/fab/EXPORT_MANIFEST.md))

| File (`hardware/easyeda/fab/`) | Category | Size (Bytes) | Verified Content |
| :--- | :--- | ---: | :--- |
| [`gerber_zcash_frost_signer.zip`](../hardware/easyeda/fab/gerber_zcash_frost_signer.zip) | 4-Layer Gerber + Drill | `409,232` | Valid ZIP (`CRC OK`), `18` non-empty files: 4 copper (`GTL`/`G1`/`G2`/`GBL`), solder masks (`GTS`/`GBS`), paste (`GTP`/`GBP`), silkscreen (`GTO`/`GBO`), outline (`GKO`), doc (`GDL`), drill drawing (`GDD`), 3 Excellon drills (`PTH`/`NPTH`/`Via`), `FlyingProbeTesting.json`, `PCB下单必读.txt`. All 13 RS-274X & 3 Excellon headers/footers verified (`mm`, `4:5`). |
| [`CPL_easyeda_official.csv`](../hardware/easyeda/fab/CPL_easyeda_official.csv) | Pick & Place (CPL) | `40,096` | Unmodified official UTF-16LE TSV (`mm`), **`99/99` footprints** (`12` Top `T`, `87` Bottom `B`), `0` missing fields. |
| [`BOM_easyeda_official.csv`](../hardware/easyeda/fab/BOM_easyeda_official.csv) | Official Schematic BOM | `5,752` | Unmodified official UTF-16LE TSV (`--enrich=false`), **`34` unique rows / `83` populated parts** (`34/34` carry LCSC C-numbers; excludes `16` PCB-only/DNP items: `14` `TP_*` + `D_BAT_DNP` + `R24` -> `83 + 16 = 99` exact parity with CPL). |
| [`pcb_3d_zcash_frost_signer_obj.zip`](../hardware/easyeda/fab/pcb_3d_zcash_frost_signer_obj.zip) | 3D Full Assembly (OBJ+MTL) | `2,730,308` | Valid ZIP (`CRC OK`), all **`99/99` components** with bound 3D models (`51,219` vertices, `145,328` faces; bbox `X=[0.01, 55.99]`, `Y=[-0.63, 107.99]`, `Z=[-3.87, 8.46]` mm). |
| [`pcb_3d_zcash_frost_signer_board_vias.step`](../hardware/easyeda/fab/pcb_3d_zcash_frost_signer_board_vias.step) | 3D Bare Board + Vias (STEP) | `2,192,458` | Open CASCADE 7.8 `ISO-10303-21;` / AP214 STEP (`45,283` entities), board outline + via barrels. |
| [`schematic_P1.pdf`](../hardware/easyeda/fab/schematic_P1.pdf) | Schematic Page 1 (`Power_USBC`) | `149,797` | Valid `%PDF-1.4`, 1 page A4 landscape (`a2046e3e9535cad7`). |
| [`schematic_P2.pdf`](../hardware/easyeda/fab/schematic_P2.pdf) | Schematic Page 2 (`MCU_Core_Clocks`) | `184,818` | Valid `%PDF-1.4`, 1 page A4 landscape (`a70277a4c63a8fb1`). |
| [`schematic_P3.pdf`](../hardware/easyeda/fab/schematic_P3.pdf) | Schematic Page 3 (`SE_Tamper_Debug`) | `148,864` | Valid `%PDF-1.4`, 1 page A4 landscape (`3d41b1c8d6f3cfca`). |
| [`schematic_P4.pdf`](../hardware/easyeda/fab/schematic_P4.pdf) | Schematic Page 4 (`Camera_LCD_UI`) | `170,379` | Valid `%PDF-1.4`, 1 page A4 landscape (`d918b052723824a3`). |
| [`schematic_complete.pdf`](../hardware/easyeda/fab/schematic_complete.pdf) | Combined 4-Page Schematic | `364,305` | Valid `%PDF-1.4`, 4 pages combined (`P1..P4`). |
| [`zcash-frost-hw-signer.epro2`](../hardware/easyeda/fab/zcash-frost-hw-signer.epro2) | Native EasyEDA Pro Archive | `989,689` | Valid ZIP (`zipIntegrityVerified: true`, `CRC OK`), 8 entries (`editorVersion 4.1.128`, contains all 6 document UUIDs `Schematic1`, `P1..P4`, `PCB1`). |

#### Honest EasyEDA Pro Web V4 (`4.1.128`) Platform Notes & Known Limitations
1. **Positive Solid Inner Copper Pours (`easyeda-api-sdk#44`):** On EasyEDA Pro Web V4 `4.1.128`, `pcb_Layer.modifyLayer` rejected flipping `Inner1 (15)` to a negative `PLANE` layer (`HOST_MODIFY_LAYER_REJECTED`). Verified **positive solid copper pours** (`Inner1 = GND`, `Inner2 = 3V3`) were deployed instead; both pass native `pcb drc` with `0` violations and export clean RS-274X positive copper layers (`Gerber_InnerLayer1.G1`, `Gerber_InnerLayer2.G2`) fully compatible with JLCPCB `JLC04161H-7628`.
2. **Full-Component 3D STEP Transfer Cap (`38.4 MiB > 20 MiB`):** Exporting a full 99-component assembly STEP via `pcb.export.3d` generated `40,269,702 B` (`38.4 MiB`), exceeding the `easyeda v1.26.0` connector's hard `20 MiB` (`20,971,520 B`) transfer cap. Therefore, the repo ships the verified **full 99-component OBJ+MTL assembly** (`pcb_3d_zcash_frost_signer_obj.zip`, `2.73 MB`) alongside the **bare-board + vias STEP** (`pcb_3d_zcash_frost_signer_board_vias.step`, `2.19 MB`); builders needing a full-component STEP can open the committed [`zcash-frost-hw-signer.epro2`](../hardware/easyeda/fab/zcash-frost-hw-signer.epro2) archive in EasyEDA Pro UI and export STEP locally.
3. **Via Bonding Across Reload (`#118`) & Direct Typed Export Actions:** In EasyEDA Pro `4.1.128`, `pcb via-bond` assignments do not persist across `doc reload` (re-run before DRC/Gerber export if modifying the board). Because the library footprint for `SW6` (`HDT0001`, `C221648`) contains two multi-contour Multi-layer fills (`e22`, `e23`), the `pcb.export.*` typed actions were invoked directly against the verified `PCB1` context. PCB PDF export is not exposed as a typed action in `easyeda v1.26.0`; Gerber layers, schematic PDFs (`P1..P4` + combined), and Round-2 PCB PNG snapshots cover visual review.

---

## 2. BOM Architecture Comparison: Route A (`TROPIC01`) vs. Route B (`OPTIGA Trust M`)

Both hardware routes share the exact same MCU (`STM32U585VIT6` LQFP100, `$8.68` @ 100u), power-only USB-C protection chain, `33 Ω` `0805` series damping resistors (`R20–R22`, `0805W8F330JT5E`, LCSC `C17634`), `2.4"` ST7789 IPS LCD (`$3.40`) on low-profile `PZ254-1-08-Z-8.5` header (`C2894931`, `2.50 mm` standoff), `OV2640`/`GC0308` 24-pin FPC camera module (`$1.95`), 4-layer ENIG PCB (`$1.90`), amortized JLCPCB 2-side PCBA (`$2.60`), and 2-piece MJF PA12 enclosure + M2.5 hardware (`$4.20`), differing strictly in the Secure Element subsystem (with route-exclusive passives segregated: `U5/Q2/R6/R18/C17/C22` on Route A only; `U6/R7/R12/R13/C18` on Route B only). Both BOMs contain 42 line items and are verified arithmetically by `hardware/scripts/verify_hardware.py` (`145/145` PASS):

| Attribute | Route A — Primary (`TROPIC01`) | Route B — Fallback (`OPTIGA Trust M`) |
| :--- | :--- | :--- |
| **Secure Element IC** | Tropic Square `TROPIC01` (`U5`, Open RISC-V SE, `$5.50` @ 100u) | Infineon `SLS32AIA010MH` (`U6`, `OPTIGA Trust M`, `$2.45` @ 100u) |
| **Package** | QFN-32 (`4 × 4 mm`, `0.4 mm` pitch) + `Q2` `AO3401A` rail-reset FET | PG-USON-10 (`3 × 3 mm`, `0.5 mm` pitch) |
| **Bus & Encryption** | Dedicated `SPI2` (`PB12..PB15`) + `Noise_XX` encrypted session (X25519 + HKDF-SHA256 + ChaCha20-Poly1305) | Dedicated `I2C3` (`PC0/PC1/PC2`) + Infineon Shielded Connection (encrypted + MACed) |
| **Hardware Monotonic Counters** | 16 × 32-bit monotonic counters | 4 × 32-bit monotonic up-counters (8-byte counter/threshold objects) |
| **Secure NVM Capacity** | ~237 KiB encrypted NVM | ~10 KiB user NVM |
| **Auditability / Certification** | Openly auditable silicon architecture (no NDA required) | Common Criteria EAL 6+ (high) & PSA Level 3 |
| **Electronics-Only BOM @ 100u** | **`$16.530 USD`** (`78` SMT/THT parts) | **`$13.423 USD`** (`77` SMT/THT parts) |
| **Turnkey Unit Cost @ 100u** *(incl. 4L ENIG PCB, PCBA, LCD, Camera, MJF PA12 Enclosure)* | **`$30.580 USD`** *(target `< $35.00` — PASS)* | **`$27.473 USD`** *(target `< $35.00` — PASS)* |

> [!NOTE]
> Neither `TROPIC01` nor `OPTIGA Trust M` accelerates Pallas/RedPallas cryptography. Both routes execute constant-time RedPallas inside `STM32U585` internal TrustZone-M SRAM and rely on the SE strictly for PIN brute-force lockout/wipe, hardware monotonic nonce-epoch anti-rollback, encrypted bus transport, and hardware attestation.

---

## 3. Power-Only USB-C & Input Protection Circuit Analysis

The device is intentionally **battery-free** by default to maximize multi-year cold-storage shelf life (zero LiPo swelling, zero battery fire hazard, zero charging-IC complexity). Power is supplied exclusively during signing ceremonies via a standard 5V USB-C power bank or wall adapter.

### 3.1 Air-Gap Verification on USB-C
- **CC1 & CC2:** Each terminated to `GND` via dedicated **`5.1 kΩ` (1%, 0805)** pull-down resistors, ensuring USB-C PD sources and C-to-C cables cleanly supply standard `5V` VBUS.
- **D+ and D-:** **Physically unconnected (NC)** at the USB-C receptacle pads—zero copper traces connect USB data pins to the `STM32U585` or any other IC, making USB-based host exploits physically impossible.

### 3.2 Three-Stage Input Protection Chain (`PPTC -> TVS -> AO3401A PMOS`)

```text
USB-C J1 (TYPE-C-31-M-12, C165948: CC1/CC2 = 5.1k R1/R2 to GND; D+/D-/SBU = PHYSICALLY NC)
   │
   ├──[ F1: 1206L050/15YR PPTC 500mA Hold (C151162) ]──┬──[ D1: SMBJ5.0A TVS 600W (C266662) to GND ]
   │                                                   │
   │                                                   └──[ Q1: AO3401A P-MOS (C15127, Reverse Polarity) ]──► 5V_PROT (TP_5V)
   │                                                          │  (Gate: R3 100k to GND + D2 BZT52C6V8 6.8V Zener C2120)
   │                                                          │
   │                                                          ├──► U2: AP2112K-3.3TRG1 (600mA, C51118) ──► 3V3 (TP_3V3)
   │                                                          │         ├──► STM32U585VIT6, TROPIC01/OPTIGA, ST7789 LCD, LEDs
   │                                                          │         └──► U4: ME6211C15M5G-N (500mA, C53100) ──► 1V5_CAM (TP_1V5, Camera DVDD)
   │                                                          └──► U3: ME6211C28M5G-N (500mA, C53099) ──► 2V8_CAM (TP_2V8, Camera AVDD/DOVDD)
```

- **Stage 1 — Over-Current (`F1`, `1206L050/15YR` 500 mA PPTC):** Protects downstream regulators and upstream USB hosts against short circuits during bring-up or cable damage; self-resets after fault removal.
- **Stage 2 — Transient Surge / ESD (`D1`, `SMBJ5.0A` TVS):** Unidirectional 600 W peak pulse TVS diode clamping ESD and inductive cable plug-in spikes safely below the downstream P-MOS $V_{DS}$ and LDO $V_{IN,\max}$ ratings.
- **Stage 3 — Reverse-Polarity Protection (`Q1`, `AO3401A` P-MOS):** Connected with Drain (`Pin 3`) toward `VBUS_FUSED` and Source (`Pin 2`) toward `5V_PROT` (body diode conducts initially, pulling $V_{GS} \approx -5\text{ V}$ to turn the low-$R_{DS(on)}$ channel fully on, minimizing voltage drop to `< 30 mV` at `250 mA`). Under accidental reverse polarity (e.g., bench supply mistake), $V_{GS} \ge 0$ holds the FET firmly OFF, isolating all downstream silicon. Gate protection combines `R3` (`100 kΩ` pull-down to `GND`) and `D2` (`BZT52C6V8` 6.8 V Zener, cathode to `5V_PROT`, anode to gate) clamping $V_{GS}$ safely inside the `±12 V` absolute maximum rating.
- **Camera Dual-Rail Regulation:** Dedicated low-noise `2.8V` (`U3` `ME6211C28M5G-N` from `5V_PROT`, feeding camera `AVDD`/`DOVDD`) and `1.5V` (`U4` `ME6211C15M5G-N` stepped down cleanly from `3V3` to minimize LDO thermal dissipation, feeding `OV2640` `DVDD`; swap to `1.8V` `C82941` when populating `GC0308`).
- **Optional `VBAT` Retention Rail:** The `STM32U585VIT6` `VBAT` pin (`Pin 6`) is supplied via dual common-cathode Schottky `D3` (`BAT54C`, LCSC `C2135`) from `3V3`, with an optional DNP supercap/coin-cell retention pad (`C_VBAT_OPT`) for continuous powered-off `TAMP_IN1` monitoring; the default build is strictly **battery-free** (`D_BAT_DNP` `SS34` DNP) for multi-year cold-storage reliability.

---

## 4. FPC Connector Assembly & Rework SOP (Critical Iron Law)

The 24-pin `0.5 mm` pitch bottom-contact ZIF FPC connector (for the `GC0308`/`OV2640` camera module) and the ST7789 LCD FPC/header are the most thermally delicate parts on the PCB.

> [!CAUTION]
> **MANDATORY REWORK RULE — NEVER USE A HOT-AIR GUN ON FPC CONNECTORS.**  
> Direct top-side hot-air airflow rapidly warps the LCP/nylon actuator flip-lock, collapses the `0.5 mm` contact springs, and melts the ZIF housing—causing intermittent DCMI pixel lines or permanent shorts.

### Approved FPC Soldering & Rework Procedure
1. **Factory Reflow:** Follow standard JLCPCB lead-free SAC305 reflow profile (peak `245–250 °C` for `<= 30 s`), keeping the ZIF actuator in the **closed** (shipped) position during reflow.
2. **Prototype / Bench Rework (Bottom Preheater Plate Mandatory):**
   - Place the PCB flat on a temperature-controlled **bottom preheater plate** (e.g., Miniware MHP30 / MHP50 or IR preheater bench plate).
   - Apply low-residue tacky flux (`NC-559` or equivalent) cleanly across the `0.5 mm` gull-wing pads.
   - Ramp bottom preheater steadily to `150–165 °C` soak (`60–90 s`) to uniformly warm the 4-layer ground plane (`L2`), then advance to reflow (`220–235 °C` for Sn63/Pb37 or `245 °C` for SAC305) until pads wet cleanly, or assist pad-by-pad with a fine chisel/knife soldering iron tip (`T12-BC2` / `T12-K`) at `320 °C` while the board rests on the `150 °C` bottom preheater.
   - Allow natural cool-down on the plate before touching the ZIF latch.
3. **Post-Solder Inspection:** Verify all 24 pins under `20×` stereo microscope for solder bridges (`D0–D7`, `PIXCLK`, `HSYNC`, `VSYNC`, `2.8V`, `1.5V`, `GND`), test continuity on power rails **before** inserting the camera ribbon, and confirm zero short between `2.8V`/`1.5V`/`3.3V` and `GND`.

---

## 5. Mechanical Enclosure Extreme Positive Tolerance Verification (REV 1.1)

Consumer-grade 3D-printed and CNC enclosures frequently jam during assembly when designed around *nominal* `1.60 mm` PCB CAD models. Every mechanical clearance in [`hardware/enclosure/enclosure.scad`](../hardware/enclosure/enclosure.scad) and [`hardware/enclosure/TOLERANCE_STACKUP.md`](../hardware/enclosure/TOLERANCE_STACKUP.md) (`61.00 × 113.00 × 16.00 mm` outer MJF PA12 2-piece shell, `4× M2.5 × 10 mm` Torx screws into brass heat-set inserts) is programmatically verified (`145/145` PASS in `hardware/scripts/verify_hardware.py`, including 3D STL ray-casting across all cutouts) against **EXTREME POSITIVE PCB TOLERANCES** AND **MJF PA12 shell tolerances (`±0.15 mm`)**:

| Mechanical Parameter | Nominal PCB / Spec | Extreme Positive Spec | Enclosure Feature | Verified Clearance / Fit |
| :--- | :---: | :---: | :---: | :--- |
| **PCB Width (X)** | `56.00 mm` | **`56.20 mm`** (`+0.10 mm`/edge) | Inner Cavity `56.50 mm` | **`+0.15 mm` / edge** inlay gap (zero interference) |
| **PCB Height (Y)** | `108.00 mm` | **`108.20 mm`** (`+0.10 mm`/edge) | Inner Cavity `108.50 mm` | **`+0.15 mm` / edge** inlay gap (zero interference) |
| **PCB Thickness (Z)** | `1.60 mm` | **`1.72 mm`** (`+0.12 mm`) | Axial Slot `1.78 mm` (`Z 6.20→7.98 mm`) | **`+0.06 mm` axial play** (`<= 0.08 mm` iron law) |
| **Shell Perimeter Seam** | `58.70 mm` stepped tongue | — | Groove `58.78 mm` | **`0.04 mm` / side** seam clearance |
| **LCD Stack & `H1/H2` Bosses** | `J3` `C2894931` (`2.50 mm`) + LCD (`3.00 mm`) = `5.50 mm` | Evaluated at `1.72 mm` PCB | Top cavity `6.08 mm`; `H1/H2` `Ø6.20 mm` bosses | **`+0.58 mm`** top PORON clearance; **`+1.77 mm`** radial (`+1.27 mm` Y) `H1/H2`-to-LCD clearance |
| **Bottom Cavity & Camera Well** | Tallest bottom SMD `2.40 mm`; rear camera barrel | Evaluated at `1.72 mm` PCB | Bottom cavity `4.20 mm`; `8.80×8.80 mm` camera pocket `Z = 1.00 mm` | **`+1.80 mm`** bottom air gap; flush `Ø9.20 mm` `45°`-beveled camera lens window |
| **Internal `TAMP_IN1` Boss (`SW6`)** | C&K `HDT0001` `SPST-NO` (`3.35 mm` free / `3.05 mm` act / `2.30 mm` hard stop) | Checked across **`1.48–1.72 mm` PCB** + **`±0.15 mm` MJF** | Solid molded boss at `Z = 10.45 mm` (zero glued elastomer) | **`+0.08 mm`** anti-crush margin at worst-case tight (`1.72 mm / -0.15 mm`); **`+0.13 mm`** guaranteed over-travel at worst-case loose (`1.48 mm / +0.15 mm`); prying lid `>= 0.40–0.52 mm` opens `SW6` & trips `TAMP_IN1` |
| **USB-C Boot Pocket & Buttons** | `J1` overhangs PCB `+0.80 mm`; 5-way `SW1–SW5` + 2 LEDs | Evaluated at `1.72 mm` PCB | Dual-shell `12.40×6.40 mm` boot recess (`1.80 mm` deep across Top & Bottom); `+0.05 mm` stem pre-travel | Full **`6.55 mm`** USB-C plug latching; **`0.0000 mm`** PCB-to-CAD alignment error; STL 3D ray-cast confirms all 5 buttons, 2 LEDs & USB-C boot pocket open |

---

## 6. Reproducible Firmware Build & Hardware Bring-Up SOP

### 6.1 Deterministic Reproducible Firmware Build (`Dockerfile.reproducible`)
Any community member can independently reproduce the exact `thumbv8m.main-none-eabihf` release firmware binary and verify its SHA-256 hash without trusting any developer machine:

```bash
# Build inside pinned deterministic Docker environment and export artifacts directly via BuildKit
docker build --output type=local,dest=./repro-artifacts -f Dockerfile.reproducible .
cat ./repro-artifacts/SHA256SUMS.txt
```

Determinism guarantees:
- Pinned `rust:1.92.0-slim-bookworm` base image and explicit `RUSTUP_TOOLCHAIN=1.92.0` (preventing toolchain drift when `rust-toolchain.toml` specifies `channel = "stable"`).
- Explicit source-only `COPY` directives excluding host `target/` directories, combined with strict `--locked` dependency resolution against committed `Cargo.lock` files (`crates/firmware-qemu/Cargo.lock` and `crates/firmware-stm32u5/Cargo.lock`), preserving each crate's `.cargo/config.toml` linker/size flags (`-Tlink.x`, `--icf=all`, `-enable-machine-outliner=always`).
- `--remap-path-prefix` stripping `/workspace`, `/usr/local/cargo`, and `/usr/local/rustup` build paths, `CARGO_INCREMENTAL=0`, and `SOURCE_DATE_EPOCH=0` eliminating timestamp drift.
- Exports deterministic ELF, raw `.bin`, section-size `.size.txt`, and `SHA256SUMS.txt` artifacts for `firmware-qemu`, `firmware-stm32u5-tropic01` (Route A), and `firmware-stm32u5-optiga` (Route B) directly into `./repro-artifacts/`.

### 6.2 New Board Bring-Up & Production Provisioning Checklist

> For the complete step-by-step JLCPCB EVT-0 ordering parameters, exact Route A (`TROPIC01`) vs Route B (`OPTIGA Trust M`) DNP split tables, off-board parts shopping list, and 8-step smoke-free bench bring-up SOP, see **[`docs/EVT0_ORDER_AND_BRINGUP_GUIDE.md`](./EVT0_ORDER_AND_BRINGUP_GUIDE.md)**.

1. **Unpowered Continuity Test:** Measure resistance to `GND` on `TP_5V`, `TP_3V3`, `TP_2V8`, and `TP_1V5` (`> 10 kΩ` expected after capacitor charge). Verify **infinite resistance (open circuit)** between USB-C `D+`/`D-` and all MCU pins.
2. **Current-Limited Power-On:** Supply `5.0 V` current-limited to `100 mA` via USB-C; confirm `TP_5V ≈ 4.97 V`, `TP_3V3 = 3.30 V ± 2%`, `TP_2V8 = 2.80 V ± 2%`, `TP_1V5 = 1.50 V ± 2%`.
3. **SWD Firmware Flash (Internal Pogo Pads):** Connect `probe-rs` / ST-Link to the bottom-layer internal pogo pads (`TP_SWDIO`, `TP_SWCLK`, `TP_NRST`, `TP_GND`) and flash the SHA-256-verified release ELF.
4. **Hardware Self-Test:** Confirm ST7789 test pattern, `320×240` camera live grayscale preview, 5-way button registration, encrypted SE session handshake + attestation signature, and `TAMP_IN1` switch actuation state.
5. **Production Hardening (End-User / Final Lock Only):**
   - Pair MCU TrustZone storage with the SE session key.
   - Verify reproducible firmware hash on screen.
   - **Warning:** Enabling `STM32U585` **RDP Level 2** permanently disables SWD/JTAG debugging and cannot be undone—only activate RDP Level 2 after confirming final audited release firmware!
