#![no_std]

//! `#![no_std] + alloc` Zcash Shielded FROST 2-of-3 RedPallas & ZIP-374 PCZT hardware signer core.
//!
//! Zero HAL dependencies; compiles identically on host (`x86_64`) and STM32U585 Cortex-M33
//! (`thumbv8m.main-none-eabihf`).

extern crate alloc;

pub mod error;
pub mod frost_ceremony;
pub mod interop;
pub mod pczt_verify;
pub mod se;

pub use error::{SeError, SignerError};
pub use frost_ceremony::{
    aggregate_and_verify_orchard_signature, create_randomized_params_from_commitments,
    derive_orchard_fvk, dkg_part1, dkg_part2, dkg_part3, participant_id, HardwareFrostSigner,
    OrchardGroupKeyMaterial, Round1CommitmentOutput, Round2ShareOutput, SpendRandomization,
};
pub use interop::{
    DkgRound1Envelope, DkgRound2Envelope, FvkExportEnvelope, InteropEnvelope, InteropPayload,
    PcztEnvelope, SigningRound1Envelope, SigningRound2Envelope, UrMessageType,
    INTEROP_PROTOCOL_TAG, INTEROP_PROTOCOL_VERSION, MAX_ENVELOPE_BYTES,
};
pub use pczt_verify::{
    verify_parsed_pczt, verify_pczt, SignableOrchardAction, VerifiedOutput,
    VerifiedTransactionSummary, MAX_PCZT_BYTES,
};
pub use se::{
    derive_epoch_nonce_salt, unwrap_secret_for_slot, unwrap_secret_with_kek, validate_pin_format,
    wrap_secret_with_kek, ChannelProtocol, SeAttestation, SeCapabilities, SeKind, SeSessionInfo,
    SeTransport, ShareKek, WrappedKeyBlob, SHARE_SLOT_FVK_METADATA, SHARE_SLOT_KEY_PACKAGE,
};

// Re-export real upstream Zcash & FROST crates for downstream consumers.
pub use frost_core;
pub use frost_rerandomized;
pub use orchard;
pub use pczt;
pub use reddsa;
