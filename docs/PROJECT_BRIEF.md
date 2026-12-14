# Zcash Shielded FROST 2-of-3 Air-Gapped QR Hardware Multisig Signer — Project Brief

- **Repository Directory**: `zcash-frost-hw-signer/` *(standalone open-hardware & Rust firmware repository)*
- **Target Funding**: **Zcash Community Grants (ZCG)** ($25,000 – $60,000 USD) + Coinholder-Directed Retroactive Grants + Open-Hardware Commercialization (Tindie / DIY kits)
- **Core Thesis & Differentiation**:
  - Zcash shielded custody is moving to **ZIP-374 (PCZT)** + **Orchard (RedPallas)** + **FROST 2-of-3 threshold signatures**.
  - Prior DIY signer proposals (e.g., Raspberry Pi Zero Zcash SeedSigner) faced rigorous ZCG pushback over **lack of a dedicated Secure Element (SE)** and commercial-grade key protection.
  - Our unfair advantage: **full-stack Open Hardware (KiCad / EasyEDA Pro 4-layer PCB + enclosure + BOM) + `no_std` Rust embedded firmware** combining a commodity MCU + dedicated Secure Element / hardware anti-tamper + display + QR camera for **true air-gapped 2-of-3 FROST shielded multisig**.

## Mandatory Hardware & Engineering Constraints
1. **100% Local PC Testability First (Zero Sunk Hardware Cost)**:
   - Every cryptographic & protocol layer (ZIP-374 PCZT parsing, Orchard / RedPallas signing, FROST DKG & 2-round signing over encrypted UR/BBQr frames, constant-time checks) MUST compile and pass 100% on PC + QEMU / Renode emulator BEFORE ordering PCBs.
2. **PCB & PCBA Standards**:
   - External power input protected with `PPTC + TVS + PMOS` reverse-polarity protection; enclosure tolerances checked at worst-case positive tolerance (PCB thickness `1.72mm`, outline `+0.10mm`); JLCPCB / EasyEDA Pro SMT-friendly BOM.
3. **Zero AI-1-Day Commodity Moat**:
   - Deep integration across constant-time Rust crypto, air-gapped animated QR transport, Secure Element key-slot / PIN / monotonic-counter binding, and open reproducible KiCad/EasyEDA PCB + deterministic firmware builds.

## Phase-0 Scope (Plan & Falsification ONLY — No Coding Yet)
1. **Live Competition & ZCG Falsification**:
   - Research `forum.zcashcommunity.com`, ZCG GitHub grant repo, and GitHub for existing Zcash FROST / PCZT / hardware signer proposals (e.g., Zashi, Keystone, Ledger Zcash, SeedSigner Zcash, Frostsnap, Flipper/ESP32 Orchard SDKs).
   - Verify exact open gaps, historical ZCG approval amounts, and the #1 objections ZCG reviewers raise.
2. **Hardware Architecture & BOM Blueprint**:
   - Recommend exact MCU + Secure Element + Display + Camera + Power architecture (comparing 2 realistic BOM tiers: e.g., STM32U5/ESP32-S3/RP2350 + Tropic01 / ATECC608B / SE050 / Optiga Trust M) with unit BOM cost target (< $35–$45 at small batch).
3. **Firmware, Local Emulation & Security Threat Model Blueprint**:
   - Define `no_std` Rust crate boundaries, PC/QEMU test vectors (ZIP-374 + FROST + RedPallas), air-gapped QR protocol, and milestone-gated ZCG budget proposal.
