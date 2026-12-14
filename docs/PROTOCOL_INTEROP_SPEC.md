# Air-Gapped QR & Interoperable FROST Co-Signing Protocol Specification

**Document Status:** Stage-0 Protocol RFC  
**Standards Alignment:** Blockchain Commons UR 2.0 (BCR-2020-005), ZIP-374 (PCZT), ZIP-312 (Re-Randomized FROST RedPallas), ZIP-244 (Sighash), ZCG `#490` (Khadim Interoperable FROST Co-Signing for Shielded ZEC)

---

## 1. Scope & Interoperability Goals

This specification defines the complete optical wire protocol, finite state machine, error taxonomy, and deterministic serialization formats used between:
- **Air-Gapped Hardware Signers** (this project: `STM32U585` + `TROPIC01` / `OPTIGA Trust M` running `#![no_std]` Rust firmware), and
- **Online Watch-Only Coordinators** (e.g., `host-coordinator-cli`, Khadim `frost-zec` ZCG `#490` coordinators, Zodl / Zafe / Zkool / Konclave software vaults).

### Design Goals
1. **Drop-in `ur:zcash-pczt` Compatibility:** Support standard `ZIP-374` Partially Created Zcash Transactions encapsulated in Blockchain Commons UR 2.0 animated QR codes, matching the established `ur:zcash-pczt` ecosystem convention (Zodl + Keystone).
2. **Native 2-of-3 FROST Multi-Round Co-Signing over Air-Gapped QR:** Define compact, self-describing UR types for Distributed Key Generation (`ur:zcash-frost-dkg`), Round-1 commitments (`ur:zcash-frost-r1`), Round-2 randomized signature shares (`ur:zcash-frost-r2`), and Full Viewing Key export (`ur:zcash-fvk`).
3. **Host-Side Proving Only:** Following `ZIP-374` role separation and ZCG's September 2026 technical direction, Halo2 ZK proving runs strictly on the online coordinator (`Prover` role). Hardware signers implement the `Signer` + independent `Verifier` roles only.
4. **Deterministic Embedded Framing:** Strict payload size limits, CRC-32 integrity checks per QR frame, Luby-transform fountain coding for drop/out-of-order resilience on low-cost `320×240` DVP cameras, and bounded memory usage (`< 120 KB` working set including camera framebuffer).

---

## 2. Transport Layer: Animated UR 2.0 over Optical QR

### 2.1 Optical Physical Parameters
- **Display Output (Signer $\rightarrow$ Coordinator):** 2.4" ST7789 IPS LCD (`240×320` RGB565 on dedicated `SPI1`), rendering high-contrast square QR codes via `qrcodegen-no-heap` zero-framebuffer RGB565 scanline streaming (`render_rgb565_scanline`) with $\ge 4$-module quiet zone at `4–8 fps`.
- **Camera Input (Coordinator $\rightarrow$ Signer):** `OV2640` / `GC0308` CMOS sensor capturing `320×240` (QVGA) 8-bit grayscale frames via `STM32U585VIT6` `DCMI` + `GPDMA` (`76,800` bytes per frame), decoded by our pure-Rust `#![no_std]` `#![forbid(unsafe_code)]` ISO/IEC 18004 pixel QR decoder (`8×8` local adaptive thresholding + Otsu fallback $\rightarrow$ `1:1:3:1:1` finder & inner `1:1:1` alignment detection $\rightarrow$ `3×3` projective homography $\rightarrow$ `BCH(15,5)`/`Golay(18,6)` $\rightarrow$ stack-only `GF(256)` Berlekamp-Massey/Chien/Forney Reed-Solomon correction).
- **QR Code Profile:** Default encoder fragment size `max_fragment_bytes = 120` emits compact uppercase Alphanumeric QR Versions 6–10 (`41×41` to `57×57` modules, encoder supports up to V20 `97×97` zero-heap on stack).
- **Measured Optical RAM Footprint (`qr-ur-transport/tests/memory_budget.rs`):**
  - Single `320×240` pixel QR decode: `76,800 B` framebuffer + `11,412 B` peak decoder heap = **`88,212 B` (`86.1 KiB`)** (`< 120 KiB` cap).
  - Full `4 KiB` multi-part UR optical reception: `76,800 B` framebuffer + `22,144 B` peak heap = **`98,944 B` (`96.6 KiB`)**.
  - Hostile 2,048-frame `degree >= 2` fountain flood: capped deterministically at **`134.5 KiB` (`137,744 B`) live / `145.2 KiB` (`148,663 B`) peak heap** (`<= 160 KiB` `max_decoder_heap_bytes` cap).

### 2.2 UR 2.0 Grammar, CBOR Framing & Fountain Coding
Payloads are encoded using Blockchain Commons **UR 2.0** (`BCR-2020-005` / `BCR-2020-012` via `ur 0.5.2` + `minicbor 2.3.1`, rendered uppercase in QR Alphanumeric mode for 11 bits per 2 characters):

- **Single-part UR:**
  ```text
  UR:<TYPE>/<BYTEWORDS_CBOR_BODY_WITH_CRC32>
  ```
- **Multi-part Fountain UR (Luby Transform):**
  ```text
  UR:<TYPE>/<SEQ_NUM>-<SEQ_LEN>/<BYTEWORDS_CBOR_PART_WITH_CRC32>
  ```

Top-level UR bodies follow the Keystone Zcash CBOR map format `map(1) { 1: bstr(payload) }` (decoders also accept raw CBOR `bstr` with zero trailing unparsed bytes permitted to prevent smuggling). Each multi-part fountain fragment wraps the BCR-2020-005 CBOR 5-element array (`seqNum`, `seqLen`, `messageLen`, `checksum`, `data`).

### 2.3 Bounded Memory & Anti-DoS Limits (`TransportLimits`)
To guarantee panic-free execution inside `STM32U585VIT6`'s `786 KB` internal SRAM, `UrFountainDecoder` validates every untrusted frame against `TransportLimits::stm32u585_default()` **before** allocating fountain matrices (a tighter `TransportLimits::strict_32k()` profile is also provided):

| Parameter (`TransportLimits`) | Default Value (`stm32u585_default`) | Purpose & DoS Defense |
| :--- | :---: | :--- |
| `max_qr_string_bytes` | **`1,536 B`** | Caps raw ASCII UR string accepted from a single QR code |
| `max_payload_bytes` | **`65,536 B`** (`64 KiB`) | Matches `frost_signer_core::interop::MAX_ENVELOPE_BYTES`; blocks multi-MB OOM headers |
| `max_fragment_bytes` | **`512 B`** *(encoder default `120 B`)* | Caps single fountain fragment size for reliable `320×240` QVGA scanning |
| `max_seq_len` | **`512`** | Caps declared systematic part count $K$ before fountain state allocation |
| `max_fountain_frames` | **`1,024`** | Caps total frames accepted per decode session to prevent infinite-flood CPU/RAM exhaustion |
| `max_decoder_heap_bytes` | **`163,840 B`** (`160 KiB`; `98,304 B` in `strict_32k()`) | Conservative per-frame fountain heap accounting (`LimitKind::DecoderMemoryBytes`) defeating hostile `degree >= 2` fountain memory exhaustion floods BEFORE admitting parts |
| Frame Integrity | Bytewords CRC-32 + session match | Rejects corrupted frames (`UrError::InvalidBytewordsOrCrc`) and mismatched sessions (`UrError::SessionMismatch`) |

---

## 3. Registered UR Types & Khadim `#490`-Aligned Payload Schemas

All structured co-signing payloads carried inside `ur:zcash-*` use deterministic `minicbor 2.3.1` encoding via `frost_signer_core::interop::InteropEnvelope` (aligned with Khadim `ZCG #490` `frost-zec` Orchard FROST v1):

| UR Type String (`UrType`) | Nested CBOR Tag | Direction | `InteropPayload` Variant(s) | Description |
| :--- | :---: | :--- | :--- | :--- |
| `ur:zcash-pczt` | `49202` | Coordinator $\leftrightarrow$ Signer | `InteropPayload::Pczt` (`PcztEnvelope`) | Encapsulates a `ZIP-374` PCZT binary (`session_id: [u8; 16]`, `pczt_bytes: Vec<u8>`) for independent Orchard verification, `ZIP-244` sighash recomputation, and Clear-Sign review. |
| `ur:zcash-frost-dkg` | `49203` | Bidirectional | `DkgRound1` (`DkgRound1Envelope`) & `DkgRound2` (`DkgRound2Envelope`) | Carries 2-of-3 DKG Round-1 Feldman VSS broadcast commitments (`participant_id`, `min_signers`, `max_signers`, `package_bytes`) and Round-2 pairwise share packages (`sender_id`, `recipient_id`, `package_bytes`). |
| `ur:zcash-frost-r1` | `49204` | Bidirectional | `SigningRound1` (`SigningRound1Envelope`) | Carries Round-1 `SigningCommitments` bound to `session_id: [u8; 16]`, `participant_id: u16`, `sighash: [u8; 32]`, `action_index: u32`, `se_epoch: u64`, and `commitments_bytes`. |
| `ur:zcash-frost-r2` | `49205` | Signer $\rightarrow$ Coordinator | `SigningRound2` (`SigningRound2Envelope`) | Carries `ZIP-312` re-randomized RedPallas `SignatureShare` bound to `session_id`, `participant_id`, `sighash`, `action_index`, `se_epoch`, `randomizer_bytes: [u8; 32]`, and `signature_share_bytes`. |
| `ur:zcash-fvk` | `49206` | Signer $\rightarrow$ Coordinator | `ViewingKeyExport` (`FvkExportEnvelope`) | Exports Orchard Group Full Viewing Key (`participant_id`, `threshold`, `total_signers`, `ak_bytes: [u8; 32]`, `nk_bytes: [u8; 32]`, `rivk_bytes: [u8; 32]`, `fvk_bytes: [u8; 96]`) for watch-only wallet sync. |

### 3.1 `InteropEnvelope` Versioning & Integrity Tagging
Every CBOR envelope (`frost_signer_core::interop::InteropEnvelope`) encodes four indexed CBOR fields (`#[n(0)]..#[n(3)]`):
- **`version`** (`#[n(0)] u16`): Pinned to `INTEROP_PROTOCOL_VERSION = 1`.
- **`protocol_tag`** (`#[n(1)] String`): Pinned to `INTEROP_PROTOCOL_TAG = "zcash-frost-orchard-v1"` (ciphersuite `FROST-RedPallas-BLAKE2b-512`).
- **`payload`** (`#[n(2)] InteropPayload`): Tagged union of the 6 payload structs above (`#[n(0)]..#[n(5)]`).
- **`checksum`** (`#[n(3)] [u8; 4]`): Constant-time-verified 4-byte BLAKE2b integrity tag personalized with `b"ZcashFrostEnvV01"`, catching envelope corruption independently of the UR bytewords CRC-32.
- **Size Cap:** `MAX_ENVELOPE_BYTES = 65_536` (`64 KiB`), enforced symmetrically in both `frost-signer-core` and `qr-ur-transport`.

---

## 4. End-to-End 2-of-3 Shielded Signing Sequence

```mermaid
sequenceDiagram
    autonumber
    participant C as Host Coordinator<br/>(Watch-Only + Halo2 Prover)
    participant S1 as Hardware Signer #1<br/>(STM32U585 + TROPIC01)
    participant S2 as Hardware Signer #2<br/>(STM32U585 + TROPIC01)

    Note over C,S2: Phase A: One-Time 2-of-3 DKG Ceremony (Air-Gapped QR)
    S1->>C: ur:zcash-frost-dkg (R1 VSS Commitment + PoK)
    S2->>C: ur:zcash-frost-dkg (R1 VSS Commitment + PoK)
    Note right of C: Signer #3 also submits R1 & R2;<br/>all 3 compare Group VK fingerprint visually
    C->>S1: ur:zcash-frost-dkg (Peer R1 + R2 Packages)
    C->>S2: ur:zcash-frost-dkg (Peer R1 + R2 Packages)
    S1-->>S1: Verify shares, wrap s_1 with SE KEK, zeroize RAM
    S2-->>S2: Verify shares, wrap s_2 with SE KEK, zeroize RAM
    S1->>C: ur:zcash-fvk (Orchard Group FVK)

    Note over C,S2: Phase B: Shielded Spend (ZIP-374 PCZT + ZIP-312 FROST 2-of-3)
    C-->>C: Build ZIP-374 PCZT (Creator + IO Finalizer + Halo2 Prover)
    C->>S1: Animated QR: ur:zcash-pczt
    S1-->>S1: Parse PCZT, recompute ZIP-244 sighash,<br/>display Recipient / Amount / Fee / Memo on LCD
    Note over S1: User enters PIN -> SE unlocks KEK<br/>User presses OK -> SE advances Monotonic Epoch E1
    S1-->>S1: Generate R1 Nonces (bound to E1) + Commitments
    S1->>C: Animated QR: ur:zcash-frost-r1 (Signer #1 Commitments)

    C->>S2: Animated QR: ur:zcash-pczt
    S2-->>S2: Parse PCZT, recompute ZIP-244 sighash, Clear-Sign LCD Review
    Note over S2: User enters PIN -> SE unlocks KEK<br/>User presses OK -> SE advances Monotonic Epoch E2
    S2->>C: Animated QR: ur:zcash-frost-r1 (Signer #2 Commitments)

    C->>S1: Animated QR: ur:zcash-frost-r1 (Peer #2 SigningRound1Envelope)
    S1-->>S1: Verify peer session/sighash/ID & epoch == E1 (no rollback!),<br/>assemble SigningPackage locally w/ PCZT alpha, sign R2 & zeroize nonce!
    S1->>C: Animated QR: ur:zcash-frost-r2 (Signer #1 SignatureShare)

    C->>S2: Animated QR: ur:zcash-frost-r1 (Peer #1 SigningRound1Envelope)
    S2-->>S2: Verify peer session/sighash/ID & epoch == E2,<br/>assemble SigningPackage locally w/ PCZT alpha, sign R2 & zeroize nonce!
    S2->>C: Animated QR: ur:zcash-frost-r2 (Signer #2 SignatureShare)

    C-->>C: Aggregate Shares -> Final RedPallas SpendAuth Sig<br/>Verify against randomized rk -> Extract Raw Zcash Tx -> Broadcast
```

---

## 5. Hardware Signer Finite State Machine (FSM)

```mermaid
stateDiagram-v2
    [*] --> BootSelfTest
    BootSelfTest --> TamperWiped: TAMP_IN triggered
    BootSelfTest --> Locked: SE Noise/Shielded session OK
    Locked --> PinEntry: User presses OK
    PinEntry --> VaultWiped: Retry count >= MAX_PIN_ATTEMPTS
    PinEntry --> IdleMenu: SE PIN verified (KEK unlocked)
    IdleMenu --> DkgRound1: Start 2-of-3 DKG
    DkgRound1 --> DkgRound2: Scan peer R1 QR
    DkgRound2 --> IdleMenu: Verify & SE-wrap share + zeroize
    IdleMenu --> ScanPczt: Scan ur:zcash-pczt
    ScanPczt --> ClearSignReview: Valid PCZT & ZIP-244 sighash recomputed
    ScanPczt --> ErrorScreen: Invalid QR / Tampered PCZT / OOM
    ClearSignReview --> Round1Commit: User confirms Tx on LCD
    ClearSignReview --> IdleMenu: User cancels
    Round1Commit --> WaitR1Package: SE monotonic epoch++ & show R1 QR
    WaitR1Package --> Round2Sign: Scan peer SigningRound1Envelope QR(s)
    Round2Sign --> ShowR2Share: Verify peer R1, epoch & sighash, assemble SigningPackage, sign & zeroize nonce!
    ShowR2Share --> IdleMenu: User finishes / Lock & zeroize KEK
    ErrorScreen --> IdleMenu: Dismiss
    TamperWiped --> [*]: Backup SRAM zeroized
    VaultWiped --> [*]: SE KEK destroyed
```

### Mandatory State-Transition Security Rules
1. **Single-Active-Session Nonce Discipline:** At most **one** active Round-1 nonce set exists in volatile TrustZone SRAM at any moment. Transitioning back to `IdleMenu`, locking, powering off, encountering any error, or completing `Round2Sign` immediately destroys and `zeroize`s the Round-1 nonce.
2. **Irreversible Epoch Coupling:** `Round1Commit` MUST call `se.advance_monotonic_epoch(expected_prev_epoch)` **before** releasing Round-1 commitments to the LCD. `Round2Sign` MUST verify `se.current_monotonic_epoch() == session.se_epoch` before touching the secret share. If a flash rollback or state replay occurred, the epochs diverge and signing aborts cleanly with `SeError::RollbackDetected`.
3. **Clear-Sign Before Commit:** The firmware MUST NOT execute `Round1Commit` or `Round2Sign` unless the exact `ZIP-244` sighash digest was recomputed locally from the `ZIP-374` PCZT and visually confirmed by physical button press.
4. **Auto-Lock Timeout:** Inactivity after PIN entry automatically `zeroize`s the unwrapped KEK and secret share from MCU SRAM and returns to `Locked`.

---

## 6. Protocol Error Codes & Rejection Semantics

Error variants below map 1:1 to `frost_signer_core::error::{SeError, SignerError}` and `qr_ur_transport::error::{UrError, QrDecodeError, QrEncodeError}`:

| Error Category | Exact Rust Enum Variant(s) | Trigger Condition | Signer Action |
| :--- | :--- | :--- | :--- |
| **SE Channel & Auth** | `SeError::ChannelNotEstablished`, `SeError::ChannelAuthFailed`, `SeError::WrongPin { retries_remaining }` | Unopened/tampered Noise_XX or Shielded I²C bus, or incorrect PIN (`4..=32` bytes) | Decrement SE retry counter; display remaining attempts |
| **SE Lockout & Wipe** | `SeError::PinLockedOutAndWiped`, `SeError::VaultWiped`, `SeError::AeadDecryptFailed` | PIN retry ceiling reached or `emergency_tamper_wipe()` fired | Permanently erase 256-bit `ShareKek` & NVM slots; show wiped alert |
| **Anti-Rollback** | `SeError::RollbackDetected { expected_min_epoch, observed_epoch }`, `SignerError::NoActiveRound1Session`, `SignerError::Round1SessionMismatch` | SE monotonic counter > MCU expected epoch (flash snapshot rollback), missing R1 nonce, or R2 epoch/sighash mismatch | Abort signing immediately; zeroize volatile session |
| **PCZT Integrity (`ZIP-374` / `ZIP-244`)** | `SignerError::InvalidPczt`, `PcztContainsDummySk`, `PcztValueBalanceMismatch`, `PcztNegativeFee`, `PcztRkMismatch`, `PcztNullifierMismatch`, `PcztNoteCommitmentMismatch`, `PcztValueCommitmentMismatch`, `PcztCrossAddressViolation`, `PcztSighashMismatch` | Unfinalized `dummy_sk`, modified recipient/amount/fee, corrupted `cmx`/`cv_net`/`rk`/nullifier, or sighash mismatch | Reject before Clear-Sign / Round-2 signing; never touch secret share |
| **FROST Crypto (`ZIP-312`)** | `SignerError::FrostProtocol`, `InvalidRandomizer`, `MissingRandomizerAlpha`, `InvalidKeyMaterial`, `SignatureVerificationFailed` | Malformed Pallas point, invalid participant ID, missing `alpha`, or failed VSS/RedPallas verification | Abort ceremony; zeroize ephemeral nonces & KEK |
| **Interop Envelope** | `SignerError::InvalidEnvelope`, `EnvelopeTooLarge`, `UnsupportedProtocolVersion`, `EnvelopeChecksumMismatch` | Bad CBOR, `> 65_536 B`, `version != 1`, or failing BLAKE2b (`ZcashFrostEnvV01`) 4-byte checksum | Reject payload cleanly with zero panic |
| **UR 2.0 & Optical QR** | `UrError::MalformedUri`, `UnsupportedUrType`, `LimitExceeded { kind, actual, max }`, `InvalidBytewordsOrCrc`, `SessionMismatch`, `QrDecodeError::ReedSolomonFailed`, `QrDecodeError::FindersNotFound` | Oversized DoS UR header, bad bytewords CRC-32, unknown UR type, cross-session collision, or unreadable frame | Discard frame / reject stream safely without panic |

---

## 7. Deterministic Test Vectors & Verification Suite

All protocol invariants, CBOR envelopes, optical QR frames, and cryptographic signatures are validated across both `x86_64` host tests (`15/15` `frost-signer-core` + `se-sim`, `22/22` `qr-ur-transport`, `5/5` `host-coordinator-cli`) and bare-metal ARM Cortex-M33 execution (`6/6` PASS in QEMU 6.2.0 `mps2-an505`):

### 7.1 Canonical Stage-0 Deterministic Test Vector (`orchard_v5_pczt.bin`)
Generated deterministically via `zcash-frost-coordinator export-qemu-vector crates/firmware-qemu/test_vectors/orchard_v5_pczt.bin` and verified identically on both `x86_64` and bare-metal Cortex-M33 QEMU:

| Vector Field | Deterministic Value / Verified Output |
| :--- | :--- |
| **2-of-3 DKG Seeds** | `dkg_seed = [0x01; 32]`, `group_salt = [0x77; 32]` |
| **Orchard Group `ak` Prefix** | `c730a4fc...` (32-byte Pallas SpendAuth validating key; 96-byte Orchard FVK) |
| **Raw `ZIP-374` v5 PCZT Size** | `4,666 bytes` (`4,720 bytes` wrapped in `InteropEnvelope` CBOR; `4,730 bytes` signed final PCZT) |
| **Orchard Action Summary** | Input spend `1,000,000 zats` $\rightarrow$ Recipient `150,000 zats` + Change `840,000 zats` + Fee `10,000 zats` |
| **Encrypted `ZIP-302` Memo** | `"ZCG FROST 2-of-3 Air-Gapped Signer"` |
| **Recomputed `ZIP-244` Sighash** | `fc5495b4...c5cd` *(bit-for-bit identical to upstream `pczt::Signer::shielded_sighash()`)* |
| **Optical UR `ur:zcash-pczt` Loopback** | `30` systematic fragments encoded to `320×240` grayscale QR pixels (tested at 0% loss in QEMU and **33% frame loss** — `61` emitted, `20` dropped, `41` pixel-decoded — in `host-coordinator-cli`) |
| **Heterogeneous 2-of-3 Quorum** | Participant #1 (`TROPIC01` `Noise_XX`) + Participant #3 (`OPTIGA Trust M` Shielded I²C) exchanging `ur:zcash-frost-r1` & `ur:zcash-frost-r2` over pixel QR |
| **Aggregated `ZIP-312` RedPallas Signature** | `244b65d0...0a927` *(dual-verified via `frost-rerandomized 3.0.0` + `orchard::primitives::redpallas` and accepted by upstream `pczt::Signer::apply_orchard_spend_auth_signature`)* |

### 7.2 Negative Security Verification Vectors
- **Redacted PCZT Blind Drain & Dummy Spend Rejection:** Stripping `rcv`/`output_recipient`/`output_rseed` or signing a dummy spend fails closed before Round-2.
- **Spoofed `user_address` & Hidden Deshielding Drain Rejection:** Host-injected mismatched Bech32m addresses and non-empty Transparent/Sapling bundles are hard-rejected.
- **Flash-Rollback Nonce-Reuse Defense:** Replaying Round-1 state after epoch increment fails deterministically with `SeError::RollbackDetected` (observed SE epoch `1` vs. expected `0`).
- **PIN Brute-Force Wipe & Active Tamper Wipe:** 5 wrong PIN attempts permanently erase the `ShareKek` and NVM slots (`SeError::PinLockedOutAndWiped`); `emergency_tamper_wipe()` wipes immediately.
- **Hostile QR / UR DoS & Parser Hardening:** Corrupted bytewords CRC-32, unknown UR types, trailing CBOR bytes, edge-clipped negative alignment bounds, `21×21..32×32` small frames, extreme `f32` homography values, and 2,048-frame `degree >= 2` fountain floods (`134.5 KiB` live / `145.2 KiB <= 160 KiB` peak heap) are all rejected without panic.
