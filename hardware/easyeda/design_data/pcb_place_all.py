#!/usr/bin/env python3
"""
Place all 99 components on PCB1 (031ddce73bf3cd5e) at exact enclosure-verified coordinates:
  Phase 1: Set layer (TOP vs BOTTOM) + rotation via declarative `easyeda apply` playbook
  Phase 2: Fresh `pcb list --include-bbox`, convert exact target center -> anchor, move all 99 parts
  Phase 3: Lock fixed mechanical parts (J1, J2, J3, SW1..SW6, LED1, LED2)
  Phase 4: Save -> doc reload -> fresh dump + layout-lint + Round 1 board-fitted stage-snapshot!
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
MODEL = json.loads((DATA_DIR / "design_model.json").read_text(encoding="utf-8"))

PROJECT_UUID = META["projectUuid"]
PCB_UUID = META["pcb"]["uuid"]
MM_TO_MIL = 39.37007874015748

FIXED_MECHANICAL = {
    "J1", "J2", "J3",
    "SW1", "SW2", "SW3", "SW4", "SW5", "SW6",
    "LED1", "LED2",
}


def run_cli(args: list[str], timeout: int = 300) -> tuple[int, str, str]:
    proc = subprocess.run(
        ["easyeda", *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
    )
    return proc.returncode, proc.stdout, proc.stderr


def parse_json(text: str) -> dict:
    i = text.find("{")
    if i < 0:
        return {"raw": text.strip()}
    return json.loads(text[i:])


def pcb_list_bbox() -> list[dict]:
    rc, out, err = run_cli(["pcb", "list", "--project", PROJECT_UUID, "--doc", PCB_UUID, "--include-bbox"], timeout=120)
    if rc != 0:
        raise RuntimeError(f"pcb list failed: {out}\n{err}")
    return parse_json(out)["result"]["components"]


def run_playbook(name: str, steps: list[dict]) -> dict:
    pb_path = DATA_DIR / f"playbook_{name}.json"
    j_path = DATA_DIR / f"playbook_{name}.journal.jsonl"
    if j_path.exists():
        j_path.unlink()
    pb = {
        "version": 1,
        "meta": {"name": name, "doc": PCB_UUID},
        "defaults": {"timeoutSec": 60, "retry": 1, "continueOnError": False},
        "steps": steps,
    }
    pb_path.write_text(json.dumps(pb, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"  Running playbook {pb_path.name} ({len(steps)} steps)...", flush=True)
    rc, out, err = run_cli(
        ["apply", str(pb_path), "--project", PROJECT_UUID, "--doc", PCB_UUID, "--json", "--quiet"],
        timeout=600,
    )
    if rc != 0:
        raise RuntimeError(f"Playbook {name} failed (rc={rc}):\nSTDOUT:{out[-800:]}\nSTDERR:{err[-800:]}")
    return parse_json(out)


def main():
    m_by_ref = {c["ref"]: c for c in MODEL["components"]}

    # Phase 1: Layer + Rotation
    print("\n=== PCB PHASE 1: Set layers (12 TOP, 87 BOTTOM) & rotations ===", flush=True)
    live = pcb_list_bbox()
    by_des = {c["designator"]: c for c in live}
    assert len(by_des) == 99, f"Expected 99 PCB parts, found {len(by_des)}"

    steps_p1 = []
    for ref, cm in m_by_ref.items():
        pc = by_des[ref]
        target_layer_num = 1 if cm["pcb"]["layer"] == "TOP" else 2
        target_layer_str = "top" if target_layer_num == 1 else "bottom"
        target_rot = int(cm["pcb"]["rotation"]) % 360
        cur_layer = int(pc.get("layer", 1))
        cur_rot = int(round(float(pc.get("rotation", 0)))) % 360
        patch = {}
        if pc.get("locked"):
            patch["locked"] = False
        if cur_layer != target_layer_num:
            patch["layer"] = target_layer_str
        if cur_rot != target_rot:
            patch["rotation"] = target_rot
        if patch:
            steps_p1.append({
                "id": f"lr_{ref}",
                "action": "pcb.component.modify",
                "payload": {"primitiveId": pc["primitiveId"], "patch": patch},
            })

    if steps_p1:
        steps_p1.append({"id": "save_p1", "action": "pcb.save", "payload": {}, "assert": {"$.saved": "true"}})
        run_playbook("pcb_layers_rot", steps_p1)
    else:
        print("  All layers & rotations already match.", flush=True)

    # Phase 2: Read fresh bboxes AFTER layer/rotation flips, compute exact bbox-center -> anchor move!
    print("\n=== PCB PHASE 2: Move all 99 components to exact enclosure coordinates ===", flush=True)
    live2 = pcb_list_bbox()
    by_des2 = {c["designator"]: c for c in live2}

    steps_p2 = []
    for ref, cm in m_by_ref.items():
        pc = by_des2[ref]
        bb = pc["bbox"]
        cur_cx = 0.5 * (bb["minX"] + bb["maxX"])
        cur_cy = 0.5 * (bb["minY"] + bb["maxY"])
        cur_x = float(pc["x"])
        cur_y = float(pc["y"])

        target_cx = float(cm["pcb"]["xMil"])
        target_cy = float(cm["pcb"]["yMil"])
        # Special mechanical envelope check for J1 USB-C: +0.80 mm bottom overhang (minY = -31.50 mil)
        if ref == "J1":
            h_mil = bb["maxY"] - bb["minY"]
            target_cy = round(-0.80 * MM_TO_MIL + 0.5 * h_mil, 2)
            print(f"  J1 height={h_mil/MM_TO_MIL:.2f}mm -> target_cy={target_cy:.2f}mil (minY=-0.80mm overhang)", flush=True)

        new_x = round(cur_x + (target_cx - cur_cx), 2)
        new_y = round(cur_y + (target_cy - cur_cy), 2)
        patch = {"x": new_x, "y": new_y}
        if ref in FIXED_MECHANICAL:
            patch["locked"] = True
        steps_p2.append({
            "id": f"mv_{ref}",
            "action": "pcb.component.modify",
            "payload": {"primitiveId": pc["primitiveId"], "patch": patch},
        })

    steps_p2.append({"id": "save_p2", "action": "pcb.save", "payload": {}, "assert": {"$.saved": "true"}})
    run_playbook("pcb_move_all", steps_p2)

    # Phase 3: Save -> doc reload -> fresh dump + layout-lint + Round 1 stage-snapshot!
    print("\n=== PCB PHASE 3: Reload, fresh dump, layout-lint & Round 1 visual snapshot ===", flush=True)
    base = ["--project", PROJECT_UUID, "--doc", PCB_UUID]
    rc_r, out_r, err_r = run_cli(["doc", "reload", "--project", PROJECT_UUID], timeout=120)
    print(f"  doc reload: rc={rc_r}", flush=True)
    if rc_r != 0:
        print(f"  reload err: {err_r[:300]}", flush=True)

    rc_d, out_d, _ = run_cli(["pcb", "dump", *base], timeout=120)
    if rc_d == 0:
        (DATA_DIR / "pcb_placed_dump.json").write_text(out_d, encoding="utf-8")
        print("  Saved pcb_placed_dump.json", flush=True)

    rc_ll, out_ll, _ = run_cli(["pcb", "layout-lint", *base], timeout=120)
    (DATA_DIR / "pcb_layout_lint_r1.json").write_text(out_ll, encoding="utf-8")
    print(f"  layout-lint rc={rc_ll}:\n{out_ll[:1200]}", flush=True)

    # Round 1 board-fitted stage-snapshot (TOP side + BOTTOM side)
    stages_root = DATA_DIR / "stages"
    stages_root.mkdir(parents=True, exist_ok=True)

    run_cli(["pcb", "view-side", "--side", "top", *base], timeout=60)
    rc_s1, out_s1, err_s1 = run_cli(
        ["pcb", "stage-snapshot", "--stage", "R1_placed_top", "--fit-mode", "board", "--out", str(stages_root), *base],
        timeout=120,
    )
    print(f"  stage-snapshot R1 TOP rc={rc_s1}: {out_s1[:500]} {err_s1[:200]}", flush=True)
    src_r1_top = stages_root / "R1_placed_top" / "snapshot.png"
    if src_r1_top.exists():
        shutil.copy2(src_r1_top, SNAP_DIR / "pcb_r1_placed_top.png")
        shutil.copy2(src_r1_top, BRAIN_DIR / "pcb_r1_placed_top.png")

    run_cli(["pcb", "view-side", "--side", "bottom", *base], timeout=60)
    rc_s2, out_s2, err_s2 = run_cli(
        ["pcb", "stage-snapshot", "--stage", "R1_placed_bottom", "--fit-mode", "board", "--out", str(stages_root), *base],
        timeout=120,
    )
    print(f"  stage-snapshot R1 BOTTOM rc={rc_s2}: {out_s2[:500]} {err_s2[:200]}", flush=True)
    src_r1_bot = stages_root / "R1_placed_bottom" / "snapshot.png"
    if src_r1_bot.exists():
        shutil.copy2(src_r1_bot, SNAP_DIR / "pcb_r1_placed_bottom.png")
        shutil.copy2(src_r1_bot, BRAIN_DIR / "pcb_r1_placed_bottom.png")

    # Restore TOP view
    run_cli(["pcb", "view-side", "--side", "top", *base], timeout=60)
    print("\nPCB PLACEMENT & ROUND 1 SNAPSHOTS COMPLETE!", flush=True)


if __name__ == "__main__":
    main()
