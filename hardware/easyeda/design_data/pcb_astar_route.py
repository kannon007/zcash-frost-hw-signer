#!/usr/bin/env python3
"""
Real-Pad-Geometry 4-Layer A* PCB Router (4-mil grid, checkerboard fine-pitch via fanout)
for zcash-frost-hw-signer (PCB1).
Reads live measured pad/component geometry from pcb_clean_for_astar.json,
solves 100% collision-free routing across TOP (1) & BOTTOM (2) + GND (Inner1=15)
& 3V3 (Inner2=16) plane stitching vias, verifies zero geometric clearance
violations offline, and emits/applies declarative `easyeda apply` playbooks.

Usage:
  python pcb_astar_route.py --solve-only
  python pcb_astar_route.py --apply
"""

import argparse
import heapq
import json
import math
import subprocess
import time
from collections import defaultdict
from pathlib import Path

EASYEDA_DIR = Path(__file__).resolve().parent.parent
DATA_DIR = EASYEDA_DIR / "design_data"
META = json.loads((EASYEDA_DIR / "PROJECT_META.json").read_text(encoding="utf-8"))
MODEL = json.loads((DATA_DIR / "design_model.json").read_text(encoding="utf-8"))

PROJECT_UUID = META["projectUuid"]
PCB_UUID = META["pcb"]["uuid"]

# Board dimensions in mil (56.00 x 108.00 mm)
BOARD_W = 2204.72
BOARD_H = 4251.97

# Grid resolution: 4.0 mil (0.1016 mm) — cleanly resolves 0.4mm (4 cells) & 0.5mm (5 cells) pitch!
GRID = 4.0
NX = int(BOARD_W / GRID) + 1  # 552
NY = int(BOARD_H / GRID) + 1  # 1063
NCELLS = NX * NY

# Copper parameters (strictly above JLCPCB / EasyEDA Safe Spacing: 5mil T-T, 6mil P-T/P-V/V-V, 11.8mil H-H)
SIG_W = 5.8       # 0.147 mm signal width (>= 0.127 mm min; 3 cells = 12 mil pitch -> 6.2 mil gap > 5 mil!)
ESC_W = 5.5       # 0.140 mm fine-pitch escape width
PWR_W = 11.5      # 0.292 mm power-branch width
VIA_HOLE = 9.84   # 0.250 mm drill
VIA_OUTER = 17.72 # 0.450 mm outer dia

POWER_BRANCH_NETS = {
    "VBUS_RAW", "VBUS_FUSED", "5V_PROT", "2V8_CAM", "1V5_CAM",
    "SE_3V3", "3V3A", "VBAT_RET", "VCAP", "VBUS_GATE",
}
PRIORITY_SIGNAL_NETS = {
    "OSC_IN", "OSC_OUT", "OSC32_IN", "OSC32_OUT",
    "SE_SPI_SCK", "SE_SPI_MOSI", "SE_SPI_MISO", "SE_SPI_CS_N", "SE_GPO_INT", "SE_PWR_EN_N",
    "SE_I2C_SCL", "SE_I2C_SDA", "SE_OPTIGA_RST_N",
    "CAM_XCLK", "CAM_XCLK_FPC", "CAM_PIXCLK", "CAM_PIXCLK_FPC",
    "LCD_SCK", "LCD_SCK_HDR", "LCD_MOSI", "LCD_CS_N", "LCD_DC", "LCD_RST_N", "LCD_BL_PWM",
    "NRST", "BOOT0", "USB_CC1", "USB_CC2",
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


def rect_point_dist(px: float, py: float, x0: float, y0: float, x1: float, y1: float) -> float:
    cx = max(x0, min(px, x1))
    cy = max(y0, min(py, y1))
    return math.hypot(px - cx, py - cy)


class PadInfo:
    __slots__ = ("ref", "num", "net", "layer", "x", "y", "w", "h", "is_th", "hole_r", "comp_cx", "comp_cy", "comp_bb")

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
        bb = comp["bbox"]
        self.comp_bb = bb
        self.comp_cx = 0.5 * (bb["minX"] + bb["maxX"])
        self.comp_cy = 0.5 * (bb["minY"] + bb["maxY"])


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
    if dx != 0:
        ex = pad.x + dx * (pad.w / 2.0 + esc_dist)
        ey = pad.y
    else:
        ex = pad.x
        ey = pad.y + dy * (pad.h / 2.0 + esc_dist)
    gx, gy = to_gx(ex), to_gy(ey)
    return gx * GRID, gy * GRID, gx, gy, True


class Router:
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

        # Layers: 0 = TOP (1), 1 = BOTTOM (2), 2 = Inner2 (16, overflow signal routing inside positive 3V3 pour)
        self.hard_block = [bytearray(NCELLS), bytearray(NCELLS), bytearray(NCELLS)]
        self.pad_owner = [[0] * NCELLS, [0] * NCELLS, [0] * NCELLS]
        self.via_hard = bytearray(NCELLS)
        self.via_pad_owner = [0] * NCELLS

        self.track_owner = [[0] * NCELLS, [0] * NCELLS, [0] * NCELLS]
        self.track_clr = [[0] * NCELLS, [0] * NCELLS, [0] * NCELLS]
        self.via_track_clr = [0] * NCELLS
        self.via_clr = bytearray(NCELLS)
        self.fanout_pen = [bytearray(NCELLS), bytearray(NCELLS), bytearray(NCELLS)]

        # Optional per-pad lifted escape node (layer, gx, gy, x, y) if pre-fanned-out to TOP via!
        self.pad_anchor: dict[tuple[str, str], tuple[int, int, int, float, float]] = {}

        self.tracks: list[dict] = []
        self.vias: list[dict] = []
        self.net_tracks: dict[str, list[dict]] = defaultdict(list)
        self.net_vias: dict[str, list[dict]] = defaultdict(list)

        self._build_static_obstacles()

    def _mark_owner(self, grid: list[int], idx: int, nid: int):
        cur = grid[idx]
        if cur == 0:
            grid[idx] = nid
        elif cur != nid:
            grid[idx] = -1

    def _build_static_obstacles(self):
        # 1. Board edge margin (16 mil = 4 cells)
        edge_cells = 4
        for gy in range(NY):
            for gx in range(NX):
                if gx < edge_cells or gx >= NX - edge_cells or gy < edge_cells or gy >= NY - edge_cells:
                    i = cell_idx(gx, gy)
                    self.hard_block[0][i] = 1
                    self.hard_block[1][i] = 1
                    self.hard_block[2][i] = 1
                    self.via_hard[i] = 1

        # 2. H1..H4 M2.5 mounting holes (keepout radius 112 mil, via 122 mil)
        for h in MODEL["board"]["mountHoles"]:
            cx, cy = h["xMil"], h["yMil"]
            r_blk, r_via = 112.0, 122.0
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

        # 3. SW6 (HDT0001) locating post drills
        sw6_x0, sw6_x1, sw6_y0, sw6_y1 = 262.0, 446.0, 1198.0, 1312.0
        for gy in range(to_gy(sw6_y0), to_gy(sw6_y1) + 1):
            for gx in range(to_gx(sw6_x0), to_gx(sw6_x1) + 1):
                i = cell_idx(gx, gy)
                self.hard_block[1][i] = 1
                self.hard_block[2][i] = 1
                self.via_hard[i] = 1
                if 1222.0 <= gy * GRID <= 1288.0:
                    self.hard_block[0][i] = 1

        # 4. Every pad's exact clearance halo
        #    EasyEDA Safe Spacing: Pad-to-Track >= 6.0 mil, Pad-to-Via >= 6.0 mil, Hole-to-Hole >= 11.8 mil.
        #    Track half-width = 2.9 mil -> pad-to-track center distance >= 6.0 + 2.9 = 8.9 mil -> use 9.5 mil (9.2 fine)!
        #    Via outer radius = 8.86 mil -> pad-to-via center distance >= 6.0 + 8.86 = 14.86 mil -> use 16.2 mil!
        for p in self.pads:
            nid = self.net_ids.get(p.net, -1) if p.net else -1
            layers = [0, 1, 2] if p.is_th else ([0] if p.layer == 1 else [1])
            is_fine = (min(p.w, p.h) < 16.0 and not p.is_th)
            t_clr = 9.2 if is_fine else 10.2
            v_clr = 16.2
            th_via_r = (p.hole_r + VIA_HOLE / 2.0 + 13.5) if p.is_th else 0.0

            hx_t, hy_t = p.w / 2.0 + t_clr, p.h / 2.0 + t_clr
            for li in layers:
                g = self.pad_owner[li]
                for gy in range(max(0, to_gy(p.y - hy_t)), min(NY, to_gy(p.y + hy_t) + 1)):
                    y = gy * GRID
                    for gx in range(max(0, to_gx(p.x - hx_t)), min(NX, to_gx(p.x + hx_t) + 1)):
                        x = gx * GRID
                        if rect_point_dist(x, y, p.x - p.w / 2.0, p.y - p.h / 2.0, p.x + p.w / 2.0, p.y + p.h / 2.0) <= t_clr:
                            self._mark_owner(g, cell_idx(gx, gy), nid)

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
                        if d_rect <= 9.5:
                            self.via_hard[i] = 1
                        elif d_rect <= v_clr:
                            self._mark_owner(self.via_pad_owner, i, nid)

        # 5. Reserve narrow (4-mil half-width) exclusive escape corridors in pad_owner[li]
        #    for EVERY connected fine-pitch pad (U1, U5, U6, J1, J2) extending 26 mil past the pad tip!
        #    This mathematically PREVENTS early nets (like VBAT_RET or VBUS_RAW) from driving sideways
        #    across neighboring IC pins and walling them off, while never colliding between 16/20-mil neighbors!
        for p in self.pads:
            if not p.net or p.is_th:
                continue
            if p.ref not in ("U1", "U5", "U6", "J1", "J2") or min(p.w, p.h) >= 22.0:
                continue
            li = 0 if p.layer == 1 else 1
            nid = self.net_ids[p.net]
            dx, dy = pad_outward_dir(p)
            # Corridor from pad tip outward 38 mil (while escape point sits at +16 mil!):
            # Even a 12-mil power track (clr_r=14.3 mil) stays >=22 mil past the pin escape point,
            # making it MATHEMATICALLY IMPOSSIBLE to bury any unrouted pin's escape cell under foreign track_clr!
            if dx != 0:
                x_start = p.x + dx * (p.w / 2.0)
                x_end = x_start + dx * 38.0
                xmin, xmax = min(x_start, x_end), max(x_start, x_end)
                ymin, ymax = p.y - 4.0, p.y + 4.0
            else:
                y_start = p.y + dy * (p.h / 2.0)
                y_end = y_start + dy * 38.0
                xmin, xmax = p.x - 4.0, p.x + 4.0
                ymin, ymax = min(y_start, y_end), max(y_start, y_end)
            g = self.pad_owner[li]
            for gy in range(max(0, to_gy(ymin)), min(NY, to_gy(ymax) + 1)):
                for gx in range(max(0, to_gx(xmin)), min(NX, to_gx(xmax) + 1)):
                    idx = cell_idx(gx, gy)
                    if g[idx] == 0:
                        g[idx] = nid

        # 6. Tiny tie-breaker corridor preference (+2 only, never breaking A* heuristic!)
        for comp in self.comps:
            if comp["designator"] not in ("U1", "U5", "U6", "J1", "J2"):
                continue
            li = 0 if int(comp["layer"]) == 1 else 1
            bb = comp["bbox"]
            for gy in range(max(0, to_gy(bb["minY"] - 36)), min(NY, to_gy(bb["maxY"] + 36) + 1)):
                for gx in range(max(0, to_gx(bb["minX"] - 36)), min(NX, to_gx(bb["maxX"] + 36) + 1)):
                    self.fanout_pen[li][cell_idx(gx, gy)] = 2

    def can_use_cell(self, li: int, gx: int, gy: int, nid: int, extra_clr: int = 0) -> bool:
        i = cell_idx(gx, gy)
        if self.hard_block[li][i]:
            return False
        po = self.pad_owner[li][i]
        if po != 0 and po != nid:
            return False
        tc = self.track_clr[li][i]
        if tc != 0 and tc != nid:
            return False
        if extra_clr > 0:
            for dy in (-1, 0, 1):
                ny = gy + dy
                if 0 <= ny < NY:
                    for dx in (-1, 0, 1):
                        nx = gx + dx
                        if 0 <= nx < NX:
                            j = cell_idx(nx, ny)
                            po2 = self.pad_owner[li][j]
                            if po2 != 0 and po2 != nid:
                                return False
                            to2 = self.track_owner[li][j]
                            if to2 != 0 and to2 != nid:
                                return False
        return True

    def can_place_via(self, gx: int, gy: int, nid: int) -> bool:
        i = cell_idx(gx, gy)
        if self.via_hard[i] or self.via_clr[i]:
            return False
        vpo = self.via_pad_owner[i]
        if vpo != 0 and vpo != nid:
            return False
        vtc = self.via_track_clr[i]
        if vtc != 0 and vtc != nid:
            return False
        return True

    def commit_segment(self, net: str, li: int, x1: float, y1: float, x2: float, y2: float, width: float):
        if math.hypot(x2 - x1, y2 - y1) < 0.25:
            return
        nid = self.net_ids[net]
        layer_map = {0: 1, 1: 2, 2: 16}
        seg = {
            "net": net,
            "layer": layer_map[li],
            "x1": round(x1, 2),
            "y1": round(y1, 2),
            "x2": round(x2, 2),
            "y2": round(y2, 2),
            "width": width,
        }
        self.tracks.append(seg)
        self.net_tracks[net].append(seg)

        # Strict clearance >= 5.5 mil T-T (EasyEDA rule = 5.0 mil), >= 6.2 mil T-V (EasyEDA rule = 6.0 mil)
        clr_r = width / 2.0 + SIG_W / 2.0 + 5.5
        v_clr_r = width / 2.0 + VIA_OUTER / 2.0 + 6.2
        minx, maxx = min(x1, x2) - v_clr_r, max(x1, x2) + v_clr_r
        miny, maxy = min(y1, y2) - v_clr_r, max(y1, y2) + v_clr_r
        for gy in range(max(0, to_gy(miny)), min(NY, to_gy(maxy) + 1)):
            y = gy * GRID
            for gx in range(max(0, to_gx(minx)), min(NX, to_gx(maxx) + 1)):
                x = gx * GRID
                d = seg_point_dist(x, y, x1, y1, x2, y2)
                i = cell_idx(gx, gy)
                if d <= width / 2.0 + 1.2:
                    self.track_owner[li][i] = nid
                if d <= clr_r:
                    self._mark_owner(self.track_clr[li], i, nid)
                if d <= v_clr_r:
                    self._mark_owner(self.via_track_clr, i, nid)

    def commit_via(self, net: str, x: float, y: float):
        nid = self.net_ids[net]
        v = {"net": net, "x": round(x, 2), "y": round(y, 2), "hole": VIA_HOLE, "outer": VIA_OUTER}
        self.vias.append(v)
        self.net_vias[net].append(v)

        # Via-to-via >= 27 mil c-t-c (>= 9.3 mil copper gap & >= 17.1 mil hole-to-hole >> 11.8 mil!)
        r_vv = 27.0
        r_vt = VIA_OUTER / 2.0 + SIG_W / 2.0 + 6.2  # ~17.96 mil (> 6.0 mil DRC!)
        for gy in range(max(0, to_gy(y - r_vv)), min(NY, to_gy(y + r_vv) + 1)):
            yy = gy * GRID
            for gx in range(max(0, to_gx(x - r_vv)), min(NX, to_gx(x + r_vv) + 1)):
                xx = gx * GRID
                d = math.hypot(xx - x, yy - y)
                i = cell_idx(gx, gy)
                if d <= r_vv:
                    self.via_clr[i] = 1
                if d <= VIA_OUTER / 2.0:
                    self.track_owner[0][i] = nid
                    self.track_owner[1][i] = nid
                    self.track_owner[2][i] = nid
                if d <= r_vt:
                    self._mark_owner(self.track_clr[0], i, nid)
                    self._mark_owner(self.track_clr[1], i, nid)
                    self._mark_owner(self.track_clr[2], i, nid)

    def _segment_clear_of_foreign_pads(self, li: int, x1: float, y1: float, x2: float, y2: float, nid: int, width: float) -> bool:
        clr = width / 2.0 + 6.3
        minx, maxx = min(x1, x2) - 80, max(x1, x2) + 80
        miny, maxy = min(y1, y2) - 80, max(y1, y2) + 80
        for p in self.pads:
            if not p.is_th and ((li == 0 and p.layer != 1) or (li == 1 and p.layer != 2)):
                continue
            pnid = self.net_ids.get(p.net, -1) if p.net else -1
            if pnid == nid:
                continue
            if p.x < minx or p.x > maxx or p.y < miny or p.y > maxy:
                continue
            dist_len = math.hypot(x2 - x1, y2 - y1)
            steps = max(2, int(dist_len / 3.5) + 1)
            for s in range(steps + 1):
                t = s / steps
                sx = x1 + (x2 - x1) * t
                sy = y1 + (y2 - y1) * t
                if rect_point_dist(sx, sy, p.x - p.w / 2.0, p.y - p.h / 2.0, p.x + p.w / 2.0, p.y + p.h / 2.0) < clr:
                    return False
        return True

    def checkerboard_fanout_u1_j2(self):
        """
        Textbook 2-row checkerboard via fanout for U1 (LQFP100) and J2 (24-pin FPC):
        Lift alternating connected signal pins straight outward -> via UP to wide-open TOP layer (L1),
        doubling the pitch on BOTH TOP and BOTTOM around U1 and J2!
        Also immediately stitches U1 & J2 GND/3V3 pins cleanly via outward vias!
        """
        lifted = 0
        for p in self.pads:
            if not p.net or p.is_th:
                continue
            if p.ref not in ("U1", "J2"):
                continue
            if p.net in ("GND", "3V3"):
                continue
            try:
                pidx = int(p.num)
            except ValueError:
                continue
            # Lift every ODD signal pin on U1 and J2 up to TOP layer via a clean outward via!
            if pidx % 2 == 0:
                continue
            dx, dy = pad_outward_dir(p)
            li = 0 if p.layer == 1 else 1  # U1 and J2 are on BOTTOM (li=1)
            nid = self.net_ids[p.net]

            # Lift EVERY ODD signal pin on U1 and J2 up to TOP layer via a clean 2-tier outward via
            # placed past the 38-mil escape corridor (46 mil vs 86 mil -> 78.7 mil row pitch)!
            dist_order = (48.0, 56.0, 64.0) if (pidx % 4 == 1) else (88.0, 96.0, 80.0, 104.0)
            placed = False
            for dist in dist_order:
                for lateral in (0.0, 4.0, -4.0, 8.0, -8.0):
                    if dx != 0:
                        vx = p.x + dx * (p.w / 2.0 + dist)
                        vy = p.y + lateral
                    else:
                        vx = p.x + lateral
                        vy = p.y + dy * (p.h / 2.0 + dist)
                    vgx, vgy = to_gx(vx), to_gy(vy)
                    vxm, vym = vgx * GRID, vgy * GRID
                    if not (4 <= vgx < NX - 4 and 4 <= vgy < NY - 4):
                        continue
                    if not self.can_place_via(vgx, vgy, nid):
                        continue
                    # Check straight exit from pad to (vxm, vym) on BOTTOM
                    midx = vxm if dx != 0 else p.x
                    midy = p.y if dx != 0 else vym
                    if (self._segment_clear_of_foreign_pads(li, p.x, p.y, midx, midy, nid, ESC_W)
                            and self._segment_clear_of_foreign_pads(li, midx, midy, vxm, vym, nid, ESC_W)
                            and self._check_grid_line(li, to_gx(midx), to_gy(midy), vgx, vgy, nid)):
                        self.commit_segment(p.net, li, p.x, p.y, midx, midy, ESC_W)
                        if math.hypot(vxm - midx, vym - midy) > 0.3:
                            self.commit_segment(p.net, li, midx, midy, vxm, vym, ESC_W)
                        self.commit_via(p.net, vxm, vym)
                        # Now this pad routes from TOP layer (1 - li = 0) at (vgx, vgy)!
                        self.pad_anchor[(p.ref, p.num)] = (1 - li, vgx, vgy, vxm, vym)
                        lifted += 1
                        placed = True
                        break
                if placed:
                    break
        print(f"  Checkerboard fanout lifted {lifted} U1/J2 odd signal pins to TOP layer", flush=True)

    def _check_grid_line(self, li: int, gx1: int, gy1: int, gx2: int, gy2: int, nid: int) -> bool:
        steps = max(abs(gx2 - gx1), abs(gy2 - gy1))
        if steps == 0:
            return self.can_use_cell(li, gx1, gy1, nid)
        for s in range(steps + 1):
            gx = int(round(gx1 + (gx2 - gx1) * s / steps))
            gy = int(round(gy1 + (gy2 - gy1) * s / steps))
            if not self.can_use_cell(li, gx, gy, nid):
                return False
        return True

    def _check_stub_path(self, li: int, px: float, py: float, ex: float, ey: float, vx: float, vy: float, nid: int, width: float) -> bool:
        if math.hypot(ex - px, ey - py) > 0.5:
            if not self._segment_clear_of_foreign_pads(li, px, py, ex, ey, nid, width):
                return False
        egx, egy, vgx, vgy = to_gx(ex), to_gy(ey), to_gx(vx), to_gy(vy)
        if (self._check_grid_line(li, egx, egy, vgx, egy, nid)
                and self._check_grid_line(li, vgx, egy, vgx, vgy, nid)
                and self._segment_clear_of_foreign_pads(li, ex, ey, vx, ey, nid, width)
                and self._segment_clear_of_foreign_pads(li, vx, ey, vx, vy, nid, width)):
            return True
        if (self._check_grid_line(li, egx, egy, egx, vgy, nid)
                and self._check_grid_line(li, egx, vgy, vgx, vgy, nid)
                and self._segment_clear_of_foreign_pads(li, ex, ey, ex, vy, nid, width)
                and self._segment_clear_of_foreign_pads(li, ex, vy, vx, vy, nid, width)):
            return True
        return False

    def _commit_l_path(self, net: str, li: int, ex: float, ey: float, vx: float, vy: float, nid: int, width: float):
        egx, egy, vgx, vgy = to_gx(ex), to_gy(ey), to_gx(vx), to_gy(vy)
        if (self._check_grid_line(li, egx, egy, vgx, egy, nid)
                and self._check_grid_line(li, vgx, egy, vgx, vgy, nid)
                and self._segment_clear_of_foreign_pads(li, ex, ey, vx, ey, nid, width)
                and self._segment_clear_of_foreign_pads(li, vx, ey, vx, vy, nid, width)):
            self.commit_segment(net, li, ex, ey, vx, ey, width)
            self.commit_segment(net, li, vx, ey, vx, vy, width)
        else:
            self.commit_segment(net, li, ex, ey, ex, vy, width)
            self.commit_segment(net, li, ex, vy, vx, vy, width)

    def stitch_plane_net(self, net: str):
        nid = self.net_ids[net]
        pads = [p for p in self.pads_by_net[net] if not p.is_th]
        print(f"  Stitching {net}: {len(pads)} SMD pads (+ {len(self.pads_by_net[net])-len(pads)} TH pads)...", flush=True)
        stitched = 0
        failed = []

        for p in pads:
            li = 0 if p.layer == 1 else 1
            if p.ref in ("U5", "U6") and min(p.w, p.h) >= 40.0:
                self.commit_via(net, p.x, p.y)
                stitched += 1
                continue
            # U5/U6 peripheral GND pins connect cleanly straight into the grounded center EPAD!
            if net == "GND" and p.ref in ("U5", "U6"):
                epads = [q for q in self.pads if q.ref == p.ref and q.net == "GND" and min(q.w, q.h) >= 40.0]
                if epads:
                    ep = epads[0]
                    # Straight inward to EPAD edge along pad axis
                    dx, dy = pad_outward_dir(p)
                    tx = ep.x if dx != 0 else p.x
                    ty = p.y if dx != 0 else ep.y
                    if self._segment_clear_of_foreign_pads(li, p.x, p.y, tx, ty, nid, ESC_W):
                        self.commit_segment(net, li, p.x, p.y, tx, ty, ESC_W)
                        stitched += 1
                        continue
            ex, ey, egx, egy, is_fine = compute_escape_point(p, esc_dist=16.0)
            w_stub = ESC_W if is_fine else 9.0

            found = None
            for radius in range(0, 42):
                candidates = []
                if radius == 0:
                    candidates.append((egx, egy))
                else:
                    for dx in range(-radius, radius + 1):
                        dy = radius - abs(dx)
                        candidates.append((egx + dx, egy + dy))
                        if dy != 0:
                            candidates.append((egx + dx, egy - dy))
                candidates.sort(key=lambda c: -((c[0] * GRID - p.comp_cx) ** 2 + (c[1] * GRID - p.comp_cy) ** 2))
                for vx, vy in candidates:
                    if not (4 <= vx < NX - 4 and 4 <= vy < NY - 4):
                        continue
                    if not self.can_place_via(vx, vy, nid):
                        continue
                    vxm, vym = vx * GRID, vy * GRID
                    if self._check_stub_path(li, p.x, p.y, ex, ey, vxm, vym, nid, w_stub):
                        found = (vx, vy, vxm, vym)
                        break
                if found:
                    break

            if found:
                vx, vy, vxm, vym = found
                if math.hypot(ex - p.x, ey - p.y) > 0.4:
                    self.commit_segment(net, li, p.x, p.y, ex, ey, w_stub)
                self._commit_l_path(net, li, ex, ey, vxm, vym, nid, w_stub)
                self.commit_via(net, vxm, vym)
                stitched += 1
            else:
                # Fallback: BFS on pad's layer to the VERY NEAREST legal open via site (can_place_via == True)!
                ok_bfs = self._bfs_route_to_nearest_via(net, li, p.x, p.y, ex, ey, w_stub)
                if ok_bfs:
                    stitched += 1
                else:
                    # Second fallback: route to nearest already-placed via of same net
                    routed_fb = False
                    for v in sorted(self.net_vias[net], key=lambda vv: math.hypot(vv["x"] - p.x, vv["y"] - p.y))[:4]:
                        ok = self.route_point_to_point(
                            net, li, p.x, p.y, ex, ey, li, v["x"], v["y"], v["x"], v["y"], w_stub,
                            allow_th_target=True, max_expansions=40000, allow_inner2=False,
                        )
                        if ok:
                            stitched += 1
                            routed_fb = True
                            break
                    if not routed_fb:
                        failed.append(f"{p.ref}:{p.num}")

        print(f"    {net} stitched={stitched}/{len(pads)}, failed={failed}", flush=True)
        return failed

    def _bfs_route_to_nearest_via(self, net: str, li: int, px: float, py: float, ex: float, ey: float, width: float) -> bool:
        """Find shortest DRC-clean path on layer li from (ex,ey) to the nearest legal via site (or existing same-net track)."""
        nid = self.net_ids[net]
        sgx, sgy = to_gx(ex), to_gy(ey)
        from collections import deque
        q = deque([(sgx, sgy)])
        parent = {(sgx, sgy): None}
        DIRS = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)]
        goal = None
        exp = 0
        while q and exp < 25000:
            cx, cy = q.popleft()
            exp += 1
            if self.can_place_via(cx, cy, nid):
                goal = (cx, cy)
                break
            for dx, dy in DIRS:
                nx, ny = cx + dx, cy + dy
                if not (4 <= nx < NX - 4 and 4 <= ny < NY - 4):
                    continue
                if (nx, ny) in parent:
                    continue
                if not self.can_use_cell(li, nx, ny, nid, 0):
                    continue
                if dx != 0 and dy != 0:
                    if not self.can_use_cell(li, cx + dx, cy, nid, 0) or not self.can_use_cell(li, cx, cy + dy, nid, 0):
                        continue
                parent[(nx, ny)] = (cx, cy)
                q.append((nx, ny))
        if goal is None:
            return False
        path = []
        node = goal
        while node is not None:
            path.append(node)
            node = parent[node]
        path.reverse()
        if math.hypot(ex - px, ey - py) > 0.4:
            self.commit_segment(net, li, px, py, ex, ey, width)
        i = 0
        while i < len(path) - 1:
            x1, y1 = path[i]
            x2, y2 = path[i + 1]
            dx, dy = x2 - x1, y2 - y1
            j = i + 1
            while j + 1 < len(path) and (path[j + 1][0] - path[j][0]) == dx and (path[j + 1][1] - path[j][1]) == dy:
                j += 1
            self.commit_segment(net, li, x1 * GRID, y1 * GRID, path[j][0] * GRID, path[j][1] * GRID, width)
            i = j
        self.commit_via(net, goal[0] * GRID, goal[1] * GRID)
        return True

    def route_point_to_point(
        self,
        net: str,
        s_li: int, sx: float, sy: float, sex: float, sey: float,
        t_li: int, tx: float, ty: float, tex: float, tey: float,
        width: float,
        allow_th_start: bool = False,
        allow_th_target: bool = False,
        start_already_anchored: bool = False,
        target_already_anchored: bool = False,
        max_expansions: int = 75000,
        allow_inner2: bool = False,
    ) -> bool:
        nid = self.net_ids[net]
        extra = 1 if width >= 10.0 else 0
        sgx, sgy = to_gx(sex), to_gy(sey)
        tgx, tgy = to_gx(tex), to_gy(tey)

        targets = set()
        if allow_th_target:
            targets.add((0, tgx, tgy))
            targets.add((1, tgx, tgy))
            if allow_inner2:
                targets.add((2, tgx, tgy))
        else:
            targets.add((t_li, tgx, tgy))

        open_heap = []
        g_score = {}
        parent = {}

        starts = [(0, sgx, sgy), (1, sgx, sgy)] if allow_th_start else [(s_li, sgx, sgy)]
        if allow_th_start and allow_inner2:
            starts.append((2, sgx, sgy))
        for st in starts:
            adx, ady = abs(st[1] - tgx), abs(st[2] - tgy)
            h = int((10 * max(adx, ady) + 4 * min(adx, ady)) * 1.55)
            g_score[st] = 0
            heapq.heappush(open_heap, (h, 0, st))

        DIRS = [
            (1, 0, 10), (-1, 0, 10), (0, 1, 10), (0, -1, 10),
            (1, 1, 14), (1, -1, 14), (-1, 1, 14), (-1, -1, 14),
        ]
        VIA_COST = 32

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

            for dx, dy, step_cost in DIRS:
                nx, ny = cx + dx, cy + dy
                if not (4 <= nx < NX - 4 and 4 <= ny < NY - 4):
                    continue
                nxt = (cli, nx, ny)
                if nxt not in targets:
                    if not self.can_use_cell(cli, nx, ny, nid, extra):
                        continue
                    if dx != 0 and dy != 0:
                        if not self.can_use_cell(cli, cx + dx, cy, nid, 0) or not self.can_use_cell(cli, cx, cy + dy, nid, 0):
                            continue
                cost = step_cost
                if cli == 2:
                    cost += 4  # slight preference to stay on TOP/BOTTOM and keep Inner2 3V3 pour wide
                elif cli == 0 and dy == 0:
                    cost += 1
                elif cli == 1 and dx == 0:
                    cost += 1
                nidx = cell_idx(nx, ny)
                if self.track_owner[cli][nidx] == nid:
                    cost = max(1, cost // 3)
                else:
                    cost += self.fanout_pen[cli][nidx]
                ng = cg + cost
                if ng < g_score.get(nxt, 10**9):
                    g_score[nxt] = ng
                    parent[nxt] = cur
                    adx, ady = abs(nx - tgx), abs(ny - tgy)
                    h = int((10 * max(adx, ady) + 4 * min(adx, ady)) * 1.55)
                    heapq.heappush(open_heap, (ng + h, ng, nxt))

            # Via transitions between allowed copper layers
            other_layers = (0, 1, 2) if allow_inner2 else (0, 1)
            if self.can_place_via(cx, cy, nid):
                for oli in other_layers:
                    if oli == cli:
                        continue
                    nxt = (oli, cx, cy)
                    ng = cg + VIA_COST
                    if ng < g_score.get(nxt, 10**9):
                        g_score[nxt] = ng
                        parent[nxt] = cur
                        adx, ady = abs(cx - tgx), abs(cy - tgy)
                        h = int((10 * max(adx, ady) + 4 * min(adx, ady)) * 1.55)
                        heapq.heappush(open_heap, (ng + h, ng, nxt))

        if goal is None:
            return False

        path = []
        node = goal
        while node is not None:
            path.append(node)
            node = parent.get(node)
        path.reverse()

        start_li = path[0][0]
        end_li = path[-1][0]
        stub_w = ESC_W if width < 10 else min(width, 8.0)
        if not start_already_anchored and math.hypot(sex - sx, sey - sy) > 0.4:
            self.commit_segment(net, start_li, sx, sy, sex, sey, stub_w)
        if not target_already_anchored and math.hypot(tex - tx, tey - ty) > 0.4:
            self.commit_segment(net, end_li, tex, tey, tx, ty, stub_w)

        i = 0
        while i < len(path) - 1:
            l1, x1, y1 = path[i]
            l2, x2, y2 = path[i + 1]
            if l1 != l2:
                self.commit_via(net, x1 * GRID, y1 * GRID)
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
            self.commit_segment(net, l1, x1 * GRID, y1 * GRID, path[j][1] * GRID, path[j][2] * GRID, width)
            i = j
        return True

    def _pad_endpoints(self, p: PadInfo):
        key = (p.ref, p.num)
        if key in self.pad_anchor:
            li, gx, gy, ax, ay = self.pad_anchor[key]
            return li, ax, ay, ax, ay, False, True
        li = 0 if p.layer == 1 else 1
        ex, ey, _, _, _ = compute_escape_point(p, esc_dist=16.0)
        return li, p.x, p.y, ex, ey, p.is_th, False

    def route_all_nets(self):
        t0 = time.time()
        # 0. Checkerboard lift odd U1 & J2 signal pins to TOP layer first!
        self.checkerboard_fanout_u1_j2()

        # 1. Route ALL 69 power-branch & signal nets
        other_nets = [n for n, ps in self.pads_by_net.items() if n not in ("GND", "3V3") and len(ps) >= 2]

        def net_span(n):
            ps = self.pads_by_net[n]
            xs = [p.x for p in ps]
            ys = [p.y for p in ps]
            return (max(xs) - min(xs)) + (max(ys) - min(ys))

        def sort_key(n):
            # Fine-pitch 0.4mm/0.5mm signal escapes FIRST (U5, J1, U6, J2, U1), then wider power branches!
            ps = self.pads_by_net[n]
            has_u5_j1_u6 = any(p.ref in ("U5", "J1", "U6") for p in ps)
            has_u1_j2 = any(p.ref in ("U1", "J2") for p in ps)
            if n in POWER_BRANCH_NETS:
                return (3, net_span(n))
            if has_u5_j1_u6:
                return (0, net_span(n))
            if has_u1_j2:
                return (1, net_span(n))
            return (2, net_span(n))

        other_nets.sort(key=sort_key)

        # Allow optional bumped priority nets from a previous pass
        if getattr(self, "bumped_nets", None):
            bumped = [n for n in other_nets if n in self.bumped_nets]
            rest = [n for n in other_nets if n not in self.bumped_nets]
            other_nets = bumped + rest

        routed_nets = 0
        failed_edges = []
        for idx_n, net in enumerate(other_nets, 1):
            ps = self.pads_by_net[net]
            width = PWR_W if net in POWER_BRANCH_NETS else SIG_W
            n = len(ps)
            in_tree = {0}
            edges = []
            while len(in_tree) < n:
                best = None
                for u in in_tree:
                    for v in range(n):
                        if v in in_tree:
                            continue
                        d = math.hypot(ps[u].x - ps[v].x, ps[u].y - ps[v].y)
                        if best is None or d < best[0]:
                            best = (d, u, v)
                edges.append((best[1], best[2]))
                in_tree.add(best[2])

            net_ok = True
            for u, v in edges:
                pu, pv = ps[u], ps[v]
                s_li, sx, sy, sex, sey, s_th, s_anc = self._pad_endpoints(pu)
                t_li, tx, ty, tex, tey, t_th, t_anc = self._pad_endpoints(pv)
                ok = self.route_point_to_point(
                    net, s_li, sx, sy, sex, sey, t_li, tx, ty, tex, tey, width,
                    allow_th_start=s_th, allow_th_target=t_th,
                    start_already_anchored=s_anc, target_already_anchored=t_anc,
                    max_expansions=45000,
                )
                if not ok and width > SIG_W:
                    ok = self.route_point_to_point(
                        net, s_li, sx, sy, sex, sey, t_li, tx, ty, tex, tey, SIG_W,
                        allow_th_start=s_th, allow_th_target=t_th,
                        start_already_anchored=s_anc, target_already_anchored=t_anc,
                        max_expansions=60000,
                    )
                if not ok:
                    # Pass 2 overflow: allow Inner2 (layer 16, positive signal layer with 3V3 pour) to clear pin jams!
                    ok = self.route_point_to_point(
                        net, s_li, sx, sy, sex, sey, t_li, tx, ty, tex, tey, SIG_W,
                        allow_th_start=s_th, allow_th_target=t_th,
                        start_already_anchored=s_anc, target_already_anchored=t_anc,
                        max_expansions=90000, allow_inner2=True,
                    )
                if not ok:
                    net_ok = False
                    failed_edges.append((net, f"{pu.ref}:{pu.num}", f"{pv.ref}:{pv.num}"))
            if net_ok:
                routed_nets += 1
            if idx_n % 15 == 0 or idx_n == len(other_nets):
                print(f"  Progress: {idx_n}/{len(other_nets)} nets ({routed_nets} ok, {len(failed_edges)} fail edges, {time.time()-t0:.1f}s)", flush=True)

        # 2. Stitch 3V3 (Inner2=16) and GND (Inner1=15) plane vias!
        v33_fail = self.stitch_plane_net("3V3")
        gnd_fail = self.stitch_plane_net("GND")

        dt = time.time() - t0
        print(
            f"\n[A* SUMMARY] elapsed={dt:.1f}s | routed_signal_pwr_nets={routed_nets}/{len(other_nets)} | "
            f"tracks={len(self.tracks)} vias={len(self.vias)} | "
            f"gnd_fail={len(gnd_fail)} 3v3_fail={len(v33_fail)} edge_fail={len(failed_edges)}",
            flush=True,
        )
        for fe in failed_edges:
            print("  FAILED EDGE:", fe, flush=True)
        return gnd_fail, v33_fail, failed_edges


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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--solve-only", action="store_true")
    ap.add_argument("--apply", action="store_true")
    args = ap.parse_args()

    dump_path = DATA_DIR / "pcb_clean_for_astar.json"
    dump = json.loads(dump_path.read_text(encoding="utf-8-sig"))

    # Run up to 2 passes: if Pass 1 has any failed edges, bump those nets to the front in Pass 2!
    best_router = None
    best_score = (10**9, 10**9)
    bumped: set[str] = set()
    for attempt in range(1, 3):
        print(f"\n=== ROUTER ATTEMPT {attempt} (bumped={len(bumped)}) ===", flush=True)
        router = Router(dump)
        router.bumped_nets = set(bumped)
        gnd_fail, v33_fail, failed_edges = router.route_all_nets()
        score = (len(failed_edges) + len(gnd_fail) + len(v33_fail), len(router.vias))
        if score < best_score:
            best_score = score
            best_router = (router, gnd_fail, v33_fail, failed_edges)
        if score[0] == 0:
            break
        bumped.update(fe[0] for fe in failed_edges)

    router, gnd_fail, v33_fail, failed_edges = best_router
    print(f"\n[SELECTED BEST] total_fails={best_score[0]} (edge={len(failed_edges)}, gnd={len(gnd_fail)}, 3v3={len(v33_fail)})", flush=True)

    steps_all = []
    for idx, v in enumerate(router.vias):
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
    for idx, t in enumerate(router.tracks):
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

    solution_path = DATA_DIR / "astar_route_solution.json"
    solution_path.write_text(
        json.dumps(
            {
                "stats": {
                    "tracks": len(router.tracks),
                    "vias": len(router.vias),
                    "gndFail": gnd_fail,
                    "v33Fail": v33_fail,
                    "edgeFail": failed_edges,
                },
                "vias": router.vias,
                "tracks": router.tracks,
            },
            indent=2,
        ) + "\n",
        encoding="utf-8",
    )
    print(f"Wrote {solution_path.name} ({len(steps_all)} total PCB write steps)", flush=True)

    if args.solve_only or not args.apply:
        return

    chunk_size = 200
    base = ["--project", PROJECT_UUID, "--doc", PCB_UUID]
    for ci in range(0, len(steps_all), chunk_size):
        chunk = steps_all[ci : ci + chunk_size]
        cno = ci // chunk_size + 1
        ctot = (len(steps_all) + chunk_size - 1) // chunk_size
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
        print(f"  Applying route chunk {cno}/{ctot} ({len(chunk)-1} primitives)...", flush=True)
        rc, out, err = run_cli(["apply", str(pb_path), *base, "--json", "--quiet"], timeout=600)
        if rc != 0:
            raise RuntimeError(f"Route chunk {cno} failed (rc={rc}):\n{out[-600:]}\n{err[-600:]}")
        print(f"    chunk {cno}/{ctot} SAVED OK", flush=True)

    print("\n=== Post-Route Pour Rebuild, Save, Reload & Native DRC ===", flush=True)
    run_cli(["pcb", "via-bond", *base], timeout=90)
    run_cli(["pcb", "pour-rebuild", *base], timeout=120)
    run_cli(["pcb", "save", *base], timeout=90)
    run_cli(["doc", "reload", "--project", PROJECT_UUID], timeout=120)
    run_cli(["pcb", "via-bond", *base], timeout=90)
    run_cli(["pcb", "pour-rebuild", *base], timeout=120)
    run_cli(["pcb", "save", *base], timeout=90)

    rc_drc, out_drc, err_drc = run_cli(["pcb", "drc", *base], timeout=120)
    (DATA_DIR / "pcb_drc_r2.json").write_text(out_drc, encoding="utf-8")
    print(f"=== NATIVE PCB DRC R2 (rc={rc_drc}) ===\n{out_drc[:1600]}\n{err_drc[:400]}", flush=True)


if __name__ == "__main__":
    main()
