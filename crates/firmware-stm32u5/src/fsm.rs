//! Air-Gapped Zcash FROST Hardware Signer Finite State Machine (FSM).
//!
//! Connects real `frost-signer-core` (`HardwareFrostSigner`, ZIP-374 PCZT verifier, ZIP-312
//! FROST RedPallas engine) and `qr-ur-transport` (`QrUrReceiver` / `QrUrSender`) directly to
//! STM32U585VIT6 DCMI camera, ST7789 IPS display, 5-way buttons, hardware TRNG (`p.RNG`),
//! hardware SE (`TROPIC01` / `OPTIGA Trust M`), and active `TAMP_OUT1`/`TAMP_IN1` monitor.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::fmt::Write as _;

use embassy_stm32::gpio::Output;
use embassy_stm32::peripherals;
use embassy_stm32::rng::Rng;
use embassy_time::{Duration, Timer};
use frost_signer_core::{
    frost_ceremony::{Identifier, SigningCommitments},
    participant_id, HardwareFrostSigner, InteropEnvelope, InteropPayload, SeAttestation,
    SeCapabilities, SeError, SeSessionInfo, SeTransport, ShareKek, SigningRound1Envelope,
    SigningRound2Envelope, SpendRandomization, VerifiedTransactionSummary,
};
use heapless::String;
use qr_ur_transport::{
    QrSenderConfig, QrUrReceiver, QrUrSender, ReceiveStatus, TransportLimits, UrType,
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use zeroize::{Zeroize, Zeroizing};

use crate::buttons::{NavButtons, NavEvent};
use crate::camera::{DvpCamera, YUV422_FRAME_WORDS};
use crate::display::{ClearSignSummary, St7789Display};
#[cfg(feature = "se-optiga")]
use crate::se_optiga::OptigaTrustMDriver;
#[cfg(not(feature = "se-optiga"))]
use crate::se_tropic01::Tropic01Driver;
use crate::tamper;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignerState {
    BootSelfTest,
    PinEntry { digits: usize },
    IdleMenu { cursor: usize },
    DkgSetup { stage: u8 },
    ScanPcztQr,
    ClearSignReview,
    FrostRound1,
    DisplayRound1Qr,
    ScanRound1Qrs,
    FrostRound2,
    DisplayRound2Qr,
    TamperWiped,
}

/// Compile-time selected hardware Secure Element backend implementing [`SeTransport`].
pub enum ActiveSe<'d> {
    #[cfg(not(feature = "se-optiga"))]
    Tropic01(Tropic01Driver<'d>),
    #[cfg(feature = "se-optiga")]
    Optiga(OptigaTrustMDriver<'d>),
}

impl ActiveSe<'_> {
    pub fn label(&self) -> &'static str {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(_) => "TROPIC01 (SPI2 Noise_XX)",
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(_) => "OPTIGA Trust M (I2C3)",
        }
    }

    pub fn remaining_tries(&self) -> u8 {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.remaining_pin_tries(),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.remaining_pin_tries(),
        }
    }
}

impl SeTransport for ActiveSe<'_> {
    fn capabilities(&self) -> SeCapabilities {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.capabilities(),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.capabilities(),
        }
    }

    fn open_secure_channel(
        &mut self,
        host_ephemeral_seed: &[u8; 32],
    ) -> Result<SeSessionInfo, SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.open_secure_channel(host_ephemeral_seed),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.open_secure_channel(host_ephemeral_seed),
        }
    }

    fn is_channel_open(&self) -> bool {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.is_channel_open(),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.is_channel_open(),
        }
    }

    fn close_secure_channel(&mut self) {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.close_secure_channel(),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.close_secure_channel(),
        }
    }

    fn provision_vault(
        &mut self,
        initial_pin: &[u8],
        master_entropy: &[u8; 32],
    ) -> Result<(), SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.provision_vault(initial_pin, master_entropy),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.provision_vault(initial_pin, master_entropy),
        }
    }

    fn unlock_and_derive_kek(&mut self, pin: &[u8]) -> Result<ShareKek, SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.unlock_and_derive_kek(pin),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.unlock_and_derive_kek(pin),
        }
    }

    fn current_monotonic_epoch(&self) -> Result<u64, SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.current_monotonic_epoch(),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.current_monotonic_epoch(),
        }
    }

    fn advance_monotonic_epoch(&mut self, expected_prev_epoch: u64) -> Result<u64, SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.advance_monotonic_epoch(expected_prev_epoch),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.advance_monotonic_epoch(expected_prev_epoch),
        }
    }

    fn store_nvm_slot(&mut self, slot_id: u16, data: &[u8]) -> Result<(), SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.store_nvm_slot(slot_id, data),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.store_nvm_slot(slot_id, data),
        }
    }

    fn read_nvm_slot(&self, slot_id: u16) -> Result<Vec<u8>, SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.read_nvm_slot(slot_id),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.read_nvm_slot(slot_id),
        }
    }

    fn erase_nvm_slot(&mut self, slot_id: u16) -> Result<(), SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.erase_nvm_slot(slot_id),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.erase_nvm_slot(slot_id),
        }
    }

    fn attest(&self, challenge: &[u8; 32]) -> Result<SeAttestation, SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.attest(challenge),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.attest(challenge),
        }
    }

    fn emergency_tamper_wipe(&mut self) -> Result<(), SeError> {
        match self {
            #[cfg(not(feature = "se-optiga"))]
            ActiveSe::Tropic01(d) => d.emergency_tamper_wipe(),
            #[cfg(feature = "se-optiga")]
            ActiveSe::Optiga(d) => d.emergency_tamper_wipe(),
        }
    }
}

pub struct SignerFsm<'d> {
    state: SignerState,
    display: St7789Display<'d>,
    camera: DvpCamera<'d>,
    camera_arena: &'static mut [u32; YUV422_FRAME_WORDS],
    buttons: NavButtons<'d>,
    signer: HardwareFrostSigner<ActiveSe<'d>>,
    trng: Rng<'static, peripherals::RNG>,
    led_status_g: Output<'d>,
    led_tamper_r: Output<'d>,
    pin_buf: Zeroizing<[u8; 6]>,
    unlocked_pin: Zeroizing<[u8; 6]>,
    active_session_id: [u8; 16],
    pending_pczt_bytes: Option<Vec<u8>>,
    pending_summary: Option<VerifiedTransactionSummary>,
    pending_action_index: usize,
    pending_r1_cbor: Option<Vec<u8>>,
    pending_r2_cbor: Option<Vec<u8>>,
    collected_commitments: BTreeMap<Identifier, SigningCommitments>,
}

impl Drop for SignerFsm<'_> {
    fn drop(&mut self) {
        self.scrub_session_secrets();
    }
}

impl<'d> SignerFsm<'d> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        display: St7789Display<'d>,
        camera: DvpCamera<'d>,
        camera_arena: &'static mut [u32; YUV422_FRAME_WORDS],
        buttons: NavButtons<'d>,
        se: ActiveSe<'d>,
        trng: Rng<'static, peripherals::RNG>,
        led_status_g: Output<'d>,
        led_tamper_r: Output<'d>,
    ) -> Self {
        Self {
            state: SignerState::BootSelfTest,
            display,
            camera,
            camera_arena,
            buttons,
            signer: HardwareFrostSigner::new(se, 1),
            trng,
            led_status_g,
            led_tamper_r,
            pin_buf: Zeroizing::new([b'0'; 6]),
            unlocked_pin: Zeroizing::new([0u8; 6]),
            active_session_id: [0u8; 16],
            pending_pczt_bytes: None,
            pending_summary: None,
            pending_action_index: 0,
            pending_r1_cbor: None,
            pending_r2_cbor: None,
            collected_commitments: BTreeMap::new(),
        }
    }

    /// Generate a fresh 256-bit seed directly from STM32U585's NIST SP800-90B hardware TRNG.
    fn fresh_trng_seed(&mut self) -> Zeroizing<[u8; 32]> {
        let mut seed = Zeroizing::new([0u8; 32]);
        self.trng.fill_bytes(&mut *seed);
        seed
    }

    fn scrub_session_secrets(&mut self) {
        self.pin_buf.zeroize();
        self.unlocked_pin.zeroize();
        self.signer.abort_active_round1_session();
        self.pending_pczt_bytes = None;
        self.pending_summary = None;
        self.pending_r1_cbor = None;
        self.pending_r2_cbor = None;
        self.collected_commitments.clear();
        tamper::zeroize_backup_and_session_sram();
    }

    /// Capture frames from DCMI QVGA camera into the static zero-heap `camera_arena`
    /// (`153,600 B`, compacted in-place to `76,800 B` grayscale), leaving the entire `256 KiB`
    /// heap free for `QrUrReceiver` so 4–64 KiB PCZT UR scans never OOM on STM32U585.
    async fn scan_interop_envelope(&mut self, expected_type: UrType) -> Option<InteropEnvelope> {
        self.camera.wake().await;
        let mut receiver = QrUrReceiver::new(TransportLimits::stm32u585_default());

        let mut result = None;
        for _attempt in 0..120 {
            if tamper::is_tamper_tripped() {
                break;
            }
            if let Ok(gray) = self
                .camera
                .capture_qvga_grayscale_in_place(self.camera_arena)
                .await
            {
                if let Ok((_decoded, ReceiveStatus::Complete(ur_env))) =
                    receiver.receive_qvga_frame(gray)
                {
                    if ur_env.ur_type == expected_type {
                        if let Ok(interop) = InteropEnvelope::decode_cbor(&ur_env.payload) {
                            result = Some(interop);
                            break;
                        }
                    }
                    receiver.reset();
                }
            }
            Timer::after(Duration::from_millis(20)).await;
        }

        self.camera.standby();
        result
    }

    /// Render an animated UR 2.0 QR stream over ST7789 scanline DMA until the operator presses OK.
    async fn display_animated_ur_qr(&mut self, ur_type: UrType, cbor_payload: &[u8], title: &str) {
        let Ok(mut sender) = QrUrSender::new(ur_type, cbor_payload, QrSenderConfig::default())
        else {
            return;
        };
        let total = sender.fragment_count();
        for step in 0..total.max(1) {
            if tamper::is_tamper_tripped() {
                return;
            }
            if let Ok(frame) = sender.next_frame() {
                let _ = self
                    .display
                    .render_qr_matrix_dma(&frame.matrix, step, total, title)
                    .await;
            }
            Timer::after(Duration::from_millis(250)).await;
        }
        let _ = self.buttons.next_event().await;
    }

    pub async fn run(&mut self) -> ! {
        loop {
            if tamper::is_tamper_tripped() && self.state != SignerState::TamperWiped {
                self.scrub_session_secrets();
                let _ = self.signer.emergency_tamper_wipe();
                self.camera.standby();
                self.led_status_g.set_low();
                self.led_tamper_r.set_high();
                self.state = SignerState::TamperWiped;
            }

            match self.state {
                SignerState::BootSelfTest => {
                    let _ = self.display.init().await;
                    let _ = self.camera.init().await;
                    let _sensor_detected = self.camera.sensor();
                    self.camera.standby();
                    // Fresh hardware-TRNG ephemeral seed on every boot for Noise_XX / Shielded I2C forward secrecy.
                    let eph_seed = self.fresh_trng_seed();
                    let _ = self.signer.se_mut().open_secure_channel(&eph_seed);
                    drop(eph_seed);
                    self.led_status_g.set_high();
                    self.state = SignerState::PinEntry { digits: 0 };
                }

                SignerState::PinEntry { digits } => {
                    let tries = self.signer.se().remaining_tries();
                    let label = self.signer.se().label();
                    let _ = self.display.render_pin_entry(digits, tries, label).await;
                    match self.buttons.next_event().await {
                        NavEvent::Up if digits < 6 => {
                            let d = self.pin_buf[digits].saturating_sub(b'0');
                            self.pin_buf[digits] = b'0' + ((d + 1) % 10);
                        }
                        NavEvent::Down if digits < 6 => {
                            let d = self.pin_buf[digits].saturating_sub(b'0');
                            self.pin_buf[digits] = b'0' + ((d + 9) % 10);
                        }
                        NavEvent::OkShort => {
                            if digits + 1 < 6 {
                                self.state = SignerState::PinEntry { digits: digits + 1 };
                            } else {
                                let pin_attempt = Zeroizing::new(*self.pin_buf);
                                *self.pin_buf = [b'0'; 6];
                                match self.signer.se_mut().unlock_and_derive_kek(&*pin_attempt) {
                                    Ok(_kek) => {
                                        *self.unlocked_pin = *pin_attempt;
                                        self.state = SignerState::IdleMenu { cursor: 0 };
                                    }
                                    Err(SeError::PinLockedOutAndWiped | SeError::VaultWiped) => {
                                        self.scrub_session_secrets();
                                        self.led_tamper_r.set_high();
                                        self.state = SignerState::TamperWiped;
                                    }
                                    Err(_) => {
                                        self.state = SignerState::PinEntry { digits: 0 };
                                    }
                                }
                            }
                        }
                        NavEvent::Left | NavEvent::OkLongCancel => {
                            *self.pin_buf = [b'0'; 6];
                            self.state = SignerState::PinEntry {
                                digits: digits.saturating_sub(1),
                            };
                        }
                        NavEvent::Right | NavEvent::Up | NavEvent::Down => {}
                    }
                }

                SignerState::IdleMenu { cursor } => {
                    let stage_text = match cursor {
                        0 => "1. SCAN PCZT QR (SIGN)",
                        1 => "2. FROST 2-OF-3 DKG",
                        _ => "3. LOCK VAULT",
                    };
                    let _ = self
                        .display
                        .render_dkg_setup(self.signer.participant_id(), 2, 3, stage_text)
                        .await;
                    match self.buttons.next_event().await {
                        NavEvent::Up => {
                            self.state = SignerState::IdleMenu {
                                cursor: (cursor + 2) % 3,
                            };
                        }
                        NavEvent::Down => {
                            self.state = SignerState::IdleMenu {
                                cursor: (cursor + 1) % 3,
                            };
                        }
                        NavEvent::OkShort => {
                            self.state = match cursor {
                                0 => SignerState::ScanPcztQr,
                                1 => SignerState::DkgSetup { stage: 1 },
                                _ => {
                                    self.scrub_session_secrets();
                                    SignerState::PinEntry { digits: 0 }
                                }
                            };
                        }
                        NavEvent::Left | NavEvent::Right | NavEvent::OkLongCancel => {}
                    }
                }

                SignerState::DkgSetup { stage } => {
                    let label = match stage {
                        1 => "ROUND 1: EXPORT DKG COMMIT QR",
                        2 => "ROUND 2: SCAN PEER PACKAGES",
                        _ => "WRAP SHARE INTO SE NVM SLOT",
                    };
                    let _ = self
                        .display
                        .render_dkg_setup(self.signer.participant_id(), 2, 3, label)
                        .await;
                    match self.buttons.next_event().await {
                        NavEvent::OkShort => {
                            if stage < 3 {
                                self.state = SignerState::DkgSetup { stage: stage + 1 };
                            } else {
                                self.state = SignerState::IdleMenu { cursor: 0 };
                            }
                        }
                        NavEvent::Left | NavEvent::OkLongCancel => {
                            self.state = SignerState::IdleMenu { cursor: 0 };
                        }
                        _ => {}
                    }
                }

                SignerState::ScanPcztQr => {
                    if let Some(env) = self.scan_interop_envelope(UrType::ZcashPczt).await {
                        if let InteropPayload::Pczt(pczt_env) = env.payload {
                            if let Ok(summary) =
                                self.signer.inspect_pczt(&pczt_env.pczt_bytes, None)
                            {
                                // Fail-closed: reject any PCZT that has no real non-dummy spend action.
                                let Some(spend_idx) = summary
                                    .signable_actions
                                    .iter()
                                    .find(|a| !a.is_dummy_spend)
                                    .map(|a| a.action_index)
                                else {
                                    self.state = SignerState::IdleMenu { cursor: 0 };
                                    continue;
                                };
                                self.active_session_id = pczt_env.session_id;
                                self.pending_pczt_bytes = Some(pczt_env.pczt_bytes);
                                self.pending_summary = Some(summary);
                                self.pending_action_index = spend_idx;
                                self.state = SignerState::ClearSignReview;
                                continue;
                            }
                        }
                    }
                    self.state = SignerState::IdleMenu { cursor: 0 };
                }

                SignerState::ClearSignReview => {
                    if let Some(ref summary) = self.pending_summary {
                        let mut sighash_prefix: String<24> = String::new();
                        for &b in &summary.sighash[..8] {
                            let _ = write!(sighash_prefix, "{:02x}", b);
                        }
                        let ext_out = summary.outputs.iter().find(|o| !o.is_change);
                        let memo_preview = ext_out
                            .and_then(|o| o.memo_utf8.as_deref())
                            .unwrap_or("<empty memo>");
                        let recipient_preview = ext_out
                            .and_then(|o| o.user_address.as_deref())
                            .unwrap_or("orchard_verified_addr");

                        let view = ClearSignSummary {
                            recipient_preview,
                            amount_zatoshis: summary.external_output_zatoshis,
                            fee_zatoshis: summary.fee_zatoshis,
                            change_zatoshis: summary.change_zatoshis,
                            memo_preview,
                            sighash_hex_prefix: &sighash_prefix,
                            action_count: summary.signable_actions.len(),
                        };
                        let _ = self.display.render_pczt_review(&view).await;
                    }
                    match self.buttons.next_event().await {
                        NavEvent::OkShort => self.state = SignerState::FrostRound1,
                        NavEvent::Left | NavEvent::OkLongCancel => {
                            self.pending_pczt_bytes = None;
                            self.pending_summary = None;
                            self.state = SignerState::IdleMenu { cursor: 0 };
                        }
                        _ => {}
                    }
                }

                SignerState::FrostRound1 => {
                    let Some(sighash) = self.pending_summary.as_ref().map(|s| s.sighash) else {
                        self.state = SignerState::IdleMenu { cursor: 0 };
                        continue;
                    };
                    // Fresh hardware-TRNG CSPRNG seeded per Round-1 ceremony!
                    let r1_seed = self.fresh_trng_seed();
                    let mut r1_rng = ChaCha20Rng::from_seed(*r1_seed);
                    drop(r1_seed);

                    let pin = Zeroizing::new(*self.unlocked_pin);
                    match self.signer.round1_commit(
                        &*pin,
                        sighash,
                        self.pending_action_index,
                        &mut r1_rng,
                    ) {
                        Ok(r1) => {
                            self.collected_commitments.clear();
                            self.collected_commitments
                                .insert(r1.identifier, r1.commitments);
                            if let Ok(env) = InteropEnvelope::new(InteropPayload::SigningRound1(
                                SigningRound1Envelope {
                                    session_id: self.active_session_id,
                                    participant_id: r1.participant_id,
                                    sighash: r1.sighash,
                                    action_index: r1.action_index as u32,
                                    se_epoch: r1.se_epoch,
                                    commitments_bytes: r1.commitments_bytes,
                                },
                            )) {
                                if let Ok(cbor) = env.encode_cbor() {
                                    self.pending_r1_cbor = Some(cbor);
                                    self.state = SignerState::DisplayRound1Qr;
                                    continue;
                                }
                            }
                            self.state = SignerState::IdleMenu { cursor: 0 };
                        }
                        Err(frost_signer_core::SignerError::Se(
                            SeError::RollbackDetected { .. }
                            | SeError::PinLockedOutAndWiped
                            | SeError::VaultWiped,
                        )) => {
                            self.scrub_session_secrets();
                            self.led_tamper_r.set_high();
                            self.state = SignerState::TamperWiped;
                        }
                        Err(_) => {
                            self.state = SignerState::IdleMenu { cursor: 0 };
                        }
                    }
                }

                SignerState::DisplayRound1Qr => {
                    if let Some(cbor) = self.pending_r1_cbor.clone() {
                        self.display_animated_ur_qr(
                            UrType::ZcashFrostR1,
                            &cbor,
                            "UR:ZCASH-FROST-R1",
                        )
                        .await;
                    }
                    self.state = SignerState::ScanRound1Qrs;
                }

                SignerState::ScanRound1Qrs => {
                    let expected_sighash = self.pending_summary.as_ref().map(|s| s.sighash);
                    if let (Some(exp_sighash), Some(env)) = (
                        expected_sighash,
                        self.scan_interop_envelope(UrType::ZcashFrostR1).await,
                    ) {
                        if let InteropPayload::SigningRound1(peer_r1) = env.payload {
                            // Strictly verify peer Round-1 binding to active session, sighash,
                            // action index, and distinct participant ID before admitting commitment.
                            let metadata_valid = peer_r1.session_id == self.active_session_id
                                && peer_r1.sighash == exp_sighash
                                && peer_r1.action_index == self.pending_action_index as u32
                                && peer_r1.participant_id != self.signer.participant_id();
                            if metadata_valid {
                                if let (Ok(ident), Ok(comm)) = (
                                    participant_id(peer_r1.participant_id),
                                    SigningCommitments::deserialize(&peer_r1.commitments_bytes),
                                ) {
                                    self.collected_commitments.insert(ident, comm);
                                    self.state = SignerState::FrostRound2;
                                    continue;
                                }
                            }
                        }
                    }
                    self.signer.abort_active_round1_session();
                    self.state = SignerState::IdleMenu { cursor: 0 };
                }

                SignerState::FrostRound2 => {
                    let alpha_opt = self
                        .pending_summary
                        .as_ref()
                        .and_then(|s| s.signable_actions.get(self.pending_action_index))
                        .and_then(|a| a.alpha);
                    if let (Some(pczt_bytes), Some(alpha)) =
                        (self.pending_pczt_bytes.as_deref(), alpha_opt)
                    {
                        let pin = Zeroizing::new(*self.unlocked_pin);
                        if let Ok(r2) = self.signer.round2_sign_pczt(
                            &*pin,
                            pczt_bytes,
                            self.pending_action_index,
                            &self.collected_commitments,
                            SpendRandomization::ExplicitAlpha(alpha),
                        ) {
                            if let Ok(env) = InteropEnvelope::new(InteropPayload::SigningRound2(
                                SigningRound2Envelope {
                                    session_id: self.active_session_id,
                                    participant_id: r2.participant_id,
                                    sighash: r2.sighash,
                                    action_index: r2.action_index as u32,
                                    se_epoch: r2.se_epoch,
                                    randomizer_bytes: r2.randomizer_bytes,
                                    signature_share_bytes: r2.signature_share_bytes,
                                },
                            )) {
                                if let Ok(cbor) = env.encode_cbor() {
                                    self.pending_r2_cbor = Some(cbor);
                                    self.state = SignerState::DisplayRound2Qr;
                                    continue;
                                }
                            }
                        }
                    }
                    self.state = SignerState::IdleMenu { cursor: 0 };
                }

                SignerState::DisplayRound2Qr => {
                    if let Some(cbor) = self.pending_r2_cbor.clone() {
                        self.display_animated_ur_qr(
                            UrType::ZcashFrostR2,
                            &cbor,
                            "UR:ZCASH-FROST-R2",
                        )
                        .await;
                    }
                    self.pending_pczt_bytes = None;
                    self.pending_summary = None;
                    self.pending_r1_cbor = None;
                    self.pending_r2_cbor = None;
                    self.collected_commitments.clear();
                    self.state = SignerState::IdleMenu { cursor: 0 };
                }

                SignerState::TamperWiped => {
                    let sr = tamper::tamper_status_register();
                    let _ = self.display.render_tamper_wiped(sr).await;
                    loop {
                        self.led_tamper_r.toggle();
                        Timer::after(Duration::from_millis(500)).await;
                    }
                }
            }
        }
    }
}
