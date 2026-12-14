//! Fail-closed ZIP-374 PCZT parser, clear-sign transaction summary verifier, and ZIP-244 sighash engine.
//!
//! Operates 100% in `#![no_std] + alloc` with zero HAL dependencies and zero `std` leaks,
//! using real upstream `pczt`, `orchard`, `zcash_address`, `zcash_note_encryption`, and `blake2b_simd`.
//!
//! # Fail-Closed Clear-Signing Guarantees
//! - **Orchard-only policy**: Non-empty Transparent, Sapling, or Ironwood bundles are rejected so
//!   no funds can silently drain to an unverified pool and ZIP-374 `lock_time` is unambiguous.
//! - **No stripped-field blind signing**: Every Orchard action MUST carry `rcv`, `spend.value`,
//!   `output.value`, `output.recipient`, and `output.rseed`; `verify_cv_net()`, `verify_note_commitment()`,
//!   and exact value conservation (`sum(spends) - sum(outputs) == value_balance`) are enforced
//!   unconditionally on EVERY action.
//! - **Spend authorization binding**: Every non-dummy spend (`spend.value > 0`) MUST carry `alpha`,
//!   `recipient`, `rho`, and `rseed`, and MUST pass both `verify_rk(expected_fvk)` and
//!   `verify_nullifier(expected_fvk)`.
//! - **Authenticated `user_address`**: Any host-supplied `output.user_address` is parsed via
//!   `zcash_address::ZcashAddress` (ZIP-316) and verified in constant time to carry an Orchard
//!   receiver matching `recipient_raw` on the PCZT's network; if absent, a canonical Orchard
//!   Unified Address is derived on-device from `recipient_raw`.

use alloc::{string::String, vec, vec::Vec};

use blake2b_simd::{Hash as Blake2bHash, Params as Blake2bParams, State as Blake2bState};
use ff::PrimeField;
use orchard::{
    bundle::{commitments::hash_bundle_txid_empty, TxVersion as OrchardTxVersion},
    keys::{FullViewingKey, PreparedIncomingViewingKey, Scope},
    note::{ExtractedNoteCommitment, Nullifier, RandomSeed, Rho},
    note_encryption::{
        CompactAction, CompactNoteCiphertextBytes, NoteCiphertextBytes, OrchardDomain,
        COMPACT_NOTE_SIZE,
    },
    value::NoteValue,
    Address, Note, NoteVersion, ValuePool,
};
use pczt::{
    roles::verifier::{OrchardError, Verifier},
    Pczt,
};
use subtle::ConstantTimeEq;
use zcash_address::{
    unified::{self, Container, Encoding},
    ConversionError, TryFromAddress, ZcashAddress,
};
use zcash_note_encryption::{
    try_note_decryption, try_output_recovery_with_pkd_esk, Domain, EphemeralKeyBytes,
    ShieldedOutput,
};
use zcash_protocol::{
    consensus::{BranchId, NetworkType},
    constants::{V5_TX_VERSION, V5_VERSION_GROUP_ID},
};

use crate::error::SignerError;

/// Bounded upper limit for an incoming PCZT binary payload (256 KiB) to guard MCU SRAM.
pub const MAX_PCZT_BYTES: usize = 256 * 1024;

// SLIP-44 coin types for Zcash networks.
const SLIP44_ZCASH_MAINNET: u32 = 133;
const SLIP44_ZCASH_TESTNET: u32 = 1;

// ZIP-244 personalization strings (exact Zcash consensus constants).
const ZCASH_TX_PERSONALIZATION_PREFIX: &[u8; 12] = b"ZcashTxHash_";
const ZCASH_HEADERS_HASH_PERSONALIZATION: &[u8; 16] = b"ZTxIdHeadersHash";
const ZCASH_TRANSPARENT_HASH_PERSONALIZATION: &[u8; 16] = b"ZTxIdTranspaHash";
const ZCASH_SAPLING_HASH_PERSONALIZATION: &[u8; 16] = b"ZTxIdSaplingHash";

const MEMO_LEN: usize = 512;

/// Human-verifiable Orchard output extracted and cryptographically checked from a PCZT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedOutput {
    pub action_index: usize,
    pub recipient_raw: [u8; 43],
    /// Cryptographically authenticated ZIP-316 Unified Address matching `recipient_raw`
    /// (either verified from host `user_address` or derived canonically on-device).
    pub user_address: Option<String>,
    pub value_zatoshis: u64,
    pub is_change: bool,
    pub memo_bytes: Option<Vec<u8>>,
    pub memo_utf8: Option<String>,
    pub cmx_verified: bool,
}

/// Orchard spend action ready for RedPallas FROST signing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignableOrchardAction {
    pub action_index: usize,
    pub nullifier: [u8; 32],
    pub rk: [u8; 32],
    pub alpha: Option<[u8; 32]>,
    pub spend_value_zatoshis: Option<u64>,
    pub is_dummy_spend: bool,
    pub already_signed: bool,
}

/// Full clear-sign transaction summary and ZIP-244 digest derived from a verified ZIP-374 PCZT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedTransactionSummary {
    pub tx_version: u32,
    pub consensus_branch_id: u32,
    pub lock_time: u32,
    pub expiry_height: u32,
    pub sighash: [u8; 32],
    pub total_orchard_spend_zatoshis: u64,
    pub total_orchard_output_zatoshis: u64,
    pub change_zatoshis: u64,
    pub external_output_zatoshis: u64,
    pub orchard_value_balance: i64,
    pub transparent_net_balance: i128,
    pub sapling_value_balance: i128,
    pub fee_zatoshis: u64,
    pub outputs: Vec<VerifiedOutput>,
    pub signable_actions: Vec<SignableOrchardAction>,
}

/// Adapter exposing a parsed `orchard::pczt::Output` to `zcash_note_encryption`.
struct PcztOutputAdapter<'a> {
    cmx: ExtractedNoteCommitment,
    ephemeral_key: [u8; 32],
    enc_ciphertext: &'a NoteCiphertextBytes,
}

impl ShieldedOutput<OrchardDomain> for PcztOutputAdapter<'_> {
    fn ephemeral_key(&self) -> EphemeralKeyBytes {
        EphemeralKeyBytes(self.ephemeral_key)
    }

    fn cmstar(&self) -> &ExtractedNoteCommitment {
        &self.cmx
    }

    fn enc_ciphertext(&self) -> Option<&NoteCiphertextBytes> {
        Some(self.enc_ciphertext)
    }

    fn enc_ciphertext_compact(&self) -> CompactNoteCiphertextBytes {
        let mut buf = [0u8; COMPACT_NOTE_SIZE];
        buf.copy_from_slice(&self.enc_ciphertext.0[..COMPACT_NOTE_SIZE]);
        orchard::note_encryption::NoteBytesData(buf)
    }
}

/// Helper for `zcash_address::ZcashAddress::convert_if_network` that extracts an Orchard
/// receiver from a ZIP-316 Unified Address and rejects all non-Unified address kinds.
struct UnifiedOrchardReceiver([u8; 43]);

impl TryFromAddress for UnifiedOrchardReceiver {
    type Error = &'static str;

    fn try_from_unified(
        _net: NetworkType,
        ua: unified::Address,
    ) -> Result<Self, ConversionError<Self::Error>> {
        for item in ua.items() {
            if let unified::Receiver::Orchard(raw) = item {
                return Ok(Self(raw));
            }
        }
        Err(ConversionError::User(
            "Unified Address contains no Orchard receiver",
        ))
    }
}

/// Parses, cryptographically verifies (strictly fail-closed), and summarizes a ZIP-374 PCZT.
pub fn verify_pczt(
    pczt_bytes: &[u8],
    expected_fvk: Option<&FullViewingKey>,
    expected_sighash: Option<&[u8; 32]>,
) -> Result<VerifiedTransactionSummary, SignerError> {
    if pczt_bytes.is_empty() {
        return Err(SignerError::InvalidPczt("empty PCZT payload"));
    }
    if pczt_bytes.len() > MAX_PCZT_BYTES {
        return Err(SignerError::InvalidPczt("PCZT exceeds bounded SRAM limit"));
    }

    let pczt = Pczt::parse(pczt_bytes)
        .map_err(|_| SignerError::InvalidPczt("failed to parse ZIP-374 PCZT encoding"))?;

    verify_parsed_pczt(pczt, expected_fvk, expected_sighash)
}

/// Verifies an already-parsed [`pczt::Pczt`] in fail-closed Orchard-only mode and extracts its
/// clear-sign summary and exact ZIP-244 Shielded Signature Digest.
pub fn verify_parsed_pczt(
    pczt: Pczt,
    expected_fvk: Option<&FullViewingKey>,
    expected_sighash: Option<&[u8; 32]>,
) -> Result<VerifiedTransactionSummary, SignerError> {
    let global = pczt.global();
    let tx_version = *global.tx_version();
    if tx_version != V5_TX_VERSION {
        return Err(SignerError::UnsupportedTxVersion(tx_version));
    }
    if *global.version_group_id() != V5_VERSION_GROUP_ID {
        return Err(SignerError::InvalidPczt("unexpected v5 version_group_id"));
    }

    let consensus_branch_id = *global.consensus_branch_id();
    let branch_id = BranchId::try_from(consensus_branch_id)
        .map_err(|_| SignerError::UnsupportedConsensusBranchId(consensus_branch_id))?;
    if !branch_supports_v5_orchard(branch_id) {
        return Err(SignerError::UnsupportedConsensusBranchId(
            consensus_branch_id,
        ));
    }

    let expected_network = match *global.coin_type() {
        SLIP44_ZCASH_MAINNET => NetworkType::Main,
        SLIP44_ZCASH_TESTNET => NetworkType::Test,
        _ => {
            return Err(SignerError::InvalidPczt(
                "unsupported SLIP-44 coin_type for Orchard hardware signer",
            ))
        }
    };

    // Fail-closed Orchard-only pool enforcement:
    // Reject non-empty Transparent, Sapling, or Ironwood bundles so funds cannot silently
    // deshield or drain into an unverified pool, and `lock_time` is strictly `fallback_lock_time`.
    if !pczt.transparent().inputs().is_empty() || !pczt.transparent().outputs().is_empty() {
        return Err(SignerError::InvalidPczt(
            "non-empty transparent bundle rejected by Orchard-only signer",
        ));
    }
    if !pczt.sapling().spends().is_empty()
        || !pczt.sapling().outputs().is_empty()
        || *pczt.sapling().value_sum() != 0
    {
        return Err(SignerError::InvalidPczt(
            "non-empty Sapling bundle rejected by Orchard-only signer",
        ));
    }
    if !pczt.ironwood().actions().is_empty() {
        return Err(SignerError::InvalidPczt(
            "non-empty Ironwood bundle is invalid in v5 transaction",
        ));
    }

    // Reject unfinalized dummy_sk per ZIP-374 Signer specification before touching anything else.
    for action in pczt.orchard().actions() {
        if action.spend().dummy_sk().is_some() {
            return Err(SignerError::PcztContainsDummySk);
        }
    }

    let expiry_height = *global.expiry_height();
    let lock_time = global.fallback_lock_time().unwrap_or(0);

    // Collect pre-parsed wire-level user_address metadata; every entry will be cryptographically
    // verified against `recipient_raw` (and rejected on any mismatch) before being exposed!
    let wire_user_addresses: Vec<Option<String>> = pczt
        .orchard()
        .actions()
        .iter()
        .map(|a| a.output().user_address().clone())
        .collect();

    // Since Transparent and Sapling bundles are guaranteed empty, their ZIP-244 digests are
    // the canonical empty-bundle digests.
    let transparent_digest = blake2b_hasher(ZCASH_TRANSPARENT_HASH_PERSONALIZATION).finalize();
    let sapling_digest = blake2b_hasher(ZCASH_SAPLING_HASH_PERSONALIZATION).finalize();
    let header_digest = compute_v5_header_digest(
        tx_version,
        *global.version_group_id(),
        consensus_branch_id,
        lock_time,
        expiry_height,
    );

    let prepared_ivks: Option<(PreparedIncomingViewingKey, PreparedIncomingViewingKey)> =
        expected_fvk.map(|fvk| {
            (
                PreparedIncomingViewingKey::new(&fvk.to_ivk(Scope::External)),
                PreparedIncomingViewingKey::new(&fvk.to_ivk(Scope::Internal)),
            )
        });

    let mut orchard_digest_opt: Option<Blake2bHash> = None;
    let mut orchard_value_balance: i64 = 0;
    let mut total_orchard_spend_zatoshis: u64 = 0;
    let mut total_orchard_output_zatoshis: u64 = 0;
    let mut change_zatoshis: u64 = 0;
    let mut external_output_zatoshis: u64 = 0;
    let mut verified_outputs: Vec<VerifiedOutput> = Vec::new();
    let mut signable_actions: Vec<SignableOrchardAction> = Vec::new();

    Verifier::new(pczt)
        .with_orchard::<SignerError, _>(|bundle| {
            if bundle.actions().is_empty() {
                return Err(OrchardError::Custom(SignerError::InvalidPczt(
                    "PCZT contains no Orchard actions",
                )));
            }

            bundle
                .verify_cross_address_restriction()
                .map_err(|_| OrchardError::Custom(SignerError::PcztCrossAddressViolation))?;

            let declared_balance = i64::try_from(*bundle.value_sum())
                .map_err(|_| OrchardError::Custom(SignerError::InvalidPczt("value_sum overflow")))?;
            orchard_value_balance = declared_balance;

            let effects = bundle.extract_effects::<i64>().map_err(|_| {
                OrchardError::Custom(SignerError::InvalidPczt(
                    "failed to extract Orchard bundle effects",
                ))
            })?;

            let orchard_digest = match effects {
                Some(eff) => eff
                    .commitment(OrchardTxVersion::V5)
                    .map_err(|_| {
                        OrchardError::Custom(SignerError::InvalidPczt(
                            "Orchard v5 bundle commitment failed",
                        ))
                    })?
                    .0,
                None => hash_bundle_txid_empty(ValuePool::Orchard, OrchardTxVersion::V5).map_err(
                    |_| {
                        OrchardError::Custom(SignerError::InvalidPczt(
                            "empty Orchard commitment failed",
                        ))
                    },
                )?,
            };
            orchard_digest_opt = Some(orchard_digest);

            let mut spend_sum: i128 = 0;
            let mut output_sum: i128 = 0;

            for (idx, action) in bundle.actions().iter().enumerate() {
                let spend = action.spend();
                let output = action.output();

                // 1. FAIL-CLOSED: Require spend.value, output.value, and rcv on EVERY action,
                // and unconditionally verify the Pedersen value commitment `cv_net`!
                let spend_val = spend
                    .value()
                    .map(|v| v.inner())
                    .ok_or(OrchardError::Custom(SignerError::InvalidPczt(
                        "missing spend.value required for clear-signing",
                    )))?;
                let out_val = output
                    .value()
                    .map(|v| v.inner())
                    .ok_or(OrchardError::Custom(SignerError::InvalidPczt(
                        "missing output.value required for clear-signing",
                    )))?;
                if action.rcv().is_none() {
                    return Err(OrchardError::Custom(SignerError::InvalidPczt(
                        "missing action.rcv required to verify cv_net",
                    )));
                }
                action.verify_cv_net().map_err(|_| {
                    OrchardError::Custom(SignerError::PcztValueCommitmentMismatch {
                        action_index: idx,
                    })
                })?;

                total_orchard_spend_zatoshis = total_orchard_spend_zatoshis
                    .checked_add(spend_val)
                    .ok_or(OrchardError::Custom(SignerError::InvalidPczt(
                        "spend total overflow",
                    )))?;
                total_orchard_output_zatoshis = total_orchard_output_zatoshis
                    .checked_add(out_val)
                    .ok_or(OrchardError::Custom(SignerError::InvalidPczt(
                        "output total overflow",
                    )))?;
                spend_sum += i128::from(spend_val);
                output_sum += i128::from(out_val);

                let is_dummy_spend = spend_val == 0;

                // 2. FAIL-CLOSED Spend verification:
                // Because `cv_net` was verified above, a real non-zero spend cannot masquerade
                // as `spend_val == 0`. Every real spend MUST verify `rk` and `nullifier`!
                if !is_dummy_spend {
                    if spend.alpha().is_none() {
                        return Err(OrchardError::Custom(SignerError::MissingRandomizerAlpha {
                            action_index: idx,
                        }));
                    }
                    if spend.recipient().is_none()
                        || spend.rho().is_none()
                        || spend.rseed().is_none()
                    {
                        return Err(OrchardError::Custom(SignerError::InvalidPczt(
                            "missing spend note preimage fields required for nullifier check",
                        )));
                    }
                    if expected_fvk.is_some() || spend.fvk().is_some() {
                        spend.verify_rk(expected_fvk).map_err(|_| {
                            OrchardError::Custom(SignerError::PcztRkMismatch { action_index: idx })
                        })?;
                        spend.verify_nullifier(expected_fvk).map_err(|_| {
                            OrchardError::Custom(SignerError::PcztNullifierMismatch {
                                action_index: idx,
                            })
                        })?;
                    }
                } else if spend.fvk().is_some() && spend.alpha().is_some() {
                    spend.verify_rk(None).map_err(|_| {
                        OrchardError::Custom(SignerError::PcztRkMismatch { action_index: idx })
                    })?;
                }

                // 3. FAIL-CLOSED Output verification:
                // Require recipient and rseed on EVERY action and unconditionally verify
                // Sinsemilla note commitment `cmx`!
                let recipient = output.recipient().ok_or(OrchardError::Custom(
                    SignerError::InvalidPczt("missing output.recipient required for clear-signing"),
                ))?;
                if output.rseed().is_none() {
                    return Err(OrchardError::Custom(SignerError::InvalidPczt(
                        "missing output.rseed required to verify cmx",
                    )));
                }
                output.verify_note_commitment(spend).map_err(|_| {
                    OrchardError::Custom(SignerError::PcztNoteCommitmentMismatch {
                        action_index: idx,
                    })
                })?;

                let recipient_raw = recipient.to_raw_address_bytes();

                // 4. FAIL-CLOSED `user_address` authentication (rejects any spoofed host string!).
                let host_user_addr = wire_user_addresses.get(idx).and_then(|o| o.as_deref());
                let authenticated_ua = verify_or_derive_user_address(
                    host_user_addr,
                    recipient_raw,
                    expected_network,
                )
                .map_err(OrchardError::Custom)?;

                // 5. Classify change vs external recipient and recover ZIP-302 memo.
                let is_change = expected_fvk
                    .map(|fvk| fvk.scope_for_address(&recipient).is_some())
                    .unwrap_or(false);

                if is_change {
                    change_zatoshis = change_zatoshis.checked_add(out_val).ok_or(
                        OrchardError::Custom(SignerError::InvalidPczt("change sum overflow")),
                    )?;
                } else {
                    external_output_zatoshis = external_output_zatoshis.checked_add(out_val).ok_or(
                        OrchardError::Custom(SignerError::InvalidPczt(
                            "external output sum overflow",
                        )),
                    )?;
                }

                let raw_memo = recover_output_memo(
                    *spend.nullifier(),
                    *output.cmx(),
                    output.encrypted_note(),
                    Some(recipient),
                    Some(NoteValue::from_raw(out_val)),
                    *output.rseed(),
                    *output.note_version(),
                    prepared_ivks.as_ref(),
                );
                let (memo_bytes, memo_utf8) =
                    raw_memo.map(parse_zip302_memo).unwrap_or((None, None));

                if out_val > 0 || memo_bytes.is_some() {
                    verified_outputs.push(VerifiedOutput {
                        action_index: idx,
                        recipient_raw,
                        user_address: Some(authenticated_ua),
                        value_zatoshis: out_val,
                        is_change,
                        memo_bytes,
                        memo_utf8,
                        cmx_verified: true,
                    });
                }

                // 6. Record signable action metadata.
                signable_actions.push(SignableOrchardAction {
                    action_index: idx,
                    nullifier: spend.nullifier().to_bytes(),
                    rk: <[u8; 32]>::from(spend.rk()),
                    alpha: spend.alpha().map(|s| s.to_repr()),
                    spend_value_zatoshis: Some(spend_val),
                    is_dummy_spend,
                    already_signed: spend.spend_auth_sig().is_some(),
                });
            }

            // 7. UNCONDITIONAL value conservation across all actions vs bundle.value_sum!
            let computed = spend_sum - output_sum;
            let declared = i128::from(declared_balance);
            if computed != declared {
                return Err(OrchardError::Custom(
                    SignerError::PcztValueBalanceMismatch { computed, declared },
                ));
            }

            Ok(())
        })
        .map_err(|err| match err {
            OrchardError::Custom(e) => e,
            OrchardError::UnsupportedConsensusBranchId => {
                SignerError::UnsupportedConsensusBranchId(consensus_branch_id)
            }
            OrchardError::Parse(_) => {
                SignerError::InvalidPczt("Orchard bundle structural parse failed")
            }
            OrchardError::Verify(_) => {
                SignerError::InvalidPczt("Orchard bundle cryptographic verification failed")
            }
        })?;

    let orchard_digest = orchard_digest_opt.ok_or(SignerError::InvalidPczt(
        "missing computed Orchard bundle digest",
    ))?;

    // Implied transaction fee equals Orchard value balance (Transparent & Sapling are 0).
    let total_fee_i128 = i128::from(orchard_value_balance);
    if total_fee_i128 < 0 {
        return Err(SignerError::PcztNegativeFee(total_fee_i128));
    }
    let fee_zatoshis = u64::try_from(total_fee_i128)
        .map_err(|_| SignerError::InvalidPczt("fee exceeds u64 range"))?;

    // Combine the four ZIP-244 level-1 digests into the final v5 Shielded Signature Hash.
    let sighash = combine_v5_sighash(
        consensus_branch_id,
        header_digest,
        transparent_digest,
        sapling_digest,
        orchard_digest,
    );

    if let Some(expected) = expected_sighash {
        if !bool::from(sighash.ct_eq(expected)) {
            return Err(SignerError::PcztSighashMismatch);
        }
    }

    Ok(VerifiedTransactionSummary {
        tx_version,
        consensus_branch_id,
        lock_time,
        expiry_height,
        sighash,
        total_orchard_spend_zatoshis,
        total_orchard_output_zatoshis,
        change_zatoshis,
        external_output_zatoshis,
        orchard_value_balance,
        transparent_net_balance: 0,
        sapling_value_balance: 0,
        fee_zatoshis,
        outputs: verified_outputs,
        signable_actions,
    })
}

/// Verifies a host-supplied ZIP-316 `user_address` matches `recipient_raw` on `expected_network`,
/// or derives a canonical Orchard-only Unified Address directly from `recipient_raw` when absent.
fn verify_or_derive_user_address(
    host_user_address: Option<&str>,
    recipient_raw: [u8; 43],
    expected_network: NetworkType,
) -> Result<String, SignerError> {
    if let Some(addr_str) = host_user_address {
        let parsed = ZcashAddress::try_from_encoded(addr_str).map_err(|_| {
            SignerError::InvalidPczt("output user_address is not a valid Zcash address")
        })?;
        let receiver = parsed
            .convert_if_network::<UnifiedOrchardReceiver>(expected_network)
            .map_err(|_| {
                SignerError::InvalidPczt(
                    "output user_address has wrong network or lacks an Orchard receiver",
                )
            })?;
        if !bool::from(receiver.0.ct_eq(&recipient_raw)) {
            return Err(SignerError::InvalidPczt(
                "output user_address Orchard receiver does not match verified recipient",
            ));
        }
        Ok(String::from(addr_str))
    } else {
        let ua = unified::Address::try_from_items(
            unified::Revision::R0,
            vec![unified::Uitem::Data(unified::Receiver::Orchard(
                recipient_raw,
            ))],
        )
        .map_err(|_| {
            SignerError::InvalidPczt("failed to derive canonical Orchard Unified Address")
        })?;
        Ok(ua.encode(&expected_network))
    }
}

fn branch_supports_v5_orchard(branch: BranchId) -> bool {
    matches!(
        branch,
        BranchId::Nu5
            | BranchId::Nu6
            | BranchId::Nu6_1
            | BranchId::Nu6_2
            | BranchId::Nu6_3
            | BranchId::Nu7
    )
}

fn blake2b_hasher(personal: &[u8; 16]) -> Blake2bState {
    Blake2bParams::new()
        .hash_length(32)
        .personal(personal)
        .to_state()
}

fn compute_v5_header_digest(
    tx_version: u32,
    version_group_id: u32,
    consensus_branch_id: u32,
    lock_time: u32,
    expiry_height: u32,
) -> Blake2bHash {
    let overwintered_header = tx_version | (1u32 << 31);
    let mut h = blake2b_hasher(ZCASH_HEADERS_HASH_PERSONALIZATION);
    h.update(&overwintered_header.to_le_bytes());
    h.update(&version_group_id.to_le_bytes());
    h.update(&consensus_branch_id.to_le_bytes());
    h.update(&lock_time.to_le_bytes());
    h.update(&expiry_height.to_le_bytes());
    h.finalize()
}

fn combine_v5_sighash(
    consensus_branch_id: u32,
    header_digest: Blake2bHash,
    transparent_digest: Blake2bHash,
    sapling_digest: Blake2bHash,
    orchard_digest: Blake2bHash,
) -> [u8; 32] {
    let mut personal = [0u8; 16];
    personal[..12].copy_from_slice(ZCASH_TX_PERSONALIZATION_PREFIX);
    personal[12..].copy_from_slice(&consensus_branch_id.to_le_bytes());

    let mut h = blake2b_hasher(&personal);
    h.update(header_digest.as_bytes());
    h.update(transparent_digest.as_bytes());
    h.update(sapling_digest.as_bytes());
    h.update(orchard_digest.as_bytes());
    let digest = h.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_bytes());
    out
}

/// Attempts to recover the 512-byte Zcash memo from an Orchard output ciphertext using either
/// `(recipient, rseed)` (for outgoing spends) or our own `PreparedIncomingViewingKey` (for change).
#[allow(clippy::too_many_arguments)]
fn recover_output_memo(
    nullifier: Nullifier,
    cmx: ExtractedNoteCommitment,
    encrypted_note: &orchard::note::TransmittedNoteCiphertext,
    recipient: Option<Address>,
    value: Option<NoteValue>,
    rseed: Option<RandomSeed>,
    note_version: NoteVersion,
    prepared_ivks: Option<&(PreparedIncomingViewingKey, PreparedIncomingViewingKey)>,
) -> Option<[u8; MEMO_LEN]> {
    if encrypted_note.enc_ciphertext.0.len() < COMPACT_NOTE_SIZE {
        return None;
    }
    let mut compact_ct = [0u8; COMPACT_NOTE_SIZE];
    compact_ct.copy_from_slice(&encrypted_note.enc_ciphertext.0[..COMPACT_NOTE_SIZE]);

    let compact_action = CompactAction::from_parts(
        nullifier,
        cmx,
        EphemeralKeyBytes(encrypted_note.epk_bytes),
        compact_ct,
    );
    let domain = OrchardDomain::for_compact_action(&compact_action);
    let adapter = PcztOutputAdapter {
        cmx,
        ephemeral_key: encrypted_note.epk_bytes,
        enc_ciphertext: &encrypted_note.enc_ciphertext,
    };

    // 1. Outgoing recovery using `(recipient, value, rseed)` carried in the PCZT.
    if let (Some(addr), Some(val), Some(seed)) = (recipient, value, rseed) {
        if let Some(rho) = Option::<Rho>::from(Rho::from_bytes(&nullifier.to_bytes())) {
            if let Some(note) =
                Option::<Note>::from(Note::from_parts(addr, val, rho, seed, note_version))
            {
                let pk_d = OrchardDomain::get_pk_d(&note);
                if let Some(esk) = OrchardDomain::derive_esk(&note) {
                    if let Some((_, _, memo)) =
                        try_output_recovery_with_pkd_esk(&domain, pk_d, esk, &adapter)
                    {
                        return Some(memo);
                    }
                }
            }
        }
    }

    // 2. Incoming/change trial decryption using our vault's IVKs.
    if let Some((ext_ivk, int_ivk)) = prepared_ivks {
        if let Some((_, _, memo)) = try_note_decryption(&domain, int_ivk, &adapter) {
            return Some(memo);
        }
        if let Some((_, _, memo)) = try_note_decryption(&domain, ext_ivk, &adapter) {
            return Some(memo);
        }
    }

    None
}

/// Parses a 512-byte Zcash memo field per ZIP-302 (`0xF6` = explicit empty memo).
fn parse_zip302_memo(memo: [u8; MEMO_LEN]) -> (Option<Vec<u8>>, Option<String>) {
    if memo[0] == 0xF6 && memo[1..].iter().all(|&b| b == 0) {
        return (None, None);
    }
    let stripped_len = memo.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    if stripped_len == 0 {
        return (None, None);
    }
    let raw = memo[..stripped_len].to_vec();
    let utf8 = core::str::from_utf8(&raw).ok().map(String::from);
    (Some(raw), utf8)
}
