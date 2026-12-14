#!/usr/bin/env python3
"""Audit placed schematic component bboxes and real EasyEDA symbol pinouts vs design_model.json."""

import json
from pathlib import Path

DATA_DIR = Path(__file__).resolve().parent
model = json.loads((DATA_DIR / "design_model.json").read_text(encoding="utf-8"))
m_by_ref = {c["ref"]: c for c in model["components"]}

SPECIAL = {
    "J1", "F1", "D1", "Q1", "D2", "D_BAT_DNP", "U2", "U3", "U4", "TP_5V",
    "U1", "FB1", "D3", "Y1", "Y2",
    "U5", "Q2", "U6", "SW6",
    "J2", "J3", "SW1", "LED1", "LED2", "R1", "C1",
}

for p in ("P1", "P2", "P3", "P4"):
    data = json.loads((DATA_DIR / f"placed_{p}.json").read_text(encoding="utf-8"))
    parts = [c for c in data["result"]["components"] if c.get("componentType") == "part"]
    issues = []
    for i, a in enumerate(parts):
        ba = a["bbox"]
        ref_a = a["designator"]
        if ba["minX"] < 15 or ba["maxX"] > 1155 or ba["minY"] < 15 or ba["maxY"] > 810:
            issues.append(f"OOB {ref_a}: {ba}")
        if ba["maxX"] > 468 and ba["minY"] < 198:
            issues.append(f"TITLEBLOCK {ref_a}: {ba}")
        for b in parts[i + 1:]:
            bb = b["bbox"]
            ref_b = b["designator"]
            if not (ba["maxX"] < bb["minX"] or bb["maxX"] < ba["minX"] or ba["maxY"] < bb["minY"] or bb["maxY"] < ba["minY"]):
                issues.append(f"OVERLAP {ref_a} vs {ref_b}: {ba} vs {bb}")
    print(f"\n=== {p}: {len(parts)} parts, {len(issues)} geometry issues ===")
    for o in issues:
        print("  !", o)
    for c in parts:
        ref = c["designator"]
        if ref not in SPECIAL:
            continue
        pins = c.get("pins", [])
        if ref == "U1":
            m_pins = m_by_ref["U1"]["pins"]
            diffs = []
            for pin in pins:
                pn = str(pin.get("pinNumber", pin.get("number", "")))
                pnm = str(pin.get("pinName", pin.get("name", "")))
                mp = m_pins.get(pn)
                if not mp:
                    diffs.append((pn, pnm, "NOT_IN_MODEL"))
                else:
                    mnm = mp["name"].split("/")[0].upper()
                    if mnm not in pnm.upper() and pnm.upper().split("/")[0] not in mp["name"].upper():
                        diffs.append((pn, pnm, mp["name"], mp["net"]))
            print(f"  U1: {len(pins)} pins, bbox={c['bbox']}, name_diffs={len(diffs)}")
            for df in diffs:
                print("    U1 diff:", df)
        else:
            pstr = [(str(x.get("pinNumber", x.get("number", ""))), str(x.get("pinName", x.get("name", "")))) for x in pins]
            mpstr = [(k, v["name"], v["net"]) for k, v in m_by_ref[ref]["pins"].items()]
            print(f"  {ref} (bbox={c['bbox']}):")
            print(f"    EDA ({len(pstr)}): {pstr}")
            print(f"    MOD ({len(mpstr)}): {mpstr}")
