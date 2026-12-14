#!/usr/bin/env python3
"""
Resolve and verify every BOM device against the live EasyEDA Pro V4 catalog
via typed `easyeda lib device get` / `easyeda lib search`, and emit:
  - hardware/easyeda/design_data/resolved_devices.json
  - hardware/easyeda/BOM_easyeda_pro.csv
"""

import csv
import json
import subprocess
import sys
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"
HW_DIR = EASYEDA_DIR.parent
PROJECT_NAME = "zcash-frost-hw-signer"
SYS_LIB = "0819f05c4eef4c71ace90d822a990e87"

# Curated verified deviceUuid map from live `lib by-lcsc` / `lib search` on JLCEDAPro 4.1.128
DEVICE_CATALOG = [
    # (key, lcsc, uuid, mpn, package_ref, route_a, route_b, qty_a, qty_b, unit_price, designators_all, desc)
    ("STM32U585VIT6",  "C5270985",    "9182551798934387a2e023d9217f58f7", "STM32U585VIT6",      "LQFP-100",     True,  True,  1, 1, 8.680, "U1",   "ARM Cortex-M33 MCU 160MHz 2MB Flash 786KB SRAM DCMI TAMP No-Radio"),
    ("TROPIC01",       "C9900253832", "708bccfd4dd44bf7b83ebb8e4d1f678c", "TROPIC01-QFN32",     "QFN-32 4x4",   True,  False, 1, 0, 5.500, "U5",   "Open-Architecture RISC-V Secure Element SPI Noise_XX (Route A Primary; EasyEDA SysLib C9900253832; Direct/Consigned)"),
    ("SLS32AIA010MH",  "C539250",     "2c183de11ea84e00b1c1ef30ab3debd9", "SLS32AIA010MHXTMA1", "USON-10 3x3",  False, True,  0, 1, 2.450, "U6",   "Infineon OPTIGA Trust M CC EAL6+ I2C Secure Element (Route B Fallback; EasyEDA SysLib C539250)"),
    ("AO3401A",        "C15127",      "be56508f80684877b262e15e4d50e175", "AO3401A",            "SOT-23",       True,  True,  2, 1, 0.050, "Q1,Q2","P-Channel MOSFET -30V -4A (Q1 Reverse Polarity; Q2 TROPIC01 High-Side Switch Route A)"),
    ("TYPE-C-31-M-12", "C165948",     "74d31c19993b4b9581f3175a7da4b280", "TYPE-C-31-M-12",     "USB-C-16P",    True,  True,  1, 1, 0.220, "J1",   "Power-Only USB-C Receptacle (CC1/CC2 5.1k; D+/D-/SBU Air-Gapped NC; +0.8mm Overhang)"),
    ("1206L050/15YR",  "C151162",     "4ae5b662af7f4c0089d136241f4ee296", "1206L050/15YR",      "1206",         True,  True,  1, 1, 0.110, "F1",   "PPTC Resettable Fuse 500mA Hold 15V Max (VBUS Overcurrent Protection)"),
    ("SMBJ5.0A",       "C266662",     "e0a91eb1db5249569e4865cbc023cc0b", "SMBJ5.0A",           "SMB",          True,  True,  1, 1, 0.080, "D1",   "TVS Diode 5.0V 600W Unidirectional (VBUS Surge/ESD Clamp)"),
    ("BZT52C6V8",      "C2120",       "da03eb2f3ca148ea9fa22f25036a90ef", "BZT52C6V8",          "SOD-123",      True,  True,  1, 1, 0.030, "D2",   "Zener Diode 6.8V 500mW (Q1 AO3401A Vgs Overvoltage Clamp)"),
    ("SS34_DNP",       "C8678",       "009407eaaa604eb9b6f73cc3868f316d", "SS34",               "SMA",          False, False, 0, 0, 0.040, "D_BAT_DNP", "Optional Battery ORing Schottky (DNP - Battery-Free Default Build)"),
    ("AP2112K-3.3",    "C51118",      "96423716b14e4b449901f431653f1108", "AP2112K-3.3TRG1",    "SOT-23-5",     True,  True,  1, 1, 0.120, "U2",   "Main 3.3V 600mA Low-Noise LDO (MCU + SE + LCD)"),
    ("ME6211C28M5G-N", "C53099",      "365f1d7c444f4969acb0b115d72370e5", "ME6211C28M5G-N",     "SOT-23-5",     True,  True,  1, 1, 0.090, "U3",   "Camera Low-Noise 2.8V LDO (AVDD & DOVDD)"),
    ("ME6211C15M5G-N", "C53100",      "94afe9ece342488a9f0d90fe4cd4a63c", "ME6211C15M5G-N",     "SOT-23-5",     True,  True,  1, 1, 0.090, "U4",   "Camera Low-Noise 1.5V LDO (DVDD Core)"),
    ("BAT54C",         "C2135",       "fe64e8cc2b204f2c9eda94532014845e", "BAT54C",             "SOT-23",       True,  True,  1, 1, 0.030, "D3",   "Dual Common-Cathode Schottky (VBAT Backup Domain ORing)"),
    ("BLM18PG121SN1D", "C14709",      "23a291ab27a541929bca72e15b923ccd", "BLM18PG121SN1D",     "0603",         True,  True,  1, 1, 0.030, "FB1",  "Ferrite Bead 120R@100MHz 2A (VDDA/VREF+ Analog Filter)"),
    ("AFC01-S24FCC-00","C262276",     "fcd380252f7c43238d5f5004b2a38507", "AFC01-S24FCC-00",    "FPC-24P-0.5mm",True,  True,  1, 1, 0.250, "J2",   "24-Pin 0.5mm Bottom-Contact FPC ZIF Camera Socket (NO HOT-AIR REWORK)"),
    ("PZ254-1-08-Z-8.5","C2894931",   "1f4b7baef4964f03b515713ec78292ef", "PZ254-1-08-Z-8.5",   "HDR-1x8-2.54", True,  True,  1, 1, 0.050, "J3",   "1x8 2.54mm Straight Pin Header 2.50mm Insulator Standoff for 2.4in ST7789 IPS LCD"),
    ("X322516MLB4SI",  "C13738",      "cad7b33bbe024faca26c5dd8cc3e06fb", "X322516MLB4SI",      "SMD3225-4P",   True,  True,  1, 1, 0.140, "Y1",   "16MHz 9pF +-10ppm HSE Crystal for PLL1 160MHz"),
    ("Q13FC13500004",  "C32346",      "ba37239063d74dbf872bace697d985f3", "Q13FC13500004",      "SMD3215-2P",   True,  True,  1, 1, 0.180, "Y2",   "32.768kHz 12.5pF LSE Crystal for RTC & Active TAMP Clock"),
    ("TS-1187A-B-A-B", "C318884",     "9b1d934c3e3a4920af227bab22a915b2", "TS-1187A-B-A-B",     "SW-5.1x5.1",   True,  True,  5, 5, 0.050, "SW1,SW2,SW3,SW4,SW5", "Tactile Switch 5.1x5.1x1.5mm 160gf (5-Way Navigation)"),
    ("HDT0001",        "C221648",     "37e5b3fe622e4db08e16d01cf66b3c33", "HDT0001",            "SW-HDT0001",   True,  True,  1, 1, 0.220, "SW6",  "C&K SPST-NO Long-Travel Detector Switch (3.35mm free/3.05mm act/2.30mm stop -> TAMP_IN1)"),
    ("KT-0603G",       "C12624",      "17e44128d9844dfbbaa973c52676ba94", "KT-0603G",           "0603",         True,  True,  1, 1, 0.010, "LED1", "Green Status LED 0603"),
    ("KT-0603R",       "C2286",       "044668f4d8a64015bfbf32f95a0f5c4c", "KT-0603R",           "0603",         True,  True,  1, 1, 0.010, "LED2", "Red Warning / Tamper Alert LED 0603"),
    ("R_5.1k_0805",    "C27834",      "aca5085151854f90b77a65ef46d8a1c1", "0805W8F5101T5E",     "0805",         True,  True,  2, 2, 0.005, "R1,R2","5.1k Ohm +-1% 0805 (USB-C CC1/CC2 Pull-Down)"),
    ("R_100k_0805",    "C149504",     "70d0676a7e554bf2bb2f7d2e56e17c75", "0805W8F1003T5E",     "0805",         True,  True,  1, 1, 0.005, "R3",   "100k Ohm +-1% 0805 (Q1 Gate Pull-Down)"),
    ("R_10k_0805",     "C17414",      "e9c34dedae26495c91dced1a655b8614", "0805W8F1002T5E",     "0805",         True,  True,  9, 8, 0.005, "R4,R5,R6,R7,R8,R9,R10,R11,R18,R23", "10k Ohm +-1% 0805 (R6/R18 Route A only; R7 Route B only)"),
    ("R_4.7k_0805",    "C17673",      "d2dbaa25512b4ca5bdc0c22834f8fdbe", "0805W8F4701T5E",     "0805",         True,  True,  2, 4, 0.005, "R12,R13,R14,R15", "4.7k Ohm +-1% 0805 (R14/R15 Cam I2C4; R12/R13 OPTIGA I2C3 Route B)"),
    ("R_470R_0805",    "C17710",      "e8fce500bca64e1c8d4608bbe4b71cce", "0805W8F4700T5E",     "0805",         True,  True,  2, 2, 0.005, "R16,R17", "470 Ohm +-1% 0805 (LED1/LED2 Current Limit)"),
    ("R_0R_0805",      "C17477",      "19bf0d33c1344d40bd74122e6a0ca2e4", "0805W8F0000T5E",     "0805",         True,  True,  1, 1, 0.005, "R19,R24", "0 Ohm 0805 (R19 Active Tamper POP; R24 Passive GND DNP)"),
    ("R_33R_0805",     "C17634",      "72b9a53b8e064184ad3626512d381c3c", "0805W8F330JT5E",     "0805",         True,  True,  3, 3, 0.005, "R20,R21,R22", "33 Ohm +-1% 0805 Series Damping (CAM_XCLK, CAM_PIXCLK, LCD_SCK)"),
    ("C_10uF_0805",    "C15850",      "8c1f4a9e9d204b148b36ce719c891bd1", "CL21A106KAYNNNE",    "0805",         True,  True,  5, 5, 0.015, "C1,C2,C3,C4,C5", "10uF 25V X5R 0805 LDO Bulk Decoupling"),
    ("C_100nF_0603",   "C14663",      "96b39256cc3f4d80bd3b503deb4f3328", "CC0603KRX7R9BB104",  "0603",         True,  True, 19,19, 0.005, "C6..C19,C29..C34", "100nF 50V X7R 0603 HF Decoupling (C17 Route A only; C18 Route B only)"),
    ("C_4.7uF_0603",   "C19666",      "9d6a8d9b94504b8e8615128aa8b87628", "CL10A475KO8NNNC",    "0603",         True,  True,  3, 2, 0.012, "C20,C21,C22", "4.7uF 16V X5R 0603 (C20 VCAP; C21 MCU Bulk; C22 SE_3V3 Route A only)"),
    ("C_1uF_0603",     "C15849",      "f4744ff7405a46a48e360c2c6fadeca3", "CL10A105KB8NNNC",    "0603",         True,  True,  2, 2, 0.008, "C23,C24", "1uF 50V X5R 0603 (1V5_CAM & 3V3A Filter)"),
    ("C_12pF_0402",    "C1547",       "e905fbae89674448b731f2bb70b25e7a", "0402CG120J500NT",    "0402",         True,  True,  2, 2, 0.004, "C25,C26", "12pF 50V C0G 0402 (16MHz HSE Crystal Load Caps)"),
    ("C_22pF_0603",    "C91701",      "f1e68e97d2584dcdb8d93e4b2ea1e3fe", "0603CG220J500NT",    "0603",         True,  True,  2, 2, 0.005, "C27,C28", "22pF 50V C0G 0603 (32.768kHz LSE Crystal Load Caps)"),
    ("TP_SMD_PAD",     "C5379041",    "ec06d80ea193490ab6668c01c550d488", "1625854-3",          "TESTPOINT-SMD_L1.6-W0.8", True, True, 14, 14, 0.000, "TP_5V,TP_3V3,TP_2V8,TP_1V5,TP_GND,TP_SWDIO,TP_SWCLK,TP_SWO,TP_NRST,TP_UART_TX,TP_UART_RX,TP_BOOT0,TP_SWD_3V3,TP_SWD_GND", "Internal ENIG Pogo/Test Pads (NoBOM PCB Pad; EasyEDA SMD test pad footprint)"),
]


def run_device_get(uuid: str):
    cmd = [
        "easyeda", "lib", "device", "get",
        "--project", PROJECT_NAME,
        "--uuid", uuid,
        "--library", SYS_LIB,
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30)
    out = proc.stdout
    s, e = out.find("{"), out.rfind("}")
    if s < 0 or e < s:
        return None, f"exit={proc.returncode} stderr={proc.stderr.strip()}"
    data = json.loads(out[s:e+1])
    if not data.get("ok"):
        return None, str(data.get("error"))
    return data["result"]["device"], None


def main():
    resolved = {}
    errors = []
    for row in DEVICE_CATALOG:
        key, lcsc, uuid, mpn, pkg, ra, rb, qa, qb, price, refs, desc = row
        dev, err = run_device_get(uuid)
        if err:
            errors.append((key, lcsc, uuid, err))
            print(f"[FAIL] {key} ({lcsc}): {err}", file=sys.stderr)
            continue
        prop = dev.get("property", {})
        other = prop.get("otherProperty", {})
        assoc = dev.get("association", {})
        entry = {
            "key": key,
            "lcsc": prop.get("supplierId") or lcsc,
            "requestedLcsc": lcsc,
            "libraryUuid": dev.get("libraryUuid") or SYS_LIB,
            "deviceUuid": dev.get("uuid") or uuid,
            "name": dev.get("name"),
            "manufacturer": prop.get("manufacturer") or other.get("Manufacturer", ""),
            "manufacturerPart": prop.get("manufacturerId") or other.get("Manufacturer Part", mpn),
            "designatorPrefix": prop.get("designator", ""),
            "symbolUuid": assoc.get("symbolUuid") or (assoc.get("symbol") or {}).get("uuid", ""),
            "footprintUuid": assoc.get("footprintUuid") or (assoc.get("footprint") or {}).get("uuid", ""),
            "footprintTitle": other.get("3D Model Title") or other.get("Supplier Footprint") or pkg,
            "model3dUuid": other.get("3D Model", ""),
            "datasheet": other.get("Datasheet", ""),
            "jlcpcbClass": other.get("JLCPCB Part Class", ""),
            "subPartNames": dev.get("subPartNames", []),
            "value": other.get("Value", ""),
            "packageRef": pkg,
            "routeA": ra,
            "routeB": rb,
            "qtyRouteA": qa,
            "qtyRouteB": qb,
            "unitPriceUsd100u": price,
            "designators": refs,
            "description": desc,
        }
        resolved[key] = entry
        print(f"[OK] {key:18s} {entry['lcsc']:12s} dev={entry['deviceUuid'][:8]} sym={entry['symbolUuid'][:8]} fp={entry['footprintUuid'][:8]} sub={len(entry['subPartNames'])} mpn={entry['manufacturerPart']}")

    DATA_DIR.mkdir(parents=True, exist_ok=True)
    out_json = DATA_DIR / "resolved_devices.json"
    with open(out_json, "w", encoding="utf-8", newline="\n") as f:
        json.dump({
            "projectName": PROJECT_NAME,
            "systemLibraryUuid": SYS_LIB,
            "resolvedCount": len(resolved),
            "errorCount": len(errors),
            "errors": errors,
            "devices": resolved,
        }, f, indent=2, ensure_ascii=False)
        f.write("\n")

    out_csv = EASYEDA_DIR / "BOM_easyeda_pro.csv"
    with open(out_csv, "w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow([
            "Key", "Designator", "MPN", "Manufacturer", "LCSC Part #",
            "EasyEDA Device UUID", "EasyEDA Library UUID", "Symbol UUID", "Footprint UUID",
            "Package", "JLCPCB Class", "Route A Pop", "Route B Pop",
            "Qty Route A", "Qty Route B", "Unit Price 100u (USD)", "Description"
        ])
        for row in DEVICE_CATALOG:
            key = row[0]
            e = resolved.get(key)
            if not e:
                continue
            w.writerow([
                key,
                e["designators"],
                e["manufacturerPart"],
                e["manufacturer"],
                e["lcsc"],
                e["deviceUuid"],
                e["libraryUuid"],
                e["symbolUuid"],
                e["footprintUuid"],
                e["packageRef"],
                e["jlcpcbClass"] or ("NoBOM" if key == "TP_SMD_PAD" else "Catalog"),
                "YES" if e["routeA"] else "DNP",
                "YES" if e["routeB"] else "DNP",
                e["qtyRouteA"],
                e["qtyRouteB"],
                f"{e['unitPriceUsd100u']:.3f}",
                e["description"],
            ])

    print(f"\nResolved {len(resolved)}/{len(DEVICE_CATALOG)} devices, {len(errors)} errors -> {out_json.name}, {out_csv.name}")
    return 0 if not errors else 1


if __name__ == "__main__":
    sys.exit(main())
