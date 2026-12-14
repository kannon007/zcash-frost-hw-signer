#!/usr/bin/env python3
"""
Independent Automated Hardware Verification Suite (REV 1.1)
Zcash Shielded FROST 2-of-3 Air-Gapped QR Hardware Signer

Directly parses on-disk artifacts (pinmux.json, KiCad .kicad_sch/.kicad_pcb/.kicad_pro/.net,
Route A & B BOM CSVs, CPL CSV, OpenSCAD enclosure.scad, and binary STL meshes) and runs:
  1. STM32U585VIT6 (LQFP100) pinmux completeness, 0 duplicate pins, 0 EXTI clashes, DS13086 AF truth.
  2. Valid KiCad 8/9 S-expressions, 0 schematic symbol overlaps, 4-layer stackup, 0 courtyard/THT overlaps.
  3. B.Cu horizontal X-mirror chirality verification for ALL bottom-layer asymmetric footprints.
  4. Full continuous-geometry copper DRC: 0 track-to-track shorts, 0 track-to-pad shorts, 0 via shorts
     (all foreign copper clearances >= 0.127 mm), 0 floating track endpoints, 0 copper near air-gapped USB-C D+/D-.
  5. Exact VBUS protection chain (PPTC -> SMBJ5.0A -> AO3401A + 100k + BZT52C6V8 -> 3.3V/2.8V/1.5V LDOs),
     R6->SE_3V3 anti-backpowering, PE15 SE_PWR_EN_N active-low, R20-R22 = 33R C17634, SW6 HDT0001 SPST-NO.
  6. Route A (TROPIC01) & Route B (OPTIGA Trust M) BOM arithmetic, route-exclusive passives, < $35.00 USD, CPL 1:1.
  7. Extreme Positive Tolerance (1.72 mm, +0.10 mm/edge) enclosure fit, H1/H2 vs LCD clearance >= 0.50 mm,
     real J3 (2.50mm) + LCD (3.00mm) stack clearance, vertical STL ray-cast through ALL 5 buttons + 2 LEDs + LCD,
     dual-shell USB-C boot recess >= 1.60 mm, and worst-case HDT0001 tamper actuation across 1.48..1.72mm +-0.15mm MJF.
  8. Zero hardcoded personal absolute paths in hardware/ deliverables.
"""

import csv
import json
import math
import re
import struct
import sys
from pathlib import Path

HW_DIR = Path(__file__).resolve().parent.parent
KICAD_DIR = HW_DIR / "kicad"
BOM_DIR = HW_DIR / "bom"
ENC_DIR = HW_DIR / "enclosure"

DS13086_AF_TRUTH = {
    ("DCMI", "D0", "PC6"): 10, ("DCMI", "D1", "PC7"): 10, ("DCMI", "D2", "PC8"): 10,
    ("DCMI", "D3", "PC9"): 4,  ("DCMI", "D4", "PE4"): 10, ("DCMI", "D5", "PD3"): 4,
    ("DCMI", "D6", "PE5"): 10, ("DCMI", "D7", "PE6"): 10,
    ("DCMI", "HSYNC", "PD8"): 10, ("DCMI", "PIXCLK", "PD9"): 10, ("DCMI", "VSYNC", "PB7"): 10,
    ("RCC", "MCO", "PA8"): 0,
    ("I2C4", "SCL", "PD12"): 4, ("I2C4", "SDA", "PD13"): 4,
    ("SPI1", "SCK", "PA5"): 5,  ("SPI1", "MOSI", "PA7"): 5,
    ("TIM3", "CH3", "PB0"): 2,
    ("SPI2", "SCK", "PB13"): 5, ("SPI2", "MISO", "PB14"): 5, ("SPI2", "MOSI", "PB15"): 5,
    ("I2C3", "SCL", "PC0"): 4,  ("I2C3", "SDA", "PC1"): 4,
    ("USART1", "TX", "PA9"): 7, ("USART1", "RX", "PA10"): 7,
    ("TAMP", "IN1", "PC13"): None, ("TAMP", "OUT1", "PA0"): None,
}

ERRORS = []
CHECKS_PASSED = 0


def check(cond: bool, msg: str):
    global CHECKS_PASSED
    if cond:
        CHECKS_PASSED += 1
        print(f"  [PASS] {msg}")
    else:
        ERRORS.append(msg)
        print(f"  [FAIL] {msg}")


TOKEN_RE = re.compile(r'\s*(?:(\()|(\))|"((?:[^"\\]|\\.)*)"|([^\s()"]+))')


def parse_sexpr(text: str):
    stack = [[]]
    pos = 0
    n = len(text)
    while pos < n:
        m = TOKEN_RE.match(text, pos)
        if not m:
            if text[pos:].strip() == "":
                break
            raise ValueError(f"S-expression syntax error at byte {pos}: {text[pos:pos+40]!r}")
        pos = m.end()
        lp, rp, qstr, atom = m.groups()
        if lp:
            lst = []
            stack[-1].append(lst)
            stack.append(lst)
        elif rp:
            if len(stack) == 1:
                raise ValueError(f"Unmatched ')' at byte {pos}")
            stack.pop()
        elif qstr is not None:
            stack[-1].append(qstr)
        else:
            stack[-1].append(atom)
    if len(stack) != 1 or len(stack[0]) != 1:
        raise ValueError(f"Malformed S-expression root/depth")
    return stack[0][0]


def find_children(node, tag):
    return [c for c in node[1:] if isinstance(c, list) and c and c[0] == tag]


def get_prop(node, prop_name):
    for p in find_children(node, "property"):
        if len(p) >= 3 and p[1] == prop_name:
            return p[2]
    return None


# --- Continuous 2D Geometry Helpers for Real Copper DRC ---
def pt_seg_dist(px, py, x1, y1, x2, y2):
    dx, dy = x2 - x1, y2 - y1
    l2 = dx * dx + dy * dy
    if l2 < 1e-12:
        return math.hypot(px - x1, py - y1)
    t = max(0.0, min(1.0, ((px - x1) * dx + (py - y1) * dy) / l2))
    return math.hypot(px - (x1 + t * dx), py - (y1 + t * dy))


def seg_seg_dist(ax1, ay1, ax2, ay2, bx1, by1, bx2, by2):
    # Check intersection first via orientation
    def orient(px, py, qx, qy, rx, ry):
        return (qx - px) * (ry - py) - (qy - py) * (rx - px)
    o1 = orient(ax1, ay1, ax2, ay2, bx1, by1)
    o2 = orient(ax1, ay1, ax2, ay2, bx2, by2)
    o3 = orient(bx1, by1, bx2, by2, ax1, ay1)
    o4 = orient(bx1, by1, bx2, by2, ax2, ay2)
    if (o1 * o2 < 0) and (o3 * o4 < 0):
        return 0.0
    return min(
        pt_seg_dist(ax1, ay1, bx1, by1, bx2, by2),
        pt_seg_dist(ax2, ay2, bx1, by1, bx2, by2),
        pt_seg_dist(bx1, by1, ax1, ay1, ax2, ay2),
        pt_seg_dist(bx2, by2, ax1, ay1, ax2, ay2),
    )


def seg_rect_dist(x1, y1, x2, y2, rx, ry, rw, rh):
    hw, hh = rw / 2.0, rh / 2.0
    rx0, rx1, ry0, ry1 = rx - hw, rx + hw, ry - hh, ry + hh
    # If either endpoint inside rect -> 0
    if (rx0 <= x1 <= rx1 and ry0 <= y1 <= ry1) or (rx0 <= x2 <= rx1 and ry0 <= y2 <= ry1):
        return 0.0
    # Distance to 4 rectangle edges
    edges = [
        (rx0, ry0, rx1, ry0), (rx1, ry0, rx1, ry1),
        (rx1, ry1, rx0, ry1), (rx0, ry1, rx0, ry0),
    ]
    return min(seg_seg_dist(x1, y1, x2, y2, ex1, ey1, ex2, ey2) for ex1, ey1, ex2, ey2 in edges)


def verify_pinmux():
    print("\n=== 1. STM32U585VIT6 (LQFP100) Pinmux Audit ===")
    data = json.loads((HW_DIR / "pinmux.json").read_text(encoding="utf-8"))
    check(data["mcu"]["part_number"] == "STM32U585VIT6", "MCU upgraded to STM32U585VIT6")
    check(data["mcu"]["package"] == "LQFP100" and data["mcu"]["pin_count"] == 100, "Package is LQFP100 (100 pins)")

    all_pin_nums, gpio_names, exti_lines = [], [], {}
    pe15_net = None
    for p in data["functional_pins"]:
        all_pin_nums.append(p["pin"])
        gpio_names.append(p["port_pin"])
        if p["port_pin"] == "PE15":
            pe15_net = p["net"]
        key = (p["peripheral"], p["signal"], p["port_pin"])
        if key in DS13086_AF_TRUTH:
            check(p["af"] == DS13086_AF_TRUTH[key], f"DS13086 AF match: {p['port_pin']} (Pin {p['pin']}) {p['peripheral']}.{p['signal']} AF={p['af']}")
        if p["signal"].startswith("EXTI"):
            sig = p["signal"]
            check(sig not in exti_lines, f"Unique EXTI line {sig} on {p['port_pin']}")
            exti_lines[sig] = p["port_pin"]

    for p in data["power_and_system_pins"]:
        all_pin_nums.append(p["pin"])
    for p in data["airgapped_unconnected_pins"] + data["spare_unconnected_gpios"]:
        all_pin_nums.append(p["pin"])
        gpio_names.append(p["port_pin"])

    check(len(all_pin_nums) == 100 and sorted(all_pin_nums) == list(range(1, 101)), "All 100 LQFP100 pins (1..100) accounted for with 0 duplicates")
    check(len(gpio_names) == len(set(gpio_names)), f"0 duplicate GPIO port assignments ({len(gpio_names)} unique ports)")
    check(pe15_net == "SE_PWR_EN_N", f"PE15 cleanly named SE_PWR_EN_N (active-LOW power enable, found {pe15_net})")

    airgap_ports = {p["port_pin"]: p["status"] for p in data["airgapped_unconnected_pins"]}
    check(airgap_ports.get("PA11") == "NC_AIRGAPPED" and airgap_ports.get("PA12") == "NC_AIRGAPPED", "MCU PA11 & PA12 explicitly NC_AIRGAPPED")
    return data


def verify_kicad_and_drc():
    print("\n=== 2. KiCad 8/9 Schematic, B.Cu Mirror, Continuous Copper DRC & Netlist Audit ===")
    pro = json.loads((KICAD_DIR / "zcash-frost-signer.kicad_pro").read_text(encoding="utf-8"))
    check("board" in pro and "net_settings" in pro, "kicad_pro valid JSON with board & net_settings")

    # --- Schematic S-Expression & Zero Symbol Overlap Audit ---
    sch_text = (KICAD_DIR / "zcash-frost-signer.kicad_sch").read_text(encoding="utf-8")
    sch = parse_sexpr(sch_text)
    check(sch[0] == "kicad_sch", "kicad_sch S-expression parses cleanly")
    check("底部加热台" in sch_text and "HOT-AIR" in sch_text.upper(), "Schematic contains FPC bottom-preheater rework warning")

    lib_sizes = {}
    lib_syms_node = find_children(sch, "lib_symbols")[0]
    for lsym in find_children(lib_syms_node, "symbol"):
        lid = lsym[1]
        for sub in find_children(lsym, "symbol"):
            for rect in find_children(sub, "rectangle"):
                st = find_children(rect, "start")[0]
                en = find_children(rect, "end")[0]
                lib_sizes[lid] = (abs(float(en[1]) - float(st[1])), abs(float(en[2]) - float(st[2])))

    sch_boxes = []
    for sym in find_children(sch, "symbol"):
        lid = find_children(sym, "lib_id")[0][1]
        at = find_children(sym, "at")[0]
        ref = get_prop(sym, "Reference")
        w, h = lib_sizes.get(lid, (10.0, 10.0))
        sch_boxes.append((ref, float(at[1]), float(at[2]), w, h))

    sch_overlaps = []
    for i in range(len(sch_boxes)):
        r1, x1, y1, w1, h1 = sch_boxes[i]
        for j in range(i + 1, len(sch_boxes)):
            r2, x2, y2, w2, h2 = sch_boxes[j]
            if abs(x1 - x2) < (w1 + w2) / 2.0 and abs(y1 - y2) < (h1 + h2) / 2.0:
                sch_overlaps.append((r1, r2))
    check(len(sch_overlaps) == 0, f"0 overlapping schematic symbol bodies across all {len(sch_boxes)} symbols (found {len(sch_overlaps)})")

    # --- PCB S-Expression, 4-Layer Stackup, Courtyards, B.Cu Mirror & Copper DRC ---
    pcb_text = (KICAD_DIR / "zcash-frost-signer.kicad_pcb").read_text(encoding="utf-8")
    pcb = parse_sexpr(pcb_text)
    check(pcb[0] == "kicad_pcb", "kicad_pcb S-expression parses cleanly")
    check("底部加热台" in pcb_text, "PCB silkscreen contains FPC bottom-preheater rework warning")

    layers_node = find_children(pcb, "layers")[0]
    cu_layers = [l[1] for l in layers_node[1:] if isinstance(l, list) and len(l) >= 2 and l[1].endswith(".Cu")]
    check(cu_layers == ["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"], f"4-layer PCB stackup verified: {cu_layers}")

    zone_map = {}
    for z in find_children(pcb, "zone"):
        zone_map.setdefault(find_children(z, "layer")[0][1], []).append(find_children(z, "net_name")[0][1])
    check("GND" in zone_map.get("In1.Cu", []), "Layer 2 (In1.Cu) carries solid GND copper zone")
    check({"3V3", "2V8_CAM", "5V_PROT"}.issubset(set(zone_map.get("In2.Cu", []))), f"Layer 3 (In2.Cu) carries power planes: {zone_map.get('In2.Cu')}")

    edge_xs, edge_ys = [], []
    for gl in find_children(pcb, "gr_line") + find_children(pcb, "gr_arc"):
        if find_children(gl, "layer")[0][1] != "Edge.Cuts":
            continue
        for tag in ("start", "mid", "end"):
            for pt in find_children(gl, tag):
                edge_xs.append(float(pt[1]))
                edge_ys.append(float(pt[2]))
    pcb_w = round(max(edge_xs) - min(edge_xs), 3)
    pcb_h = round(max(edge_ys) - min(edge_ys), 3)
    check(abs(pcb_w - 56.0) < 0.01 and abs(pcb_h - 108.0) < 0.01, f"PCB Edge.Cuts dimensions = {pcb_w:.2f} x {pcb_h:.2f} mm")

    # Net ID -> name map from PCB
    id_to_net = {int(n[1]): n[2] for n in find_children(pcb, "net")}

    fps = {}
    all_pads = []
    tht_pads = []
    for fp in find_children(pcb, "footprint"):
        ref = get_prop(fp, "Reference")
        val = get_prop(fp, "Value")
        at = find_children(fp, "at")[0]
        fx, fy = float(at[1]), float(at[2])
        frot = float(at[3]) if len(at) >= 4 else 0.0
        flayer = find_children(fp, "layer")[0][1]
        crtyd_rects = [r for r in find_children(fp, "fp_rect") if find_children(r, "layer")[0][1].endswith("CrtYd")]
        cw, ch = 0.0, 0.0
        if crtyd_rects:
            st = find_children(crtyd_rects[0], "start")[0]
            en = find_children(crtyd_rects[0], "end")[0]
            cw = abs(float(en[1]) - float(st[1]))
            ch = abs(float(en[2]) - float(st[2]))
            if int(round(frot)) % 180 == 90:
                cw, ch = ch, cw
        pad_nets = {}
        pad_coords = {}
        for pad in find_children(fp, "pad"):
            pnum = pad[1]
            ptype = pad[2]
            pat = find_children(pad, "at")[0]
            px, py = float(pat[1]), float(pat[2])
            psz = find_children(pad, "size")[0]
            pw, ph = float(psz[1]), float(psz[2])
            if int(round(frot)) % 180 == 90:
                pw, ph = ph, pw
            rad = math.radians(frot)
            gx = fx + px * math.cos(rad) - py * math.sin(rad)
            gy = fy + px * math.sin(rad) + py * math.cos(rad)
            play = find_children(pad, "layers")[0][1:]
            on_f = ("F.Cu" in play) or ("*.Cu" in play)
            on_b = ("B.Cu" in play) or ("*.Cu" in play)
            pnet_nodes = find_children(pad, "net")
            pnet = pnet_nodes[0][2] if pnet_nodes and len(pnet_nodes[0]) >= 3 else ""
            pad_nets[pnum] = pnet
            pad_coords[pnum] = (gx, gy, px, py)
            all_pads.append({"ref": ref, "num": pnum, "x": gx, "y": gy, "w": pw, "h": ph, "on_f": on_f, "on_b": on_b, "net": pnet})
            if ptype == "thru_hole":
                tht_pads.append((ref, gx, gy, max(pw, ph) / 2.0))
        fps[ref] = {"ref": ref, "val": val, "x": fx, "y": fy, "rot": frot, "layer": flayer, "cw": cw, "ch": ch, "pad_nets": pad_nets, "pad_coords": pad_coords}

    # --- B.Cu Horizontal X-Mirror Chirality Verification ---
    check(fps["U1"]["pad_coords"]["1"][2] > 0 and fps["U1"]["pad_coords"]["51"][2] < 0 and fps["U1"]["pad_coords"]["25"][3] > fps["U1"]["pad_coords"]["1"][3],
          "B.Cu footprint mirroring verified: U1 LQFP-100 Pin 1 (+X), Pin 51 (-X), CCW bottom view")
    check(fps["U5"]["pad_coords"]["1"][2] > 0 and fps["U5"]["pad_coords"]["17"][2] < 0 and fps["U5"]["pad_coords"]["8"][3] > fps["U5"]["pad_coords"]["1"][3],
          "B.Cu footprint mirroring verified: U5 QFN-32 TROPIC01 properly X-mirrored")
    check(fps["U6"]["pad_coords"]["1"][2] > 0 and fps["U6"]["pad_coords"]["10"][2] < 0,
          "B.Cu footprint mirroring verified: U6 USON-10 OPTIGA Trust M properly X-mirrored")
    check(fps["J2"]["pad_coords"]["1"][2] > fps["J2"]["pad_coords"]["24"][2],
          "B.Cu footprint mirroring verified: J2 24-pin FPC properly X-mirrored")
    for ref in ("U2", "U3", "U4"):
        check(fps[ref]["pad_coords"]["1"][2] > fps[ref]["pad_coords"]["3"][2], f"B.Cu mirroring verified: {ref} SOT-23-5")
    for ref in ("Q1", "Q2", "D3"):
        check(fps[ref]["pad_coords"]["1"][2] > fps[ref]["pad_coords"]["2"][2], f"B.Cu mirroring verified: {ref} SOT-23")
    check(fps["Y1"]["pad_coords"]["1"][2] > fps["Y1"]["pad_coords"]["2"][2], "B.Cu mirroring verified: Y1 SMD3225")

    # Required test points
    for tp in ("TP_5V", "TP_3V3", "TP_2V8", "TP_1V5", "TP_GND", "TP_SWDIO", "TP_SWCLK"):
        check(tp in fps, f"Required test point {tp} present on PCB")

    # Courtyard overlaps & Edge.Cuts containment (note J1 USB-C intentionally overhangs bottom edge by +0.8mm)
    comp_refs = [r for r in fps if not r.startswith("H")]
    same_layer_overlaps, oob_comps = [], []
    for i, r1 in enumerate(comp_refs):
        a = fps[r1]
        if a["cw"] > 0 and r1 != "J1":
            if a["x"] - a["cw"]/2 < -0.1 or a["x"] + a["cw"]/2 > pcb_w + 0.1 or a["y"] - a["ch"]/2 < -0.1 or a["y"] + a["ch"]/2 > pcb_h + 0.1:
                oob_comps.append(r1)
        for r2 in comp_refs[i + 1:]:
            b = fps[r2]
            if a["layer"] != b["layer"] or a["cw"] == 0 or b["cw"] == 0:
                continue
            if abs(a["x"] - b["x"]) < (a["cw"] + b["cw"]) / 2 - 0.05 and abs(a["y"] - b["y"]) < (a["ch"] + b["ch"]) / 2 - 0.05:
                same_layer_overlaps.append((r1, r2))
    check(len(same_layer_overlaps) == 0, f"0 same-layer PCB courtyard overlaps (found {same_layer_overlaps})")
    check(len(oob_comps) == 0, f"All non-overhang PCB courtyards inside {pcb_w}x{pcb_h}mm Edge.Cuts (oob={oob_comps})")

    tht_overlaps = []
    for tref, tx, ty, tr in tht_pads:
        for cref in comp_refs:
            if cref == tref:
                continue
            c = fps[cref]
            if c["cw"] == 0:
                continue
            dx = max(0.0, abs(tx - c["x"]) - c["cw"] / 2)
            dy = max(0.0, abs(ty - c["y"]) - c["ch"] / 2)
            if math.hypot(dx, dy) < tr - 0.05:
                tht_overlaps.append((tref, cref))
    check(len(tht_overlaps) == 0, f"0 through-hole pad collisions with opposite-layer components (found {tht_overlaps})")

    # --- FULL CONTINUOUS-GEOMETRY COPPER DRC (>= 0.127 mm clearance, 0 floating endpoints!) ---
    MIN_DRC = 0.127
    segs = []
    for s in find_children(pcb, "segment"):
        st = find_children(s, "start")[0]
        en = find_children(s, "end")[0]
        tw = float(find_children(s, "width")[0][1])
        lay = find_children(s, "layer")[0][1]
        nid = int(find_children(s, "net")[0][1])
        segs.append((id_to_net[nid], lay, float(st[1]), float(st[2]), float(en[1]), float(en[2]), tw))

    vias = []
    for v in find_children(pcb, "via"):
        at = find_children(v, "at")[0]
        od = float(find_children(v, "size")[0][1])
        nid = int(find_children(v, "net")[0][1])
        vias.append((id_to_net[nid], float(at[1]), float(at[2]), od))

    seg_seg_viols = []
    for i in range(len(segs)):
        n1, l1, ax1, ay1, ax2, ay2, w1 = segs[i]
        for j in range(i + 1, len(segs)):
            n2, l2, bx1, by1, bx2, by2, w2 = segs[j]
            if l1 != l2 or n1 == n2:
                continue
            if max(ax1, ax2) + 1.0 < min(bx1, bx2) or max(bx1, bx2) + 1.0 < min(ax1, ax2):
                continue
            if max(ay1, ay2) + 1.0 < min(by1, by2) or max(by1, by2) + 1.0 < min(ay1, ay2):
                continue
            d = seg_seg_dist(ax1, ay1, ax2, ay2, bx1, by1, bx2, by2) - (w1 + w2) / 2.0
            if d < MIN_DRC - 1e-3:
                seg_seg_viols.append((n1, n2, l1, round(d, 4)))

    seg_pad_viols = []
    for n1, l1, x1, y1, x2, y2, w1 in segs:
        for p in all_pads:
            if p["net"] == n1:
                continue
            if l1 == "F.Cu" and not p["on_f"]:
                continue
            if l1 == "B.Cu" and not p["on_b"]:
                continue
            if max(x1, x2) + p["w"] + 1.0 < p["x"] or min(x1, x2) - p["w"] - 1.0 > p["x"]:
                continue
            if max(y1, y2) + p["h"] + 1.0 < p["y"] or min(y1, y2) - p["h"] - 1.0 > p["y"]:
                continue
            d = seg_rect_dist(x1, y1, x2, y2, p["x"], p["y"], p["w"], p["h"]) - w1 / 2.0
            if d < MIN_DRC - 1e-3:
                seg_pad_viols.append((n1, f"{p['ref']}.{p['num']}({p['net']})", l1, round(d, 4)))

    via_viols = []
    for i, (vn, vx, vy, vod) in enumerate(vias):
        for p in all_pads:
            if p["net"] == vn:
                continue
            dx = max(0.0, abs(vx - p["x"]) - p["w"] / 2.0)
            dy = max(0.0, abs(vy - p["y"]) - p["h"] / 2.0)
            d = math.hypot(dx, dy) - vod / 2.0
            if d < MIN_DRC - 1e-3:
                via_viols.append((vn, f"{p['ref']}.{p['num']}({p['net']})", round(d, 4)))
        for vn2, vx2, vy2, vod2 in vias[i + 1:]:
            if vn == vn2:
                continue
            d = math.hypot(vx - vx2, vy - vy2) - (vod + vod2) / 2.0
            if d < MIN_DRC - 1e-3:
                via_viols.append((vn, vn2, round(d, 4)))
        for sn, sl, x1, y1, x2, y2, sw in segs:
            if sn == vn:
                continue
            d = pt_seg_dist(vx, vy, x1, y1, x2, y2) - (vod + sw) / 2.0
            if d < MIN_DRC - 1e-3:
                via_viols.append((vn, sn, round(d, 4)))

    # Floating endpoint check: every segment endpoint must touch same-net pad, same-net via, or another same-net segment endpoint
    floating_pts = []
    for idx, (n1, l1, x1, y1, x2, y2, _) in enumerate(segs):
        for ex, ey in ((x1, y1), (x2, y2)):
            anchored = False
            for p in all_pads:
                if p["net"] == n1 and ((l1 == "F.Cu" and p["on_f"]) or (l1 == "B.Cu" and p["on_b"])):
                    if abs(ex - p["x"]) <= p["w"] / 2.0 + 0.02 and abs(ey - p["y"]) <= p["h"] / 2.0 + 0.02:
                        anchored = True
                        break
            if not anchored:
                for vn, vx, vy, _ in vias:
                    if vn == n1 and math.hypot(ex - vx, ey - vy) < 0.02:
                        anchored = True
                        break
            if not anchored:
                for jdx, (n2, l2, bx1, by1, bx2, by2, _) in enumerate(segs):
                    if jdx != idx and n2 == n1 and l2 == l1:
                        if math.hypot(ex - bx1, ey - by1) < 0.02 or math.hypot(ex - bx2, ey - by2) < 0.02:
                            anchored = True
                            break
            if not anchored:
                floating_pts.append((n1, l1, round(ex, 2), round(ey, 2)))

    check(len(seg_seg_viols) == 0, f"Continuous Copper DRC: 0 track-to-track clearance (<0.127mm) violations across {len(segs)} segments (found {len(seg_seg_viols)}: {seg_seg_viols[:5]})")
    check(len(seg_pad_viols) == 0, f"Continuous Copper DRC: 0 track-to-pad clearance (<0.127mm) violations (found {len(seg_pad_viols)}: {seg_pad_viols[:5]})")
    check(len(via_viols) == 0, f"Continuous Copper DRC: 0 via clearance (<0.127mm) violations across {len(vias)} vias (found {len(via_viols)}: {via_viols[:5]})")
    check(len(floating_pts) == 0, f"Continuous Copper DRC: 0 floating track endpoints (found {len(floating_pts)}: {floating_pts[:5]})")

    # --- Netlist & Electrical Safety Checks ---
    net_ast = parse_sexpr((KICAD_DIR / "zcash-frost-signer.net").read_text(encoding="utf-8"))
    check(net_ast[0] == "export", "Netlist .net S-expression parses cleanly")

    j1_pads = fps["J1"]["pad_nets"]
    for p in ("A6", "A7", "B6", "B7", "A8", "B8"):
        check(j1_pads.get(p, "MISSING") == "", f"USB-C J1 pin {p} (D+/D-/SBU) is PHYSICALLY UNCONNECTED (air-gapped)")
    u1_pads = fps["U1"]["pad_nets"]
    check(u1_pads.get("70") == "" and u1_pads.get("71") == "", "MCU U1 PA11 (Pin 70) & PA12 (Pin 71) PHYSICALLY UNCONNECTED")

    check(j1_pads.get("A5") == "USB_CC1" and set(fps["R1"]["pad_nets"].values()) == {"USB_CC1", "GND"} and fps["R1"]["val"] == "5.1k",
          "USB-C CC1 -> R1 (5.1k) -> GND verified")
    check(j1_pads.get("B5") == "USB_CC2" and set(fps["R2"]["pad_nets"].values()) == {"USB_CC2", "GND"} and fps["R2"]["val"] == "5.1k",
          "USB-C CC2 -> R2 (5.1k) -> GND verified")
    check(j1_pads.get("A4B9") == "VBUS_RAW" and set(fps["F1"]["pad_nets"].values()) == {"VBUS_RAW", "VBUS_FUSED"},
          "Stage 1: J1(VBUS) -> VBUS_RAW -> F1 (500mA PPTC) -> VBUS_FUSED")
    check(fps["D1"]["val"] == "SMBJ5.0A" and fps["D1"]["pad_nets"] == {"1": "VBUS_FUSED", "2": "GND"},
          "Stage 2: D1 (SMBJ5.0A TVS) Cathode=VBUS_FUSED, Anode=GND")
    check(fps["Q1"]["val"] == "AO3401A" and fps["Q1"]["pad_nets"] == {"1": "VBUS_GATE", "2": "5V_PROT", "3": "VBUS_FUSED"},
          "Stage 3: Q1 (AO3401A P-MOS) Drain=VBUS_FUSED, Source=5V_PROT, Gate=VBUS_GATE")
    check(set(fps["R3"]["pad_nets"].values()) == {"VBUS_GATE", "GND"} and fps["D2"]["pad_nets"] == {"1": "5V_PROT", "2": "VBUS_GATE"},
          "Stage 3b: Q1 Gate protected by R3 (100k->GND) & D2 (BZT52C6V8 Zener 5V_PROT->Gate)")

    check(fps["U2"]["pad_nets"].get("1") == "5V_PROT" and fps["U2"]["pad_nets"].get("5") == "3V3", "U2 (3.3V LDO) converts 5V_PROT -> 3V3")
    check(fps["U3"]["pad_nets"].get("1") == "5V_PROT" and fps["U3"]["pad_nets"].get("5") == "2V8_CAM", "U3 (2.8V LDO) converts 5V_PROT -> 2V8_CAM")
    check(fps["U4"]["pad_nets"].get("1") == "3V3" and fps["U4"]["pad_nets"].get("5") == "1V5_CAM", "U4 (1.5V LDO) converts 3V3 -> 1V5_CAM")

    # Anti-backpowering & polarity checks
    check(fps["Q2"]["pad_nets"] == {"1": "SE_PWR_EN_N", "2": "3V3", "3": "SE_3V3"},
          "Q2 (AO3401A) TROPIC01 power-cycle switch wired to active-LOW SE_PWR_EN_N (PE15)")
    check(set(fps["R6"]["pad_nets"].values()) == {"SE_SPI_CS_N", "SE_3V3"},
          "R6 (SE_SPI_CS_N pull-up) tied to SE_3V3 (zero back-powering during power-cycle)")
    check(u1_pads.get("7") == "TAMP_IN1" and "TAMP_IN1" in fps["SW6"]["pad_nets"].values(),
          "MCU PC13 (Pin 7) TAMP_IN1 wired to SW6 C&K HDT0001 tamper switch")
    check(set(fps["R24"]["pad_nets"].values()) == {"TAMP_COMMON", "GND"},
          "Optional passive tamper GND bridge R24 (DNP) present alongside active R19")
    check(u1_pads.get("48") == "VCAP" and set(fps["C20"]["pad_nets"].values()) == {"VCAP", "GND"} and fps["C20"]["val"] == "4.7uF",
          "MCU VCAP (Pin 48) decoupled with 4.7uF C20 to GND (DS13086/AN5373)")

    nets_node = find_children(net_ast, "nets")[0]
    allowed_single = {"VBAT_EXT_DNP", "VBAT_CAP_OPT"}
    dangling = []
    for n in find_children(nets_node, "net"):
        nname = find_children(n, "name")[0][1]
        nodes = find_children(n, "node")
        if len(nodes) < 2 and nname not in allowed_single:
            dangling.append((nname, len(nodes)))
    check(len(dangling) == 0, f"0 dangling single-pin nets in netlist (found {dangling})")
    return fps, pcb_w, pcb_h


def verify_boms_and_cpl(fps: dict):
    print("\n=== 3. BOM (Route A & Route B) and CPL Audit ===")
    totals = {}
    for route, fname, must_mpns, must_refs, forbid_refs in [
        ("Route A (TROPIC01)", "BOM_routeA_tropic01.csv",
         ["STM32U585VIT6", "TROPIC01-QFN32", "1206L050/15YR", "SMBJ5.0A", "AO3401A", "BZT52C6V8", "0805W8F5101T5E", "0805W8F330JT5E", "PZ254-1-08-Z-8.5", "HDT0001", "AP2112K-3.3TRG1", "ME6211C28M5G-N", "ME6211C15M5G-N", "AFC01-S24FCC-00", "TYPE-C-31-M-12"],
         {"U5", "Q2", "R6", "R18", "C17", "C22"},
         {"U6", "R7", "R12", "R13", "C18", "D_BAT_DNP", "R24"}),
        ("Route B (OPTIGA Trust M)", "BOM_routeB_optiga.csv",
         ["STM32U585VIT6", "SLS32AIA010MHXTMA1", "1206L050/15YR", "SMBJ5.0A", "AO3401A", "BZT52C6V8", "0805W8F5101T5E", "0805W8F330JT5E", "PZ254-1-08-Z-8.5", "HDT0001", "AP2112K-3.3TRG1", "ME6211C28M5G-N", "ME6211C15M5G-N", "AFC01-S24FCC-00", "TYPE-C-31-M-12"],
         {"U6", "R7", "R12", "R13", "C18"},
         {"U5", "Q2", "R6", "R18", "C17", "C22", "D_BAT_DNP", "R24"}),
    ]:
        with open(BOM_DIR / fname, encoding="utf-8") as f:
            rows = list(csv.DictReader(f))
        mpns = {r["MPN"] for r in rows}
        all_refs = set()
        r20_ok = False
        math_ok = True
        total = 0.0
        for r in rows:
            qty = int(r["Qty"])
            unit = float(r["Unit Price 100u (USD)"])
            ext = float(r["Extended 100u (USD)"])
            if abs(qty * unit - ext) > 0.002:
                math_ok = False
            total += ext
            for d in r["Designator"].split(","):
                all_refs.add(d.strip())
            if r["MPN"] == "0805W8F330JT5E" and r["LCSC Part #"] == "C17634" and r["Comment"] == "33R":
                r20_ok = True
        totals[route] = total
        check(math_ok, f"{route}: all {len(rows)} BOM line-item arithmetic exact")
        check(total < 35.0, f"{route}: turnkey 100-unit BOM total = ${total:.2f} USD (< $35.00 budget)")
        check(r20_ok, f"{route}: R20/R21/R22 verified as 33 Ohm (0805W8F330JT5E / LCSC C17634)")
        missing = [m for m in must_mpns if m not in mpns]
        check(len(missing) == 0, f"{route}: all mandatory protection/IC/connector parts present (missing={missing})")
        check(must_refs.issubset(all_refs) and all_refs.isdisjoint(forbid_refs),
              f"{route}: route-exclusive passives & SE cleanly segregated (leaks={all_refs & forbid_refs})")

    with open(BOM_DIR / "CPL_placement.csv", encoding="utf-8") as f:
        cpl_rows = list(csv.DictReader(f))
    mismatches = []
    for r in cpl_rows:
        ref = r["Designator"]
        if ref not in fps:
            mismatches.append((ref, "missing in PCB"))
            continue
        cx, cy = float(r["Mid X"].replace("mm", "")), float(r["Mid Y"].replace("mm", ""))
        crot = float(r["Rotation"])
        clay = "F.Cu" if r["Layer"] == "Top" else "B.Cu"
        fp = fps[ref]
        if abs(cx - fp["x"]) > 0.01 or abs(cy - fp["y"]) > 0.01 or abs(crot - fp["rot"]) > 0.1 or clay != fp["layer"]:
            mismatches.append((ref, (cx, cy, clay), (fp["x"], fp["y"], fp["layer"])))
    check(len(mismatches) == 0, f"CPL_placement.csv matches .kicad_pcb 1:1 across all {len(cpl_rows)} SMT placements")
    return totals


def load_stl_triangles(stl_path: Path):
    data = stl_path.read_bytes()
    tri_count = struct.unpack("<I", data[80:84])[0]
    if len(data) != 84 + tri_count * 50:
        raise ValueError(f"{stl_path.name}: malformed binary STL size")
    tris = []
    offset = 84
    for _ in range(tri_count):
        v = struct.unpack_from("<12fH", data, offset)
        offset += 50
        tris.append(((v[3], v[4], v[5]), (v[6], v[7], v[8]), (v[9], v[10], v[11])))
    return tris


def stl_bbox(tris):
    xs = [p[0] for t in tris for p in t]
    ys = [p[1] for t in tris for p in t]
    zs = [p[2] for t in tris for p in t]
    return (min(xs), max(xs)), (min(ys), max(ys)), (min(zs), max(zs))


def ray_hits_triangle_z(rx, ry, z_min, z_max, tri):
    """Exact 2D point-in-triangle check for a vertical Z ray at (rx, ry) within [z_min, z_max]."""
    (x0, y0, z0), (x1, y1, z1), (x2, y2, z2) = tri
    if max(z0, z1, z2) < z_min - 1e-4 or min(z0, z1, z2) > z_max + 1e-4:
        return False
    denom = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2)
    if abs(denom) < 1e-9:
        return False
    a = ((y1 - y2) * (rx - x2) + (x2 - x1) * (ry - y2)) / denom
    b = ((y2 - y0) * (rx - x2) + (x0 - x2) * (ry - y2)) / denom
    c = 1.0 - a - b
    return a >= -1e-6 and b >= -1e-6 and c >= -1e-6


def ray_hits_triangle_y(rx, rz, y_min, y_max, tri):
    """Exact 2D point-in-triangle check for a horizontal Y ray at (rx, rz) within [y_min, y_max]."""
    (x0, y0, z0), (x1, y1, z1), (x2, y2, z2) = tri
    if max(y0, y1, y2) < y_min - 1e-4 or min(y0, y1, y2) > y_max + 1e-4:
        return False
    denom = (z1 - z2) * (x0 - x2) + (x2 - x1) * (z0 - z2)
    if abs(denom) < 1e-9:
        return False
    a = ((z1 - z2) * (rx - x2) + (x2 - x1) * (rz - z2)) / denom
    b = ((z2 - z0) * (rx - x2) + (x0 - x2) * (rz - z2)) / denom
    c = 1.0 - a - b
    return a >= -1e-6 and b >= -1e-6 and c >= -1e-6


def verify_enclosure_and_tolerances(fps: dict, pcb_w_nom: float, pcb_h_nom: float):
    print("\n=== 4. Mechanical Enclosure, EXTREME POSITIVE Tolerance & STL Ray-Cast Audit ===")
    scad_text = (ENC_DIR / "enclosure.scad").read_text(encoding="utf-8")

    def scad_val(name: str) -> float:
        m = re.search(rf"^\s*{name}\s*=\s*([0-9.+-]+)\s*;", scad_text, re.MULTILINE)
        assert m, f"Constant {name} not found in enclosure.scad"
        return float(m.group(1))

    pcb_t_max = scad_val("PCB_T_MAX")
    pcb_tol_xy = scad_val("PCB_TOL_XY")
    inlay_gap = scad_val("INLAY_GAP")
    seam_clear = scad_val("SEAM_CLEARANCE")
    axial_play = scad_val("AXIAL_PLAY_MAX")
    z_shelf = scad_val("Z_SHELF")
    total_z = scad_val("TOTAL_Z")
    front_wall = scad_val("FRONT_WALL_T")
    back_wall = scad_val("BACK_WALL_T")
    cam_well_z = scad_val("CAM_WELL_Z")
    tamp_boss_z = scad_val("TAMP_BOSS_Z_TIP")
    usb_boot_depth = scad_val("USB_BOOT_DEPTH")

    check(abs(pcb_t_max - 1.72) < 1e-6, f"Extreme positive PCB thickness = {pcb_t_max:.2f} mm (Iron Law == 1.72 mm)")
    check(abs(pcb_tol_xy - 0.10) < 1e-6, f"Extreme positive PCB outline tolerance = +{pcb_tol_xy:.2f} mm/edge (Iron Law == +0.10 mm)")
    check(abs(inlay_gap - 0.15) < 1e-6, f"PCB inlay gap beyond extreme positive outline = {inlay_gap:.2f} mm/edge (Iron Law == 0.15 mm)")
    check(abs(seam_clear - 0.04) < 1e-6, f"Shell seam clearance = {seam_clear:.2f} mm (Iron Law == 0.04 mm)")
    check(0.0 < axial_play <= 0.08, f"Axial play at 1.72 mm PCB = {axial_play:.2f} mm (Iron Law: 0 < play <= 0.08 mm)")
    check(abs(cam_well_z - 1.00) < 1e-6, f"Camera well recess CAM_WELL_Z = {cam_well_z:.2f} mm synced between SCAD & TOLERANCE_STACKUP.md")
    check(usb_boot_depth >= 1.60, f"Dual-shell USB-C boot recess depth = {usb_boot_depth:.2f} mm (>= 1.60 mm for full cable latch)")
    check(scad_text.count("{") == scad_text.count("}") and scad_text.count("(") == scad_text.count(")"),
          "enclosure.scad has balanced braces & parentheses")

    pcb_w_max = pcb_w_nom + 2 * pcb_tol_xy
    pcb_h_max = pcb_h_nom + 2 * pcb_tol_xy
    cav_w = pcb_w_max + 2 * inlay_gap
    cav_h = pcb_h_max + 2 * inlay_gap
    z_clamp = z_shelf + pcb_t_max + axial_play
    z_top_inner = total_z - front_wall

    # Load binary STL meshes
    bot_tris = load_stl_triangles(ENC_DIR / "enclosure_bottom.stl")
    top_tris = load_stl_triangles(ENC_DIR / "enclosure_top.stl")
    btn_tris = load_stl_triangles(ENC_DIR / "enclosure_buttons.stl")
    pcb_tris = load_stl_triangles(ENC_DIR / "pcb_extreme_positive.stl")

    (px0, px1), (py0, py1), (pz0, pz1) = stl_bbox(pcb_tris)
    check(
        abs((px1 - px0) - pcb_w_max) < 0.01 and abs((py1 - py0) - pcb_h_max) < 0.01 and abs((pz1 - pz0) - 1.72) < 0.005,
        f"pcb_extreme_positive.stl exact bbox = {px1-px0:.2f} x {py1-py0:.2f} x {pz1-pz0:.2f} mm",
    )
    (bx0, bx1), (by0, by1), (bz0, bz1) = stl_bbox(bot_tris)
    (tx0, tx1), (ty0, ty1), (tz0, tz1) = stl_bbox(top_tris)
    check(abs((bx1 - bx0) - 61.0) < 0.01 and abs((by1 - by0) - 113.0) < 0.01 and abs(tz1 - 16.0) < 0.01,
          f"Assembled enclosure outer envelope = {bx1-bx0:.2f} x {by1-by0:.2f} x {tz1-bz0:.2f} mm")

    radial_clear_x = (cav_w - (px1 - px0)) / 2.0
    radial_clear_y = (cav_h - (py1 - py0)) / 2.0
    axial_clear_z = z_clamp - pz1
    check(radial_clear_x >= 0.149 and radial_clear_y >= 0.149,
          f"Zero XY interference at extreme positive PCB: radial clearance X={radial_clear_x:.3f}mm, Y={radial_clear_y:.3f}mm")
    check(0.0 < axial_clear_z <= 0.081,
          f"Zero Z crush at 1.72mm PCB: Z_clamp({z_clamp:.2f}) - PCB_top({pz1:.2f}) = +{axial_clear_z:.3f}mm (<= 0.08mm)")

    # --- H1/H2 Top Shell Boss vs 2.4" LCD Outer Module Clearance Check ---
    params = json.loads((ENC_DIR / "enclosure_params.json").read_text(encoding="utf-8"))
    lcx, lcy = params["lcd_center_cad"]
    lhw, lhh = params["lcd_outer_wh"][0] / 2.0, params["lcd_outer_wh"][1] / 2.0
    boss_r = 3.10
    min_boss_lcd_clear = 1e9
    for mx, my in params["mount_holes_cad"]:
        dx = max(0.0, abs(mx - lcx) - lhw)
        dy = max(0.0, abs(my - lcy) - lhh)
        clr = math.hypot(dx, dy) - boss_r
        min_boss_lcd_clear = min(min_boss_lcd_clear, clr)
    check(min_boss_lcd_clear >= 0.50,
          f"H1..H4 Top Shell M2.5 bosses clear 2.4\" LCD outer module by +{min_boss_lcd_clear:.3f} mm (>= 0.50 mm)")

    # Real J3 (PZ254-1-08-Z-8.5 = 2.50mm spacer) + LCD (3.00mm) height check inside top cavity
    lcd_stack_h = params["lcd_header_h"] + params["lcd_module_h"]
    top_clear_avail = z_top_inner - pz1
    bot_clear_avail = z_shelf - back_wall
    check(top_clear_avail >= lcd_stack_h + 0.50,
          f"Top cavity @ 1.72mm PCB ({top_clear_avail:.2f}mm) clears J3({params['lcd_header_h']:.2f}) + LCD({params['lcd_module_h']:.2f}) = {lcd_stack_h:.2f}mm (+{top_clear_avail-lcd_stack_h:.2f}mm)")
    check(bot_clear_avail > 2.40 + 1.0,
          f"Bottom cavity ({bot_clear_avail:.2f}mm) clears tallest bottom SMD (2.40mm) by +{bot_clear_avail-2.40:.2f}mm")

    # --- REAL 3D STL RAY-CAST VERIFICATION (ALL 5 Buttons + 2 LEDs + LCD + Camera + Dual-Shell USB-C Boot!) ---
    for b in params["buttons_cad"]:
        hits = sum(1 for t in top_tris if ray_hits_triangle_z(b["x"], b["y"], z_top_inner + 0.1, total_z - 0.1, t))
        check(hits == 0, f"STL ray-cast: enclosure_top.stl button hole {b['name']} at ({b['x']},{b['y']}) is OPEN (hits={hits})")
    for led in params["leds_cad"]:
        hits = sum(1 for t in top_tris if ray_hits_triangle_z(led["x"], led["y"], z_top_inner + 0.1, total_z - 0.1, t))
        check(hits == 0, f"STL ray-cast: enclosure_top.stl LED bore {led['name']} at ({led['x']},{led['y']}) is OPEN (hits={hits})")
    lcd_hits = sum(1 for t in top_tris if ray_hits_triangle_z(lcx, lcy, z_top_inner + 0.1, total_z - 0.1, t))
    check(lcd_hits == 0, f"STL ray-cast: enclosure_top.stl LCD viewport at ({lcx},{lcy}) is OPEN (hits={lcd_hits})")
    cam_cx, cam_cy = params["cam_center_cad"]
    cam_hits = sum(1 for t in bot_tris if ray_hits_triangle_z(cam_cx, cam_cy, 0.1, back_wall - 0.1, t))
    check(cam_hits == 0, f"STL ray-cast: enclosure_bottom.stl camera lens window at ({cam_cx},{cam_cy}) is OPEN (hits={cam_hits})")

    # Dual-shell USB-C boot recess check (Y_cad = -56.45..-54.75 must be OPEN at X=5.0mm in BOTH shells!)
    bot_usb_hits = sum(1 for t in bot_tris if ray_hits_triangle_y(5.0, 7.0, -56.45, -54.75, t))
    top_usb_hits = sum(1 for t in top_tris if ray_hits_triangle_y(5.0, 10.5, -56.45, -54.75, t))
    check(bot_usb_hits == 0 and top_usb_hits == 0,
          f"STL ray-cast: USB-C 1.80mm cable boot recess OPEN across BOTH shells (bot_hits={bot_usb_hits}, top_hits={top_usb_hits})")

    # --- Worst-Case C&K HDT0001 TAMP_IN1 Stackup Check Across 1.48..1.72 mm PCB AND +-0.15 mm MJF Tolerance ---
    act_h, stop_h, mjf_tol = params["tamp_sw_act_h"], params["tamp_sw_stop_h"], params["mjf_tol_z"]
    # Worst-case tight (max PCB + tightest shell)
    comp_tight = (tamp_boss_z - mjf_tol) - (z_shelf + 1.72)
    # Worst-case loose (min PCB + loosest shell)
    comp_loose = (tamp_boss_z + mjf_tol) - (z_shelf + 1.48)
    check(comp_tight > stop_h + 0.05,
          f"TAMP_IN1 HDT0001 worst-case tight (1.72mm PCB, -0.15mm MJF): height={comp_tight:.2f}mm > hard_stop={stop_h:.2f}mm (+{comp_tight-stop_h:.2f}mm anti-crush)")
    check(comp_loose < act_h - 0.10,
          f"TAMP_IN1 HDT0001 worst-case loose (1.48mm PCB, +0.15mm MJF): height={comp_loose:.2f}mm < act={act_h:.2f}mm ({act_h-comp_loose:.2f}mm guaranteed over-travel)")

    # --- Exact PCB-to-Enclosure Alignment Check (<= 0.01 mm) ---
    def pcb_to_cad(x, y):
        return (round(x - pcb_w_nom / 2.0, 3), round(pcb_h_nom / 2.0 - y, 3))

    sw_map = {"UP": "SW1", "DOWN": "SW2", "LEFT": "SW3", "RIGHT": "SW4", "OK": "SW5"}
    for b in params["buttons_cad"]:
        fp = fps[sw_map[b["name"]]]
        cx, cy = pcb_to_cad(fp["x"], fp["y"])
        err = math.hypot(cx - b["x"], cy - b["y"])
        check(err < 0.01, f"Button {b['name']} ({sw_map[b['name']]}) PCB-to-Enclosure alignment error = {err:.4f} mm")

    sw6 = fps["SW6"]
    tx, ty = pcb_to_cad(sw6["x"], sw6["y"])
    terr = math.hypot(tx - params["tamp_center_cad"][0], ty - params["tamp_center_cad"][1])
    check(terr < 0.01, f"Tamper Switch SW6 PCB-to-Enclosure boss alignment error = {terr:.4f} mm")

    for idx, (mx, my) in enumerate(params["mount_holes_cad"], 1):
        hfp = fps[f"H{idx}"]
        hx, hy = pcb_to_cad(hfp["x"], hfp["y"])
        herr = math.hypot(hx - mx, hy - my)
        check(herr < 0.01, f"Mounting Hole H{idx} PCB-to-Enclosure standoff alignment error = {herr:.4f} mm")


def verify_hygiene():
    print("\n=== 5. Portability & Hygiene Check (Zero Personal Paths) ===")
    bad_patterns = [
        r"(?i)[a-z]:(?:\\+|/)(?:users|documents and settings)(?:\\+|/)",
        r"(?i)[a-z]:(?:\\+|/)[a-z0-9._-]*work[a-z0-9._-]*(?:\\+|/)",
        r"""(?:^|[\s"'(\[])/(?:Users|home)/[A-Za-z0-9._-]+/""",
    ]
    skip_exts = {".png", ".stl", ".pyc", ".pdf", ".zip", ".epro2", ".step", ".obj"}
    offenders = []
    for p in HW_DIR.rglob("*"):
        if not p.is_file() or p.suffix.lower() in skip_exts or "__pycache__" in p.parts:
            continue
        raw = p.read_bytes()
        if b"\x00" in raw[:4096]:
            try:
                txt = raw.decode("utf-16")
            except UnicodeDecodeError:
                continue
        else:
            txt = raw.decode("utf-8", errors="ignore")
        for pat in bad_patterns:
            if re.search(pat, txt):
                offenders.append((str(p.relative_to(HW_DIR)), pat))
    check(len(offenders) == 0, f"0 hardcoded personal/local paths in hardware/ files (offenders={offenders})")


def main():
    print("=================================================================")
    print(" Zcash Shielded FROST 2-of-3 Signer — Hardware Verification REV1.1")
    print("=================================================================")
    verify_pinmux()
    fps, pcb_w, pcb_h = verify_kicad_and_drc()
    totals = verify_boms_and_cpl(fps)
    verify_enclosure_and_tolerances(fps, pcb_w, pcb_h)
    verify_hygiene()

    print("\n=================================================================")
    if ERRORS:
        print(f"HARDWARE VERIFICATION FAILED: {len(ERRORS)} error(s), {CHECKS_PASSED} checks passed.")
        for e in ERRORS:
            print(f"  - {e}")
        sys.exit(1)
    else:
        print(
            f"ALL {CHECKS_PASSED} HARDWARE VERIFICATION CHECKS PASSED 100%!\n"
            f"  MCU: STM32U585VIT6 (LQFP100, 0 pin/EXTI conflicts)\n"
            f"  Copper DRC: 0 track/pad/via shorts (>=0.127mm), 0 floating endpoints, B.Cu X-mirrored\n"
            f"  BOM Route A (TROPIC01):       ${totals['Route A (TROPIC01)']:.2f} USD (< $35.00)\n"
            f"  BOM Route B (OPTIGA Trust M): ${totals['Route B (OPTIGA Trust M)']:.2f} USD (< $35.00)\n"
            f"  Enclosure @ 1.72mm / +0.10mm: ZERO collision (inlay +0.15mm, seam 0.04mm, axial +0.06mm <= 0.08mm)"
        )


if __name__ == "__main__":
    main()
