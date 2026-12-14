//! ZIP-312 Re-Randomized FROST 2-of-3 RedPallas ceremony engine (`#![no_std] + alloc`).
//!
//! Built directly on official Zcash Foundation `reddsa::frost::redpallas` (`frost-rerandomized 3.0.0`,
//! `frost-core 3.0.0`) and `orchard::primitives::redpallas` / `orchard::keys::FullViewingKey`.
//!
//! # Anti-Rollback Nonce Safety
//! Every FROST Round-1 nonce generation is strictly coupled to [`SeTransport::advance_monotonic_epoch`]:
//! - Before generating `(SigningNonces, SigningCommitments)`, the signer requires the Secure Element
//!   to verify `hw_monotonic_counter == last_known_epoch` and atomically increment it.
//! - If MCU flash was rolled back to an older snapshot, the SE hardware counter is ahead of
//!   `last_known_epoch` and immediately aborts with `SeError::RollbackDetected`.
//! - `SigningNonces` live ONLY in volatile SRAM, are consumed single-use via `Option::take()` in
//!   Round 2, and are unconditionally `zeroize()`d on completion, error, or drop.

use alloc::{collections::BTreeMap, vec::Vec};

use blake2b_simd::Params as Blake2bParams;
use ff::{FromUniformBytes, PrimeField};
use orchard::{
    keys::FullViewingKey,
    primitives::redpallas::{
        Signature as OrchardSignature, SpendAuth, VerificationKey as OrchardVerificationKey,
    },
};
use pasta_curves::pallas;
use rand_chacha::ChaCha20Rng;
use rand_core::{CryptoRng, RngCore, SeedableRng};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

pub use reddsa::frost::redpallas::{
    self,
    keys::{dkg, KeyPackage, PublicKeyPackage},
    rerandomized::{RandomizedParams, Randomizer},
    round1::{SigningCommitments, SigningNonces},
    round2::SignatureShare,
    Identifier, PallasBlake2b512, Signature, SigningPackage, VerifyingKey,
};

use crate::{
    error::{SeError, SignerError},
    pczt_verify::{verify_pczt, VerifiedTransactionSummary},
    se::{
        derive_epoch_nonce_salt, unwrap_secret_for_slot, wrap_secret_with_kek, SeTransport,
        WrappedKeyBlob, SHARE_SLOT_FVK_METADATA, SHARE_SLOT_KEY_PACKAGE,
    },
};

/// Personalization for deriving Orchard `nk` from FROST group verifying key `ak` + group salt.
const GROUP_NK_PERSONAL: &[u8; 16] = b"ZcashFrostGrpNK1";
/// Personalization for deriving Orchard `rivk` from FROST group verifying key `ak` + group salt.
const GROUP_RIVK_PERSONAL: &[u8; 16] = b"ZcashFrostRvK001";
/// Personalization for epoch-bound CSPRNG mixing in Round-1 nonce generation.
const ROUND1_MIX_PERSONAL: &[u8; 16] = b"ZcashFrostR1Mix1";

/// Derived Orchard Full Viewing Key & raw key components for a FROST 2-of-3 group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrchardGroupKeyMaterial {
    pub fvk: FullViewingKey,
    pub ak_bytes: [u8; 32],
    pub nk_bytes: [u8; 32],
    pub rivk_bytes: [u8; 32],
    pub fvk_bytes: [u8; 96],
}

/// ZIP-312 spend authorization randomization input for Round-2 signing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpendRandomization {
    /// Preferred ZIP-312 commitment-bound randomizer seed generated via
    /// [`create_randomized_params_from_commitments`].
    RandomizerSeed(Vec<u8>),
    /// Explicit 32-byte Pallas scalar `alpha` extracted from a pre-constructed PCZT action.
    ExplicitAlpha([u8; 32]),
}

/// Output of a hardware signer's SE-coupled FROST Round-1 commitment step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round1CommitmentOutput {
    pub participant_id: u16,
    pub identifier: Identifier,
    pub se_epoch: u64,
    pub sighash: [u8; 32],
    pub action_index: usize,
    pub commitments: SigningCommitments,
    pub commitments_bytes: Vec<u8>,
}

/// Output of a hardware signer's FROST Round-2 randomized signature share step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round2ShareOutput {
    pub participant_id: u16,
    pub identifier: Identifier,
    pub se_epoch: u64,
    pub sighash: [u8; 32],
    pub action_index: usize,
    pub randomizer_bytes: [u8; 32],
    pub signature_share: SignatureShare,
    pub signature_share_bytes: Vec<u8>,
}

/// Volatile-SRAM-only Round-1 session state; strictly zeroized on drop or consumption.
struct ActiveRound1Session {
    nonces: Option<SigningNonces>,
    commitments: SigningCommitments,
    se_epoch: u64,
    sighash: [u8; 32],
    action_index: usize,
    identifier: Identifier,
}

impl Drop for ActiveRound1Session {
    fn drop(&mut self) {
        if let Some(mut nonces) = self.nonces.take() {
            nonces.zeroize();
        }
        self.sighash.zeroize();
    }
}

/// Converts a 1-based participant index (`1..=65535`) to a FROST RedPallas [`Identifier`].
pub fn participant_id(id: u16) -> Result<Identifier, SignerError> {
    Identifier::try_from(id).map_err(|_| SignerError::FrostProtocol("invalid participant id (0)"))
}

/// Performs FROST RedPallas DKG Part 1 (Round 1 polynomial & commitment generation).
pub fn dkg_part1<R: CryptoRng + RngCore>(
    id: u16,
    min_signers: u16,
    max_signers: u16,
    rng: &mut R,
) -> Result<(dkg::round1::SecretPackage, dkg::round1::Package), SignerError> {
    let identifier = participant_id(id)?;
    dkg::part1(identifier, max_signers, min_signers, rng)
        .map_err(|_| SignerError::FrostProtocol("DKG part1 failed"))
}

/// Performs FROST RedPallas DKG Part 2 (Round 1 verification & pairwise secret shares).
pub fn dkg_part2(
    secret_package: dkg::round1::SecretPackage,
    round1_packages: &BTreeMap<Identifier, dkg::round1::Package>,
) -> Result<
    (
        dkg::round2::SecretPackage,
        BTreeMap<Identifier, dkg::round2::Package>,
    ),
    SignerError,
> {
    dkg::part2(secret_package, round1_packages)
        .map_err(|_| SignerError::FrostProtocol("DKG part2 failed"))
}

/// Performs FROST RedPallas DKG Part 3 (final `KeyPackage` + even-y normalized `PublicKeyPackage`).
pub fn dkg_part3(
    round2_secret: &dkg::round2::SecretPackage,
    round1_packages: &BTreeMap<Identifier, dkg::round1::Package>,
    round2_packages: &BTreeMap<Identifier, dkg::round2::Package>,
) -> Result<(KeyPackage, PublicKeyPackage), SignerError> {
    dkg::part3(round2_secret, round1_packages, round2_packages)
        .map_err(|_| SignerError::FrostProtocol("DKG part3 failed"))
}

/// Derives a consensus-valid Orchard [`FullViewingKey`] from a FROST RedPallas `PublicKeyPackage`
/// and shared 32-byte group viewing salt (aligned with ZIP-2005 / `frost-zec` group keys).
///
/// `reddsa::frost::redpallas` ensures `public_key_package.verifying_key()` has an even Y
/// coordinate (`ak_bytes[31] & 0x80 == 0`), matching Zcash Orchard's SpendValidatingKey invariant.
pub fn derive_orchard_fvk(
    public_key_package: &PublicKeyPackage,
    group_salt: &[u8; 32],
) -> Result<OrchardGroupKeyMaterial, SignerError> {
    let ak_vec = public_key_package
        .verifying_key()
        .serialize()
        .map_err(|_| SignerError::InvalidKeyMaterial("failed to serialize group verifying key"))?;
    if ak_vec.len() != 32 {
        return Err(SignerError::InvalidKeyMaterial(
            "unexpected group verifying key length",
        ));
    }
    let mut ak_bytes = [0u8; 32];
    ak_bytes.copy_from_slice(&ak_vec);

    // Search deterministic counter (almost always succeeds at counter = 0) until valid Orchard FVK.
    for counter in 0u32..256 {
        let nk_hash = Blake2bParams::new()
            .hash_length(64)
            .personal(GROUP_NK_PERSONAL)
            .to_state()
            .update(&ak_bytes)
            .update(group_salt)
            .update(&counter.to_le_bytes())
            .finalize();
        let mut nk_wide = [0u8; 64];
        nk_wide.copy_from_slice(nk_hash.as_bytes());
        let nk = pallas::Base::from_uniform_bytes(&nk_wide);
        let nk_bytes = nk.to_repr();

        let rivk_hash = Blake2bParams::new()
            .hash_length(64)
            .personal(GROUP_RIVK_PERSONAL)
            .to_state()
            .update(&ak_bytes)
            .update(group_salt)
            .update(&counter.to_le_bytes())
            .finalize();
        let mut rivk_wide = [0u8; 64];
        rivk_wide.copy_from_slice(rivk_hash.as_bytes());
        let rivk = pallas::Scalar::from_uniform_bytes(&rivk_wide);
        let rivk_bytes = rivk.to_repr();

        let mut fvk_bytes = [0u8; 96];
        fvk_bytes[0..32].copy_from_slice(&ak_bytes);
        fvk_bytes[32..64].copy_from_slice(&nk_bytes);
        fvk_bytes[64..96].copy_from_slice(&rivk_bytes);

        if let Some(fvk) = FullViewingKey::from_bytes(&fvk_bytes) {
            return Ok(OrchardGroupKeyMaterial {
                fvk,
                ak_bytes,
                nk_bytes,
                rivk_bytes,
                fvk_bytes,
            });
        }
    }

    Err(SignerError::InvalidKeyMaterial(
        "failed to derive valid Orchard FullViewingKey",
    ))
}

/// Hardware FROST 2-of-3 RedPallas signer orchestrating a [`SeTransport`] backend and
/// constant-time Pallas signing in MCU internal SRAM with strict `zeroize`.
pub struct HardwareFrostSigner<SE: SeTransport> {
    se: SE,
    participant_id: u16,
    public_key_package: Option<PublicKeyPackage>,
    fvk: Option<FullViewingKey>,
    last_known_epoch: u64,
    active_round1: Option<ActiveRound1Session>,
}

impl<SE: SeTransport> HardwareFrostSigner<SE> {
    /// Creates a new hardware signer bound to a Secure Element transport and 1-based participant ID.
    pub fn new(se: SE, participant_id: u16) -> Self {
        Self {
            se,
            participant_id,
            public_key_package: None,
            fvk: None,
            last_known_epoch: 0,
            active_round1: None,
        }
    }

    /// Borrows the underlying Secure Element transport.
    pub fn se(&self) -> &SE {
        &self.se
    }

    /// Mutably borrows the underlying Secure Element transport.
    pub fn se_mut(&mut self) -> &mut SE {
        &mut self.se
    }

    /// Returns this device's 1-based FROST participant ID.
    pub fn participant_id(&self) -> u16 {
        self.participant_id
    }

    /// Returns the MCU's locally tracked monotonic epoch.
    pub fn last_known_epoch(&self) -> u64 {
        self.last_known_epoch
    }

    /// Returns the loaded Orchard Full Viewing Key, if provisioned.
    pub fn fvk(&self) -> Option<&FullViewingKey> {
        self.fvk.as_ref()
    }

    /// Returns the loaded FROST `PublicKeyPackage`, if provisioned.
    pub fn public_key_package(&self) -> Option<&PublicKeyPackage> {
        self.public_key_package.as_ref()
    }

    /// Returns `true` if a volatile Round-1 nonce session is currently held in SRAM.
    pub fn has_active_round1_session(&self) -> bool {
        self.active_round1.is_some()
    }

    /// Explicitly discards and zeroizes any pending Round-1 nonce session in SRAM.
    pub fn abort_active_round1_session(&mut self) {
        self.active_round1 = None;
    }

    /// Restores public metadata and MCU flash-tracked epoch (e.g. across reboot or rollback test).
    pub fn restore_public_state(
        &mut self,
        public_key_package: PublicKeyPackage,
        fvk: FullViewingKey,
        flash_tracked_epoch: u64,
    ) {
        self.public_key_package = Some(public_key_package);
        self.fvk = Some(fvk);
        self.last_known_epoch = flash_tracked_epoch;
        self.active_round1 = None;
    }

    /// Encrypts a freshly generated DKG [`KeyPackage`] under the SE's PIN-gated `ShareKek`
    /// and seals it into `SHARE_SLOT_KEY_PACKAGE` inside SE NVM.
    ///
    /// Secret serialization buffers and `ShareKek` are zeroized immediately before returning.
    pub fn seal_key_package<R: CryptoRng + RngCore>(
        &mut self,
        pin: &[u8],
        key_package: &KeyPackage,
        public_key_package: PublicKeyPackage,
        fvk: FullViewingKey,
        rng: &mut R,
    ) -> Result<WrappedKeyBlob, SignerError> {
        let expected_id = participant_id(self.participant_id)?;
        if *key_package.identifier() != expected_id {
            return Err(SignerError::InvalidKeyMaterial(
                "KeyPackage identifier does not match signer participant_id",
            ));
        }
        if key_package.verifying_key() != public_key_package.verifying_key() {
            return Err(SignerError::InvalidKeyMaterial(
                "KeyPackage group verifying key does not match PublicKeyPackage",
            ));
        }
        verify_fvk_matches_verifying_key(&fvk, key_package.verifying_key())?;

        let kek = self.se.unlock_and_derive_kek(pin)?;
        let epoch = self.se.current_monotonic_epoch()?;

        let raw_kp = Zeroizing::new(
            key_package
                .serialize()
                .map_err(|_| SignerError::SerializationError("KeyPackage serialize"))?,
        );
        let mut nonce = [0u8; 12];
        rng.fill_bytes(&mut nonce);

        let wrapped = wrap_secret_with_kek(&kek, SHARE_SLOT_KEY_PACKAGE, epoch, nonce, &raw_kp)?;
        let wrapped_cbor = wrapped.encode_cbor()?;
        self.se
            .store_nvm_slot(SHARE_SLOT_KEY_PACKAGE, &wrapped_cbor)?;

        let fvk_bytes = fvk.to_bytes();
        self.se
            .store_nvm_slot(SHARE_SLOT_FVK_METADATA, &fvk_bytes)?;

        self.public_key_package = Some(public_key_package);
        self.fvk = Some(fvk);
        self.last_known_epoch = epoch;

        Ok(wrapped)
    }

    /// Parses and cryptographically verifies an incoming ZIP-374 PCZT for human clear-signing
    /// review on the device display BEFORE advancing any signing epoch.
    pub fn inspect_pczt(
        &self,
        pczt_bytes: &[u8],
        expected_sighash: Option<&[u8; 32]>,
    ) -> Result<VerifiedTransactionSummary, SignerError> {
        verify_pczt(pczt_bytes, self.fvk.as_ref(), expected_sighash)
    }

    /// Executes FROST Round-1 nonce & commitment generation strictly coupled to the SE hardware
    /// monotonic counter.
    ///
    /// # Anti-Rollback Enforcement
    /// Calls `se.advance_monotonic_epoch(self.last_known_epoch)` BEFORE generating nonces.
    /// If an attacker rolled back MCU flash so `last_known_epoch < se.hw_counter`, the SE
    /// rejects with `SeError::RollbackDetected` and NO nonce or commitment is produced.
    pub fn round1_commit<R: CryptoRng + RngCore>(
        &mut self,
        pin: &[u8],
        sighash: [u8; 32],
        action_index: usize,
        rng: &mut R,
    ) -> Result<Round1CommitmentOutput, SignerError> {
        // Zeroize any previous unused Round-1 session first.
        self.active_round1 = None;

        let identifier = participant_id(self.participant_id)?;

        // 1. Authenticate PIN over encrypted SE channel & obtain ephemeral ShareKek.
        let kek = self.se.unlock_and_derive_kek(pin)?;

        // 2. Unwrap KeyPackage from SE NVM into ephemeral SRAM (zeroized on exit),
        // strictly verifying slot-ID AAD binding.
        let wrapped_cbor = self.se.read_nvm_slot(SHARE_SLOT_KEY_PACKAGE)?;
        let wrapped_blob = WrappedKeyBlob::decode_cbor(&wrapped_cbor)?;
        let raw_kp = unwrap_secret_for_slot(&kek, SHARE_SLOT_KEY_PACKAGE, &wrapped_blob)?;
        let mut key_package = KeyPackage::deserialize(&raw_kp)
            .map_err(|_| SignerError::SerializationError("KeyPackage deserialize"))?;

        if *key_package.identifier() != identifier {
            key_package.zeroize();
            return Err(SignerError::InvalidKeyMaterial(
                "unwrapped KeyPackage identifier mismatch",
            ));
        }
        if let Some(fvk) = self.fvk.as_ref() {
            if let Err(err) = verify_fvk_matches_verifying_key(fvk, key_package.verifying_key()) {
                key_package.zeroize();
                return Err(err);
            }
        }

        // 3. Atomically verify and advance SE hardware monotonic nonce-epoch counter!
        let new_epoch = match self.se.advance_monotonic_epoch(self.last_known_epoch) {
            Ok(e) => e,
            Err(err) => {
                key_package.zeroize();
                return Err(SignerError::Se(err));
            }
        };

        // 4. Mix hardware TRNG + SE KEK + hardware monotonic epoch + sighash into local CSPRNG.
        let epoch_salt = derive_epoch_nonce_salt(&kek, new_epoch, &sighash);
        let mut trng_bytes = Zeroizing::new([0u8; 32]);
        rng.fill_bytes(&mut *trng_bytes);

        let mixed = Blake2bParams::new()
            .hash_length(32)
            .personal(ROUND1_MIX_PERSONAL)
            .to_state()
            .update(&*epoch_salt)
            .update(&*trng_bytes)
            .update(&self.participant_id.to_le_bytes())
            .update(&(action_index as u64).to_le_bytes())
            .finalize();
        let mut seed = Zeroizing::new([0u8; 32]);
        seed.copy_from_slice(mixed.as_bytes());
        let mut epoch_rng = ChaCha20Rng::from_seed(*seed);

        // 5. Generate real FROST(Pallas, BLAKE2b-512) nonces and commitments.
        let (nonces, commitments) = redpallas::round1::commit(key_package.signing_share(), &mut epoch_rng);

        // Immediately zeroize the unwrapped KeyPackage!
        key_package.zeroize();

        let commitments_bytes = commitments
            .serialize()
            .map_err(|_| SignerError::SerializationError("SigningCommitments serialize"))?;

        // 6. Store nonces strictly in volatile SRAM and persist updated epoch tracker.
        self.last_known_epoch = new_epoch;
        self.active_round1 = Some(ActiveRound1Session {
            nonces: Some(nonces),
            commitments,
            se_epoch: new_epoch,
            sighash,
            action_index,
            identifier,
        });

        Ok(Round1CommitmentOutput {
            participant_id: self.participant_id,
            identifier,
            se_epoch: new_epoch,
            sighash,
            action_index,
            commitments,
            commitments_bytes,
        })
    }

    /// Executes ZIP-312 Re-Randomized FROST Round-2 signing over a verified ZIP-374 PCZT.
    ///
    /// Security invariants enforced unconditionally:
    /// 1. Single-use nonce consumption (`active_round1.take()` + `ZeroizeOnDrop`), even on error.
    /// 2. Live SE monotonic counter must still equal the Round-1 session's `se_epoch`.
    /// 3. Full ZIP-374 PCZT verification & ZIP-244 sighash recomputation must match Round-1 `sighash`.
    /// 4. Randomized verifying key derived from `randomization` must exactly match PCZT action `rk`.
    /// 5. Unwrapped `KeyPackage`, `SigningNonces`, and `ShareKek` are zeroized before return.
    pub fn round2_sign_pczt(
        &mut self,
        pin: &[u8],
        pczt_bytes: &[u8],
        action_index: usize,
        all_commitments: &BTreeMap<Identifier, SigningCommitments>,
        randomization: SpendRandomization,
    ) -> Result<Round2ShareOutput, SignerError> {
        // 1. Consume Round-1 session immediately so nonces can NEVER be reused even on failure.
        let session = self
            .active_round1
            .take()
            .ok_or(SignerError::NoActiveRound1Session)?;

        if session.action_index != action_index {
            return Err(SignerError::Round1SessionMismatch);
        }

        // 2. Confirm SE hardware monotonic counter has not diverged since Round 1.
        let current_hw_epoch = self.se.current_monotonic_epoch()?;
        if current_hw_epoch != session.se_epoch {
            return Err(SignerError::Se(SeError::RollbackDetected {
                expected_min_epoch: current_hw_epoch,
                observed_epoch: session.se_epoch,
            }));
        }

        // 3. Require loaded FVK and re-verify the entire PCZT + ZIP-244 sighash!
        let fvk = self
            .fvk
            .as_ref()
            .ok_or(SignerError::InvalidKeyMaterial("signer FVK not loaded"))?;
        let summary = verify_pczt(pczt_bytes, Some(fvk), Some(&session.sighash))?;
        let action = summary.signable_actions.get(action_index).ok_or(
            SignerError::ActionIndexOutOfRange {
                action_index,
                total_actions: summary.signable_actions.len(),
            },
        )?;
        if action.is_dummy_spend {
            return Err(SignerError::InvalidPczt(
                "refusing to sign dummy Orchard spend action",
            ));
        }

        // 4. Verify our own Round-1 commitment is unmodified inside the SigningPackage map.
        if all_commitments.get(&session.identifier) != Some(&session.commitments) {
            return Err(SignerError::Round1SessionMismatch);
        }

        // 5. Unlock SE with PIN and unwrap KeyPackage into ephemeral SRAM with strict slot binding.
        let kek = self.se.unlock_and_derive_kek(pin)?;
        let wrapped_cbor = self.se.read_nvm_slot(SHARE_SLOT_KEY_PACKAGE)?;
        let wrapped_blob = WrappedKeyBlob::decode_cbor(&wrapped_cbor)?;
        let raw_kp = unwrap_secret_for_slot(&kek, SHARE_SLOT_KEY_PACKAGE, &wrapped_blob)?;
        let mut key_package = KeyPackage::deserialize(&raw_kp)
            .map_err(|_| SignerError::SerializationError("KeyPackage deserialize"))?;

        if *key_package.identifier() != session.identifier {
            key_package.zeroize();
            return Err(SignerError::InvalidKeyMaterial(
                "unwrapped KeyPackage identifier mismatch",
            ));
        }
        if let Err(err) = verify_fvk_matches_verifying_key(fvk, key_package.verifying_key()) {
            key_package.zeroize();
            return Err(err);
        }

        let nonces = session
            .nonces
            .as_ref()
            .ok_or(SignerError::NoActiveRound1Session)?;
        let signing_package = SigningPackage::new(all_commitments.clone(), &summary.sighash);

        // 6. Verify spend randomizer consistency with PCZT `action.rk` (and `action.alpha`) and sign!
        let sign_result: Result<(SignatureShare, [u8; 32]), SignerError> = (|| {
            match randomization {
                SpendRandomization::RandomizerSeed(seed) => {
                    let params = RandomizedParams::regenerate_from_seed_and_commitments(
                        key_package.verifying_key(),
                        &seed,
                        all_commitments,
                    )
                    .map_err(|_| SignerError::InvalidRandomizer)?;

                    verify_params_match_action(&params, action)?;

                    let share = redpallas::rerandomized::sign_with_randomizer_seed(
                        &signing_package,
                        nonces,
                        &key_package,
                        &seed,
                    )
                    .map_err(|_| SignerError::FrostProtocol("re-randomized Round-2 sign failed"))?;

                    let mut rand_bytes = [0u8; 32];
                    let ser = params.randomizer().serialize();
                    if ser.len() != 32 {
                        return Err(SignerError::InvalidRandomizer);
                    }
                    rand_bytes.copy_from_slice(&ser);
                    Ok((share, rand_bytes))
                }
                SpendRandomization::ExplicitAlpha(alpha_bytes) => {
                    if let Some(pczt_alpha) = action.alpha {
                        if !bool::from(pczt_alpha.ct_eq(&alpha_bytes)) {
                            return Err(SignerError::InvalidRandomizer);
                        }
                    }
                    let randomizer = Randomizer::deserialize(&alpha_bytes)
                        .map_err(|_| SignerError::InvalidRandomizer)?;
                    let params = RandomizedParams::from_randomizer(
                        key_package.verifying_key(),
                        randomizer,
                    );

                    verify_params_match_action(&params, action)?;

                    #[allow(deprecated)]
                    let share = frost_rerandomized::sign::<PallasBlake2b512>(
                        &signing_package,
                        nonces,
                        &key_package,
                        randomizer,
                    )
                    .map_err(|_| SignerError::FrostProtocol("explicit-alpha Round-2 sign failed"))?;

                    Ok((share, alpha_bytes))
                }
            }
        })();

        // Explicitly zeroize KeyPackage before checking/returning result (session drops & zeroizes too).
        key_package.zeroize();

        let (signature_share, randomizer_bytes) = sign_result?;
        let signature_share_bytes = signature_share.serialize();

        Ok(Round2ShareOutput {
            participant_id: self.participant_id,
            identifier: session.identifier,
            se_epoch: session.se_epoch,
            sighash: session.sighash,
            action_index,
            randomizer_bytes,
            signature_share,
            signature_share_bytes,
        })
    }

    /// Executes emergency hardware tamper wipe (`TAMP_IN` active tamper): zeroizes active SRAM
    /// nonces, clears cached public metadata, and triggers permanent SE wipe.
    pub fn emergency_tamper_wipe(&mut self) -> Result<(), SignerError> {
        self.active_round1 = None;
        self.public_key_package = None;
        self.fvk = None;
        self.se.emergency_tamper_wipe()?;
        Ok(())
    }
}

fn verify_fvk_matches_verifying_key(
    fvk: &FullViewingKey,
    verifying_key: &VerifyingKey,
) -> Result<(), SignerError> {
    let vk_bytes = verifying_key
        .serialize()
        .map_err(|_| SignerError::InvalidKeyMaterial("failed to serialize FROST verifying key"))?;
    let fvk_bytes = fvk.to_bytes();
    if vk_bytes.len() != 32 || !bool::from(vk_bytes.ct_eq(&fvk_bytes[0..32])) {
        return Err(SignerError::InvalidKeyMaterial(
            "Orchard FVK ak does not match FROST group verifying key",
        ));
    }
    Ok(())
}

fn verify_params_match_action(
    params: &RandomizedParams,
    action: &crate::pczt_verify::SignableOrchardAction,
) -> Result<(), SignerError> {
    let rk_ser = params
        .randomized_verifying_key()
        .serialize()
        .map_err(|_| SignerError::InvalidRandomizer)?;
    if rk_ser.len() != 32 || !bool::from(rk_ser.ct_eq(&action.rk)) {
        return Err(SignerError::PcztRkMismatch {
            action_index: action.action_index,
        });
    }
    if let Some(pczt_alpha) = action.alpha {
        let rand_ser = params.randomizer().serialize();
        if rand_ser.len() != 32 || !bool::from(rand_ser.ct_eq(&pczt_alpha)) {
            return Err(SignerError::InvalidRandomizer);
        }
    }
    Ok(())
}

/// Coordinator helper: derives ZIP-312 commitment-bound [`RandomizedParams`] and `randomizer_seed`
/// from the collected Round-1 commitments.
pub fn create_randomized_params_from_commitments<R: CryptoRng + RngCore>(
    public_key_package: &PublicKeyPackage,
    commitments: &BTreeMap<Identifier, SigningCommitments>,
    rng: &mut R,
) -> Result<(RandomizedParams, Vec<u8>), SignerError> {
    RandomizedParams::new_from_commitments(public_key_package.verifying_key(), commitments, rng)
        .map_err(|_| SignerError::FrostProtocol("RandomizedParams::new_from_commitments failed"))
}

/// Coordinator / verifier helper: aggregates 2-of-3 FROST RedPallas signature shares and
/// cross-verifies the resulting 64-byte Orchard `SpendAuth` signature under BOTH
/// `frost-rerandomized` and `orchard::primitives::redpallas::VerificationKey<SpendAuth>`.
pub fn aggregate_and_verify_orchard_signature(
    sighash: &[u8; 32],
    commitments: &BTreeMap<Identifier, SigningCommitments>,
    signature_shares: &BTreeMap<Identifier, SignatureShare>,
    public_key_package: &PublicKeyPackage,
    randomized_params: &RandomizedParams,
) -> Result<[u8; 64], SignerError> {
    let signing_package = SigningPackage::new(commitments.clone(), sighash);
    let signature = redpallas::rerandomized::aggregate(
        &signing_package,
        signature_shares,
        public_key_package,
        randomized_params,
    )
    .map_err(|_| SignerError::FrostProtocol("FROST signature aggregation failed"))?;

    // 1. Verify via frost-rerandomized ciphersuite.
    randomized_params
        .randomized_verifying_key()
        .verify(sighash, &signature)
        .map_err(|_| SignerError::SignatureVerificationFailed)?;

    let sig_vec = signature
        .serialize()
        .map_err(|_| SignerError::SerializationError("Signature serialize"))?;
    if sig_vec.len() != 64 {
        return Err(SignerError::SignatureVerificationFailed);
    }
    let mut sig_bytes = [0u8; 64];
    sig_bytes.copy_from_slice(&sig_vec);

    // 2. Cross-verify directly via orchard::primitives::redpallas (Zcash consensus verifier!).
    let rk_vec = randomized_params
        .randomized_verifying_key()
        .serialize()
        .map_err(|_| SignerError::SerializationError("randomized rk serialize"))?;
    if rk_vec.len() != 32 {
        return Err(SignerError::SignatureVerificationFailed);
    }
    let mut rk_bytes = [0u8; 32];
    rk_bytes.copy_from_slice(&rk_vec);

    let orchard_rk = OrchardVerificationKey::<SpendAuth>::try_from(rk_bytes)
        .map_err(|_| SignerError::SignatureVerificationFailed)?;
    let orchard_sig = OrchardSignature::<SpendAuth>::from(sig_bytes);
    orchard_rk
        .verify(sighash, &orchard_sig)
        .map_err(|_| SignerError::SignatureVerificationFailed)?;

    Ok(sig_bytes)
}
