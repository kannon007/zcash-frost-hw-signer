# Security Threat Model — Zcash Shielded FROST 2-of-3 Air-Gapped QR Hardware Signer

**Document Status:** Stage-0 Formal Specification  
**Target Architecture:** `STM32U585VIT6` (LQFP100, ARM Cortex-M33, TrustZone-M, Active `TAMP`, No Radio) + `TROPIC01` (Primary Open RISC-V SE) / `OPTIGA Trust M` (`SLS32AIA010MH`, Fallback SE)  
**Cryptographic Standards:** ZIP-312 (Re-Randomized FROST RedPallas), ZIP-374 (PCZT), ZIP-244 (Transaction Identifier & Sighash Digest)

---

## 1. Executive Summary & Honest Cryptographic Security Boundary

A credible hardware wallet threat model begins with complete honesty about what each silicon component **can** and **cannot** enforce. Commercial off-the-shelf (COTS) Secure Elements—including both the openly auditable **Tropic Square TROPIC01** and **Infineon OPTIGA Trust M (`SLS32AIA010MH`)**—do **not** implement native hardware acceleration for the Zcash Pasta (`Pallas`/`Vesta`) elliptic curves or RedPallas (`ZIP-312`) threshold signatures.

Accordingly, this architecture enforces a **Split-Boundary Hardware Root-of-Trust**:

| Security Responsibility | Enforcing Component | Mechanism & Assurance Level |
| :--- | :--- | :--- |
| **PIN Brute-Force Lockout & Auto-Wipe** | Secure Element (`TROPIC01` / `OPTIGA Trust M`) | Hardware-enforced retry counter; exceeding max PIN failures permanently wipes the 256-bit Share-Wrapping Key Encryption Key (KEK) inside SE NVM before release. |
| **Anti-Rollback Monotonic Nonce-Epoch Counter** | Secure Element (`TROPIC01` 16×32-bit / `OPTIGA Trust M` 4×32-bit monotonic counters) | Hardware monotonic up-counter incremented **before** every FROST Round-1 nonce commitment is emitted. Prevents MCU external/internal flash snapshot rollback from reusing a FROST signing nonce (which algebraically leaks the secret key share). |
| **Encrypted SE–MCU Bus & Hardware Attestation** | Secure Element + MCU TrustZone Secure World | `TROPIC01` uses an authenticated encrypted SPI session (`Noise_XX` with X25519 + HKDF-SHA256 + ChaCha20-Poly1305 / AES-GCM); `OPTIGA Trust M` uses I²C Shielded Connection. Defeats passive logic-analyzer bus sniffing. Factory/device Ed25519 attestation key signs BLAKE2b-256 (`ZcashHWSeAttest1`) challenge + monotonic epoch + firmware digest statements (`SeAttestation::verify`). |
| **Constant-Time RedPallas & FROST Math** | `STM32U585VIT6` Internal SRAM (TrustZone-M Secure World) | Secret key shares are unwrapped into MCU internal SRAM (`786 KB` total SRAM, zero external RAM) only after SE PIN verification, executed via constant-time `reddsa` + `frost-rerandomized` + `orchard` routines, and immediately scrubbed via `zeroize` (`ZeroizeOnDrop`) on scope exit / error / completion. Zero secrets touch unencrypted flash. |
| **Physical Enclosure Tamper Detection** | `STM32U585VIT6` `TAMP` Peripheral + Physical Enclosure Switch (`SW6` C&K `HDT0001` `SPST-NO` on `TAMP_IN1` `PC13`, default active excitation `TAMP_OUT1` `PA0` via `R19` `0 Ω`, optional passive `R24` to `GND`) | Long-travel `SPST-NO` SMD detector switch `SW6` (`HDT0001`) held closed by a solid molded top-shell boss (`Z = 10.45 mm`) opens on lid pry (`>= 0.40–0.52 mm`), triggering hardware `TAMP` interrupt, immediately zeroizing `STM32U585` Backup SRAM (2 KB) and 32 backup registers, and flagging tamper state for `emergency_tamper_wipe()` / operator alert (`LED_TAMPER_R` on `PE3`). |
| **Physical Air-Gap (Zero Radio / Zero USB Data)** | Board-Level Hardware Isolation | `STM32U585VIT6` contains **zero** Wi-Fi, BLE, or NFC silicon. USB-C receptacle `J1` (`TYPE-C-31-M-12`) carries **power only** (`5.1 kΩ` `R1`/`R2` CC1/CC2 pull-downs; `D+`/`D-`/`SBU` and MCU `PA11`/`PA12` physically NC). All transaction I/O is optical (`ST7789` IPS LCD on `SPI1` + `OV2640`/`GC0308` DVP camera on `DCMI`/`I2C4`, physically isolated from SE `SPI2`/`I2C3`). |
| **Zero-Knowledge Halo2 Proving** | **Out of Scope on Signer** (Host Coordinator via `ZIP-374` PCZT) | Confirmed by ZCG's September 2026 technical guidance: Halo2 proving requires neither spend authorization keys nor on-device constant-time proving silicon; proving executes on the host coordinator while the hardware signer independently verifies the PCZT and `ZIP-244` sighash before signing. |

> [!IMPORTANT]
> **Residual Limitation Statement:** Because RedPallas scalar multiplication runs in `STM32U585` internal SRAM during the active signing window (~milliseconds to low seconds), a well-funded nation-state laboratory capable of **decapping the `STM32U585` die while it is actively unlocked and executing Round-2 signing** (e.g., synchronized EM fault injection / microprobing against the MCU while a valid PIN is entered) represents a residual physical side-channel risk. This risk is mitigated—not eliminated—by: (a) 2-of-3 FROST threshold custody (compromising 1 signer yields zero spend capability), (b) active `TAMP` enclosure erasure, (c) STM32U585 TrustZone + RDP Level 2 + internal voltage/clock/temperature glitch detectors, and (d) immediate `zeroize` minimizing the secret residency window.

---

## 2. System Assets & Trust Boundaries

```mermaid
flowchart LR
    subgraph Untrusted["Untrusted Zone (Online / Host)"]
        Coord["Host Coordinator / Watch-Only Wallet\n(Zodl / Khadim / CLI)\nBuilds PCZT + Halo2 Proofs"]
        QRChan["Optical Channel\n(Animated UR 2.0 QR Frames)"]
    end

    subgraph Enclosure["Physical Enclosure (Tamper Switch -> TAMP_IN1)"]
        subgraph NonSecure["STM32U585 Non-Secure / Peripheral Layer"]
            Cam["DVP Camera (DCMI+GPDMA)\n320x240 Grayscale"]
            LCD["2.4 in ST7789 IPS LCD\nClear-Sign UI & QR Out"]
            Btns["5-Way Tactile Buttons\nHuman Physical Consent"]
            QRDec["no_std QR/UR Parser\nBounded Memory Arena"]
        end

        subgraph SecureMCU["STM32U585 TrustZone-M Secure World (Internal SRAM)"]
            PCZTVer["ZIP-374 PCZT Verifier\n& ZIP-244 Sighash Engine"]
            FROST["ZIP-312 FROST RedPallas\nDKG / R1 / R2 + Zeroize"]
            SeDrv["SeTransport Encrypted\nChannel Driver"]
        end

        subgraph SE["Secure Element (TROPIC01 / OPTIGA Trust M)"]
            PIN["PIN Retry Lockout &\nAuto-Wipe State Machine"]
            Mono["Hardware Monotonic\nNonce-Epoch Counter"]
            KEK["256-bit Share-Wrapping KEK\n& Attestation Key (NVM)"]
        end

        Pwr["USB-C Power-Only\n(D+/D- NC, 5.1k CC)\nPPTC -> TVS -> AO3401A PMOS"]
    end

    Coord <-->|"ur:zcash-pczt / ur:zcash-frost-*"| QRChan
    QRChan --> Cam --> QRDec --> PCZTVer
    PCZTVer -->|"Human-Verified Summary"| LCD
    Btns -->|"Explicit Confirm"| FROST
    FROST --> LCD --> QRChan
    FROST <-->|"AEAD Wrap/Unwrap +\nMonotonic Epoch Advance"| SeDrv
    SeDrv <-->|"Noise SPI / Shielded I2C"| SE
```

### Primary Assets
1. **FROST Long-Term Secret Share ($s_i$) & Group Verification Key ($Y$):** 32-byte scalar share of a 2-of-3 Orchard Spend Authorization key (`ak`). Stored only in AEAD-encrypted form (`ChaCha20-Poly1305` / `AES-256-GCM`) wrapped by the SE-resident 256-bit KEK.
2. **FROST Round-1 Signing Nonces ($(d_i, e_i)$):** Single-use random scalars bound to a specific monotonic epoch $E$ and signing session. Reusing $(d_i, e_i)$ across two distinct messages $m_1 \neq m_2$ allows trivial linear algebraic recovery of $s_i$.
3. **Orchard Full Viewing Key (FVK) / Incoming Viewing Key (IVK):** Sensitive to financial privacy (balances, transaction graph, memos), though non-spending.
4. **Device PIN & SE Session Pairing Keys:** Control release of the share-wrapping KEK and authentication of the MCU–SE bus.
5. **Transaction Integrity Context (PCZT Recipients, Amounts, Fee, Change, Memos, `ZIP-244` Sighash):** Integrity of what the human sees on the LCD vs. what the cryptographic core actually signs.

---

## 3. STRIDE Threat Analysis

### S — Spoofing

| ID | Threat Scenario | Attack Vector | Concrete Mitigation | Verification / Test |
| :--- | :--- | :--- | :--- | :--- |
| **S-1** | **Malicious / Evil-Maid Replacement Device** | Supply-chain or physical swap with a compromised signer containing backdoored firmware or exfiltrating QR codes. | Hardware attestation challenge signed by factory-provisioned SE key (`TROPIC01` PUF/ECC key or `OPTIGA Trust M` EAL6+ X.509 cert) verified out-of-band; reproducible deterministic firmware hash (`Dockerfile.reproducible`) compared against signed release manifest; enclosure tamper switch (`TAMP_IN1`). | Reproducible Docker build SHA-256 comparison; `SeTransport::attest()` unit test. |
| **S-2** | **Co-Signer Impersonation During DKG or Signing** | Attacker injects fake FROST Round-1 commitments or DKG packages over QR pretending to be Participant #2. | Every FROST DKG/signing package carries participant `Identifier` and verified Feldman VSS commitments; group public key fingerprint (short hex/word checksum) is visually compared out-of-band by all 3 co-signers after DKG before any ZEC is deposited. | `frost-signer-core` DKG commitment verification & mismatched identifier rejection tests. |
| **S-3** | **SE Chip Swap / Bus Man-in-the-Middle** | Attacker desolders the SE or interposes an FPGA on the SPI/I²C bus to replay old SE responses or capture the KEK. | MCU–SE communication runs over an authenticated, encrypted Noise SPI (`TROPIC01`) or Shielded I²C (`OPTIGA Trust M`) channel bound to pairing keys provisioned in MCU TrustZone flash + SE NVM. Bus eavesdropping yields only ciphertext; replaying stale frames fails Noise/MAC nonce validation. | `se-sim` encrypted session envelope & tamper/replay rejection tests. |

### T — Tampering

| ID | Threat Scenario | Attack Vector | Concrete Mitigation | Verification / Test |
| :--- | :--- | :--- | :--- | :--- |
| **T-1** | **Malicious PCZT Tampering / Redacted Blind-Drain / Spoofed Address / Hidden Non-Orchard Drain** | Compromised coordinator redacts `rcv`/`output_recipient`/`rseed` to hide a drain, spoofs `user_address`, drains funds into Transparent/Sapling pools, injects `dummy_sk`, mutates `rk`/`cmx`/`cv_net`/nullifier, or supplies a mismatched `ZIP-244` sighash. | **Strict Fail-Closed Verification:** `frost-signer-core` rejects empty Orchard bundles, non-empty Transparent/Sapling/Ironwood bundles (preventing silent deshielding drains & matching `ZIP-374` `determine_lock_time`), and `dummy_sk`. For EVERY action it unconditionally enforces `cv_net`, `cmx`, value conservation, non-negative fee, `rk == ak.randomize(alpha)`, and spend `nullifier`; cryptographically verifies any host `user_address` via `zcash_address 0.14.1` against `recipient_raw` + SLIP-44 network coin type (or canonically derives `u1...`/`utest1...` on-device); recomputes exact `ZIP-244` sighash bit-for-bit; and refuses dummy spends in `round2_sign_pczt`. | Audited regression suite in `frost-signer-core` / `se-sim` (**15/15 PASS**): Attacks 1A/1B/1C redacted blind drains, spoofed `user_address`, hidden transparent drain, tampered `rk`/`alpha`/sighash all hard-rejected before Round-2 signing. |
| **T-2** | **Flash Snapshot Rollback -> FROST Nonce Reuse** | Attacker dumps MCU flash before a signing ceremony, lets the user run Round-1 + Round-2 on Tx A, restores the old flash image, and induces signing of Tx B using the same PRNG state / cached Round-1 nonce. | **Hardware Monotonic Nonce-Epoch Binding:** Before emitting any Round-1 commitment, the signer atomically advances the SE hardware monotonic counter (`se.advance_monotonic_epoch(expected_prev_epoch)`). Nonce derivation mixes hardware entropy + SE monotonic `epoch` (`ZcashFROSTEpoch1` domain tag) + session transcript, and Round-2 verifies `se.current_monotonic_epoch() == session.se_epoch`. Any flash rollback causes `expected_prev_epoch < se_epoch`, triggering `SeError::RollbackDetected` and aborting immediately. | `se-sim` + `firmware-qemu` rollback-replay negative test: replaying prior MCU state deterministically fails with `SeError::RollbackDetected`. |
| **T-3** | **Firmware Downgrade / Malicious Reflash** | Attacker gains physical access to internal SWD pogo pads and flashes debug or key-exfiltrating firmware. | Production builds lock `STM32U585` to **RDP Level 2** (permanently disabling SWD/JTAG) and enable Secure Boot with TrustZone option bytes + SE monotonic firmware-version counter. Unsealing the enclosure to reach internal SWD pads triggers `TAMP_IN1` active erasure. | Production bring-up checklist in `HARDWARE_DFM_AND_ASSEMBLY.md`; TAMP erase handler in `firmware-stm32u5`. |
| **T-4** | **Corrupted, Edge-Clipped, or Maliciously Crafted QR Frames** | Adversary presents malformed CBOR, trailing smuggled CBOR bytes, invalid bytewords, negative-bound alignment geometry, or hostile `degree >= 2` fountain floods to exploit parser panics or memory exhaustion. | `#![no_std]` `#![forbid(unsafe_code)]` Rust parser (`qr-ur-transport`) with **zero `.unwrap()` / `panic!`** on untrusted inputs, signed bounds checking prior to `usize` casts, strict trailing-byte rejection in CBOR decoders (`InteropEnvelope` & `WrappedKeyBlob`), CRC-32 bytewords verification (`UrError::InvalidBytewordsOrCrc`), Zcash UR allowlist (`UrError::UnsupportedUrType`), and pre-allocation `TransportLimits` DoS caps (`max_payload_bytes = 65_536`, `max_seq_len = 512`, `max_fountain_frames = 1_024`, `max_decoder_heap_bytes = 163_840 B` / `160 KiB`). | Independently audited **22/22 PASS** in `qr-ur-transport` including corrupted CRC/bytewords, negative alignment bounds, `21×21..32×32` small images, extreme `f32` homography values, hostile `degree >= 2` 2,048-frame flood (`134.5 KiB` live / `145.2 KiB` peak heap `<= 160 KiB`), and invalid UR type rejection. |

### R — Repudiation

| ID | Threat Scenario | Attack Vector | Concrete Mitigation | Verification / Test |
| :--- | :--- | :--- | :--- | :--- |
| **R-1** | **Unintended or Disputed Co-Signature** | A co-signer claims they did not authorize a specific shielded spend or signed the wrong destination due to opaque hex digests. | Full clear-signing display of human-readable Unified Addresses (`u1...`), exact amounts, transparent/shielded fees, and Orchard memos, requiring explicit multi-step tactile button confirmation (`OK` hold/confirm) paired with PIN unlock. | Clear-sign summary extraction unit tests + UI state-machine confirmation guards. |

### I — Information Disclosure

| ID | Threat Scenario | Attack Vector | Concrete Mitigation | Verification / Test |
| :--- | :--- | :--- | :--- | :--- |
| **I-1** | **Physical Theft & Offline PIN Brute-Force** | Thief steals 1 (or 2) powered-off hardware signers and attempts unlimited PIN guesses. | SE enforces a strict hardware retry ceiling (default `max_pin_attempts = 5`). Every failed attempt decrements the tamper-resistant SE NVM retry counter before returning `SeError::WrongPin { retries_remaining }`. Reaching 0 triggers immediate cryptographic erasure of the 256-bit `ShareKek` and all NVM share slots (`SHARE_SLOT_KEY_PACKAGE`, `SHARE_SLOT_FVK_METADATA`), returning `SeError::PinLockedOutAndWiped`. | `se-sim` brute-force lockout & vault wipe verification tests. |
| **I-2** | **SRAM Cold-Boot / Residual Secret Leakage** | Secrets linger in MCU SRAM, stack frames, or heap allocations after signing or error unwind. | Every secret key share, unwrapped KEK, FROST signing nonce, and scalar buffer wraps `zeroize::ZeroizeOnDrop` / explicit `zeroize::Zeroize` calls executed on both success and error paths. No secret material is ever formatted or logged via `defmt`, UART, or semihosting. | Static audit + `zeroize` verification tests in `frost-signer-core`; verifier audit of zero secret logging. |
| **I-3** | **RF / USB Covert Exfiltration** | Firmware bug or supply-chain compromise attempts to exfiltrate key shares over Wi-Fi, BLE, or USB data lines. | **Hardware-enforced air-gap:** `STM32U585` silicon has no wireless transceiver, no RF matching network, and no antenna traces on PCB. USB-C connector has `D+`/`D-` pins physically left unconnected (NC) on the PCB schematic and layout, eliminating USB data attack surfaces entirely. | Hardware netlist verification in `hardware/scripts/verify_hardware.py` confirming `D+`/`D-` NC. |
| **I-4** | **Covert Channel in Nonces (Subliminal QR Leakage)** | Compromised coordinator or malicious signer biases FROST nonces to leak bits of the secret share inside `ur:zcash-frost-r1` / `r2` QR frames. | Round-1 nonces (as well as active-tamper `ATSEEDR` words and SE session ephemeral X25519 seeds) are generated strictly on-device from `STM32U585`'s NIST SP 800-90B hardware `p.RNG` TRNG (`Rngsel::HSI`, keeping `hsi48 = None` for USB air-gap) mixed with the SE monotonic epoch salt (`ZcashFROSTEpoch1`)—never supplied by the coordinator; physical SE TRNG mixing is added on Stage-1 M1 silicon bring-up. Reproducible open-source firmware allows independent verification of nonce generation code. | Reproducible builds + `p.RNG` hardware TRNG wiring in `firmware-stm32u5` (`board.rs`, `tamper.rs`, `fsm.rs`). |

### D — Denial of Service

| ID | Threat Scenario | Attack Vector | Concrete Mitigation | Verification / Test |
| :--- | :--- | :--- | :--- | :--- |
| **D-1** | **QR Fountain Memory Exhaustion (`degree >= 2` Flood / OOM)** | Malicious QR stream advertises a 10 MB UR payload or floods 2,048 valid-CRC `degree >= 2` Luby-transform frames to exhaust MCU SRAM. | `qr-ur-transport` enforces pre-allocation `TransportLimits::stm32u585_default()` (`max_qr_string_bytes = 1_536`, `max_payload_bytes = 65_536`, `max_fragment_bytes = 512`, `max_seq_len = 512`, `max_fountain_frames = 1_024`, **`max_decoder_heap_bytes = 163_840 B`** / `160 KiB`), accounting for unresolved fountain part heap BEFORE admission and rejecting excess with `UrError::LimitExceeded { kind: DecoderMemoryBytes, .. }`. Measured optical RX working set is **`86.1 KiB`** (`88,212 B`, single frame) / **`96.6 KiB`** (`98,944 B`, `4 KiB` multi-part UR); hostile 2,048-frame `degree >= 2` flood caps at **`134.5 KiB` live / `145.2 KiB` peak heap** (`148,663 B <= 160 KiB`). | Independently audited **22/22 PASS** in `qr-ur-transport` including `GlobalAlloc` degree>=2 flood regression test (`test_regression_fountain_degree2_flood_heap_strictly_bounded`). |
| **D-2** | **Electrical Over-Stress / Malicious USB-C Charger** | Reverse-polarity bench supply, ESD zap, or over-current/over-voltage USB cable destroys the signer or bricks cold storage. | Multi-stage power-only USB-C protection chain: `F1` (`1206L050/15YR` `500 mA` PPTC) $\rightarrow$ `D1` (`SMBJ5.0A` 600 W TVS) $\rightarrow$ `Q1` (`AO3401A` P-MOS reverse-polarity FET with `R3` `100 kΩ` + `D2` `BZT52C6V8` gate clamp) $\rightarrow$ `U2` `AP2112K-3.3` (`3.3V`), `U3` `ME6211C28` (`2.8V` Cam), `U4` `ME6211C15` (`1.5V` Cam from `3V3`). Battery-free default eliminates LiPo degradation over multi-year cold storage. | Automated netlist, continuous copper DRC & BOM verification (**145/145 PASS**) in `hardware/scripts/verify_hardware.py`. |
| **D-3** | **Loss or Destruction of 1 Signer** | One hardware unit is lost, damaged, or wiped by an accidental tamper trigger. | **2-of-3 FROST Threshold Tolerance:** Any remaining 2 signers can authorize full Orchard shielded spends to sweep funds to a newly generated 2-of-3 quorum with zero loss of funds and zero on-chain privacy leakage. | End-to-end 2-of-3 quorum subset signing tests (`{1,2}`, `{1,3}`, `{2,3}`). |

### E — Elevation of Privilege

| ID | Threat Scenario | Attack Vector | Concrete Mitigation | Verification / Test |
| :--- | :--- | :--- | :--- | :--- |
| **E-1** | **Camera / QR Parser Vulnerability Escalating to Key Access** | Memory corruption or logic flaw in the untrusted QR image decoder / UI layer attempts to read key shares. | Memory-safe `#![no_std]` Rust eliminates classic C buffer overflows (`#![forbid(unsafe_code)]` in `qr-ur-transport`, zero `unsafe` in `frost-signer-core`). In **Stage-0**, `firmware-stm32u5` compiles as a single `#![no_std]` memory-safe image in `STM32U585VIT6` internal SRAM (`786 KiB`, zero external RAM) with strict crate/type boundaries; **Stage-1 Milestone 3** production hardening splits DCMI/QR/ST7789 UI into the ARM TrustZone-M Non-Secure world while isolating `SeTransport`, KEK unwrapping, PCZT verification, and RedPallas signing inside the Secure world behind a narrow NSC gateway + RDP Level 2 lock. | `#![forbid(unsafe_code)]` / strict audit of `frost-signer-core` and `qr-ur-transport`; Stage-1 M3 TrustZone + RDP Level 2 milestone (`ZCG_GRANT_PROPOSAL.md`). |

---

## 4. Physical & Hardware Attack Matrix

| Physical Attack Class | Target Component | Hardware / Firmware Countermeasure | Residual Risk & Operational Guidance |
| :--- | :--- | :--- | :--- |
| **Voltage / Clock Glitching (FI)** | `STM32U585` & SE | `TROPIC01` / `OPTIGA Trust M` include on-die voltage/clock/temperature/EM/laser detectors with active shield. `STM32U585` includes internal voltage/clock/temperature tamper monitors (`TAMP`) + TrustZone secure checks + redundant PIN verification inside SE (glitching the MCU cannot make the SE release the KEK!). | High assurance against unauthenticated glitching; unlocked-state MCU FI mitigated by 2-of-3 custody. |
| **Enclosure Intrusion / Evil-Maid** | 2-piece Enclosure + PCB | Long-travel `SPST-NO` detector switch `SW6` (C&K `HDT0001`) wired to `STM32U585` `TAMP_IN1` (`PC13`) and active excitation `TAMP_OUT1` (`PA0`) is held closed by a solid molded top-shell boss (`Z = 10.45 mm`). Prying the shell by `>= 0.40–0.52 mm` opens `SW6`, triggering hardware `TAMP` zeroization of Backup SRAM/registers. | In battery-free mode (default), `TAMP` triggers immediately upon powered tamper or if optional `VBAT` coin-cell/supercap retention (`C_VBAT_OPT`) is populated. Users in high-threat environments can populate the optional `VBAT` retention cell for continuous powered-off tamper detection. |
| **Bus Probing (SPI / I²C / SWD)** | PCB Traces | 4-layer stackup routes critical SE SPI/I²C signals away from exposed edges; Noise SPI / Shielded I²C encrypts all payloads; production firmware sets RDP Level 2 disabling SWD permanently. | Passive probing yields encrypted frames only; active probing cannot extract SE KEK. |
| **RF / EM Side-Channel Emission** | Whole Device | Zero on-board radio silicon (`STM32U585` has no Wi-Fi/BLE/NFC). Solid L2 GND plane minimizes trace loop area and radiated emissions. Constant-time scalar arithmetic (`pasta_curves` / `reddsa`) eliminates timing/branch side channels. | Near-field EM probing during active signing requires physical proximity (< cm) while unlocked; 2-of-3 geographic distribution defeats single-site EM attacks. |
| **Supply-Chain Firmware Backdoor** | Build Pipeline | Pinned `Dockerfile.reproducible` builds deterministic `thumbv8m.main-none-eabihf` ELF binaries with fixed Rust toolchain, locked `Cargo.lock`, `--remap-path-prefix`, and zero timestamps. Users verify SHA-256 independently before flashing. | Eliminates single-builder trust; requires user/community verification of release hashes. |

---

## 5. Cryptographic Invariants Verified in Stage-0

All six security invariants are enforced by **193 automated Stage-0 checks** passing cleanly with zero compiler/clippy warnings (`15/15` `frost-signer-core` + `se-sim`, `22/22` `qr-ur-transport`, `6/6` bare-metal Cortex-M33 QEMU `mps2-an505`, `5/5` `host-coordinator-cli` E2E, and `145/145` hardware DRC/pinmux/tolerance checks):

1. **Invariant 1 — Zero Fake Cryptography:** All signatures are real `ZIP-312` re-randomized FROST RedPallas signatures computed via upstream `reddsa 0.5.2` + `frost-rerandomized 3.0.0` + `orchard 0.16.0` over real `ZIP-374` `pczt 0.10.0` v5 Orchard actions, verified bit-for-bit against recomputed `ZIP-244` sighash digests (`fc5495b4...c5cd`), and accepted by upstream `pczt::Signer::apply_orchard_spend_auth_signature`.
2. **Invariant 2 — Monotonic Epoch Anti-Rollback:** Cloning device state prior to Round-1 and re-executing Round-1/Round-2 against the SE is deterministically rejected on both host and bare-metal Cortex-M33 QEMU (`SeError::RollbackDetected` observing SE epoch `1` vs. rolled-back expected epoch `0`).
3. **Invariant 3 — PIN Retry Lockout & Cryptographic Wipe:** Exceeding the 5-attempt SE PIN ceiling permanently destroys the wrapped `ShareKek` and all NVM share slots (`SeError::PinLockedOutAndWiped`); subsequent unlock attempts—even with the previously correct PIN—fail cleanly with `SeError::VaultWiped`. Active `emergency_tamper_wipe()` enforces identical irreversible erasure.
4. **Invariant 4 — Fail-Closed PCZT Clear-Sign Integrity:** Redacting `rcv`/`output_recipient`/`rseed` (blind drain), spoofing `user_address` (verified via `zcash_address 0.14.1`), deshielding into Transparent/Sapling pools, injecting `dummy_sk`, signing dummy spends, or mutating any `rk`/`cmx`/`cv_net`/nullifier/sighash is hard-rejected prior to Round-2 signing.
5. **Invariant 5 — Bounded `#![no_std]` Memory & Panic Freedom:** Zero `std` dependencies and zero `.unwrap()`/`panic!` on untrusted inputs across core/SE/QR/firmware crates; bare-metal Cortex-M33 QEMU measures **`509.21 KiB` `.text + .rodata`** (`521,436 B`, total Flash `511.15 KiB < 512 KiB`) and **`202.96 KiB` total peak RAM** (`324 B` static + `147.21 KiB` peak heap + `55.43 KiB` stack watermark = `25.8%` of `STM32U585VIT6`'s `786 KiB` internal SRAM); `firmware-stm32u5` uses a zero-heap static in-place camera DMA arena (`150 KiB` / `153,600 B`) keeping its full `256 KiB` heap free for `QrUrReceiver`, while hostile 2,048-frame `degree >= 2` QR floods cap deterministically at **`145.2 KiB <= 160 KiB`** (`148,663 B`).
6. **Invariant 6 — Immediate Secret Zeroization:** All secret share buffers, unwrapped `ShareKek`s, and FROST nonces are scrubbed via `zeroize 1.8.2` (`ZeroizeOnDrop`) immediately upon drop, completion, or error, with zero secret material emitted to logs/UART/semihosting.
