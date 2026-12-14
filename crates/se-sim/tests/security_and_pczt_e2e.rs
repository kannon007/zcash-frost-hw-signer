//! Comprehensive End-to-End Cryptographic, ZIP-374 PCZT, ZIP-244 Sighash, ZIP-312 FROST RedPallas,
//! and Negative Security Test Suite for `frost-signer-core` + `se-sim` (`TROPIC01` & `OPTIGA Trust M`).

use std::collections::BTreeMap;

use frost_signer_core::{
    aggregate_and_verify_orchard_signature, create_randomized_params_from_commitments,
    derive_orchard_fvk, dkg_part1, dkg_part2, dkg_part3, participant_id, verify_pczt,
    ChannelProtocol, HardwareFrostSigner, InteropEnvelope, InteropPayload,
    OrchardGroupKeyMaterial, PcztEnvelope, SeError, SeKind, SeTransport, SignerError,
    SigningRound1Envelope, SigningRound2Envelope, SpendRandomization, SHARE_SLOT_KEY_PACKAGE,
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
    Anchor, ValuePool,
};
use pczt::{
    roles::{
        creator::Creator,
        io_finalizer::IoFinalizer,
        redactor::Redactor,
        signer::{Signer as PcztSigner, SpendAuthSignature},
        updater::Updater,
    },
    Pczt,
};
use rand_chacha::ChaCha20Rng as ChaChaRng06;
use rand_chacha_10::ChaCha20Rng as ChaChaRng10;
use rand_core::SeedableRng as SeedableRng06;
use rand_core_10::SeedableRng as SeedableRng10;
use se_sim::{OptigaTrustMSimulator, Tropic01Simulator};
use zcash_address::unified::{self, Encoding};
use zcash_note_encryption::try_note_decryption;
use zcash_primitives::transaction::{
    builder::{BuildConfig, Builder, BundlePadding, PcztResult},
    fees::zip317,
};
use zcash_protocol::{
    consensus::{BlockHeight, NetworkType, MAIN_NETWORK},
    memo::{Memo, MemoBytes},
    value::Zatoshis,
};
use zcash_transparent::address::TransparentAddress;

struct FrostGroupFixture {
    key_packages: BTreeMap<u16, frost_signer_core::frost_ceremony::KeyPackage>,
    pub_key_pkg: frost_signer_core::frost_ceremony::PublicKeyPackage,
    group_fvk: OrchardGroupKeyMaterial,
}

fn run_2_of_3_dkg(seed: [u8; 32], group_salt: [u8; 32]) -> FrostGroupFixture {
    let mut rng = ChaChaRng06::from_seed(seed);
    let mut r1_secs = BTreeMap::new();
    let mut r1_pkgs = BTreeMap::new();
    for id in 1u16..=3 {
        let (s, p) = dkg_part1(id, 2, 3, &mut rng).unwrap();
        let ident = participant_id(id).unwrap();
        r1_secs.insert(ident, s);
        r1_pkgs.insert(ident, p);
    }

    let mut r2_secs = BTreeMap::new();
    let mut r2_inbox: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
    for id in 1u16..=3 {
        let ident = participant_id(id).unwrap();
        let mut others = r1_pkgs.clone();
        others.remove(&ident);
        let (r2s, r2_out) = dkg_part2(r1_secs.remove(&ident).unwrap(), &others).unwrap();
        r2_secs.insert(ident, r2s);
        for (to, pkg) in r2_out {
            r2_inbox.entry(to).or_default().insert(ident, pkg);
        }
    }

    let mut key_packages = BTreeMap::new();
    let mut pub_key_pkg = None;
    for id in 1u16..=3 {
        let ident = participant_id(id).unwrap();
        let mut others = r1_pkgs.clone();
        others.remove(&ident);
        let (kp, pkp) = dkg_part3(&r2_secs[&ident], &others, &r2_inbox[&ident]).unwrap();
        key_packages.insert(id, kp);
        pub_key_pkg = Some(pkp);
    }

    let pub_key_pkg = pub_key_pkg.unwrap();
    let group_fvk = derive_orchard_fvk(&pub_key_pkg, &group_salt).unwrap();

    FrostGroupFixture {
        key_packages,
        pub_key_pkg,
        group_fvk,
    }
}

/// Builds a REAL Zcash mainnet v5 (NU6) Orchard-to-Orchard ZIP-374 PCZT spending a note owned
/// by the 2-of-3 FROST group `FullViewingKey` (with NO single-sig `SpendingKey`!).
///
/// Returns `(finalized_pczt, unfinalized_pczt_with_dummy_sk, real_spend_action_index)`.
fn build_real_orchard_pczt(
    fvk: &FullViewingKey,
    spend_value_zats: u64,
    recipient_value_zats: u64,
    change_value_zats: u64,
    memo_text: &str,
    rng_seed: [u8; 32],
) -> (Pczt, Pczt, usize) {
    let mut rng = ChaChaRng10::from_seed(rng_seed);

    let vault_ext_addr = fvk.address_at(0u32, Scope::External);
    let vault_change_addr = fvk.address_at(0u32, Scope::Internal);
    let vault_ivk = fvk.to_ivk(Scope::External);
    let vault_ovk_ext = fvk.to_ovk(Scope::External);
    let vault_ovk_int = fvk.to_ovk(Scope::Internal);

    // Construct an unrelated external recipient Orchard address.
    let ext_sk = orchard::keys::SpendingKey::from_bytes([0xEE; 32]).unwrap();
    let ext_fvk = FullViewingKey::from(&ext_sk);
    let external_recipient = ext_fvk.address_at(0u32, Scope::External);

    // 1. Mint a real Orchard note addressed to our FROST group vault.
    let note = {
        let mut mint_builder = orchard::builder::Builder::new(
            orchard::builder::BundleType::DEFAULT,
            BundleVersion::orchard_v2(),
            BundleVersion::orchard_v2().default_flags(),
            Anchor::empty_tree(),
        )
        .unwrap();
        mint_builder
            .add_output(
                None,
                vault_ext_addr,
                NoteValue::from_raw(spend_value_zats),
                Memo::Empty.encode().into_bytes(),
            )
            .unwrap();
        let (bundle, meta) = mint_builder.build::<i64>(&mut rng).unwrap().unwrap();
        let action = bundle
            .actions()
            .get(meta.output_action_index(0).unwrap())
            .unwrap();
        let domain = OrchardDomain::for_action(action);
        let (note, _, _) = try_note_decryption(&domain, &vault_ivk.prepare(), action).unwrap();
        note
    };

    // 2. Construct valid Orchard MerklePath + Anchor for that note at leaf position 0.
    let cmx: ExtractedNoteCommitment = note.commitment().into();
    let merkle_path = MerklePath::from_parts(0, [MerkleHashOrchard::empty_leaf(); 32]);
    let anchor = merkle_path.root(cmx);

    // 3. Build a real Zcash v5 (NU6, height 2_800_000) Orchard-to-Orchard PCZT via zcash_primitives!
    let memo_bytes: MemoBytes = memo_text.parse::<Memo>().unwrap().into();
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
        .unwrap();
    tx_builder
        .add_orchard_output::<zip317::FeeRule>(
            Some(vault_ovk_ext),
            external_recipient,
            Zatoshis::const_from_u64(recipient_value_zats),
            memo_bytes,
        )
        .unwrap();
    tx_builder
        .add_orchard_output::<zip317::FeeRule>(
            Some(vault_ovk_int),
            vault_change_addr,
            Zatoshis::const_from_u64(change_value_zats),
            MemoBytes::empty(),
        )
        .unwrap();

    let PcztResult {
        pczt_parts,
        orchard_meta,
        ..
    } = tx_builder
        .build_for_pczt(&mut rng, &zip317::FeeRule::standard())
        .unwrap();

    let real_spend_idx = orchard_meta.spend_action_index(0).unwrap();
    let unfinalized_pczt = Creator::build_from_parts(pczt_parts).unwrap();
    let finalized_pczt = IoFinalizer::new(unfinalized_pczt.clone())
        .finalize_io(&mut rng)
        .unwrap();

    (finalized_pczt, unfinalized_pczt, real_spend_idx)
}

fn provision_tropic_signer(
    id: u16,
    fixture: &FrostGroupFixture,
    pin: &[u8],
    rng: &mut ChaChaRng06,
) -> HardwareFrostSigner<Tropic01Simulator> {
    let mut se = Tropic01Simulator::new([id as u8; 32]);
    se.open_secure_channel(&[0x50u8.wrapping_add(id as u8); 32])
        .unwrap();
    se.provision_vault(pin, &[0x90u8.wrapping_add(id as u8); 32])
        .unwrap();
    let mut signer = HardwareFrostSigner::new(se, id);
    signer
        .seal_key_package(
            pin,
            &fixture.key_packages[&id],
            fixture.pub_key_pkg.clone(),
            fixture.group_fvk.fvk.clone(),
            rng,
        )
        .unwrap();
    signer
}

fn provision_optiga_signer(
    id: u16,
    fixture: &FrostGroupFixture,
    pin: &[u8],
    rng: &mut ChaChaRng06,
) -> HardwareFrostSigner<OptigaTrustMSimulator> {
    let mut se = OptigaTrustMSimulator::new([0xA0u8 + id as u8; 32], [0xB0u8 + id as u8; 32]);
    se.open_secure_channel(&[0x60u8.wrapping_add(id as u8); 32])
        .unwrap();
    se.provision_vault(pin, &[0xC0u8.wrapping_add(id as u8); 32])
        .unwrap();
    let mut signer = HardwareFrostSigner::new(se, id);
    signer
        .seal_key_package(
            pin,
            &fixture.key_packages[&id],
            fixture.pub_key_pkg.clone(),
            fixture.group_fvk.fvk.clone(),
            rng,
        )
        .unwrap();
    signer
}

#[test]
fn e2e_real_zip374_pczt_zip244_sighash_and_heterogeneous_2_of_3_frost_redpallas_signing() {
    let fixture = run_2_of_3_dkg([0x01; 32], [0x77; 32]);
    let mut rng = ChaChaRng06::from_seed([0x02; 32]);

    // Build real Zcash v5 Orchard-to-Orchard PCZT:
    // Spend: 1_000_000 zats -> External: 150_000 zats (with memo) + Change: 840_000 zats + Fee: 10_000 zats (ZIP-317)
    let memo_text = "ZCG FROST 2-of-3 Hardware Signer";
    let (pczt, unfinalized_pczt, spend_idx) = build_real_orchard_pczt(
        &fixture.group_fvk.fvk,
        1_000_000,
        150_000,
        840_000,
        memo_text,
        [0x03; 32],
    );
    let pczt_bytes = pczt.clone().serialize().unwrap();

    // 0. Unfinalized PCZT (contains dummy_sk) MUST be rejected per ZIP-374!
    let unfin_bytes = unfinalized_pczt.serialize().unwrap();
    assert_eq!(
        verify_pczt(&unfin_bytes, Some(&fixture.group_fvk.fvk), None),
        Err(SignerError::PcztContainsDummySk)
    );

    // 1. Reference official upstream ZIP-244 shielded sighash from `pczt::roles::signer::Signer`.
    let official_signer = PcztSigner::new(pczt.clone()).unwrap();
    let official_sighash = official_signer.shielded_sighash();

    // 2. Provision Signer 1 (TROPIC01) and Signer 3 (OPTIGA Trust M) — heterogeneous SE interop!
    let pin1 = b"246810";
    let pin3 = b"135791";
    let mut signer1 = provision_tropic_signer(1, &fixture, pin1, &mut rng);
    let mut signer3 = provision_optiga_signer(3, &fixture, pin3, &mut rng);

    assert_eq!(signer1.se().capabilities().kind, SeKind::Tropic01);
    assert_eq!(
        signer1.se().capabilities().encrypted_channel_protocol,
        ChannelProtocol::NoiseXxX25519ChaCha20Poly1305
    );
    assert_eq!(signer3.se().capabilities().kind, SeKind::OptigaTrustM);
    assert_eq!(
        signer3.se().capabilities().encrypted_channel_protocol,
        ChannelProtocol::OptigaShieldedI2c
    );

    // 3. Transport PCZT via Khadim #490 CBOR InteropEnvelope (`ur:zcash-pczt`)
    let session_id = [0x99u8; 16];
    let pczt_env = InteropEnvelope::new(InteropPayload::Pczt(PcztEnvelope {
        session_id,
        pczt_bytes: pczt_bytes.clone(),
    }))
    .unwrap();
    assert_eq!(pczt_env.ur_type_str(), "zcash-pczt");
    let pczt_wire = pczt_env.encode_cbor().unwrap();
    let decoded_pczt_env = InteropEnvelope::decode_cbor(&pczt_wire).unwrap();
    let received_pczt_bytes = match decoded_pczt_env.payload {
        InteropPayload::Pczt(p) => p.pczt_bytes,
        _ => unreachable!(),
    };

    // 4. Hardware clear-signing inspection & BIT-FOR-BIT ZIP-244 digest match!
    let summary = signer1.inspect_pczt(&received_pczt_bytes, None).unwrap();
    assert_eq!(
        summary.sighash, official_sighash,
        "no_std ZIP-244 sighash MUST match official zcash_primitives bit-for-bit!"
    );
    assert_eq!(summary.total_orchard_spend_zatoshis, 1_000_000);
    assert_eq!(summary.external_output_zatoshis, 150_000);
    assert_eq!(summary.change_zatoshis, 840_000);
    assert_eq!(summary.fee_zatoshis, 10_000);
    assert_eq!(summary.outputs.len(), 2);

    let ext_out = summary.outputs.iter().find(|o| !o.is_change).unwrap();
    assert_eq!(ext_out.value_zatoshis, 150_000);
    assert!(ext_out.cmx_verified);
    assert_eq!(ext_out.memo_utf8.as_deref(), Some(memo_text));

    let chg_out = summary.outputs.iter().find(|o| o.is_change).unwrap();
    assert_eq!(chg_out.value_zatoshis, 840_000);
    assert!(chg_out.cmx_verified);

    let spend_action = &summary.signable_actions[spend_idx];
    let alpha_bytes = spend_action
        .alpha
        .expect("real spend action must carry alpha randomizer");

    // 5. FROST Round 1 on both hardware signers (advancing hardware monotonic counter 0 -> 1!)
    let r1_s1 = signer1
        .round1_commit(pin1, summary.sighash, spend_idx, &mut rng)
        .unwrap();
    let r1_s3 = signer3
        .round1_commit(pin3, summary.sighash, spend_idx, &mut rng)
        .unwrap();
    assert_eq!(r1_s1.se_epoch, 1);
    assert_eq!(r1_s3.se_epoch, 1);
    assert_eq!(signer1.se().current_monotonic_epoch().unwrap(), 1);
    assert_eq!(signer3.se().current_monotonic_epoch().unwrap(), 1);
    assert!(signer1.se().bus_frames_encrypted() > 0);
    assert!(signer3.se().bus_frames_encrypted() > 0);

    // Transport Round 1 over CBOR envelopes (`ur:zcash-frost-r1`)
    let r1_env1 = InteropEnvelope::new(InteropPayload::SigningRound1(SigningRound1Envelope {
        session_id,
        participant_id: 1,
        sighash: summary.sighash,
        action_index: spend_idx as u32,
        se_epoch: r1_s1.se_epoch,
        commitments_bytes: r1_s1.commitments_bytes.clone(),
    }))
    .unwrap();
    assert_eq!(r1_env1.ur_type_str(), "zcash-frost-r1");
    let r1_decoded1 = InteropEnvelope::decode_cbor(&r1_env1.encode_cbor().unwrap()).unwrap();
    let comm1_bytes = match r1_decoded1.payload {
        InteropPayload::SigningRound1(r) => r.commitments_bytes,
        _ => unreachable!(),
    };
    let comm1 =
        frost_signer_core::frost_ceremony::SigningCommitments::deserialize(&comm1_bytes).unwrap();

    let mut all_commitments = BTreeMap::new();
    all_commitments.insert(r1_s1.identifier, comm1);
    all_commitments.insert(r1_s3.identifier, r1_s3.commitments);

    // 6. FROST Round 2 on both hardware signers (using the PCZT action's real `alpha` randomizer)
    let r2_s1 = signer1
        .round2_sign_pczt(
            pin1,
            &received_pczt_bytes,
            spend_idx,
            &all_commitments,
            SpendRandomization::ExplicitAlpha(alpha_bytes),
        )
        .unwrap();
    let r2_s3 = signer3
        .round2_sign_pczt(
            pin3,
            &received_pczt_bytes,
            spend_idx,
            &all_commitments,
            SpendRandomization::ExplicitAlpha(alpha_bytes),
        )
        .unwrap();

    // Active Round-1 sessions MUST be consumed & zeroized after Round 2!
    assert!(!signer1.has_active_round1_session());
    assert!(!signer3.has_active_round1_session());

    // Transport Round 2 over CBOR envelopes (`ur:zcash-frost-r2`)
    let r2_env1 = InteropEnvelope::new(InteropPayload::SigningRound2(SigningRound2Envelope {
        session_id,
        participant_id: 1,
        sighash: summary.sighash,
        action_index: spend_idx as u32,
        se_epoch: r2_s1.se_epoch,
        randomizer_bytes: r2_s1.randomizer_bytes,
        signature_share_bytes: r2_s1.signature_share_bytes.clone(),
    }))
    .unwrap();
    assert_eq!(r2_env1.ur_type_str(), "zcash-frost-r2");
    let _ = InteropEnvelope::decode_cbor(&r2_env1.encode_cbor().unwrap()).unwrap();

    // 7. Coordinator aggregates the 2-of-3 RedPallas signature shares and verifies!
    let mut sig_shares = BTreeMap::new();
    sig_shares.insert(r2_s1.identifier, r2_s1.signature_share);
    sig_shares.insert(r2_s3.identifier, r2_s3.signature_share);

    let randomizer =
        frost_signer_core::frost_ceremony::Randomizer::deserialize(&alpha_bytes).unwrap();
    let randomized_params = frost_signer_core::frost_ceremony::RandomizedParams::from_randomizer(
        fixture.pub_key_pkg.verifying_key(),
        randomizer,
    );

    let final_sig = aggregate_and_verify_orchard_signature(
        &summary.sighash,
        &all_commitments,
        &sig_shares,
        &fixture.pub_key_pkg,
        &randomized_params,
    )
    .expect("2-of-3 RedPallas signature must aggregate & verify");

    // 8. Apply the aggregated 2-of-3 FROST signature straight into official upstream `pczt::Signer`!
    // Upstream `pczt::Signer::apply_orchard_spend_auth_signature` cryptographically validates the
    // signature against `action.spend().rk()` and `official_sighash`!
    let mut official_signer = PcztSigner::new(pczt).unwrap();
    official_signer
        .apply_orchard_spend_auth_signature(&SpendAuthSignature::from_parts(
            ValuePool::Orchard,
            spend_idx,
            final_sig,
        ))
        .expect("official upstream pczt Signer MUST accept our 2-of-3 FROST RedPallas signature!");
    let signed_pczt = official_signer.finish();

    // 9. Extra direct Orchard RedPallas verification check on the finalized PCZT bytes!
    let signed_action = &signed_pczt.orchard().actions()[spend_idx];
    let rk = OrchardVk::<SpendAuth>::try_from(*signed_action.spend().rk()).unwrap();
    let sig = OrchardSig::<SpendAuth>::from(signed_action.spend().spend_auth_sig().unwrap());
    rk.verify(&official_sighash, &sig)
        .expect("direct orchard::primitives::redpallas verify must pass");
}

#[test]
fn negative_tampered_pczt_outputs_rk_and_sighash_rejected() {
    let fixture = run_2_of_3_dkg([0x21; 32], [0x22; 32]);
    let mut rng = ChaChaRng06::from_seed([0x23; 32]);
    let pin = b"112233";

    let (pczt, _, spend_idx) = build_real_orchard_pczt(
        &fixture.group_fvk.fvk,
        1_000_000,
        150_000,
        840_000,
        "legitimate payment",
        [0x24; 32],
    );
    let valid_bytes = pczt.clone().serialize().unwrap();
    let valid_summary = verify_pczt(&valid_bytes, Some(&fixture.group_fvk.fvk), None).unwrap();

    // Attack 1: Expected sighash mismatch (e.g., host swapped tx between Round 1 and Round 2!)
    let mut wrong_sighash = valid_summary.sighash;
    wrong_sighash[0] ^= 0x01;
    assert_eq!(
        verify_pczt(
            &valid_bytes,
            Some(&fixture.group_fvk.fvk),
            Some(&wrong_sighash)
        ),
        Err(SignerError::PcztSighashMismatch)
    );

    // Attack 2: Malicious host builds a second PCZT with altered recipient amount (300_000 vs 150_000)
    // and tries to slip it into Round 2 after Round 1 committed to the legitimate sighash!
    let (tampered_pczt, _, _) = build_real_orchard_pczt(
        &fixture.group_fvk.fvk,
        1_000_000,
        300_000,
        690_000,
        "evil payment",
        [0x25; 32],
    );
    let tampered_bytes = tampered_pczt.serialize().unwrap();

    let mut signer = provision_tropic_signer(1, &fixture, pin, &mut rng);
    let r1 = signer
        .round1_commit(pin, valid_summary.sighash, spend_idx, &mut rng)
        .unwrap();
    assert!(signer.has_active_round1_session());

    let mut comms = BTreeMap::new();
    comms.insert(r1.identifier, r1.commitments);
    let alpha = valid_summary.signable_actions[spend_idx].alpha.unwrap();

    let res = signer.round2_sign_pczt(
        pin,
        &tampered_bytes,
        spend_idx,
        &comms,
        SpendRandomization::ExplicitAlpha(alpha),
    );
    assert_eq!(res, Err(SignerError::PcztSighashMismatch));
    // Nonce MUST be zeroized & discarded even when Round 2 fails!
    assert!(!signer.has_active_round1_session());

    // Attack 3: Tamper raw serialized PCZT bytes (corrupted value or cmx) -> MUST fail cleanly!
    let mut corrupted = valid_bytes.clone();
    let mid = corrupted.len() / 2;
    corrupted[mid] ^= 0xFF;
    assert!(verify_pczt(&corrupted, Some(&fixture.group_fvk.fvk), None).is_err());

    // Attack 4: Verify wrong FVK (different group ak) fails rk / nullifier verification!
    let other_fixture = run_2_of_3_dkg([0xFE; 32], [0xFD; 32]);
    let wrong_fvk_res = verify_pczt(&valid_bytes, Some(&other_fixture.group_fvk.fvk), None);
    assert!(
        matches!(
            wrong_fvk_res,
            Err(SignerError::PcztRkMismatch { .. }) | Err(SignerError::PcztNullifierMismatch { .. })
        ),
        "expected PcztRkMismatch or PcztNullifierMismatch, got {wrong_fvk_res:?}"
    );

    // Attack 5: Wrong alpha randomizer supplied in Round 2 -> REJECTED!
    let r1_again = signer
        .round1_commit(pin, valid_summary.sighash, spend_idx, &mut rng)
        .unwrap();
    let mut comms2 = BTreeMap::new();
    comms2.insert(r1_again.identifier, r1_again.commitments);
    let mut bad_alpha = alpha;
    bad_alpha[0] ^= 0x01;
    let bad_alpha_res = signer.round2_sign_pczt(
        pin,
        &valid_bytes,
        spend_idx,
        &comms2,
        SpendRandomization::ExplicitAlpha(bad_alpha),
    );
    assert_eq!(bad_alpha_res, Err(SignerError::InvalidRandomizer));
    assert!(!signer.has_active_round1_session());
}

#[test]
fn negative_flash_snapshot_rollback_rejected_by_se_monotonic_counter() {
    let fixture = run_2_of_3_dkg([0x31; 32], [0x32; 32]);
    let mut rng = ChaChaRng06::from_seed([0x33; 32]);
    let pin = b"556677";

    let (pczt, _, spend_idx) = build_real_orchard_pczt(
        &fixture.group_fvk.fvk,
        1_000_000,
        100_000,
        890_000,
        "rollback test",
        [0x34; 32],
    );
    let pczt_bytes = pczt.serialize().unwrap();
    let summary = verify_pczt(&pczt_bytes, Some(&fixture.group_fvk.fvk), None).unwrap();

    // Test rollback defense on BOTH TROPIC01 and OPTIGA Trust M!
    let mut tropic_signer = provision_tropic_signer(1, &fixture, pin, &mut rng);
    let snapshot_epoch = tropic_signer.last_known_epoch();
    assert_eq!(snapshot_epoch, 0);

    // Legitimate Round 1 advances hardware monotonic counter 0 -> 1.
    let r1 = tropic_signer
        .round1_commit(pin, summary.sighash, spend_idx, &mut rng)
        .unwrap();
    assert_eq!(r1.se_epoch, 1);
    assert_eq!(tropic_signer.se().current_monotonic_epoch().unwrap(), 1);

    // ATTACK: Evil-maid restores MCU internal flash back to snapshot_epoch (0) to force nonce reuse!
    // The SE's hardware monotonic counter is STILL 1 (physical NVM inside TROPIC01).
    tropic_signer.restore_public_state(
        fixture.pub_key_pkg.clone(),
        fixture.group_fvk.fvk.clone(),
        snapshot_epoch,
    );

    let rollback_err = tropic_signer.round1_commit(pin, summary.sighash, spend_idx, &mut rng);
    assert_eq!(
        rollback_err,
        Err(SignerError::Se(SeError::RollbackDetected {
            expected_min_epoch: 1,
            observed_epoch: 0,
        }))
    );
    assert!(!tropic_signer.has_active_round1_session());

    // Same rollback defense verified on OPTIGA Trust M fallback!
    let mut optiga_signer = provision_optiga_signer(2, &fixture, pin, &mut rng);
    let r1_opt = optiga_signer
        .round1_commit(pin, summary.sighash, spend_idx, &mut rng)
        .unwrap();
    assert_eq!(r1_opt.se_epoch, 1);
    optiga_signer.restore_public_state(
        fixture.pub_key_pkg.clone(),
        fixture.group_fvk.fvk.clone(),
        0,
    );
    assert_eq!(
        optiga_signer.round1_commit(pin, summary.sighash, spend_idx, &mut rng),
        Err(SignerError::Se(SeError::RollbackDetected {
            expected_min_epoch: 1,
            observed_epoch: 0,
        }))
    );

    // Also verify Round-2 single-use enforcement: calling round2 twice fails on the 2nd attempt!
    let mut single_use_signer = provision_tropic_signer(1, &fixture, pin, &mut rng);
    let r1_once = single_use_signer
        .round1_commit(pin, summary.sighash, spend_idx, &mut rng)
        .unwrap();
    let mut comms = BTreeMap::new();
    comms.insert(r1_once.identifier, r1_once.commitments);
    let alpha = summary.signable_actions[spend_idx].alpha.unwrap();

    // First Round 2 succeeds (even with 1 commitment in map, frost::round2::sign rejects < min_signers,
    // so include a second valid commitment from signer 2).
    let mut signer2 = provision_tropic_signer(2, &fixture, pin, &mut rng);
    let r1_two = signer2
        .round1_commit(pin, summary.sighash, spend_idx, &mut rng)
        .unwrap();
    comms.insert(r1_two.identifier, r1_two.commitments);

    let first_r2 = single_use_signer.round2_sign_pczt(
        pin,
        &pczt_bytes,
        spend_idx,
        &comms,
        SpendRandomization::ExplicitAlpha(alpha),
    );
    assert!(first_r2.is_ok());

    let replay_r2 = single_use_signer.round2_sign_pczt(
        pin,
        &pczt_bytes,
        spend_idx,
        &comms,
        SpendRandomization::ExplicitAlpha(alpha),
    );
    assert_eq!(replay_r2, Err(SignerError::NoActiveRound1Session));
}

#[test]
fn negative_pin_bruteforce_hits_retry_cap_and_permanently_wipes_vault() {
    let fixture = run_2_of_3_dkg([0x41; 32], [0x42; 32]);
    let mut rng = ChaChaRng06::from_seed([0x43; 32]);
    let good_pin = b"884422";

    // Test TROPIC01 PIN lockout & irreversible wipe
    let mut signer = provision_tropic_signer(1, &fixture, good_pin, &mut rng);
    assert!(!signer.se().is_wiped());
    assert!(!signer.se().is_kek_zeroized());
    assert_eq!(signer.se().nvm_slot_count(), 2);
    assert_eq!(signer.se().pin_retries_remaining(), 5);

    for expected_left in (1u8..=4).rev() {
        let res = signer.se_mut().unlock_and_derive_kek(b"000000");
        assert_eq!(
            res.unwrap_err(),
            SeError::WrongPin {
                retries_remaining: expected_left
            }
        );
    }

    // 5th wrong PIN MUST permanently wipe KEK + all NVM slots!
    let final_res = signer.se_mut().unlock_and_derive_kek(b"999999");
    assert_eq!(final_res.unwrap_err(), SeError::PinLockedOutAndWiped);
    assert!(signer.se().is_wiped());
    assert!(signer.se().is_kek_zeroized());
    assert_eq!(signer.se().nvm_slot_count(), 0);
    assert!(!signer.se().is_channel_open());

    // Even trying to re-open channel or unlock with the originally valid PIN MUST fail forever!
    assert_eq!(
        signer.se_mut().open_secure_channel(&[0x77; 32]),
        Err(SeError::VaultWiped)
    );
    assert_eq!(
        signer.se_mut().unlock_and_derive_kek(good_pin).unwrap_err(),
        SeError::VaultWiped
    );
    assert_eq!(
        signer.se().read_nvm_slot(SHARE_SLOT_KEY_PACKAGE),
        Err(SeError::VaultWiped)
    );

    // Same PIN brute-force wipe check for OPTIGA Trust M fallback!
    let mut optiga_signer = provision_optiga_signer(2, &fixture, good_pin, &mut rng);
    assert!(!optiga_signer.se().is_kek_zeroized());
    for expected_left in (1u8..=4).rev() {
        assert_eq!(
            optiga_signer
                .se_mut()
                .unlock_and_derive_kek(b"wrongpin")
                .unwrap_err(),
            SeError::WrongPin {
                retries_remaining: expected_left
            }
        );
    }
    assert_eq!(
        optiga_signer
            .se_mut()
            .unlock_and_derive_kek(b"wrongpin")
            .unwrap_err(),
        SeError::PinLockedOutAndWiped
    );
    assert!(optiga_signer.se().is_wiped());
    assert!(optiga_signer.se().is_kek_zeroized());
}

#[test]
fn hardware_attestation_and_active_tamper_wipe_verified() {
    let fixture = run_2_of_3_dkg([0x51; 32], [0x52; 32]);
    let mut rng = ChaChaRng06::from_seed([0x53; 32]);
    let pin = b"771199";

    let mut tropic = provision_tropic_signer(1, &fixture, pin, &mut rng);
    let optiga = provision_optiga_signer(2, &fixture, pin, &mut rng);

    let challenge = [0xAB; 32];
    let att_t = tropic.se().attest(&challenge).unwrap();
    att_t.verify(&challenge).expect("TROPIC01 attestation valid");

    let att_o = optiga.se().attest(&challenge).unwrap();
    att_o
        .verify(&challenge)
        .expect("OPTIGA Trust M attestation valid");

    // Wrong challenge rejected
    assert_eq!(att_t.verify(&[0xAC; 32]), Err(SeError::AttestationFailed));
    // Tampered epoch rejected
    let mut bad_att = att_t;
    bad_att.monotonic_epoch += 1;
    assert_eq!(bad_att.verify(&challenge), Err(SeError::AttestationFailed));
    // Tampered signature rejected
    let mut bad_sig = att_o;
    bad_sig.signature[0] ^= 0x80;
    assert_eq!(bad_sig.verify(&challenge), Err(SeError::AttestationFailed));

    // Active tamper wipe (`TAMP_IN`) mid-signing destroys SRAM nonces + SE KEK + NVM!
    let _ = tropic
        .round1_commit(pin, [0x44; 32], 0, &mut rng)
        .unwrap();
    assert!(tropic.has_active_round1_session());
    tropic.emergency_tamper_wipe().unwrap();
    assert!(!tropic.has_active_round1_session());
    assert!(tropic.fvk().is_none());
    assert!(tropic.se().is_wiped());
    assert!(tropic.se().is_kek_zeroized());
    assert_eq!(tropic.se().nvm_slot_count(), 0);
}

#[test]
fn zip312_commitment_bound_randomizer_seed_mode_verified() {
    // Also exercise the commitment-bound ZIP-312 randomizer seed workflow (Khadim #490 / frost-zec)
    // where RandomizedParams::new_from_commitments derives `alpha` and the hardware signer checks
    // `RandomizedParams::regenerate_from_seed_and_commitments` before calling `sign_with_randomizer_seed`!
    let fixture = run_2_of_3_dkg([0x61; 32], [0x62; 32]);
    let mut rng = ChaChaRng06::from_seed([0x63; 32]);
    let pin = b"314159";

    let mut s1 = provision_tropic_signer(1, &fixture, pin, &mut rng);
    let mut s2 = provision_optiga_signer(2, &fixture, pin, &mut rng);

    let sighash = [0xDE; 32];
    let r1_1 = s1.round1_commit(pin, sighash, 0, &mut rng).unwrap();
    let r1_2 = s2.round1_commit(pin, sighash, 0, &mut rng).unwrap();

    let mut comms = BTreeMap::new();
    comms.insert(r1_1.identifier, r1_1.commitments);
    comms.insert(r1_2.identifier, r1_2.commitments);

    let (params, seed) =
        create_randomized_params_from_commitments(&fixture.pub_key_pkg, &comms, &mut rng).unwrap();
    assert_eq!(seed.len(), 32);

    // Verify deterministic regeneration matches identically
    let regen = frost_signer_core::frost_ceremony::RandomizedParams::regenerate_from_seed_and_commitments(
        fixture.pub_key_pkg.verifying_key(),
        &seed,
        &comms,
    )
    .unwrap();
    assert_eq!(
        params.randomized_verifying_key().serialize().unwrap(),
        regen.randomized_verifying_key().serialize().unwrap()
    );
    assert_eq!(params.randomizer().serialize(), regen.randomizer().serialize());

    // Passing a RandomizerSeed whose derived rk does NOT match a real PCZT's action.rk MUST be rejected!
    let (pczt, _, spend_idx) = build_real_orchard_pczt(
        &fixture.group_fvk.fvk,
        1_000_000,
        120_000,
        870_000,
        "seed mismatch test",
        [0x64; 32],
    );
    let pczt_bytes = pczt.serialize().unwrap();
    let summary = verify_pczt(&pczt_bytes, Some(&fixture.group_fvk.fvk), None).unwrap();

    let r1_a = s1
        .round1_commit(pin, summary.sighash, spend_idx, &mut rng)
        .unwrap();
    let r1_b = s2
        .round1_commit(pin, summary.sighash, spend_idx, &mut rng)
        .unwrap();
    let mut comms_pczt = BTreeMap::new();
    comms_pczt.insert(r1_a.identifier, r1_a.commitments);
    comms_pczt.insert(r1_b.identifier, r1_b.commitments);

    let (_, unrelated_seed) =
        create_randomized_params_from_commitments(&fixture.pub_key_pkg, &comms_pczt, &mut rng)
            .unwrap();
    let err = s1.round2_sign_pczt(
        pin,
        &pczt_bytes,
        spend_idx,
        &comms_pczt,
        SpendRandomization::RandomizerSeed(unrelated_seed),
    );
    assert_eq!(
        err,
        Err(SignerError::PcztRkMismatch {
            action_index: spend_idx
        })
    );
    assert!(!s1.has_active_round1_session());
}

#[test]
fn negative_malformed_and_oversized_pczt_rejected_without_panics() {
    // Empty, truncated, bad magic, oversized buffers must return clean Err without panicking.
    assert!(matches!(
        verify_pczt(&[], None, None),
        Err(SignerError::InvalidPczt(_))
    ));
    assert!(matches!(
        verify_pczt(b"NOT_A_PCZT", None, None),
        Err(SignerError::InvalidPczt(_))
    ));
    assert!(matches!(
        verify_pczt(b"PCZT\x01\x00\x00\x00\xFF\xFF", None, None),
        Err(SignerError::InvalidPczt(_))
    ));
    let huge = vec![0u8; frost_signer_core::MAX_PCZT_BYTES + 1];
    assert!(matches!(
        verify_pczt(&huge, None, None),
        Err(SignerError::InvalidPczt(_))
    ));

    // Unopened SE channel MUST reject provisioning, unlock, epoch advance, and attestation.
    let mut se = Tropic01Simulator::new([0x7A; 32]);
    assert_eq!(
        se.provision_vault(b"123456", &[0x11; 32]),
        Err(SeError::ChannelNotEstablished)
    );
    assert_eq!(
        se.unlock_and_derive_kek(b"123456").unwrap_err(),
        SeError::ChannelNotEstablished
    );
    assert_eq!(
        se.advance_monotonic_epoch(0),
        Err(SeError::ChannelNotEstablished)
    );
    assert_eq!(
        se.attest(&[0x22; 32]),
        Err(SeError::ChannelNotEstablished)
    );
}

#[test]
fn regression_1a_1b_1c_redacted_pczt_blind_drain_and_dummy_spend_rejected() {
    let fixture = run_2_of_3_dkg([0x81; 32], [0x82; 32]);
    let mut rng = ChaChaRng06::from_seed([0x83; 32]);
    let pin = b"654321";

    let (pczt, _, spend_idx) = build_real_orchard_pczt(
        &fixture.group_fvk.fvk,
        1_000_000,
        150_000,
        840_000,
        "audit regression 1",
        [0x84; 32],
    );
    let other_action_idx = 1 - spend_idx;

    // Repro 1A: Malicious host strips rcv, output_recipient, output_value, output_rseed
    // on the 840,000-zat action to try to make an invisible drain!
    let pczt_1a = Redactor::new(pczt.clone())
        .redact_orchard_with(|mut orchard| {
            orchard.redact_action(other_action_idx, |mut action| {
                action.clear_rcv();
                action.clear_output_recipient();
                action.clear_output_value();
                action.clear_output_rseed();
            });
        })
        .finish();
    let bytes_1a = pczt_1a.serialize().unwrap();
    assert!(
        matches!(
            verify_pczt(&bytes_1a, Some(&fixture.group_fvk.fvk), None),
            Err(SignerError::InvalidPczt(_))
        ),
        "Repro 1A stripped-action blind drain MUST be rejected fail-closed"
    );

    // Confirm HardwareFrostSigner::round2_sign_pczt ALSO refuses to sign the stripped PCZT!
    let mut signer1 = provision_tropic_signer(1, &fixture, pin, &mut rng);
    let summary_valid = verify_pczt(
        &pczt.clone().serialize().unwrap(),
        Some(&fixture.group_fvk.fvk),
        None,
    )
    .unwrap();
    let r1 = signer1
        .round1_commit(pin, summary_valid.sighash, spend_idx, &mut rng)
        .unwrap();
    let mut comms = BTreeMap::new();
    comms.insert(r1.identifier, r1.commitments);
    let alpha = summary_valid.signable_actions[spend_idx].alpha.unwrap();
    assert!(matches!(
        signer1.round2_sign_pczt(
            pin,
            &bytes_1a,
            spend_idx,
            &comms,
            SpendRandomization::ExplicitAlpha(alpha),
        ),
        Err(SignerError::InvalidPczt(_))
    ));
    assert!(!signer1.has_active_round1_session());

    // Repro 1B: Malicious host strips only rcv + output_rseed to bypass cv_net and cmx verification.
    let pczt_1b = Redactor::new(pczt.clone())
        .redact_orchard_with(|mut orchard| {
            orchard.redact_action(other_action_idx, |mut action| {
                action.clear_rcv();
                action.clear_output_rseed();
            });
        })
        .finish();
    assert!(
        matches!(
            verify_pczt(&pczt_1b.serialize().unwrap(), Some(&fixture.group_fvk.fvk), None),
            Err(SignerError::InvalidPczt(_))
        ),
        "Repro 1B unverified cmx / missing rcv MUST be rejected"
    );

    // Also reject if only output_rseed is stripped (even with rcv intact!)
    let pczt_no_rseed = Redactor::new(pczt.clone())
        .redact_orchard_with(|mut orchard| {
            orchard.redact_action(other_action_idx, |mut action| {
                action.clear_output_rseed();
            });
        })
        .finish();
    assert!(matches!(
        verify_pczt(
            &pczt_no_rseed.serialize().unwrap(),
            Some(&fixture.group_fvk.fvk),
            None
        ),
        Err(SignerError::InvalidPczt(_))
    ));

    // Also reject if spend.alpha or spend.rho is stripped from a real spend!
    let pczt_no_alpha = Redactor::new(pczt.clone())
        .redact_orchard_with(|mut orchard| {
            orchard.redact_action(spend_idx, |mut action| {
                action.clear_spend_alpha();
            });
        })
        .finish();
    assert_eq!(
        verify_pczt(
            &pczt_no_alpha.serialize().unwrap(),
            Some(&fixture.group_fvk.fvk),
            None
        ),
        Err(SignerError::MissingRandomizerAlpha {
            action_index: spend_idx
        })
    );

    // Repro 1C: Refusing to sign a dummy spend action in round2_sign_pczt!
    let valid_bytes = pczt.serialize().unwrap();
    let r1_dummy = signer1
        .round1_commit(pin, summary_valid.sighash, other_action_idx, &mut rng)
        .unwrap();
    let mut dummy_comms = BTreeMap::new();
    dummy_comms.insert(r1_dummy.identifier, r1_dummy.commitments);
    let dummy_res = signer1.round2_sign_pczt(
        pin,
        &valid_bytes,
        other_action_idx,
        &dummy_comms,
        SpendRandomization::ExplicitAlpha(alpha),
    );
    assert_eq!(
        dummy_res,
        Err(SignerError::InvalidPczt(
            "refusing to sign dummy Orchard spend action"
        ))
    );
    assert!(!signer1.has_active_round1_session());
}

#[test]
fn regression_2_spoofed_and_mismatched_user_address_rejected() {
    let fixture = run_2_of_3_dkg([0x91; 32], [0x92; 32]);
    let (pczt, _, _) = build_real_orchard_pczt(
        &fixture.group_fvk.fvk,
        1_000_000,
        150_000,
        840_000,
        "user address check",
        [0x93; 32],
    );

    // Baseline: PCZT with no host user_address derives canonical verified `u1...` UA on-device!
    let base_summary = verify_pczt(
        &pczt.clone().serialize().unwrap(),
        Some(&fixture.group_fvk.fvk),
        None,
    )
    .unwrap();
    let ext_out = base_summary.outputs.iter().find(|o| !o.is_change).unwrap();
    let derived_ua = ext_out
        .user_address
        .as_ref()
        .expect("canonical UA derived on-device");
    assert!(derived_ua.starts_with("u1"));
    let target_action_idx = ext_out.action_index;
    let target_raw = ext_out.recipient_raw;

    // 2A: Spoofed arbitrary host string -> REJECTED!
    let spoofed_garbage = Updater::new(pczt.clone())
        .update_orchard_with(|mut u| {
            u.update_action_with(target_action_idx, |mut a| {
                a.set_output_user_address(String::from(
                    "u1trustedfriend_SPOOFED_ADDRESS_NOT_MATCHING_RECIPIENT",
                ));
                Ok(())
            })
        })
        .unwrap()
        .finish();
    assert!(matches!(
        verify_pczt(
            &spoofed_garbage.serialize().unwrap(),
            Some(&fixture.group_fvk.fvk),
            None
        ),
        Err(SignerError::InvalidPczt(_))
    ));

    // 2B: Valid Mainnet UA belonging to a DIFFERENT Orchard recipient -> REJECTED!
    let wrong_ua = unified::Address::try_from_items(
        unified::Revision::R0,
        vec![unified::Uitem::Data(unified::Receiver::Orchard(
            fixture
                .group_fvk
                .fvk
                .address_at(42u32, Scope::External)
                .to_raw_address_bytes(),
        ))],
    )
    .unwrap()
    .encode(&NetworkType::Main);
    let spoofed_other_ua = Updater::new(pczt.clone())
        .update_orchard_with(|mut u| {
            u.update_action_with(target_action_idx, |mut a| {
                a.set_output_user_address(wrong_ua);
                Ok(())
            })
        })
        .unwrap()
        .finish();
    assert!(matches!(
        verify_pczt(
            &spoofed_other_ua.serialize().unwrap(),
            Some(&fixture.group_fvk.fvk),
            None
        ),
        Err(SignerError::InvalidPczt(_))
    ));

    // 2C: Testnet UA (`utest1...`) on Mainnet PCZT even with matching 43-byte receiver -> REJECTED!
    let wrong_net_ua = unified::Address::try_from_items(
        unified::Revision::R0,
        vec![unified::Uitem::Data(unified::Receiver::Orchard(target_raw))],
    )
    .unwrap()
    .encode(&NetworkType::Test);
    assert!(wrong_net_ua.starts_with("utest1"));
    let spoofed_net = Updater::new(pczt.clone())
        .update_orchard_with(|mut u| {
            u.update_action_with(target_action_idx, |mut a| {
                a.set_output_user_address(wrong_net_ua);
                Ok(())
            })
        })
        .unwrap()
        .finish();
    assert!(matches!(
        verify_pczt(
            &spoofed_net.serialize().unwrap(),
            Some(&fixture.group_fvk.fvk),
            None
        ),
        Err(SignerError::InvalidPczt(_))
    ));

    // 2D: Genuine Mainnet UA matching `target_raw` -> ACCEPTED!
    let legit_ua = unified::Address::try_from_items(
        unified::Revision::R0,
        vec![unified::Uitem::Data(unified::Receiver::Orchard(target_raw))],
    )
    .unwrap()
    .encode(&NetworkType::Main);
    let valid_with_ua = Updater::new(pczt)
        .update_orchard_with(|mut u| {
            u.update_action_with(target_action_idx, |mut a| {
                a.set_output_user_address(legit_ua.clone());
                Ok(())
            })
        })
        .unwrap()
        .finish();
    let ok_summary = verify_pczt(
        &valid_with_ua.serialize().unwrap(),
        Some(&fixture.group_fvk.fvk),
        None,
    )
    .unwrap();
    let ok_ext = ok_summary.outputs.iter().find(|o| !o.is_change).unwrap();
    assert_eq!(ok_ext.user_address.as_deref(), Some(legit_ua.as_str()));
}

#[test]
fn regression_3_hidden_transparent_deshielding_drain_rejected() {
    let fixture = run_2_of_3_dkg([0xA1; 32], [0xA2; 32]);
    let mut rng = ChaChaRng10::from_seed([0xA3; 32]);

    let fvk = &fixture.group_fvk.fvk;
    let vault_ext_addr = fvk.address_at(0u32, Scope::External);
    let vault_change_addr = fvk.address_at(0u32, Scope::Internal);
    let vault_ivk = fvk.to_ivk(Scope::External);
    let vault_ovk_int = fvk.to_ovk(Scope::Internal);

    let note = {
        let mut mint_builder = orchard::builder::Builder::new(
            orchard::builder::BundleType::DEFAULT,
            BundleVersion::orchard_v2(),
            BundleVersion::orchard_v2().default_flags(),
            Anchor::empty_tree(),
        )
        .unwrap();
        mint_builder
            .add_output(
                None,
                vault_ext_addr,
                NoteValue::from_raw(1_000_000),
                Memo::Empty.encode().into_bytes(),
            )
            .unwrap();
        let (bundle, meta) = mint_builder.build::<i64>(&mut rng).unwrap().unwrap();
        let action = bundle
            .actions()
            .get(meta.output_action_index(0).unwrap())
            .unwrap();
        let domain = OrchardDomain::for_action(action);
        let (note, _, _) = try_note_decryption(&domain, &vault_ivk.prepare(), action).unwrap();
        note
    };

    let cmx: ExtractedNoteCommitment = note.commitment().into();
    let merkle_path = MerklePath::from_parts(0, [MerkleHashOrchard::empty_leaf(); 32]);
    let anchor = merkle_path.root(cmx);

    // Malicious host tries to deshield 800,000 zats to a hidden transparent output!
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
        .unwrap();
    tx_builder
        .add_transparent_output(
            &TransparentAddress::PublicKeyHash([0xCC; 20]),
            Zatoshis::const_from_u64(800_000),
        )
        .unwrap();
    tx_builder
        .add_orchard_output::<zip317::FeeRule>(
            Some(vault_ovk_int),
            vault_change_addr,
            Zatoshis::const_from_u64(185_000),
            MemoBytes::empty(),
        )
        .unwrap();

    let PcztResult { pczt_parts, .. } = tx_builder
        .build_for_pczt(&mut rng, &zip317::FeeRule::standard())
        .unwrap();
    let pczt = IoFinalizer::new(Creator::build_from_parts(pczt_parts).unwrap())
        .finalize_io(&mut rng)
        .unwrap();

    assert_eq!(
        verify_pczt(&pczt.serialize().unwrap(), Some(fvk), None),
        Err(SignerError::InvalidPczt(
            "non-empty transparent bundle rejected by Orchard-only signer"
        ))
    );
}

#[test]
fn regression_4_key_consistency_and_slot_binding_enforced() {
    let fixture_a = run_2_of_3_dkg([0xB1; 32], [0xB2; 32]);
    let fixture_b = run_2_of_3_dkg([0xB3; 32], [0xB4; 32]);
    let mut rng = ChaChaRng06::from_seed([0xB5; 32]);
    let pin = b"424242";

    let mut se = Tropic01Simulator::new([0xB6; 32]);
    se.open_secure_channel(&[0xB7; 32]).unwrap();
    se.provision_vault(pin, &[0xB8; 32]).unwrap();
    let mut signer = HardwareFrostSigner::new(se, 1);

    // Mismatched participant_id (key_package for id=2 sealed into signer id=1) -> REJECTED!
    assert!(matches!(
        signer.seal_key_package(
            pin,
            &fixture_a.key_packages[&2],
            fixture_a.pub_key_pkg.clone(),
            fixture_a.group_fvk.fvk.clone(),
            &mut rng,
        ),
        Err(SignerError::InvalidKeyMaterial(_))
    ));

    // Mismatched PublicKeyPackage (group B) -> REJECTED!
    assert!(matches!(
        signer.seal_key_package(
            pin,
            &fixture_a.key_packages[&1],
            fixture_b.pub_key_pkg.clone(),
            fixture_a.group_fvk.fvk.clone(),
            &mut rng,
        ),
        Err(SignerError::InvalidKeyMaterial(_))
    ));

    // Mismatched FVK (group B's ak != group A's verifying key) -> REJECTED!
    assert!(matches!(
        signer.seal_key_package(
            pin,
            &fixture_a.key_packages[&1],
            fixture_a.pub_key_pkg.clone(),
            fixture_b.group_fvk.fvk.clone(),
            &mut rng,
        ),
        Err(SignerError::InvalidKeyMaterial(_))
    ));

    // Legitimate seal succeeds, then cross-slot blob substitution inside SE NVM -> REJECTED on Round 1!
    signer
        .seal_key_package(
            pin,
            &fixture_a.key_packages[&1],
            fixture_a.pub_key_pkg.clone(),
            fixture_a.group_fvk.fvk.clone(),
            &mut rng,
        )
        .unwrap();

    // Substitute a blob encrypted for slot 99 into SHARE_SLOT_KEY_PACKAGE (slot 1):
    let kek = signer.se_mut().unlock_and_derive_kek(pin).unwrap();
    let raw_kp = fixture_a.key_packages[&1].serialize().unwrap();
    let wrong_slot_blob =
        frost_signer_core::wrap_secret_with_kek(&kek, 99, 0, [0x77; 12], &raw_kp).unwrap();
    signer
        .se_mut()
        .store_nvm_slot(SHARE_SLOT_KEY_PACKAGE, &wrong_slot_blob.encode_cbor().unwrap())
        .unwrap();

    assert_eq!(
        signer.round1_commit(pin, [0xCC; 32], 0, &mut rng),
        Err(SignerError::Se(SeError::AeadDecryptFailed))
    );
}
