#!/usr/bin/env python3
"""
Configure PCB1 (031ddce73bf3cd5e) JLCPCB 4-layer rules, power/GND net colors,
and H1..H4 M2.5 mounting holes (2.70 mm circular cutouts + 5.00 mm copper keepout),
then save -> doc reload -> readback verify persistence.
"""

import json
import math
import subprocess
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"
META = json.loads((EASYEDA_DIR / "PROJECT_META.json").read_text(encoding="utf-8"))
MODEL = json.loads((DATA_DIR / "design_model.json").read_text(encoding="utf-8"))

PROJECT_UUID = META["projectUuid"]
PCB_UUID = META["pcb"]["uuid"]


def run_cli(args: list[str], timeout: int = 90) -> tuple[int, str, str]:
    proc = subprocess.run(
        ["easyeda", *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
    )
    return proc.returncode, proc.stdout, proc.stderr


def circle_pts(cx: float, cy: float, radius: float, n: int = 24) -> list[list[float]]:
    return [
        [round(cx + radius * math.cos(2.0 * math.pi * i / n), 2),
         round(cy + radius * math.sin(2.0 * math.pi * i / n), 2)]
        for i in range(n)
    ]


def main():
    base = ["--project", PROJECT_UUID, "--doc", PCB_UUID]

    # 1. Configure JLCPCB 4-layer design rules (>= 0.127 mm clearance, 0.25/0.45 mm vias, 0.127 mm min / 0.20 mm default track)
    cmds = [
        ("clearance 0.127mm", ["pcb", "config", "clearance", "--name", "copperThickness1oz", "--track-to-track", "0.127", "--unit", "mm", *base]),
        ("track 0.127/0.20mm", ["pcb", "config", "track", "--name", "copperThickness1oz", "--min", "0.127", "--default", "0.20", "--unit", "mm", *base]),
        ("via 0.25/0.45mm", ["pcb", "config", "via", "--name", "viaSize", "--min-hole", "0.25", "--default-hole", "0.25", "--min-outer", "0.45", "--default-outer", "0.45", "--unit", "mm", *base]),
        ("net-color power", ["pcb", "config", "net-color", "--role", "power", "--color", "#FF8000", *base]),
        ("net-color gnd", ["pcb", "config", "net-color", "--role", "gnd", "--color", "#2E8B57", *base]),
    ]
    for label, cmd in cmds:
        rc, out, err = run_cli(cmd)
        print(f"[{label}] rc={rc}", flush=True)
        if rc != 0:
            print(f"  OUT: {out[:400]}\n  ERR: {err[:400]}", flush=True)

    # 2. Place H1..H4 M2.5 mounting holes (2.70 mm NPTH circular board cutouts, locked)
    # Check existing fills on layer 12 first for idempotency
    rc_f, out_f, _ = run_cli(["pcb", "fill", "list", "--layer", "12", *base])
    existing_slots = 0
    if rc_f == 0 and "{" in out_f:
        try:
            existing_slots = len(json.loads(out_f[out_f.find("{"):]).get("result", {}).get("fills", []))
        except Exception:
            existing_slots = 0
    print(f"[H1..H4] existing multi-layer cutouts={existing_slots}", flush=True)

    if existing_slots < 4:
        for h in MODEL["board"]["mountHoles"]:
            cx, cy = h["xMil"], h["yMil"]
            r_drill = round(h["drillMil"] / 2.0, 2)  # 53.15 mil = 1.35 mm radius (2.70 mm dia)
            pts_json = json.dumps(circle_pts(cx, cy, r_drill, 24))
            rc, out, err = run_cli(["pcb", "slot", "--points", pts_json, "--locked", *base])
            print(f"  slot {h['ref']} @({cx},{cy}) dia=2.70mm: rc={rc}", flush=True)
            if rc != 0:
                print(f"    ERR: {out[:300]} {err[:300]}", flush=True)

            # Copper keepout ring (5.00 mm dia = 98.43 mil radius) on all copper layers (TOP/BOTTOM/Inner1/Inner2)
            r_ko = round(h["padMil"] / 2.0, 2)
            ko_json = json.dumps(circle_pts(cx, cy, r_ko, 24))
            for layer_id in ("1", "2", "15", "16"):
                rc_k, out_k, err_k = run_cli([
                    "pcb", "region", "create",
                    "--points", ko_json,
                    "--layer", layer_id,
                    "--rule", "no-wires",
                    "--rule", "no-pours",
                    "--rule", "no-components",
                    *base,
                ])
                if rc_k != 0:
                    print(f"    keepout {h['ref']} L{layer_id} rc={rc_k}: {err_k[:200]}", flush=True)

    # 3. Save -> doc reload -> verify stackup + rules + outline persistence!
    rc_s, out_s, _ = run_cli(["pcb", "save", *base])
    print(f"[save] rc={rc_s} saved={'\"saved\": true' in out_s}", flush=True)
    rc_r, out_r, err_r = run_cli(["doc", "reload", "--project", PROJECT_UUID], timeout=120)
    print(f"[reload] rc={rc_r}", flush=True)
    if rc_r != 0:
        print(f"  reload err: {err_r[:300]}", flush=True)

    rc_l, out_l, _ = run_cli(["pcb", "stackup", "show", *base])
    print(f"[stackup after reload] rc={rc_l}\n{out_l[:600]}", flush=True)
    rc_o, out_o, _ = run_cli(["pcb", "outline-get", *base])
    print(f"[outline after reload] rc={rc_o}\n{out_o[:500]}", flush=True)
    rc_c, out_c, _ = run_cli(["pcb", "config", "get", *base])
    if rc_c == 0:
        (DATA_DIR / "pcb_config_verified.json").write_text(out_c, encoding="utf-8")
        print("[config after reload] saved pcb_config_verified.json", flush=True)


if __name__ == "__main__":
    main()
