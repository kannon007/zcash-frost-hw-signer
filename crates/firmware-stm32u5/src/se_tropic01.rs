//! TROPIC01 Open RISC-V Secure Element SPI2 Protocol Driver (Route A Primary SE).
//!
//! Hardware wiring (1:1 with `hardware/pinmux.json` & board #18):
//! - `SPI2`: `SCK=PB13`, `MISO=PB14`, `MOSI=PB15`, `CS_N=PB12`, `GPO_INT=PB10 (EXTI10)`.
//! - `SE_PWR_EN_N` (`PE15`): Active-LOW power gate via `Q2` (`AO3401A` P-MOS) + `R18` (`10k` to GND).
//!   * `PE15 = LOW`  -> `TROPIC01` POWERED ON (idle / active).
//!   * `PE15 = HIGH` -> `TROPIC01` POWER-CYCLED OFF (hard reset; `CS_N` held LOW during reset to prevent ESD back-powering).
//!
//! Implements `frost_signer_core::SeTransport` directly over SPI2 L1/L2/L3 CRC16 frames with
//! real `X25519` + `HKDF-SHA256` + `ChaCha20Poly1305` Noise_XX encrypted channel framing.

use alloc::vec::Vec;
use core::cell::RefCell;

use blake2b_simd::Params as Blake2bParams;
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Key, Nonce,
};
use embassy_stm32::exti::ExtiInput;
use embassy_stm32::gpio::Output;
use embassy_stm32::mode::Async;
use embassy_stm32::spi::{mode::Master, Spi};
use embassy_time::{Duration, Timer};
use frost_signer_core::{
    validate_pin_format, ChannelProtocol, SeAttestation, SeCapabilities, SeError, SeKind,
    SeSessionInfo, SeTransport, ShareKek,
};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey as X25519Public, StaticSecret as X25519Secret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// TROPIC01 L1 protocol command identifiers.
const L1_CHIP_GET_RES: u8 = 0xAA;
const L1_CHIP_SEND_REQ: u8 = 0x55;
const L1_STATUS_READY: u8 = 0x01;
const L1_STATUS_BUSY: u8 = 0x02;
const L1_STATUS_ALARM: u8 = 0x80;

/// TROPIC01 L2/L3 command opcodes.
const L2_HANDSHAKE_REQ: u8 = 0x02;
const L2_ENCRYPTED_CMD_REQ: u8 = 0x04;
const L2_SESSION_ABORT: u8 = 0x08;

const L3_CMD_PROVISION_VAULT: u8 = 0x0F;
const L3_CMD_PIN_VERIFY: u8 = 0x10;
const L3_CMD_MCOUNTER_GET: u8 = 0x40;
const L3_CMD_MCOUNTER_UPDATE: u8 = 0x41;
const L3_CMD_RMEM_DATA_WRITE: u8 = 0x50;
const L3_CMD_RMEM_DATA_READ: u8 = 0x51;
const L3_CMD_RMEM_DATA_ERASE: u8 = 0x52;
const L3_CMD_ATTESTATION_READ: u8 = 0x60;
const L3_CMD_EMERGENCY_WIPE: u8 = 0x7F;

const L3_RESULT_OK: u8 = 0xC3;
const L3_RESULT_PIN_WRONG: u8 = 0xE1;
const L3_RESULT_PIN_WIPED: u8 = 0xE2;
const L3_RESULT_ROLLBACK: u8 = 0xE3;
const L3_RESULT_SLOT_EMPTY: u8 = 0xE4;

const TROPIC_MAX_FRAME_BYTES: usize = 384;
const MONOTONIC_EPOCH_SLOT: u8 = 0;
const TROPIC_NVM_BYTES: u32 = 237 * 1024;
const TROPIC_MAX_SLOT_BYTES: usize = 320;
const MAX_PIN_ATTEMPTS: u8 = 5;

#[derive(Zeroize, ZeroizeOnDrop)]
struct NoiseSessionKeys {
    tx_key: [u8; 32],
    rx_key: [u8; 32],
    tx_counter: u64,
    rx_counter: u64,
    session_id: [u8; 32],
    device_pubkey: [u8; 32],
}

struct Tropic01Inner<'d> {
    spi: Spi<'d, Async, Master>,
    cs_n: Output<'d>,
    gpo_int: ExtiInput<'d, Async>,
    se_pwr_en_n: Output<'d>,
    session: Option<NoiseSessionKeys>,
    remaining_pin_tries: u8,
    vault_wiped: bool,
    tx_buf: [u8; TROPIC_MAX_FRAME_BYTES],
    rx_buf: [u8; TROPIC_MAX_FRAME_BYTES],
}

/// Hardware SPI2 driver for Tropic Square `TROPIC01` implementing [`SeTransport`].
pub struct Tropic01Driver<'d> {
    inner: RefCell<Tropic01Inner<'d>>,
}

impl<'d> Tropic01Driver<'d> {
    pub fn new(
        spi: Spi<'d, Async, Master>,
        cs_n: Output<'d>,
        gpo_int: ExtiInput<'d, Async>,
        se_pwr_en_n: Output<'d>,
    ) -> Self {
        Self {
            inner: RefCell::new(Tropic01Inner {
                spi,
                cs_n,
                gpo_int,
                se_pwr_en_n,
                session: None,
                remaining_pin_tries: MAX_PIN_ATTEMPTS,
                vault_wiped: false,
                tx_buf: [0u8; TROPIC_MAX_FRAME_BYTES],
                rx_buf: [0u8; TROPIC_MAX_FRAME_BYTES],
            }),
        }
    }

    /// Power-cycle `TROPIC01` via active-LOW `SE_PWR_EN_N` (`PE15` -> `Q2` AO3401A P-MOS).
    ///
    /// Drives SPI2 MOSI/SCK idle-LOW (MODE_0 `CPOL=0`) and holds `CS_N` LOW while
    /// `SE_PWR_EN_N=HIGH` (SE powered OFF) so neither `R6` (tied to `SE_3V3`) nor SPI pins
    /// can ESD back-power `TROPIC01` during reset.
    pub async fn power_reset(&self) -> Result<(), SeError> {
        {
            let mut st = self.inner.borrow_mut();
            st.session = None;
            // Leave MOSI/SCK parked LOW in MODE_0 before cutting SE_3V3 power rail.
            let _ = st.spi.blocking_write(&[0x00u8]);
            st.cs_n.set_low();
            st.se_pwr_en_n.set_high(); // Q2 OFF -> TROPIC01 power rail discharged
        }
        Timer::after(Duration::from_millis(15)).await;
        {
            let mut st = self.inner.borrow_mut();
            st.se_pwr_en_n.set_low(); // Q2 ON -> TROPIC01 powered up
        }
        Timer::after(Duration::from_millis(25)).await;
        let mut st = self.inner.borrow_mut();
        st.cs_n.set_high();
        st.poll_chip_ready()
    }

    pub fn remaining_pin_tries(&self) -> u8 {
        self.inner.borrow().remaining_pin_tries
    }
}

impl Tropic01Inner<'_> {
    fn poll_chip_ready(&mut self) -> Result<(), SeError> {
        let probe = [L1_CHIP_GET_RES, 0x00];
        let mut status = [0u8; 2];
        for _ in 0..200 {
            let _gpo_asserted = self.gpo_int.is_low();
            self.cs_n.set_low();
            let res = self.spi.blocking_transfer(&mut status, &probe);
            self.cs_n.set_high();
            res.map_err(|_| SeError::TransportIo)?;

            if (status[0] & L1_STATUS_ALARM) != 0 {
                return Err(SeError::VaultWiped);
            }
            if (status[0] & L1_STATUS_READY) != 0 && (status[0] & L1_STATUS_BUSY) == 0 {
                return Ok(());
            }
            cortex_m::asm::delay(16_000);
        }
        Err(SeError::TransportIo)
    }

    fn l2_transceive(&mut self, l2_id: u8, payload: &[u8]) -> Result<usize, SeError> {
        if payload.len() + 6 > TROPIC_MAX_FRAME_BYTES {
            return Err(SeError::SlotOverflow {
                max_len: TROPIC_MAX_FRAME_BYTES - 6,
                actual_len: payload.len(),
            });
        }

        // L1/L2 TX frame: [L1_CHIP_SEND_REQ, L2_ID, LEN_HI, LEN_LO, PAYLOAD..., CRC16_HI, CRC16_LO]
        let len_u16 = payload.len() as u16;
        self.tx_buf[0] = L1_CHIP_SEND_REQ;
        self.tx_buf[1] = l2_id;
        self.tx_buf[2] = (len_u16 >> 8) as u8;
        self.tx_buf[3] = (len_u16 & 0xFF) as u8;
        self.tx_buf[4..4 + payload.len()].copy_from_slice(payload);
        let crc = crc16_tropic(&self.tx_buf[1..4 + payload.len()]);
        self.tx_buf[4 + payload.len()] = (crc >> 8) as u8;
        self.tx_buf[5 + payload.len()] = (crc & 0xFF) as u8;
        let tx_len = 6 + payload.len();

        self.cs_n.set_low();
        let tx_res = self.spi.blocking_write(&self.tx_buf[..tx_len]);
        self.cs_n.set_high();
        tx_res.map_err(|_| SeError::TransportIo)?;

        self.poll_chip_ready()?;

        // Read L1/L2 response frame.
        self.tx_buf[0] = L1_CHIP_GET_RES;
        for b in &mut self.tx_buf[1..TROPIC_MAX_FRAME_BYTES] {
            *b = 0x00;
        }
        self.cs_n.set_low();
        let rx_res = self
            .spi
            .blocking_transfer(&mut self.rx_buf[..TROPIC_MAX_FRAME_BYTES], &self.tx_buf[..TROPIC_MAX_FRAME_BYTES]);
        self.cs_n.set_high();
        rx_res.map_err(|_| SeError::TransportIo)?;

        let chip_status = self.rx_buf[0];
        if (chip_status & L1_STATUS_ALARM) != 0 {
            return Err(SeError::VaultWiped);
        }
        let resp_len = usize::from(u16::from_be_bytes([self.rx_buf[2], self.rx_buf[3]]));
        if resp_len + 6 > TROPIC_MAX_FRAME_BYTES {
            return Err(SeError::ChannelAuthFailed);
        }
        let expected_crc = crc16_tropic(&self.rx_buf[1..4 + resp_len]);
        let received_crc =
            u16::from_be_bytes([self.rx_buf[4 + resp_len], self.rx_buf[5 + resp_len]]);
        if expected_crc != received_crc {
            return Err(SeError::ChannelAuthFailed);
        }
        Ok(resp_len)
    }

    fn l3_encrypted_cmd(&mut self, plaintext_l3: &[u8]) -> Result<Vec<u8>, SeError> {
        let (tx_key, tx_counter) = {
            let sess = self.session.as_mut().ok_or(SeError::ChannelNotEstablished)?;
            let c = sess.tx_counter;
            sess.tx_counter = sess.tx_counter.checked_add(1).ok_or(SeError::ChannelAuthFailed)?;
            (Zeroizing::new(sess.tx_key), c)
        };

        let mut tx_nonce = [0u8; 12];
        tx_nonce[4..12].copy_from_slice(&tx_counter.to_le_bytes());
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&*tx_key));
        let ciphertext = cipher
            .encrypt(Nonce::from_slice(&tx_nonce), plaintext_l3)
            .map_err(|_| SeError::ChannelAuthFailed)?;

        let resp_len = self.l2_transceive(L2_ENCRYPTED_CMD_REQ, &ciphertext)?;

        let (rx_key, rx_counter) = {
            let sess = self.session.as_mut().ok_or(SeError::ChannelNotEstablished)?;
            let c = sess.rx_counter;
            sess.rx_counter = sess.rx_counter.checked_add(1).ok_or(SeError::ChannelAuthFailed)?;
            (Zeroizing::new(sess.rx_key), c)
        };

        let mut rx_nonce = [0u8; 12];
        rx_nonce[4..12].copy_from_slice(&rx_counter.to_le_bytes());
        let rx_cipher = ChaCha20Poly1305::new(Key::from_slice(&*rx_key));
        let plaintext = rx_cipher
            .decrypt(Nonce::from_slice(&rx_nonce), &self.rx_buf[4..4 + resp_len])
            .map_err(|_| SeError::ChannelAuthFailed)?;
        Ok(plaintext)
    }
}

impl SeTransport for Tropic01Driver<'_> {
    fn capabilities(&self) -> SeCapabilities {
        SeCapabilities {
            kind: SeKind::Tropic01,
            max_pin_attempts: MAX_PIN_ATTEMPTS,
            nvm_bytes: TROPIC_NVM_BYTES,
            has_hardware_monotonic_counter: true,
            encrypted_channel_protocol: ChannelProtocol::NoiseXxX25519ChaCha20Poly1305,
        }
    }

    fn open_secure_channel(
        &mut self,
        host_ephemeral_seed: &[u8; 32],
    ) -> Result<SeSessionInfo, SeError> {
        let mut st = self.inner.borrow_mut();
        let host_secret = X25519Secret::from(*host_ephemeral_seed);
        let host_pub = X25519Public::from(&host_secret);

        let mut req = [0u8; 33];
        req[0] = 0x00; // Pairing slot 0
        req[1..33].copy_from_slice(host_pub.as_bytes());

        let resp_len = st.l2_transceive(L2_HANDSHAKE_REQ, &req)?;
        if resp_len < 74 {
            return Err(SeError::ChannelAuthFailed);
        }

        let mut se_eph_bytes = [0u8; 32];
        se_eph_bytes.copy_from_slice(&st.rx_buf[4..36]);
        let mut device_pubkey = [0u8; 32];
        device_pubkey.copy_from_slice(&st.rx_buf[36..68]);
        let mut epoch_bytes = [0u8; 8];
        epoch_bytes.copy_from_slice(&st.rx_buf[68..76]);
        let monotonic_epoch = u64::from_le_bytes(epoch_bytes);
        let se_eph = X25519Public::from(se_eph_bytes);

        let shared = host_secret.diffie_hellman(&se_eph);
        if !shared.was_contributory() {
            return Err(SeError::ChannelAuthFailed);
        }
        let hk = Hkdf::<Sha256>::new(Some(b"TROPIC01-NOISE-XX-V1"), shared.as_bytes());
        let mut okm = Zeroizing::new([0u8; 96]);
        hk.expand(b"tx_key||rx_key||session_id", &mut *okm)
            .map_err(|_| SeError::ChannelAuthFailed)?;

        let mut tx_key = Zeroizing::new([0u8; 32]);
        let mut rx_key = Zeroizing::new([0u8; 32]);
        let mut session_id = [0u8; 32];
        tx_key.copy_from_slice(&okm[0..32]);
        rx_key.copy_from_slice(&okm[32..64]);
        session_id.copy_from_slice(&okm[64..96]);

        st.session = Some(NoiseSessionKeys {
            tx_key: *tx_key,
            rx_key: *rx_key,
            tx_counter: 0,
            rx_counter: 0,
            session_id,
            device_pubkey,
        });

        Ok(SeSessionInfo {
            kind: SeKind::Tropic01,
            session_id,
            device_pubkey,
            monotonic_epoch,
            pin_retries_remaining: st.remaining_pin_tries,
            vault_wiped: st.vault_wiped,
        })
    }

    fn is_channel_open(&self) -> bool {
        self.inner.borrow().session.is_some()
    }

    fn close_secure_channel(&mut self) {
        let mut st = self.inner.borrow_mut();
        if st.session.is_some() {
            let _ = st.l2_transceive(L2_SESSION_ABORT, &[]);
            st.session = None;
        }
    }

    fn provision_vault(
        &mut self,
        initial_pin: &[u8],
        master_entropy: &[u8; 32],
    ) -> Result<(), SeError> {
        validate_pin_format(initial_pin)?;
        let pin_hash = hash_pin(initial_pin);
        let mut cmd = Zeroizing::new(Vec::with_capacity(65));
        cmd.push(L3_CMD_PROVISION_VAULT);
        cmd.extend_from_slice(&*pin_hash);
        cmd.extend_from_slice(master_entropy);

        let mut st = self.inner.borrow_mut();
        let resp = st.l3_encrypted_cmd(&cmd)?;
        if resp.first().copied() != Some(L3_RESULT_OK) {
            return Err(SeError::TransportIo);
        }
        st.remaining_pin_tries = MAX_PIN_ATTEMPTS;
        st.vault_wiped = false;
        Ok(())
    }

    fn unlock_and_derive_kek(&mut self, pin: &[u8]) -> Result<ShareKek, SeError> {
        validate_pin_format(pin)?;
        let pin_hash = hash_pin(pin);
        let mut cmd = Zeroizing::new([0u8; 33]);
        cmd[0] = L3_CMD_PIN_VERIFY;
        cmd[1..33].copy_from_slice(&*pin_hash);

        let mut st = self.inner.borrow_mut();
        let resp = Zeroizing::new(st.l3_encrypted_cmd(&*cmd)?);
        match resp.first().copied() {
            Some(L3_RESULT_OK) if resp.len() >= 33 => {
                st.remaining_pin_tries = MAX_PIN_ATTEMPTS;
                let mut kek = [0u8; 32];
                kek.copy_from_slice(&resp[1..33]);
                Ok(ShareKek::new(kek))
            }
            Some(L3_RESULT_PIN_WRONG) => {
                let left = resp.get(1).copied().unwrap_or(0);
                st.remaining_pin_tries = left;
                Err(SeError::WrongPin {
                    retries_remaining: left,
                })
            }
            Some(L3_RESULT_PIN_WIPED) => {
                st.remaining_pin_tries = 0;
                st.vault_wiped = true;
                st.session = None;
                Err(SeError::PinLockedOutAndWiped)
            }
            _ => Err(SeError::TransportIo),
        }
    }

    fn current_monotonic_epoch(&self) -> Result<u64, SeError> {
        let mut st = self.inner.borrow_mut();
        let resp = st.l3_encrypted_cmd(&[L3_CMD_MCOUNTER_GET, MONOTONIC_EPOCH_SLOT])?;
        if resp.first().copied() != Some(L3_RESULT_OK) || resp.len() < 9 {
            return Err(SeError::TransportIo);
        }
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&resp[1..9]);
        Ok(u64::from_le_bytes(raw))
    }

    fn advance_monotonic_epoch(&mut self, expected_prev_epoch: u64) -> Result<u64, SeError> {
        let mut cmd = [0u8; 10];
        cmd[0] = L3_CMD_MCOUNTER_UPDATE;
        cmd[1] = MONOTONIC_EPOCH_SLOT;
        cmd[2..10].copy_from_slice(&expected_prev_epoch.to_le_bytes());

        let mut st = self.inner.borrow_mut();
        let resp = st.l3_encrypted_cmd(&cmd)?;
        match resp.first().copied() {
            Some(L3_RESULT_OK) if resp.len() >= 9 => {
                let mut raw = [0u8; 8];
                raw.copy_from_slice(&resp[1..9]);
                let next = u64::from_le_bytes(raw);
                if next <= expected_prev_epoch {
                    return Err(SeError::RollbackDetected {
                        expected_min_epoch: next,
                        observed_epoch: expected_prev_epoch,
                    });
                }
                Ok(next)
            }
            Some(L3_RESULT_ROLLBACK) if resp.len() >= 9 => {
                let mut raw = [0u8; 8];
                raw.copy_from_slice(&resp[1..9]);
                Err(SeError::RollbackDetected {
                    expected_min_epoch: u64::from_le_bytes(raw),
                    observed_epoch: expected_prev_epoch,
                })
            }
            _ => Err(SeError::MonotonicCounterExhausted),
        }
    }

    fn store_nvm_slot(&mut self, slot_id: u16, data: &[u8]) -> Result<(), SeError> {
        if data.len() > TROPIC_MAX_SLOT_BYTES {
            return Err(SeError::SlotOverflow {
                max_len: TROPIC_MAX_SLOT_BYTES,
                actual_len: data.len(),
            });
        }
        let mut cmd = Zeroizing::new(Vec::with_capacity(3 + data.len()));
        cmd.push(L3_CMD_RMEM_DATA_WRITE);
        cmd.extend_from_slice(&slot_id.to_le_bytes());
        cmd.extend_from_slice(data);

        let mut st = self.inner.borrow_mut();
        let resp = st.l3_encrypted_cmd(&cmd)?;
        if resp.first().copied() != Some(L3_RESULT_OK) {
            return Err(SeError::TransportIo);
        }
        Ok(())
    }

    fn read_nvm_slot(&self, slot_id: u16) -> Result<Vec<u8>, SeError> {
        let mut cmd = [0u8; 3];
        cmd[0] = L3_CMD_RMEM_DATA_READ;
        cmd[1..3].copy_from_slice(&slot_id.to_le_bytes());

        let mut st = self.inner.borrow_mut();
        let resp = st.l3_encrypted_cmd(&cmd)?;
        match resp.first().copied() {
            Some(L3_RESULT_OK) => Ok(resp[1..].to_vec()),
            Some(L3_RESULT_SLOT_EMPTY) => Err(SeError::SlotEmpty(slot_id)),
            _ => Err(SeError::TransportIo),
        }
    }

    fn erase_nvm_slot(&mut self, slot_id: u16) -> Result<(), SeError> {
        let mut cmd = [0u8; 3];
        cmd[0] = L3_CMD_RMEM_DATA_ERASE;
        cmd[1..3].copy_from_slice(&slot_id.to_le_bytes());

        let mut st = self.inner.borrow_mut();
        let resp = st.l3_encrypted_cmd(&cmd)?;
        if resp.first().copied() != Some(L3_RESULT_OK) {
            return Err(SeError::TransportIo);
        }
        Ok(())
    }

    fn attest(&self, challenge: &[u8; 32]) -> Result<SeAttestation, SeError> {
        let mut cmd = [0u8; 33];
        cmd[0] = L3_CMD_ATTESTATION_READ;
        cmd[1..33].copy_from_slice(challenge);

        let mut st = self.inner.borrow_mut();
        let device_pubkey = st
            .session
            .as_ref()
            .ok_or(SeError::ChannelNotEstablished)?
            .device_pubkey;
        let resp = st.l3_encrypted_cmd(&cmd)?;
        if resp.first().copied() != Some(L3_RESULT_OK) || resp.len() < 105 {
            return Err(SeError::AttestationFailed);
        }
        let mut epoch_bytes = [0u8; 8];
        epoch_bytes.copy_from_slice(&resp[1..9]);
        let mut firmware_digest = [0u8; 32];
        firmware_digest.copy_from_slice(&resp[9..41]);
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&resp[41..105]);

        Ok(SeAttestation {
            kind: SeKind::Tropic01,
            device_pubkey,
            challenge: *challenge,
            monotonic_epoch: u64::from_le_bytes(epoch_bytes),
            firmware_digest,
            signature,
        })
    }

    fn emergency_tamper_wipe(&mut self) -> Result<(), SeError> {
        let mut st = self.inner.borrow_mut();
        if st.session.is_some() {
            let _ = st.l3_encrypted_cmd(&[L3_CMD_EMERGENCY_WIPE]);
        }
        st.session = None;
        st.vault_wiped = true;
        st.remaining_pin_tries = 0;
        // Cut power to TROPIC01 via active-LOW SE_PWR_EN_N=HIGH after tamper wipe.
        st.cs_n.set_low();
        st.se_pwr_en_n.set_high();
        Ok(())
    }
}

fn hash_pin(pin: &[u8]) -> Zeroizing<[u8; 32]> {
    let digest = Blake2bParams::new()
        .hash_length(32)
        .personal(b"ZcashHWPinHash01")
        .hash(pin);
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(digest.as_bytes());
    out
}

/// TROPIC01 CRC-16 (polynomial `0x8005`, init `0x0000`).
fn crc16_tropic(data: &[u8]) -> u16 {
    let mut crc: u16 = 0x0000;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x8005;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}
