#!/usr/bin/env python3
"""
Authoritative Schematic Verification Gate:
  1. Per-page: save -> doc reload -> fresh sch list (--include-pins --include-bbox)
  2. Per-page: sch check, sch bridge-check, sch drc, sch layout-lint
  3. Cross-page: sch nets + 100% pin-level netlist parity vs design_model.json
  4. Export full-page schematic PNGs into hardware/easyeda/snapshots/ & brain dir
  5. Export native EasyEDA BOM CSV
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
PAGE_UUIDS = {p["name"]: p["uuid"] for p in META["schematic"]["pages"]}


def run_cli(args: list[str], timeout: int = 120) -> tuple[int, str, str]:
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
    try:
        return json.loads(text[i:])
    except Exception:
        return {"raw": text.strip()}


def main():
    report = {"pages": {}, "parity": {}, "crossPageNets": None}

    # Build expected map from wire_spec_P*.json + design_model.json
    expected_conn: dict[tuple[str, str], str] = {}
    for pname in ("P1", "P2", "P3", "P4"):
        ws = json.loads((DATA_DIR / f"wire_spec_{pname}.json").read_text(encoding="utf-8"))
        for c in ws["connections"]:
            ref, pn = c["pin"].split(":", 1)
            expected_conn[(ref, pn)] = c["net"]

    live_pin_net: dict[tuple[str, str], str] = {}
    live_pin_nc: dict[tuple[str, str], bool] = {}
    total_parts = 0
    total_pins = 0

    for pname in ("P1", "P2", "P3", "P4"):
        puuid = PAGE_UUIDS[pname]
        print(f"\n=== VERIFYING {pname} ({puuid}) ===", flush=True)
        # 1. Open, Save, Reload, Fresh Readback
        run_cli(["doc", "open", puuid, "--project", PROJECT_UUID], timeout=60)
        rc_s, out_s, _ = run_cli(["sch", "save", "--project", PROJECT_UUID, "--doc", puuid], timeout=60)
        saved = parse_json(out_s).get("result", {}).get("saved")

        rc_r, out_r, err_r = run_cli(["doc", "reload", "--project", PROJECT_UUID], timeout=90)
        print(f"  save={saved} (rc={rc_s}), reload rc={rc_r}", flush=True)
        if rc_r != 0:
            print(f"  reload note: {out_r[:200]} {err_r[:200]}", flush=True)
            run_cli(["doc", "open", puuid, "--project", PROJECT_UUID], timeout=60)

        rc_l, out_l, err_l = run_cli(
            ["sch", "list", "--project", PROJECT_UUID, "--doc", puuid, "--include-pins", "--include-bbox"],
            timeout=120,
        )
        if rc_l != 0:
            raise RuntimeError(f"Fresh readback failed on {pname}: {out_l}\n{err_l}")
        ldata = parse_json(out_l)
        (DATA_DIR / f"verified_{pname}.json").write_text(json.dumps(ldata, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

        parts = [c for c in ldata.get("result", {}).get("components", []) if c.get("componentType") == "part"]
        flags = [c for c in ldata.get("result", {}).get("components", []) if c.get("componentType") in ("netflag", "netport")]
        p_conn = 0
        p_nc = 0
        p_float = []
        for comp in parts:
            ref = comp["designator"]
            total_parts += 1
            for p in comp.get("pins", []):
                total_pins += 1
                pn = str(p.get("pinNumber", ""))
                net = str(p.get("net") or "")
                nc = bool(p.get("noConnected"))
                live_pin_net[(ref, pn)] = net
                live_pin_nc[(ref, pn)] = nc
                if net:
                    p_conn += 1
                elif nc:
                    p_nc += 1
                else:
                    p_float.append(f"{ref}:{pn}")

        # 2. sch check, bridge-check, drc, layout-lint
        rc_chk, out_chk, _ = run_cli(["sch", "check", "--project", PROJECT_UUID, "--doc", puuid, "--json"], timeout=90)
        chk = parse_json(out_chk)
        (DATA_DIR / f"verify_check_{pname}.json").write_text(json.dumps(chk, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        findings = chk.get("result", {}).get("findings") or chk.get("findings") or []
        by_rule: dict[str, int] = {}
        by_sev: dict[str, int] = {}
        for f in findings:
            rname = f.get("type", f.get("rule", f.get("code", "unknown")))
            sev = f.get("level", f.get("severity", "unknown"))
            by_rule[rname] = by_rule.get(rname, 0) + 1
            by_sev[sev] = by_sev.get(sev, 0) + 1

        rc_br, out_br, _ = run_cli(["sch", "bridge-check", "--project", PROJECT_UUID, "--doc", puuid], timeout=90)
        br = parse_json(out_br)
        (DATA_DIR / f"verify_bridge_{pname}.json").write_text(json.dumps(br, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

        rc_drc, out_drc, _ = run_cli(["sch", "drc", "--project", PROJECT_UUID, "--doc", puuid], timeout=90)
        drc = parse_json(out_drc)
        (DATA_DIR / f"verify_drc_{pname}.json").write_text(json.dumps(drc, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

        rc_ll, out_ll, _ = run_cli(["sch", "layout-lint", "--project", PROJECT_UUID, "--doc", puuid], timeout=90)
        ll = parse_json(out_ll)
        (DATA_DIR / f"verify_lint_{pname}.json").write_text(json.dumps(ll, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

        # 3. Export schematic PNG
        snap_repo = SNAP_DIR / f"sch_{pname}.png"
        rc_img, out_img, _ = run_cli(
            ["sch", "export-image", "--project", PROJECT_UUID, "--page", pname, "--format", "png", "--out", str(snap_repo)],
            timeout=90,
        )
        if rc_img == 0 and snap_repo.exists():
            shutil.copy2(snap_repo, BRAIN_DIR / f"sch_{pname}.png")

        report["pages"][pname] = {
            "uuid": puuid,
            "saved": saved,
            "reloadRc": rc_r,
            "parts": len(parts),
            "flags": len(flags),
            "pinsConnected": p_conn,
            "pinsNc": p_nc,
            "pinsFloating": p_float,
            "checkRc": rc_chk,
            "checkBySeverity": by_sev,
            "checkByRule": by_rule,
            "bridgeRc": rc_br,
            "bridgeSummary": br.get("result", br),
            "drcRc": rc_drc,
            "drcResult": drc.get("result", drc),
            "layoutLintRc": rc_ll,
            "snapshotExported": rc_img == 0 and snap_repo.exists(),
        }
        print(
            f"  {pname}: parts={len(parts)} conn={p_conn} nc={p_nc} float={len(p_float)} | "
            f"check={by_sev} rules={by_rule} | drc={drc.get('result', drc)} | br_rc={rc_br} | img={rc_img==0}",
            flush=True,
        )

    # 4. Cross-page net audit
    rc_nets, out_nets, _ = run_cli(["sch", "nets", "--project", PROJECT_UUID], timeout=90)
    report["crossPageNets"] = parse_json(out_nets)
    print(f"\n=== CROSS-PAGE NETS (rc={rc_nets}) ===\n{out_nets[:800]}", flush=True)

    # 5. Pin-level 100% netlist parity comparison
    wrong_net = []
    missing_nc = []
    unexpected_net_on_nc = []
    live_nets_set = set()
    for (ref, pn), lnet in live_pin_net.items():
        if lnet:
            live_nets_set.add(lnet)
        exp = expected_conn.get((ref, pn))
        if exp is not None:
            if lnet != exp:
                wrong_net.append({"pin": f"{ref}:{pn}", "expected": exp, "actual": lnet})
        else:
            if lnet:
                unexpected_net_on_nc.append({"pin": f"{ref}:{pn}", "actual": lnet})
            elif not live_pin_nc.get((ref, pn), False):
                missing_nc.append(f"{ref}:{pn}")

    # Critical air-gap & power/SE invariants
    invariants = {
        "usbc_data_airgap_nc": all(
            live_pin_net.get(("J1", p), "") == "" and live_pin_nc.get(("J1", p), False)
            for p in ("A6", "A7", "B6", "B7", "A8", "B8")
        ),
        "mcu_pa11_pa12_airgap_nc": all(
            live_pin_net.get(("U1", p), "") == "" and live_pin_nc.get(("U1", p), False)
            for p in ("70", "71")
        ),
        "r6_tied_to_se_3v3": (
            {live_pin_net.get(("R6", "1")), live_pin_net.get(("R6", "2"))} == {"SE_3V3", "SE_SPI_CS_N"}
        ),
        "q2_highside_se_switch": (
            live_pin_net.get(("Q2", "1")) == "SE_PWR_EN_N"
            and live_pin_net.get(("Q2", "2")) == "3V3"
            and live_pin_net.get(("Q2", "3")) == "SE_3V3"
        ),
        "q1_reverse_polarity_pmos": (
            live_pin_net.get(("Q1", "1")) == "VBUS_GATE"
            and live_pin_net.get(("Q1", "2")) == "5V_PROT"
            and live_pin_net.get(("Q1", "3")) == "VBUS_FUSED"
        ),
        "led1_led2_polarity": (
            live_pin_net.get(("LED1", "2")) == "LED_G_A"
            and live_pin_net.get(("LED1", "1")) == "GND"
            and live_pin_net.get(("LED2", "1")) == "LED_R_A"
            and live_pin_net.get(("LED2", "2")) == "GND"
        ),
        "sw6_tamper_pairs": (
            live_pin_net.get(("SW6", "1")) == "TAMP_IN1"
            and live_pin_net.get(("SW6", "2")) == "TAMP_IN1"
            and live_pin_net.get(("SW6", "3")) == "TAMP_COMMON"
            and live_pin_net.get(("SW6", "4")) == "TAMP_COMMON"
        ),
    }

    expected_nets = set(MODEL["nets"])
    report["parity"] = {
        "totalParts": total_parts,
        "totalPins": total_pins,
        "expectedNetCount": len(expected_nets),
        "liveNetCount": len(live_nets_set),
        "missingNets": sorted(expected_nets - live_nets_set),
        "extraNets": sorted(live_nets_set - expected_nets),
        "wrongNetPins": wrong_net,
        "missingNcPins": missing_nc,
        "unexpectedNetOnNcPins": unexpected_net_on_nc,
        "invariants": invariants,
        "allPassed": (
            total_parts == 99
            and not wrong_net
            and not missing_nc
            and not unexpected_net_on_nc
            and expected_nets == live_nets_set
            and all(invariants.values())
        ),
    }

    out_report = DATA_DIR / "sch_verify_report.json"
    out_report.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print("\n=== PARITY SUMMARY ===", flush=True)
    print(json.dumps(report["parity"], indent=2, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
