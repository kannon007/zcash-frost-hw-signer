<!--
  Zcash Community Forum RFC — Copy-Paste Ready Post
  Target Forum: https://forum.zcashcommunity.com/
  Suggested Category: Grants / Technology / Ecosystem
  Suggested Tags: frost, hardware-wallet, pczt, orchard, zcg, open-hardware, rfc
-->

# [RFC] Open-Hardware Air-Gapped QR Shielded FROST 2-of-3 Signer (`STM32U585` + `TROPIC01` / `OPTIGA Trust M`) — Stage-0 Verified in QEMU & 0-DRC 4-Layer PCB Ready for Review

**TL;DR:** Before submitting a milestone-gated **Stage-1 ZCG grant ($26,500 / 3 milestones / 13 weeks)** for physical prototype fabrication and silicon bring-up, we built, tested, and open-sourced the complete **Stage-0** software, cryptographic, QEMU bare-metal, and Dual-Track 4-layer PCB engineering baseline at `$0` cost to ZCG.

We are posting this RFC to gather candid security, hardware, and protocol interoperability feedback—especially from the **Khadim (`#490` `frost-zec`)**, **Zkool**, **Zafu (`Rotko`)**, **Konclave**, and **Zodl** teams—before locking our Rev-A tape-out and opening our ZCG proposal.

---

## 1. Why This Exists (The Missing Layer in Shielded Zcash Custody)

Zcash now has the protocol primitives for institutional and high-value shielded threshold custody:
- **`ZIP-374` (PCZT)** cleanly decouples transaction proving from signing.
- **`ZIP-312`** standardizes unlinkable re-randomized **FROST RedPallas** threshold signatures for Orchard.
- Ecosystem teams—including **Khadim (`ZCG #490`, `frost-zec`)**, **Zkool**, **Zafu (`Rotko`)**, **Konclave**, and **Zodl**—are advancing PCZT and shielded FROST workflows rapidly.

Yet one critical piece is still missing: **there is no open-hardware, Secure-Element-backed, radio-free, air-gapped QR signing device built natively for 2-of-3 Orchard FROST custody.** Commercial single-sig hardware wallets remain closed-source and single-sig only, while software FROST vaults still hold key shares on general-purpose connected devices.

---

## 2. Stage-0 Proof-of-Work Already Verified (Zero Paperware)

Everything below is already built, tested, and reproducible from our open repository ([https://github.com/kannon007/zcash-frost-hw-signer](https://github.com/kannon007/zcash-frost-hw-signer), `MIT OR Apache-2.0` firmware/protocol + `CERN-OHL-S v2` open hardware):

| Dimension | Target | Verified Stage-0 Result |
| :--- | :--- | :--- |
| **Host Crypto, SE Sim, Optical QR & Coordinator** | Real `pczt 0.10.0` + `orchard 0.16.0` + `reddsa 0.5.2` + `frost-rerandomized 3.0.0` + `zcash_address 0.14.1` + `zeroize 1.8.2` | **`42/42` PASS** (`4/4` `frost-signer-core` + `11/11` `se-sim` + `22/22` `qr-ur-transport` + `5/5` `host-coordinator-cli`), `0` clippy warnings |
| **Live ARM Cortex-M33 QEMU (`mps2-an505`)** | Full 2-of-3 DKG + PCZT + R1/R2 + optical QR + Ed25519 attestation + Rollback & PIN-wipe negative tests | **`6/6` PASS** (Exit `0`, QEMU `6.2.0`); Flash `.text + .rodata`: **`509.21 KiB`** (`521,436 B`; total Flash `511.15 KiB`); Measured Peak RAM: **`202.96 KiB`** (`207,832 B`: `324 B` static + `147.21 KiB` heap + `55.43 KiB` stack — `25.8%` of `786 KiB` SRAM) |
| **`STM32U585VIT6` Bare-Metal Firmware** | `embassy-stm32 0.6.0` (`thumbv8m.main-none-eabihf --release`), hardware `p.RNG` TRNG, static in-place camera DMA | **Route A (`se-tropic01`): `454.38 KiB`** `.text+.rodata` (`465,288 B`) / **Route B (`se-optiga`): `454.58 KiB`** (`465,488 B`); `150 KiB` static camera DMA + `256 KiB` heap; `--features passive-tamper` PASS; `0` clippy warnings |
| **Optical QR & UR 2.0 Loopback (`320×240`)** | `#![no_std]` `#![forbid(unsafe_code)]` pixel decode + Luby fountain + anti-DoS cap | **`86.1 KiB`** single decode / **`96.6 KiB`** `4 KiB` multi-part RX; hostile 2,048-frame `degree >= 2` flood capped at **`145.2 KiB <= 160 KiB`**; coordinator E2E runs in `0.35s` with **33% frame loss** (`61` emitted, `20` dropped, `41` decoded), producing a `4,730 B` signed PCZT accepted by upstream `pczt::Signer` |
| **KiCad 8/9 Open-Source Track (`hardware/kicad/`)** | 4-layer `56.00 × 108.00 mm` PCB, 0 pin/EXTI/DRC conflicts, extreme positive enclosure tolerance (`1.72 mm` / `+0.10 mm`) | **`145/145` PASS** (`verify_hardware.py`): `STM32U585VIT6` LQFP100 (`C5270985`), `637` copper segments / `74` vias `0` `<0.127 mm` DRC shorts, `B.Cu` mirrored, `+0.15 mm` inlay / `+0.06 mm` axial play, 3D STL ray-cast verified |
| **Live EasyEDA Pro Web V4 (`4.1.128`) Fab Package** | Live 4-layer `0-DRC` PCB + unmodified JLCPCB manufacturing package (`hardware/easyeda/fab/`) | **`pcb drc: passed: true` (`0` violations)** · **`pcb check: ERROR=0`** · **`71/71` multi-pin nets routed** (`73/73` total nets matched, `3,586` pure-orthogonal tracks, `445` vias `0.25/0.45 mm`, `4` solid pours) · **Already published:** Gerber (`18` files), CPL (`99/99`), Official BOM (`34` rows / `83` parts), 3D OBJ+MTL + board STEP, `4` single + `1` combined schematic PDF, native `.epro2` (`989 KB`) |
| **Turnkey Unit BOM @ 100 pcs (`< $35` target)** | Incl. 4L ENIG PCB, 2-side PCBA, 2.4" ST7789 LCD, OV2640/GC0308 Camera, MJF PA12 Enclosure | **Route A (`TROPIC01`): `$30.580 USD`** (`$16.530` elec) / **Route B (`OPTIGA Trust M`): `$27.473 USD`** (`$13.423` elec) |
| **Reproducible Builds & CI** | Pinned `rust:1.92.0` Docker build + GitHub Actions CI | [`Dockerfile.reproducible`](../Dockerfile.reproducible) + [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) verifying host, QEMU, STM32U585, hardware checks & fab package |

---

## 3. Honest Security Boundary (Zero Over-Claiming)

We want the Zcash security community to audit the **exact** trust boundary with zero hand-waving:

1. **What COTS Secure Elements DO NOT do:** Neither Tropic Square **`TROPIC01`** (openly auditable RISC-V SE, QFN32, `SPI2` `Noise_XX`) nor Infineon **`OPTIGA Trust M`** (`SLS32AIA010MH`, USON-10, `I2C3` Shielded Connection) natively accelerates Zcash Pasta (`Pallas`/`Vesta`) or RedPallas elliptic-curve math. We never claim otherwise.
2. **What the Secure Element DOES enforce (the 3 invariants an MCU alone cannot guarantee):**
   - **Hardware PIN Brute-Force Lockout & Auto-Wipe:** The 256-bit share-wrapping KEK never leaves SE NVM until a valid PIN is verified inside the SE; exceeding the retry ceiling (`5` attempts) permanently wipes the KEK and share slots.
   - **Hardware Monotonic Nonce-Epoch Anti-Rollback Counter:** FROST Schnorr signatures suffer catastrophic secret-share extraction if a Round-1 nonce is ever reused across two messages (for example, via an MCU flash snapshot rollback). Before emitting any Round-1 commitment, the signer atomically increments the SE hardware monotonic counter (`TROPIC01` 16×32-bit / `OPTIGA` 4×32-bit) and binds Round-2 signing strictly to that epoch. Rolling back MCU flash cannot roll back the SE counter (`SeError::RollbackDetected`).
   - **Encrypted MCU–SE Bus & Hardware Attestation:** `Noise_XX` over `SPI2` (Route A) or Shielded Connection over `I2C3` (Route B) defeats passive logic-analyzer bus sniffing, while SE attestation keys authenticate genuine hardware.
3. **Where RedPallas Executes:** Constant-time `ZIP-312` RedPallas FROST signing (`reddsa` + `frost-rerandomized`) and fail-closed `ZIP-374` PCZT / `ZIP-244` sighash verification run inside **`STM32U585VIT6`'s internal TrustZone-M SRAM** (`786 KiB` internal SRAM, zero external RAM, **zero Wi-Fi/BLE/NFC radio**, power-only USB-C with `D+`/`D-`/`SBU` and MCU `PA11`/`PA12` physically NC, active `TAMP_OUT1 -> SW6 -> TAMP_IN1` Backup-SRAM auto-erase) and immediately scrub secret shares, KEKs, and Round-1 nonces via `zeroize`.
4. **Zero On-Device Halo2 Proving:** Halo2 zero-knowledge proving stays **100% on the online watch-only host coordinator** via `ZIP-374` PCZT. The hardware signer implements independent `Verifier` + `Signer` roles only, rejecting redacted blind drains, spoofed Bech32m Unified Addresses (`zcash_address`), hidden transparent/Sapling deshielding drains, `dummy_sk`, and tampered `rk`/`cmx`/`cv_net`/nullifiers before Round-2 signing.

---

## 4. Lessons Learned from 2026 ZCG Hardware Reviews

We studied recent ZCG and CDRG hardware deliberations carefully so our design directly addresses past committee concerns:

1. **Zcash SeedSigner (`ZCG #411` $65k & `#429` $30k, declined Sept 2026):** Reviewers flagged the lack of a Secure Element, reliance on a hobbyist SBC (Raspberry Pi Zero), premature blocking dependency on upstream wallet integration (Zodl), and high upfront budget.
   - **Our response:** Custom 4-layer JLCPCB-manufacturable MCU+SE PCB (`STM32U585VIT6` + `TROPIC01`/`OPTIGA`, zero wireless silicon, power-only USB-C), Stage-0 code + `0-DRC` fab files shipped *before* asking for funding, our own standalone `host-coordinator-cli` so zero upstream team blocks our milestones, and a disciplined **$26,500** Stage-1 ask strictly for physical Rev-A/Rev-B silicon validation, optical bring-up, and 5 shipped community reviewer units.
2. **On-Device Constant-Time Halo2 Proving Research (declined Sept 2026):** ZCG explicitly confirmed proving belongs on the host coordinator via `ZIP-374` PCZT.
   - **Our response:** Strictly zero on-device proving; all proving happens off-device while the hardware signer independently checks every Orchard action and recomputes `ZIP-244` sighash locally.
3. **Khadim (`ZCG #490`, $16,500 approved Nov 2026, `frost-zec`):** Khadim established a strong open-source path for interoperable shielded FROST co-signing across software vaults.
   - **Our response:** Rather than building a walled-garden wallet, our optical protocol (`ur:zcash-pczt`, `ur:zcash-frost-dkg`, `ur:zcash-frost-r1`, `ur:zcash-frost-r2`, `ur:zcash-fvk`) and versioned `InteropEnvelope` CBOR (`zcash-frost-orchard-v1`) are designed to plug directly into `frost-zec` and other Zcash PCZT/FROST coordinators.

---

## 5. Transparent Hardware & Platform Notes

We adopt a **Web3 Dual-Track Open Hardware** model:
- **Primary Open-Source Audit Track:** Plain-text Git-diffable **KiCad 8/9** (`hardware/kicad/`, `CERN-OHL-S v2`, `145/145` automated checks) + parametric **OpenSCAD** 2-piece MJF PA12 enclosure (`hardware/enclosure/`).
- **Turnkey JLCPCB Manufacturing Track:** Live-verified **EasyEDA Pro Web V4 (`4.1.128`)** (`hardware/easyeda/fab/`, `pcb drc: 0` violations, full Gerber/CPL/BOM/3D/PDF/`.epro2`).

For full transparency, two factual EasyEDA Web V4 (`4.1.128`) export notes are documented in [`HARDWARE_DFM_AND_ASSEMBLY.md`](./HARDWARE_DFM_AND_ASSEMBLY.md) and [`EXPORT_MANIFEST.md`](../hardware/easyeda/fab/EXPORT_MANIFEST.md):
- Inner copper layers use verified **positive solid copper pours** (`Inner1 = GND`, `Inner2 = 3V3`) rather than negative `PLANE` layers due to EasyEDA Web V4 `easyeda-api-sdk#44`; they pass native `pcb drc` with `0` violations and produce standard RS-274X positive Gerbers (`G1`/`G2`).
- Exporting a full 99-component STEP exceeded the `easyeda v1.26.0` connector's `20 MiB` transfer cap (`38.4 MiB` generated), so the repo commits both the full 99-component **OBJ+MTL assembly** (`2.73 MB`) and **bare-board + vias STEP** (`2.19 MB`), while the native `zcash-frost-hw-signer.epro2` (`989 KB`) allows one-click local STEP export in EasyEDA Pro UI.

---

## 6. Planned Stage-1 ZCG Proposal Snapshot ($26,500 / 3 Milestones / 13 Weeks)

Before we submit [`docs/ZCG_GRANT_PROPOSAL.md`](./ZCG_GRANT_PROPOSAL.md) to `ZcashCommunityGrants/zcashcommunitygrants`, here is our proposed scope:
- **M1 (Weeks 1–4, `$8,500`):** Order & assemble 10× Rev-A 4-layer PCBAs (5× Route A `TROPIC01` + 5× Route B `OPTIGA Trust M`) directly from our already-verified `hardware/easyeda/fab/` package + MJF PA12 enclosures; bench-verify power protection (`PPTC -> TVS -> AO3401A`), physical `TAMP_IN1` erase, and real silicon `TROPIC01` `Noise_XX` / `OPTIGA` Shielded I²C drivers (PIN lockout/wipe, monotonic counter, attestation).
- **M2 (Weeks 5–9, `$9,500`):** Tune `OV2640`/`GC0308` DCMI optical QR scanning (`>= 4 fps`) + `ST7789` Clear-Sign UI; execute a live **physical air-gapped 2-of-3 Orchard FROST ceremony** broadcasting a real **Zcash Testnet** shielded TXID; fold Rev-A errata into Rev-B.
- **M3 (Weeks 10–13, `$8,500`):** Verify wire/QR interoperability with Khadim `#490` (`frost-zec`) and `ur:zcash-pczt`; finalize deterministic reproducible builds (`Dockerfile.reproducible`) + TrustZone/RDP Level 2 hardening guide; ship **5× assembled Rev-B evaluation units** (3-signer kit + 2 reviewer units) to ZCG-designated community reviewers.

---

## 7. Open RFC Questions — Inviting Ecosystem Feedback & Interop Testing

We would greatly appreciate technical review on the following questions **before** submitting our Stage-1 ZCG proposal:

1. **@Khadim (`#490` `frost-zec`) team:**
   - Does our versioned CBOR `InteropEnvelope` (`version: 1`, `protocol_tag: "zcash-frost-orchard-v1"`, BLAKE2b `ZcashFrostEnvV01` 4-byte checksum, `64 KiB` cap) and `ur:zcash-frost-dkg` / `ur:zcash-frost-r1` / `ur:zcash-frost-r2` schema in [`PROTOCOL_INTEROP_SPEC.md`](./PROTOCOL_INTEROP_SPEC.md) align cleanly with your `frost-zec` coordinator wire types?
   - For multi-action Orchard PCZTs, do you prefer batching all action commitments/shares for a single ceremony into one `SigningRound1Envelope` / `SigningRound2Envelope` per signer, or per-`action_index` envelopes?
2. **@Zkool team:**
   - Are our UR 2.0 optical parameters (`max_fragment_bytes = 120`, QR Versions 6–10 uppercase Alphanumeric, Luby fountain coding, `ur:zcash-fvk` / `ur:zcash-pczt`) compatible with Zkool's QR scanning UX and FROST wallet flows?
   - Would you be interested in testing a Rev-B evaluation unit during Stage-1 M3?
3. **@Zafu (`Rotko`) & @Konclave teams:**
   - What ceremony UX details matter most for real 2-of-3 shielded vault operators (e.g., Group VK short-word/hex fingerprint formatting after DKG, coordinator-assisted recovery when 1 signer is lost, or `t-of-n` expansion such as 3-of-5 in Stage-2)?
   - Are there specific CBOR tag conventions (`49202..49206`) or `ur:zcash-*` naming preferences we should harmonize early across shielded FROST tools?
4. **@Zodl team:**
   - We match the `ur:zcash-pczt` top-level CBOR map convention (`map(1) { 1: bstr(payload) }`) while keeping Stage-1 milestones 100% independent of any Zodl upstream changes. Are there any upcoming `ur:zcash-pczt` or Orchard PCZT redaction/clear-sign conventions we should account for now so future compatibility stays frictionless?
5. **Hardware, Security & ZCG Community Reviewers:**
   - For rapid EVT-0 validation, we plan to order **Route B (`OPTIGA Trust M`, in-stock)** in parallel with **Route A (`TROPIC01`, consigned / direct sample)** so silicon lead times never stall M1 bring-up. Does the community support maintaining both SE options behind `SeTransport`?
   - On physical enclosure tamper (`SW6` `HDT0001`), our default build is **battery-free** (multi-year cold storage without LiPo swelling) with active `TAMP_OUT1 -> TAMP_IN1` protection plus an optional DNP `VBAT` retention pad (`C_VBAT_OPT`) for users who want powered-off tamper persistence. Is this the right default trade-off?
   - Who from the Zcash engineering community would like to volunteer as an independent hardware reviewer for one of the **5 shipped Rev-B evaluation units** in M3?

### Links for Technical Review
- **GitHub Repository:** [https://github.com/kannon007/zcash-frost-hw-signer](https://github.com/kannon007/zcash-frost-hw-signer)
- **Repository Overview & PCB/Schematic Previews:** [`README.md`](../README.md)
- **Full Stage-1 ZCG Grant Draft ($26,500):** [`docs/ZCG_GRANT_PROPOSAL.md`](./ZCG_GRANT_PROPOSAL.md)
- **Protocol & Optical QR Interop Spec:** [`docs/PROTOCOL_INTEROP_SPEC.md`](./PROTOCOL_INTEROP_SPEC.md)
- **Formal STRIDE & Physical Security Threat Model:** [`docs/SECURITY_THREAT_MODEL.md`](./SECURITY_THREAT_MODEL.md)
- **Hardware DFM, Tolerance Stackup & EasyEDA Fab Index:** [`docs/HARDWARE_DFM_AND_ASSEMBLY.md`](./HARDWARE_DFM_AND_ASSEMBLY.md)
- **Official JLCPCB Manufacturing Package (`0-DRC`):** [`hardware/easyeda/fab/EXPORT_MANIFEST.md`](../hardware/easyeda/fab/EXPORT_MANIFEST.md)
- **JLCPCB EVT-0 Ordering & Bench Bring-Up SOP:** [`docs/EVT0_ORDER_AND_BRINGUP_GUIDE.md`](./EVT0_ORDER_AND_BRINGUP_GUIDE.md)

Thanks in advance for tough, honest engineering critique — every issue caught in RFC review saves a board spin!
