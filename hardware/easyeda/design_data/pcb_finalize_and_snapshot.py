#!/usr/bin/env python3
"""
Final PCB1 cleanup, silkscreen alignment, save -> doc reload -> via-bond -> pour-rebuild ->
fresh native DRC/check/report/dump, and Round 2 board-fitted stage-snapshots (TOP & BOTTOM).
"""

import json
import os
import shutil
import subprocess
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"
SNAP_DIR = EASYEDA_DIR / "snapshots"
SNAP_DIR.mkdir(parents=True, exist_ok=True)
BRAIN_DIR = Path(os.environ.get("ANTIGRAVITY_BRAIN_DIR", str(SNAP_DIR)))

META = json.loads((EASYEDA_DIR / "PROJECT_META.json").read_text(encoding="utf-8"))
PROJECT_UUID = META["projectUuid"]
PCB_UUID = META["pcb"]["uuid"]


def run_cli(args: list[str], timeout: int = 180) -> tuple[int, str, str]:
    proc = subprocess.run(
        ["easyeda", *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
    )
    return proc.returncode, proc.stdout, proc.stderr


def main():
    base = ["--project", PROJECT_UUID, "--doc", PCB_UUID]

    # 1. Surgically delete the 3 exact GND primitives causing 0-mil short (5481b2a0e5b9d95e)
    #    and Slot Region violations (via 6e7a8ee224bafa7f, track b3f3775827c6a3fb).
    #    (Outer TOP/BOTTOM GND pours automatically flood these pads with clean DRC clearance!)
    for label, cmd in [
        ("delete short GND via e415", ["pcb", "via-delete", "--ids", "5481b2a0e5b9d95e", *base]),
        ("delete slot GND via e378", ["pcb", "via-delete", "--ids", "6e7a8ee224bafa7f", *base]),
        ("delete slot GND track e1641", ["pcb", "track-delete", "--ids", "b3f3775827c6a3fb", *base]),
    ]:
        rc, out, err = run_cli(cmd, timeout=90)
        print(f"[{label}] rc={rc} {err[:200]}", flush=True)

    # 2. Clean up silkscreen designators (silk-align)
    rc_sa, out_sa, err_sa = run_cli(["pcb", "silk-align", *base], timeout=120)
    print(f"[silk-align] rc={rc_sa}\n{out_sa[:400]} {err_sa[:200]}", flush=True)

    # 3. Authoritative persistence gate: save -> doc reload -> via-bond -> pour-rebuild -> save
    for label, cmd in [
        ("save 1", ["pcb", "save", *base]),
        ("doc reload", ["doc", "reload", "--project", PROJECT_UUID]),
        ("via-bond", ["pcb", "via-bond", *base]),
        ("pour-rebuild", ["pcb", "pour-rebuild", *base]),
        ("save 2", ["pcb", "save", *base]),
    ]:
        rc, out, err = run_cli(cmd, timeout=180)
        print(f"[{label}] rc={rc} {err[:200]}", flush=True)

    # 4. Fresh authoritative readbacks: drc, check, report, dump, nets, layers, outline-get
    rc_drc, out_drc, err_drc = run_cli(["pcb", "drc", *base], timeout=180)
    (DATA_DIR / "pcb_drc_final.json").write_text(out_drc, encoding="utf-8")
    print(f"\n=== FINAL NATIVE PCB DRC (rc={rc_drc}) ===\n{err_drc[:800]}", flush=True)
    i = out_drc.find("{")
    if i >= 0:
        d = json.loads(out_drc[i:])
        for v in d.get("result", {}).get("violations", []):
            print(f"  DRC {v.get('name')}: count={v.get('count')}, groups={[(g.get('name'), g.get('count')) for g in v.get('list',[])]}", flush=True)

    rc_chk, out_chk, _ = run_cli(["pcb", "check", *base], timeout=120)
    (DATA_DIR / "pcb_check_final.txt").write_text(out_chk, encoding="utf-8")
    print(f"\n=== FINAL PCB DFM CHECK (rc={rc_chk}) ===\n{out_chk[:900]}", flush=True)

    rc_rep, out_rep, _ = run_cli(["pcb", "report", *base], timeout=120)
    (DATA_DIR / "pcb_report_final.json").write_text(out_rep, encoding="utf-8")

    rc_dmp, out_dmp, _ = run_cli(["pcb", "dump", *base], timeout=120)
    (DATA_DIR / "pcb_dump_final.json").write_text(out_dmp, encoding="utf-8")
    print(f"[final dump] rc={rc_dmp} bytes={len(out_dmp)}", flush=True)

    # 5. Round 2 Board-Fitted Stage Snapshots (TOP + BOTTOM, ensuring Board Outline L11 visible!)
    stages_root = DATA_DIR / "stages"
    stages_root.mkdir(parents=True, exist_ok=True)

    run_cli(["pcb", "view-side", "--side", "top", *base], timeout=60)
    run_cli(["pcb", "layer-visibility", "--show", "1,3,11,12,15,16", *base], timeout=60)
    rc_s1, out_s1, err_s1 = run_cli(
        ["pcb", "stage-snapshot", "--stage", "R2_routed_top", "--fit-mode", "board", "--out", str(stages_root), *base],
        timeout=120,
    )
    print(f"[R2 TOP snapshot] rc={rc_s1} {out_s1[:400]} {err_s1[:200]}", flush=True)
    src_top = stages_root / "R2_routed_top" / "snapshot.png"
    if src_top.exists():
        shutil.copy2(src_top, SNAP_DIR / "pcb_r2_routed_top.png")
        shutil.copy2(src_top, BRAIN_DIR / "pcb_r2_routed_top.png")

    run_cli(["pcb", "view-side", "--side", "bottom", *base], timeout=60)
    run_cli(["pcb", "layer-visibility", "--show", "2,4,11,12,15,16", *base], timeout=60)
    rc_s2, out_s2, err_s2 = run_cli(
        ["pcb", "stage-snapshot", "--stage", "R2_routed_bottom", "--fit-mode", "board", "--out", str(stages_root), *base],
        timeout=120,
    )
    print(f"[R2 BOTTOM snapshot] rc={rc_s2} {out_s2[:400]} {err_s2[:200]}", flush=True)
    src_bot = stages_root / "R2_routed_bottom" / "snapshot.png"
    if src_bot.exists():
        shutil.copy2(src_bot, SNAP_DIR / "pcb_r2_routed_bottom.png")
        shutil.copy2(src_bot, BRAIN_DIR / "pcb_r2_routed_bottom.png")

    # Also capture ALL-LAYERS combined overview snapshot!
    run_cli(["pcb", "view-side", "--side", "top", *base], timeout=60)
    run_cli(["pcb", "layer-visibility", "--show", "1,2,3,4,11,12,15,16", *base], timeout=60)
    rc_s3, out_s3, err_s3 = run_cli(
        ["pcb", "stage-snapshot", "--stage", "R2_routed_all", "--fit-mode", "board", "--out", str(stages_root), *base],
        timeout=120,
    )
    print(f"[R2 ALL snapshot] rc={rc_s3} {out_s3[:400]} {err_s3[:200]}", flush=True)
    src_all = stages_root / "R2_routed_all" / "snapshot.png"
    if src_all.exists():
        shutil.copy2(src_all, SNAP_DIR / "pcb_r2_routed_all.png")
        shutil.copy2(src_all, BRAIN_DIR / "pcb_r2_routed_all.png")

    print("\nFINAL PCB CLEANUP, DRC, AND ROUND 2 SNAPSHOTS COMPLETE!", flush=True)


if __name__ == "__main__":
    main()
