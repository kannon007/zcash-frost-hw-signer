#!/usr/bin/env python3
"""
Generate declarative EasyEDA Pro sch apply playbooks for P1..P4,
execute them sequentially against the live Web V4 project, save each page,
and capture full placed component + pin + bbox readbacks into placed_P1..P4.json.
"""

import json
import subprocess
import sys
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"

META = json.loads((EASYEDA_DIR / "PROJECT_META.json").read_text(encoding="utf-8"))
MODEL = json.loads((DATA_DIR / "design_model.json").read_text(encoding="utf-8"))

PROJECT_UUID = META["projectUuid"]
PAGE_UUIDS = {p["name"]: p["uuid"] for p in META["schematic"]["pages"]}

# Spacious, block-organized A4 coordinates (avoiding titleBlock X:468..1170, Y:0..198)
LAYOUT = {
    # P1: Power & Air-Gapped USB-C (25 parts)
    "J1": (220, 620),
    "R1": (360, 700),
    "R2": (360, 610),
    "F1": (490, 700),
    "D1": (490, 590),
    "Q1": (630, 680),
    "R3": (630, 540),
    "D2": (770, 600),
    "D_BAT_DNP": (930, 700),
    "C1": (930, 580),
    "C2": (90, 390),
    "U2": (220, 390),
    "C3": (350, 430),
    "C23": (350, 320),
    "C4": (480, 390),
    "U3": (600, 390),
    "C5": (720, 390),
    "C6": (840, 390),
    "U4": (950, 390),
    "C7": (1060, 390),
    "TP_5V": (80, 140),
    "TP_3V3": (160, 140),
    "TP_2V8": (240, 140),
    "TP_1V5": (320, 140),
    "TP_GND": (400, 140),

    # P2: MCU Core, Analog, Clocks, Reset (23 parts)
    "U1": (300, 515),
    "C9": (640, 740),
    "C10": (770, 740),
    "C11": (900, 740),
    "C12": (1030, 740),
    "C13": (640, 640),
    "C14": (770, 640),
    "C20": (900, 640),
    "C21": (1030, 640),
    "FB1": (640, 530),
    "C8": (770, 530),
    "C24": (900, 530),
    "D3": (1030, 530),
    "C15": (1030, 420),
    "Y1": (660, 400),
    "C25": (800, 420),
    "C26": (800, 330),
    "Y2": (660, 270),
    "C27": (800, 250),
    "C28": (930, 270),
    "R4": (160, 130),
    "C16": (270, 130),
    "R5": (380, 130),

    # P3: Dual SE, Anti-Tamper, Debug Pogo (23 parts)
    "U5": (240, 580),
    "Q2": (520, 690),
    "R18": (520, 550),
    "R6": (660, 690),
    "C17": (660, 550),
    "C22": (780, 550),
    "U6": (960, 620),
    "R7": (800, 730),
    "C18": (820, 430),
    "R12": (950, 430),
    "R13": (1060, 430),
    "SW6": (160, 300),
    "R19": (320, 340),
    "R24": (320, 250),
    "TP_SWDIO": (80, 150),
    "TP_SWCLK": (170, 150),
    "TP_SWO": (260, 150),
    "TP_NRST": (350, 150),
    "TP_UART_TX": (80, 70),
    "TP_UART_RX": (170, 70),
    "TP_BOOT0": (260, 70),
    "TP_SWD_3V3": (640, 320),
    "TP_SWD_GND": (500, 320),

    # P4: Camera DCMI, ST7789 LCD, 5-Way UI & LEDs (28 parts)
    "J2": (270, 540),
    "R8": (450, 730),
    "R9": (450, 650),
    "R14": (450, 570),
    "R15": (450, 490),
    "R20": (450, 410),
    "R21": (450, 330),
    "C19": (140, 160),
    "C29": (280, 160),
    "J3": (640, 640),
    "R10": (800, 740),
    "R11": (800, 660),
    "R22": (800, 580),
    "R23": (800, 500),
    "LED1": (960, 750),
    "R16": (960, 660),
    "LED2": (960, 570),
    "R17": (960, 490),
    "SW1": (510, 380),
    "C30": (510, 270),
    "SW2": (620, 380),
    "C31": (620, 270),
    "SW3": (730, 380),
    "C32": (730, 270),
    "SW4": (840, 380),
    "C33": (840, 270),
    "SW5": (950, 380),
    "C34": (950, 270),
}


def run_cli(args: list[str], timeout: int = 180) -> dict:
    proc = subprocess.run(
        ["easyeda", *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"CLI failed ({proc.returncode}): easyeda {' '.join(args)}\n"
            f"STDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        )
    # Extract JSON payload (ignore any leading checkpoint lines)
    text = proc.stdout.strip()
    start = text.find("{")
    if start < 0:
        return {"raw": text}
    return json.loads(text[start:])


def list_page(page_uuid: str, include_pins: bool = False, include_bbox: bool = False) -> dict:
    args = ["sch", "list", "--project", PROJECT_UUID, "--doc", page_uuid]
    if include_pins:
        args.append("--include-pins")
    if include_bbox:
        args.append("--include-bbox")
    return run_cli(args, timeout=120)


def main():
    comps_by_page = {p: [] for p in ("P1", "P2", "P3", "P4")}
    for c in MODEL["components"]:
        assert c["ref"] in LAYOUT, f"Missing layout coord for {c['ref']}"
        comps_by_page[c["schPage"]].append(c)

    target_pages = sys.argv[1:] if len(sys.argv) > 1 else ["P1", "P2", "P3", "P4"]

    for pname in target_pages:
        puuid = PAGE_UUIDS[pname]
        print(f"\n=== Placing {pname} ({puuid}): {len(comps_by_page[pname])} components ===", flush=True)
        existing_resp = list_page(puuid, include_pins=False, include_bbox=False)
        existing_by_des = {}
        for comp in existing_resp["result"]["components"]:
            if comp.get("componentType") == "part" and comp.get("designator"):
                existing_by_des[comp["designator"]] = (
                    comp["primitiveId"],
                    float(comp.get("x", 0)),
                    float(comp.get("y", 0)),
                    bool(comp.get("addIntoBom", True)),
                )
        print(f"  Existing parts on {pname}: {sorted(existing_by_des.keys())}", flush=True)

        steps = []
        for c in comps_by_page[pname]:
            ref = c["ref"]
            x, y = LAYOUT[ref]
            if ref in existing_by_des:
                pid, ex, ey, ebom = existing_by_des[ref]
                patch = {}
                if abs(ex - x) > 0.1 or abs(ey - y) > 0.1:
                    patch["x"] = x
                    patch["y"] = y
                if (not c["addIntoBom"]) and ebom:
                    patch["addIntoBom"] = False
                if patch:
                    steps.append({
                        "id": f"move_{ref}",
                        "action": "schematic.component.modify",
                        "payload": {"primitiveId": pid, "patch": patch},
                    })
            else:
                cap_var = f"PID_{ref}"
                steps.append({
                    "id": f"place_{ref}",
                    "action": "schematic.component.place",
                    "payload": {
                        "libraryUuid": c["libraryUuid"],
                        "uuid": c["deviceUuid"],
                        "x": x,
                        "y": y,
                        "designator": ref,
                    },
                    "capture": {cap_var: "$.primitiveId"},
                    "assert": {"$.primitiveId": "exists"},
                })
                if not c["addIntoBom"]:
                    steps.append({
                        "id": f"nobom_{ref}",
                        "action": "schematic.component.modify",
                        "payload": {
                            "primitiveId": f"${{{cap_var}}}",
                            "patch": {"addIntoBom": False, "addIntoPcb": True},
                        },
                    })

        steps.append({
            "id": f"save_{pname}",
            "action": "schematic.save",
            "payload": {},
            "assert": {"$.saved": "true"},
        })

        pb_path = DATA_DIR / f"playbook_place_{pname}.json"
        journal_path = DATA_DIR / f"playbook_place_{pname}.journal.jsonl"
        if journal_path.exists():
            journal_path.unlink()
        playbook = {
            "version": 1,
            "meta": {"name": f"place_{pname}", "doc": puuid},
            "defaults": {"timeoutSec": 60, "retry": 1, "continueOnError": False},
            "steps": steps,
        }
        pb_path.write_text(json.dumps(playbook, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

        print(f"  Running playbook {pb_path.name} ({len(steps)} steps)...", flush=True)
        res = run_cli(
            [
                "sch", "apply", str(pb_path),
                "--project", PROJECT_UUID,
                "--doc", puuid,
                "--json",
                "--quiet",
            ],
            timeout=600,
        )
        print(f"  Playbook {pname} ok={res.get('ok', True)} steps={len(steps)}", flush=True)

        # Read back full pins + bbox for this page
        readback = list_page(puuid, include_pins=True, include_bbox=True)
        out_file = DATA_DIR / f"placed_{pname}.json"
        out_file.write_text(json.dumps(readback, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        parts = [x for x in readback["result"]["components"] if x.get("componentType") == "part"]
        print(f"  Readback {out_file.name}: {len(parts)} parts", flush=True)

    print("\nALL TARGET PAGES PLACED & READ BACK!", flush=True)


if __name__ == "__main__":
    main()
