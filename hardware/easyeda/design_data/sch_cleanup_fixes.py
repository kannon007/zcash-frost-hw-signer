#!/usr/bin/env python3
"""
Apply all Defect #4 schematic fixes across P1..P4 on live EasyEDA Pro Web V4:
  1. P1: Ensure duplicate GND marker 4e3c8133ae0432b8 is deleted AND fix the
     reversed-net-flag GND @(880,390) on U4:2 / C6:2 by reconnecting both pins
     cleanly downward (direction=down, offset=25 -> upright rot=0).
  2. P1..P4: Fill in titleblock metadata (Name, Drawed, Description) cleanly.
  3. P1..P4: Run `easyeda sch destagger --apply --max-rounds 15 --max-moves 1`
     to safely eliminate visual marker overlaps with automatic per-move electrical check.
  4. Run `sch_verify_all.py` (save -> reload -> fresh readback + sch check + bridge-check
     + sch drc + sch nets + 100% netlist parity + fresh sch_P1..P4.png exports).
"""

import json
import os
import subprocess
import sys
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"
META = json.loads((EASYEDA_DIR / "PROJECT_META.json").read_text(encoding="utf-8"))
PROJECT_UUID = META["projectUuid"]
PAGE_UUIDS = {p["name"]: p["uuid"] for p in META["schematic"]["pages"]}

TITLEBLOCKS = {
    "P1": {
        "Name": {"value": "Zcash FROST Hardware Signer REV 1.1 - P1 Power & Air-Gap USB-C"},
        "Drawed": {"value": "Zcash FROST HW Team"},
        "Description": {"value": "Power-only USB-C, PPTC/TVS/PMOS protection, 3.3V/2.8V/1.5V LDOs"},
    },
    "P2": {
        "Name": {"value": "Zcash FROST Hardware Signer REV 1.1 - P2 MCU Core & Clocks"},
        "Drawed": {"value": "Zcash FROST HW Team"},
        "Description": "STM32U585VIT6 LQFP100, HSE/LSE crystals, decoupling, reset, analog",
    },
    "P3": {
        "Name": {"value": "Zcash FROST Hardware Signer REV 1.1 - P3 Dual SE, Tamper & Debug"},
        "Drawed": {"value": "Zcash FROST HW Team"},
        "Description": {"value": "TROPIC01 (SPI2 + Q2), OPTIGA Trust M (I2C3), HDT0001 tamper, SWD"},
    },
    "P4": {
        "Name": {"value": "Zcash FROST Hardware Signer REV 1.1 - P4 Camera, LCD & 5-Way UI"},
        "Drawed": {"value": "Zcash FROST HW Team"},
        "Description": {"value": "24p FPC DCMI camera, ST7789 LCD header, 5-way D-pad & status LEDs"},
    },
}
# Normalize P2 Description to object format
TITLEBLOCKS["P2"]["Description"] = {"value": TITLEBLOCKS["P2"]["Description"]}


def run_cli(args: list[str], timeout: int = 120) -> tuple[int, str, str]:
    p = subprocess.run(
        ["easyeda", *args],
        capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout,
    )
    return p.returncode, p.stdout, p.stderr


def parse_json(text: str) -> dict:
    i = text.find("{")
    if i < 0:
        return {"raw": text.strip()}
    try:
        return json.loads(text[i:])
    except Exception:
        return {"raw": text.strip()}


def fix_p1_reversed_and_dup():
    puuid = PAGE_UUIDS["P1"]
    print("\n=== [P1] Fixing duplicate/reversed GND flags on U4:2 & C6:2 ===", flush=True)
    run_cli(["doc", "open", puuid, "--project", PROJECT_UUID], timeout=60)
    rc, out, _ = run_cli(["sch", "check", "--project", PROJECT_UUID, "--doc", puuid, "--json"], timeout=90)
    chk = parse_json(out).get("result", {})
    findings = chk.get("findings", [])

    # Delete any duplicate/redundant net markers flagged by sch check
    for f in findings:
        if f.get("type") in ("duplicate-net-marker", "redundant-net-marker"):
            for pid in f.get("suggestDeleteIds", []):
                print(f"  Deleting duplicate marker {pid}", flush=True)
                run_cli(["sch", "prim-delete", "--id", pid, "--project", PROJECT_UUID, "--doc", puuid], timeout=60)

    # Re-check for reversed-net-flag on U4:2 / C6:2
    rc, out, _ = run_cli(["sch", "check", "--project", PROJECT_UUID, "--doc", puuid, "--json"], timeout=90)
    chk = parse_json(out).get("result", {})
    has_rev = any(f.get("type") == "reversed-net-flag" for f in chk.get("findings", []))
    if has_rev:
        print("  Fixing reversed GND flag on U4:2 / C6:2 via disconnect + down-oriented GND flags...", flush=True)
        run_cli(["sch", "disconnect", "--pin", "U4:2", "--project", PROJECT_UUID, "--doc", puuid], timeout=60)
        run_cli(["sch", "disconnect", "--pin", "C6:2", "--project", PROJECT_UUID, "--doc", puuid], timeout=60)
        run_cli(["sch", "connect", "--pin", "U4:2", "--net", "GND", "--direction", "down", "--offset", "25", "--project", PROJECT_UUID, "--doc", puuid], timeout=60)
        run_cli(["sch", "connect", "--pin", "C6:2", "--net", "GND", "--direction", "down", "--offset", "25", "--project", PROJECT_UUID, "--doc", puuid], timeout=60)
    run_cli(["sch", "save", "--project", PROJECT_UUID, "--doc", puuid], timeout=60)


def polish_page(pname: str):
    puuid = PAGE_UUIDS[pname]
    print(f"\n=== [{pname}] Titleblock + safe destagger ===", flush=True)
    run_cli(["doc", "open", puuid, "--project", PROJECT_UUID], timeout=60)

    # 1. Inspect titleblock keys first so we only patch valid keys on this sheet
    rc_tb, out_tb, _ = run_cli(["sch", "titleblock-get", "--project", PROJECT_UUID, "--doc", puuid], timeout=60)
    tb_data = parse_json(out_tb)
    existing_keys = set()
    res = tb_data.get("result", tb_data)
    if isinstance(res, dict):
        items = res.get("items", res.get("fields", res))
        if isinstance(items, dict):
            existing_keys = set(items.keys())
        elif isinstance(items, list):
            for it in items:
                if isinstance(it, dict) and it.get("key"):
                    existing_keys.add(it["key"])

    patch = {k: v for k, v in TITLEBLOCKS[pname].items() if not existing_keys or k in existing_keys}
    if patch:
        rc_set, out_set, err_set = run_cli(
            ["sch", "titleblock", "--data", json.dumps(patch, ensure_ascii=False), "--project", PROJECT_UUID, "--doc", puuid],
            timeout=60,
        )
        print(f"  titleblock patch rc={rc_set} keys={list(patch.keys())}", flush=True)

    # 2. Safe one-by-one destagger (up to 12 rounds on P1-P3, 25 rounds on P4)
    rounds = 25 if pname == "P4" else 12
    rc_ds, out_ds, err_ds = run_cli(
        ["sch", "destagger", "--apply", "--max-rounds", str(rounds), "--max-moves", "1", "--json", "--project", PROJECT_UUID, "--doc", puuid],
        timeout=300,
    )
    ds_j = parse_json(out_ds)
    print(f"  destagger rc={rc_ds} summary={str(ds_j)[:260]}", flush=True)

    run_cli(["sch", "save", "--project", PROJECT_UUID, "--doc", puuid], timeout=60)


def main():
    fix_p1_reversed_and_dup()
    for pname in ("P1", "P2", "P3", "P4"):
        polish_page(pname)

    print("\n=== Running authoritative sch_verify_all.py ===", flush=True)
    env = dict(os.environ)
    p = subprocess.run([sys.executable, str(DATA_DIR / "sch_verify_all.py")], env=env)
    sys.exit(p.returncode)


if __name__ == "__main__":
    main()
