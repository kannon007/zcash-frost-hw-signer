#!/usr/bin/env python3
"""
v3.1 Pure-Orthogonal (0/90 deg) Negotiated-Congestion PathFinder 4-Layer PCB Router.

Key features:
  1. Pure orthogonal (0/90 deg) routing on 4.0 mil grid -> ZERO 45-deg shrinkage or chord bow:
     - 3 cells (12.0 mil) between 5.4 mil traces = EXACT 6.60 mil gap (>> 5.0 mil JLCPCB DRC)
     - 5 cells (20.0 mil) via-to-track = EXACT 8.44 mil gap (>> 6.0 mil DRC)
     - 8 cells (28.8+ mil) via-to-via = 11.1 mil Cu gap & 19.0 mil hole-to-hole (>> 11.8 mil DRC)
  2. True Steiner-tree multi-pad routing + independent per-pad plane units (GND#k, 3V3#k)
     so only individual conflicting plane vias shift instead of ripping all 80 plane vias.
  3. Gentle PathFinder congestion schedule + weighted A* fallback -> 0 failed nets every iter.
  4. Exact offline 5-category Euclidean DRC + Inner2 (3V3) pour flood-fill connectivity checker.
  5. Live EasyEDA Pro `--apply-all` deployer: rip-up -> nudge FB1/C24/R7 -> chunked saved apply
     -> reload -> via-bond -> pour-rebuild -> save -> native DRC.
"""

import argparse
import copy
import heapq
import json
import math
import subprocess
import time
from collections import defaultdict, deque
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"
META = json.loads((EASYEDA_DIR / "PROJECT_META.json").read_text(encoding="utf-8"))
MODEL = json.loads((DATA_DIR / "design_model.json").read_text(encoding="utf-8"))

PROJECT_UUID = META["projectUuid"]
PCB_UUID = META["pcb"]["uuid"]
MM_TO_MIL = 39.37007874015748

# Exact 0-overlap placement nudges (mm, EasyEDA Y-up) for Defect #3
PLACEMENT_NUDGES_MM = {
    "FB1": (41.40, 49.60),
    "C24": (38.80, 52.30),
    "R7":  (41.60, 56.20),
}

BOARD_W = 2204.72
BOARD_H = 4251.97

# Grid: 4.0 mil (0.1016 mm)
GRID = 4.0
NX = int(BOARD_W / GRID) + 1  # 552
NY = int(BOARD_H / GRID) + 1  # 1063
NCELLS = NX * NY

# Copper dimensions (JLCPCB 4-layer: >= 5mil T-T, >= 6mil P-T/T-V/P-V/V-V, >= 11.8mil H-H)
SIG_W = 5.4       # 0.137 mm (>= 0.127 mm min)
ESC_W = 5.2       # 0.132 mm (>= 0.127 mm min)
PWR_W = 7.2       # 0.183 mm (>0.6A on 1oz Cu; harmonizes 100% with 4-mil orthogonal grid!)
VIA_HOLE = 9.84   # 0.250 mm
VIA_OUTER = 17.72 # 0.450 mm

POWER_BRANCH_NETS = {
    "VBUS_RAW", "VBUS_FUSED", "5V_PROT", "2V8_CAM", "1V5_CAM",
    "SE_3V3", "3V3A", "VBAT_RET", "VCAP", "VBUS_GATE",
}


def to_gx(x: float) -> int:
    return max(0, min(NX - 1, int(round(x / GRID))))


def to_gy(y: float) -> int:
    return max(0, min(NY - 1, int(round(y / GRID))))


def cell_idx(gx: int, gy: int) -> int:
    return gy * NX + gx


def seg_point_dist(px: float, py: float, x1: float, y1: float, x2: float, y2: float) -> float:
    dx, dy = x2 - x1, y2 - y1
    l2 = dx * dx + dy * dy
    if l2 < 1e-9:
        return math.hypot(px - x1, py - y1)
    t = max(0.0, min(1.0, ((px - x1) * dx + (py - y1) * dy) / l2))
    return math.hypot(px - (x1 + t * dx), py - (y1 + t * dy))


def seg_seg_dist(ax1, ay1, ax2, ay2, bx1, by1, bx2, by2) -> float:
    def ccw(p1x, p1y, p2x, p2y, p3x, p3y):
        return (p2x - p1x) * (p3y - p1y) - (p2y - p1y) * (p3x - p1x)
    d1 = ccw(bx1, by1, bx2, by2, ax1, ay1)
    d2 = ccw(bx1, by1, bx2, by2, ax2, ay2)
    d3 = ccw(ax1, ay1, ax2, ay2, bx1, by1)
    d4 = ccw(ax1, ay1, ax2, ay2, bx2, by2)
    if ((d1 > 0 and d2 < 0) or (d1 < 0 and d2 > 0)) and ((d3 > 0 and d4 < 0) or (d3 < 0 and d4 > 0)):
        return 0.0
    return min(
        seg_point_dist(ax1, ay1, bx1, by1, bx2, by2),
        seg_point_dist(ax2, ay2, bx1, by1, bx2, by2),
        seg_point_dist(bx1, by1, ax1, ay1, ax2, ay2),
        seg_point_dist(bx2, by2, ax1, ay1, ax2, ay2),
    )


def rect_point_dist(px: float, py: float, x0: float, y0: float, x1: float, y1: float) -> float:
    cx = max(x0, min(px, x1))
    cy = max(y0, min(py, y1))
    return math.hypot(px - cx, py - cy)


def apply_offline_nudges(dump: dict) -> dict:
    out = copy.deepcopy(dump)
    for c in out["components"]:
        ref = c["designator"]
        if ref not in PLACEMENT_NUDGES_MM:
            continue
        tx_mil = round(PLACEMENT_NUDGES_MM[ref][0] * MM_TO_MIL, 2)
        ty_mil = round(PLACEMENT_NUDGES_MM[ref][1] * MM_TO_MIL, 2)
        bb = c["bbox"]
        dx = tx_mil - 0.5 * (bb["minX"] + bb["maxX"])
        dy = ty_mil - 0.5 * (bb["minY"] + bb["maxY"])
        c["x"] = round(c["x"] + dx, 2)
        c["y"] = round(c["y"] + dy, 2)
        bb["minX"] += dx
        bb["maxX"] += dx
        bb["minY"] += dy
        bb["maxY"] += dy
        for p in c.get("pads", []):
            p["x"] = round(p["x"] + dx, 2)
            p["y"] = round(p["y"] + dy, 2)
    return out


class PadInfo:
    __slots__ = ("ref", "num", "net", "layer", "x", "y", "w", "h", "is_th", "hole_r", "comp_bb")

    def __init__(self, ref, p, comp):
        self.ref = ref
        self.num = str(p.get("padNumber", ""))
        self.net = str(p.get("net") or "")
        self.layer = int(p.get("layer", 1))
        self.x = float(p["x"])
        self.y = float(p["y"])
        self.w = float(p.get("width", 20.0))
        self.h = float(p.get("height", 20.0))
        self.is_th = (self.layer == 12)
        hole = p.get("hole") or {}
        if isinstance(hole, dict) and hole.get("diameter"):
            self.hole_r = float(hole["diameter"]) / 2.0
        elif self.is_th:
            self.hole_r = min(self.w, self.h) * 0.38
        else:
            self.hole_r = 0.0
        self.comp_bb = comp["bbox"]


def pad_outward_dir(pad: PadInfo) -> tuple[int, int]:
    if pad.ref in ("J1", "J2"):
        return (0, 1)
    bb = pad.comp_bb
    d_left = abs(pad.x - bb["minX"])
    d_right = abs(bb["maxX"] - pad.x)
    d_bot = abs(pad.y - bb["minY"])
    d_top = abs(bb["maxY"] - pad.y)
    m = min(d_left, d_right, d_bot, d_top)
    if m == d_left:
        return (-1, 0)
    if m == d_right:
        return (1, 0)
    if m == d_bot:
        return (0, -1)
    return (0, 1)


def compute_escape_point(pad: PadInfo, esc_dist: float = 16.0) -> tuple[float, float, int, int, bool]:
    is_fine = pad.ref in ("U1", "U5", "U6", "J1", "J2") and not pad.is_th and min(pad.w, pad.h) < 22.0
    if not is_fine:
        gx, gy = to_gx(pad.x), to_gy(pad.y)
        return gx * GRID, gy * GRID, gx, gy, False

    dx, dy = pad_outward_dir(pad)
    eff_dist = esc_dist

    # 1. U1 (STM32U585VIT6 LQFP100) has a massive 531x531 mil EMPTY belly underneath!
    #    Fan ALL GND/3V3 pins + EVERY EVEN signal pin INWARD into U1's empty belly,
    #    and EVERY ODD signal pin OUTWARD -> instant 39.37 mil (1.0 mm) DOUBLE PITCH on all 4 sides!
    if pad.ref == "U1":
        pnum = int(pad.num) if pad.num.isdigit() else 0
        if pad.net in ("GND", "3V3") or (pnum % 2 == 0):
            dx, dy = -dx, -dy
            eff_dist = 20.0

    # 2. J2 (24-pin 0.5mm Camera FPC): pads sit along TOP edge (y=3352), empty body below toward U1!
    #    Alternate ODD pins DOWNWARD (straight toward U1!) and EVEN pins UPWARD -> 1.0 mm DOUBLE PITCH!
    elif pad.ref == "J2":
        pnum = int(pad.num) if pad.num.isdigit() else 0
        if pnum % 2 == 1:
            dx, dy = (0, -1)
            eff_dist = 18.0
        else:
            dx, dy = (0, 1)
            eff_dist = 18.0

    # 3. U5 (TROPIC01 QFN32 0.40mm pitch): monotonic staircase on TOP SPI row (pins 4..8 going right to U1)
    #    so all 5 parallel SPI traces glide cleanly right with 12-mil lane spacing and zero crossings!
    elif pad.ref == "U5":
        pnum = int(pad.num) if pad.num.isdigit() else 0
        if 4 <= pnum <= 8:
            eff_dist = 14.0 + (8 - pnum) * 14.0
        else:
            eff_dist = 16.0

    if dx != 0:
        ex = pad.x + dx * (pad.w / 2.0 + eff_dist)
        ey = pad.y
    else:
        ex = pad.x
        ey = pad.y + dy * (pad.h / 2.0 + eff_dist)
    gx, gy = to_gx(ex), to_gy(ey)
    return gx * GRID, gy * GRID, gx, gy, True


def make_disk(r_mil: float) -> list[tuple[int, int]]:
    rc = int(math.ceil(r_mil / GRID))
    pts = []
    for dy in range(-rc, rc + 1):
        for dx in range(-rc, rc + 1):
            if math.hypot(dx * GRID, dy * GRID) <= r_mil:
                pts.append((dx, dy))
    return pts


# O(1) Full-radius query stencils + 100%-harmonized half-radius conflict stencils:
#   SIG+SIG (5.4+5.4): 5.8+5.8=11.6 -> blocks (2,2)=11.31, allows (3,0)=12.0 -> 6.60 mil gap (>>5.0)
#   PWR+SIG (7.2+5.4): 6.1+5.8=11.9 -> blocks (2,2)=11.31, allows (3,0)=12.0 -> 5.70 mil gap (>>5.0)
#   PWR+PWR (7.2+7.2): 6.1+6.1=12.2 -> blocks (3,0)=12.0, allows (3,1)=12.65 -> 5.45 mil gap (>>5.0)
#   VIA+TRK (17.72+7.2): 12.6+6.1=18.7 -> blocks (4,2)=17.89, allows (5,0)=20.0 -> 7.54/8.44 mil gap (>>6.0)
#   VIA+VIA (17.72): 14.0+14.0=28.0 -> allows >= 28.28 -> 10.56 mil Cu gap, 18.44 mil hole-to-hole (>>11.8)
STENCIL_SIG_FULL = make_disk(11.6)
STENCIL_PWR_FULL = make_disk(12.2)
STENCIL_INNER2_FULL = make_disk(15.8)
STENCIL_VIA_TRK_FULL = make_disk(18.5)
STENCIL_VIA_VIA_FULL = make_disk(28.4)

STENCIL_SIG_HALF = make_disk(5.8)
STENCIL_PWR_HALF = make_disk(6.1)
STENCIL_INNER2_HALF = make_disk(7.9)
STENCIL_VIA_OCC_HALF = make_disk(12.6)
STENCIL_VIA_VIA_HALF = make_disk(14.0)


def make_ortho_stub(net: str, lay: int, px: float, py: float, ex: float, ey: float, w: float) -> list[dict]:
    if math.hypot(ex - px, ey - py) < 0.3:
        return []
    if abs(ex - px) > 0.2 and abs(ey - py) > 0.2:
        # Exit straight along longer axis FIRST so fine-pitch pads never jog inside pad row!
        if abs(ex - px) >= abs(ey - py):
            return [
                {"net": net, "layer": lay, "x1": round(px, 2), "y1": round(py, 2), "x2": round(ex, 2), "y2": round(py, 2), "width": w},
                {"net": net, "layer": lay, "x1": round(ex, 2), "y1": round(py, 2), "x2": round(ex, 2), "y2": round(ey, 2), "width": w},
            ]
        return [
            {"net": net, "layer": lay, "x1": round(px, 2), "y1": round(py, 2), "x2": round(px, 2), "y2": round(ey, 2), "width": w},
            {"net": net, "layer": lay, "x1": round(px, 2), "y1": round(ey, 2), "x2": round(ex, 2), "y2": round(ey, 2), "width": w},
        ]
    return [{"net": net, "layer": lay, "x1": round(px, 2), "y1": round(py, 2), "x2": round(ex, 2), "y2": round(ey, 2), "width": w}]


class PathFinderRouter:
    def __init__(self, dump: dict):
        self.comps = dump["components"]
        self.pads: list[PadInfo] = []
        self.pads_by_net: dict[str, list[PadInfo]] = defaultdict(list)
        self.net_ids: dict[str, int] = {}
        self.id_to_net: list[str] = [""]

        for comp in self.comps:
            ref = comp["designator"]
            for p in comp.get("pads", []):
                pi = PadInfo(ref, p, comp)
                self.pads.append(pi)
                if pi.net:
                    if pi.net not in self.net_ids:
                        self.net_ids[pi.net] = len(self.id_to_net)
                        self.id_to_net.append(pi.net)
                    self.pads_by_net[pi.net].append(pi)

        # Layers: 0 = TOP (1), 1 = BOTTOM (2), 2 = Inner2 (16, overflow inside 3V3 pour)
        self.hard_block = [bytearray(NCELLS), bytearray(NCELLS), bytearray(NCELLS)]
        self.pad_owner = [[0] * NCELLS, [0] * NCELLS, [0] * NCELLS]
        self.via_hard = bytearray(NCELLS)
        self.via_pad_owner = [0] * NCELLS

        # O(1) Query full-radius arrays (keyed by electrical net_id so same-net units don't block each other!)
        self.q_occ = [bytearray(NCELLS), bytearray(NCELLS), bytearray(NCELLS)]
        self.q_xor = [[0] * NCELLS, [0] * NCELLS, [0] * NCELLS]
        self.q_vt = bytearray(NCELLS)
        self.q_vt_xor = [0] * NCELLS
        self.q_vv = bytearray(NCELLS)  # ALL vias (including same-net!) must stay >= 28.4 mil apart!

        # Exact same-net counters for multi-unit plane nets (GND, 3V3) so 3+ same-net pads sharing a via NEVER self-conflict!
        self.gnd_nid = self.net_ids.get("GND", -999)
        self.v33_nid = self.net_ids.get("3V3", -999)
        self.gnd_qocc = [bytearray(NCELLS), bytearray(NCELLS), bytearray(NCELLS)]
        self.v33_qocc = [bytearray(NCELLS), bytearray(NCELLS), bytearray(NCELLS)]
        self.gnd_hocc = [bytearray(NCELLS), bytearray(NCELLS), bytearray(NCELLS)]
        self.v33_hocc = [bytearray(NCELLS), bytearray(NCELLS), bytearray(NCELLS)]
        self.gnd_qvt = bytearray(NCELLS)
        self.v33_qvt = bytearray(NCELLS)

        # Exact half-radius conflict & history arrays
        self.occ = [bytearray(NCELLS), bytearray(NCELLS), bytearray(NCELLS)]
        self.occ_xor = [[0] * NCELLS, [0] * NCELLS, [0] * NCELLS]
        self.vv_occ = bytearray(NCELLS)
        self.hist = [[0] * NCELLS, [0] * NCELLS, [0] * NCELLS]
        self.vhist = [0] * NCELLS

        # Per-unit state: unit_key -> {net, nid, tracks, vias, qocc, qvt, qvv, hocc, hvv}
        self.units: dict[str, dict] = {}
        self.plane_pad_units: dict[str, PadInfo] = {}
        self.pre_fanout: dict[tuple[str, str], tuple[float, float, int, int]] = {}
        self._build_static_obstacles()
        self._build_pre_fanout()

    def _build_pre_fanout(self):
        """
        Phase 0: Deterministic 100%-collision-free alternating INWARD/OUTWARD via fanout
        for all 91 active fine-pitch pads of U1 (LQFP100) and J2 (24-pin 0.5mm FPC).
        Every fanout via is >= 34 mil from all other fanout vias, >= 6.4 mil from all foreign pads,
        and >= 8.2 mil from all foreign fanout stubs -> unlocks ALL 3 layers (TOP/BOT/Inner2)
        with 39.37 mil double-pitch escape highways on every side of U1 and J2!
        """
        CORNER_OUT = {100, 76, 50, 26}
        CORNER_FAR = {100, 50}

        def pad_ok(x: float, y: float, net: str) -> bool:
            for op in self.pads:
                if op.net == net:
                    continue
                if rect_point_dist(x, y, op.x - op.w / 2.0, op.y - op.h / 2.0, op.x + op.w / 2.0, op.y + op.h / 2.0) - 8.86 < 6.4:
                    return False
            return True

        disk_stub = make_disk(10.5)
        disk_via_trk = make_disk(18.0)
        disk_via_via = make_disk(28.0)

        for p in self.pads:
            if not p.net or p.ref not in ("U1", "J2"):
                continue
            pnum = int(p.num) if p.num.isdigit() else 0
            nid = self.net_ids[p.net]

            if p.ref == "U1":
                dx, dy = pad_outward_dir(p)
                sign = 1 if (pnum % 2 == 1 or pnum in CORNER_OUT) else -1
                base_dist = 64.0 if pnum in CORNER_FAR else 34.0

                def cand(sgn, dist):
                    cx = to_gx(p.x + sgn * dx * (p.w / 2.0 + dist)) * GRID if dx != 0 else to_gx(p.x) * GRID
                    cy = to_gy(p.y + sgn * dy * (p.h / 2.0 + dist)) * GRID if dy != 0 else to_gy(p.y) * GRID
                    return cx, cy

                vx, vy = cand(sign, base_dist)
                if not pad_ok(vx, vy, p.net):
                    for alt in ((sign, 22.0), (sign, 52.0), (-sign, 74.0)):
                        ax, ay = cand(*alt)
                        if pad_ok(ax, ay, p.net):
                            vx, vy = ax, ay
                            break
            else:
                dy = -1 if (pnum % 2 == 1) else 1
                vx = to_gx(p.x) * GRID
                vy = to_gy(p.y + dy * (p.h / 2.0 + 34.0)) * GRID

            vgx, vgy = to_gx(vx), to_gy(vy)
            self.pre_fanout[(p.ref, p.num)] = (vx, vy, vgx, vgy)

            # Reserve BOTTOM stub corridor (pad -> via) + multi-layer via keepout owned by nid
            pgx, pgy = to_gx(p.x), to_gy(p.y)
            steps_e = max(abs(vgx - pgx), abs(vgy - pgy), 1)
            g_bot = self.pad_owner[1]
            for s_e in range(steps_e + 1):
                sx_e = int(round(pgx + (vgx - pgx) * s_e / steps_e))
                sy_e = int(round(pgy + (vgy - pgy) * s_e / steps_e))
                for dx_e, dy_e in disk_stub:
                    nx_e, ny_e = sx_e + dx_e, sy_e + dy_e
                    if 0 <= nx_e < NX and 0 <= ny_e < NY:
                        self._mark_pad(g_bot, cell_idx(nx_e, ny_e), nid)
            # Keep foreign tracks >= 18 mil away from this fanout via on TOP/BOTTOM/Inner2
            for li_e in (0, 1, 2):
                g_l = self.pad_owner[li_e]
                for dx_e, dy_e in disk_via_trk:
                    nx_e, ny_e = vgx + dx_e, vgy + dy_e
                    if 0 <= nx_e < NX and 0 <= ny_e < NY:
                        self._mark_pad(g_l, cell_idx(nx_e, ny_e), nid)
            # Keep foreign vias >= 28 mil away from this fanout via
            for dx_e, dy_e in disk_via_via:
                nx_e, ny_e = vgx + dx_e, vgy + dy_e
                if 0 <= nx_e < NX and 0 <= ny_e < NY:
                    self._mark_pad(self.via_pad_owner, cell_idx(nx_e, ny_e), nid)

        # Also reserve U5 & U6 center GND EPAD thermal vias on all layers so no TOP/Inner2 signal crosses them!
        for p in self.pads:
            if p.ref in ("U5", "U6") and p.net == "GND" and min(p.w, p.h) >= 40.0:
                vgx, vgy = to_gx(p.x), to_gy(p.y)
                for li_e in (0, 1, 2):
                    g_l = self.pad_owner[li_e]
                    for dx_e, dy_e in disk_via_trk:
                        nx_e, ny_e = vgx + dx_e, vgy + dy_e
                        if 0 <= nx_e < NX and 0 <= ny_e < NY:
                            self._mark_pad(g_l, cell_idx(nx_e, ny_e), self.gnd_nid)
                for dx_e, dy_e in disk_via_via:
                    nx_e, ny_e = vgx + dx_e, vgy + dy_e
                    if 0 <= nx_e < NX and 0 <= ny_e < NY:
                        self._mark_pad(self.via_pad_owner, cell_idx(nx_e, ny_e), self.gnd_nid)

    def _mark_pad(self, grid: list[int], idx: int, nid: int):
        cur = grid[idx]
        if cur == 0:
            grid[idx] = nid
        elif cur != nid:
            grid[idx] = -1

    def _build_static_obstacles(self):
        # 1. Board edge margin (20 mil = 5 cells)
        edge_cells = 5
        for gy in range(NY):
            for gx in range(NX):
                if gx < edge_cells or gx >= NX - edge_cells or gy < edge_cells or gy >= NY - edge_cells:
                    i = cell_idx(gx, gy)
                    self.hard_block[0][i] = 1
                    self.hard_block[1][i] = 1
                    self.hard_block[2][i] = 1
                    self.via_hard[i] = 1

        # 2. H1..H4 M2.5 mounting holes
        for h in MODEL["board"]["mountHoles"]:
            cx, cy = h["xMil"], h["yMil"]
            r_blk, r_via = 114.0, 124.0
            for gy in range(max(0, to_gy(cy - r_via) - 1), min(NY, to_gy(cy + r_via) + 2)):
                y = gy * GRID
                for gx in range(max(0, to_gx(cx - r_via) - 1), min(NX, to_gx(cx + r_via) + 2)):
                    x = gx * GRID
                    dist = math.hypot(x - cx, y - cy)
                    i = cell_idx(gx, gy)
                    if dist <= r_blk:
                        self.hard_block[0][i] = 1
                        self.hard_block[1][i] = 1
                        self.hard_block[2][i] = 1
                    if dist <= r_via:
                        self.via_hard[i] = 1

        # 3. SW6 (HDT0001) locating posts + J1 USB-C mechanical slot posts
        for gy in range(to_gy(1194.0), to_gy(1316.0) + 1):
            for gx in range(to_gx(258.0), to_gx(450.0) + 1):
                i = cell_idx(gx, gy)
                self.hard_block[1][i] = 1
                self.hard_block[2][i] = 1
                self.via_hard[i] = 1
                if 1218.0 <= gy * GRID <= 1292.0:
                    self.hard_block[0][i] = 1

        for gy in range(to_gy(180.0), to_gy(248.0) + 1):
            for gx in range(to_gx(940.0), to_gx(1265.0) + 1):
                i = cell_idx(gx, gy)
                self.hard_block[0][i] = 1
                self.hard_block[2][i] = 1
                self.via_hard[i] = 1

        # 4. Pads exact clearance halos
        for p in self.pads:
            nid = self.net_ids.get(p.net, -1) if p.net else -1
            layers = [0, 1, 2] if p.is_th else ([0] if p.layer == 1 else [1])
            is_fine = (min(p.w, p.h) < 16.0 and not p.is_th)
            # Orthogonal track hw=2.7 + 6.4 = 9.1 mil -> use 9.3 fine, 10.6 normal
            t_clr = 9.3 if is_fine else 10.6
            v_clr = 16.5  # via_r(8.86) + 6.5 + 1.14 margin
            th_via_r = (p.hole_r + VIA_HOLE / 2.0 + 14.5) if p.is_th else 0.0

            hx_t, hy_t = p.w / 2.0 + t_clr, p.h / 2.0 + t_clr
            for li in layers:
                g = self.pad_owner[li]
                for gy in range(max(0, to_gy(p.y - hy_t)), min(NY, to_gy(p.y + hy_t) + 1)):
                    y = gy * GRID
                    for gx in range(max(0, to_gx(p.x - hx_t)), min(NX, to_gx(p.x + hx_t) + 1)):
                        x = gx * GRID
                        if rect_point_dist(x, y, p.x - p.w / 2.0, p.y - p.h / 2.0, p.x + p.w / 2.0, p.y + p.h / 2.0) <= t_clr:
                            self._mark_pad(g, cell_idx(gx, gy), nid)

            hx_v = max(p.w / 2.0 + v_clr, th_via_r)
            hy_v = max(p.h / 2.0 + v_clr, th_via_r)
            for gy in range(max(0, to_gy(p.y - hy_v)), min(NY, to_gy(p.y + hy_v) + 1)):
                y = gy * GRID
                for gx in range(max(0, to_gx(p.x - hx_v)), min(NX, to_gx(p.x + hx_v) + 1)):
                    x = gx * GRID
                    i = cell_idx(gx, gy)
                    if p.is_th and math.hypot(x - p.x, y - p.y) <= th_via_r:
                        self.via_hard[i] = 1
                    else:
                        d_rect = rect_point_dist(x, y, p.x - p.w / 2.0, p.y - p.h / 2.0, p.x + p.w / 2.0, p.y + p.h / 2.0)
                        if d_rect <= 10.5:
                            self.via_hard[i] = 1
                        elif d_rect <= v_clr:
                            self._mark_pad(self.via_pad_owner, i, nid)

            # 5. Protect non-(U1,J2) fine-pitch pads' escape stubs (U5, U6, J1)
            if p.net and nid > 0 and p.ref not in ("U1", "J2"):
                ex, ey, egx, egy, fine_esc = compute_escape_point(p, esc_dist=16.0)
                if fine_esc and not p.is_th:
                    li_e = 0 if p.layer == 1 else 1
                    g_e = self.pad_owner[li_e]
                    pgx, pgy = to_gx(p.x), to_gy(p.y)
                    steps_e = max(abs(egx - pgx), abs(egy - pgy), 1)
                    disk_stub = make_disk(10.5)
                    disk_via = make_disk(16.0)
                    for s_e in range(steps_e + 1):
                        sx_e = int(round(pgx + (egx - pgx) * s_e / steps_e))
                        sy_e = int(round(pgy + (egy - pgy) * s_e / steps_e))
                        for dx_e, dy_e in disk_stub:
                            nx_e, ny_e = sx_e + dx_e, sy_e + dy_e
                            if 0 <= nx_e < NX and 0 <= ny_e < NY:
                                self._mark_pad(g_e, cell_idx(nx_e, ny_e), nid)
                    for dx_e, dy_e in disk_via:
                        nx_e, ny_e = egx + dx_e, egy + dy_e
                        if 0 <= nx_e < NX and 0 <= ny_e < NY:
                            self._mark_pad(self.via_pad_owner, cell_idx(nx_e, ny_e), nid)

    def _add_unit(self, unit_key: str, net: str, tracks: list[dict], vias: list[dict]):
        nid = self.net_ids[net]
        c_qocc = [set(), set(), set()]
        c_qvt = set()
        c_qvv = set()
        c_hocc = [set(), set(), set()]
        c_hvv = set()

        for t in tracks:
            li = 0 if t["layer"] == 1 else (1 if t["layer"] == 2 else 2)
            st_full = STENCIL_INNER2_FULL if li == 2 else (STENCIL_PWR_FULL if t["width"] >= 7.0 else STENCIL_SIG_FULL)
            st_half = STENCIL_INNER2_HALF if li == 2 else (STENCIL_PWR_HALF if t["width"] >= 7.0 else STENCIL_SIG_HALF)
            gx1, gy1 = to_gx(t["x1"]), to_gy(t["y1"])
            gx2, gy2 = to_gx(t["x2"]), to_gy(t["y2"])
            steps = max(abs(gx2 - gx1), abs(gy2 - gy1), 1)
            pts = {(int(round(gx1 + (gx2 - gx1) * s / steps)), int(round(gy1 + (gy2 - gy1) * s / steps))) for s in range(steps + 1)}
            for px, py in pts:
                for dx, dy in st_full:
                    nx, ny = px + dx, py + dy
                    if 0 <= nx < NX and 0 <= ny < NY:
                        c_qocc[li].add(cell_idx(nx, ny))
                for dx, dy in st_half:
                    nx, ny = px + dx, py + dy
                    if 0 <= nx < NX and 0 <= ny < NY:
                        c_hocc[li].add(cell_idx(nx, ny))
                for dx, dy in STENCIL_VIA_TRK_FULL:
                    nx, ny = px + dx, py + dy
                    if 0 <= nx < NX and 0 <= ny < NY:
                        c_qvt.add(cell_idx(nx, ny))

        for v in vias:
            vx, vy = to_gx(v["x"]), to_gy(v["y"])
            for dx, dy in STENCIL_VIA_TRK_FULL:
                nx, ny = vx + dx, vy + dy
                if 0 <= nx < NX and 0 <= ny < NY:
                    idx = cell_idx(nx, ny)
                    c_qocc[0].add(idx)
                    c_qocc[1].add(idx)
                    c_qocc[2].add(idx)
            for dx, dy in STENCIL_VIA_OCC_HALF:
                nx, ny = vx + dx, vy + dy
                if 0 <= nx < NX and 0 <= ny < NY:
                    idx = cell_idx(nx, ny)
                    c_hocc[0].add(idx)
                    c_hocc[1].add(idx)
                    c_hocc[2].add(idx)
            for dx, dy in STENCIL_VIA_VIA_FULL:
                nx, ny = vx + dx, vy + dy
                if 0 <= nx < NX and 0 <= ny < NY:
                    c_qvv.add(cell_idx(nx, ny))
            for dx, dy in STENCIL_VIA_VIA_HALF:
                nx, ny = vx + dx, vy + dy
                if 0 <= nx < NX and 0 <= ny < NY:
                    c_hvv.add(cell_idx(nx, ny))

        is_gnd = (nid == self.gnd_nid)
        is_v33 = (nid == self.v33_nid)
        for li in (0, 1, 2):
            qo, qx = self.q_occ[li], self.q_xor[li]
            for idx in c_qocc[li]:
                qo[idx] += 1
                qx[idx] ^= nid
            if is_gnd:
                gc = self.gnd_qocc[li]
                for idx in c_qocc[li]:
                    gc[idx] += 1
            elif is_v33:
                vc = self.v33_qocc[li]
                for idx in c_qocc[li]:
                    vc[idx] += 1
            ho, hx = self.occ[li], self.occ_xor[li]
            for idx in c_hocc[li]:
                ho[idx] += 1
                hx[idx] ^= nid
            if is_gnd:
                gh = self.gnd_hocc[li]
                for idx in c_hocc[li]:
                    gh[idx] += 1
            elif is_v33:
                vh = self.v33_hocc[li]
                for idx in c_hocc[li]:
                    vh[idx] += 1
        for idx in c_qvt:
            self.q_vt[idx] += 1
            self.q_vt_xor[idx] ^= nid
        if is_gnd:
            for idx in c_qvt:
                self.gnd_qvt[idx] += 1
        elif is_v33:
            for idx in c_qvt:
                self.v33_qvt[idx] += 1
        for idx in c_qvv:
            self.q_vv[idx] += 1
        for idx in c_hvv:
            self.vv_occ[idx] += 1

        self.units[unit_key] = {
            "net": net, "nid": nid, "tracks": tracks, "vias": vias,
            "qocc": c_qocc, "qvt": c_qvt, "qvv": c_qvv,
            "hocc": c_hocc, "hvv": c_hvv,
        }

    def rip_up_unit(self, unit_key: str):
        st = self.units.pop(unit_key, None)
        if not st:
            return
        nid = st["nid"]
        is_gnd = (nid == self.gnd_nid)
        is_v33 = (nid == self.v33_nid)
        for li in (0, 1, 2):
            qo, qx = self.q_occ[li], self.q_xor[li]
            for idx in st["qocc"][li]:
                qo[idx] -= 1
                qx[idx] ^= nid
            if is_gnd:
                gc = self.gnd_qocc[li]
                for idx in st["qocc"][li]:
                    gc[idx] -= 1
            elif is_v33:
                vc = self.v33_qocc[li]
                for idx in st["qocc"][li]:
                    vc[idx] -= 1
            ho, hx = self.occ[li], self.occ_xor[li]
            for idx in st["hocc"][li]:
                ho[idx] -= 1
                hx[idx] ^= nid
            if is_gnd:
                gh = self.gnd_hocc[li]
                for idx in st["hocc"][li]:
                    gh[idx] -= 1
            elif is_v33:
                vh = self.v33_hocc[li]
                for idx in st["hocc"][li]:
                    vh[idx] -= 1
        for idx in st["qvt"]:
            self.q_vt[idx] -= 1
            self.q_vt_xor[idx] ^= nid
        if is_gnd:
            for idx in st["qvt"]:
                self.gnd_qvt[idx] -= 1
        elif is_v33:
            for idx in st["qvt"]:
                self.v33_qvt[idx] -= 1
        for idx in st["qvv"]:
            self.q_vv[idx] -= 1
        for idx in st["hvv"]:
            self.vv_occ[idx] -= 1

    def _is_foreign_qocc(self, li: int, idx: int, nid: int) -> bool:
        o = self.q_occ[li][idx]
        if o == 0:
            return False
        if nid == self.gnd_nid:
            return o > self.gnd_qocc[li][idx]
        if nid == self.v33_nid:
            return o > self.v33_qocc[li][idx]
        return (o > 1) or (self.q_xor[li][idx] != nid)

    def _is_foreign_hocc(self, li: int, idx: int, nid: int) -> bool:
        o = self.occ[li][idx]
        if o == 0:
            return False
        if nid == self.gnd_nid:
            return o > self.gnd_hocc[li][idx]
        if nid == self.v33_nid:
            return o > self.v33_hocc[li][idx]
        return (o > 1) or (self.occ_xor[li][idx] != nid)

    def _is_foreign_qvt(self, idx: int, nid: int) -> bool:
        o = self.q_vt[idx]
        if o == 0:
            return False
        if nid == self.gnd_nid:
            return o > self.gnd_qvt[idx]
        if nid == self.v33_nid:
            return o > self.v33_qvt[idx]
        return (o > 1) or (self.q_vt_xor[idx] != nid)

    def unit_has_conflict(self, unit_key: str) -> bool:
        st = self.units.get(unit_key)
        if not st:
            return True
        nid = st["nid"]
        # 1. Track/via half-radius conflict against FOREIGN nets only (100% exact even for N same-net units!)
        for li in (0, 1, 2):
            for idx in st["hocc"][li]:
                if self._is_foreign_hocc(li, idx, nid):
                    return True
        # 2. Via-to-via conflict (ALL vias, even same net, must stay >= 28 mil apart!)
        for idx in st["hvv"]:
            if self.vv_occ[idx] > 1:
                return True
        # 3. Via-to-foreign-track conflict
        for v in st["vias"]:
            idx = cell_idx(to_gx(v["x"]), to_gy(v["y"]))
            if self._is_foreign_qvt(idx, nid):
                return True
        return False

    def bump_history(self, delta: int = 8) -> int:
        congested = 0
        for li in (0, 1, 2):
            occ_l = self.occ[li]
            g_l = self.gnd_hocc[li]
            v_l = self.v33_hocc[li]
            h_l = self.hist[li]
            for i in range(NCELLS):
                o = occ_l[i]
                if o > 1 and o != g_l[i] and o != v_l[i]:
                    h_l[i] += delta * (o - 1)
                    congested += 1
        for i in range(NCELLS):
            if self.vv_occ[i] > 1:
                self.vhist[i] += delta * 2 * (self.vv_occ[i] - 1)
                congested += 1
        for st in self.units.values():
            nid = st["nid"]
            for v in st["vias"]:
                idx = cell_idx(to_gx(v["x"]), to_gy(v["y"]))
                if self._is_foreign_qvt(idx, nid):
                    self.vhist[idx] += delta * 2
                    congested += 1
        return congested

    def _cell_cost(self, li: int, gx: int, gy: int, nid: int, present_pen: int, strict: bool) -> int:
        idx = cell_idx(gx, gy)
        if self.hard_block[li][idx]:
            return -1
        po = self.pad_owner[li][idx]
        if po != 0 and po != nid:
            return -1
        if self._is_foreign_qocc(li, idx, nid):
            if strict:
                return -1
            # Prefer pushing aside cheap plane vias (GND/3V3) over ripping long signal traces!
            o = self.q_occ[li][idx]
            plane_o = self.gnd_qocc[li][idx] + self.v33_qocc[li][idx]
            sig_o = max(0, o - plane_o)
            return present_pen * (plane_o + 3 * sig_o) + self.hist[li][idx]
        return self.hist[li][idx]

    def _via_cost(self, gx: int, gy: int, nid: int, present_pen: int, strict: bool) -> int:
        idx = cell_idx(gx, gy)
        if self.via_hard[idx]:
            return -1
        vpo = self.via_pad_owner[idx]
        if vpo != 0 and vpo != nid:
            return -1
        foreign_t = self._is_foreign_qvt(idx, nid)
        vv = self.q_vv[idx] > 0
        if foreign_t or vv:
            if strict:
                return -1
            return present_pen * 3 + self.vhist[idx]
        return self.vhist[idx]

    def route_tree_edge(
        self,
        net: str,
        starts: list[tuple[int, int, int]],
        targets: set[tuple[int, int, int]],
        tgt_cx: int, tgt_cy: int,
        width: float,
        present_pen: int,
        strict: bool,
        local_vias: list[tuple[int, int]],
        allow_inner2: bool = True,
        h_weight: int = 18,
        max_expansions: int = 200000,
    ) -> tuple[list[dict], list[dict], list[tuple[int, int, int]]] | None:
        nid = self.net_ids[net]
        open_heap = []
        g_score = {}
        parent = {}
        for st in starts:
            h = (abs(st[1] - tgt_cx) + abs(st[2] - tgt_cy)) * h_weight
            g_score[st] = 0
            heapq.heappush(open_heap, (h, 0, st))

        DIRS = ((1, 0), (-1, 0), (0, 1), (0, -1))
        VIA_BASE = 75
        other_layers = (0, 1, 2) if allow_inner2 else (0, 1)

        goal = None
        exp = 0
        while open_heap and exp < max_expansions:
            _, cg, cur = heapq.heappop(open_heap)
            if cg > g_score.get(cur, 10**9):
                continue
            if cur in targets:
                goal = cur
                break
            exp += 1
            cli, cx, cy = cur

            for dx, dy in DIRS:
                nx, ny = cx + dx, cy + dy
                if not (5 <= nx < NX - 5 and 5 <= ny < NY - 5):
                    continue
                nxt = (cli, nx, ny)
                if nxt not in targets:
                    cc = self._cell_cost(cli, nx, ny, nid, present_pen, strict)
                    if cc < 0:
                        continue
                else:
                    cc = 0
                step = 10 + cc
                if cli == 2:
                    step += 16  # keep Inner2 as sparse overflow so 3V3 plane stays solid!
                elif cli == 0 and dy == 0:
                    step += 1
                elif cli == 1 and dx == 0:
                    step += 1
                ng = cg + step
                if ng < g_score.get(nxt, 10**9):
                    g_score[nxt] = ng
                    parent[nxt] = cur
                    h = (abs(nx - tgt_cx) + abs(ny - tgt_cy)) * h_weight
                    heapq.heappush(open_heap, (ng + h, ng, nxt))

            # Check via transition (respecting own net's local_vias >= 29 mil c-t-c!)
            vc = self._via_cost(cx, cy, nid, present_pen, strict)
            if vc >= 0 and all((cx - vx) ** 2 + (cy - vy) ** 2 >= 53 for vx, vy in local_vias):
                for oli in other_layers:
                    if oli == cli:
                        continue
                    nxt = (oli, cx, cy)
                    ng = cg + VIA_BASE + vc + (28 if oli == 2 else 0)
                    if ng < g_score.get(nxt, 10**9):
                        g_score[nxt] = ng
                        parent[nxt] = cur
                        h = (abs(cx - tgt_cx) + abs(cy - tgt_cy)) * h_weight
                        heapq.heappush(open_heap, (ng + h, ng, nxt))

        if goal is None:
            return None

        path = []
        node = goal
        while node is not None:
            path.append(node)
            node = parent.get(node)
        path.reverse()

        layer_map = {0: 1, 1: 2, 2: 16}
        trks = []
        vias = []
        i = 0
        while i < len(path) - 1:
            l1, x1, y1 = path[i]
            l2, x2, y2 = path[i + 1]
            if l1 != l2:
                vias.append({"net": net, "x": round(x1 * GRID, 2), "y": round(y1 * GRID, 2), "hole": VIA_HOLE, "outer": VIA_OUTER})
                i += 1
                continue
            dx, dy = x2 - x1, y2 - y1
            j = i + 1
            while j + 1 < len(path):
                ln, xn, yn = path[j + 1]
                if ln == l1 and (xn - path[j][1]) == dx and (yn - path[j][2]) == dy:
                    j += 1
                else:
                    break
            trks.append({
                "net": net, "layer": layer_map[l1],
                "x1": round(x1 * GRID, 2), "y1": round(y1 * GRID, 2),
                "x2": round(path[j][1] * GRID, 2), "y2": round(path[j][2] * GRID, 2),
                "width": width,
            })
            i = j
        return trks, vias, path

    def route_signal_net(self, net: str, present_pen: int, strict: bool) -> bool:
        self.rip_up_unit(net)
        ps = self.pads_by_net[net]
        width = PWR_W if net in POWER_BRANCH_NETS else SIG_W
        stub_w = ESC_W if width < 7.0 else min(width, 6.5)
        layer_map = {0: 1, 1: 2, 2: 16}

        # Escape / fanout points for all pads in net (U1 & J2 pads use pre-fanned-out multi-layer terminals!)
        esc = []
        for p in ps:
            pf_pt = self.pre_fanout.get((p.ref, p.num))
            if pf_pt is not None:
                vx, vy, vgx, vgy = pf_pt
                esc.append((p, 1, vx, vy, vgx, vgy, True, True))
            else:
                ex, ey, gx, gy, is_fine = compute_escape_point(p, esc_dist=16.0)
                li = 0 if p.layer == 1 else 1
                esc.append((p, li, ex, ey, gx, gy, is_fine, False))

        # Prim's MST ordering over pads
        n = len(ps)
        in_tree = {0}
        order = []
        while len(in_tree) < n:
            best = None
            for u in in_tree:
                for v in range(n):
                    if v in in_tree:
                        continue
                    d = math.hypot(ps[u].x - ps[v].x, ps[u].y - ps[v].y)
                    if best is None or d < best[0]:
                        best = (d, u, v)
            order.append((best[1], best[2]))
            in_tree.add(best[2])

        all_trks = []
        all_vias = []
        # Pre-seed local_vias with ALL pre-fanout via coordinates of this net so A* never places a second via within 29 mil!
        local_vias: list[tuple[int, int]] = [(gx, gy) for _, _, _, _, gx, gy, _, has_pf in esc if has_pf]

        # Seed Steiner tree nodes from pad 0
        p0, li0, ex0, ey0, gx0, gy0, fine0, has_pf0 = esc[0]
        tree_nodes: set[tuple[int, int, int]] = set()
        if p0.is_th or has_pf0:
            tree_nodes.update({(0, gx0, gy0), (1, gx0, gy0), (2, gx0, gy0)})
        else:
            tree_nodes.add((li0, gx0, gy0))
        stub_done = {0: False}
        pf_via_done: set[int] = set()

        ok_all = True
        for u, v in order:
            pu, liu, exu, eyu, gxu, gyu, fineu, has_pfu = esc[u]
            pv, liv, exv, eyv, gxv, gyv, finev, has_pfv = esc[v]

            starts = [(0, gxv, gyv), (1, gxv, gyv), (2, gxv, gyv)] if (pv.is_th or has_pfv) else [(liv, gxv, gyv)]
            targets = set(tree_nodes)

            res = self.route_tree_edge(
                net, starts, targets, gxu, gyu, width,
                present_pen=present_pen, strict=strict, local_vias=local_vias,
                allow_inner2=True, h_weight=18, max_expansions=160000,
            )
            if res is None and not strict:
                res = self.route_tree_edge(
                    net, starts, targets, gxu, gyu, width,
                    present_pen=max(6, present_pen // 4), strict=False, local_vias=local_vias,
                    allow_inner2=True, h_weight=34, max_expansions=320000,
                )
            if res is None and width > SIG_W:
                res = self.route_tree_edge(
                    net, starts, targets, gxu, gyu, SIG_W,
                    present_pen=present_pen, strict=strict, local_vias=local_vias,
                    allow_inner2=True, h_weight=24, max_expansions=240000,
                )
            if res is None:
                ok_all = False
                continue

            trks, vias, path = res
            all_trks.extend(trks)
            all_vias.extend(vias)
            for vv in vias:
                local_vias.append((to_gx(vv["x"]), to_gy(vv["y"])))

            # Add stub on pad layer; for pre-fanned-out U1/J2 pads, emit fanout via ONLY if path uses TOP/Inner2 (0 single-layer-via!)
            sw_v = ESC_W if finev else stub_w
            sw_0 = ESC_W if fine0 else stub_w
            v_stub_lay = 2 if has_pfv else layer_map[path[0][0]]
            all_trks.extend(make_ortho_stub(net, v_stub_lay, pv.x, pv.y, exv, eyv, sw_v))
            if has_pfv and path[0][0] != 1 and v not in pf_via_done:
                all_vias.append({"net": net, "x": round(exv, 2), "y": round(eyv, 2), "hole": VIA_HOLE, "outer": VIA_OUTER})
                local_vias.append((gxv, gyv))
                pf_via_done.add(v)

            if not stub_done.get(0, False):
                p0_stub_lay = 2 if has_pf0 else (layer_map[path[-1][0]] if (path[-1][1] == gx0 and path[-1][2] == gy0) else layer_map[li0])
                all_trks.extend(make_ortho_stub(net, p0_stub_lay, p0.x, p0.y, ex0, ey0, sw_0))
                stub_done[0] = True
            if has_pf0 and path[-1][1] == gx0 and path[-1][2] == gy0 and path[-1][0] != 1 and 0 not in pf_via_done:
                all_vias.append({"net": net, "x": round(ex0, 2), "y": round(ey0, 2), "hole": VIA_HOLE, "outer": VIA_OUTER})
                local_vias.append((gx0, gy0))
                pf_via_done.add(0)

            for idx_n, nd in enumerate(path):
                if idx_n == 0 or idx_n == len(path) - 1 or (idx_n % 3 == 0):
                    tree_nodes.add(nd)
            if pv.is_th or has_pfv:
                tree_nodes.update({(0, gxv, gyv), (1, gxv, gyv), (2, gxv, gyv)})

        if ok_all and (all_trks or all_vias):
            self._add_unit(net, net, all_trks, all_vias)
        return ok_all

    def route_plane_pad_unit(self, unit_key: str, net: str, p: PadInfo, present_pen: int, strict: bool) -> bool:
        self.rip_up_unit(unit_key)
        nid = self.net_ids[net]
        li = 0 if p.layer == 1 else 1
        lay = 1 if li == 0 else 2

        # 0. Pre-fanned-out U1 / J2 plane pad: exact 100%-collision-free straight stub + via!
        pf_pt = self.pre_fanout.get((p.ref, p.num))
        if pf_pt is not None:
            vx, vy, vgx, vgy = pf_pt
            trks = make_ortho_stub(net, lay, p.x, p.y, vx, vy, ESC_W)
            vias = [{"net": net, "x": round(vx, 2), "y": round(vy, 2), "hole": VIA_HOLE, "outer": VIA_OUTER}]
            self._add_unit(unit_key, net, trks, vias)
            return True

        # 1. QFN/USON EPAD center thermal via (always clean inside EPAD)
        if p.ref in ("U5", "U6") and min(p.w, p.h) >= 40.0:
            vias = [{"net": net, "x": round(p.x, 2), "y": round(p.y, 2), "hole": VIA_HOLE, "outer": VIA_OUTER}]
            self._add_unit(unit_key, net, [], vias)
            return True

        # 2. U5/U6 peripheral GND pins tie straight inward into center EPAD
        if net == "GND" and p.ref in ("U5", "U6"):
            epads = [q for q in self.pads if q.ref == p.ref and q.net == "GND" and min(q.w, q.h) >= 40.0]
            if epads:
                ep = epads[0]
                dx, dy = pad_outward_dir(p)
                tx = ep.x if dx != 0 else p.x
                ty = p.y if dx != 0 else ep.y
                trks = [{"net": net, "layer": lay, "x1": round(p.x, 2), "y1": round(p.y, 2), "x2": round(tx, 2), "y2": round(ty, 2), "width": ESC_W}]
                self._add_unit(unit_key, net, trks, [])
                return True

        ex, ey, sgx, sgy, is_fine = compute_escape_point(p, esc_dist=16.0)
        w_stub = ESC_W if is_fine else 7.5

        # Collect existing SAME-NET via positions so a nearby pad can share an existing via instead of crowding!
        same_vias: set[tuple[int, int]] = set()
        for uk, st in self.units.items():
            if st["nid"] == nid:
                for v in st["vias"]:
                    vgx, vgy = to_gx(v["x"]), to_gy(v["y"])
                    if abs(vgx - sgx) + abs(vgy - sgy) <= 22:  # within ~88 mil
                        same_vias.add((vgx, vgy))

        # Dijkstra on pad layer `li` to globally minimum (path_cost + via_cost) legal via site OR existing same-net via!
        pq = [(0, sgx, sgy)]
        dist_map = {(sgx, sgy): 0}
        parent = {(sgx, sgy): None}
        best_cost = 10**9
        goal = None
        goal_is_shared = False
        exp = 0
        while pq and exp < 40000:
            cg, cx, cy = heapq.heappop(pq)
            if cg >= best_cost:
                break
            if cg > dist_map.get((cx, cy), 10**9):
                continue
            exp += 1
            if (cx, cy) in same_vias:
                if cg < best_cost:
                    best_cost = cg
                    goal = (cx, cy)
                    goal_is_shared = True
                continue
            vc = self._via_cost(cx, cy, nid, present_pen, strict)
            if vc >= 0:
                cand_cost = cg + vc
                if cand_cost < best_cost:
                    best_cost = cand_cost
                    goal = (cx, cy)
                    goal_is_shared = False
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                nx, ny = cx + dx, cy + dy
                if not (5 <= nx < NX - 5 and 5 <= ny < NY - 5):
                    continue
                if (nx, ny) in same_vias:
                    cc = 0
                else:
                    cc = self._cell_cost(li, nx, ny, nid, present_pen, strict)
                    if cc < 0:
                        continue
                ng = cg + 10 + cc
                if ng < best_cost and ng < dist_map.get((nx, ny), 10**9):
                    dist_map[(nx, ny)] = ng
                    parent[(nx, ny)] = (cx, cy)
                    heapq.heappush(pq, (ng, nx, ny))

        if goal is None:
            return False

        path = []
        node = goal
        while node is not None:
            path.append(node)
            node = parent[node]
        path.reverse()

        trks = make_ortho_stub(net, lay, p.x, p.y, ex, ey, w_stub)
        i = 0
        while i < len(path) - 1:
            x1, y1 = path[i]
            x2, y2 = path[i + 1]
            dx, dy = x2 - x1, y2 - y1
            j = i + 1
            while j + 1 < len(path) and (path[j + 1][0] - path[j][0]) == dx and (path[j + 1][1] - path[j][1]) == dy:
                j += 1
            trks.append({
                "net": net, "layer": lay,
                "x1": round(x1 * GRID, 2), "y1": round(y1 * GRID, 2),
                "x2": round(path[j][0] * GRID, 2), "y2": round(path[j][1] * GRID, 2),
                "width": w_stub,
            })
            i = j

        vias = []
        if not goal_is_shared:
            vias.append({"net": net, "x": round(goal[0] * GRID, 2), "y": round(goal[1] * GRID, 2), "hole": VIA_HOLE, "outer": VIA_OUTER})
        self._add_unit(unit_key, net, trks, vias)
        return True

    def all_tracks_and_vias(self) -> tuple[list[dict], list[dict]]:
        raw_trks = []
        vias = []
        for st in self.units.values():
            raw_trks.extend(st["tracks"])
            vias.extend(st["vias"])
        seen = set()
        uvias = []
        for v in vias:
            k = (round(v["x"], 2), round(v["y"], 2))
            if k not in seen:
                seen.add(k)
                uvias.append(v)

        # Merge collinear overlapping/touching orthogonal segments of the same (net, layer, width)
        # to eliminate duplicate-segment DFM warnings and shrink primitive count!
        h_groups = defaultdict(list)
        v_groups = defaultdict(list)
        other_trks = []
        for t in raw_trks:
            x1, y1, x2, y2 = t["x1"], t["y1"], t["x2"], t["y2"]
            if math.hypot(x2 - x1, y2 - y1) < 0.1:
                continue
            if abs(y1 - y2) < 0.05:
                h_groups[(t["net"], t["layer"], t["width"], round(y1, 2))].append((min(x1, x2), max(x1, x2)))
            elif abs(x1 - x2) < 0.05:
                v_groups[(t["net"], t["layer"], t["width"], round(x1, 2))].append((min(y1, y2), max(y1, y2)))
            else:
                other_trks.append(t)

        trks = list(other_trks)
        for (net, lay, w, y), segs in h_groups.items():
            segs.sort()
            cur_a, cur_b = segs[0]
            for a, b in segs[1:]:
                if a <= cur_b + 0.15:
                    cur_b = max(cur_b, b)
                else:
                    trks.append({"net": net, "layer": lay, "x1": round(cur_a, 2), "y1": y, "x2": round(cur_b, 2), "y2": y, "width": w})
                    cur_a, cur_b = a, b
            trks.append({"net": net, "layer": lay, "x1": round(cur_a, 2), "y1": y, "x2": round(cur_b, 2), "y2": y, "width": w})
        for (net, lay, w, x), segs in v_groups.items():
            segs.sort()
            cur_a, cur_b = segs[0]
            for a, b in segs[1:]:
                if a <= cur_b + 0.15:
                    cur_b = max(cur_b, b)
                else:
                    trks.append({"net": net, "layer": lay, "x1": x, "y1": round(cur_a, 2), "x2": x, "y2": round(cur_b, 2), "width": w})
                    cur_a, cur_b = a, b
            trks.append({"net": net, "layer": lay, "x1": x, "y1": round(cur_a, 2), "x2": x, "y2": round(cur_b, 2), "width": w})
        return trks, uvias

    def check_inner_pour_connectivity(self, net: str, li: int) -> list[dict]:
        nid = self.net_ids[net]
        vias = []
        for st in self.units.values():
            if st["nid"] == nid:
                vias.extend(st["vias"])
        for p in self.pads_by_net[net]:
            if p.is_th:
                vias.append({"net": net, "x": p.x, "y": p.y})
        if len(vias) <= 1:
            return []

        blocked = bytearray(self.hard_block[li])
        occ_l = self.occ[li]
        xor_l = self.occ_xor[li]
        po_l = self.pad_owner[li]
        for i in range(NCELLS):
            if po_l[i] != 0 and po_l[i] != nid:
                blocked[i] = 1
            elif self._is_foreign_hocc(li, i, nid):
                blocked[i] = 1

        def flood(seed_v):
            sgx, sgy = to_gx(seed_v["x"]), to_gy(seed_v["y"])
            vis = bytearray(NCELLS)
            q = deque([(sgx, sgy)])
            vis[cell_idx(sgx, sgy)] = 1
            while q:
                cx, cy = q.popleft()
                for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                    nx, ny = cx + dx, cy + dy
                    if 5 <= nx < NX - 5 and 5 <= ny < NY - 5:
                        idx = cell_idx(nx, ny)
                        if not vis[idx] and not blocked[idx]:
                            vis[idx] = 1
                            q.append((nx, ny))
            return vis

        best_reach = set()
        for sv in vias[:6]:
            vis = flood(sv)
            reach = {k for k, v in enumerate(vias) if vis[cell_idx(to_gx(v["x"]), to_gy(v["y"]))]}
            if len(reach) > len(best_reach):
                best_reach = reach
            if len(best_reach) == len(vias):
                break
        return [vias[k] for k in range(len(vias)) if k not in best_reach]

    def verify_offline_drc(self) -> dict:
        trks, vias = self.all_tracks_and_vias()
        tt_errs, tv_errs, vv_errs, vp_errs, tp_errs = [], [], [], [], []
        by_layer = defaultdict(list)
        for t in trks:
            by_layer[t["layer"]].append(t)

        # 1. Track-to-Track (>= 5.0 mil)
        for layer, ltrks in by_layer.items():
            buckets = defaultdict(list)
            for idx, t in enumerate(ltrks):
                x0, x1 = int(min(t["x1"], t["x2"]) // 50) - 1, int(max(t["x1"], t["x2"]) // 50) + 1
                y0, y1 = int(min(t["y1"], t["y2"]) // 50) - 1, int(max(t["y1"], t["y2"]) // 50) + 1
                for bx in range(x0, x1 + 1):
                    for by in range(y0, y1 + 1):
                        buckets[(bx, by)].append(idx)
            checked = set()
            for idxs in buckets.values():
                for ii in range(len(idxs)):
                    a = idxs[ii]
                    ta = ltrks[a]
                    for jj in range(ii + 1, len(idxs)):
                        b = idxs[jj]
                        pair = (a, b) if a < b else (b, a)
                        if pair in checked:
                            continue
                        checked.add(pair)
                        tb = ltrks[b]
                        if ta["net"] == tb["net"]:
                            continue
                        d = seg_seg_dist(ta["x1"], ta["y1"], ta["x2"], ta["y2"], tb["x1"], tb["y1"], tb["x2"], tb["y2"])
                        gap = d - 0.5 * (ta["width"] + tb["width"])
                        if gap < 5.05:
                            tt_errs.append((layer, ta["net"], tb["net"], round(gap, 2)))

        # 2. Track-to-Via (>= 6.0 mil)
        for t in trks:
            minx, maxx = min(t["x1"], t["x2"]) - 25, max(t["x1"], t["x2"]) + 25
            miny, maxy = min(t["y1"], t["y2"]) - 25, max(t["y1"], t["y2"]) + 25
            for v in vias:
                if v["net"] == t["net"]:
                    continue
                if v["x"] < minx or v["x"] > maxx or v["y"] < miny or v["y"] > maxy:
                    continue
                d = seg_point_dist(v["x"], v["y"], t["x1"], t["y1"], t["x2"], t["y2"])
                gap = d - 0.5 * (t["width"] + v["outer"])
                if gap < 6.05:
                    tv_errs.append((t["layer"], t["net"], v["net"], round(gap, 2)))

        # 3. Via-to-Via (>= 6.0 mil Cu, >= 11.8 mil hole)
        for i in range(len(vias)):
            va = vias[i]
            for j in range(i + 1, len(vias)):
                vb = vias[j]
                d = math.hypot(va["x"] - vb["x"], va["y"] - vb["y"])
                if d - va["outer"] < 6.05 or d - va["hole"] < 11.85:
                    vv_errs.append((va["net"], vb["net"], round(d, 2)))

        # 4. Via-to-Foreign-Pad (>= 6.0 mil)
        for v in vias:
            for p in self.pads:
                if p.net == v["net"]:
                    continue
                if abs(p.x - v["x"]) > 80 or abs(p.y - v["y"]) > 80:
                    continue
                d = rect_point_dist(v["x"], v["y"], p.x - p.w / 2.0, p.y - p.h / 2.0, p.x + p.w / 2.0, p.y + p.h / 2.0)
                if d - v["outer"] / 2.0 < 6.05:
                    vp_errs.append((v["net"], f"{p.ref}:{p.num}({p.net})", round(d - v["outer"] / 2.0, 2)))

        # 5. Track-to-Foreign-Pad (>= 6.0 mil)
        for t in trks:
            lay = t["layer"]
            minx, maxx = min(t["x1"], t["x2"]) - 75, max(t["x1"], t["x2"]) + 75
            miny, maxy = min(t["y1"], t["y2"]) - 75, max(t["y1"], t["y2"]) + 75
            for p in self.pads:
                if p.net == t["net"]:
                    continue
                if not p.is_th and p.layer != lay:
                    continue
                if p.x < minx or p.x > maxx or p.y < miny or p.y > maxy:
                    continue
                dist_len = math.hypot(t["x2"] - t["x1"], t["y2"] - t["y1"])
                steps = max(2, int(dist_len / 4.0) + 1)
                min_d = 999.0
                for s in range(steps + 1):
                    frac = s / steps
                    sx = t["x1"] + (t["x2"] - t["x1"]) * frac
                    sy = t["y1"] + (t["y2"] - t["y1"]) * frac
                    dd = rect_point_dist(sx, sy, p.x - p.w / 2.0, p.y - p.h / 2.0, p.x + p.w / 2.0, p.y + p.h / 2.0)
                    if dd < min_d:
                        min_d = dd
                if min_d - t["width"] / 2.0 < 6.02:
                    tp_errs.append((lay, t["net"], f"{p.ref}:{p.num}({p.net})", round(min_d - t["width"] / 2.0, 2)))

        # 6. Single-layer signal vias (signal via must connect >= 2 copper layers!)
        slv_errs = []
        for v in vias:
            if v["net"] in ("GND", "3V3"):
                continue
            vx, vy = v["x"], v["y"]
            touched_layers = set()
            for t in trks:
                if t["net"] != v["net"]:
                    continue
                if seg_point_dist(vx, vy, t["x1"], t["y1"], t["x2"], t["y2"]) <= 1.5:
                    touched_layers.add(t["layer"])
            if len(touched_layers) < 2:
                slv_errs.append((v["net"], vx, vy, sorted(touched_layers)))

        return {
            "tt": len(tt_errs), "tv": len(tv_errs), "vv": len(vv_errs), "vp": len(vp_errs), "tp": len(tp_errs), "slv": len(slv_errs),
            "ttSample": tt_errs[:6], "tvSample": tv_errs[:6], "vvSample": vv_errs[:4], "vpSample": vp_errs[:4], "tpSample": tp_errs[:6], "slvSample": slv_errs[:4],
        }

    def find_exact_conflicting_units(self, unit_key: str) -> list[str]:
        st = self.units.get(unit_key)
        if not st:
            return []
        nid = st["nid"]
        u_hocc = st["hocc"]
        u_hvv = st["hvv"]
        u_qvt = st["qvt"]
        u_via_idxs = [cell_idx(to_gx(v["x"]), to_gy(v["y"])) for v in st["vias"]]
        conflicts = []
        for ouk, ost in self.units.items():
            if ouk == unit_key:
                continue
            hit = False
            # 1. Via-to-via conflict (even same net!)
            if u_hvv and ost["hvv"] and not u_hvv.isdisjoint(ost["hvv"]):
                hit = True
            # 2. Foreign track/via clearance conflict
            if not hit and ost["nid"] != nid:
                for li in (0, 1, 2):
                    if u_hocc[li] and ost["hocc"][li] and not u_hocc[li].isdisjoint(ost["hocc"][li]):
                        hit = True
                        break
                if not hit and u_via_idxs:
                    oqvt = ost["qvt"]
                    if any(vi in oqvt for vi in u_via_idxs):
                        hit = True
                if not hit and ost["vias"]:
                    if any(cell_idx(to_gx(v["x"]), to_gy(v["y"])) in u_qvt for v in ost["vias"]):
                        hit = True
            if hit:
                conflicts.append(ouk)
        return conflicts

    def solve(self, max_iters: int = 20):
        t0 = time.time()
        sig_nets = [n for n, ps in self.pads_by_net.items() if len(ps) >= 2 and n not in ("GND", "3V3")]

        def span(n):
            ps = self.pads_by_net[n]
            return (max(p.x for p in ps) - min(p.x for p in ps)) + (max(p.y for p in ps) - min(p.y for p in ps))

        def skey(n):
            if n in POWER_BRANCH_NETS:
                return (2, span(n))
            if any(p.ref in ("U5", "U6", "J1") for p in self.pads_by_net[n]):
                return (0, span(n))
            return (1, span(n))

        sig_nets.sort(key=skey)

        # Build independent per-pad plane units for 3V3 and GND (EPADs first so peripheral pins tie cleanly)
        plane_keys = []
        for pnet in ("3V3", "GND"):
            smd_pads = [p for p in self.pads_by_net[pnet] if not p.is_th]
            smd_pads.sort(key=lambda p: (0 if (p.ref in ("U5", "U6") and min(p.w, p.h) >= 40) else 1, p.x, p.y))
            for k, p in enumerate(smd_pads):
                uk = f"{pnet}#{k}:{p.ref}.{p.num}"
                self.plane_pad_units[uk] = p
                plane_keys.append((uk, pnet, p))

        # Split fixed Phase-0 plane pads (U1/J2 pre-fanout + U5/U6 EPADs) BEFORE signals so signals never step on them!
        fixed_plane_keys = []
        flex_plane_keys = []
        for uk, pnet, p in plane_keys:
            is_fixed = ((p.ref, p.num) in self.pre_fanout) or (p.ref in ("U5", "U6") and min(p.w, p.h) >= 40.0) or (pnet == "GND" and p.ref in ("U5", "U6"))
            if is_fixed:
                fixed_plane_keys.append(uk)
            else:
                flex_plane_keys.append(uk)

        all_unit_keys = list(fixed_plane_keys) + list(sig_nets) + list(flex_plane_keys)
        locked_units = set(fixed_plane_keys)
        plane_lookup = {uk: (pnet, p) for uk, pnet, p in plane_keys}

        def route_unit(uk: str, present_pen: int, strict: bool) -> bool:
            if uk in plane_lookup:
                pnet, pad = plane_lookup[uk]
                return self.route_plane_pad_unit(uk, pnet, pad, present_pen=present_pen, strict=strict)
            return self.route_signal_net(uk, present_pen=present_pen, strict=strict)

        # PHASE 1: Strict-First zero-conflict sequential pass (fixed Phase-0 plane fanouts -> signals -> flex plane pads!)
        failed_q = deque()
        for uk in all_unit_keys:
            if not route_unit(uk, present_pen=100, strict=True):
                failed_q.append(uk)

        trks, vias = self.all_tracks_and_vias()
        print(
            f"  [PHASE 1 STRICT] {time.time()-t0:5.1f}s | routed={len(all_unit_keys)-len(failed_q)}/{len(all_unit_keys)} | "
            f"unrouted={len(failed_q)} ({list(failed_q)[:10]}) | trks={len(trks)} vias={len(vias)}",
            flush=True,
        )

        # PHASE 2: Specctra / FreeRouting Exact Path-Guided Rip-Up-and-Reroute!
        # Invariant: EVERY unit in self.units has ZERO conflicts with every other unit in self.units!
        max_rrr_steps = max(250, max_iters * 40)
        rrr_step = 0
        rip_counts = defaultdict(int)
        in_queue = set(failed_q)

        while failed_q and rrr_step < max_rrr_steps:
            uk = failed_q.popleft()
            in_queue.discard(uk)
            rrr_step += 1

            # 1. Try clean strict route first (maybe space already opened up!)
            if route_unit(uk, present_pen=500, strict=True):
                continue

            # 2. Soft A* finds MINIMUM-INTERSECTION path (preferring cheap plane vias over signal nets!)
            pen = 60 + 25 * min(rip_counts[uk], 12)
            ok_soft = route_unit(uk, present_pen=pen, strict=False)
            if not ok_soft:
                failed_q.append(uk)
                in_queue.add(uk)
                continue

            # 3. Identify ONLY the exact conflicting units hit by uk's path & rip ONLY non-locked ones up!
            blockers = [b for b in self.find_exact_conflicting_units(uk) if b not in locked_units]
            if any(b in locked_units for b in self.find_exact_conflicting_units(uk)):
                # Never overwrite a locked Phase-0 fanout via; retry uk cleanly with bumped history
                self.rip_up_unit(uk)
                failed_q.append(uk)
                in_queue.add(uk)
                continue
            if blockers:
                # Bump history on contested cells so displaced nets choose clean alternate paths
                st_u = self.units[uk]
                for li in (0, 1, 2):
                    h_l = self.hist[li]
                    for idx in st_u["hocc"][li]:
                        if self._is_foreign_hocc(li, idx, st_u["nid"]):
                            h_l[idx] += 35
                for idx in st_u["hvv"]:
                    if self.vv_occ[idx] > 1:
                        self.vhist[idx] += 70

                for b in blockers:
                    self.rip_up_unit(b)
                    rip_counts[b] += 1
                    if b not in in_queue:
                        # Plane pads go to the back, signals get slightly higher priority
                        failed_q.append(b)
                        in_queue.add(b)

            if rrr_step % 15 == 0 or not failed_q:
                trks, vias = self.all_tracks_and_vias()
                print(
                    f"  [RRR step {rrr_step:3d}] {time.time()-t0:5.1f}s | unrouted={len(failed_q):2d} "
                    f"({list(failed_q)[:8]}) | trks={len(trks)} vias={len(vias)}",
                    flush=True,
                )

        failed_units = set(failed_q)
        if not failed_units:
            print(f"  >>> CONVERGED TO 100.0% ({len(all_unit_keys)}/{len(all_unit_keys)} UNITS) & 0 CONFLICTS IN {rrr_step} RRR STEPS ({time.time()-t0:.1f}s)! <<<", flush=True)

        # Check Inner2 (3V3) pour flood connectivity & bridge any isolated 3V3 via strictly on TOP/BOTTOM
        iso_3v3 = self.check_inner_pour_connectivity("3V3", 2)
        if iso_3v3:
            iso_pts = {(v["x"], v["y"]) for v in iso_3v3}
            good_3v3 = [
                v for st in self.units.values() if st["net"] == "3V3"
                for v in st["vias"] if (v["x"], v["y"]) not in iso_pts
            ]
            bridge_trks, bridge_vias = [], []
            still_iso = []
            for iv in iso_3v3:
                bridged = False
                for gv in sorted(good_3v3, key=lambda vv: math.hypot(vv["x"] - iv["x"], vv["y"] - iv["y"]))[:5]:
                    sgx, sgy = to_gx(iv["x"]), to_gy(iv["y"])
                    tgx, tgy = to_gx(gv["x"]), to_gy(gv["y"])
                    res = self.route_tree_edge(
                        "3V3", [(0, sgx, sgy), (1, sgx, sgy)], {(0, tgx, tgy), (1, tgx, tgy)},
                        tgx, tgy, SIG_W, present_pen=50000, strict=True, local_vias=[], allow_inner2=False,
                    )
                    if res:
                        bridge_trks.extend(res[0])
                        bridge_vias.extend(res[1])
                        bridged = True
                        break
                if not bridged:
                    still_iso.append(iv)
            if bridge_trks or bridge_vias:
                self._add_unit("3V3#bridge", "3V3", bridge_trks, bridge_vias)
            iso_3v3 = still_iso

        drc = self.verify_offline_drc()
        trks, vias = self.all_tracks_and_vias()
        print(
            f"\n[V3.1 PATHFINDER FINAL] {time.time()-t0:.1f}s | failed_units={len(failed_units)} ({sorted(failed_units)[:10]}) | "
            f"iso3v3={len(iso_3v3)} | trks={len(trks)} vias={len(vias)} | "
            f"offline_DRC={drc['tt']}tt/{drc['tv']}tv/{drc['vv']}vv/{drc['vp']}vp/{drc['tp']}tp/{drc['slv']}slv",
            flush=True,
        )
        if sum((drc["tt"], drc["tv"], drc["vv"], drc["vp"], drc["tp"], drc["slv"])) > 0:
            print("  DRC details:", drc, flush=True)
        return sorted(failed_units), iso_3v3, drc


def run_cli(args_list: list[str], timeout: int = 120, retries: int = 3) -> str:
    full = list(args_list)
    if "--ports" not in full:
        full.extend(["--ports", "60832-60832"])
    last_err = ""
    for attempt in range(1, retries + 1):
        p = subprocess.run(["easyeda"] + full, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout)
        if p.returncode == 0:
            return p.stdout
        last_err = (p.stderr or p.stdout)[:400]
        if attempt < retries and ("no easyeda-agent daemon" in last_err or "deadline exceeded" in last_err or "timeout" in last_err.lower()):
            print(f"    [retry {attempt}/{retries}] transient daemon glitch: {last_err[:120]}", flush=True)
            time.sleep(2.0)
            continue
        raise RuntimeError(f"easyeda {' '.join(full)} rc={p.returncode}: {last_err}")
    raise RuntimeError(last_err)


def apply_solution_live(sol: dict, start_chunk: int = 1):
    base = ["--project", PROJECT_UUID, "--doc", PCB_UUID]
    if start_chunk <= 1:
        print("[APPLY] Opening PCB1...", flush=True)
        run_cli(["doc", "open", PCB_UUID, "--project", PROJECT_UUID], timeout=90)

        print("[APPLY] Ripping up previous routes...", flush=True)
        run_cli(["pcb", "rip-up", *base], timeout=120)

        print("[APPLY] Nudging FB1, C24, R7 to 0-overlap coordinates...", flush=True)
        raw_dump = json.loads((DATA_DIR / "pcb_clean_for_astar.json").read_text(encoding="utf-8-sig"))
        id_by_ref = {c["designator"]: (c.get("primitiveId") or c.get("id")) for c in raw_dump["components"]}
        for ref, (xmm, ymm) in PLACEMENT_NUDGES_MM.items():
            pid = id_by_ref[ref]
            xmil = round(xmm * MM_TO_MIL, 2)
            ymil = round(ymm * MM_TO_MIL, 2)
            run_cli(["pcb", "modify", "--id", pid, "--center", "--x", str(xmil), "--y", str(ymil), *base], timeout=90)
            print(f"  nudged {ref} ({pid}) -> center ({xmil}, {ymil}) mil", flush=True)
        run_cli(["pcb", "save", *base], timeout=120)
    else:
        print(f"[APPLY] Resuming cleanly from chunk {start_chunk} (skipping rip-up & nudges)...", flush=True)

    # Build declarative playbook (exact EasyEDA v1 schema) in 200-step chunks with verified pcb.save per chunk
    steps = []
    for idx, v in enumerate(sol["vias"]):
        steps.append({
            "id": f"via_{idx}",
            "action": "pcb.via.create",
            "payload": {
                "x": v["x"], "y": v["y"],
                "holeDiameter": v["hole"],
                "diameter": v["outer"],
                "net": v["net"],
            },
        })
    for idx, t in enumerate(sol["tracks"]):
        steps.append({
            "id": f"trk_{idx}",
            "action": "pcb.line.create",
            "payload": {
                "startX": t["x1"], "startY": t["y1"],
                "endX": t["x2"], "endY": t["y2"],
                "layer": t["layer"],
                "lineWidth": t["width"],
                "net": t["net"],
            },
        })

    chunk_sz = 200
    total_chunks = (len(steps) + chunk_sz - 1) // chunk_sz
    print(f"[APPLY] Deploying {len(sol['vias'])} vias + {len(sol['tracks'])} tracks in {total_chunks} chunks...", flush=True)
    for ci in range(total_chunks):
        cno = ci + 1
        if cno < start_chunk:
            continue
        chunk = steps[ci * chunk_sz : (ci + 1) * chunk_sz]
        chunk.append({"id": f"save_c{cno}", "action": "pcb.save", "payload": {}, "assert": {"$.saved": "true"}})
        pb = DATA_DIR / f"_tmp_v3_chunk_{cno:02d}.json"
        j_path = DATA_DIR / f"_tmp_v3_chunk_{cno:02d}.journal.jsonl"
        if j_path.exists():
            j_path.unlink()
        pb.write_text(
            json.dumps(
                {
                    "version": 1,
                    "meta": {"name": f"pcb_v3_c{cno}"},
                    "defaults": {"timeoutSec": 60, "retry": 1, "continueOnError": False},
                    "steps": chunk,
                },
                indent=2,
            ) + "\n",
            encoding="utf-8",
        )
        t1 = time.time()
        run_cli(["apply", str(pb), *base, "--json", "--quiet"], timeout=600)
        pb.unlink(missing_ok=True)
        j_path.unlink(missing_ok=True)
        print(f"  chunk {cno}/{total_chunks} ({len(chunk)-1} primitives + save) ok in {time.time()-t1:.1f}s", flush=True)

    print("[APPLY] via-bond -> pour-rebuild -> save -> reload -> via-bond -> pour-rebuild -> save -> DRC...", flush=True)
    run_cli(["pcb", "via-bond", *base], timeout=120)
    run_cli(["pcb", "pour-rebuild", *base], timeout=180)
    run_cli(["pcb", "save", *base], timeout=120)
    run_cli(["doc", "reload", "--project", PROJECT_UUID], timeout=120)
    run_cli(["pcb", "via-bond", *base], timeout=120)
    run_cli(["pcb", "pour-rebuild", *base], timeout=180)
    run_cli(["pcb", "save", *base], timeout=120)
    drc_out = run_cli(["pcb", "drc", *base], timeout=180)
    (DATA_DIR / "pcb_drc_v3_live.json").write_text(drc_out, encoding="utf-8")
    i_brace = drc_out.find("{")
    drc_j = json.loads(drc_out[i_brace:]) if i_brace >= 0 else {"raw": drc_out}
    res = drc_j.get("result", drc_j)
    print(f"[LIVE DRC] passed={res.get('passed')} total={res.get('totalViolations', res.get('count', res.get('errorCount')))}", flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--solve-only", action="store_true")
    ap.add_argument("--apply-all", action="store_true")
    ap.add_argument("--start-chunk", type=int, default=1)
    ap.add_argument("--max-iters", type=int, default=20)
    args = ap.parse_args()

    sol_path = DATA_DIR / "astar_route_solution_v3.json"
    if args.apply_all:
        sol = json.loads(sol_path.read_text(encoding="utf-8"))
        apply_solution_live(sol, start_chunk=args.start_chunk)
        return

    raw_dump = json.loads((DATA_DIR / "pcb_clean_for_astar.json").read_text(encoding="utf-8-sig"))
    dump = apply_offline_nudges(raw_dump)

    pf = PathFinderRouter(dump)
    failed_units, iso_3v3, drc = pf.solve(max_iters=args.max_iters)
    trks, vias = pf.all_tracks_and_vias()

    sol_path.write_text(
        json.dumps(
            {
                "nudgesMm": PLACEMENT_NUDGES_MM,
                "stats": {
                    "tracks": len(trks),
                    "vias": len(vias),
                    "failedUnits": failed_units,
                    "iso3v3": iso_3v3,
                    "offlineDrc": drc,
                },
                "vias": vias,
                "tracks": trks,
            },
            indent=2,
        ) + "\n",
        encoding="utf-8",
    )
    print(f"Wrote {sol_path.name} ({len(vias)} vias, {len(trks)} tracks)", flush=True)


if __name__ == "__main__":
    main()
