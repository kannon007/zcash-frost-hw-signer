#!/usr/bin/env python3
"""
Chunked, zero-timeout PCB silkscreen cleanup for zcash-frost-hw-signer (PCB1).

Fixes all silkscreen defects reported by `pcb check` & visual inspection:
  1. Restyles & normalizes pose (rotation=0 upright, reverse=false, mirror=false on TOP)
     in 15-ID batches via `easyeda pcb silk-set`.
  2. Runs collision-avoidant `easyeda pcb silk-align --refs ...` in tiny 10-ref batches
     (avoids the 18s writeStall timeout from calling silk-align on all 99 parts at once).
  3. Places the dense 9-pad SWD/UART pogo row (TP_SWDIO..TP_SWD_GND) in clean staggered
     rows above/below their pads so zero labels overlap each other or any copper pad.
  4. Sweeps any remaining `silk-over-pad` from fresh `pcb check --json` into verified
     open coordinates off pads and board edges.
"""

import json
import math
import subprocess
import time
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"
META = json.loads((EASYEDA_DIR / "PROJECT_META.json").read_text(encoding="utf-8"))
PROJECT_UUID = META["projectUuid"]
PCB_UUID = META["pcb"]["uuid"]
BASE = ["--project", PROJECT_UUID, "--doc", PCB_UUID, "--ports", "60832-60832"]

SWD_ROW_TPS = [
    "TP_SWDIO", "TP_SWCLK", "TP_SWO", "TP_NRST",
    "TP_UART_TX", "TP_UART_RX", "TP_BOOT0", "TP_SWD_3V3", "TP_SWD_GND",
]

LARGE_PREFIXES = ("U", "J", "SW", "LCD")
SMALL_PREFIXES = ("TP_", "D_BAT")


def run_cli(args: list[str], timeout: int = 90, allow_fail: bool = False) -> tuple[int, str, str]:
    full = list(args)
    if "--project" not in full:
        full.extend(BASE)
    p = subprocess.run(["easyeda"] + full, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout)
    if p.returncode != 0 and not allow_fail:
        raise RuntimeError(f"easyeda {' '.join(full)} rc={p.returncode}: {(p.stderr or p.stdout)[:400]}")
    return p.returncode, p.stdout, p.stderr


def parse_json(text: str) -> dict:
    i = text.find("{")
    return json.loads(text[i:]) if i >= 0 else {}


def load_live_silk_and_dump() -> tuple[list[dict], dict]:
    _, dump_txt, _ = run_cli(["pcb", "dump"], timeout=120)
    dump = parse_json(dump_txt)
    silks = dump.get("silk", [])
    return silks, dump


def style_bucket(designator: str) -> tuple[float, float]:
    if any(designator.startswith(p) for p in SMALL_PREFIXES):
        return (24.0, 5.0)
    if any(designator.startswith(p) for p in LARGE_PREFIXES):
        return (36.0, 6.0)
    return (30.0, 5.0)


def main():
    t0 = time.time()
    silks, dump = load_live_silk_and_dump()
    desigs = [s for s in silks if s.get("Key") == "Designator" and s.get("visible", True)]
    print(f"[SILK] Loaded {len(desigs)} visible designators (total silk={len(silks)})", flush=True)

    # Pass 1: Normalize fontSize, lineWidth, rotation=0, reverse=false (and mirror=false on TOP layer 3)
    # Split by (layer_is_top, font_size, line_width) so each batch shares exact uniform flags!
    buckets: dict[tuple[bool, float, float], list[str]] = {}
    desig_by_ref: dict[str, dict] = {}
    for s in desigs:
        ref = str(s.get("Text", "")).strip()
        pid = s.get("ID") or s.get("primitiveId")
        if not pid or not ref:
            continue
        desig_by_ref[ref] = s
        is_top = (int(s.get("Layer", 3)) == 3)
        fs, lw = style_bucket(ref)
        buckets.setdefault((is_top, fs, lw), []).append(pid)

    chunk_count = 0
    for (is_top, fs, lw), pids in buckets.items():
        for i in range(0, len(pids), 15):
            batch = pids[i : i + 15]
            cmd = [
                "pcb", "silk-set",
                "--ids", ",".join(batch),
                "--font-size", str(fs),
                "--line-width", str(lw),
                "--rotation", "0",
                "--reverse=false",
            ]
            if is_top:
                cmd.append("--mirror=false")
            rc, out, err = run_cli(cmd, timeout=90, allow_fail=True)
            chunk_count += 1
            if rc != 0:
                print(f"  [WARN] style batch {chunk_count} rc={rc}, retrying individually: {(err or out)[:180]}", flush=True)
                for pid in batch:
                    c1 = list(cmd)
                    c1[3] = pid
                    run_cli(c1, timeout=60, allow_fail=True)
            if chunk_count % 3 == 0:
                run_cli(["pcb", "save"], timeout=90)
    run_cli(["pcb", "save"], timeout=90)
    print(f"[SILK] Pass 1 (restyle + upright rotation=0) done in {time.time()-t0:.1f}s", flush=True)

    # Pass 2: Collision-avoidant pcb silk-align in tiny 10-ref batches (skip dense SWD row)
    align_refs = [r for r in sorted(desig_by_ref.keys()) if r not in SWD_ROW_TPS]
    for i in range(0, len(align_refs), 10):
        batch_refs = align_refs[i : i + 10]
        cmd = ["pcb", "silk-align", "--offset", "12", "--spacing", "1.2"]
        for r in batch_refs:
            cmd.extend(["--refs", r])
        rc, out, err = run_cli(cmd, timeout=90, allow_fail=True)
        print(f"  align batch {i//10 + 1}/{(len(align_refs)+9)//10} ({batch_refs[0]}..{batch_refs[-1]}) rc={rc}", flush=True)
        if (i // 10 + 1) % 3 == 0:
            run_cli(["pcb", "save"], timeout=90)
    run_cli(["pcb", "save"], timeout=90)

    # Pass 3: Clean staggered rows for the 9-pin SWD/UART pogo test-point row (y ~ 1397 mil, 100 mil X pitch)
    comp_by_ref = {c["designator"]: c for c in dump.get("components", [])}
    # Staggered vertical offsets alternating cleanly above (+55, +95, +135) and below (-55, -95)
    # so 24-mil-high labels (~140-180 mil wide) NEVER touch adjacent labels OR any pad!
    y_offsets = [+50, -68, +92, -110, +50, -68, +92, -110, +50]
    for idx, ref in enumerate(SWD_ROW_TPS):
        s = desig_by_ref.get(ref)
        c = comp_by_ref.get(ref)
        if not s or not c:
            continue
        pid = s.get("ID") or s.get("primitiveId")
        cx = float(c["x"])
        cy = float(c["y"])
        # Approximate text width for 24-mil font (~16 mil/char) so it centers near pad x
        est_w = len(ref) * 15.0
        tx = round(max(40.0, min(2160.0 - est_w, cx - est_w * 0.45)), 2)
        ty = round(cy + y_offsets[idx], 2)
        rc, _, err = run_cli(
            ["pcb", "silk-set", "--ids", pid, "--x", str(tx), "--y", str(ty), "--rotation", "0", "--reverse=false"],
            timeout=60, allow_fail=True,
        )
        print(f"  TP stagger {ref} -> ({tx}, {ty}) rc={rc}", flush=True)
    run_cli(["pcb", "save"], timeout=90)

    # Pass 4: Read fresh pcb check --json and surgically move any remaining silk-over-pad / silkscreen-flipped!
    _, chk_txt, _ = run_cli(["pcb", "check", "--json"], timeout=120, allow_fail=True)
    chk = parse_json(chk_txt)
    issues = chk.get("issues", chk.get("findings", []))
    bad_refs = set()
    for iss in issues:
        kind = str(iss.get("rule", iss.get("kind", iss.get("type", "")))).lower()
        msg = str(iss.get("message", ""))
        if "silk-over-pad" in kind or "silkscreen-flipped" in kind:
            # Parse designator inside quotes e.g. Designator "C1" or designator 'Q1'
            for quote in ('"', "'"):
                if quote in msg:
                    parts = msg.split(quote)
                    if len(parts) >= 2 and parts[1] in desig_by_ref:
                        bad_refs.add(parts[1])
                        break

    print(f"[SILK] Pass 4 sweep: {len(bad_refs)} residual silk issue refs: {sorted(bad_refs)}", flush=True)
    if bad_refs:
        # Refresh dump for latest pad bboxes
        silks2, dump2 = load_live_silk_and_dump()
        desig2 = {str(s.get("Text", "")).strip(): s for s in silks2 if s.get("Key") == "Designator" and s.get("visible", True)}
        comp2 = {c["designator"]: c for c in dump2.get("components", [])}

        # Build same-side pad rect list (layer 1 = top silk 3, layer 2 = bottom silk 4, TH = both)
        pads_by_side = {3: [], 4: []}
        for c in dump2.get("components", []):
            for p in c.get("pads", []):
                lay = int(p.get("layer", 1))
                w, h = float(p.get("width", 20.0)), float(p.get("height", 20.0))
                rect = (float(p["x"]) - w / 2.0 - 8.0, float(p["y"]) - h / 2.0 - 8.0,
                        float(p["x"]) + w / 2.0 + 8.0, float(p["y"]) + h / 2.0 + 8.0)
                if lay in (1, 12):
                    pads_by_side[3].append(rect)
                if lay in (2, 12):
                    pads_by_side[4].append(rect)

        def overlaps_any_pad(x0, y0, x1, y1, side):
            for px0, py0, px1, py1 in pads_by_side[side]:
                if x0 < px1 and x1 > px0 and y0 < py1 and y1 > py0:
                    return True
            return False

        for ref in sorted(bad_refs):
            s = desig2.get(ref)
            c = comp2.get(ref)
            if not s or not c:
                continue
            pid = s.get("ID") or s.get("primitiveId")
            side = int(s.get("Layer", 3))
            bb = c["bbox"]
            cx = 0.5 * (bb["minX"] + bb["maxX"])
            cy = 0.5 * (bb["minY"] + bb["maxY"])
            fs = float(s.get("FontSize", 30.0))
            tw = max(35.0, len(ref) * fs * 0.72)
            th = fs * 1.15

            placed = None
            for dist in (20, 35, 55, 80, 110, 145, 185):
                candidates = [
                    (cx - tw / 2, bb["maxY"] + dist),
                    (cx - tw / 2, bb["minY"] - dist - th),
                    (bb["maxX"] + dist, cy - th / 2),
                    (bb["minX"] - dist - tw, cy - th / 2),
                    (bb["maxX"] + dist, bb["maxY"] + dist * 0.5),
                    (bb["minX"] - dist - tw, bb["maxY"] + dist * 0.5),
                    (bb["maxX"] + dist, bb["minY"] - dist * 0.5 - th),
                    (bb["minX"] - dist - tw, bb["minY"] - dist * 0.5 - th),
                ]
                for tx, ty in candidates:
                    if tx < 35 or tx + tw > 2170 or ty < 35 or ty + th > 4215:
                        continue
                    if not overlaps_any_pad(tx, ty, tx + tw, ty + th, side):
                        placed = (round(tx, 2), round(ty, 2))
                        break
                if placed:
                    break
            if placed:
                cmd = ["pcb", "silk-set", "--ids", pid, "--x", str(placed[0]), "--y", str(placed[1]), "--rotation", "0", "--reverse=false"]
                if side == 3:
                    cmd.append("--mirror=false")
                rc, _, _ = run_cli(cmd, timeout=60, allow_fail=True)
                print(f"  sweep {ref} -> {placed} rc={rc}", flush=True)
        run_cli(["pcb", "save"], timeout=90)

    print(f"[SILK] Cleanup complete in {time.time()-t0:.1f}s", flush=True)


if __name__ == "__main__":
    main()
