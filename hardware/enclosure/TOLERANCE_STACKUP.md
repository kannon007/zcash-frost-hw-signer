# Mechanical Enclosure Extreme Positive Tolerance Stackup & Dimensional Verification (REV 1.1)

> **Mandatory Mechanical Iron Law**: Every drop-in fit, axial clamping clearance, button pre-travel, LCD/boss clearance, USB-C plug latching depth, and internal `TAMP_IN1` switch actuation is verified at **EXTREME POSITIVE PCB TOLERANCE** (`T_pcb = 1.72 mm`, `ΔX/ΔY = +0.10 mm` per edge) AND **MJF PA12 shell tolerance (`±0.15 mm`)** — never merely at nominal `1.60 mm`!

---

## 1. Enclosure & PCB Dimensional Reference Table

| Parameter | Nominal Spec | Extreme Positive Spec | Enclosure Feature | Resulting Clearance / Fit | Requirement | Status |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| **PCB Width (X)** | `56.00 mm` | **`56.20 mm`** (`+0.10`/edge) | Inner Cavity `56.50 mm` | **`+0.15 mm` / edge** | Inlay gap = `0.15 mm` | **PASS** |
| **PCB Height (Y)** | `108.00 mm` | **`108.20 mm`** (`+0.10`/edge) | Inner Cavity `108.50 mm` | **`+0.15 mm` / edge** | Inlay gap = `0.15 mm` | **PASS** |
| **PCB Thickness (Z)** | `1.60 mm` | **`1.72 mm`** (`+0.12 mm`) | Axial Slot `1.78 mm` (`Z 6.20→7.98`) | **`+0.06 mm` axial play** | `0 < play <= 0.08 mm` | **PASS** |
| **Shell Perimeter Seam** | `58.70 mm` tongue | — | Groove `58.78 mm` | **`+0.04 mm` / side** | Seam clearance = `0.04 mm` | **PASS** |
| **Outer Envelope** | `61.00 × 113.00 × 16.00 mm` | — | Wall `2.25 mm`, `R = 5.0 mm` | Pocket handheld | Zero camera bump | **PASS** |
| **`H1/H2` Top Boss vs LCD** | Boss `Ø6.20` @ `(±23.5, +49.5)` | LCD corners `(±21.36, +45.13)` | Center-to-corner `4.866 mm` | **`+1.77 mm` radial (`+1.27 mm` Y)** | `>= 0.50 mm` | **PASS** |
| **LCD Stack (`J3` + Module)** | `J3` `PZ254-1-08-Z-8.5` (`2.50 mm`) + LCD (`3.00 mm`) | `5.50 mm` above `1.72 mm` PCB | Top cavity `6.08 mm` (`Z 7.92→14.00`) | **`+0.58 mm` headroom** | Zero bezel crash | **PASS** |

---

## 2. Vertical Z-Stackup Analysis (`Z = 0.00 mm` at Rear Exterior Face)

```
Z = 16.00 mm ── Top Shell Front Exterior Surface (LCD Bezel Chamfer & Keycaps +0.80 mm)
Z = 14.00 mm ── Top Shell Inner Ceiling (2.00 mm Front Wall Thickness)
Z = 13.42 mm ── 2.4" ST7789 IPS LCD Glass Top (1.72 mm PCB + 2.50 mm J3 C2894931 + 3.00 mm LCD)
                └─ +0.58 mm clearance to ceiling (filled by compressible 0.80 mm PORON dust gasket)
Z = 10.45 mm ── TAMP_IN1 Solid Molded Boss Tip (actuates C&K HDT0001 SPST-NO detector switch)
Z =  9.47 mm ── 5-Way Nav Button Stem Bottom (+0.05 mm free pre-travel at 1.72 mm PCB -> NO self-press!)
Z =  8.00 mm ── Top/Bottom Shell Exterior Parting Line (stepped lip rises to Z = 9.20 mm, 0.04 mm seam)
Z =  7.98 mm ── Top Shell PCB Hold-Down Clamp Datum
                ◄── +0.06 mm axial play at EXTREME POSITIVE 1.72 mm PCB (<= 0.08 mm Iron Law!)
Z =  7.92 mm ── Top Surface of EXTREME POSITIVE PCB (Z_shelf 6.20 + T_max 1.72 mm)
Z =  6.20 mm ── Bottom Shell PCB Seating Shelf Datum (Top Surface of 4x M2.5 Standoffs)
Z =  3.80 mm ── Lowest Bottom-Side IC/TVS Peak (D1 SMBJ5.0A 2.40 mm below PCB -> +1.80 mm air gap!)
Z =  2.00 mm ── Bottom Shell General Inner Floor (2.00 mm Rear Wall Thickness)
Z =  1.00 mm ── Recessed Rear Camera Optical Pocket Floor (8.80 x 8.80 mm well, OV2640 barrel flush)
Z =  0.00 mm ── Bottom Shell Rear Exterior Surface (Camera Lens Window Ø9.20 mm behind 45° bevel)
```

---

## 3. Subsystem Mechanical & Clearance Audits

### 3.1 Internal `TAMP_IN1` Tamper Switch Actuation (`SW6`, C&K / Littelfuse `HDT0001`)
- **Location**: PCB `(9.00, 76.00)` -> CAD `(-19.00, -22.00)`.
- **Switch Specs (`HDT0001`, `SPST-NO` vertical top-push detector switch, `35 gf` operating force)**:
  - Free stem height above PCB: `3.35 mm`
  - Actuation threshold (closes circuit): `3.05 mm` (`0.30 mm` pre-travel)
  - Full-stroke hard stop: `2.30 mm` (`0.75 mm` over-travel, `1.05 mm` total travel)
- **Solid Molded Boss Engagement (`Z_boss = 10.45 mm ± 0.15 mm` MJF PA12 tolerance — zero glued elastomer needed!)**:
  - **Worst-Case Tight (Extreme Positive PCB `1.72 mm` + Tight Shell `-0.15 mm`)**:
    - PCB top = `7.92 mm`, boss tip = `10.30 mm` -> switch compressed to **`2.38 mm`** -> **`+0.08 mm` positive margin above `2.30 mm` hard stop (ZERO CRUSH!)** (`+0.23 mm` at nominal shell!).
  - **Nominal (`1.60 mm` PCB + Nominal Shell)**:
    - PCB top = `7.80 mm`, boss tip = `10.45 mm` -> switch compressed to **`2.65 mm`** -> **`0.40 mm` over-travel past actuation (`3.05 mm`)** & **`0.35 mm` above hard stop (`2.30 mm`)**.
  - **Worst-Case Loose (Extreme Negative PCB `1.48 mm` + Loose Shell `+0.15 mm`)**:
    - PCB top = `7.68 mm`, boss tip = `10.60 mm` -> switch compressed to **`2.92 mm`** -> **`0.13 mm` guaranteed over-travel past `3.05 mm` actuation** -> **STILL FIRMLY CLOSED!**
  - **Lid-Pry Trigger**: Opening shell by `>= 0.40–0.52 mm` releases `HDT0001` (`SPST-NO` opens), breaking the active `TAMP_OUT1` -> `TAMP_IN1` circuit (or pulling `TAMP_IN1` HIGH in passive `R24` mode) and triggering immediate STM32U5 Backup SRAM auto-erase!

### 3.2 2.4" ST7789 IPS LCD Bezel, `H1/H2` Standoffs & 5-Way Navigation Plungers
- **LCD Center**: PCB `(28.00, 39.00)` -> CAD `(0.00, +15.00)`. Outer LCD module spans `X ∈ [-21.36, +21.36]`, `Y ∈ [-15.13, +45.13]`, clearing `H1/H2` Top Shell M2.5 bosses (`Ø6.20 mm` @ `(±23.50, +49.50)`) by **`+1.77 mm` radially** (`+1.27 mm` vertically).
- **LCD Connector**: `J3` uses `PZ254-1-08-Z-8.5` (`C2894931`, exact `2.50 mm` insulator standoff soldered between mainboard and breakout module) -> total LCD height = `2.50 + 3.00 = 5.50 mm` inside `6.08 mm` top cavity (**`+0.58 mm` headroom**).
- **5-Way Button Plungers** (`SW1..SW5`, `TS-1187A-B-A-B` `1.50 mm` height):
  - Centers: `UP (0, -22.0)`, `DOWN (0, -39.0)`, `LEFT (-10.0, -30.5)`, `RIGHT (+10.0, -30.5)`, `OK/CANCEL (0, -30.5)` (`8.5 mm` vertical / `10.0 mm` horizontal pitch -> sturdy `2.1 mm` MJF bridges between `Ø6.40 mm` holes!).
  - Keycap shaft `Ø6.00 mm` inside `Ø6.40 mm` bore (`0.20 mm` radial clearance). Stem bottom at `Z = 9.47 mm` leaves `+0.05 mm` free pre-travel at `1.72 mm` PCB -> zero false presses.

### 3.3 Power-Only USB-C Cutout & Cable Boot Recess (Both Shells)
- **USB-C Receptacle (`J1`, `TYPE-C-31-M-12`, `C165948`)**: Mounted at `Y_pcb = 104.70 mm` so front mouth sits at `Y_pcb = 108.80 mm` (`Y_cad = -54.80 mm`, overhanging the `108.00 mm` PCB edge by `+0.80 mm`).
- **Dual-Shell Recessed Cable Boot Pocket**: A `12.40 × 6.40 mm` pill pocket is cut **`1.80 mm` deep** (`Y_cad = -56.50 mm` inward to `-54.70 mm`) symmetrically across **BOTH Top Shell (`Z = 8.00..12.70 mm`) AND Bottom Shell (`Z = 6.30..8.00 mm`)**, bringing any molded USB-C cable collar within `0.10 mm` of the receptacle mouth for full **`6.55 mm` positive plug latching**!

### 3.4 Rear Camera Window & Internal-Only Debug Pads
- **Rear Camera (`OV2640` / `GC0308`)**: Centered at `CAD (0.00, +40.00)`. Internal `8.80 × 8.80 mm` pocket recessed `1.00 mm` down to `Z = 1.00 mm` seats the `5.5 mm` camera barrel cleanly flush inside the back wall behind a `Ø9.20 mm` `45°`-chamfered window.
- **No External Debug Apertures**: `SWDIO/SWCLK/USART1/BOOT0` pogo pads remain 100% enclosed inside the tamper-monitored housing.
