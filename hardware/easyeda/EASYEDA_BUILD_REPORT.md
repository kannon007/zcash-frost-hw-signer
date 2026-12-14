# EasyEDA Pro Native Build Report — Zcash Shielded FROST Hardware Signer (REV 1.1)

## 1. Project & Live Environment Metadata

| Field | Verified Value |
|---|---|
| **Project Name** | `zcash-frost-hw-signer` (personal space, standalone) |
| **Project UUID** | `8ade4154f255403ca156fa041575152c` |
| **Board** | `Board1` |
| **Schematic Document** | `Schematic1` (`c63136ecb69e6266`) |
| **Schematic Pages** | `P1` Power & USB-C (`a2046e3e9535cad7`) · `P2` MCU Core & Clocks (`a70277a4c63a8fb1`) · `P3` Dual SE, Anti-Tamper & Debug (`3d41b1c8d6f3cfca`) · `P4` Camera DCMI, LCD & 5-Way UI (`d918b052723824a3`) |
| **PCB Document** | `PCB1` (`031ddce73bf3cd5e`) |
| **System Library UUID** | `0819f05c4eef4c71ace90d822a990e87` |
| **Host / Connector / CLI** | EasyEDA Pro Web V4 `4.1.128` (`browser`) · Connector `1.26.0` · Daemon & CLI `v1.26.0` (`versionGate: ok`, `hostCompatibility: ok`) |
| **Automation Policy** | 100% typed `easyeda` CLI commands & declarative JSON playbooks (`design_data/*.json`); zero GUI/CUA/mouse/keyboard automation and zero `debug.exec_js`. |

All metadata is recorded in [`PROJECT_META.json`](PROJECT_META.json).

---

## 2. Catalog Resolution, Native BOM Reconciliation & Costing (`< $35` Target)

- Resolved **36 / 36** unique BOM and testpoint device keys directly against EasyEDA Pro V4 System Library (`0819f05c4eef4c71ace90d822a990e87`) with verified `deviceUuid`, `symbolUuid`, `footprintUuid`, and EasyEDA catalog C-numbers (`design_data/resolved_devices.json`).
- **Key parts verified natively in EasyEDA Pro V4 catalog**:
  - **MCU**: `STM32U585VIT6` (`C5270985`, `LQFP-100_L14.0-W14.0-P0.50-LS16.0-BL`, device `9182551798934387a2e023d9217f58f7`)
  - **Route A Primary SE (`U5`)**: `TROPIC01` (`C9900253832`, QFN-32 4×4 mm 0.40 mm pitch + EP + 3D model, device `708bccfd4dd44bf7b83ebb8e4d1f678c`) — **Consigned / Direct Sourcing Note**: `C9900253832` is an EasyEDA Pro catalog-footprint-only system library entry (NOT LCSC-stocked); procure consigned / direct from Tropic Square / authorized distributor as `DIRECT-TROPIC01` (`$5.500` @ 100u).
  - **Route B Fallback SE (`U6`)**: `SLS32AIA010MH` (`C539250`, USON-10 + EP, device `2c183de11ea84e00b1c1ef30ab3debd9`) — **Sourcing Note**: EasyEDA catalog `C539250`; procure consigned / distributor (`DIRECT-OPTIGA-M` / DigiKey `448-SLS32AIA010MHXTMA1CT-ND`, `$2.450` @ 100u) if LCSC stock is unavailable.
  - **Anti-Tamper Detector (`SW6`)**: `HDT0001` (`C221648`, C&K SPST-NO with locating posts, device `37e5b3fe622e4db08e16d01cf66b3c33`; alternate DigiKey `CKN10412CT-ND`, `$0.220` @ 100u).
  - **ST7789 LCD Header (`J3`)**: `PZ254-1-08-Z-8.5` (`C2894931`, 2.50 mm standoff height, device `1f4b7baef4964f03b515713ec78292ef`)
  - **Series Damping Resistors (`R20/R21/R22`)**: `0805W8F330JT5E` (`C17634`, 33 Ω ±1%, device `72b9a53b8e064184ad3626512d381c3c`)
  - **Air-Gap Power-Only USB-C (`J1`)**: `TYPE-C-31-M-12` (`C165948`, device `74d31c19993b4b9581f3175a7da4b280`)
  - **High-Side / Reverse-Polarity P-MOS (`Q1/Q2`)**: `AO3401A` (`C15127`, device `be56508f80684877b262e15e4d50e175`)
- **Native BOM Export Reconciliation (`design_data/native_bom_export.csv` vs [`BOM_easyeda_pro.csv`](BOM_easyeda_pro.csv))**:
  - Native EasyEDA BOM exported **34 rows** covering **83** populated BOM components (`addIntoBom: true`), cleanly excluding the **16** PCB-only items (`14` `TP_*` pogo/test pads + `D_BAT_DNP` + `R24`, `addIntoBom: false`, `addIntoPcb: true`).
  - Reconciled [`BOM_easyeda_pro.csv`](BOM_easyeda_pro.csv): **36 rows**, **99 / 99** explicit PCB designators, **0** LCSC C-number mismatches against the live EasyEDA BOM export.
- **Verified Unit Costing @ 100u (Matching `hardware/bom/BOM_routeA_tropic01.csv` & `BOM_routeB_optiga.csv`)**:

| Build Variant | Electronics BOM (`BOM_easyeda_pro.csv`) | Off-Board Modules + 4L ENIG PCB/PCBA + Enclosure | Total Unit Cost @ 100u | Target (`< $35.00`) |
|---|---:|---:|---:|---|
| **Route A (`TROPIC01` Primary)** | **$16.530** | $14.050 | **$30.580** | **PASS (-$4.42)** |
| **Route B (`OPTIGA Trust M` Fallback)** | **$13.423** | $14.050 | **$27.473** | **PASS (-$7.53)** |

---

## 3. Schematic Build & Save/Reload Verification (`P1..P4`)

Every schematic page passed `sch save` -> `doc reload` -> fresh `sch list --include-pins --include-bbox` readback (`design_data/sch_verify_report.json` & `design_data/verify_check_P1..P4.json`):

| Page | Block Scope | Parts | Pins Wired | Explicit NC | Floating | `sch check` Electrical / Flag Issues | `bridge-check` | Native `sch drc` | Snapshot |
|---|---|---:|---:|---:|---:|---|---|---|---|
| `P1` (`a2046e3e9535cad7`) | Power & Air-Gapped USB-C | 25 | 60 | 9 | 0 | `0` err, `0` dup/redundant/reversed flags (`8` marker-overlap warn) | `rc=0` | **PASS** (`0` fatal, `0` error, `2` advisory warn) | [`sch_P1.png`](snapshots/sch_P1.png) |
| `P2` (`a70277a4c63a8fb1`) | STM32U585VIT6 MCU, Analog, Clocks, Reset | 23 | 115 | 32 | 0 | `0` err, `0` dup/reversed flags (`7` marker, `3` desig warn) | `rc=0` | **PASS** (`0` fatal, `0` error, `2` advisory warn) | [`sch_P2.png`](snapshots/sch_P2.png) |
| `P3` (`3d41b1c8d6f3cfca`) | Dual SE (`TROPIC01` + `OPTIGA`), Tamper, Debug | 23 | 55 | 25 | 0 | `0` err, `0` dup/reversed flags (`5` marker, `2` desig warn) | `rc=0` | **PASS** (`0` fatal, `0` error, `2` advisory warn) | [`sch_P3.png`](snapshots/sch_P3.png) |
| `P4` (`d918b052723824a3`) | Camera 24p FPC, ST7789 LCD, 5-Way UI & LEDs | 28 | 93 | 3 | 0 | `0` err, `0` dup/reversed flags (`32` marker, `9` desig warn) | `rc=0` | **PASS** (`0` fatal, `0` error, `2` advisory warn) | [`sch_P4.png`](snapshots/sch_P4.png) |
| **Total** | **Full Signer REV 1.1** | **99** | **323** | **69** | **0** | **`0` electrical / `0` dup / `0` reversed flags** | **`0` errors** | **`0` fatal / `0` error** | **4/4 PNGs** |

### Verified Netlist & Critical Electrical Invariants (`sch_verify_report.json`)
- **Net Parity**: **73 / 73** nets matched (`missingNets: []`, `extraNets: []`, `wrongNetPins: []`, `missingNcPins: []`, `unexpectedNetOnNcPins: []`, `allPassed: true`) against `hardware/kicad/zcash-frost-signer.net` and `hardware/pinmux.json`.
- **Advisory Warnings (`SHOWDANDLING`, 2 items)**: Intentionally correspond to the 2 single-pin DNP/optional expansion pads `VBAT_CAP_OPT` (`D3:2`) and `VBAT_EXT_DNP` (`D_BAT_DNP:2`), preserving exact 73-net parity with the reference netlist.
- **Air-Gap USB-C (`usbc_data_airgap_nc: true`, `mcu_pa11_pa12_airgap_nc: true`)**: `J1` pins `A6, A7, B6, B7, A8, B8` (`DP1/DN1/DP2/DN2/SBU1/SBU2`) and `U1` pins `70 (PA11)` / `71 (PA12)` have explicit NC flags and empty nets. `J1` `CC1`/`CC2` each pull down via `5.1 kΩ` (`R1/R2`).
- **Power Protection Chain (`q1_reverse_polarity_pmos: true`)**: `VBUS_RAW -> F1 (1206L050/15YR) -> VBUS_FUSED -> D1 (SMBJ5.0A, K=1, A=2) -> Q1 (AO3401A, D=3, S=2=5V_PROT, G=1=VBUS_GATE + R3 100k + D2 BZT52C6V8 K=1, A=2) -> U2 (3.3V), U3 (2.8V), U4 (1.5V from 3.3V)`.
- **Dual SE Isolation (`q2_highside_se_switch: true`, `r6_tied_to_se_3v3: true`)**: `Q2` (`AO3401A`) switches `3V3 -> SE_3V3` under `PE15 (SE_PWR_EN_N)` active-LOW + `R18` `10 kΩ`; `R6` (`10 kΩ` `SE_SPI_CS_N` pull-up) is tied directly to switched `SE_3V3` (zero phantom back-powering). `U6` (`OPTIGA Trust M`) shares `I2C3` (`PC0/PC1/PC2`).
- **Real Symbol Pinout & Flag Audits Applied**:
  - `LED1` (`KT-0603G`, EasyEDA pin `2=A`, `1=K` reversed vs `LED2` `1=A`, `2=K`) -> wired `LED1:2=LED_G_A`, `LED1:1=GND`, `LED2:1=LED_R_A`, `LED2:2=GND` (`led1_led2_polarity: true`).
  - `SW1..SW5` (`TS-1187A-B-A-B`) and `SW6` (`HDT0001`): verified 4-pin paired contacts visually via `sch export-image` (`1-2` shorted internally, `3-4` shorted internally) -> wired `1,2` and `3,4` across the switched poles (`sw6_tamper_pairs: true`).
  - `U6` EP pin `11`, `J1` shield legs `1..4`, `J2` mounting tabs `25, 26` tied to `GND`.
  - Duplicate stacked `GND` marker (`4e3c8133ae0432b8`) and reversed `GND` flag (`1401a2cbf01cb199`) on `P1` were both removed and replaced cleanly (`duplicateNetMarkers: 0`, `redundantNetMarkers: 0`, `reversedNetFlags: 0` verified in fresh post-reload `verify_check_P1.json`).

---

## 4. PCB Build, Mechanical Envelope, Pure-Orthogonal Routing & Native DRC (`PCB1`)

### Board Geometry, Stackup, Placement & Design Rules (Verified After `doc reload`)
- **Schematic -> PCB Sync (`pcb import-changes`)**: **99 / 99** footprints synced cleanly (`componentsBefore: 0 -> componentsAfter: 99`, `duplicateUniqueIds: []`, **0** Schematic-to-PCB netlist errors).
- **Board Outline**: **`56.00 × 108.00 mm`** (`2204.72 × 4251.97 mil`) with **`2.50 mm`** (`98.43 mil`) rounded corners (`arc-polyline`, `locked: true`), verified via `pcb outline-get` after `doc reload`.
- **4-Layer Stackup**: `copperLayerCount: 4` (`Top Layer (1)`, `Inner1 (15)`, `Inner2 (16)`, `Bottom Layer (2)`), persisted after `doc reload`.
- **JLCPCB 4-Layer Design Rules**:
  - `copperThickness1oz`: Track-to-Track clearance **`0.127 mm`** (`5 mil`), Track width **`0.127 mm` min / `0.20 mm` default**.
  - `PWR_Class` (`11` power/GND nets) bound to `PWR_Rule`: **`0.127 mm` min (fine-pitch neckdown) / `0.35 mm` default**.
  - `viaSize`: **`0.25 mm` drill / `0.45 mm` outer diameter** (`9.84 / 17.72 mil`).
- **Mounting Holes (`H1..H4`)**: Four M2.5 **`2.70 mm`** circular NPTH board cutouts (`locked: true` on Multi-Layer) + **`5.00 mm`** copper keepout regions across all 4 copper layers at `(4.5, 103.5)`, `(51.5, 103.5)`, `(4.5, 4.5)`, `(51.5, 4.5)` mm (EasyEDA Y-up).
  - **LCD Clearance**: `2.4"` ST7789 LCD envelope spans `Y = 38.87..99.13 mm` (EasyEDA Y-up); `H1/H2` pad keepout bottom edge sits at `101.00 mm` -> **`1.87 mm` clearance** (`>= 0.50 mm` spec).
- **Placement Verification (Zero Overlaps)**:
  - **12 TOP** components (`J1, J3, SW1..SW6, LED1, LED2, R16, R17`) + **87 BOTTOM** components (`U1, U5, U6, Q1, Q2, U2..U4, J2, Y1, Y2, passives, 14 TP_*`), fixed mechanicals locked.
  - `J1` USB-C verified at `minY = -0.80 mm` bottom overhang (`X: 23.07..32.93 mm`), receptacle opening facing bottom edge, **0 copper** connected to `A6/A7/B6/B7/A8/B8`.
  - **Zero-Overlap Nudges Verified Live**: `FB1 -> (41.40, 49.60)` mm, `C24 -> (38.80, 52.30)` mm, `R7 -> (41.60, 56.20)` mm -> **`0` same-side component bbox overlaps** across all `99` footprints in fresh post-reload `pcb_dump_final.json`.
  - **Mechanical DFM Fix**: `R24` and `C5` relocated clear of `SW6` (`HDT0001`) through-board locating posts (`Slot Region` errors: `0`).

### Routing, Pours, Silkscreen & Final Post-Reload Native PCB DRC Readback (Round 2)
After full deployment of the pure-orthogonal (`0°/90°`) 91-pin pre-fanout + Specctra-style path-guided rip-up-and-reroute solution (`design_data/pcb_pathfinder_v3.py`, `design_data/astar_route_solution_v3.json`) + chunked silkscreen cleanup (`design_data/pcb_silk_cleanup.py`) + **`pcb save -> doc reload -> pcb via-bond -> pcb pour-rebuild -> pcb save`** (zero `staleRisk`):
- **Routed Copper (`pcb_dump_final.json`, `pcb_report_final.json`)**: **`3,586`** pure-orthogonal tracks across all **`73 / 73`** nets (`24,183 mil` total on `PWR_Class`), **`445`** vias (`0.25 / 0.45 mm`), **`4`** rebuilt solid copper pours (`Inner1 = GND`, `Inner2 = 3V3`, `TOP = GND`, `BOTTOM = GND`).
- **Final Native EasyEDA Pro DRC (`design_data/pcb_drc_final.json`)**:
  - **`passed: true`**
  - **`violations: []` (0 total violations)**
  - **Connection Errors**: **`0`** (`73 / 73` nets = **100.0% routed & connected**, down from `34 -> 0`)
  - **Clearance Errors**: **`0`** (`0` Track-to-Track, `0` Track-to-Via, `0` Pad-to-Track, `0` Pad-to-Via, `0` Via-to-Via, down from `39 -> 0`)
  - **Physical / Short / Slot / Hole / Netlist Errors**: **`0`**
- **Final Post-Reload DFM Check (`design_data/pcb_check_final.txt`)**:
  - **`ERROR=0`** (down from `39 -> 0`)
  - **`clearance=0`** (`39 -> 0`), **`acute=0`** (`16 -> 0`), **`nonOrtho=0`** (`78 -> 0`), **`singleLayerVia=0`** (`10 -> 0`), **`overlapVia=0`**
  - **Silkscreen**: **`silkFlipped=0`** (`46 -> 0`), **`silkOverPad=0`** (`42 -> 0`), **`silkOffBoard=0`**; `TP_SWDIO..TP_SWD_GND` pogo row labels staggered cleanly above/below pads with compact `24 mil` / `5 mil` silk.
  - **Pours & Mechanical**: `netlessPour=0`, `floatingIsland=0`, `powerNotPoured=0`, `netlessViaInPad=0`, `copperNearEdge=0`, `plugClearance=0`, `matingBlocked=0`, `openingInward=0`.

### Two-Round Board-Fitted Visual Snapshots
| Round | View | Snapshot | Key Visual Verification |
|---|---|---|---|
| **Round 1** | Placement TOP | [`pcb_r1_placed_top.png`](snapshots/pcb_r1_placed_top.png) | `J1` `-0.80 mm` overhang facing bottom, 5-way D-pad, `J3` LCD header, `SW6`, `LED1/2`, `H1..H4` clear of LCD |
| **Round 1** | Placement BOTTOM | [`pcb_r1_placed_bottom.png`](snapshots/pcb_r1_placed_bottom.png) | `U1` centered, `J2` top, `U5` left, `U6` right, LDO/power chain bottom, debug pogo row |
| **Round 2** | Routed TOP + Outline | [`pcb_r2_routed_top.png`](snapshots/pcb_r2_routed_top.png) | `56×108 mm` rounded outline, pure-orthogonal TOP routing, upright silkscreen, zero copper on `J1` air-gap pins |
| **Round 2** | Routed BOTTOM + Outline | [`pcb_r2_routed_bottom.png`](snapshots/pcb_r2_routed_bottom.png) | `FB1/C24/R7` zero-overlap spacing, `U1`/`J2` alternating fanouts, cleaned non-overlapping silkscreen & staggered `TP_*` labels |
| **Round 2** | Combined All Layers | [`pcb_r2_routed_all.png`](snapshots/pcb_r2_routed_all.png) | Full 4-layer 0-DRC routing overview across `TOP`, `BOTTOM`, `Inner1 (GND)`, `Inner2 (3V3)` |

---

## 5. Observed Host & Connector Limitations (Recorded Factually)

1. **Desktop Electron Host vs Chrome Web V4**: Desktop `JLCEDAPro/4.1.128` (`Electron/41.2.1`) stalled on `document.open` and `sch list --include-bbox`; project was built cleanly on Chrome Web V4 (`pro.lceda.cn/editor`, `4.1.128`) with connector `v1.26.0`. Backgrounding the browser tab (`pageVisibility: "hidden"`) blocks WebGL canvas repainting for `pcb stage-snapshot` (all non-snapshot CLI reads/writes/DRC continue normally).
2. **Inner Plane Layer Type (`easyeda-api-sdk#44`)**: `pcb_Layer.modifyLayer` returned `HOST_MODIFY_LAYER_REJECTED` on `4.1.128` when attempting to flip `Inner1 (15)` to a negative `PLANE` layer; verified positive solid copper pours (`Inner1 = GND`, `Inner2 = 3V3`) were used instead and pass native `pcb drc` with `0` violations.
3. **Embedded QFN Via Bonding (`#118`)**: `pcb via-bond` assignments do not persist across `doc reload` in EasyEDA Pro `4.1.128`; re-run `pcb via-bond` after any reload prior to DRC/Gerber export.
4. **Native WebAssembly Autorouter (`pcb autoroute`)**: Both full-board `--optimize completion` (`6m` timeout, reached `3%`) and targeted 12-net `--optimize faster` (`2m` timeout, reached `5%`) cancelled without committing intermediate copper; deterministic pure-orthogonal 4-layer routing with 91-pin alternating fanout + Specctra path-guided rip-up-and-reroute (`design_data/pcb_pathfinder_v3.py`) achieved **100% (`73/73`) nets routed and native EasyEDA `pcb drc: passed: true` (`0` violations)**.
5. **Bulk `pcb silk-align` Timeout**: Calling `pcb silk-align` on all 99 parts at once hit the 18s connector write budget (`writeStall`); chunking via `pcb silk-set` + 10-ref `pcb silk-align` + pad-aware sweep (`design_data/pcb_silk_cleanup.py`) cleanly achieved **`silkFlipped=0`** and **`silkOverPad=0`**.
6. **Native `.epro2` Archive Export on Web V4**: Initial attempts while the Web V4 tab was backgrounded hit the 60s HTTP timeout (`context deadline exceeded`) / `connector disconnected before responding`. Subsequent official `easyeda project export` with the browser tab visible (`pageVisibility: "visible"`) succeeded and exported [`fab/zcash-frost-hw-signer.epro2`](fab/zcash-frost-hw-signer.epro2) (`989,689` B, `zipIntegrityVerified: true`, `CRC OK`, `restoreVerified: false` — cloud re-import intentionally omitted; full manufacturing & source SHA-256 inventory in [`fab/EXPORT_MANIFEST.md`](fab/EXPORT_MANIFEST.md)). The live project also remains persisted in EasyEDA Pro personal cloud (`projectUuid: 8ade4154f255403ca156fa041575152c`) alongside all declarative playbooks, BOM CSVs, readback JSONs, and PNG snapshots in `hardware/easyeda/`.
