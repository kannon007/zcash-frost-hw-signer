#!/usr/bin/env python3
"""
Build exact pin-verified EasyEDA Pro wiring specs (autoconnect + no-connect)
for P1..P4 from design_model.json + real placed_P1..P4.json readbacks.

Usage:
  python sch_wire_all.py --dry-run [P1 P2 P3 P4]
  python sch_wire_all.py --apply   [P1 P2 P3 P4]
"""

import argparse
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

POWER_NETS = {
    "VBUS_RAW",
    "VBUS_FUSED",
    "5V_PROT",
    "3V3",
    "3V3A",
    "2V8_CAM",
    "1V5_CAM",
    "SE_3V3",
    "VBAT_RET",
}


def net_kind(net: str) -> str:
    if net == "GND":
        return "gnd"
    if net in POWER_NETS:
        return "power"
    return "net_port_bi"


def resolve_real_pin_map(comp_model: dict, placed_comp: dict) -> tuple[list[tuple[str, str]], list[str]]:
    """
    Map EVERY real EasyEDA pinNumber of placed_comp to either (pinNumber, net) or NC pinNumber.
    Uses visually/readback-verified symbol pinout overrides where EasyEDA Pro System Library
    differs from KiCad generic symbols.
    """
    ref = comp_model["ref"]
    mpins = comp_model["pins"]
    real_pin_nums = [str(p["pinNumber"]) for p in placed_comp.get("pins", [])]

    conns: list[tuple[str, str]] = []
    ncs: list[str] = []

    if ref == "J1":
        # TYPE-C-31-M-12: shield pins are 1,2,3,4 (EH) instead of SH1..SH4
        j1_map = {
            "A1B12": "GND",
            "B1A12": "GND",
            "A4B9": "VBUS_RAW",
            "B4A9": "VBUS_RAW",
            "A5": "USB_CC1",
            "B5": "USB_CC2",
            "1": "GND",
            "2": "GND",
            "3": "GND",
            "4": "GND",
            "A6": "",
            "A7": "",
            "B6": "",
            "B7": "",
            "A8": "",
            "B8": "",
        }
        for pn in real_pin_nums:
            assert pn in j1_map, f"Unexpected J1 pin {pn}"
            if j1_map[pn]:
                conns.append((pn, j1_map[pn]))
            else:
                ncs.append(pn)
        return conns, ncs

    if ref == "U6":
        # SLS32AIA010MH: pins 1..10 match model + pin 11 is EP -> GND
        for pn in real_pin_nums:
            if pn == "11":
                conns.append((pn, "GND"))
            else:
                net = mpins[pn]["net"]
                if net:
                    conns.append((pn, net))
                else:
                    ncs.append(pn)
        return conns, ncs

    if ref == "SW6":
        # HDT0001 (verified from sym_SW6.png): 1-2 paired = TAMP_IN1, 3-4 paired = TAMP_COMMON
        sw6_map = {"1": "TAMP_IN1", "2": "TAMP_IN1", "3": "TAMP_COMMON", "4": "TAMP_COMMON"}
        for pn in real_pin_nums:
            conns.append((pn, sw6_map[pn]))
        return conns, ncs

    if ref == "J2":
        # AFC01-S24FCC-00: pins 1..24 match model, mounting tabs are 25,26 -> GND
        for pn in real_pin_nums:
            if pn in ("25", "26"):
                conns.append((pn, "GND"))
            else:
                net = mpins[pn]["net"]
                if net:
                    conns.append((pn, net))
                else:
                    ncs.append(pn)
        return conns, ncs

    if ref in ("SW1", "SW2", "SW3", "SW4", "SW5"):
        # TS-1187A-B-A-B (verified from sym_SW1.png): 1-2 paired = BTN_*, 3-4 paired = GND
        btn_net = mpins["1"]["net"]
        sw_map = {"1": btn_net, "2": btn_net, "3": "GND", "4": "GND"}
        for pn in real_pin_nums:
            conns.append((pn, sw_map[pn]))
        return conns, ncs

    if ref == "LED1":
        # KT-0603G (verified from placed_P4.json): pin 2 = A (LED_G_A), pin 1 = K (GND)
        led1_map = {"2": "LED_G_A", "1": "GND"}
        for pn in real_pin_nums:
            conns.append((pn, led1_map[pn]))
        return conns, ncs

    if ref == "LED2":
        # KT-0603R (verified from placed_P4.json): pin 1 = A (LED_R_A), pin 2 = K (GND)
        led2_map = {"1": "LED_R_A", "2": "GND"}
        for pn in real_pin_nums:
            conns.append((pn, led2_map[pn]))
        return conns, ncs

    # Default 1:1 pin number match
    for pn in real_pin_nums:
        assert pn in mpins, f"Unmapped pin {ref}:{pn} (model has {sorted(mpins.keys())})"
        net = mpins[pn]["net"]
        if net:
            conns.append((pn, net))
        else:
            ncs.append(pn)
    return conns, ncs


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


def parse_json_output(text: str) -> dict:
    start = text.find("{")
    if start < 0:
        return {"raw": text}
    return json.loads(text[start:])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--apply", action="store_true")
    ap.add_argument("--chunk-size", type=int, default=20, help="Max connections per autoconnect batch in --apply mode")
    ap.add_argument("pages", nargs="*", default=["P1", "P2", "P3", "P4"])
    args = ap.parse_args()
    if not args.dry_run and not args.apply:
        ap.error("Specify --dry-run or --apply")

    m_by_ref = {c["ref"]: c for c in MODEL["components"]}

    all_nets_seen = set()
    page_specs = {}
    page_ncs = {}

    # 1. Build & validate complete specs offline across ALL 4 pages first
    for pname in ("P1", "P2", "P3", "P4"):
        placed = json.loads((DATA_DIR / f"placed_{pname}.json").read_text(encoding="utf-8"))
        parts = [c for c in placed["result"]["components"] if c.get("componentType") == "part"]
        connections = []
        nc_list = []
        total_pins = 0
        for pc in parts:
            ref = pc["designator"]
            cm = m_by_ref[ref]
            conns, ncs = resolve_real_pin_map(cm, pc)
            total_pins += len(conns) + len(ncs)
            assert len(conns) + len(ncs) == len(pc.get("pins", [])), f"Pin count mismatch on {ref}"
            for pn, net in conns:
                all_nets_seen.add(net)
                connections.append({
                    "pin": f"{ref}:{pn}",
                    "kind": net_kind(net),
                    "net": net,
                })
            if ncs:
                nc_list.append((ref, ncs))
        spec = {
            "connections": connections,
            "rules": {
                "avoidTitleBlock": True,
                "avoidPinFanout": True,
                "staggerLabels": True,
                "offsetRange": [18, 90],
                "offsetStep": 6,
                "minLabelGap": 12,
            },
        }
        spec_path = DATA_DIR / f"wire_spec_{pname}.json"
        spec_path.write_text(json.dumps(spec, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        page_specs[pname] = (spec_path, connections)
        page_ncs[pname] = nc_list
        print(
            f"[SPEC] {pname}: {len(parts)} parts, {total_pins} pins "
            f"({len(connections)} connect, {sum(len(x[1]) for x in nc_list)} NC) -> {spec_path.name}",
            flush=True,
        )

    expected_nets = set(MODEL["nets"])
    missing = expected_nets - all_nets_seen
    extra = all_nets_seen - expected_nets
    print(f"[PARITY] Expected nets={len(expected_nets)}, Spec nets={len(all_nets_seen)}, missing={missing}, extra={extra}", flush=True)
    assert not missing and not extra, f"Net parity mismatch! missing={missing}, extra={extra}"

    # 2. Execute dry-run or apply per requested page
    for pname in args.pages:
        puuid = PAGE_UUIDS[pname]
        spec_path, conns = page_specs[pname]
        nc_list = page_ncs[pname]
        mode_str = "DRY-RUN" if args.dry_run else "APPLY"
        print(f"\n=== {mode_str} {pname} ({puuid}): {len(conns)} conns, {sum(len(x[1]) for x in nc_list)} NCs ===", flush=True)

        # Ensure target page is active first (autoconnect operates on active page)
        rc, out, err = run_cli(["doc", "open", puuid, "--project", PROJECT_UUID], timeout=90)
        if rc != 0:
            raise RuntimeError(f"doc open {pname} failed: {out}\n{err}")

        if args.dry_run:
            rc, out, err = run_cli(
                [
                    "sch", "autoconnect",
                    "--project", PROJECT_UUID,
                    "--doc", puuid,
                    "--spec", str(spec_path),
                    "--json",
                    "--dry-run",
                ],
                timeout=300,
            )
            res = parse_json_output(out)
            report_file = DATA_DIR / f"wire_dryrun_{pname}.json"
            report_file.write_text(json.dumps(res, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
            conns_arr = res.get("connections") or res.get("results") or []
            succ_arr = res.get("succeeded") or []
            fail_arr = res.get("failed") or []
            tainted = [c for c in conns_arr if c.get("ok") and c.get("tainted")]
            print(
                f"  autoconnect rc={rc} ok={res.get('ok')} total={len(conns_arr)} succeeded={len(succ_arr)} failed={len(fail_arr)} tainted={len(tainted)}",
                flush=True,
            )
            for c in conns_arr:
                if not c.get("ok", True):
                    print("    FAIL:", c.get("pin"), c.get("net"), c.get("error") or c.get("reason"), flush=True)
            continue

        # --apply mode: read LIVE pin state first so we only wire missing pins (never duplicate!)
        rc_l, out_l, err_l = run_cli(
            ["sch", "list", "--project", PROJECT_UUID, "--doc", puuid, "--include-pins"],
            timeout=120,
        )
        if rc_l != 0:
            raise RuntimeError(f"live sch list {pname} failed: {out_l}\n{err_l}")
        live_data = parse_json_output(out_l)
        live_pin_net: dict[tuple[str, str], str] = {}
        live_pin_nc: dict[tuple[str, str], bool] = {}
        for comp in live_data.get("result", {}).get("components", []):
            if comp.get("componentType") != "part":
                continue
            ref = comp.get("designator", "")
            for p in comp.get("pins", []):
                pn = str(p.get("pinNumber", ""))
                live_pin_net[(ref, pn)] = str(p.get("net") or "")
                live_pin_nc[(ref, pn)] = bool(p.get("noConnected"))

        pending_conns = []
        already_ok = 0
        for item in conns:
            ref, pn = item["pin"].split(":", 1)
            cur = live_pin_net.get((ref, pn), "")
            if cur == item["net"]:
                already_ok += 1
            else:
                pending_conns.append(item)

        print(f"  Live state: {already_ok}/{len(conns)} already on target net, {len(pending_conns)} remaining", flush=True)

        chunk_size = max(1, args.chunk_size)
        for idx in range(0, len(pending_conns), chunk_size):
            chunk = pending_conns[idx : idx + chunk_size]
            chunk_no = idx // chunk_size + 1
            total_chunks = (len(pending_conns) + chunk_size - 1) // chunk_size
            chunk_spec = {
                "connections": chunk,
                "rules": {
                    "avoidTitleBlock": True,
                    "avoidPinFanout": True,
                    "staggerLabels": True,
                    "offsetRange": [18, 90],
                    "offsetStep": 6,
                    "minLabelGap": 12,
                },
            }
            cpath = DATA_DIR / f"wire_chunk_{pname}_{chunk_no}.json"
            cpath.write_text(json.dumps(chunk_spec, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
            print(f"  Chunk {chunk_no}/{total_chunks} ({len(chunk)} pins: {chunk[0]['pin']}..{chunk[-1]['pin']})...", flush=True)
            rc, out, err = run_cli(
                [
                    "sch", "autoconnect",
                    "--project", PROJECT_UUID,
                    "--doc", puuid,
                    "--spec", str(cpath),
                    "--json",
                ],
                timeout=360,
            )
            res = parse_json_output(out)
            (DATA_DIR / f"wire_apply_{pname}_c{chunk_no}.json").write_text(
                json.dumps(res, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
            )
            succ_arr = res.get("succeeded") or []
            fail_arr = res.get("failed") or []
            print(f"    chunk {chunk_no}: rc={rc} ok={res.get('ok')} succ={len(succ_arr)} fail={len(fail_arr)}", flush=True)
            if fail_arr:
                for c in res.get("connections", []):
                    if not c.get("ok", True):
                        print("      FAIL:", c.get("pin"), c.get("net"), c.get("error") or c.get("reason"), flush=True)
            # Save after EVERY chunk so progress is durably persisted!
            rc_s, out_s, err_s = run_cli(["sch", "save", "--project", PROJECT_UUID, "--doc", puuid], timeout=90)
            sres = parse_json_output(out_s)
            print(f"    sch save {pname} (chunk {chunk_no}): rc={rc_s}, saved={sres.get('result', {}).get('saved')}", flush=True)
            if rc != 0:
                raise RuntimeError(f"Chunk {chunk_no} on {pname} failed ({len(fail_arr)} failures); stopping cleanly for readback.")

        # Place explicit no-connect markers ONLY for pins not already marked NC
        for ref, pin_nums in nc_list:
            todo_nc = [pn for pn in pin_nums if not live_pin_nc.get((ref, pn), False)]
            if not todo_nc:
                print(f"  no-connect {ref}: all {len(pin_nums)} already NC (skip)", flush=True)
                continue
            nc_csv = ",".join(todo_nc)
            rc_nc, out_nc, err_nc = run_cli(
                [
                    "sch", "no-connect",
                    "--project", PROJECT_UUID,
                    "--doc", puuid,
                    "--designator", ref,
                    "--pin", nc_csv,
                ],
                timeout=120,
            )
            print(f"  no-connect {ref} ({len(todo_nc)} pins): rc={rc_nc}", flush=True)
            if rc_nc != 0:
                raise RuntimeError(f"NC failed on {ref}: {out_nc}\n{err_nc}")

        # Final save for page
        rc_s, out_s, err_s = run_cli(["sch", "save", "--project", PROJECT_UUID, "--doc", puuid], timeout=90)
        sres = parse_json_output(out_s)
        print(f"  FINAL sch save {pname}: rc={rc_s}, saved={sres.get('result', {}).get('saved')}", flush=True)


if __name__ == "__main__":
    main()
