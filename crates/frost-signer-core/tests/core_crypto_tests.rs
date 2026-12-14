//! Unit tests for `frost-signer-core`: Khadim #490 CBOR interop envelopes, AEAD share wrapping,
//! and ZIP-312 FROST 2-of-3 RedPallas DKG + re-randomized threshold signing.

use std::collections::BTreeMap;

use frost_signer_core::{
    aggregate_and_verify_orchard_signature, create_randomized_params_from_commitments,
    derive_epoch_nonce_salt, derive_orchard_fvk, dkg_part1, dkg_part2, dkg_part3, participant_id,
    unwrap_secret_for_slot, unwrap_secret_with_kek, wrap_secret_with_kek, DkgRound1Envelope,
    DkgRound2Envelope, FvkExportEnvelope, InteropEnvelope, InteropPayload, PcztEnvelope, SeError,
    ShareKek, SignerError, SigningRound1Envelope, SigningRound2Envelope, UrMessageType,
    WrappedKeyBlob, MAX_ENVELOPE_BYTES, SHARE_SLOT_FVK_METADATA, SHARE_SLOT_KEY_PACKAGE,
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;

#[test]
fn interop_envelopes_roundtrip_all_variants_and_ur_types() {
    let session = [0x11u8; 16];
    let cases = vec![
        (
            InteropPayload::Pczt(PcztEnvelope {
                session_id: session,
                pczt_bytes: vec![0x50, 0x43, 0x5A, 0x54, 1, 0, 0, 0],
            }),
            UrMessageType::ZcashPczt,
            "zcash-pczt",
        ),
        (
            InteropPayload::DkgRound1(DkgRound1Envelope {
                session_id: session,
                participant_id: 1,
                min_signers: 2,
                max_signers: 3,
                package_bytes: vec![1, 2, 3, 4],
            }),
            UrMessageType::ZcashFrostDkg,
            "zcash-frost-dkg",
        ),
        (
            InteropPayload::DkgRound2(DkgRound2Envelope {
                session_id: session,
                sender_id: 1,
                recipient_id: 2,
                package_bytes: vec![5, 6, 7, 8],
            }),
            UrMessageType::ZcashFrostDkg,
            "zcash-frost-dkg",
        ),
        (
            InteropPayload::SigningRound1(SigningRound1Envelope {
                session_id: session,
                participant_id: 2,
                sighash: [0x22; 32],
                action_index: 0,
                se_epoch: 7,
                commitments_bytes: vec![9, 10, 11],
            }),
            UrMessageType::ZcashFrostR1,
            "zcash-frost-r1",
        ),
        (
            InteropPayload::SigningRound2(SigningRound2Envelope {
                session_id: session,
                participant_id: 2,
                sighash: [0x22; 32],
                action_index: 0,
                se_epoch: 7,
                randomizer_bytes: [0x33; 32],
                signature_share_bytes: vec![12, 13, 14],
            }),
            UrMessageType::ZcashFrostR2,
            "zcash-frost-r2",
        ),
        (
            InteropPayload::ViewingKeyExport(FvkExportEnvelope {
                session_id: session,
                participant_id: 1,
                threshold: 2,
                total_signers: 3,
                ak_bytes: [0x44; 32],
                nk_bytes: [0x55; 32],
                rivk_bytes: [0x66; 32],
                fvk_bytes: [0x77; 96],
            }),
            UrMessageType::ZcashFvk,
            "zcash-fvk",
        ),
    ];

    for (payload, expected_ur, expected_str) in cases {
        let env = InteropEnvelope::new(payload).expect("envelope build");
        assert_eq!(env.ur_type(), expected_ur);
        assert_eq!(env.ur_type_str(), expected_str);
        assert_eq!(UrMessageType::from_ur_type(expected_str), Some(expected_ur));

        let cbor = env.encode_cbor().expect("CBOR encode");
        let decoded = InteropEnvelope::decode_cbor(&cbor).expect("CBOR decode");
        assert_eq!(decoded, env);
    }
}

#[test]
fn interop_envelope_rejects_tampered_checksum_oversized_and_malformed() {
    let env = InteropEnvelope::new(InteropPayload::SigningRound1(SigningRound1Envelope {
        session_id: [0xAB; 16],
        participant_id: 1,
        sighash: [0xCD; 32],
        action_index: 0,
        se_epoch: 1,
        commitments_bytes: vec![1, 2, 3, 4],
    }))
    .unwrap();

    // Tamper checksum
    let mut bad_env = env.clone();
    bad_env.checksum[0] ^= 0xFF;
    let bad_cbor = minicbor::to_vec(&bad_env).unwrap();
    assert_eq!(
        InteropEnvelope::decode_cbor(&bad_cbor),
        Err(SignerError::EnvelopeChecksumMismatch)
    );

    // Unsupported protocol version
    let mut bad_ver = env.clone();
    bad_ver.version = 99;
    let bad_ver_cbor = minicbor::to_vec(&bad_ver).unwrap();
    assert_eq!(
        InteropEnvelope::decode_cbor(&bad_ver_cbor),
        Err(SignerError::UnsupportedProtocolVersion(99))
    );

    // Oversized DoS buffer
    let huge = vec![0u8; MAX_ENVELOPE_BYTES + 1];
    assert_eq!(
        InteropEnvelope::decode_cbor(&huge),
        Err(SignerError::EnvelopeTooLarge {
            max_len: MAX_ENVELOPE_BYTES,
            actual_len: MAX_ENVELOPE_BYTES + 1,
        })
    );

    // Empty & garbage input never panics
    assert!(matches!(
        InteropEnvelope::decode_cbor(&[]),
        Err(SignerError::InvalidEnvelope(_))
    ));
    assert!(matches!(
        InteropEnvelope::decode_cbor(&[0xFF, 0x00, 0xDE, 0xAD]),
        Err(SignerError::InvalidEnvelope(_))
    ));

    // Trailing CBOR byte smuggling MUST be rejected!
    let mut smuggled = env.encode_cbor().unwrap();
    smuggled.push(0x00);
    assert_eq!(
        InteropEnvelope::decode_cbor(&smuggled),
        Err(SignerError::InvalidEnvelope(
            "trailing bytes after CBOR envelope"
        ))
    );
}

#[test]
fn aead_share_wrapping_enforces_aad_and_redacts_debug() {
    let kek = ShareKek::new([0x42; 32]);
    assert_eq!(format!("{kek:?}"), "ShareKek([REDACTED])");

    let secret = b"frost-redpallas-secret-key-package-bytes";
    let blob =
        wrap_secret_with_kek(&kek, SHARE_SLOT_KEY_PACKAGE, 3, [0x99; 12], secret).unwrap();

    let cbor = blob.encode_cbor().unwrap();
    let decoded = WrappedKeyBlob::decode_cbor(&cbor).unwrap();
    let unwrapped = unwrap_secret_with_kek(&kek, &decoded).unwrap();
    assert_eq!(&*unwrapped, secret);
    let unwrapped_slot = unwrap_secret_for_slot(&kek, SHARE_SLOT_KEY_PACKAGE, &decoded).unwrap();
    assert_eq!(&*unwrapped_slot, secret);

    // Cross-slot substitution rejected even when blob's own AAD is internally consistent!
    assert_eq!(
        unwrap_secret_for_slot(&kek, SHARE_SLOT_FVK_METADATA, &decoded),
        Err(SignerError::Se(SeError::AeadDecryptFailed))
    );

    // Trailing CBOR byte smuggling in WrappedKeyBlob MUST be rejected!
    let mut smuggled_blob = cbor.clone();
    smuggled_blob.push(0x42);
    assert_eq!(
        WrappedKeyBlob::decode_cbor(&smuggled_blob),
        Err(SignerError::SerializationError(
            "trailing bytes after wrapped blob CBOR"
        ))
    );

    // Tampering with ciphertext fails authentication
    let mut bad_ct = blob.clone();
    bad_ct.ciphertext[0] ^= 0x01;
    assert_eq!(
        unwrap_secret_with_kek(&kek, &bad_ct),
        Err(SignerError::Se(SeError::AeadDecryptFailed))
    );

    // Tampering with AAD (epoch_bound) fails authentication
    let mut bad_epoch = blob.clone();
    bad_epoch.epoch_bound = 2;
    assert_eq!(
        unwrap_secret_with_kek(&kek, &bad_epoch),
        Err(SignerError::Se(SeError::AeadDecryptFailed))
    );

    // Epoch nonce salt changes across epochs and sighashes
    let s1 = derive_epoch_nonce_salt(&kek, 1, &[0xAA; 32]);
    let s2 = derive_epoch_nonce_salt(&kek, 2, &[0xAA; 32]);
    let s3 = derive_epoch_nonce_salt(&kek, 1, &[0xBB; 32]);
    assert_ne!(&*s1, &*s2);
    assert_ne!(&*s1, &*s3);
}

#[test]
fn frost_2_of_3_redpallas_dkg_and_rerandomized_signing_all_pairs() {
    let mut rng = ChaCha20Rng::from_seed([0x10; 32]);

    // 1. DKG Part 1 (3 participants, threshold 2)
    let mut r1_secrets = BTreeMap::new();
    let mut r1_packages = BTreeMap::new();
    for id in 1u16..=3 {
        let (sec, pkg) = dkg_part1(id, 2, 3, &mut rng).unwrap();
        let ident = participant_id(id).unwrap();
        r1_secrets.insert(ident, sec);
        r1_packages.insert(ident, pkg);
    }

    // 2. DKG Part 2
    let mut r2_secrets = BTreeMap::new();
    let mut r2_received: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
    for id in 1u16..=3 {
        let ident = participant_id(id).unwrap();
        let mut others_r1 = r1_packages.clone();
        others_r1.remove(&ident);
        let sec = r1_secrets.remove(&ident).unwrap();
        let (r2_sec, r2_out) = dkg_part2(sec, &others_r1).unwrap();
        r2_secrets.insert(ident, r2_sec);
        for (recipient, pkg) in r2_out {
            r2_received.entry(recipient).or_default().insert(ident, pkg);
        }
    }

    // 3. DKG Part 3
    let mut key_packages = BTreeMap::new();
    let mut pub_key_packages = BTreeMap::new();
    for id in 1u16..=3 {
        let ident = participant_id(id).unwrap();
        let mut others_r1 = r1_packages.clone();
        others_r1.remove(&ident);
        let (kp, pkp) = dkg_part3(&r2_secrets[&ident], &others_r1, &r2_received[&ident]).unwrap();
        key_packages.insert(ident, kp);
        pub_key_packages.insert(ident, pkp);
    }

    // Verify all 3 participants derived the identical even-Y Orchard group key!
    let pkp = &pub_key_packages[&participant_id(1).unwrap()];
    assert_eq!(pkp, &pub_key_packages[&participant_id(2).unwrap()]);
    assert_eq!(pkp, &pub_key_packages[&participant_id(3).unwrap()]);

    let fvk_material = derive_orchard_fvk(pkp, &[0x77; 32]).unwrap();
    assert_eq!(fvk_material.ak_bytes[31] & 0x80, 0);

    // 4. Test re-randomized ZIP-312 signing across ALL 2-of-3 quorum pairs: (1,2), (1,3), (2,3)
    for (a, b) in [(1u16, 2u16), (1u16, 3u16), (2u16, 3u16)] {
        let id_a = participant_id(a).unwrap();
        let id_b = participant_id(b).unwrap();
        let sighash = [a as u8 ^ (b as u8).rotate_left(3); 32];

        let (nonces_a, comm_a) =
            frost_signer_core::frost_ceremony::redpallas::round1::commit(
                key_packages[&id_a].signing_share(),
                &mut rng,
            );
        let (nonces_b, comm_b) =
            frost_signer_core::frost_ceremony::redpallas::round1::commit(
                key_packages[&id_b].signing_share(),
                &mut rng,
            );

        let mut commitments = BTreeMap::new();
        commitments.insert(id_a, comm_a);
        commitments.insert(id_b, comm_b);

        let (randomized_params, seed) =
            create_randomized_params_from_commitments(pkp, &commitments, &mut rng).unwrap();
        let signing_pkg =
            frost_signer_core::frost_ceremony::SigningPackage::new(commitments.clone(), &sighash);

        let share_a =
            frost_signer_core::frost_ceremony::redpallas::rerandomized::sign_with_randomizer_seed(
                &signing_pkg,
                &nonces_a,
                &key_packages[&id_a],
                &seed,
            )
            .unwrap();
        let share_b =
            frost_signer_core::frost_ceremony::redpallas::rerandomized::sign_with_randomizer_seed(
                &signing_pkg,
                &nonces_b,
                &key_packages[&id_b],
                &seed,
            )
            .unwrap();

        let mut shares = BTreeMap::new();
        shares.insert(id_a, share_a);
        shares.insert(id_b, share_b);

        let sig_bytes = aggregate_and_verify_orchard_signature(
            &sighash,
            &commitments,
            &shares,
            pkp,
            &randomized_params,
        )
        .expect("aggregated RedPallas signature must verify under both FROST and orchard");
        assert_eq!(sig_bytes.len(), 64);
    }
}
