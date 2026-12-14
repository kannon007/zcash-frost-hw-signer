#!/usr/bin/env python3
"""
Build unified parameterized EasyEDA Pro schematic + PCB design model JSON
combining:
  - hardware/scripts/generate_hardware_design.py (authoritative 98-comp, 73-net model)
  - hardware/easyeda/design_data/resolved_devices.json (live EasyEDA V4 UUIDs)
  - hardware/enclosure/enclosure_params.json (mechanical envelope & H1..H4 holes)
Outputs:
  - hardware/easyeda/design_data/design_model.json
"""

import json
import sys
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
HW_DIR = EASYEDA_DIR.parent
DATA_DIR = EASYEDA_DIR / "design_data"

sys.path.insert(0, str(HW_DIR / "scripts"))
import generate_hardware_design as ghd  # noqa: E402

MM_TO_MIL = 39.37007874015748


def map_comp_to_catalog_key(comp: dict) -> str:
    ref = comp["ref"]
    lcsc = comp["lcsc"]
    if ref == "U1":
        return "STM32U585VIT6"
    if ref == "U5":
        return "TROPIC01"
    if ref == "U6":
        return "SLS32AIA010MH"
    if ref == "SW6":
        return "HDT0001"
    if ref.startswith("TP_"):
        return "TP_SMD_PAD"
    by_lcsc = {
        "C15127": "AO3401A",
        "C165948": "TYPE-C-31-M-12",
        "C151162": "1206L050/15YR",
        "C266662": "SMBJ5.0A",
        "C2120": "BZT52C6V8",
        "C8678": "SS34_DNP",
        "C51118": "AP2112K-3.3",
        "C53099": "ME6211C28M5G-N",
        "C53100": "ME6211C15M5G-N",
        "C2135": "BAT54C",
        "C14709": "BLM18PG121SN1D",
        "C262276": "AFC01-S24FCC-00",
        "C2894931": "PZ254-1-08-Z-8.5",
        "C13738": "X322516MLB4SI",
        "C32346": "Q13FC13500004",
        "C318884": "TS-1187A-B-A-B",
        "C12624": "KT-0603G",
        "C2286": "KT-0603R",
        "C27834": "R_5.1k_0805",
        "C149504": "R_100k_0805",
        "C17414": "R_10k_0805",
        "C17673": "R_4.7k_0805",
        "C17710": "R_470R_0805",
        "C17477": "R_0R_0805",
        "C17634": "R_33R_0805",
        "C15850": "C_10uF_0805",
        "C14663": "C_100nF_0603",
        "C19666": "C_4.7uF_0603",
        "C15849": "C_1uF_0603",
        "C1547": "C_12pF_0402",
        "C91701": "C_22pF_0603",
    }
    if lcsc not in by_lcsc:
        raise KeyError(f"Unmapped component {ref} lcsc={lcsc}")
    return by_lcsc[lcsc]


def main():
    pinmux = ghd.load_pinmux()
    components, net_list, _ = ghd.build_design_model(pinmux)
    resolved = json.loads((DATA_DIR / "resolved_devices.json").read_text(encoding="utf-8"))["devices"]
    enc = json.loads((HW_DIR / "enclosure" / "enclosure_params.json").read_text(encoding="utf-8"))

    # Schematic page assignment (clean 4-page architecture matching A4 canvas):
    #   P1 (Power & Air-Gapped USB-C): power_in, ldos + power testpoints
    #   P2 (MCU Core, Analog, Clocks, Reset): mcu, clocks
    #   P3 (Dual SE, Anti-Tamper, SWD/UART Debug): se_tropic, se_optiga, tamper, debug
    #   P4 (Camera DCMI, ST7789 LCD, 5-Way UI & LEDs): camera, display, ui_buttons
    page_map = {
        "power_in": "P1",
        "ldos": "P1",
        "mcu": "P2",
        "clocks": "P2",
        "se_tropic": "P3",
        "se_optiga": "P3",
        "tamper": "P3",
        "debug": "P3",
        "camera": "P4",
        "display": "P4",
        "ui_buttons": "P4",
    }
    power_tps = {"TP_5V", "TP_3V3", "TP_2V8", "TP_1V5", "TP_GND"}

    # PCB coordinate conversion:
    # KiCad PCB uses top-left origin (0,0), Y-down (0..108 mm).
    # EasyEDA PCB uses bottom-left origin (0,0), Y-UP (0..108 mm) in mil!
    # Therefore: x_eda_mm = x_kicad_mm, y_eda_mm = BOARD_H - y_kicad_mm
    board_w_mm = ghd.BOARD_W
    board_h_mm = ghd.BOARD_H

    out_comps = []
    for c in components:
        cat_key = map_comp_to_catalog_key(c)
        dev = resolved[cat_key]
        x_eda_mm = round(c["x"], 4)
        y_eda_mm = round(board_h_mm - c["y"], 4)
        pins_clean = {}
        nc_pins = []
        for pnum, (pname, pnet) in c["pins"].items():
            if pnet:
                pins_clean[str(pnum)] = {"name": pname, "net": pnet}
            else:
                pins_clean[str(pnum)] = {"name": pname, "net": "", "nc": True}
                nc_pins.append(str(pnum))
        out_comps.append({
            "ref": c["ref"],
            "value": c["value"],
            "catalogKey": cat_key,
            "lcsc": dev["lcsc"],
            "libraryUuid": dev["libraryUuid"],
            "deviceUuid": dev["deviceUuid"],
            "symbolUuid": dev["symbolUuid"],
            "footprintUuid": dev["footprintUuid"],
            "mpn": dev["manufacturerPart"],
            "schGroup": c["sch_group"],
            "schPage": "P1" if c["ref"] in power_tps else page_map[c["sch_group"]],
            "routeA": c["route_a"],
            "routeB": c["route_b"],
            "addIntoBom": (c["route_a"] or c["route_b"]) and not c["ref"].startswith("TP_"),
            "pcb": {
                "layer": "TOP" if c["layer"] == "top" else "BOTTOM",
                "xMm": x_eda_mm,
                "yMm": y_eda_mm,
                "xMil": round(x_eda_mm * MM_TO_MIL, 2),
                "yMil": round(y_eda_mm * MM_TO_MIL, 2),
                "rotation": c["rot"],
                "courtyardMm": list(c["courtyard"]),
            },
            "pins": pins_clean,
            "ncPins": nc_pins,
        })

    mount_holes = []
    for href, hx, hy in ghd.MOUNT_HOLES:
        y_eda_mm = round(board_h_mm - hy, 4)
        mount_holes.append({
            "ref": href,
            "xMm": hx,
            "yMm": y_eda_mm,
            "xMil": round(hx * MM_TO_MIL, 2),
            "yMil": round(y_eda_mm * MM_TO_MIL, 2),
            "drillMm": 2.70,
            "drillMil": round(2.70 * MM_TO_MIL, 2),
            "padMm": 5.00,
            "padMil": round(5.00 * MM_TO_MIL, 2),
        })

    model = {
        "schemaVersion": "1.0.0",
        "projectName": "zcash-frost-hw-signer",
        "board": {
            "widthMm": board_w_mm,
            "heightMm": board_h_mm,
            "widthMil": round(board_w_mm * MM_TO_MIL, 2),
            "heightMil": round(board_h_mm * MM_TO_MIL, 2),
            "cornerRadiusMm": ghd.BOARD_R,
            "cornerRadiusMil": round(ghd.BOARD_R * MM_TO_MIL, 2),
            "layers": 4,
            "stackup": ["TOP (Signal/UI)", "Inner1 (GND Plane)", "Inner2 (Power Planes: 3V3/5V_PROT/2V8_CAM)", "BOTTOM (Signal/MCU/SE/LDOs)"],
            "mountHoles": mount_holes,
            "lcdCenterEdaMm": [ghd.LCD_CENTER[0], round(board_h_mm - ghd.LCD_CENTER[1], 4)],
            "lcdOuterWhMm": list(ghd.LCD_OUTER_WH),
            "usbOverhangMm": 0.80,
            "enclosureSummary": {
                "pcbMaxWhMm": [enc["pcb_w_max"], enc["pcb_h_max"]],
                "pcbMaxTMm": enc["pcb_t_max"],
                "outerWhzMm": [enc["outer_w"], enc["outer_h"], enc["total_z"]],
            },
        },
        "counts": {
            "components": len(out_comps),
            "nets": len([n for n in net_list if n]),
            "page1Components": sum(1 for c in out_comps if c["schPage"] == "P1"),
            "page2Components": sum(1 for c in out_comps if c["schPage"] == "P2"),
            "page3Components": sum(1 for c in out_comps if c["schPage"] == "P3"),
            "page4Components": sum(1 for c in out_comps if c["schPage"] == "P4"),
            "topComponents": sum(1 for c in out_comps if c["pcb"]["layer"] == "TOP"),
            "bottomComponents": sum(1 for c in out_comps if c["pcb"]["layer"] == "BOTTOM"),
        },
        "nets": [n for n in net_list if n],
        "components": out_comps,
    }

    out_path = DATA_DIR / "design_model.json"
    out_path.write_text(json.dumps(model, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"Wrote {out_path.name}: {model['counts']}")


if __name__ == "__main__":
    main()
