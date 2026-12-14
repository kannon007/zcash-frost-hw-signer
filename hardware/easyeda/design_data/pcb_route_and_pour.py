#!/usr/bin/env python3
"""
Step 6: Full 4-layer PCB Power Planes, Native EasyEDA Pro Autorouting, Outer GND Pours,
Save/Reload/Via-Bond/Pour-Rebuild, and Native DRC + DFM Check.
"""

import json
import subprocess
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"
META = json.loads((EASYEDA_DIR / "PROJECT_META.json").read_text(encoding="utf-8"))

PROJECT_UUID = META["projectUuid"]
PCB_UUID = META["pcb"]["uuid"]


def run_cli(args: list[str], timeout: int = 480) -> tuple[int, str, str]:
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

    # 1. Create PWR_Class + wide PWR_Rule (0.20mm min / 0.35mm default) and bind
    pwr_nets = "VBUS_RAW,VBUS_FUSED,5V_PROT,3V3,3V3A,2V8_CAM,1V5_CAM,SE_3V3,VBAT_RET,VCAP,GND"
    for label, cmd in [
        ("net-class PWR_Class", ["pcb", "net-class", "create", "--name", "PWR_Class", "--net", pwr_nets, *base]),
        ("track-rule PWR_Rule", ["pcb", "config", "track", "--name", "PWR_Rule", "--copy-from", "copperThickness1oz", "--min", "0.20", "--default", "0.35", "--unit", "mm", *base]),
        ("bind PWR_Class->PWR_Rule", ["pcb", "config", "bind", "--class", "PWR_Class", "--track-rule", "PWR_Rule", *base]),
        ("via-bond pre-planes", ["pcb", "via-bond", *base]),
    ]:
        rc, out, err = run_cli(cmd, timeout=90)
        print(f"[{label}] rc={rc}", flush=True)
        if rc != 0:
            print(f"  OUT: {out[:400]}\n  ERR: {err[:400]}", flush=True)

    # 2. 4-layer Inner Planes: Inner1 (15) = GND, Inner2 (16) = 3V3 + pad via stitching
    print("\n=== STEP 6.2: pcb power-planes (Inner1=GND, Inner2=3V3) ===", flush=True)
    rc_pp, out_pp, err_pp = run_cli(
        ["pcb", "power-planes", "--gnd-layer", "15", "--power-layer", "16", "--allow-signal-fallback", *base],
        timeout=240,
    )
    (DATA_DIR / "pcb_power_planes.json").write_text(out_pp, encoding="utf-8")
    print(f"  power-planes rc={rc_pp}:\n{out_pp[:1000]}", flush=True)
    if err_pp:
        print(f"  ERR: {err_pp[:400]}", flush=True)

    run_cli(["pcb", "save", *base], timeout=90)

    # 3. Official EasyEDA Pro Native Autorouter on TOP (1) & BOTTOM (2) for all 69 remaining nets
    print("\n=== STEP 6.3: Official Native pcb autoroute (TOP/BOTTOM, ignore GND & 3V3) ===", flush=True)
    rc_ar, out_ar, err_ar = run_cli(
        [
            "pcb", "autoroute",
            "--layers", "1,2",
            "--ignore-net", "GND",
            "--ignore-net", "3V3",
            "--optimize", "completion",
            "--corner", "45",
            "--timeout", "6m",
            *base,
        ],
        timeout=420,
    )
    (DATA_DIR / "pcb_autoroute.json").write_text(out_ar, encoding="utf-8")
    print(f"  autoroute rc={rc_ar}:\n{out_ar[:1500]}", flush=True)
    if err_ar:
        print(f"  STDERR tail: {err_ar[-600:]}", flush=True)

    # 4. Outer-layer GND pours (TOP=1, BOTTOM=2, inset 20 mil) + pour-rebuild
    print("\n=== STEP 6.4: Outer GND pours + pour-rebuild ===", flush=True)
    for layer_id in ("1", "2"):
        rc_pf, out_pf, err_pf = run_cli(
            ["pcb", "pour-fit", "--net", "GND", "--layer", layer_id, "--inset", "20", *base],
            timeout=90,
        )
        print(f"  pour-fit GND L{layer_id}: rc={rc_pf} {err_pf[:200]}", flush=True)

    rc_pr, out_pr, err_pr = run_cli(["pcb", "pour-rebuild", *base], timeout=120)
    print(f"  pour-rebuild: rc={rc_pr} {out_pr[:300]} {err_pr[:200]}", flush=True)

    # 5. Save -> doc reload -> via-bond -> pour-rebuild -> fresh DRC + check + report
    print("\n=== STEP 6.5: Save -> doc reload -> via-bond -> pour-rebuild -> DRC & Check ===", flush=True)
    rc_s1, out_s1, _ = run_cli(["pcb", "save", *base], timeout=90)
    print(f"  save1 rc={rc_s1}", flush=True)
    rc_rl, out_rl, err_rl = run_cli(["doc", "reload", "--project", PROJECT_UUID], timeout=120)
    print(f"  reload rc={rc_rl} {err_rl[:200]}", flush=True)

    run_cli(["pcb", "via-bond", *base], timeout=90)
    run_cli(["pcb", "pour-rebuild", *base], timeout=120)
    rc_s2, out_s2, _ = run_cli(["pcb", "save", *base], timeout=90)
    print(f"  save2 rc={rc_s2}", flush=True)

    rc_drc, out_drc, err_drc = run_cli(["pcb", "drc", *base], timeout=120)
    (DATA_DIR / "pcb_drc_r1.json").write_text(out_drc, encoding="utf-8")
    print(f"\n=== NATIVE PCB DRC (rc={rc_drc}) ===\n{out_drc[:1800]}\n{err_drc[:400]}", flush=True)

    rc_chk, out_chk, err_chk = run_cli(["pcb", "check", *base], timeout=120)
    (DATA_DIR / "pcb_check_r1.json").write_text(out_chk, encoding="utf-8")
    print(f"\n=== PCB DFM CHECK (rc={rc_chk}) ===\n{out_chk[:1000]}", flush=True)

    rc_rep, out_rep, _ = run_cli(["pcb", "report", *base], timeout=120)
    (DATA_DIR / "pcb_report_r1.json").write_text(out_rep, encoding="utf-8")
    print(f"\n=== PCB REPORT (rc={rc_rep}) ===\n{out_rep[:1000]}", flush=True)


if __name__ == "__main__":
    main()
