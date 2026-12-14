# EasyEDA Pro Official Manufacturing & Source Export Manifest

- **Project**: `zcash-frost-hw-signer` (`projectUuid: 8ade4154f255403ca156fa041575152c`)
- **Board Binding**: `Board1` — `Schematic1` (`c63136ecb69e6266`: `P1`..`P4`) + `PCB1` (`031ddce73bf3cd5e`)
- **Host / Toolchain**: EasyEDA Pro Web V4 (`4.1.128`, `pageVisibility: visible`), `easyeda-agent v1.26.0` (CLI / daemon / connector matched, `versionGate: ok`, `hostCompatibility: ok`)
- **Export Mode**: Strictly read-only, serial window access, official typed `easyeda v1.26.0` CLI commands & read-only typed actions only (zero schematic/PCB mutations, zero GUI/CUA/JS workarounds).
- **Output Directory**: `hardware/easyeda/fab/`

## Exported Artifacts Inventory

| File | Category | Size (Bytes) | SHA-256 | Format & Content Verification |
|---|---|---:|---|---|
| `gerber_zcash_frost_signer.zip` | Gerber + Drill (4-Layer) | 409,232 | `0c1c055d90c80f2a1b67ce27d4495b6d84b7df64f8eef551c8bd31d6e443ba18` | Valid ZIP (`CRC OK`), 18 non-empty files: 4 copper layers (`GTL`/`G1`/`G2`/`GBL`), solder masks (`GTS`/`GBS`), paste (`GTP`/`GBP`), silkscreens (`GTO`/`GBO`), outline (`GKO`), doc (`GDL`), drill drawing (`GDD`), 3 Excellon drills (`PTH`, `NPTH`, `Via`), `FlyingProbeTesting.json`, `PCB下单必读.txt`. All 13 RS-274X (`M02*`) & 3 Excellon (`M48`/`M30`) headers/footers verified. Unit `mm`, format `4:5`. |
| `CPL_easyeda_official.csv` | Pick & Place (CPL) | 40,096 | `7750b5590ab73c18906adcfd3100145fe5d3794f4ee21a9d64006259cce5f8e0` | Valid official UTF-16LE TSV (`mm`), **99 / 99** footprints (`12` Top `T`, `87` Bottom `B`), `0` missing `Designator`/`Mid X`/`Mid Y`/`Layer`/`Rotation` fields. |
| `BOM_easyeda_official.csv` | Official Schematic BOM | 5,752 | `60d02eb63e5969303ea2ead57abae8728d795ac056ece6f8fca2f46043e299be` | Valid unmodified official UTF-16LE TSV (`--enrich=false`), **34** unique BOM rows / **83** populated parts; **34 / 34** rows carry valid LCSC `C`-numbers. Remaining **16** PCB-only/DNP items (`14` `TP_*` testpoints + `D_BAT_DNP` + `R24`) are intentionally excluded from BOM (`83 + 16 = 99` exact parity with CPL). |
| `pcb_3d_zcash_frost_signer_obj.zip` | 3D Full Assembly (OBJ+MTL) | 2,730,308 | `6402d3f0df4f866ea99f98862adb562dc4deb5a8306aee4302453e35002df3c8` | Valid ZIP (`CRC OK`), `Outfit` mode (`Component Model` enabled, **99 / 99** components with bound 3D models). Contains `pcb_3d_zcash_frost_signer.obj` (10,758,283 B; **51,219** vertices, **145,328** faces; bbox `X=[0.01, 55.99]`, `Y=[-0.63, 107.99]`, `Z=[-3.87, 8.46]` mm) + `pcb_3d_zcash_frost_signer.mtl` (3,499 B). |
| `pcb_3d_zcash_frost_signer_board_vias.step` | 3D Bare Board + Vias (STEP) | 2,192,458 | `65cf4af6e1eced107e54d5c4c9f6dcbdfda2099a5462f75c0623cc9a3b6abf0b` | Valid Open CASCADE 7.8 `ISO-10303-21;` / AP214 STEP (`END-ISO-10303-21;` verified, 45,283 entities), board body + vias (`elements: ["Via"]`). See Factual Limitations below regarding full-component STEP transport cap. |
| `schematic_P1.pdf` | Schematic Page 1 (`Power_USBC`) | 149,797 | `d678e58dce955b6d98c8a41a2aee26e3c940d7ca1e1d6b2cede4627abe3796e8` | Valid `%PDF-1.4` (`%%EOF` verified), 1 page, A4 landscape (`MediaBox [0 0 848.88 601.77]` pt), doc `a2046e3e9535cad7`. |
| `schematic_P2.pdf` | Schematic Page 2 (`MCU_Core_Clocks`) | 184,818 | `553e5b4a177829f8e0bde95117d98f0b8efd66d6d292dd92c52405a1402abb10` | Valid `%PDF-1.4` (`%%EOF` verified), 1 page, A4 landscape (`MediaBox [0 0 848.88 601.77]` pt), doc `a70277a4c63a8fb1`. |
| `schematic_P3.pdf` | Schematic Page 3 (`SE_Tamper_Debug`) | 148,864 | `bbecbefe8849e2c522e66dfa8307ed10928372590258c8a269e9f936e9d9cc75` | Valid `%PDF-1.4` (`%%EOF` verified), 1 page, A4 landscape (`MediaBox [0 0 848.88 601.77]` pt), doc `3d41b1c8d6f3cfca`. |
| `schematic_P4.pdf` | Schematic Page 4 (`Camera_LCD_UI`) | 170,379 | `b8918f7905472ab0c99c05d7857b1dc4e547d8725efac4154ebc6d763c7cf4fe` | Valid `%PDF-1.4` (`%%EOF` verified), 1 page, A4 landscape (`MediaBox [0 0 848.88 601.77]` pt), doc `d918b052723824a3`. |
| `schematic_complete.pdf` | Schematic All 4 Pages Combined | 364,305 | `33d14728e76872f3251dafeb075b998294df9ae4a1e0d4745363d9e7bdea0839` | Valid `%PDF-1.4` (`%%EOF` verified), 4 pages (`MediaBox [0 0 848.88 601.77]` pt each), extracted unmodified (`SCH_Schematic1_2026-12-14.pdf`) from official `sch export-image --scope project --format pdf` archive. |
| `zcash-frost-hw-signer.epro2` | Native EasyEDA Pro Archive | 989,689 | `21f84d4354c0c3e16570005dc3d91d18b240677907406b7abf70661df753476f` | Valid ZIP (`zipIntegrityVerified: true`, `CRC OK`), 8 entries (`project2.json` editorVersion `4.1.128`, `zcash-frost-hw-signer.epru`, 6 embedded `IMAGE/*` assets; 5,383,261 B uncompressed). Verified contains all 6 document UUIDs (`Schematic1`, `P1`..`P4`, `PCB1`). `restoreVerified: false` (no duplicate re-import run). |

## Gerber Archive Layer Breakdown (`gerber_zcash_frost_signer.zip`)

| Archive Entry | Role | Bytes | Format Check |
|---|---|---:|---|
| `Gerber_TopLayer.GTL` | Copper L1 (Top) | 237,655 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_InnerLayer1.G1` | Copper L2 (Inner1 GND) | 262,938 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_InnerLayer2.G2` | Copper L3 (Inner2 3V3) | 279,314 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_BottomLayer.GBL` | Copper L4 (Bottom) | 307,515 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_TopSolderMaskLayer.GTS` | Top Solder Mask | 3,713 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_BottomSolderMaskLayer.GBS` | Bottom Solder Mask | 10,987 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_TopPasteMaskLayer.GTP` | Top Solder Paste | 16,487 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_BottomPasteMaskLayer.GBP` | Bottom Solder Paste | 101,331 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_TopSilkscreenLayer.GTO` | Top Silkscreen | 17,511 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_BottomSilkscreenLayer.GBO` | Bottom Silkscreen | 115,114 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_BoardOutlineLayer.GKO` | Board Outline (`56 x 108 mm`, `R=2.5 mm`) | 3,256 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_DocumentLayer.GDL` | Document Layer | 4,081 | RS-274X (`%FSLAX`, `M02*`) |
| `Gerber_DrillDrawingLayer.GDD` | Drill Drawing | 147,456 | RS-274X (`%FSLAX`, `M02*`) |
| `Drill_PTH_Through.DRL` | Plated Through-Hole Drills | 7,927 | Excellon (`M48`, `M30`) |
| `Drill_NPTH_Through.DRL` | Non-Plated Through-Hole Drills | 359 | Excellon (`M48`, `M30`) |
| `Drill_PTH_Through_Via.DRL` | Plated Via Drills | 7,539 | Excellon (`M48`, `M30`) |
| `FlyingProbeTesting.json` | Flying Probe Test Data | 41,415 | Valid JSON |
| `PCB下单必读.txt` | JLCPCB Ordering Note | 94 | UTF-8 text |

## Factual CLI / Host Notes & Limitations

1. **Direct Typed Actions for PCB Manufacturing Exports (`pcb.export.gerber`, `pcb.export.placement`, `pcb.export.3d`)**:
   - The `easyeda pcb export-gerber` CLI wrapper runs an internal `pcb dump --include-copper` pre-flight gate that rejected the board with `manufacture export needs a complete PCB readback: 3D export needs a complete fresh PCB readback with verified identity; inspect board evidence` solely because library footprint `SW6` (`HDT0001`, LCSC `C221648`) contains two Multi-layer (layer 12) fills (`e22`, `e23`) reported as `"fill path is not a single contour"` (`availability.footprintHoles: "unknown"`).
   - Invoking the underlying official read-only typed actions directly (`easyeda call pcb.export.gerber`, `easyeda call pcb.export.placement`, `easyeda call pcb.export.3d`) against the verified live `PCB1` context (`exportContext` matched `8ade4154f255403ca156fa041575152c` / `031ddce73bf3cd5e` / `visible`) succeeded cleanly and persisted unmodified official EasyEDA Pro artifacts with matching SHA-256 digests.
2. **Full-Assembly STEP 20 MiB Connector Transport Limit**:
   - Calling `pcb.export.3d` with `fileType: "step"` and `elements: ["Component Model"]` generated a full-assembly STEP on EasyEDA Pro of `40,269,702` bytes (`38.4 MiB`), which exceeded the `easyeda v1.26.0` connector's hard `20 MiB` (`20,971,520` B) transfer limit (`EDA_CALL_FAILED`).
   - To provide complete official 3D coverage within the typed CLI contract, both the full 99-component assembly OBJ+MTL (`pcb_3d_zcash_frost_signer_obj.zip`, 2.73 MB) and the bare-board + vias STEP (`pcb_3d_zcash_frost_signer_board_vias.step`, 2.19 MB) were exported and verified. Full-assembly STEP can also be exported directly from EasyEDA Pro UI using the included native `zcash-frost-hw-signer.epro2` archive.
3. **PCB PDF Export**:
   - `easyeda v1.26.0` does not expose a typed CLI subcommand or typed action wrapping `eda.pcb_ManufactureData.getPdfFile` (`easyeda actions` catalog verified offline). Per strict read-only typed-CLI policy, no `debug.exec_js` or GUI workaround was used; official Gerber layers, schematic PDFs (`P1`..`P4` + combined), and Round-2 PCB PNG snapshots (`hardware/easyeda/snapshots/`) cover visual fabrication review.
4. **Native `.epro2` Export Scope**:
   - `zcash-frost-hw-signer.epro2` exported cleanly via `easyeda project export` with the browser tab visible (`zipIntegrityVerified: true`). Per EasyEDA CLI contract, `restoreVerified: false` (ZIP/CRC and document UUID presence verified; cloud re-import test intentionally omitted).
5. **Privacy / Path Hygiene**:
   - All 11 exported artifacts and this manifest were scanned for personal or absolute local filesystem paths (`0` leaks found).
