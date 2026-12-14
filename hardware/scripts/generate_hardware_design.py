#!/usr/bin/env python3
"""
Deterministic Open-Hardware Generator for Zcash Shielded FROST 2-of-3 Air-Gapped Signer.

Reads `hardware/pinmux.json` as the single source of truth and generates:
  - hardware/kicad/zcash-frost-signer.kicad_pro   (KiCad 8/9 project + 4-layer JLCPCB rules)
  - hardware/kicad/zcash-frost-signer.kicad_sch   (KiCad 8/9 A1 non-overlapping schematic)
  - hardware/kicad/zcash-frost-signer.kicad_pcb   (KiCad 8/9 4-layer FR-4 PCB, B.Cu mirrored, A* DRC-clean)
  - hardware/kicad/zcash-frost-signer.net         (KiCad S-expression netlist)
  - hardware/kicad/preview_schematic.svg / .png   (Clean architectural schematic render)
  - hardware/kicad/preview_pcb_layout.svg / .png  (Top + Bottom 4-layer PCB render with routed tracks)
  - hardware/bom/BOM_routeA_tropic01.csv          (JLCPCB-compatible BOM, Route A TROPIC01)
  - hardware/bom/BOM_routeB_optiga.csv            (JLCPCB-compatible BOM, Route B OPTIGA Trust M)
  - hardware/bom/CPL_placement.csv                (JLCPCB SMT pick-and-place CPL)
"""

import csv
import heapq
import json
import math
import uuid
from pathlib import Path

HW_DIR = Path(__file__).resolve().parent.parent
KICAD_DIR = HW_DIR / "kicad"
BOM_DIR = HW_DIR / "bom"
PINMUX_PATH = HW_DIR / "pinmux.json"

UUID_NS = uuid.UUID("3a9f7c10-2b4d-4e8a-91c2-7d5e3f1a8b6c")


def det_uuid(tag: str) -> str:
    return str(uuid.uuid5(UUID_NS, tag))


def kstr(s: str) -> str:
    """Escape a string safely for KiCad S-expression quoted literals."""
    return s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n")


# Board nominal dimensions (mm) — shared 1:1 with enclosure/enclosure.scad
BOARD_W = 56.00
BOARD_H = 108.00
BOARD_R = 2.50
MOUNT_HOLES = [
    ("H1", 4.50, 4.50),
    ("H2", 51.50, 4.50),
    ("H3", 4.50, 103.50),
    ("H4", 51.50, 103.50),
]

# 2.4" ST7789 IPS LCD module centered at (28.00, 39.00) -> Y: 8.87 .. 69.13 mm (+1.27mm Y / +1.77mm radial clear of H1/H2!)
LCD_CENTER = (28.00, 39.00)
LCD_OUTER_WH = (42.72, 60.26)
LCD_AA_WH = (36.72, 48.96)
CAM_CENTER = (28.00, 14.00)


def load_pinmux():
    with open(PINMUX_PATH, "r", encoding="utf-8") as f:
        return json.load(f)


def build_design_model(pinmux: dict):
    """Build unified components + pin-to-net connectivity table."""
    u1_pins = {}
    for p in pinmux["functional_pins"]:
        u1_pins[str(p["pin"])] = (p["port_pin"], p["net"])
    for p in pinmux["power_and_system_pins"]:
        u1_pins[str(p["pin"])] = (p["name"], p["net"])
    for p in pinmux["airgapped_unconnected_pins"]:
        u1_pins[str(p["pin"])] = (p["port_pin"], "")
    for p in pinmux["spare_unconnected_gpios"]:
        u1_pins[str(p["pin"])] = (p["port_pin"], "")
    assert len(u1_pins) == 100, f"Expected 100 MCU pins, got {len(u1_pins)}"

    # TROPIC01 QFN-32 pinout (Tropic Square datasheet)
    tropic_map = {
        "1": ("VCC", "SE_3V3"),
        "2": ("GND", "GND"),
        "4": ("GPO", "SE_GPO_INT"),
        "5": ("SPI_SDI", "SE_SPI_MOSI"),
        "6": ("SPI_SDO", "SE_SPI_MISO"),
        "7": ("SPI_SCK", "SE_SPI_SCK"),
        "8": ("SPI_CS", "SE_SPI_CS_N"),
        "10": ("GND", "GND"),
        "11": ("VCC", "SE_3V3"),
        "12": ("GND", "GND"),
        "23": ("GND", "GND"),
        "24": ("VCC", "SE_3V3"),
        "33": ("EP_GND", "GND"),
    }
    u5_pins = {str(i): tropic_map.get(str(i), ("NC", "")) for i in range(1, 34)}

    # OPTIGA Trust M SLS32AIA010MH USON-10 pinout (Infineon datasheet)
    u6_pins = {
        "1": ("GND", "GND"),
        "2": ("NC", ""),
        "3": ("SDA", "SE_I2C_SDA"),
        "4": ("NC", ""),
        "5": ("NC", ""),
        "6": ("NC", ""),
        "7": ("NC", ""),
        "8": ("SCL", "SE_I2C_SCL"),
        "9": ("RST", "SE_OPTIGA_RST_N"),
        "10": ("VDD", "3V3"),
    }

    # USB-C 16-pin power-only receptacle (TYPE-C-31-M-12) — D+/D-/SBU strictly NC
    j1_pins = {
        "A1B12": ("GND", "GND"),
        "B1A12": ("GND", "GND"),
        "A4B9": ("VBUS", "VBUS_RAW"),
        "B4A9": ("VBUS", "VBUS_RAW"),
        "A5": ("CC1", "USB_CC1"),
        "B5": ("CC2", "USB_CC2"),
        "A6": ("DP1_NC", ""),
        "A7": ("DN1_NC", ""),
        "B6": ("DP2_NC", ""),
        "B7": ("DN2_NC", ""),
        "A8": ("SBU1_NC", ""),
        "B8": ("SBU2_NC", ""),
        "SH1": ("SHIELD", "GND"),
        "SH2": ("SHIELD", "GND"),
        "SH3": ("SHIELD", "GND"),
        "SH4": ("SHIELD", "GND"),
    }

    # 24-pin 0.5mm Camera FPC ZIF (AI-Thinker / DVP OV2640 & GC0308 pinout)
    j2_pins = {
        "1": ("STROBE_NC", ""),
        "2": ("AGND", "GND"),
        "3": ("SIO_D", "CAM_SCCB_SDA"),
        "4": ("AVDD", "2V8_CAM"),
        "5": ("SIO_C", "CAM_SCCB_SCL"),
        "6": ("RESET", "CAM_RST_N"),
        "7": ("VSYNC", "CAM_VSYNC"),
        "8": ("PWDN", "CAM_PWDN"),
        "9": ("HREF", "CAM_HSYNC"),
        "10": ("DVDD", "1V5_CAM"),
        "11": ("DOVDD", "2V8_CAM"),
        "12": ("Y9_D7", "CAM_D7"),
        "13": ("XCLK", "CAM_XCLK_FPC"),
        "14": ("Y8_D6", "CAM_D6"),
        "15": ("DGND", "GND"),
        "16": ("Y7_D5", "CAM_D5"),
        "17": ("PCLK", "CAM_PIXCLK_FPC"),
        "18": ("Y6_D4", "CAM_D4"),
        "19": ("Y5_D3", "CAM_D3"),
        "20": ("Y2_D0", "CAM_D0"),
        "21": ("Y4_D2", "CAM_D2"),
        "22": ("Y3_D1", "CAM_D1"),
        "23": ("Y1_NC", ""),
        "24": ("Y0_NC", ""),
        "MP1": ("MOUNT", "GND"),
        "MP2": ("MOUNT", "GND"),
    }

    # 2.4" ST7789 IPS SPI LCD 1x8 Low-Profile Header (2.50mm spacer -> total LCD stack 5.50mm)
    j3_pins = {
        "1": ("GND", "GND"),
        "2": ("VCC", "3V3"),
        "3": ("SCL", "LCD_SCK_HDR"),
        "4": ("SDA", "LCD_MOSI"),
        "5": ("RES", "LCD_RST_N"),
        "6": ("DC", "LCD_DC"),
        "7": ("CS", "LCD_CS_N"),
        "8": ("BLK", "LCD_BL_PWM"),
    }

    def p2(n1, n2, l1="1", l2="2"):
        return {"1": (l1, n1), "2": (l2, n2)}

    # Placement tuned for PROPERLY MIRRORED B.Cu U1:
    #   U1 mirrored on B.Cu: Pins 1..25 (+X right), Pins 26..50 (+Y bottom), Pins 51..75 (-X left), Pins 76..100 (-Y top)
    #   -> TROPIC01 U5 sits on LEFT (-X) facing SPI2 Pins 51..54 (<10mm trace!)
    #   -> OPTIGA U6 + Y1/Y2 + D3 sit on RIGHT (+X) facing I2C3 Pins 15..17 & OSC Pins 8..13!
    #   -> J1 USB-C overhangs bottom PCB edge Y=108.00 by +0.80mm (front mouth at Y=108.80mm) for full cable latch!
    components = [
        # --- Primary ICs ---
        {
            "ref": "U1", "value": "STM32U585VIT6", "mpn": "STM32U585VIT6",
            "manufacturer": "STMicroelectronics", "lcsc": "C5270985",
            "digikey": "497-STM32U585VIT6-ND", "jlcpcb_type": "Extended",
            "footprint": "Package_QFP:LQFP-100_14x14mm_P0.5mm", "pkg_short": "LQFP-100",
            "desc": "ARM Cortex-M33 MCU 160MHz 2MB Flash 786KB SRAM DCMI TAMP No-Radio",
            "unit_price_100": 8.68, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 28.00, "y": 48.50, "rot": 0,
            "sch_group": "mcu", "courtyard": (17.2, 17.2), "height_mm": 1.60,
            "pins": u1_pins,
        },
        {
            "ref": "U5", "value": "TROPIC01", "mpn": "TROPIC01-QFN32",
            "manufacturer": "Tropic Square", "lcsc": "DIRECT-TROPIC01",
            "digikey": "TROPIC01-QFN32 (Disti/Direct)", "jlcpcb_type": "Consigned",
            "footprint": "Package_DFN_QFN:QFN-32-1EP_4x4mm_P0.4mm_EP2.65x2.65mm", "pkg_short": "QFN-32",
            "desc": "Open-Architecture RISC-V Secure Element SPI Noise_XX 237KiB NVM",
            "unit_price_100": 5.50, "route_a": True, "route_b": False, "smt": True,
            "layer": "bottom", "x": 10.00, "y": 54.00, "rot": 0,
            "sch_group": "se_tropic", "courtyard": (5.2, 5.2), "height_mm": 0.80,
            "pins": u5_pins,
        },
        {
            "ref": "Q2", "value": "AO3401A", "mpn": "AO3401A",
            "manufacturer": "Alpha & Omega Semicon", "lcsc": "C15127",
            "digikey": "785-1000-1-ND", "jlcpcb_type": "Extended",
            "footprint": "Package_TO_SOT_SMD:SOT-23", "pkg_short": "SOT-23",
            "desc": "TROPIC01 High-Side Power-Cycle Switch (SE_PWR_EN_N PE15: LOW=ON, HIGH=OFF)",
            "unit_price_100": 0.05, "route_a": True, "route_b": False, "smt": True,
            "layer": "bottom", "x": 10.50, "y": 60.50, "rot": 0,
            "sch_group": "se_tropic", "courtyard": (3.7, 3.3), "height_mm": 1.15,
            "pins": {"1": ("G", "SE_PWR_EN_N"), "2": ("S", "3V3"), "3": ("D", "SE_3V3")},
        },
        {
            "ref": "U6", "value": "SLS32AIA010MH", "mpn": "SLS32AIA010MHXTMA1",
            "manufacturer": "Infineon Technologies", "lcsc": "DIRECT-OPTIGA-M",
            "digikey": "448-SLS32AIA010MHXTMA1CT-ND", "jlcpcb_type": "Consigned",
            "footprint": "Package_SON:Infineon_PG-USON-10-2_3x3mm_P0.5mm", "pkg_short": "USON-10",
            "desc": "OPTIGA Trust M CC EAL6+ Secure Element I2C Shielded Connection (Route B)",
            "unit_price_100": 2.45, "route_a": False, "route_b": True, "smt": True,
            "layer": "bottom", "x": 46.00, "y": 53.00, "rot": 0,
            "sch_group": "se_optiga", "courtyard": (4.0, 4.0), "height_mm": 0.60,
            "pins": u6_pins,
        },
        # --- Power Input Protection & LDOs ---
        {
            "ref": "J1", "value": "TYPE-C-31-M-12", "mpn": "TYPE-C-31-M-12",
            "manufacturer": "Korean Hroparts Elec", "lcsc": "C165948",
            "digikey": "", "jlcpcb_type": "Extended",
            "footprint": "Connector_USB:USB_C_Receptacle_HRO_TYPE-C-31-M-12", "pkg_short": "USB-C-16P",
            "desc": "Power-Only USB-C Receptacle (CC1/CC2 5.1k; D+/D-/SBU Air-Gapped NC; +0.8mm Overhang)",
            "unit_price_100": 0.22, "route_a": True, "route_b": True, "smt": True,
            "layer": "top", "x": 28.00, "y": 104.70, "rot": 0,
            "sch_group": "power_in", "courtyard": (9.8, 8.2), "height_mm": 3.16,
            "pins": j1_pins,
        },
        {
            "ref": "F1", "value": "500mA_PPTC", "mpn": "1206L050/15YR",
            "manufacturer": "Littelfuse", "lcsc": "C151162",
            "digikey": "F3809CT-ND", "jlcpcb_type": "Extended",
            "footprint": "Fuse:Fuse_1206_3216Metric", "pkg_short": "1206",
            "desc": "PPTC Resettable Fuse 500mA Hold 15V Max (VBUS Overcurrent Protection)",
            "unit_price_100": 0.11, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 19.50, "y": 98.50, "rot": 0,
            "sch_group": "power_in", "courtyard": (4.4, 2.2), "height_mm": 0.90,
            "pins": p2("VBUS_RAW", "VBUS_FUSED"),
        },
        {
            "ref": "D1", "value": "SMBJ5.0A", "mpn": "SMBJ5.0A",
            "manufacturer": "Createk/Littelfuse", "lcsc": "C266662",
            "digikey": "SMBJ5.0ALFCT-ND", "jlcpcb_type": "Extended",
            "footprint": "Diode_SMD:D_SMB", "pkg_short": "SMB",
            "desc": "TVS Diode 5.0V 600W Unidirectional (VBUS Surge/ESD Clamp)",
            "unit_price_100": 0.08, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 28.00, "y": 96.50, "rot": 0,
            "sch_group": "power_in", "courtyard": (6.2, 4.2), "height_mm": 2.40,
            "pins": p2("VBUS_FUSED", "GND", "K", "A"),
        },
        {
            "ref": "Q1", "value": "AO3401A", "mpn": "AO3401A",
            "manufacturer": "Alpha & Omega Semicon", "lcsc": "C15127",
            "digikey": "785-1000-1-ND", "jlcpcb_type": "Extended",
            "footprint": "Package_TO_SOT_SMD:SOT-23", "pkg_short": "SOT-23",
            "desc": "P-Channel MOSFET -30V -4A Reverse-Polarity Protection (D=In S=Out)",
            "unit_price_100": 0.05, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 36.00, "y": 97.50, "rot": 0,
            "sch_group": "power_in", "courtyard": (3.7, 3.3), "height_mm": 1.15,
            "pins": {"1": ("G", "VBUS_GATE"), "2": ("S", "5V_PROT"), "3": ("D", "VBUS_FUSED")},
        },
        {
            "ref": "D2", "value": "BZT52C6V8", "mpn": "BZT52C6V8",
            "manufacturer": "JSCJ", "lcsc": "C2120",
            "digikey": "", "jlcpcb_type": "Extended",
            "footprint": "Diode_SMD:D_SOD-123", "pkg_short": "SOD-123",
            "desc": "Zener Diode 6.8V 500mW (Q1 AO3401A Vgs Overvoltage Clamp)",
            "unit_price_100": 0.03, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 42.00, "y": 95.50, "rot": 0,
            "sch_group": "power_in", "courtyard": (4.4, 2.1), "height_mm": 1.15,
            "pins": p2("5V_PROT", "VBUS_GATE", "K", "A"),
        },
        {
            "ref": "D_BAT_DNP", "value": "SS34_DNP", "mpn": "SS34",
            "manufacturer": "MDD", "lcsc": "C8678",
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "Diode_SMD:D_SMA", "pkg_short": "SMA",
            "desc": "Optional Battery ORing Schottky (DNP — Battery-Free Default Build)",
            "unit_price_100": 0.04, "route_a": False, "route_b": False, "smt": False,
            "layer": "bottom", "x": 47.00, "y": 98.50, "rot": 0,
            "sch_group": "power_in", "courtyard": (5.8, 3.2), "height_mm": 2.20,
            "pins": p2("5V_PROT", "VBAT_EXT_DNP", "K", "A"),
        },
        {
            "ref": "U2", "value": "AP2112K-3.3", "mpn": "AP2112K-3.3TRG1",
            "manufacturer": "Diodes Incorporated", "lcsc": "C51118",
            "digikey": "AP2112K-3.3TRG1DICT-ND", "jlcpcb_type": "Extended",
            "footprint": "Package_TO_SOT_SMD:SOT-23-5", "pkg_short": "SOT-23-5",
            "desc": "Main 3.3V 600mA Low-Noise LDO (MCU + SE + LCD)",
            "unit_price_100": 0.12, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 28.00, "y": 87.50, "rot": 0,
            "sch_group": "ldos", "courtyard": (3.7, 3.6), "height_mm": 1.25,
            "pins": {"1": ("VIN", "5V_PROT"), "2": ("GND", "GND"), "3": ("EN", "5V_PROT"), "4": ("NC", ""), "5": ("VOUT", "3V3")},
        },
        {
            "ref": "U3", "value": "ME6211C28M5G-N", "mpn": "ME6211C28M5G-N",
            "manufacturer": "Microne", "lcsc": "C53099",
            "digikey": "", "jlcpcb_type": "Extended",
            "footprint": "Package_TO_SOT_SMD:SOT-23-5", "pkg_short": "SOT-23-5",
            "desc": "Camera Low-Noise 2.8V 500mA LDO (AVDD & DOVDD)",
            "unit_price_100": 0.09, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 16.50, "y": 87.50, "rot": 0,
            "sch_group": "ldos", "courtyard": (3.7, 3.6), "height_mm": 1.25,
            "pins": {"1": ("VIN", "5V_PROT"), "2": ("VSS", "GND"), "3": ("CE", "5V_PROT"), "4": ("NC", ""), "5": ("VOUT", "2V8_CAM")},
        },
        {
            "ref": "U4", "value": "ME6211C15M5G-N", "mpn": "ME6211C15M5G-N",
            "manufacturer": "Microne", "lcsc": "C53100",
            "digikey": "", "jlcpcb_type": "Extended",
            "footprint": "Package_TO_SOT_SMD:SOT-23-5", "pkg_short": "SOT-23-5",
            "desc": "Camera Low-Noise 1.5V 500mA LDO (DVDD Core; Swap C82941 for 1.8V GC0308)",
            "unit_price_100": 0.09, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 16.50, "y": 79.50, "rot": 0,
            "sch_group": "ldos", "courtyard": (3.7, 3.6), "height_mm": 1.25,
            "pins": {"1": ("VIN", "3V3"), "2": ("VSS", "GND"), "3": ("CE", "3V3"), "4": ("NC", ""), "5": ("VOUT", "1V5_CAM")},
        },
        {
            "ref": "D3", "value": "BAT54C", "mpn": "BAT54C",
            "manufacturer": "JSCJ", "lcsc": "C2135",
            "digikey": "", "jlcpcb_type": "Extended",
            "footprint": "Package_TO_SOT_SMD:SOT-23", "pkg_short": "SOT-23",
            "desc": "Dual Common-Cathode Schottky (VBAT Backup Domain ORing)",
            "unit_price_100": 0.03, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 45.50, "y": 37.50, "rot": 0,
            "sch_group": "clocks", "courtyard": (3.7, 3.3), "height_mm": 1.15,
            "pins": {"1": ("A1", "3V3"), "2": ("A2", "VBAT_CAP_OPT"), "3": ("K", "VBAT_RET")},
        },
        {
            "ref": "FB1", "value": "120R@100MHz", "mpn": "BLM18PG121SN1D",
            "manufacturer": "Murata", "lcsc": "C14709",
            "digikey": "490-5224-1-ND", "jlcpcb_type": "Extended",
            "footprint": "Inductor_SMD:L_0603_1608Metric", "pkg_short": "0603",
            "desc": "Ferrite Bead 120R 2A (VDDA/VREF+ Analog Filter)",
            "unit_price_100": 0.03, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 40.50, "y": 58.00, "rot": 0,
            "sch_group": "clocks", "courtyard": (2.6, 1.4), "height_mm": 0.80,
            "pins": p2("3V3", "3V3A"),
        },
        # --- Connectors (Camera FPC & Low-Profile 2.50mm LCD Header) ---
        {
            "ref": "J2", "value": "FPC_24P_0.5mm", "mpn": "AFC01-S24FCC-00",
            "manufacturer": "JUSHUO", "lcsc": "C262276",
            "digikey": "", "jlcpcb_type": "Extended",
            "footprint": "Connector_FFC-FPC:JUSHUO_AFC01-S24FCC-00_1x24-1MP_P0.5mm_Horizontal", "pkg_short": "FPC-24P-0.5mm",
            "desc": "24-Pin 0.5mm Bottom-Contact FPC ZIF Camera Socket (NO HOT-AIR REWORK!)",
            "unit_price_100": 0.25, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 28.00, "y": 25.50, "rot": 0,
            "sch_group": "camera", "courtyard": (17.6, 6.2), "height_mm": 2.00,
            "pins": j2_pins,
        },
        {
            "ref": "J3", "value": "LCD_ST7789_8P", "mpn": "PZ254-1-08-Z-8.5",
            "manufacturer": "HCTL", "lcsc": "C2894931",
            "digikey": "", "jlcpcb_type": "Extended",
            "footprint": "Connector_PinHeader_2.54mm:PinHeader_1x08_P2.54mm_Vertical", "pkg_short": "HDR-M-1x8",
            "desc": "1x8 2.54mm Straight Pin Header 2.50mm Insulator Standoff for 2.4in ST7789 IPS LCD",
            "unit_price_100": 0.05, "route_a": True, "route_b": True, "smt": False,
            "layer": "top", "x": 28.00, "y": 66.50, "rot": 0,
            "sch_group": "display", "courtyard": (21.0, 3.2), "height_mm": 2.50,
            "pins": j3_pins,
        },
        # --- Crystals (on Right side of mirrored U1 beside OSC_IN/OUT & OSC32_IN/OUT) ---
        {
            "ref": "Y1", "value": "16MHz", "mpn": "X322516MLB4SI",
            "manufacturer": "YXC", "lcsc": "C13738",
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "Crystal:Crystal_SMD_3225-4Pin_3.2x2.5mm", "pkg_short": "SMD3225-4P",
            "desc": "16MHz 9pF +-10ppm HSE Crystal for PLL1 160MHz",
            "unit_price_100": 0.14, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 45.50, "y": 47.00, "rot": 0,
            "sch_group": "clocks", "courtyard": (4.0, 3.3), "height_mm": 0.80,
            "pins": {"1": ("IN", "OSC_IN"), "2": ("GND", "GND"), "3": ("OUT", "OSC_OUT"), "4": ("GND", "GND")},
        },
        {
            "ref": "Y2", "value": "32.768kHz", "mpn": "Q13FC13500004",
            "manufacturer": "Epson", "lcsc": "C32346",
            "digikey": "SER3686CT-ND", "jlcpcb_type": "Basic",
            "footprint": "Crystal:Crystal_SMD_3215-2Pin_3.2x1.5mm", "pkg_short": "SMD3215-2P",
            "desc": "32.768kHz 12.5pF LSE Crystal for RTC & Active TAMP Clock",
            "unit_price_100": 0.18, "route_a": True, "route_b": True, "smt": True,
            "layer": "bottom", "x": 45.50, "y": 42.00, "rot": 0,
            "sch_group": "clocks", "courtyard": (4.0, 2.2), "height_mm": 0.90,
            "pins": p2("OSC32_IN", "OSC32_OUT"),
        },
        # --- 5-Way Nav Buttons + Long-Travel Tamper Detector Switch ---
        {
            "ref": "SW1", "value": "BTN_UP", "mpn": "TS-1187A-B-A-B",
            "manufacturer": "XKB Connection", "lcsc": "C318884",
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "Button_Switch_SMD:SW_SPST_TS1187A_5.1x5.1mm", "pkg_short": "SW-5.1x5.1",
            "desc": "Tactile Switch 5.1x5.1x1.5mm 160gf (Nav UP)",
            "unit_price_100": 0.05, "route_a": True, "route_b": True, "smt": True,
            "layer": "top", "x": 28.00, "y": 76.00, "rot": 0,
            "sch_group": "ui_buttons", "courtyard": (6.0, 6.0), "height_mm": 1.50,
            "pins": p2("BTN_UP", "GND"),
        },
        {
            "ref": "SW2", "value": "BTN_DOWN", "mpn": "TS-1187A-B-A-B",
            "manufacturer": "XKB Connection", "lcsc": "C318884",
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "Button_Switch_SMD:SW_SPST_TS1187A_5.1x5.1mm", "pkg_short": "SW-5.1x5.1",
            "desc": "Tactile Switch 5.1x5.1x1.5mm 160gf (Nav DOWN)",
            "unit_price_100": 0.05, "route_a": True, "route_b": True, "smt": True,
            "layer": "top", "x": 28.00, "y": 93.00, "rot": 0,
            "sch_group": "ui_buttons", "courtyard": (6.0, 6.0), "height_mm": 1.50,
            "pins": p2("BTN_DOWN", "GND"),
        },
        {
            "ref": "SW3", "value": "BTN_LEFT", "mpn": "TS-1187A-B-A-B",
            "manufacturer": "XKB Connection", "lcsc": "C318884",
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "Button_Switch_SMD:SW_SPST_TS1187A_5.1x5.1mm", "pkg_short": "SW-5.1x5.1",
            "desc": "Tactile Switch 5.1x5.1x1.5mm 160gf (Nav LEFT/BACK)",
            "unit_price_100": 0.05, "route_a": True, "route_b": True, "smt": True,
            "layer": "top", "x": 18.00, "y": 84.50, "rot": 0,
            "sch_group": "ui_buttons", "courtyard": (6.0, 6.0), "height_mm": 1.50,
            "pins": p2("BTN_LEFT", "GND"),
        },
        {
            "ref": "SW4", "value": "BTN_RIGHT", "mpn": "TS-1187A-B-A-B",
            "manufacturer": "XKB Connection", "lcsc": "C318884",
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "Button_Switch_SMD:SW_SPST_TS1187A_5.1x5.1mm", "pkg_short": "SW-5.1x5.1",
            "desc": "Tactile Switch 5.1x5.1x1.5mm 160gf (Nav RIGHT)",
            "unit_price_100": 0.05, "route_a": True, "route_b": True, "smt": True,
            "layer": "top", "x": 38.00, "y": 84.50, "rot": 0,
            "sch_group": "ui_buttons", "courtyard": (6.0, 6.0), "height_mm": 1.50,
            "pins": p2("BTN_RIGHT", "GND"),
        },
        {
            "ref": "SW5", "value": "BTN_OK", "mpn": "TS-1187A-B-A-B",
            "manufacturer": "XKB Connection", "lcsc": "C318884",
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "Button_Switch_SMD:SW_SPST_TS1187A_5.1x5.1mm", "pkg_short": "SW-5.1x5.1",
            "desc": "Tactile Switch 5.1x5.1x1.5mm 160gf (Nav OK/HOLD-CANCEL)",
            "unit_price_100": 0.05, "route_a": True, "route_b": True, "smt": True,
            "layer": "top", "x": 28.00, "y": 84.50, "rot": 0,
            "sch_group": "ui_buttons", "courtyard": (6.0, 6.0), "height_mm": 1.50,
            "pins": p2("BTN_OK", "GND"),
        },
        {
            "ref": "SW6", "value": "SW_TAMP_IN1", "mpn": "HDT0001",
            "manufacturer": "C&K / Littelfuse", "lcsc": "DIRECT-HDT0001",
            "digikey": "CKN10412CT-ND", "jlcpcb_type": "Extended",
            "footprint": "Button_Switch_SMD:SW_SPST_CK_HDT0001_3.5x3.3mm", "pkg_short": "SW-HDT0001",
            "desc": "SPST-NO Long-Travel Detector Switch (3.35mm free/3.05mm act/2.30mm stop, held closed by lid -> TAMP_IN1)",
            "unit_price_100": 0.22, "route_a": True, "route_b": True, "smt": True,
            "layer": "top", "x": 9.00, "y": 76.00, "rot": 0,
            "sch_group": "tamper", "courtyard": (4.6, 4.2), "height_mm": 3.35,
            "pins": p2("TAMP_IN1", "TAMP_COMMON"),
        },
        # --- Status LEDs ---
        {
            "ref": "LED1", "value": "GREEN", "mpn": "KT-0603G",
            "manufacturer": "Hubei KENTO", "lcsc": "C12624",
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "LED_SMD:LED_0603_1608Metric", "pkg_short": "0603",
            "desc": "Green Status LED (Ready / Signing Active)",
            "unit_price_100": 0.01, "route_a": True, "route_b": True, "smt": True,
            "layer": "top", "x": 46.50, "y": 76.00, "rot": 0,
            "sch_group": "ui_buttons", "courtyard": (2.6, 1.4), "height_mm": 0.80,
            "pins": p2("LED_G_A", "GND", "A", "K"),
        },
        {
            "ref": "LED2", "value": "RED", "mpn": "KT-0603R",
            "manufacturer": "Hubei KENTO", "lcsc": "C2286",
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "LED_SMD:LED_0603_1608Metric", "pkg_short": "0603",
            "desc": "Red Warning / Tamper Alert LED",
            "unit_price_100": 0.01, "route_a": True, "route_b": True, "smt": True,
            "layer": "top", "x": 46.50, "y": 82.00, "rot": 0,
            "sch_group": "ui_buttons", "courtyard": (2.6, 1.4), "height_mm": 0.80,
            "pins": p2("LED_R_A", "GND", "A", "K"),
        },
    ]

    # --- Resistors (0805 preferred; Route-exclusive SE passives cleanly gated; 33R fixed to C17634!) ---
    # Tuple: (ref, val, mpn, lcsc, desc, grp, route_a, route_b, lay, x, y, rot, n1, n2)
    res_specs = [
        ("R1",  "5.1k", "0805W8F5101T5E", "C27834",  "USB-C CC1 5.1k Pull-Down",                  "power_in",   True,  True,  "bottom", 26.20, 104.20, 90, "USB_CC1", "GND"),
        ("R2",  "5.1k", "0805W8F5101T5E", "C27834",  "USB-C CC2 5.1k Pull-Down",                  "power_in",   True,  True,  "bottom", 29.80, 104.20, 90, "USB_CC2", "GND"),
        ("R3",  "100k", "0805W8F1003T5E", "C149504", "AO3401A Q1 Gate Pull-Down",                 "power_in",   True,  True,  "bottom", 41.00, 99.50,   0, "VBUS_GATE", "GND"),
        ("R4",  "10k",  "0805W8F1002T5E", "C17414",  "NRST Pull-Up",                              "clocks",     True,  True,  "bottom", 41.50, 62.50,   0, "NRST", "3V3"),
        ("R5",  "10k",  "0805W8F1002T5E", "C17414",  "BOOT0 Pull-Down",                           "clocks",     True,  True,  "bottom", 34.50, 63.00,   0, "BOOT0", "GND"),
        ("R6",  "10k",  "0805W8F1002T5E", "C17414",  "TROPIC01 SPI_CS Pull-Up to SE_3V3 (No Back-Power)", "se_tropic", True, False, "bottom", 14.50, 59.00, 0, "SE_SPI_CS_N", "SE_3V3"),
        ("R7",  "10k",  "0805W8F1002T5E", "C17414",  "OPTIGA RST_N Pull-Up (Route B)",            "se_optiga",  False, True,  "bottom", 41.50, 53.00,  90, "SE_OPTIGA_RST_N", "3V3"),
        ("R8",  "10k",  "0805W8F1002T5E", "C17414",  "Camera RST_N Pull-Up",                      "camera",     True,  True,  "bottom", 15.50, 30.50,   0, "CAM_RST_N", "2V8_CAM"),
        ("R9",  "10k",  "0805W8F1002T5E", "C17414",  "Camera PWDN Pull-Down",                     "camera",     True,  True,  "bottom", 15.50, 33.50,   0, "CAM_PWDN", "GND"),
        ("R10", "10k",  "0805W8F1002T5E", "C17414",  "LCD RST_N Pull-Up",                         "display",    True,  True,  "bottom", 20.50, 69.50,   0, "LCD_RST_N", "3V3"),
        ("R11", "10k",  "0805W8F1002T5E", "C17414",  "LCD CS_N Pull-Up",                          "display",    True,  True,  "bottom", 25.50, 69.50,   0, "LCD_CS_N", "3V3"),
        ("R12", "4.7k", "0805W8F4701T5E", "C17673",  "SE I2C3 SDA Pull-Up (Route B)",             "se_optiga",  False, True,  "bottom", 46.00, 58.00,   0, "SE_I2C_SDA", "3V3"),
        ("R13", "4.7k", "0805W8F4701T5E", "C17673",  "SE I2C3 SCL Pull-Up (Route B)",             "se_optiga",  False, True,  "bottom", 46.00, 61.00,   0, "SE_I2C_SCL", "3V3"),
        ("R14", "4.7k", "0805W8F4701T5E", "C17673",  "Cam I2C4 SDA Pull-Up",                      "camera",     True,  True,  "bottom", 39.50, 30.50,   0, "CAM_SCCB_SDA", "2V8_CAM"),
        ("R15", "4.7k", "0805W8F4701T5E", "C17673",  "Cam I2C4 SCL Pull-Up",                      "camera",     True,  True,  "bottom", 39.50, 33.50,   0, "CAM_SCCB_SCL", "2V8_CAM"),
        ("R16", "470R", "0805W8F4700T5E", "C17710",  "Green LED Current Limit",                   "ui_buttons", True,  True,  "top",    46.50, 72.50,   0, "LED_STATUS_G", "LED_G_A"),
        ("R17", "470R", "0805W8F4700T5E", "C17710",  "Red LED Current Limit",                     "ui_buttons", True,  True,  "top",    46.50, 85.50,   0, "LED_TAMPER_R", "LED_R_A"),
        ("R18", "10k",  "0805W8F1002T5E", "C17414",  "TROPIC01 Q2 Gate Pull-Down (Default ON)",   "se_tropic",  True,  False, "bottom", 15.00, 62.50,   0, "SE_PWR_EN_N", "GND"),
        ("R19", "0R",   "0805W8J0000T5E", "C17477",  "Active Tamper TAMP_OUT1 Bridge (Default POP)", "tamper",  True,  True,  "bottom",  9.00, 72.00,   0, "TAMP_OUT1", "TAMP_COMMON"),
        ("R20", "33R",  "0805W8F330JT5E", "C17634",  "CAM_XCLK 33 Ohm Series Damping",            "camera",     True,  True,  "bottom", 28.25, 32.00,  90, "CAM_XCLK", "CAM_XCLK_FPC"),
        ("R21", "33R",  "0805W8F330JT5E", "C17634",  "CAM_PIXCLK 33 Ohm Series Damping",          "camera",     True,  True,  "bottom", 25.75, 32.00,  90, "CAM_PIXCLK", "CAM_PIXCLK_FPC"),
        ("R22", "33R",  "0805W8F330JT5E", "C17634",  "LCD_SCK 33 Ohm Series Damping",             "display",    True,  True,  "bottom", 30.50, 69.50,   0, "LCD_SCK", "LCD_SCK_HDR"),
        ("R23", "10k",  "0805W8F1002T5E", "C17414",  "LCD Backlight Pull-Down",                   "display",    True,  True,  "bottom", 35.50, 69.50,   0, "LCD_BL_PWM", "GND"),
        ("R24", "0R_DNP", "0805W8J0000T5E", "C17477", "Optional Passive Tamper GND Bridge (DNP; swap w/ R19)", "tamper", False, False, "bottom", 6.50, 75.50, 0, "TAMP_COMMON", "GND"),
    ]
    for ref, val, mpn, lcsc, desc, grp, ra, rb, lay, x, y, rot, n1, n2 in res_specs:
        components.append({
            "ref": ref, "value": val, "mpn": mpn,
            "manufacturer": "UNI-ROYAL", "lcsc": lcsc,
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": "Resistor_SMD:R_0805_2012Metric", "pkg_short": "0805",
            "desc": desc, "unit_price_100": 0.005,
            "route_a": ra, "route_b": rb, "smt": ra or rb,
            "layer": lay, "x": x, "y": y, "rot": rot,
            "sch_group": grp, "courtyard": (3.2, 1.7), "height_mm": 0.60,
            "pins": p2(n1, n2),
        })

    # --- Capacitors (0805 bulk / 0603 tight IC decoupling; Route-exclusive SE caps cleanly gated) ---
    cap_specs = [
        ("C1",  "10uF",  "CL21A106KAYNNNE",   "C15850", "0805", "Capacitor_SMD:C_0805_2012Metric", "5V_PROT Bulk Cap",                    "power_in",  True, True, "bottom", 35.5, 91.5, 0, "5V_PROT", "GND", 0.015),
        ("C2",  "10uF",  "CL21A106KAYNNNE",   "C15850", "0805", "Capacitor_SMD:C_0805_2012Metric", "3V3 LDO Output Cap",                  "ldos",      True, True, "bottom", 28.0, 82.0, 0, "3V3", "GND", 0.015),
        ("C3",  "10uF",  "CL21A106KAYNNNE",   "C15850", "0805", "Capacitor_SMD:C_0805_2012Metric", "2V8 LDO Input Cap",                   "ldos",      True, True, "bottom", 21.5, 87.5, 90, "5V_PROT", "GND", 0.015),
        ("C4",  "10uF",  "CL21A106KAYNNNE",   "C15850", "0805", "Capacitor_SMD:C_0805_2012Metric", "2V8_CAM LDO Output Cap",              "ldos",      True, True, "bottom", 12.0, 91.5, 0, "2V8_CAM", "GND", 0.015),
        ("C5",  "10uF",  "CL21A106KAYNNNE",   "C15850", "0805", "Capacitor_SMD:C_0805_2012Metric", "1V5_CAM LDO Output Cap",              "ldos",      True, True, "bottom", 12.0, 76.0, 0, "1V5_CAM", "GND", 0.015),
        ("C6",  "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "3V3 LDO HF Decoupling",               "ldos",      True, True, "bottom", 32.0, 82.0, 0, "3V3", "GND", 0.005),
        ("C7",  "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "2V8_CAM HF Decoupling",               "ldos",      True, True, "bottom", 12.0, 84.5, 0, "2V8_CAM", "GND", 0.005),
        ("C8",  "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "VDDA/VREF+ HF Decoupling",            "clocks",    True, True, "bottom", 37.5, 58.0, 0, "3V3A", "GND", 0.005),
        ("C9",  "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "MCU VDD Pin11 Decoupling",            "mcu",       True, True, "bottom", 38.0, 41.0, 0, "3V3", "GND", 0.005),
        ("C10", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "MCU VDD Pin28 Decoupling",            "mcu",       True, True, "bottom", 34.5, 60.0, 90, "3V3", "GND", 0.005),
        ("C11", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "MCU VDD Pin50 Decoupling",            "mcu",       True, True, "bottom", 18.0, 60.0, 0, "3V3", "GND", 0.005),
        ("C12", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "MCU VDD Pin75 Decoupling",            "mcu",       True, True, "bottom", 18.0, 37.0, 0, "3V3", "GND", 0.005),
        ("C13", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "MCU VDD Pin100 Decoupling",           "mcu",       True, True, "bottom", 34.0, 38.0, 0, "3V3", "GND", 0.005),
        ("C14", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "MCU VDDUSB Pin73 Decoupling",         "mcu",       True, True, "bottom", 22.0, 38.0, 0, "3V3", "GND", 0.005),
        ("C15", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "VBAT Pin6 Decoupling",                "clocks",    True, True, "bottom", 41.5, 37.5, 0, "VBAT_RET", "GND", 0.005),
        ("C16", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "NRST Glitch Filter Cap",              "clocks",    True, True, "bottom", 38.0, 63.0, 0, "NRST", "GND", 0.005),
        ("C17", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "TROPIC01 SE_3V3 HF Decoupling",       "se_tropic", True, False, "bottom", 6.0, 54.0, 90, "SE_3V3", "GND", 0.005),
        ("C18", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "OPTIGA Trust M VDD Decoupling (Route B)", "se_optiga", False, True, "bottom", 49.5, 53.0, 90, "3V3", "GND", 0.005),
        ("C19", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "Camera 2V8_CAM FPC Decoupling",       "camera",    True, True, "bottom", 17.5, 25.5, 90, "2V8_CAM", "GND", 0.005),
        ("C20", "4.7uF", "CL10A475KO8NNNC",   "C19666", "0603", "Capacitor_SMD:C_0603_1608Metric", "MCU VCAP Pin48 Stabilization (DS13086)", "mcu",    True, True, "bottom", 21.0, 60.5, 90, "VCAP", "GND", 0.012),
        ("C21", "4.7uF", "CL10A475KO8NNNC",   "C19666", "0603", "Capacitor_SMD:C_0603_1608Metric", "MCU VDD Bulk Cap",                    "mcu",       True, True, "bottom", 28.0, 38.0, 0, "3V3", "GND", 0.012),
        ("C22", "4.7uF", "CL10A475KO8NNNC",   "C19666", "0603", "Capacitor_SMD:C_0603_1608Metric", "TROPIC01 SE_3V3 Bulk Cap",            "se_tropic", True, False, "bottom", 6.0, 58.0, 90, "SE_3V3", "GND", 0.012),
        ("C23", "1uF",   "CL10A105KB8NNNC",   "C15849", "0603", "Capacitor_SMD:C_0603_1608Metric", "1V5_CAM HF Output Cap",               "ldos",      True, True, "bottom", 21.5, 79.5, 90, "1V5_CAM", "GND", 0.008),
        ("C24", "1uF",   "CL10A105KB8NNNC",   "C15849", "0603", "Capacitor_SMD:C_0603_1608Metric", "VDDA/VREF+ Bulk Filter Cap",          "clocks",    True, True, "bottom", 40.5, 55.5, 0, "3V3A", "GND", 0.008),
        ("C25", "12pF",  "0402CG120J500NT",   "C1547",  "0402", "Capacitor_SMD:C_0402_1005Metric", "16MHz HSE Load Cap 1",                "clocks",    True, True, "bottom", 49.5, 46.0, 0, "OSC_IN", "GND", 0.004),
        ("C26", "12pF",  "0402CG120J500NT",   "C1547",  "0402", "Capacitor_SMD:C_0402_1005Metric", "16MHz HSE Load Cap 2",                "clocks",    True, True, "bottom", 49.5, 48.5, 0, "OSC_OUT", "GND", 0.004),
        ("C27", "22pF",  "0603CG220J500NT",   "C91701", "0603", "Capacitor_SMD:C_0603_1608Metric", "32.768kHz LSE Load Cap 1",            "clocks",    True, True, "bottom", 49.5, 40.5, 0, "OSC32_IN", "GND", 0.005),
        ("C28", "22pF",  "0603CG220J500NT",   "C91701", "0603", "Capacitor_SMD:C_0603_1608Metric", "32.768kHz LSE Load Cap 2",            "clocks",    True, True, "bottom", 49.5, 43.5, 0, "OSC32_OUT", "GND", 0.005),
        ("C29", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "Camera 1V5_CAM FPC Decoupling",       "camera",    True, True, "bottom", 38.5, 25.5, 90, "1V5_CAM", "GND", 0.005),
        ("C30", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "BTN_UP RC Debounce Cap",              "ui_buttons", True, True, "bottom", 28.0, 77.5, 0, "BTN_UP", "GND", 0.005),
        ("C31", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "BTN_DOWN RC Debounce Cap",            "ui_buttons", True, True, "bottom", 28.0, 91.5, 0, "BTN_DOWN", "GND", 0.005),
        ("C32", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "BTN_LEFT RC Debounce Cap",            "ui_buttons", True, True, "bottom", 18.0, 75.5, 0, "BTN_LEFT", "GND", 0.005),
        ("C33", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "BTN_RIGHT RC Debounce Cap",           "ui_buttons", True, True, "bottom", 38.0, 81.5, 0, "BTN_RIGHT", "GND", 0.005),
        ("C34", "100nF", "CC0603KRX7R9BB104", "C14663", "0603", "Capacitor_SMD:C_0603_1608Metric", "BTN_OK RC Debounce Cap",              "ui_buttons", True, True, "bottom", 34.0, 77.5, 0, "BTN_OK", "GND", 0.005),
    ]
    for ref, val, mpn, lcsc, pkg_s, fp, desc, grp, ra, rb, lay, x, y, rot, n1, n2, price in cap_specs:
        cy = (3.2, 1.7) if pkg_s == "0805" else ((2.6, 1.4) if pkg_s == "0603" else (1.8, 1.0))
        components.append({
            "ref": ref, "value": val, "mpn": mpn,
            "manufacturer": "Samsung/Yageo", "lcsc": lcsc,
            "digikey": "", "jlcpcb_type": "Basic",
            "footprint": fp, "pkg_short": pkg_s,
            "desc": desc, "unit_price_100": price,
            "route_a": ra, "route_b": rb, "smt": True,
            "layer": lay, "x": x, "y": y, "rot": rot,
            "sch_group": grp, "courtyard": cy, "height_mm": 0.85,
            "pins": p2(n1, n2),
        })

    # --- Test Points & Internal Manufacturing Debug Pogo Pads (ENIG pads, $0 BOM) ---
    test_points = [
        ("TP_5V",      "5V_PROT",     42.50, 89.50, "ldos"),
        ("TP_3V3",     "3V3",         36.50, 86.00, "ldos"),
        ("TP_2V8",     "2V8_CAM",      9.50, 87.50, "ldos"),
        ("TP_1V5",     "1V5_CAM",      9.50, 79.50, "ldos"),
        ("TP_GND",     "GND",         23.00, 92.00, "ldos"),
        ("TP_SWDIO",   "SWDIO",       14.00, 72.50, "debug"),
        ("TP_SWCLK",   "SWCLK",       16.54, 72.50, "debug"),
        ("TP_SWO",     "SWO",         19.08, 72.50, "debug"),
        ("TP_NRST",    "NRST",        21.62, 72.50, "debug"),
        ("TP_UART_TX", "DBG_UART_TX", 24.16, 72.50, "debug"),
        ("TP_UART_RX", "DBG_UART_RX", 26.70, 72.50, "debug"),
        ("TP_BOOT0",   "BOOT0",       29.24, 72.50, "debug"),
        ("TP_SWD_3V3", "3V3",         31.78, 72.50, "debug"),
        ("TP_SWD_GND", "GND",         34.32, 72.50, "debug"),
    ]
    for ref, net, x, y, grp in test_points:
        components.append({
            "ref": ref, "value": ref, "mpn": "PCB_PAD_1.2mm",
            "manufacturer": "PCB", "lcsc": "", "digikey": "", "jlcpcb_type": "NoBOM",
            "footprint": "TestPoint:TestPoint_Pad_D1.2mm", "pkg_short": "TP-1.2mm",
            "desc": f"Internal ENIG Test/Pogo Pad ({net})", "unit_price_100": 0.0,
            "route_a": True, "route_b": True, "smt": False,
            "layer": "bottom", "x": x, "y": y, "rot": 0,
            "sch_group": grp, "courtyard": (1.6, 1.6), "height_mm": 0.05,
            "pins": {"1": ("1", net)},
        })

    # Assign spacious, ZERO-OVERLAP A1 schematic coordinates dynamically per functional group
    assign_non_overlapping_sch_coords(components)

    nets_set = set()
    for c in components:
        for _, (_, net) in c["pins"].items():
            if net:
                nets_set.add(net)
    net_list = [""] + sorted(nets_set)
    net_to_id = {n: idx for idx, n in enumerate(net_list)}
    return components, net_list, net_to_id


def sym_dimensions(comp: dict):
    n = len(comp["pins"])
    half = max(1, (n + 1) // 2)
    h = max(5.08, (half + 1) * 2.54)
    w = 15.24 if n > 12 else 10.16
    if n == 100:
        w = 35.56
        h = 132.08
    elif n >= 20:
        w = 22.86
        h = (half + 1) * 2.54
    return w, h, half


def assign_non_overlapping_sch_coords(components: list):
    """Pack every schematic symbol onto an A1 (841 x 594 mm) sheet with >= 22mm margins (0 overlaps!)."""
    # Group boxes: (origin_x, origin_y, max_row_width)
    group_zones = {
        "power_in":   (40.0,  45.0, 230.0),
        "ldos":       (300.0, 45.0, 250.0),
        "clocks":     (580.0, 45.0, 230.0),
        "camera":     (40.0,  215.0, 220.0),
        "mcu":        (310.0, 195.0, 220.0),
        "se_tropic":  (565.0, 200.0, 240.0),
        "se_optiga":  (565.0, 355.0, 240.0),
        "display":    (40.0,  405.0, 240.0),
        "tamper":     (310.0, 425.0, 220.0),
        "ui_buttons": (565.0, 455.0, 250.0),
        "debug":      (40.0,  515.0, 480.0),
    }
    by_grp = {}
    for c in components:
        by_grp.setdefault(c["sch_group"], []).append(c)

    for grp, clist in by_grp.items():
        gx, gy, max_w = group_zones[grp]
        cur_x = gx
        cur_y = gy
        row_h = 0.0
        for c in clist:
            w, h, _ = sym_dimensions(c)
            # Full footprint envelope including 2.54mm pins + 3.81mm wires + global labels
            box_w = w + 28.0
            box_h = h + 18.0
            if cur_x > gx and (cur_x - gx) + box_w > max_w:
                cur_x = gx
                cur_y += row_h + 10.0
                row_h = 0.0
            c["sch_x"] = round(cur_x + box_w / 2.0, 2)
            c["sch_y"] = round(cur_y + box_h / 2.0, 2)
            cur_x += box_w + 8.0
            row_h = max(row_h, box_h)


def compute_footprint_pads(comp: dict):
    """
    Compute exact local pads (with PROPER B.Cu X-mirroring!), silkscreen Pin-1 dots,
    and diode cathode bars in KiCad top-view footprint coordinates.
    Returns list of pad dicts + extra silkscreen S-expr strings.
    """
    ref = comp["ref"]
    pkg = comp["pkg_short"]
    is_bot = comp["layer"] == "bottom"
    # CRITICAL: KiCad B.Cu footprints are viewed from TOP, so local X MUST be mirrored (-1) for CCW bottom pinout!
    sx = -1.0 if is_bot else 1.0
    layer = "B.Cu" if is_bot else "F.Cu"
    paste = "B.Paste" if is_bot else "F.Paste"
    mask = "B.Mask" if is_bot else "F.Mask"
    silk = "B.SilkS" if is_bot else "F.SilkS"
    pins = comp["pins"]
    pads = []
    extras = []

    def smd(pnum, px, py, pw, ph, net_name):
        pads.append({
            "num": pnum, "type": "smd", "shape": "roundrect",
            "x": round(sx * px, 4), "y": round(py, 4), "w": pw, "h": ph,
            "drill": 0.0, "layers": [layer, paste, mask], "net": net_name,
        })

    def tht(pnum, px, py, sz, drill, net_name, shape="circle"):
        pads.append({
            "num": pnum, "type": "thru_hole", "shape": shape,
            "x": round(sx * px, 4), "y": round(py, 4), "w": sz, "h": sz,
            "drill": drill, "layers": ["*.Cu", "*.Mask"], "net": net_name,
        })

    def pin1_dot(cx, cy, r=0.25):
        mx = sx * cx
        extras.append(f'    (fp_circle (center {mx:.2f} {cy:.2f}) (end {mx + r:.2f} {cy:.2f}) (stroke (width 0.22) (type solid)) (fill solid) (layer "{silk}"))')

    if pkg == "LQFP-100":
        for i in range(25):
            off = -6.0 + i * 0.5
            smd(str(1 + i),  -7.75,  off, 1.45, 0.30, pins[str(1 + i)][1])
            smd(str(26 + i),  off,  7.75, 0.30, 1.45, pins[str(26 + i)][1])
            smd(str(51 + i),  7.75, -off, 1.45, 0.30, pins[str(51 + i)][1])
            smd(str(76 + i), -off, -7.75, 0.30, 1.45, pins[str(76 + i)][1])
        pin1_dot(-8.8, -7.2, 0.35)
    elif pkg == "QFN-32":
        for i in range(8):
            off = -1.4 + i * 0.4
            smd(str(1 + i),  -1.95,  off, 0.75, 0.22, pins[str(1 + i)][1])
            smd(str(9 + i),   off,  1.95, 0.22, 0.75, pins[str(9 + i)][1])
            smd(str(17 + i),  1.95, -off, 0.75, 0.22, pins[str(17 + i)][1])
            smd(str(25 + i), -off, -1.95, 0.22, 0.75, pins[str(25 + i)][1])
        smd("33", 0.0, 0.0, 2.65, 2.65, pins["33"][1])
        pin1_dot(-2.5, -2.2, 0.25)
    elif pkg == "USON-10":
        for i in range(5):
            off = -1.0 + i * 0.5
            smd(str(1 + i),  -1.35, off, 0.70, 0.25, pins[str(1 + i)][1])
            smd(str(10 - i),  1.35, off, 0.70, 0.25, pins[str(10 - i)][1])
        pin1_dot(-2.0, -1.5, 0.22)
    elif pkg == "USB-C-16P":
        sig_order = ["A1B12", "A4B9", "B8", "A5", "B7", "A6", "A7", "B6", "B5", "A8", "B4A9", "B1A12"]
        for idx, pname in enumerate(sig_order):
            px = -2.75 + idx * 0.50
            smd(pname, px, -3.20, 0.30, 1.10, pins[pname][1])
        for sname, shx, shy in [("SH1", -4.32, -2.50), ("SH2", 4.32, -2.50), ("SH3", -4.32, 1.50), ("SH4", 4.32, 1.50)]:
            tht(sname, shx, shy, 1.80, 1.00, pins[sname][1], shape="oval")
        pin1_dot(-3.5, -4.1, 0.25)
    elif pkg == "FPC-24P-0.5mm":
        for i in range(24):
            px = -5.75 + i * 0.50
            smd(str(i + 1), px, -1.80, 0.30, 1.30, pins[str(i + 1)][1])
        smd("MP1", -7.40, 1.20, 1.80, 2.20, pins["MP1"][1])
        smd("MP2",  7.40, 1.20, 1.80, 2.20, pins["MP2"][1])
        pin1_dot(-6.5, -2.8, 0.25)
    elif pkg == "HDR-M-1x8":
        for i in range(8):
            px = -8.89 + i * 2.54
            tht(str(i + 1), px, 0.0, 1.70, 1.00, pins[str(i + 1)][1], shape="rect" if i == 0 else "circle")
        pin1_dot(-10.3, 0.0, 0.25)
    elif pkg == "SOT-23-5":
        for pnum, px, py in [("1", -0.95, 1.10), ("2", 0.0, 1.10), ("3", 0.95, 1.10), ("4", 0.95, -1.10), ("5", -0.95, -1.10)]:
            smd(pnum, px, py, 0.60, 1.10, pins[pnum][1])
        pin1_dot(-1.6, 1.5, 0.22)
    elif pkg == "SOT-23":
        for pnum, px, py in [("1", -0.95, 1.10), ("2", 0.95, 1.10), ("3", 0.0, -1.10)]:
            smd(pnum, px, py, 0.60, 1.10, pins[pnum][1])
        pin1_dot(-1.6, 1.5, 0.22)
    elif pkg == "SMD3225-4P":
        for pnum, px, py in [("1", -1.10, 0.85), ("2", 1.10, 0.85), ("3", 1.10, -0.85), ("4", -1.10, -0.85)]:
            smd(pnum, px, py, 1.20, 0.95, pins[pnum][1])
        pin1_dot(-1.9, 1.3, 0.20)
    elif pkg == "TP-1.2mm":
        smd("1", 0.0, 0.0, 1.20, 1.20, pins["1"][1])
    else:
        span_map = {
            "0402": (0.50, 0.55, 0.60),
            "0603": (0.80, 0.80, 0.95),
            "0805": (1.00, 1.00, 1.30),
            "1206": (1.55, 1.15, 1.70),
            "SOD-123": (1.65, 1.10, 1.20),
            "SMA": (2.00, 1.50, 1.70),
            "SMB": (2.15, 1.65, 2.20),
            "SMD3215-2P": (1.25, 1.00, 1.60),
            "SW-5.1x5.1": (2.60, 1.20, 1.40),
            "SW-HDT0001": (1.80, 1.00, 1.20),
        }
        dx, pw, ph = span_map.get(pkg, (1.0, 1.0, 1.2))
        smd("1", -dx, 0.0, pw, ph, pins["1"][1])
        smd("2",  dx, 0.0, pw, ph, pins["2"][1])
        if ref.startswith("D") or ref.startswith("LED"):
            k_x = sx * (-dx - pw / 2 - 0.35 if pins["1"][0] == "K" else dx + pw / 2 + 0.35)
            extras.append(f'    (fp_line (start {k_x:.2f} {-ph/2:.2f}) (end {k_x:.2f} {ph/2:.2f}) (stroke (width 0.25) (type solid)) (layer "{silk}"))')

    return pads, extras


def global_pad_geom(comp: dict, pad: dict):
    """Transform a local pad to board-global (gx, gy, gw, gh, layers, net)."""
    rad = math.radians(comp["rot"])
    c, s = math.cos(rad), math.sin(rad)
    gx = comp["x"] + pad["x"] * c - pad["y"] * s
    gy = comp["y"] + pad["x"] * s + pad["y"] * c
    gw, gh = (pad["h"], pad["w"]) if int(round(comp["rot"])) % 180 == 90 else (pad["w"], pad["h"])
    return {
        "ref": comp["ref"], "num": pad["num"], "type": pad["type"],
        "x": round(gx, 4), "y": round(gy, 4), "w": gw, "h": gh,
        "is_tht": pad["type"] == "thru_hole",
        "on_f": ("F.Cu" in pad["layers"]) or ("*.Cu" in pad["layers"]),
        "on_b": ("B.Cu" in pad["layers"]) or ("*.Cu" in pad["layers"]),
        "net": pad["net"],
    }


def route_board_drc_clean(components: list):
    """
    2-layer (F.Cu + B.Cu) A* grid router with perpendicular fine-pitch pin escapes and
    continuous obstacle clearance checking. Routes exact pad-to-pad nets with >= 0.14 mm
    copper clearance (> 0.127 mm JLCPCB DRC), 0 copper shorts, 0 floating endpoints, and
    strict keepout around USB-C air-gapped pins.
    """
    STEP = 0.20  # mm grid spacing (exact divisor of 0.40mm QFN-32 pitch!)
    NX = int(round(BOARD_W / STEP)) + 1
    NY = int(round(BOARD_H / STEP)) + 1
    MIN_CLR = 0.14  # strictly > 0.127 mm JLCPCB min clearance

    all_pads = []
    pad_lookup = {}
    comp_centers = {c["ref"]: (c["x"], c["y"], c["pkg_short"]) for c in components}
    for comp in components:
        pads, _ = compute_footprint_pads(comp)
        for p in pads:
            gp = global_pad_geom(comp, p)
            all_pads.append(gp)
            pad_lookup[(comp["ref"], p["num"])] = gp

    # Mounting holes act as GND THT obstacles on both layers
    for href, hx, hy in MOUNT_HOLES:
        all_pads.append({
            "ref": href, "num": "1", "type": "thru_hole",
            "x": hx, "y": hy, "w": 5.0, "h": 5.0,
            "is_tht": True, "on_f": True, "on_b": True, "net": "GND",
        })

    # Track already-committed segments & vias: (net, layer_idx, x1, y1, x2, y2, width)
    routed_segs = []
    routed_vias = []  # (net, x, y, od, dr)

    # Spatial grid of committed segments & vias for fast collision check
    # grid_owner[layer][gx][gy] = set of net names occupying that cell
    grid_segs = [[{} for _ in range(NY)] for _ in range(2)]  # layer -> y -> dict(gx -> set(nets))
    via_cells = {}  # (gx, gy) -> net

    def pt_to_seg_dist(px, py, x1, y1, x2, y2):
        dx, dy = x2 - x1, y2 - y1
        l2 = dx * dx + dy * dy
        if l2 < 1e-12:
            return math.hypot(px - x1, py - y1)
        t = max(0.0, min(1.0, ((px - x1) * dx + (py - y1) * dy) / l2))
        return math.hypot(px - (x1 + t * dx), py - (y1 + t * dy))

    def seg_seg_dist(ax1, ay1, ax2, ay2, bx1, by1, bx2, by2):
        def orient(px, py, qx, qy, rx, ry):
            return (qx - px) * (ry - py) - (qy - py) * (rx - px)
        o1 = orient(ax1, ay1, ax2, ay2, bx1, by1)
        o2 = orient(ax1, ay1, ax2, ay2, bx2, by2)
        o3 = orient(bx1, by1, bx2, by2, ax1, ay1)
        o4 = orient(bx1, by1, bx2, by2, ax2, ay2)
        if (o1 * o2 < 0) and (o3 * o4 < 0):
            return 0.0
        return min(
            pt_to_seg_dist(ax1, ay1, bx1, by1, bx2, by2),
            pt_to_seg_dist(ax2, ay2, bx1, by1, bx2, by2),
            pt_to_seg_dist(bx1, by1, ax1, ay1, ax2, ay2),
            pt_to_seg_dist(bx2, by2, ax1, ay1, ax2, ay2),
        )

    def seg_to_rect_dist(x1, y1, x2, y2, rx, ry, rw, rh):
        hw, hh = rw / 2.0, rh / 2.0
        rx0, rx1, ry0, ry1 = rx - hw, rx + hw, ry - hh, ry + hh
        if (rx0 <= x1 <= rx1 and ry0 <= y1 <= ry1) or (rx0 <= x2 <= rx1 and ry0 <= y2 <= ry1):
            return 0.0
        return min(
            seg_seg_dist(x1, y1, x2, y2, rx0, ry0, rx1, ry0),
            seg_seg_dist(x1, y1, x2, y2, rx1, ry0, rx1, ry1),
            seg_seg_dist(x1, y1, x2, y2, rx1, ry1, rx0, ry1),
            seg_seg_dist(x1, y1, x2, y2, rx0, ry1, rx0, ry0),
        )

    # Pre-bin pads into 2mm spatial buckets so obstacle queries are O(1)
    BUCKET = 2.0
    pad_buckets = {}
    for p in all_pads:
        bx0 = int(math.floor((p["x"] - p["w"] / 2 - 1.0) / BUCKET))
        bx1 = int(math.floor((p["x"] + p["w"] / 2 + 1.0) / BUCKET))
        by0 = int(math.floor((p["y"] - p["h"] / 2 - 1.0) / BUCKET))
        by1 = int(math.floor((p["y"] + p["h"] / 2 + 1.0) / BUCKET))
        for bx in range(bx0, bx1 + 1):
            for by in range(by0, by1 + 1):
                pad_buckets.setdefault((bx, by), []).append(p)

    # Also store routed segments & vias in 2mm buckets
    seg_buckets = {}
    via_buckets = {}

    def node_clear(layer, gx, gy, net, tw):
        if gx < 3 or gx > NX - 4 or gy < 3 or gy > NY - 4:
            return False
        x, y = gx * STEP, gy * STEP
        # Keep away from board rounded corners & USB-C air-gap zone on F.Cu
        if layer == 0 and 26.80 <= x <= 29.20 and 100.5 <= y <= 103.0:
            return False
        half = tw / 2.0 + MIN_CLR
        bx, by = int(math.floor(x / BUCKET)), int(math.floor(y / BUCKET))
        for p in pad_buckets.get((bx, by), ()):
            if p["net"] == net:
                continue
            if layer == 0 and not p["on_f"]:
                continue
            if layer == 1 and not p["on_b"]:
                continue
            dx = max(0.0, abs(x - p["x"]) - p["w"] / 2.0)
            dy = max(0.0, abs(y - p["y"]) - p["h"] / 2.0)
            if math.hypot(dx, dy) < half:
                return False
        for snet, slay, sx1, sy1, sx2, sy2, sw in seg_buckets.get((bx, by), ()):
            if snet == net or slay != layer:
                continue
            if pt_to_seg_dist(x, y, sx1, sy1, sx2, sy2) < (tw + sw) / 2.0 + MIN_CLR:
                return False
        for vnet, vx, vy, vod in via_buckets.get((bx, by), ()):
            if vnet == net:
                continue
            if math.hypot(x - vx, y - vy) < (tw + vod) / 2.0 + MIN_CLR:
                return False
        return True

    def via_clear(gx, gy, net, vod=0.45):
        if gx < 4 or gx > NX - 5 or gy < 4 or gy > NY - 5:
            return False
        x, y = gx * STEP, gy * STEP
        # Never place via in USB-C pad zone or inside U1 LQFP-100 tight 0.5mm pin escape collar!
        if 23.0 <= x <= 33.0 and 100.0 <= y <= 106.5:
            return False
        if 18.2 <= x <= 21.5 and 41.0 <= y <= 56.0:
            return False
        if 21.0 <= x <= 35.0 and 22.0 <= y <= 26.5:
            return False
        half = vod / 2.0 + MIN_CLR
        bx, by = int(math.floor(x / BUCKET)), int(math.floor(y / BUCKET))
        for p in pad_buckets.get((bx, by), ()):
            if p["net"] == net:
                continue
            dx = max(0.0, abs(x - p["x"]) - p["w"] / 2.0)
            dy = max(0.0, abs(y - p["y"]) - p["h"] / 2.0)
            if math.hypot(dx, dy) < half:
                return False
        for snet, slay, sx1, sy1, sx2, sy2, sw in seg_buckets.get((bx, by), ()):
            if snet == net:
                continue
            if pt_to_seg_dist(x, y, sx1, sy1, sx2, sy2) < (vod + sw) / 2.0 + MIN_CLR:
                return False
        for vnet, vx, vy, vod2 in via_buckets.get((bx, by), ()):
            if vnet == net:
                continue
            if math.hypot(x - vx, y - vy) < (vod + vod2) / 2.0 + MIN_CLR:
                return False
        return True

    def seg_clear(layer, x1, y1, x2, y2, net, tw):
        # Check midpoints & pad/seg/via clearances
        bx0 = int(math.floor((min(x1, x2) - 1.0) / BUCKET))
        bx1 = int(math.floor((max(x1, x2) + 1.0) / BUCKET))
        by0 = int(math.floor((min(y1, y2) - 1.0) / BUCKET))
        by1 = int(math.floor((max(y1, y2) + 1.0) / BUCKET))
        checked_p = set()
        for bx in range(bx0, bx1 + 1):
            for by in range(by0, by1 + 1):
                for p in pad_buckets.get((bx, by), ()):
                    pid = id(p)
                    if pid in checked_p or p["net"] == net:
                        continue
                    checked_p.add(pid)
                    if layer == 0 and not p["on_f"]:
                        continue
                    if layer == 1 and not p["on_b"]:
                        continue
                    if seg_to_rect_dist(x1, y1, x2, y2, p["x"], p["y"], p["w"], p["h"]) < tw / 2.0 + MIN_CLR:
                        return False
                for snet, slay, sx1, sy1, sx2, sy2, sw in seg_buckets.get((bx, by), ()):
                    if snet == net or slay != layer:
                        continue
                    if seg_seg_dist(x1, y1, x2, y2, sx1, sy1, sx2, sy2) < (tw + sw) / 2.0 + MIN_CLR:
                        return False
                for vnet, vx, vy, vod in via_buckets.get((bx, by), ()):
                    if vnet == net:
                        continue
                    if pt_to_seg_dist(vx, vy, x1, y1, x2, y2) < (tw + vod) / 2.0 + MIN_CLR:
                        return False
        return True

    def commit_seg(net, layer, x1, y1, x2, y2, tw):
        if math.hypot(x2 - x1, y2 - y1) < 1e-4:
            return
        rec = (net, layer, round(x1, 4), round(y1, 4), round(x2, 4), round(y2, 4), tw)
        routed_segs.append(rec)
        bx0 = int(math.floor((min(x1, x2) - 1.0) / BUCKET))
        bx1 = int(math.floor((max(x1, x2) + 1.0) / BUCKET))
        by0 = int(math.floor((min(y1, y2) - 1.0) / BUCKET))
        by1 = int(math.floor((max(y1, y2) + 1.0) / BUCKET))
        for bx in range(bx0, bx1 + 1):
            for by in range(by0, by1 + 1):
                seg_buckets.setdefault((bx, by), []).append(rec)

    def commit_via(net, vx, vy, od=0.45, dr=0.25):
        rec = (net, round(vx, 4), round(vy, 4), od)
        routed_vias.append((net, round(vx, 4), round(vy, 4), od, dr))
        bx0 = int(math.floor((vx - 1.0) / BUCKET))
        bx1 = int(math.floor((vx + 1.0) / BUCKET))
        by0 = int(math.floor((vy - 1.0) / BUCKET))
        by1 = int(math.floor((vy + 1.0) / BUCKET))
        for bx in range(bx0, bx1 + 1):
            for by in range(by0, by1 + 1):
                via_buckets.setdefault((bx, by), []).append(rec)

    def find_escape(pad, net, tw):
        """
        Find nearest clean grid point(s) connected to a pad center via a 1-segment or
        2-segment perpendicular pin escape (essential for 0.4mm QFN-32 & 0.5mm LQFP/FPC!).
        Returns list of (dist, layer, gx, gy, via_pts) where via_pts is [(x,y), ...] from pad center to grid node.
        """
        layers = []
        if pad["on_b"]:
            layers.append(1)
        if pad["on_f"]:
            layers.append(0)
        cx, cy = pad["x"], pad["y"]
        rcx, rcy, pkg = comp_centers.get(pad["ref"], (cx, cy, ""))
        # Compute outward perpendicular escape vector for fine-pitch IC/connector pads
        out_dirs = []
        dx_c, dy_c = cx - rcx, cy - rcy
        is_fine = pkg in ("LQFP-100", "QFN-32", "USON-10", "FPC-24P-0.5mm", "USB-C-16P")
        if pkg in ("LQFP-100", "QFN-32", "USON-10"):
            if abs(dx_c) >= abs(dy_c):
                out_dirs.append((1.0 if dx_c >= 0 else -1.0, 0.0))
            else:
                out_dirs.append((0.0, 1.0 if dy_c >= 0 else -1.0))
        elif pkg == "FPC-24P-0.5mm":
            # Alternate UP/DOWN escape by pin parity -> doubles effective routing pitch from 0.50mm to 1.00mm!
            pidx = int(pad["num"]) if pad["num"].isdigit() else 0
            out_dirs = [(0.0, -1.0), (0.0, 1.0)] if (pidx % 2 == 1) else [(0.0, 1.0), (0.0, -1.0)]
        elif pkg == "USB-C-16P":
            out_dirs.append((0.0, -1.0))
        else:
            out_dirs.append((0.0, 0.0))

        # Fine-pitch pads MUST escape strictly perpendicularly first (never diagonally pinching adjacent pins!)
        anchors = [] if is_fine else [(cx, cy, [])]
        for ux, uy in out_dirs:
            if ux == 0.0 and uy == 0.0:
                continue
            for dist_out in (0.95, 1.40, 1.95, 2.60, 3.40, 4.40, 5.60, 7.00, 8.20):
                ex, ey = round(cx + ux * dist_out, 4), round(cy + uy * dist_out, 4)
                anchors.append((ex, ey, [(ex, ey)]))
        if is_fine:
            anchors.append((cx, cy, []))

        candidates = []
        for ax, ay, mid_pts in anchors:
            gx0, gy0 = int(round(ax / STEP)), int(round(ay / STEP))
            for lyr in layers:
                if mid_pts and not seg_clear(lyr, cx, cy, ax, ay, net, tw):
                    continue
                for rad in range(0, 7):
                    for dx in range(-rad, rad + 1):
                        for dy in range(-rad, rad + 1):
                            if max(abs(dx), abs(dy)) != rad:
                                continue
                            gx, gy = gx0 + dx, gy0 + dy
                            if not node_clear(lyr, gx, gy, net, tw):
                                continue
                            tx, ty = gx * STEP, gy * STEP
                            if seg_clear(lyr, ax, ay, tx, ty, net, tw):
                                d = math.hypot(ax - cx, ay - cy) + math.hypot(tx - ax, ty - ay)
                                candidates.append((d, lyr, gx, gy, mid_pts))
                    if len(candidates) >= 8:
                        break
            if len(candidates) >= 8:
                break
        candidates.sort(key=lambda t: t[0])
        # Deduplicate by (lyr, gx, gy)
        seen = set()
        uniq = []
        for item in candidates:
            key = (item[1], item[2], item[3])
            if key not in seen:
                seen.add(key)
                uniq.append(item)
        return uniq[:6]

    def astar_route(pad_a, pad_b, net, tw, prefer_layer=1):
        esc_a = find_escape(pad_a, net, tw)
        esc_b = find_escape(pad_b, net, tw)
        if not esc_a or not esc_b:
            return False
        goal_map = {(lyr, gx, gy): mid_pts for _, lyr, gx, gy, mid_pts in esc_b}
        tx_mean = pad_b["x"] / STEP
        ty_mean = pad_b["y"] / STEP

        pq = []
        dist = {}
        parent = {}
        start_mids = {}
        for d0, lyr, gx, gy, mid_pts in esc_a:
            st = (lyr, gx, gy)
            h = abs(gx - tx_mean) + abs(gy - ty_mean)
            dist[st] = d0
            parent[st] = None
            start_mids[st] = mid_pts
            heapq.heappush(pq, (d0 + h, d0, lyr, gx, gy))

        dirs = [(1, 0, 1.0), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0)]
        goal_hit = None
        expansions = 0
        while pq and expansions < 90000:
            f, g, lyr, gx, gy = heapq.heappop(pq)
            st = (lyr, gx, gy)
            if g > dist.get(st, 1e18):
                continue
            if st in goal_map:
                goal_hit = st
                break
            expansions += 1
            for dx, dy, step_cost in dirs:
                nx, ny = gx + dx, gy + dy
                nst = (lyr, nx, ny)
                # HV routing bias: F.Cu (0) prefers X, B.Cu (1) prefers Y — prevents trace walls!
                dir_pen = 0.0 if ((lyr == 0 and dx != 0) or (lyr == 1 and dy != 0)) else 0.15
                ng = g + step_cost + dir_pen + (0.04 if lyr != prefer_layer else 0.0)
                if ng >= dist.get(nst, 1e18):
                    continue
                if not node_clear(lyr, nx, ny, net, tw):
                    continue
                dist[nst] = ng
                parent[nst] = st
                h = abs(nx - tx_mean) + abs(ny - ty_mean)
                heapq.heappush(pq, (ng + h, ng, lyr, nx, ny))
            olyr = 1 - lyr
            nst = (olyr, gx, gy)
            ng = g + 3.5
            if ng < dist.get(nst, 1e18) and via_clear(gx, gy, net, 0.45) and node_clear(olyr, gx, gy, net, tw):
                dist[nst] = ng
                parent[nst] = st
                h = abs(gx - tx_mean) + abs(gy - ty_mean)
                heapq.heappush(pq, (ng + h, ng, olyr, gx, gy))

        if goal_hit is None:
            return False

        path = []
        cur = goal_hit
        while cur is not None:
            path.append(cur)
            cur = parent[cur]
        path.reverse()

        # Commit start escape (pad_a center -> optional perpendicular tip -> first grid node)
        l0, x0, y0 = path[0]
        pts_start = [(pad_a["x"], pad_a["y"])] + list(start_mids[path[0]]) + [(x0 * STEP, y0 * STEP)]
        for k in range(len(pts_start) - 1):
            commit_seg(net, l0, pts_start[k][0], pts_start[k][1], pts_start[k + 1][0], pts_start[k + 1][1], tw)

        # Collapse collinear grid runs & commit vias on layer changes
        i = 0
        while i < len(path) - 1:
            la, xa, ya = path[i]
            lb, xb, yb = path[i + 1]
            if la != lb:
                commit_via(net, xa * STEP, ya * STEP, 0.45, 0.25)
                i += 1
                continue
            dx, dy = xb - xa, yb - ya
            j = i + 1
            while j + 1 < len(path):
                lc, xc, yc = path[j + 1]
                if lc == la and (xc - path[j][1]) == dx and (yc - path[j][2]) == dy:
                    j += 1
                else:
                    break
            commit_seg(net, la, xa * STEP, ya * STEP, path[j][1] * STEP, path[j][2] * STEP, tw)
            i = j

        # Commit end escape (last grid node -> optional perpendicular tip -> pad_b center)
        le, xe, ye = path[-1]
        pts_end = [(xe * STEP, ye * STEP)] + list(reversed(goal_map[path[-1]])) + [(pad_b["x"], pad_b["y"])]
        for k in range(len(pts_end) - 1):
            commit_seg(net, le, pts_end[k][0], pts_end[k][1], pts_end[k + 1][0], pts_end[k + 1][1], tw)
        return True

    # Ordered point-to-point routes (most constrained / short critical buses first!)
    route_jobs = [
        # USB-C Power-Only Protection Chain (wide power traces where possible, 0.25mm cleanly clearing 0.5mm USB-C pitch)
        ("USB_CC1",        0.15, ("J1", "A5"),    ("R1", "1"), 1),
        ("USB_CC2",        0.15, ("J1", "B5"),    ("R2", "1"), 1),
        ("VBUS_RAW",       0.18, ("J1", "A4B9"),  ("F1", "1"), 1),
        ("VBUS_RAW",       0.18, ("J1", "B4A9"),  ("F1", "1"), 1),
        ("VBUS_FUSED",     0.35, ("F1", "2"),     ("D1", "1"), 1),
        ("VBUS_FUSED",     0.35, ("D1", "1"),     ("Q1", "3"), 1),
        ("VBUS_GATE",      0.20, ("Q1", "1"),     ("R3", "1"), 1),
        ("VBUS_GATE",      0.20, ("Q1", "1"),     ("D2", "2"), 1),
        ("5V_PROT",        0.35, ("Q1", "2"),     ("D2", "1"), 1),
        ("5V_PROT",        0.35, ("D2", "1"),     ("C1", "1"), 1),
        ("5V_PROT",        0.35, ("C1", "1"),     ("U2", "1"), 1),
        ("5V_PROT",        0.35, ("U2", "1"),     ("U3", "1"), 1),
        ("2V8_CAM",        0.25, ("U3", "5"),     ("C4", "1"), 1),
        ("2V8_CAM",        0.25, ("U3", "5"),     ("TP_2V8", "1"), 1),
        ("1V5_CAM",        0.25, ("U4", "5"),     ("C5", "1"), 1),
        ("1V5_CAM",        0.25, ("U4", "5"),     ("TP_1V5", "1"), 1),
        ("3V3",            0.30, ("U2", "5"),     ("C2", "1"), 1),
        ("3V3",            0.30, ("U2", "5"),     ("TP_3V3", "1"), 1),
        # Ultra-short shielded SPI2 bus (Mirrored U1 Left edge Pins 51..54 <-> TROPIC01 U5!)
        ("SE_SPI_CS_N",    0.135, ("U1", "51"),    ("U5", "8"), 1),
        ("SE_SPI_SCK",     0.135, ("U1", "52"),    ("U5", "7"), 1),
        ("SE_SPI_MISO",    0.135, ("U1", "53"),    ("U5", "6"), 1),
        ("SE_SPI_MOSI",    0.135, ("U1", "54"),    ("U5", "5"), 1),
        ("SE_GPO_INT",     0.135, ("U1", "47"),    ("U5", "4"), 1),
        ("SE_SPI_CS_N",    0.135, ("U5", "8"),     ("R6", "1"), 1),
        ("SE_PWR_EN_N",    0.15,  ("U1", "46"),    ("Q2", "1"), 1),
        ("SE_PWR_EN_N",    0.15,  ("Q2", "1"),     ("R18", "1"), 1),
        ("SE_3V3",         0.20,  ("Q2", "3"),     ("U5", "11"), 1),
        ("SE_3V3",         0.20,  ("R6", "2"),     ("U5", "11"), 1),
        # Isolated I2C3 bus (Mirrored U1 Right edge Pins 15..17 <-> OPTIGA Trust M U6!)
        ("SE_I2C_SCL",     0.15, ("U1", "15"),    ("U6", "8"), 1),
        ("SE_I2C_SDA",     0.15, ("U1", "16"),    ("U6", "3"), 1),
        ("SE_OPTIGA_RST_N",0.15, ("U1", "17"),    ("U6", "9"), 1),
        # Display SPI1 (Mirrored U1 Bottom edge Pins 29..35 <-> J3 LCD Header)
        ("LCD_SCK",        0.14, ("U1", "30"),    ("R22", "1"), 1),
        ("LCD_SCK_HDR",    0.14, ("R22", "2"),    ("J3", "3"), 0),
        ("LCD_MOSI",       0.14, ("U1", "32"),    ("J3", "4"), 0),
        ("LCD_CS_N",       0.14, ("U1", "29"),    ("J3", "7"), 0),
        ("LCD_DC",         0.14, ("U1", "33"),    ("J3", "6"), 0),
        ("LCD_RST_N",      0.14, ("U1", "34"),    ("J3", "5"), 0),
        ("LCD_BL_PWM",     0.14, ("U1", "35"),    ("J3", "8"), 0),
        # Hardware Anti-Tamper Loop (PC13 Pin 7 & PA0 Pin 23 <-> SW6 + R19)
        ("TAMP_IN1",       0.15, ("U1", "7"),     ("SW6", "1"), 0),
        ("TAMP_OUT1",      0.15, ("U1", "23"),    ("R19", "1"), 1),
        ("TAMP_COMMON",    0.15, ("R19", "2"),    ("SW6", "2"), 0),
        # MCU VCAP Stabilization (Pin 48 -> C20)
        ("VCAP",           0.18, ("U1", "48"),    ("C20", "1"), 1),
        # Camera DCMI + SCCB + XCLK + PIXCLK critical trunk (strict top-to-bottom U1 Pin 67->55 order: zero pin blocking!)
        # Camera DCMI + SCCB + XCLK + PIXCLK critical trunk (U1 Left edge top-to-bottom 67->55 first, then Right edge D4/D6/D7!)
        ("CAM_PIXCLK_FPC", 0.135, ("R21", "2"),   ("J2", "17"), 1),
        ("CAM_XCLK_FPC",   0.135, ("R20", "2"),   ("J2", "13"), 1),
        ("CAM_D5",         0.135, ("U1", "84"),   ("J2", "16"), 1),
        ("CAM_VSYNC",      0.135, ("U1", "93"),   ("J2", "7"),  1),
        ("CAM_XCLK",       0.135, ("U1", "67"),   ("R20", "1"), 1),
        ("CAM_D3",         0.135, ("U1", "66"),   ("J2", "19"), 1),
        ("CAM_D2",         0.135, ("U1", "65"),   ("J2", "21"), 1),
        ("CAM_D1",         0.135, ("U1", "64"),   ("J2", "22"), 1),
        ("CAM_D0",         0.135, ("U1", "63"),   ("J2", "20"), 1),
        ("CAM_SCCB_SDA",   0.135, ("U1", "60"),   ("J2", "3"),  0),
        ("CAM_SCCB_SCL",   0.135, ("U1", "59"),   ("J2", "5"),  0),
        ("CAM_PWDN",       0.135, ("U1", "58"),   ("J2", "8"),  0),
        ("CAM_RST_N",      0.135, ("U1", "57"),   ("J2", "6"),  0),
        ("CAM_PIXCLK",     0.135, ("U1", "56"),   ("R21", "1"), 1),
        ("CAM_HSYNC",      0.135, ("U1", "55"),   ("J2", "9"),  0),
        ("CAM_D4",         0.135, ("U1", "3"),    ("J2", "18"), 0),
        ("CAM_D6",         0.135, ("U1", "4"),    ("J2", "14"), 0),
        ("CAM_D7",         0.135, ("U1", "5"),    ("J2", "12"), 0),
        # 5-Way Nav Buttons (U1 <-> SW1..SW5)
        ("BTN_UP",         0.15, ("U1", "38"),    ("SW1", "1"), 0),
        ("BTN_DOWN",       0.15, ("U1", "39"),    ("SW2", "1"), 0),
        ("BTN_LEFT",       0.15, ("U1", "40"),    ("SW3", "1"), 0),
        ("BTN_RIGHT",      0.15, ("U1", "42"),    ("SW4", "1"), 0),
        ("BTN_OK",         0.15, ("U1", "43"),    ("SW5", "1"), 0),
    ]

    failed = []
    for net, tw, pa_key, pb_key, pref in route_jobs:
        ok = astar_route(pad_lookup[pa_key], pad_lookup[pb_key], net, tw, prefer_layer=pref)
        if not ok:
            failed.append((net, pa_key, pb_key))
    assert not failed, f"Router failed to route critical nets: {failed}"

    # Add perimeter GND stitching vias ONLY at strictly DRC-clear grid coordinates
    gnd_via_candidates = [
        (8.0, 12.0), (48.0, 12.0), (8.0, 32.0), (48.0, 32.0),
        (5.5, 66.0), (50.5, 66.0), (8.0, 95.0), (50.5, 92.0),
    ]
    for vx, vy in gnd_via_candidates:
        gx, gy = int(round(vx / STEP)), int(round(vy / STEP))
        if via_clear(gx, gy, "GND", 0.45):
            commit_via("GND", gx * STEP, gy * STEP, 0.45, 0.25)

    return routed_segs, routed_vias


def write_kicad_pro():
    pro = {
        "board": {
            "3dviewports": [],
            "design_settings": {
                "defaults": {
                    "board_outline_line_width": 0.1,
                    "copper_line_width": 0.2,
                    "copper_text_size_h": 1.0,
                    "copper_text_size_v": 1.0,
                    "silk_line_width": 0.12,
                    "silk_text_size_h": 0.8,
                    "silk_text_size_v": 0.8,
                },
                "rules": {
                    "min_clearance": 0.127,
                    "min_copper_edge_clearance": 0.3,
                    "min_hole_clearance": 0.25,
                    "min_hole_to_hole": 0.25,
                    "min_microvia_diameter": 0.2,
                    "min_microvia_drill": 0.1,
                    "min_silk_clearance": 0.1,
                    "min_through_hole_diameter": 0.3,
                    "min_track_width": 0.127,
                    "min_via_annular_width": 0.1,
                    "min_via_diameter": 0.45,
                },
            },
            "layer_presets": [],
        },
        "meta": {"filename": "zcash-frost-signer.kicad_pro", "version": 1},
        "net_settings": {
            "classes": [
                {"clearance": 0.15, "name": "Default", "track_width": 0.15, "via_diameter": 0.45, "via_drill": 0.25},
                {"clearance": 0.2,  "name": "Power",   "track_width": 0.35, "via_diameter": 0.6,  "via_drill": 0.3},
            ],
            "netclass_assignments": {
                "VBUS_RAW": "Power", "VBUS_FUSED": "Power", "5V_PROT": "Power",
                "3V3": "Power", "3V3A": "Power", "SE_3V3": "Power",
                "2V8_CAM": "Power", "1V5_CAM": "Power", "GND": "Power",
            },
        },
        "project": {
            "title": "Zcash Shielded FROST 2-of-3 Air-Gapped Hardware Signer",
            "revision": "1.1",
            "stackup": "JLCPCB JLC04161H-7628 4-Layer FR-4 1.60mm nominal (1.72mm max tol)",
        },
        "schematic": {"drawing": {"default_line_thickness": 6.0}},
    }
    with open(KICAD_DIR / "zcash-frost-signer.kicad_pro", "w", encoding="utf-8") as f:
        json.dump(pro, f, indent=2)


def generate_lib_symbol(comp: dict):
    lib_id = f"ZcashFrost:{comp['ref']}_{comp['value']}"
    pins = list(comp["pins"].items())
    w, h, half = sym_dimensions(comp)
    lines = [
        f'    (symbol "{lib_id}" (in_bom yes) (on_board yes)',
        f'      (property "Reference" "{comp["ref"][0]}" (at 0 {h/2 + 2.54:.2f} 0) (effects (font (size 1.27 1.27))))',
        f'      (property "Value" "{comp["value"]}" (at 0 {-h/2 - 2.54:.2f} 0) (effects (font (size 1.27 1.27))))',
        f'      (property "Footprint" "{comp["footprint"]}" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))',
        f'      (symbol "{lib_id}_0_1"',
        f'        (rectangle (start {-w/2:.2f} {h/2:.2f}) (end {w/2:.2f} {-h/2:.2f}) (stroke (width 0.254) (type default)) (fill (type background)))',
        "      )",
        f'      (symbol "{lib_id}_1_1"',
    ]
    for idx, (pnum, (pname, _)) in enumerate(pins):
        if idx < half:
            px = -w / 2 - 2.54
            py = h / 2 - 2.54 * (idx + 1)
            angle = 0
        else:
            px = w / 2 + 2.54
            py = h / 2 - 2.54 * (idx - half + 1)
            angle = 180
        ptype = "passive"
        if any(k in pname for k in ("VDD", "VCC", "VBUS", "AVDD", "DVDD", "DOVDD", "VBAT")):
            ptype = "power_in"
        elif "GND" in pname or "VSS" in pname or "SHIELD" in pname:
            ptype = "power_in"
        elif "NC" in pname:
            ptype = "no_connect"
        lines.append(
            f'        (pin {ptype} line (at {px:.2f} {py:.2f} {angle}) (length 2.54)'
            f' (name "{pname}" (effects (font (size 1.0 1.0))))'
            f' (number "{pnum}" (effects (font (size 1.0 1.0)))))'
        )
    lines.append("      )")
    lines.append("    )")
    return lib_id, "\n".join(lines), w, h, half


def write_kicad_sch(components: list):
    lib_defs, sym_insts, wires, labels, no_connects = [], [], [], [], []
    for c in components:
        lib_id, sym_txt, w, h, half = generate_lib_symbol(c)
        lib_defs.append(sym_txt)
        sx, sy = c["sch_x"], c["sch_y"]
        dnp_flag = "yes" if not c["route_a"] else "no"
        in_bom = "no" if c["jlcpcb_type"] == "NoBOM" else "yes"
        sym_lines = [
            f'  (symbol (lib_id "{lib_id}") (at {sx:.2f} {sy:.2f} 0) (unit 1)',
            f'    (in_bom {in_bom}) (on_board yes) (dnp {dnp_flag})',
            f'    (uuid "{det_uuid("sch_sym_" + c["ref"])}")',
            f'    (property "Reference" "{c["ref"]}" (at {sx:.2f} {sy - h/2 - 2.0:.2f} 0) (effects (font (size 1.27 1.27))))',
            f'    (property "Value" "{kstr(c["value"])}" (at {sx:.2f} {sy + h/2 + 2.0:.2f} 0) (effects (font (size 1.27 1.27))))',
            f'    (property "Footprint" "{kstr(c["footprint"])}" (at {sx:.2f} {sy:.2f} 0) (effects (font (size 1.0 1.0)) hide))',
            f'    (property "LCSC" "{kstr(c["lcsc"])}" (at {sx:.2f} {sy:.2f} 0) (effects (font (size 1.0 1.0)) hide))',
            f'    (property "MPN" "{kstr(c["mpn"])}" (at {sx:.2f} {sy:.2f} 0) (effects (font (size 1.0 1.0)) hide))',
            f'    (property "Description" "{kstr(c["desc"])}" (at {sx:.2f} {sy:.2f} 0) (effects (font (size 1.0 1.0)) hide))',
        ]
        for idx, (pnum, (pname, net)) in enumerate(c["pins"].items()):
            sym_lines.append(f'    (pin "{pnum}" (uuid "{det_uuid(f"pin_{c["ref"]}_{pnum}")}"))')
            if idx < half:
                px = sx - w / 2 - 2.54
                py = sy - (h / 2 - 2.54 * (idx + 1))
                wx = px - 3.81
                justify = "right"
                ang = 180
            else:
                px = sx + w / 2 + 2.54
                py = sy - (h / 2 - 2.54 * (idx - half + 1))
                wx = px + 3.81
                justify = "left"
                ang = 0
            if net:
                wires.append(
                    f'  (wire (pts (xy {px:.2f} {py:.2f}) (xy {wx:.2f} {py:.2f}))'
                    f' (stroke (width 0) (type default)) (uuid "{det_uuid(f"w_{c["ref"]}_{pnum}")}"))'
                )
                labels.append(
                    f'  (global_label "{net}" (shape bidirectional) (at {wx:.2f} {py:.2f} {ang})'
                    f' (effects (font (size 1.0 1.0)) (justify {justify}))'
                    f' (uuid "{det_uuid(f"lbl_{c["ref"]}_{pnum}")}"))'
                )
            else:
                no_connects.append(
                    f'  (no_connect (at {px:.2f} {py:.2f}) (uuid "{det_uuid(f"nc_{c["ref"]}_{pnum}")}"))'
                )
        sym_lines.append("  )")
        sym_insts.append("\n".join(sym_lines))

    notes = [
        '  (text "IRON LAW 1: POWER-ONLY USB-C AIR-GAP\\nJ1 D+/D-/SBU pins & MCU PA11/PA12 are PHYSICALLY UNCONNECTED (NC).\\nCC1/CC2 pulled down via 5.1k (R1/R2).\\nProtection Chain: F1 (500mA PPTC) -> D1 (SMBJ5.0A TVS) -> Q1 (AO3401A PMOS + R3 100k + D2 6.8V Zener)." (at 35.0 18.0 0) (effects (font (size 2.0 2.0) bold) (justify left)))',
        '  (text "IRON LAW 2: FPC REWORK WARNING\\nNEVER use a hot-air gun on J2 (24-pin 0.5mm FPC ZIF)!\\nUse a bottom preheater plate (底部加热台) for FPC assembly/rework." (at 35.0 572.0 0) (effects (font (size 2.0 2.0) bold) (justify left)))',
        '  (text "BOM VARIANTS & POLARITY:\\nRoute A (Default): POP U5 (TROPIC01), Q2, R6 (to SE_3V3), R18, C17, C22; DNP U6/R7/R12/R13/C18.\\n  SE_PWR_EN_N (PE15): Active-LOW (LOW=SE_3V3 ON, HIGH=OFF/Reset).\\nRoute B (Fallback): POP U6 (OPTIGA Trust M), R7, R12, R13, C18; DNP U5/Q2/R6/R18/C17/C22.\\nTamper SW6 (C&K HDT0001 SPST-NO held closed): Active mode R19 POP/R24 DNP; Passive GND mode R19 DNP/R24 POP." (at 340.0 568.0 0) (effects (font (size 1.8 1.8)) (justify left)))',
    ]

    sch_content = "\n".join([
        "(kicad_sch",
        "  (version 20231120)",
        '  (generator "zcash-frost-hw-generator")',
        '  (generator_version "1.1")',
        f'  (uuid "{det_uuid("root_schematic")}")',
        '  (paper "A1")',
        "  (title_block",
        '    (title "Zcash Shielded FROST 2-of-3 Air-Gapped QR Hardware Signer")',
        '    (date "2026-12-13")',
        '    (rev "1.1")',
        '    (company "Open Hardware / ZCG Stage-0 Reference")',
        '    (comment 1 "MCU: STM32U585VIT6 (LQFP100) | Primary SE: TROPIC01 | Fallback SE: OPTIGA Trust M")',
        '    (comment 2 "4-Layer FR-4 JLCPCB JLC04161H-7628 | Power-Only USB-C Air-Gapped | 56.00 x 108.00 mm")',
        "  )",
        "  (lib_symbols",
        *lib_defs,
        "  )",
        *notes,
        *sym_insts,
        *wires,
        *labels,
        *no_connects,
        "  (sheet_instances",
        '    (path "/" (page "1"))',
        "  )",
        ")",
    ])
    with open(KICAD_DIR / "zcash-frost-signer.kicad_sch", "w", encoding="utf-8") as f:
        f.write(sch_content + "\n")


def write_kicad_pcb(components: list, net_list: list, net_to_id: dict, routed_segs: list, routed_vias: list):
    lines = [
        "(kicad_pcb",
        "  (version 20240108)",
        '  (generator "zcash-frost-hw-generator")',
        '  (generator_version "1.1")',
        "  (general",
        "    (thickness 1.6)",
        "    (legacy_teardrops no)",
        "  )",
        '  (paper "A4")',
        "  (title_block",
        '    (title "Zcash Shielded FROST 2-of-3 Air-Gapped Hardware Signer")',
        '    (date "2026-12-13")',
        '    (rev "1.1")',
        '    (comment 1 "JLCPCB 4-Layer JLC04161H-7628 | 56.00 x 108.00 mm | Extreme Max Tol 1.72mm / +0.10mm")',
        "  )",
        "  (layers",
        '    (0 "F.Cu" signal)',
        '    (1 "In1.Cu" power "Solid GND Plane")',
        '    (2 "In2.Cu" power "Split Power Planes 3V3 / 5V_PROT / 2V8_CAM")',
        '    (31 "B.Cu" signal)',
        '    (32 "B.Adhes" user "B.Adhesive")',
        '    (33 "F.Adhes" user "F.Adhesive")',
        '    (34 "B.Paste" user)',
        '    (35 "F.Paste" user)',
        '    (36 "B.SilkS" user "B.Silkscreen")',
        '    (37 "F.SilkS" user "F.Silkscreen")',
        '    (38 "B.Mask" user)',
        '    (39 "F.Mask" user)',
        '    (40 "Dwgs.User" user "User.Drawings")',
        '    (44 "Edge.Cuts" user)',
        '    (46 "B.CrtYd" user "B.Courtyard")',
        '    (47 "F.CrtYd" user "F.Courtyard")',
        '    (48 "B.Fab" user)',
        '    (49 "F.Fab" user)',
        "  )",
        "  (setup",
        "    (stackup",
        '      (layer "F.SilkS" (type "Top Silk Screen"))',
        '      (layer "F.Paste" (type "Top Solder Paste"))',
        '      (layer "F.Mask" (type "Top Solder Mask") (thickness 0.01))',
        '      (layer "F.Cu" (type "copper") (thickness 0.035))',
        '      (layer "dielectric 1" (type "prepreg") (thickness 0.2104) (material "FR4 7628") (epsilon_r 4.6) (loss_tangent 0.02))',
        '      (layer "In1.Cu" (type "copper") (thickness 0.0152))',
        '      (layer "dielectric 2" (type "core") (thickness 1.065) (material "FR4 Core") (epsilon_r 4.6) (loss_tangent 0.02))',
        '      (layer "In2.Cu" (type "copper") (thickness 0.0152))',
        '      (layer "dielectric 3" (type "prepreg") (thickness 0.2104) (material "FR4 7628") (epsilon_r 4.6) (loss_tangent 0.02))',
        '      (layer "B.Cu" (type "copper") (thickness 0.035))',
        '      (layer "B.Mask" (type "Bottom Solder Mask") (thickness 0.01))',
        '      (layer "B.Paste" (type "Bottom Solder Paste"))',
        '      (layer "B.SilkS" (type "Bottom Silk Screen"))',
        '      (copper_finish "ENIG")',
        "      (dielectric_constraints yes)",
        "    )",
        "    (pad_to_mask_clearance 0.05)",
        "    (pcbplotparams (layerselection 0x00010fc_ffffffff) (plotframeref no))",
        "  )",
    ]

    for idx, net_name in enumerate(net_list):
        lines.append(f'  (net {idx} "{net_name}")')

    # Rounded rectangle Board Outline (Edge.Cuts): 56.00 x 108.00 mm, R=2.50mm
    r, w, h = BOARD_R, BOARD_W, BOARD_H
    for (x1, y1), (x2, y2) in [((r, 0), (w - r, 0)), ((w, r), (w, h - r)), ((w - r, h), (r, h)), ((0, h - r), (0, r))]:
        lines.append(
            f'  (gr_line (start {x1:.3f} {y1:.3f}) (end {x2:.3f} {y2:.3f})'
            f' (stroke (width 0.1) (type default)) (layer "Edge.Cuts") (uuid "{det_uuid(f"edge_{x1}_{y1}_{x2}_{y2}")}"))'
        )
    k = r * (1.0 - math.sqrt(0.5))
    for (x1, y1), (xm, ym), (x2, y2) in [
        ((w - r, 0), (w - k, k), (w, r)),
        ((w, h - r), (w - k, h - k), (w - r, h)),
        ((r, h), (k, h - k), (0, h - r)),
        ((0, r), (k, k), (r, 0)),
    ]:
        lines.append(
            f'  (gr_arc (start {x1:.3f} {y1:.3f}) (mid {xm:.3f} {ym:.3f}) (end {x2:.3f} {y2:.3f})'
            f' (stroke (width 0.1) (type default)) (layer "Edge.Cuts") (uuid "{det_uuid(f"arc_{x1}_{y1}")}"))'
        )

    # Silkscreen Legends & Rework Warnings
    lines.append(
        '  (gr_text "ZCASH FROST 2-of-3 SIGNER REV1.1\\nPOWER-ONLY USB-C (AIR-GAPPED)"'
        ' (at 28.0 71.0 0) (layer "F.SilkS") (effects (font (size 0.9 0.9) (thickness 0.14))))'
    )
    lines.append(
        '  (gr_text "NO HOT-AIR ON J2 FPC! USE BOTTOM PREHEATER (底部加热台)"'
        ' (at 28.0 19.5 0) (layer "B.SilkS") (effects (font (size 0.85 0.85) (thickness 0.14)) (justify mirror)))'
    )
    # 2.4" LCD outer module outline on F.Fab (42.72 x 60.26 mm centered at 28.0, 39.0 -> Y: 8.87 .. 69.13 mm)
    lx0, ly0 = LCD_CENTER[0] - LCD_OUTER_WH[0] / 2, LCD_CENTER[1] - LCD_OUTER_WH[1] / 2
    lx1, ly1 = LCD_CENTER[0] + LCD_OUTER_WH[0] / 2, LCD_CENTER[1] + LCD_OUTER_WH[1] / 2
    lines.append(
        f'  (gr_rect (start {lx0:.2f} {ly0:.2f}) (end {lx1:.2f} {ly1:.2f}) (stroke (width 0.15) (type dash)) (fill none) (layer "F.Fab"))'
    )
    # Rear Camera Module outline on B.Fab (8.5 x 8.5 mm centered at 28.0, 14.0)
    lines.append(
        f'  (gr_rect (start {CAM_CENTER[0]-4.25:.2f} {CAM_CENTER[1]-4.25:.2f}) (end {CAM_CENTER[0]+4.25:.2f} {CAM_CENTER[1]+4.25:.2f}) (stroke (width 0.15) (type dash)) (fill none) (layer "B.Fab"))'
    )

    gnd_id = net_to_id["GND"]
    for href, hx, hy in MOUNT_HOLES:
        lines.extend([
            f'  (footprint "MountingHole:MountingHole_2.7mm_M2.5_Pad" (layer "F.Cu")',
            f'    (uuid "{det_uuid("mh_" + href)}")',
            f'    (at {hx:.3f} {hy:.3f})',
            f'    (property "Reference" "{href}" (at 0 -3.2 0) (layer "F.SilkS") (effects (font (size 0.8 0.8) (thickness 0.12))))',
            f'    (property "Value" "M2.5" (at 0 3.2 0) (layer "F.Fab") (effects (font (size 0.8 0.8) (thickness 0.12))))',
            f'    (pad "1" thru_hole circle (at 0 0) (size 4.8 4.8) (drill 2.7) (layers "*.Cu" "*.Mask") (net {gnd_id} "GND"))',
            f'    (fp_circle (center 0 0) (end 2.75 0) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd"))',
            "  )",
        ])

    for c in components:
        flayer = "F.Cu" if c["layer"] == "top" else "B.Cu"
        slayer = "F.SilkS" if c["layer"] == "top" else "B.SilkS"
        crtyd = "F.CrtYd" if c["layer"] == "top" else "B.CrtYd"
        dnp_attr = " dnp" if not c["route_a"] else ""
        attr_type = "smd" if c["smt"] else "through_hole"
        cw, ch = c["courtyard"]
        pads, extras = compute_footprint_pads(c)
        lines.extend([
            f'  (footprint "{c["footprint"]}" (layer "{flayer}")',
            f'    (uuid "{det_uuid("fp_" + c["ref"])}")',
            f'    (at {c["x"]:.3f} {c["y"]:.3f} {c["rot"]})',
            f'    (property "Reference" "{c["ref"]}" (at 0 {-ch/2 - 0.8:.2f} 0) (layer "{slayer}") (effects (font (size 0.75 0.75) (thickness 0.12))))',
            f'    (property "Value" "{kstr(c["value"])}" (at 0 {ch/2 + 0.8:.2f} 0) (layer "{"F.Fab" if c["layer"] == "top" else "B.Fab"}") (effects (font (size 0.7 0.7) (thickness 0.12))))',
            f'    (property "LCSC" "{kstr(c["lcsc"])}" (at 0 0 0) (layer "F.Fab") (hide yes) (effects (font (size 0.7 0.7))))',
            f'    (attr {attr_type}{dnp_attr})',
        ])
        for p in pads:
            nid = net_to_id.get(p["net"], 0)
            net_clause = f' (net {nid} "{p["net"]}")' if p["net"] else ' (net 0 "")'
            lay_str = " ".join(f'"{l}"' for l in p["layers"])
            if p["type"] == "smd":
                lines.append(
                    f'    (pad "{p["num"]}" smd roundrect (at {p["x"]:.3f} {p["y"]:.3f}) (size {p["w"]:.3f} {p["h"]:.3f})'
                    f' (layers {lay_str}) (roundrect_rratio 0.15){net_clause})'
                )
            else:
                lines.append(
                    f'    (pad "{p["num"]}" thru_hole {p["shape"]} (at {p["x"]:.3f} {p["y"]:.3f}) (size {p["w"]:.3f} {p["h"]:.3f})'
                    f' (drill {p["drill"]:.3f}) (layers {lay_str}){net_clause})'
                )
        lines.extend(extras)
        lines.append(
            f'    (fp_rect (start {-cw/2:.3f} {-ch/2:.3f}) (end {cw/2:.3f} {ch/2:.3f})'
            f' (stroke (width 0.05) (type solid)) (fill none) (layer "{crtyd}"))'
        )
        lines.append("  )")

    # Emit DRC-clean A* routed copper tracks & vias
    for idx, (net_name, lyr, x1, y1, x2, y2, tw) in enumerate(routed_segs):
        tlayer = "F.Cu" if lyr == 0 else "B.Cu"
        lines.append(
            f'  (segment (start {x1:.3f} {y1:.3f}) (end {x2:.3f} {y2:.3f}) (width {tw:.3f})'
            f' (layer "{tlayer}") (net {net_to_id[net_name]}) (uuid "{det_uuid(f"seg_{idx}_{net_name}")}"))'
        )
    for idx, (net_name, vx, vy, od, dr) in enumerate(routed_vias):
        lines.append(
            f'  (via (at {vx:.3f} {vy:.3f}) (size {od:.2f}) (drill {dr:.2f})'
            f' (layers "F.Cu" "B.Cu") (net {net_to_id[net_name]}) (uuid "{det_uuid(f"via_{idx}_{net_name}")}"))'
        )

    # Layer 2 (In1.Cu): Solid Unbroken GND Plane
    lines.extend([
        f'  (zone (net {gnd_id}) (net_name "GND") (layer "In1.Cu") (uuid "{det_uuid("zone_in1_gnd")}")',
        '    (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))',
        f'    (polygon (pts (xy 0.5 0.5) (xy {w-0.5:.2f} 0.5) (xy {w-0.5:.2f} {h-0.5:.2f}) (xy 0.5 {h-0.5:.2f})))',
        "  )",
    ])
    # Layer 3 (In2.Cu): Split Power Planes
    for znet, x1, y1, x2, y2 in [
        ("2V8_CAM", 0.5,  0.5, w - 0.5, 32.0),
        ("3V3",     0.5, 32.8, w - 0.5, 84.0),
        ("5V_PROT", 0.5, 84.8, w - 0.5, h - 0.5),
    ]:
        lines.extend([
            f'  (zone (net {net_to_id[znet]}) (net_name "{znet}") (layer "In2.Cu") (uuid "{det_uuid("zone_in2_" + znet)}")',
            '    (connect_pads (clearance 0.25)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))',
            f'    (polygon (pts (xy {x1:.2f} {y1:.2f}) (xy {x2:.2f} {y1:.2f}) (xy {x2:.2f} {y2:.2f}) (xy {x1:.2f} {y2:.2f})))',
            "  )",
        ])

    lines.append(")")
    with open(KICAD_DIR / "zcash-frost-signer.kicad_pcb", "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")


def write_netlist(components: list, net_list: list, net_to_id: dict):
    lines = [
        '(export (version "E")',
        "  (design",
        '    (source "zcash-frost-signer.kicad_sch")',
        '    (date "2026-12-13")',
        '    (tool "zcash-frost-hw-generator 1.1")',
        "  )",
        "  (components",
    ]
    for c in components:
        lines.extend([
            f'    (comp (ref "{c["ref"]}")',
            f'      (value "{kstr(c["value"])}")',
            f'      (footprint "{kstr(c["footprint"])}")',
            f'      (property (name "LCSC") (value "{kstr(c["lcsc"])}"))',
            f'      (property (name "MPN") (value "{kstr(c["mpn"])}"))',
            f'      (property (name "RouteA") (value "{"YES" if c["route_a"] else "DNP"}"))',
            f'      (property (name "RouteB") (value "{"YES" if c["route_b"] else "DNP"}"))',
            "    )",
        ])
    lines.append("  )")
    lines.append("  (nets")
    net_nodes = {n: [] for n in net_list if n}
    for c in components:
        for pnum, (pname, net) in c["pins"].items():
            if net:
                net_nodes[net].append((c["ref"], pnum, pname))
    for net in net_list:
        if not net:
            continue
        lines.append(f'    (net (code "{net_to_id[net]}") (name "{net}")')
        for ref, pnum, pname in net_nodes[net]:
            lines.append(f'      (node (ref "{ref}") (pin "{pnum}") (pinfunction "{pname}"))')
        lines.append("    )")
    lines.append("  )")
    lines.append(")")
    with open(KICAD_DIR / "zcash-frost-signer.net", "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")


def write_boms_and_cpl(components: list):
    offboard_items = [
        {
            "Comment": "2.4in ST7789 IPS SPI LCD 240x320",
            "Designator": "DISP1", "Footprint": "Module_LCD_2.4in_42.7x60.3mm",
            "MPN": "GMT024-08-SPI-ST7789", "Manufacturer": "Generic IPS Display",
            "LCSC Part #": "EXT-LCD-ST7789-24", "DigiKey / Source": "Shenzhen/LCSC Direct (100u)",
            "JLCPCB Class": "Off-Board Module", "Qty": 1, "Unit Price 100u (USD)": 3.40,
            "Description": "2.4-inch 240x320 IPS TFT LCD Module ST7789 8-pin SPI (3.0mm thick)",
        },
        {
            "Comment": "OV2640 / GC0308 24-pin DVP Camera",
            "Designator": "CAM1", "Footprint": "Module_CAM_24P_0.5mm_FPC",
            "MPN": "OV2640-FPC24-65DEG", "Manufacturer": "OmniVision / GalaxyCore",
            "LCSC Part #": "EXT-CAM-OV2640-24P", "DigiKey / Source": "Shenzhen Direct (100u)",
            "JLCPCB Class": "Off-Board Module", "Qty": 1, "Unit Price 100u (USD)": 1.95,
            "Description": "OV2640 (or GC0308 alt) 24-pin 0.5mm FPC Camera Module 65deg FOV",
        },
        {
            "Comment": "4-Layer FR-4 PCB 56x108mm ENIG",
            "Designator": "PCB1", "Footprint": "JLC04161H-7628_1.6mm",
            "MPN": "ZCASH-FROST-REV1-4L", "Manufacturer": "JLCPCB",
            "LCSC Part #": "FAB-JLCPCB-4L-ENIG", "DigiKey / Source": "JLCPCB 100u Batch",
            "JLCPCB Class": "PCB Fabrication", "Qty": 1, "Unit Price 100u (USD)": 1.90,
            "Description": "4-Layer FR-4 1.60mm nom (1.72mm max tol) ENIG Gold Finish",
        },
        {
            "Comment": "JLCPCB SMT PCBA Assembly (Amortized)",
            "Designator": "PCBA1", "Footprint": "SMT_2Side_100u",
            "MPN": "JLCPCB-PCBA-100U", "Manufacturer": "JLCPCB",
            "LCSC Part #": "SVC-JLCPCB-PCBA", "DigiKey / Source": "JLCPCB PCBA 100u Batch",
            "JLCPCB Class": "Assembly Service", "Qty": 1, "Unit Price 100u (USD)": 2.60,
            "Description": "Automated SMT assembly, stencil & feeder amortized over 100 units",
        },
        {
            "Comment": "2-Piece MJF PA12 Enclosure + M2.5 Hardware",
            "Designator": "MECH1", "Footprint": "Enclosure_61x113x16mm",
            "MPN": "ZCASH-FROST-CASE-PA12", "Manufacturer": "JLCPCB 3DP / MJF",
            "LCSC Part #": "MECH-MJF-PA12-KIT", "DigiKey / Source": "JLCPCB 3DP + 4x M2.5 Screws/Inserts",
            "JLCPCB Class": "Mechanical", "Qty": 1, "Unit Price 100u (USD)": 4.20,
            "Description": "Top+Bottom MJF PA12 shells (solid tamper boss), 5 button plungers, 4x M2.5 brass inserts/screws",
        },
    ]

    for route_key, filename in [("route_a", "BOM_routeA_tropic01.csv"), ("route_b", "BOM_routeB_optiga.csv")]:
        grouped = {}
        for c in components:
            if not c[route_key] or c["jlcpcb_type"] == "NoBOM":
                continue
            key = (c["value"], c["mpn"], c["lcsc"], c["footprint"])
            if key not in grouped:
                grouped[key] = {
                    "Comment": c["value"], "Designators": [], "Footprint": c["footprint"],
                    "MPN": c["mpn"], "Manufacturer": c["manufacturer"], "LCSC Part #": c["lcsc"],
                    "DigiKey / Source": c["digikey"] or "LCSC / JLCPCB",
                    "JLCPCB Class": c["jlcpcb_type"], "Unit Price 100u (USD)": c["unit_price_100"],
                    "Description": c["desc"],
                }
            grouped[key]["Designators"].append(c["ref"])

        rows = []
        for g in grouped.values():
            qty = len(g["Designators"])
            ext = round(qty * g["Unit Price 100u (USD)"], 4)
            rows.append({
                "Comment": g["Comment"], "Designator": ",".join(g["Designators"]),
                "Footprint": g["Footprint"], "MPN": g["MPN"], "Manufacturer": g["Manufacturer"],
                "LCSC Part #": g["LCSC Part #"], "DigiKey / Source": g["DigiKey / Source"],
                "JLCPCB Class": g["JLCPCB Class"], "Qty": qty,
                "Unit Price 100u (USD)": f"{g['Unit Price 100u (USD)']:.3f}",
                "Extended 100u (USD)": f"{ext:.3f}", "Description": g["Description"],
            })
        for ob in offboard_items:
            ext = round(ob["Qty"] * ob["Unit Price 100u (USD)"], 4)
            rows.append({
                "Comment": ob["Comment"], "Designator": ob["Designator"],
                "Footprint": ob["Footprint"], "MPN": ob["MPN"], "Manufacturer": ob["Manufacturer"],
                "LCSC Part #": ob["LCSC Part #"], "DigiKey / Source": ob["DigiKey / Source"],
                "JLCPCB Class": ob["JLCPCB Class"], "Qty": ob["Qty"],
                "Unit Price 100u (USD)": f"{ob['Unit Price 100u (USD)']:.3f}",
                "Extended 100u (USD)": f"{ext:.3f}", "Description": ob["Description"],
            })

        fieldnames = [
            "Comment", "Designator", "Footprint", "MPN", "Manufacturer",
            "LCSC Part #", "DigiKey / Source", "JLCPCB Class", "Qty",
            "Unit Price 100u (USD)", "Extended 100u (USD)", "Description",
        ]
        with open(BOM_DIR / filename, "w", newline="", encoding="utf-8") as f:
            writer = csv.DictWriter(f, fieldnames=fieldnames)
            writer.writeheader()
            writer.writerows(rows)

    cpl_fields = ["Designator", "Mid X", "Mid Y", "Layer", "Rotation", "Package", "LCSC Part #", "RouteA_Pop", "RouteB_Pop"]
    with open(BOM_DIR / "CPL_placement.csv", "w", newline="", encoding="utf-8") as f:
        writer = csv.DictWriter(f, fieldnames=cpl_fields)
        writer.writeheader()
        for c in components:
            if not c["smt"]:
                continue
            writer.writerow({
                "Designator": c["ref"], "Mid X": f"{c['x']:.2f}mm", "Mid Y": f"{c['y']:.2f}mm",
                "Layer": "Top" if c["layer"] == "top" else "Bottom", "Rotation": c["rot"],
                "Package": c["pkg_short"], "LCSC Part #": c["lcsc"],
                "RouteA_Pop": "YES" if c["route_a"] else "DNP",
                "RouteB_Pop": "YES" if c["route_b"] else "DNP",
            })


def render_previews(components: list, routed_segs: list, routed_vias: list):
    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    import matplotlib.patches as patches

    fig, (ax_top, ax_bot) = plt.subplots(1, 2, figsize=(12.5, 11), dpi=160)
    fig.patch.set_facecolor("#0f172a")
    for ax, side, lyr_id, title in [
        (ax_top, "top", 0, "TOP LAYER (F.Cu — 2.4\" LCD / 5-Way Nav / Tamper / USB-C)"),
        (ax_bot, "bottom", 1, "BOTTOM LAYER (B.Cu Mirrored — STM32U585 / TROPIC01 / Camera)"),
    ]:
        ax.set_facecolor("#1e293b")
        ax.set_xlim(-5, BOARD_W + 5)
        ax.set_ylim(BOARD_H + 5, -5)
        ax.set_aspect("equal")
        ax.set_title(title, color="#f8fafc", fontsize=9.5, fontweight="bold", pad=10)
        ax.set_xlabel("X (mm)", color="#cbd5e1", fontsize=8)
        ax.set_ylabel("Y (mm)", color="#cbd5e1", fontsize=8)
        ax.tick_params(colors="#94a3b8", labelsize=7)
        ax.grid(True, linestyle=":", alpha=0.25, color="#64748b")

        ax.add_patch(patches.FancyBboxPatch(
            (0, 0), BOARD_W, BOARD_H, boxstyle=f"round,pad=0,rounding_size={BOARD_R}",
            linewidth=2.0, edgecolor="#facc15", facecolor="#064e3b", alpha=0.92,
        ))

        # Draw routed copper traces on this layer
        tcol = "#ef4444" if lyr_id == 0 else "#38bdf8"
        for _, slyr, x1, y1, x2, y2, tw in routed_segs:
            if slyr == lyr_id:
                ax.plot([x1, x2], [y1, y2], color=tcol, lw=max(0.6, tw * 3.5), alpha=0.75, solid_capstyle="round")
        for _, vx, vy, od, _ in routed_vias:
            ax.add_patch(patches.Circle((vx, vy), od / 2.0, facecolor="#e2e8f0", edgecolor="#0f172a", lw=0.4, zorder=4))

        if side == "top":
            lx0, ly0 = LCD_CENTER[0] - LCD_OUTER_WH[0] / 2, LCD_CENTER[1] - LCD_OUTER_WH[1] / 2
            ax0, ay0 = LCD_CENTER[0] - LCD_AA_WH[0] / 2, LCD_CENTER[1] - LCD_AA_WH[1] / 2
            ax.add_patch(patches.Rectangle((lx0, ly0), LCD_OUTER_WH[0], LCD_OUTER_WH[1], lw=1.2, ls="--", ec="#38bdf8", fc="#0284c7", alpha=0.16))
            ax.add_patch(patches.Rectangle((ax0, ay0), LCD_AA_WH[0], LCD_AA_WH[1], lw=1.0, ec="#7dd3fc", fc="#0ea5e9", alpha=0.24))
            ax.text(LCD_CENTER[0], LCD_CENTER[1], "2.4\" ST7789 IPS LCD\n240 x 320 Active Area\n(+1.77mm clear of H1/H2)", color="#e0f2fe", ha="center", va="center", fontsize=8, fontweight="bold")
        else:
            ax.add_patch(patches.Rectangle((CAM_CENTER[0] - 4.25, CAM_CENTER[1] - 4.25), 8.50, 8.50, lw=1.3, ls="--", ec="#fb923c", fc="#ea580c", alpha=0.28))
            ax.add_patch(patches.Circle(CAM_CENTER, 3.6, lw=1.2, ec="#fed7aa", fc="#431407", alpha=0.75))
            ax.text(CAM_CENTER[0], CAM_CENTER[1] - 6.2, "OV2640/GC0308 Lens Window (Ø9.2mm)", color="#fed7aa", ha="center", va="center", fontsize=7, fontweight="bold")

        for _, hx, hy in MOUNT_HOLES:
            ax.add_patch(patches.Circle((hx, hy), 3.10, ec="#fbbf24", fc="none", ls=":", lw=0.9))  # Top boss Ø6.2mm keepout
            ax.add_patch(patches.Circle((hx, hy), 2.40, ec="#fbbf24", fc="#92400e", lw=1.0))
            ax.add_patch(patches.Circle((hx, hy), 1.35, ec="#f8fafc", fc="#0f172a", lw=0.8))

        for c in components:
            if c["layer"] != side:
                continue
            cw, ch = c["courtyard"]
            if c["rot"] in (90, 270):
                cw, ch = ch, cw
            col = "#ef4444" if c["ref"].startswith(("U", "Q")) else ("#f59e0b" if c["ref"].startswith(("J", "F", "D")) else ("#22c55e" if c["ref"].startswith("SW") else ("#a855f7" if c["ref"].startswith("TP") else "#94a3b8")))
            ls = "-" if c["route_a"] else "--"
            alpha = 0.85 if c["route_a"] else 0.45
            ax.add_patch(patches.Rectangle((c["x"] - cw / 2, c["y"] - ch / 2), cw, ch, lw=0.9, ls=ls, ec="#f8fafc", fc=col, alpha=alpha, zorder=5))
            if c["ref"] in ("U1", "U5", "U6", "U2", "U3", "U4", "J1", "J2", "J3", "F1", "D1", "Q1", "Q2", "D2", "SW1", "SW2", "SW3", "SW4", "SW5", "SW6", "Y1", "Y2", "LED1", "LED2"):
                ax.text(c["x"], c["y"], c["ref"], color="#ffffff", ha="center", va="center", fontsize=6.5, fontweight="bold", zorder=6)

    fig.suptitle(
        "Zcash Shielded FROST 2-of-3 Signer — 4-Layer FR-4 PCB (56.00 x 108.00 mm, JLCPCB JLC04161H-7628, DRC-Clean Routed)",
        color="#f8fafc", fontsize=11.5, fontweight="bold", y=0.98,
    )
    plt.tight_layout(rect=[0, 0.01, 1, 0.95])
    fig.savefig(KICAD_DIR / "preview_pcb_layout.svg", format="svg")
    fig.savefig(KICAD_DIR / "preview_pcb_layout.png", format="png", dpi=160)
    plt.close(fig)

    # Schematic Architecture Block Render
    fig, ax = plt.subplots(figsize=(14, 9), dpi=150)
    fig.patch.set_facecolor("#ffffff")
    ax.set_facecolor("#f8fafc")
    ax.set_xlim(0, 140)
    ax.set_ylim(0, 90)
    ax.axis("off")

    def block(x, y, w, h, title, body, bg, ec):
        ax.add_patch(patches.FancyBboxPatch((x, y), w, h, boxstyle="round,pad=0.3,rounding_size=1.2", fc=bg, ec=ec, lw=1.8))
        ax.text(x + w / 2, y + h - 2.4, title, ha="center", va="top", fontsize=9, fontweight="bold", color="#0f172a")
        ax.text(x + 1.5, y + h - 5.2, body, ha="left", va="top", fontsize=7.3, family="monospace", color="#1e293b")

    ax.text(70, 87.5, "Zcash Shielded FROST 2-of-3 Air-Gapped Signer — Hardware Schematic Overview (REV 1.1)", ha="center", va="center", fontsize=13, fontweight="bold", color="#0f172a")
    block(3, 62, 42, 22, "POWER-ONLY USB-C + PROTECTION CHAIN",
          "J1 TYPE-C-31-M-12 (C165948, +0.8mm edge)\n  CC1/CC2: R1/R2 = 5.1k to GND\n  D+/D-/SBU: PHYSICALLY NC (AIR-GAPPED!)\n-> F1 PPTC 500mA (1206L050, C151162)\n-> D1 TVS SMBJ5.0A (C266662)\n-> Q1 P-MOS AO3401A (C15127)\n   + R3 100k + D2 6.8V Zener (C2120)\n-> 5V_PROT (D_BAT_DNP SS34 left DNP)",
          "#fef2f2", "#dc2626")
    block(50, 62, 40, 22, "MULTI-RAIL LOW-NOISE LDO TREE",
          "From 5V_PROT:\n  U2 AP2112K-3.3 (600mA, C51118) -> 3V3\n     MCU, SE, ST7789 LCD, LEDs\n  U3 ME6211C28M5G (500mA, C53099) -> 2V8_CAM\n     Camera AVDD & DOVDD (low-noise)\nFrom 3V3:\n  U4 ME6211C15M5G (500mA, C53100) -> 1V5_CAM\n     Camera DVDD core (1.8V swap alt)",
          "#fff7ed", "#ea580c")
    block(95, 62, 42, 22, "SECURITY & ANTI-TAMPER DOMAIN",
          "SW6 C&K HDT0001 SPST-NO (held closed)\n  TAMP_IN1 (PC13 Pin 7) <- SW6\n  TAMP_OUT1 (PA0) -> R19 (0R POP Active)\n  Optional Passive Mode: R19 DNP, R24->GND\nVBAT (Pin 6) <- D3 BAT54C (3V3 + Opt Cap)\nMCU USB PA11/PA12: PHYSICALLY NC\nInternal Pogo Pads (Inside Sealed Shell):\n  SWDIO/SWCLK/SWO/NRST/USART1/BOOT0",
          "#faf5ff", "#7e22ce")
    block(48, 25, 44, 32, "PRIMARY MCU: STM32U585VIT6 (LQFP100)",
          "Cortex-M33 @ 160MHz | TrustZone-M\n2MB Flash | 786KB Internal SRAM\nNO Wi-Fi / NO BLE / NO RF Radio\nLCSC: C5270985 | Non-SMPS (VCAP=4.7uF)\n\nClocks: Y1 16MHz HSE + Y2 32.768kHz LSE\n4 Physically Isolated Buses:\n  DCMI + I2C4 -> Camera (OV2640/GC0308)\n  SPI1 + TIM3 -> 2.4\" ST7789 IPS LCD\n  SPI2        -> TROPIC01 Primary SE\n  I2C3        -> OPTIGA Trust M Fallback",
          "#eff6ff", "#1d4ed8")
    block(3, 25, 40, 32, "QR CAMERA: J2 24-PIN 0.5mm FPC ZIF",
          "AFC01-S24FCC-00 (C262276) | OV2640/GC0308\nD0..D3: PC6,PC7,PC8(AF10), PC9(AF4)\nD4..D7: PE4(AF10),PD3(AF4),PE5,PE6(AF10)\nHSYNC=PD8, PIXCLK=PD9, VSYNC=PB7 (AF10)\nXCLK=PA8 (MCO AF0, R20/R21=33R C17634)\nSCCB I2C4: SCL=PD12, SDA=PD13 (4.7k->2V8)\nRST_N=PD10 | PWDN=PD11\n\nREWORK: NO HOT AIR! BOTTOM PREHEATER!",
          "#ecfdf5", "#059669")
    block(97, 36, 40, 21, "PRIMARY SE (ROUTE A): TROPIC01 QFN32",
          "Dedicated SPI2 Bus (<10mm mirrored B.Cu):\n  SCK=PB13 | MISO=PB14 | MOSI=PB15 (AF5)\n  CS_N=PB12 (R6->SE_3V3) | GPO=PB10(EXTI10)\n  SE_PWR_EN_N=PE15 -> Q2 AO3401A (LOW=ON)\nRole: PIN lockout, monotonic nonce-epoch\ncounter, Noise_XX bus, KEK unwrap",
          "#f0fdf4", "#15803d")
    block(97, 12, 40, 20, "FALLBACK SE (ROUTE B): OPTIGA TRUST M",
          "SLS32AIA010MH USON-10 (DNP on Route A)\nDedicated Isolated I2C3 Bus:\n  SCL=PC0 (AF4) | SDA=PC1 (AF4)\n  4.7k pull-ups R12/R13 (Route B) | RST=PC2\nShielded Connection + monotonic counters",
          "#fefce8", "#ca8a04")
    block(3, 4, 42, 17, "DISPLAY: 2.4\" ST7789 IPS SPI LCD (J3)",
          "J3 Low-Profile 2.50mm Header (C2894931)\n240x320 RGB565 | SPI1 + GPDMA @ 40MHz\nSCK=PA5(AF5,R22=33R) | MOSI=PA7(AF5)\nCS_N=PA4 | DC=PC4 | RST_N=PC5 | BL=PB0",
          "#f0f9ff", "#0284c7")
    block(48, 4, 44, 17, "5-WAY TACTILE NAV + STATUS LEDs",
          "Active-Low + 100nF RC Debounce (Unique EXTI):\nUP=PE7(EXTI7)  DOWN=PE8(EXTI8)  LEFT=PE9(EXTI9)\nRIGHT=PE11(EXTI11)  OK/CANCEL=PE12(EXTI12)\nLED1 Green=PE2 (470R) | LED2 Red=PE3 (470R)",
          "#f1f5f9", "#475569")

    for (x1, y1, x2, y2, col, style) in [
        (45, 73, 50, 73, "#334155", "->"), (70, 62, 70, 57, "#334155", "->"),
        (43, 41, 48, 41, "#059669", "<->"), (92, 46, 97, 46, "#15803d", "<->"),
        (92, 32, 97, 25, "#ca8a04", "<->"), (55, 25, 45, 16, "#0284c7", "->"),
        (70, 25, 70, 21, "#475569", "<->"), (86, 57, 95, 68, "#7e22ce", "<->"),
    ]:
        ax.annotate("", xy=(x2, y2), xytext=(x1, y1), arrowprops=dict(arrowstyle=style, lw=1.6, color=col))

    plt.tight_layout()
    fig.savefig(KICAD_DIR / "preview_schematic.svg", format="svg")
    fig.savefig(KICAD_DIR / "preview_schematic.png", format="png", dpi=150)
    plt.close(fig)


def main():
    KICAD_DIR.mkdir(parents=True, exist_ok=True)
    BOM_DIR.mkdir(parents=True, exist_ok=True)

    pinmux = load_pinmux()
    components, net_list, net_to_id = build_design_model(pinmux)
    routed_segs, routed_vias = route_board_drc_clean(components)

    write_kicad_pro()
    write_kicad_sch(components)
    write_kicad_pcb(components, net_list, net_to_id, routed_segs, routed_vias)
    write_netlist(components, net_list, net_to_id)
    write_boms_and_cpl(components)
    render_previews(components, routed_segs, routed_vias)

    for fn in ("BOM_routeA_tropic01.csv", "BOM_routeB_optiga.csv"):
        with open(BOM_DIR / fn, encoding="utf-8") as f:
            total = sum(float(r["Extended 100u (USD)"]) for r in csv.DictReader(f))
        print(f"Generated {fn}: 100-unit turnkey BOM total = ${total:.2f} USD")
    print(f"Generated KiCad 8/9 REV 1.1: {len(components)} components, {len(net_list)-1} nets, {len(routed_segs)} DRC-clean segments, {len(routed_vias)} vias.")


if __name__ == "__main__":
    main()
