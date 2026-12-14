//! End-to-End Zcash Shielded FROST 2-of-3 Air-Gapped QR Hardware Signer Host Coordinator.
//!
//! Orchestrates:
//! 1. 3-party FROST RedPallas DKG (`frost-signer-core`) + Orchard `FullViewingKey` derivation.
//! 2. Real Zcash v5 (NU6) Orchard-to-Orchard ZIP-374 PCZT creation (`zcash_primitives` + `pczt`).
//! 3. Real air-gapped optical QR transport (`qr-ur-transport`): encodes Khadim #490 CBOR
//!    `InteropEnvelope`s (`ur:zcash-pczt`, `ur:zcash-frost-r1`, `ur:zcash-frost-r2`) into
//!    `320x240` grayscale QR pixel buffers and decodes them back from pixels.
//! 4. Heterogeneous simulated hardware signers (`Tropic01Simulator` Noise_XX SPI +
//!    `OptigaTrustMSimulator` Shielded I2C) enforcing Clear-Sign ZIP-374 verification,
//!    ZIP-244 sighash matching, PIN unlock, and SE hardware monotonic anti-rollback counters.
//! 5. RedPallas `SpendAuth` signature aggregation, upstream `pczt::Signer` attachment,
//!    and cryptographic verification against the consensus ZIP-244 sighash.

use std::collections::BTreeMap;
use std::fmt;

use frost_signer_core::{
    aggregate_and_verify_orchard_signature, derive_orchard_fvk, dkg_part1, dkg_part2, dkg_part3,
    frost_ceremony::{
        KeyPackage, PublicKeyPackage, RandomizedParams, Randomizer, SignatureShare,
        SigningCommitments,
    },
    participant_id, HardwareFrostSigner, InteropEnvelope, InteropPayload, OrchardGroupKeyMaterial,
    PcztEnvelope, SeTransport, SignerError, SigningRound1Envelope, SigningRound2Envelope,
    SpendRandomization,
};
use incrementalmerkletree::Hashable;
use orchard::{
    bundle::BundleVersion,
    keys::{FullViewingKey, Scope},
    note::ExtractedNoteCommitment,
    note_encryption::OrchardDomain,
    primitives::redpallas::{Signature as OrchardSig, SpendAuth, VerificationKey as OrchardVk},
    tree::{MerkleHashOrchard, MerklePath},
    value::NoteValue,
    Anchor,
};
use pczt::{
    roles::{
        creator::Creator,
        io_finalizer::IoFinalizer,
        signer::{Signer as PcztSigner, SpendAuthSignature},
    },
    Pczt,
};
use qr_ur_transport::{
    GrayscaleRenderOptions, QrEcc, QrMatrix, QrSenderConfig, QrUrReceiver, QrUrSender,
    ReceiveStatus, TransportError, TransportLimits, UrEncoderConfig, UrType,
};
use rand_chacha::ChaCha20Rng as ChaChaRng06;
use rand_chacha_10::ChaCha20Rng as ChaChaRng10;
use rand_core::SeedableRng as SeedableRng06;
use rand_core_10::SeedableRng as SeedableRng10;
use se_sim::{OptigaTrustMSimulator, Tropic01Simulator};
use zcash_note_encryption::try_note_decryption;
use zcash_primitives::transaction::{
    builder::{BuildConfig, Builder, BundlePadding, PcztResult},
    fees::zip317,
};
use zcash_protocol::{
    consensus::{BlockHeight, MAIN_NETWORK},
    memo::{Memo, MemoBytes},
    value::Zatoshis,
};

/// Errors produced by the host coordinator workflow.
#[derive(Debug)]
pub enum CoordinatorError {
    Crypto(SignerError),
    Transport(TransportError),
    PcztBuild(&'static str),
    ProtocolMismatch(&'static str),
}

impl fmt::Display for CoordinatorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Crypto(e) => write!(f, "crypto/signer error: {e:?}"),
            Self::Transport(e) => write!(f, "QR/UR transport error: {e:?}"),
            Self::PcztBuild(msg) => write!(f, "PCZT construction error: {msg}"),
            Self::ProtocolMismatch(msg) => write!(f, "protocol mismatch: {msg}"),
        }
    }
}

impl std::error::Error for CoordinatorError {}

impl From<SignerError> for CoordinatorError {
    fn from(value: SignerError) -> Self {
        Self::Crypto(value)
    }
}

impl From<TransportError> for CoordinatorError {
    fn from(value: TransportError) -> Self {
        Self::Transport(value)
    }
}

/// Complete 2-of-3 FROST RedPallas DKG output shared across simulated hardware signers.
pub struct FrostGroupSetup {
    pub key_packages: BTreeMap<u16, KeyPackage>,
    pub public_key_package: PublicKeyPackage,
    pub group_fvk: OrchardGroupKeyMaterial,
}

/// Optical QR transmission telemetry for one air-gapped message transfer.
#[derive(Clone, Debug)]
pub struct OpticalTransferStats {
    pub ur_type: UrType,
    pub payload_bytes: usize,
    pub fragment_count: usize,
    pub frames_emitted: usize,
    pub frames_dropped: usize,
    pub frames_decoded: usize,
    pub first_qr_matrix: QrMatrix,
}

/// Parameters controlling an end-to-end 2-of-3 ceremony simulation.
#[derive(Clone, Debug)]
pub struct CeremonyConfig {
    pub dkg_seed: [u8; 32],
    pub group_salt: [u8; 32],
    pub pczt_rng_seed: [u8; 32],
    pub spend_value_zats: u64,
    pub recipient_value_zats: u64,
    pub change_value_zats: u64,
    pub memo_text: String,
    /// Optional simulated optical packet loss (drop every Nth QR frame, `None` = 0 loss).
    pub drop_every_nth_frame: Option<usize>,
}

impl Default for CeremonyConfig {
    fn default() -> Self {
        Self {
            dkg_seed: [0x01; 32],
            group_salt: [0x77; 32],
            pczt_rng_seed: [0x03; 32],
            spend_value_zats: 1_000_000,
            recipient_value_zats: 150_000,
            change_value_zats: 840_000,
            memo_text: String::from("ZCG FROST 2-of-3 Air-Gapped Signer"),
            drop_every_nth_frame: None,
        }
    }
}

/// Full verifiable report emitted by [`run_e2e_ceremony`].
#[derive(Debug)]
pub struct CeremonyReport {
    pub group_ak_hex: String,
    pub pczt_bytes_len: usize,
    pub real_spend_action_index: usize,
    pub sighash: [u8; 32],
    pub fee_zatoshis: u64,
    pub external_output_zatoshis: u64,
    pub change_zatoshis: u64,
    pub verified_memo: Option<String>,
    pub signer1_epoch: u64,
    pub signer3_epoch: u64,
    pub pczt_qr_stats: OpticalTransferStats,
    pub r1_s1_qr_stats: OpticalTransferStats,
    pub r1_s3_qr_stats: OpticalTransferStats,
    pub r2_s1_qr_stats: OpticalTransferStats,
    pub r2_s3_qr_stats: OpticalTransferStats,
    pub aggregated_signature: [u8; 64],
    pub randomized_rk: [u8; 32],
    pub upstream_pczt_signed_bytes_len: usize,
}

/// Run a deterministic 2-of-3 FROST RedPallas DKG across 3 participants and derive the
/// consensus-valid Orchard `FullViewingKey`.
pub fn run_2_of_3_dkg(
    seed: [u8; 32],
    group_salt: [u8; 32],
) -> Result<FrostGroupSetup, CoordinatorError> {
    let mut rng = ChaChaRng06::from_seed(seed);
    let mut r1_secs = BTreeMap::new();
    let mut r1_pkgs = BTreeMap::new();
    for id in 1u16..=3 {
        let (secret, pkg) = dkg_part1(id, 2, 3, &mut rng)?;
        let ident = participant_id(id)?;
        r1_secs.insert(ident, secret);
        r1_pkgs.insert(ident, pkg);
    }

    let mut r2_secs = BTreeMap::new();
    let mut r2_inbox: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
    for id in 1u16..=3 {
        let ident = participant_id(id)?;
        let mut others = r1_pkgs.clone();
        others.remove(&ident);
        let secret = r1_secs
            .remove(&ident)
            .ok_or(CoordinatorError::ProtocolMismatch("missing DKG r1 secret"))?;
        let (r2_sec, r2_out) = dkg_part2(secret, &others)?;
        r2_secs.insert(ident, r2_sec);
        for (to, pkg) in r2_out {
            r2_inbox.entry(to).or_default().insert(ident, pkg);
        }
    }

    let mut key_packages = BTreeMap::new();
    let mut public_key_package = None;
    for id in 1u16..=3 {
        let ident = participant_id(id)?;
        let mut others = r1_pkgs.clone();
        others.remove(&ident);
        let r2_sec = r2_secs
            .get(&ident)
            .ok_or(CoordinatorError::ProtocolMismatch("missing DKG r2 secret"))?;
        let r2_in = r2_inbox
            .get(&ident)
            .ok_or(CoordinatorError::ProtocolMismatch("missing DKG r2 inbox"))?;
        let (kp, pkp) = dkg_part3(r2_sec, &others, r2_in)?;
        key_packages.insert(id, kp);
        public_key_package = Some(pkp);
    }

    let public_key_package =
        public_key_package.ok_or(CoordinatorError::ProtocolMismatch("missing group key"))?;
    let group_fvk = derive_orchard_fvk(&public_key_package, &group_salt)?;

    Ok(FrostGroupSetup {
        key_packages,
        public_key_package,
        group_fvk,
    })
}

/// Construct a REAL Zcash mainnet v5 (NU6) Orchard-to-Orchard ZIP-374 PCZT spending a shielded
/// note owned by the 2-of-3 FROST group `FullViewingKey` (with zero single-sig spending key).
///
/// Returns `(finalized_pczt, real_spend_action_index)`.
pub fn build_real_orchard_pczt(
    fvk: &FullViewingKey,
    spend_value_zats: u64,
    recipient_value_zats: u64,
    change_value_zats: u64,
    memo_text: &str,
    rng_seed: [u8; 32],
) -> Result<(Pczt, usize), CoordinatorError> {
    let mut rng = ChaChaRng10::from_seed(rng_seed);

    let vault_ext_addr = fvk.address_at(0u32, Scope::External);
    let vault_change_addr = fvk.address_at(0u32, Scope::Internal);
    let vault_ivk = fvk.to_ivk(Scope::External);
    let vault_ovk_ext = fvk.to_ovk(Scope::External);
    let vault_ovk_int = fvk.to_ovk(Scope::Internal);

    let ext_sk = orchard::keys::SpendingKey::from_bytes([0xEE; 32])
        .into_option()
        .ok_or(CoordinatorError::PcztBuild("invalid recipient sk fixture"))?;
    let ext_fvk = FullViewingKey::from(&ext_sk);
    let external_recipient = ext_fvk.address_at(0u32, Scope::External);

    // 1. Mint a consensus-valid Orchard note belonging to the FROST group vault.
    let note = {
        let mut mint_builder = orchard::builder::Builder::new(
            orchard::builder::BundleType::DEFAULT,
            BundleVersion::orchard_v2(),
            BundleVersion::orchard_v2().default_flags(),
            Anchor::empty_tree(),
        )
        .map_err(|_| CoordinatorError::PcztBuild("mint builder init failed"))?;
        mint_builder
            .add_output(
                None,
                vault_ext_addr,
                NoteValue::from_raw(spend_value_zats),
                Memo::Empty.encode().into_bytes(),
            )
            .map_err(|_| CoordinatorError::PcztBuild("mint add_output failed"))?;
        let (bundle, meta) = mint_builder
            .build::<i64>(&mut rng)
            .map_err(|_| CoordinatorError::PcztBuild("mint build failed"))?
            .ok_or(CoordinatorError::PcztBuild("empty mint bundle"))?;
        let out_idx = meta
            .output_action_index(0)
            .ok_or(CoordinatorError::PcztBuild("missing mint output index"))?;
        let action = bundle
            .actions()
            .get(out_idx)
            .ok_or(CoordinatorError::PcztBuild("missing mint action"))?;
        let domain = OrchardDomain::for_action(action);
        let (note, _, _) = try_note_decryption(&domain, &vault_ivk.prepare(), action)
            .ok_or(CoordinatorError::PcztBuild("vault note decryption failed"))?;
        note
    };

    // 2. Construct Merkle witness + Anchor at leaf position 0.
    let cmx: ExtractedNoteCommitment = note.commitment().into();
    let merkle_path = MerklePath::from_parts(0, [MerkleHashOrchard::empty_leaf(); 32]);
    let anchor = merkle_path.root(cmx);

    // 3. Build Zcash mainnet v5 (NU6, height 2_800_000) Orchard-to-Orchard PCZT.
    let memo_bytes: MemoBytes = memo_text
        .parse::<Memo>()
        .map_err(|_| CoordinatorError::PcztBuild("invalid UTF-8 memo"))?
        .into();
    let mut tx_builder = Builder::new(
        MAIN_NETWORK,
        BlockHeight::from_u32(2_800_000),
        BuildConfig::Standard {
            sapling_anchor: None,
            orchard_anchor: Some(anchor),
            ironwood_anchor: None,
            orchard_padding: BundlePadding::DEFAULT,
            ironwood_padding: BundlePadding::DEFAULT,
        },
    );
    tx_builder
        .add_orchard_spend::<zip317::FeeRule>(fvk.clone(), note, merkle_path)
        .map_err(|_| CoordinatorError::PcztBuild("add_orchard_spend failed"))?;
    tx_builder
        .add_orchard_output::<zip317::FeeRule>(
            Some(vault_ovk_ext),
            external_recipient,
            Zatoshis::const_from_u64(recipient_value_zats),
            memo_bytes,
        )
        .map_err(|_| CoordinatorError::PcztBuild("add_orchard_output external failed"))?;
    tx_builder
        .add_orchard_output::<zip317::FeeRule>(
            Some(vault_ovk_int),
            vault_change_addr,
            Zatoshis::const_from_u64(change_value_zats),
            MemoBytes::empty(),
        )
        .map_err(|_| CoordinatorError::PcztBuild("add_orchard_output change failed"))?;

    let PcztResult {
        pczt_parts,
        orchard_meta,
        ..
    } = tx_builder
        .build_for_pczt(&mut rng, &zip317::FeeRule::standard())
        .map_err(|_| CoordinatorError::PcztBuild("build_for_pczt failed"))?;

    let real_spend_idx = orchard_meta
        .spend_action_index(0)
        .ok_or(CoordinatorError::PcztBuild("missing spend_action_index"))?;
    let unfinalized = Creator::build_from_parts(pczt_parts)
        .ok_or(CoordinatorError::PcztBuild("Creator::build_from_parts failed"))?;
    let finalized = IoFinalizer::new(unfinalized)
        .finalize_io(&mut rng)
        .map_err(|_| CoordinatorError::PcztBuild("IoFinalizer::finalize_io failed"))?;

    Ok((finalized, real_spend_idx))
}

/// Transport a Khadim #490 CBOR `InteropEnvelope` over REAL `320x240` grayscale animated QR
/// pixel frames (`QrUrSender` -> grayscale rasterization -> optional optical loss ->
/// pure-Rust `QrUrReceiver::receive_qvga_frame` -> UR fountain reassembly).
pub fn optical_qr_roundtrip_envelope(
    envelope: &InteropEnvelope,
    drop_every_nth: Option<usize>,
) -> Result<(InteropEnvelope, OpticalTransferStats), CoordinatorError> {
    let ur_type = UrType::parse_str(envelope.ur_type_str()).map_err(TransportError::Ur)?;
    let wire_bytes = envelope.encode_cbor()?;

    let sender_cfg = QrSenderConfig {
        ur: UrEncoderConfig {
            max_fragment_bytes: 160,
            ..UrEncoderConfig::default()
        },
        ecc: QrEcc::Low,
        max_qr_version: 16,
        limits: TransportLimits::stm32u585_default(),
    };
    let mut sender = QrUrSender::new(ur_type, &wire_bytes, sender_cfg)?;
    let mut receiver = QrUrReceiver::new(TransportLimits::stm32u585_default());
    let render_opts = GrayscaleRenderOptions::default();

    let mut frames_emitted = 0usize;
    let mut frames_dropped = 0usize;
    let mut frames_decoded = 0usize;
    let mut first_qr_matrix: Option<QrMatrix> = None;

    let recovered = loop {
        if frames_emitted >= 256 {
            return Err(CoordinatorError::ProtocolMismatch(
                "optical QR fountain failed to converge within 256 frames",
            ));
        }
        let (frame, pixels) = sender.next_grayscale_320x240(&render_opts)?;
        frames_emitted += 1;
        if first_qr_matrix.is_none() {
            first_qr_matrix = Some(frame.matrix);
        }

        if let Some(n) = drop_every_nth {
            if n > 1 && frames_emitted.is_multiple_of(n) {
                frames_dropped += 1;
                continue;
            }
        }

        frames_decoded += 1;
        match receiver.receive_qvga_frame(&pixels)? {
            (_decoded, ReceiveStatus::Complete(ur_env)) => break ur_env,
            (_decoded, ReceiveStatus::InProgress(_)) => continue,
        }
    };

    if recovered.ur_type != ur_type {
        return Err(CoordinatorError::ProtocolMismatch(
            "UR type mismatch after optical QR decode",
        ));
    }
    let decoded_envelope = InteropEnvelope::decode_cbor(&recovered.payload)?;
    let stats = OpticalTransferStats {
        ur_type,
        payload_bytes: wire_bytes.len(),
        fragment_count: sender.fragment_count(),
        frames_emitted,
        frames_dropped,
        frames_decoded,
        first_qr_matrix: first_qr_matrix
            .ok_or(CoordinatorError::ProtocolMismatch("no QR matrix rendered"))?,
    };
    Ok((decoded_envelope, stats))
}

/// Provision a simulated `TROPIC01` hardware signer with Noise_XX session & sealed key share.
pub fn provision_tropic_signer(
    id: u16,
    setup: &FrostGroupSetup,
    pin: &[u8],
    rng: &mut ChaChaRng06,
) -> Result<HardwareFrostSigner<Tropic01Simulator>, CoordinatorError> {
    let mut se = Tropic01Simulator::new([id as u8; 32]);
    se.open_secure_channel(&[0x50u8.wrapping_add(id as u8); 32])
        .map_err(SignerError::Se)?;
    se.provision_vault(pin, &[0x90u8.wrapping_add(id as u8); 32])
        .map_err(SignerError::Se)?;
    let mut signer = HardwareFrostSigner::new(se, id);
    let kp = setup
        .key_packages
        .get(&id)
        .ok_or(CoordinatorError::ProtocolMismatch("missing key package"))?;
    signer.seal_key_package(
        pin,
        kp,
        setup.public_key_package.clone(),
        setup.group_fvk.fvk.clone(),
        rng,
    )?;
    Ok(signer)
}

/// Provision a simulated `OPTIGA Trust M` hardware signer with Shielded I2C & sealed key share.
pub fn provision_optiga_signer(
    id: u16,
    setup: &FrostGroupSetup,
    pin: &[u8],
    rng: &mut ChaChaRng06,
) -> Result<HardwareFrostSigner<OptigaTrustMSimulator>, CoordinatorError> {
    let mut se = OptigaTrustMSimulator::new([0xA0u8 + id as u8; 32], [0xB0u8 + id as u8; 32]);
    se.open_secure_channel(&[0x60u8.wrapping_add(id as u8); 32])
        .map_err(SignerError::Se)?;
    se.provision_vault(pin, &[0xC0u8.wrapping_add(id as u8); 32])
        .map_err(SignerError::Se)?;
    let mut signer = HardwareFrostSigner::new(se, id);
    let kp = setup
        .key_packages
        .get(&id)
        .ok_or(CoordinatorError::ProtocolMismatch("missing key package"))?;
    signer.seal_key_package(
        pin,
        kp,
        setup.public_key_package.clone(),
        setup.group_fvk.fvk.clone(),
        rng,
    )?;
    Ok(signer)
}

/// Execute the full end-to-end 2-of-3 Zcash Orchard shielded FROST signing ceremony over real
/// `320x240` optical animated QR frames using heterogeneous SE signers (`TROPIC01` + `OPTIGA`).
pub fn run_e2e_ceremony(cfg: &CeremonyConfig) -> Result<CeremonyReport, CoordinatorError> {
    // 1. 2-of-3 FROST RedPallas DKG + Orchard FullViewingKey derivation.
    let setup = run_2_of_3_dkg(cfg.dkg_seed, cfg.group_salt)?;
    let mut rng = ChaChaRng06::from_seed([0x02; 32]);

    // 2. Build real Zcash v5 (NU6) Orchard-to-Orchard ZIP-374 PCZT.
    let (pczt, real_spend_idx) = build_real_orchard_pczt(
        &setup.group_fvk.fvk,
        cfg.spend_value_zats,
        cfg.recipient_value_zats,
        cfg.change_value_zats,
        &cfg.memo_text,
        cfg.pczt_rng_seed,
    )?;
    let pczt_bytes = pczt
        .clone()
        .serialize()
        .map_err(|_| CoordinatorError::PcztBuild("PCZT serialize failed"))?;

    // Reference official upstream ZIP-244 shielded sighash.
    let mut upstream_signer = PcztSigner::new(pczt.clone())
        .map_err(|_| CoordinatorError::PcztBuild("PcztSigner::new failed"))?;
    let official_sighash = upstream_signer.shielded_sighash();

    // 3. Provision Signer 1 (TROPIC01) & Signer 3 (OPTIGA Trust M) and verify hardware attestation.
    let pin1 = b"246810";
    let pin3 = b"135791";
    let mut signer1 = provision_tropic_signer(1, &setup, pin1, &mut rng)?;
    let mut signer3 = provision_optiga_signer(3, &setup, pin3, &mut rng)?;

    let challenge = [0x42u8; 32];
    signer1
        .se()
        .attest(&challenge)
        .map_err(SignerError::Se)?
        .verify(&challenge)
        .map_err(SignerError::Se)?;
    signer3
        .se()
        .attest(&challenge)
        .map_err(SignerError::Se)?
        .verify(&challenge)
        .map_err(SignerError::Se)?;

    // 4. Coordinator -> Signers: Transmit `ur:zcash-pczt` over real `320x240` optical QR frames!
    let session_id = [0x99u8; 16];
    let pczt_env = InteropEnvelope::new(InteropPayload::Pczt(PcztEnvelope {
        session_id,
        pczt_bytes: pczt_bytes.clone(),
    }))?;
    let (decoded_pczt_env, pczt_qr_stats) =
        optical_qr_roundtrip_envelope(&pczt_env, cfg.drop_every_nth_frame)?;
    let rx_pczt_bytes = match decoded_pczt_env.payload {
        InteropPayload::Pczt(p) => p.pczt_bytes,
        _ => return Err(CoordinatorError::ProtocolMismatch("expected Pczt payload")),
    };

    // 5. Clear-Sign PCZT Verification on both hardware signers & BIT-FOR-BIT ZIP-244 match!
    let summary1 = signer1.inspect_pczt(&rx_pczt_bytes, None)?;
    let summary3 = signer3.inspect_pczt(&rx_pczt_bytes, Some(&summary1.sighash))?;
    if summary1.sighash != official_sighash || summary3.sighash != official_sighash {
        return Err(CoordinatorError::ProtocolMismatch(
            "hardware ZIP-244 sighash diverged from upstream zcash_primitives",
        ));
    }

    let alpha_bytes = summary1
        .signable_actions
        .get(real_spend_idx)
        .and_then(|a| a.alpha)
        .ok_or(CoordinatorError::ProtocolMismatch(
            "real spend action missing alpha randomizer",
        ))?;

    // 6. FROST Round 1 on Signer 1 & Signer 3 (advancing SE hardware monotonic counters 0 -> 1)
    //    and sending `ur:zcash-frost-r1` back to Coordinator over optical QR!
    let r1_s1 = signer1.round1_commit(pin1, summary1.sighash, real_spend_idx, &mut rng)?;
    let r1_s3 = signer3.round1_commit(pin3, summary3.sighash, real_spend_idx, &mut rng)?;

    let r1_env1 = InteropEnvelope::new(InteropPayload::SigningRound1(SigningRound1Envelope {
        session_id,
        participant_id: 1,
        sighash: r1_s1.sighash,
        action_index: real_spend_idx as u32,
        se_epoch: r1_s1.se_epoch,
        commitments_bytes: r1_s1.commitments_bytes.clone(),
    }))?;
    let r1_env3 = InteropEnvelope::new(InteropPayload::SigningRound1(SigningRound1Envelope {
        session_id,
        participant_id: 3,
        sighash: r1_s3.sighash,
        action_index: real_spend_idx as u32,
        se_epoch: r1_s3.se_epoch,
        commitments_bytes: r1_s3.commitments_bytes.clone(),
    }))?;

    let (rx_r1_s1, r1_s1_qr_stats) =
        optical_qr_roundtrip_envelope(&r1_env1, cfg.drop_every_nth_frame)?;
    let (rx_r1_s3, r1_s3_qr_stats) =
        optical_qr_roundtrip_envelope(&r1_env3, cfg.drop_every_nth_frame)?;

    let mut all_commitments = BTreeMap::new();
    for env in [rx_r1_s1, rx_r1_s3] {
        match env.payload {
            InteropPayload::SigningRound1(r1) => {
                let ident = participant_id(r1.participant_id)?;
                let comm = SigningCommitments::deserialize(&r1.commitments_bytes)
                    .map_err(|_| CoordinatorError::ProtocolMismatch("bad R1 commitment"))?;
                all_commitments.insert(ident, comm);
            }
            _ => return Err(CoordinatorError::ProtocolMismatch("expected SigningRound1")),
        }
    }

    // 7. FROST Round 2 on Signer 1 & Signer 3 + `ur:zcash-frost-r2` optical QR back to Coordinator!
    let r2_s1 = signer1.round2_sign_pczt(
        pin1,
        &rx_pczt_bytes,
        real_spend_idx,
        &all_commitments,
        SpendRandomization::ExplicitAlpha(alpha_bytes),
    )?;
    let r2_s3 = signer3.round2_sign_pczt(
        pin3,
        &rx_pczt_bytes,
        real_spend_idx,
        &all_commitments,
        SpendRandomization::ExplicitAlpha(alpha_bytes),
    )?;

    let r2_env1 = InteropEnvelope::new(InteropPayload::SigningRound2(SigningRound2Envelope {
        session_id,
        participant_id: 1,
        sighash: r2_s1.sighash,
        action_index: real_spend_idx as u32,
        se_epoch: r2_s1.se_epoch,
        randomizer_bytes: r2_s1.randomizer_bytes,
        signature_share_bytes: r2_s1.signature_share_bytes.clone(),
    }))?;
    let r2_env3 = InteropEnvelope::new(InteropPayload::SigningRound2(SigningRound2Envelope {
        session_id,
        participant_id: 3,
        sighash: r2_s3.sighash,
        action_index: real_spend_idx as u32,
        se_epoch: r2_s3.se_epoch,
        randomizer_bytes: r2_s3.randomizer_bytes,
        signature_share_bytes: r2_s3.signature_share_bytes.clone(),
    }))?;

    let (rx_r2_s1, r2_s1_qr_stats) =
        optical_qr_roundtrip_envelope(&r2_env1, cfg.drop_every_nth_frame)?;
    let (rx_r2_s3, r2_s3_qr_stats) =
        optical_qr_roundtrip_envelope(&r2_env3, cfg.drop_every_nth_frame)?;

    let mut sig_shares = BTreeMap::new();
    for env in [rx_r2_s1, rx_r2_s3] {
        match env.payload {
            InteropPayload::SigningRound2(r2) => {
                let ident = participant_id(r2.participant_id)?;
                let share = SignatureShare::deserialize(&r2.signature_share_bytes)
                    .map_err(|_| CoordinatorError::ProtocolMismatch("bad R2 share"))?;
                sig_shares.insert(ident, share);
            }
            _ => return Err(CoordinatorError::ProtocolMismatch("expected SigningRound2")),
        }
    }

    // 8. Aggregate 64-byte RedPallas SpendAuth signature & verify against ZIP-244 sighash!
    let randomizer = Randomizer::deserialize(&alpha_bytes)
        .map_err(|_| CoordinatorError::ProtocolMismatch("invalid alpha randomizer"))?;
    let randomized_params =
        RandomizedParams::from_randomizer(setup.public_key_package.verifying_key(), randomizer);

    let aggregated_signature = aggregate_and_verify_orchard_signature(
        &official_sighash,
        &all_commitments,
        &sig_shares,
        &setup.public_key_package,
        &randomized_params,
    )?;

    // 9. Attach the FROST-aggregated RedPallas signature directly into upstream `pczt::Signer`
    //    and independently cross-verify with `orchard::primitives::redpallas`!
    let mut randomized_rk = [0u8; 32];
    let rk_ser = randomized_params
        .randomized_verifying_key()
        .serialize()
        .map_err(|_| CoordinatorError::ProtocolMismatch("rk serialize failed"))?;
    randomized_rk.copy_from_slice(&rk_ser);

    let orchard_vk = OrchardVk::<SpendAuth>::try_from(randomized_rk)
        .map_err(|_| CoordinatorError::ProtocolMismatch("OrchardVk decode failed"))?;
    let orchard_sig = OrchardSig::<SpendAuth>::from(aggregated_signature);
    orchard_vk
        .verify(&official_sighash, &orchard_sig)
        .map_err(|_| CoordinatorError::ProtocolMismatch("Orchard RedPallas verify failed"))?;

    upstream_signer
        .apply_orchard_spend_auth_signature(&SpendAuthSignature::from_parts(
            orchard::ValuePool::Orchard,
            real_spend_idx,
            aggregated_signature,
        ))
        .map_err(|_| CoordinatorError::ProtocolMismatch("upstream PCZT rejected signature"))?;
    let signed_pczt_bytes = upstream_signer
        .finish()
        .serialize()
        .map_err(|_| CoordinatorError::PcztBuild("signed PCZT serialize failed"))?;

    let verified_memo = summary1
        .outputs
        .iter()
        .find(|o| !o.is_change)
        .and_then(|o| o.memo_utf8.clone());

    Ok(CeremonyReport {
        group_ak_hex: encode_hex(&setup.group_fvk.ak_bytes),
        pczt_bytes_len: pczt_bytes.len(),
        real_spend_action_index: real_spend_idx,
        sighash: official_sighash,
        fee_zatoshis: summary1.fee_zatoshis,
        external_output_zatoshis: summary1.external_output_zatoshis,
        change_zatoshis: summary1.change_zatoshis,
        verified_memo,
        signer1_epoch: r1_s1.se_epoch,
        signer3_epoch: r1_s3.se_epoch,
        pczt_qr_stats,
        r1_s1_qr_stats,
        r1_s3_qr_stats,
        r2_s1_qr_stats,
        r2_s3_qr_stats,
        aggregated_signature,
        randomized_rk,
        upstream_pczt_signed_bytes_len: signed_pczt_bytes.len(),
    })
}

/// Format bytes as lowercase hex without pulling an extra crate.
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

/// Render a compact ASCII preview of a QR matrix for terminal demo output.
pub fn render_ascii_qr(matrix: &QrMatrix) -> String {
    let n = matrix.size();
    let mut out = String::new();
    for y in (0..n).step_by(2) {
        for x in 0..n {
            let top = matrix.get_module(x, y);
            let bot = if y + 1 < n {
                matrix.get_module(x, y + 1)
            } else {
                false
            };
            let ch = match (top, bot) {
                (true, true) => '#',
                (true, false) => '^',
                (false, true) => 'v',
                (false, false) => ' ',
            };
            out.push(ch);
        }
        out.push('\n');
    }
    out
}
