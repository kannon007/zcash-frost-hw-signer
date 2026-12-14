# EasyEDA Pro V4 & JLCPCB Import / Manufacturing Guide

> **CLI / Daemon Check**: `easyeda health` was queried against local ports `60832–60841` and returned `status: not_found` (EasyEDA Pro desktop/Web connector daemon not active during automated Stage-0 build). Therefore, all native open-hardware source files are delivered in standard **KiCad 8/9 S-expression format** (`.kicad_pro`, `.kicad_sch`, `.kicad_pcb`, `.net`), which **EasyEDA Pro V4 imports natively** with zero data loss, alongside pre-formatted **JLCPCB BOM & CPL CSVs**.

---

## 1. One-Click Import into EasyEDA Pro V4

1. Open **EasyEDA Pro V4** (Web or Desktop V4.1.60+).
2. Select **File -> Import -> KiCad...**
3. Select the project archive or individual files from `hardware/kicad/`:
   - `zcash-frost-signer.kicad_pro`
   - `zcash-frost-signer.kicad_sch`
   - `zcash-frost-signer.kicad_pcb`
4. Verify the 4-layer stackup maps cleanly to **JLCPCB `JLC04161H-7628`**:
   - **L1 (`TopLayer` / `F.Cu`)**: Signal + 2.4" ST7789 LCD header + 5-way nav switches + `SW6` Tamper + Power-Only USB-C (`1 oz`)
   - **L2 (`Inner1` / `In1.Cu`)**: Unbroken Solid `GND` Reference Plane (`0.5 oz`)
   - **L3 (`Inner2` / `In2.Cu`)**: Split Power Plane (`3V3`, `2V8_CAM`, `5V_PROT`, `0.5 oz`)
   - **L4 (`BottomLayer` / `B.Cu`)**: `STM32U585VIT6` (LQFP100) + `TROPIC01` / `OPTIGA` SE + 24-pin Camera FPC (`J2`) + Protection Chain + LDOs + Internal Debug Pogo Pads (`1 oz`)
5. Run **Design -> Check DRC** and verify:
   - USB-C `J1` pins `DP1/DN1/DP2/DN2/SBU1/SBU2` and MCU `U1` pins `PA11` (70) / `PA12` (71) remain **physically unconnected (Air-Gap Iron Law)**.
   - Every `LCSC` property matches `hardware/bom/BOM_routeA_tropic01.csv` (or `BOM_routeB_optiga.csv`).

---

## 2. Direct JLCPCB PCB + SMT Assembly Ordering

1. **PCB Fabrication Specs**:
   - **Layers**: `4`
   - **Dimensions**: `56.00 mm × 108.00 mm`
   - **Stackup**: `JLC04161H-7628` (controlled impedance optional)
   - **Thickness**: `1.6 mm` nominal (enclosure verified for worst-case positive tolerance **`1.72 mm`** and **`+0.10 mm` per edge**!)
   - **Surface Finish**: **ENIG-RoHS** (required for fine-pitch `0.4 mm` QFN-32 `TROPIC01`, `0.5 mm` FPC `J2`, and gold pogo test pads)
   - **Copper Weight**: `1 oz` outer / `0.5 oz` inner
2. **SMT Assembly Uploads**:
   - Upload `hardware/bom/BOM_routeA_tropic01.csv` (Primary `TROPIC01` build) **or** `hardware/bom/BOM_routeB_optiga.csv` (Fallback `OPTIGA Trust M` build).
   - Upload `hardware/bom/CPL_placement.csv` (check `RouteA_Pop` / `RouteB_Pop` DNP column; `D_BAT_DNP` is always DNP for the battery-free cold-storage build).
   - Consign `TROPIC01` (Route A) or `SLS32AIA010MH` (Route B) via JLCPCB Global Parts / DigiKey consignment.

---

## 3. Critical Assembly & Rework SOP (FPC Connector Iron Law)

> **WARNING — NEVER USE A HOT-AIR GUN ON `J2` (24-PIN 0.5 mm FPC ZIF SOCKET)!**
>
> The thermoplastic actuator latch and housing of `AFC01-S24FCC-00` (`C262276`) deform irreversibly under top-down hot-air rework.
> - **Mandatory Rework Tool**: Use a temperature-controlled **bottom preheater plate (`底部加热台`)** at `160–180 °C` with localized fine-tip soldering iron (`T12-ILS` / knife tip + rosin flux) or controlled reflow profile.
> - Verify explicit **Pin-1 silkscreen dots** (`U1`, `U5`, `U6`, `J2`, `J3`, `U2–U4`) and **diode cathode bars** (`D1` `SMBJ5.0A`, `D2` `BZT52C6V8`, `LED1`, `LED2`) before powering on `VBUS`.
> - **First Power-Up Checklist (Before Connecting LCD/Camera)**:
>   1. Apply `5.0 V` current-limited (`200 mA`) supply to `J1` USB-C.
>   2. Probe `TP_5V` (`4.95–5.05 V`), `TP_3V3` (`3.27–3.33 V`), `TP_2V8` (`2.76–2.84 V`), `TP_1V5` (`1.47–1.53 V`) relative to `TP_GND`.
>   3. Connect ST-Link to bottom internal pogo pads (`TP_SWDIO`, `TP_SWCLK`, `TP_NRST`, `TP_SWD_GND`) and verify `STM32U585VIT6` IDCODE before closing enclosure.
