#!/usr/bin/env python3
"""
Apply astar_route_solution.json vias & tracks to PCB1 (031ddce73bf3cd5e) in
250-step saved `easyeda apply` chunks, rebuild pours, reload, bond vias, and run native DRC.
"""

import json
import math
import subprocess
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"
META = json.loads((EASYEDA_DIR / "PROJECT_META.json").read_text(encoding="utf-8"))

PROJECT_UUID = META["projectUuid"]
PCB_UUID = META["pcb"]["uuid"]


def run_cli(args: list[str], timeout: int = 600) -> tuple[int, str, str]:
    proc = subprocess.run(
        ["easyeda", *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
    )
    return proc.returncode, proc.stdout, proc.stderr


def merge_collinear(tracks: list[dict]) -> list[dict]:
    """Merge consecutive collinear segments sharing exact endpoint, net, layer, and width."""
    if not tracks:
        return []
    out = [dict(tracks[0])]
    for t in tracks[1:]:
        p = out[-1]
        if (
            p["net"] == t["net"]
            and p["layer"] == t["layer"]
            and abs(p["width"] - t["width"]) < 0.05
            and abs(p["x2"] - t["x1"]) < 0.05
            and abs(p["y2"] - t["y1"]) < 0.05
        ):
            dx1, dy1 = p["x2"] - p["x1"], p["y2"] - p["y1"]
            dx2, dy2 = t["x2"] - t["x1"], t["y2"] - t["y1"]
            l1, l2 = math.hypot(dx1, dy1), math.hypot(dx2, dy2)
            if l1 > 1e-6 and l2 > 1e-6:
                cross = abs(dx1 * dy2 - dy1 * dx2) / (l1 * l2)
                dot = (dx1 * dx2 + dy1 * dy2) / (l1 * l2)
                if cross < 1e-3 and dot > 0.99:
                    p["x2"], p["y2"] = t["x2"], t["y2"]
                    continue
        out.append(dict(t))
    return out


def main():
    sol = json.loads((DATA_DIR / "astar_route_solution.json").read_text(encoding="utf-8"))
    # Deduplicate vias by (x, y)
    seen_v = set()
    vias = []
    for v in sol["vias"]:
        k = (round(v["x"], 2), round(v["y"], 2))
        if k not in seen_v:
            seen_v.add(k)
            vias.append(v)

    tracks = merge_collinear(sol["tracks"])
    # Drop zero-length tracks
    tracks = [t for t in tracks if math.hypot(t["x2"] - t["x1"], t["y2"] - t["y1"]) >= 0.3]
    print(f"Prepared {len(vias)} unique vias + {len(tracks)} merged tracks (was {len(sol['tracks'])})", flush=True)

    steps_all = []
    for idx, v in enumerate(vias):
        steps_all.append({
            "id": f"via_{idx}",
            "action": "pcb.via.create",
            "payload": {
                "x": v["x"],
                "y": v["y"],
                "holeDiameter": v["hole"],
                "diameter": v["outer"],
                "net": v["net"],
            },
        })
    for idx, t in enumerate(tracks):
        steps_all.append({
            "id": f"trk_{idx}",
            "action": "pcb.line.create",
            "payload": {
                "startX": t["x1"],
                "startY": t["y1"],
                "endX": t["x2"],
                "endY": t["y2"],
                "layer": t["layer"],
                "lineWidth": t["width"],
                "net": t["net"],
            },
        })

    base = ["--project", PROJECT_UUID, "--doc", PCB_UUID]
    chunk_size = 250
    total_chunks = (len(steps_all) + chunk_size - 1) // chunk_size
    for ci in range(0, len(steps_all), chunk_size):
        chunk = list(steps_all[ci : ci + chunk_size])
        cno = ci // chunk_size + 1
        chunk.append({"id": f"save_c{cno}", "action": "pcb.save", "payload": {}, "assert": {"$.saved": "true"}})
        pb_path = DATA_DIR / f"playbook_pcb_route_c{cno}.json"
        j_path = DATA_DIR / f"playbook_pcb_route_c{cno}.journal.jsonl"
        if j_path.exists():
            j_path.unlink()
        pb = {
            "version": 1,
            "meta": {"name": f"pcb_route_c{cno}", "doc": PCB_UUID},
            "defaults": {"timeoutSec": 60, "retry": 1, "continueOnError": False},
            "steps": chunk,
        }
        pb_path.write_text(json.dumps(pb, indent=2) + "\n", encoding="utf-8")
        print(f"  Applying chunk {cno}/{total_chunks} ({len(chunk)-1} primitives)...", flush=True)
        rc, out, err = run_cli(["apply", str(pb_path), *base, "--json", "--quiet"], timeout=600)
        if rc != 0:
            raise RuntimeError(f"Chunk {cno} failed (rc={rc}):\nSTDOUT:{out[-600:]}\nSTDERR:{err[-600:]}")
        print(f"    chunk {cno}/{total_chunks} SAVED OK", flush=True)

    print("\n=== Rebuilding pours, saving, reloading, via-bond & running native DRC ===", flush=True)
    for label, cmd in [
        ("via-bond 1", ["pcb", "via-bond", *base]),
        ("pour-rebuild 1", ["pcb", "pour-rebuild", *base]),
        ("save 1", ["pcb", "save", *base]),
        ("doc reload", ["doc", "reload", "--project", PROJECT_UUID]),
        ("via-bond 2", ["pcb", "via-bond", *base]),
        ("pour-rebuild 2", ["pcb", "pour-rebuild", *base]),
        ("save 2", ["pcb", "save", *base]),
    ]:
        rc, out, err = run_cli(cmd, timeout=180)
        print(f"  [{label}] rc={rc} {err[:150]}", flush=True)

    rc_drc, out_drc, err_drc = run_cli(["pcb", "drc", *base], timeout=180)
    (DATA_DIR / "pcb_drc_post_astar.json").write_text(out_drc, encoding="utf-8")
    print(f"\n=== NATIVE PCB DRC POST-ASTAR (rc={rc_drc}) ===\n{err_drc[:800]}", flush=True)
    # Summarize DRC counts cleanly
    i = out_drc.find("{")
    if i >= 0:
        d = json.loads(out_drc[i:])
        for v in d.get("result", {}).get("violations", []):
            print(f"  DRC {v.get('name')}: count={v.get('count')}, groups={[(g.get('name'), g.get('count')) for g in v.get('list',[])]}", flush=True)


if __name__ == "__main__":
    main()
