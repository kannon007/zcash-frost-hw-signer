//! Infineon OPTIGA Trust M (`SLS32AIA010MH`) I2C3 Protocol Driver (Route B Fallback SE).
//!
//! Hardware wiring (1:1 with `hardware/pinmux.json`):
//! - `I2C3`: `SCL=PC0 (AF4)`, `SDA=PC1 (AF4)`, `RST_N=PC2` (physically isolated from Camera I2C4).
//! - 7-bit I2C address: `0x30`, IFX-I2C Data Link + Shielded Connection implementing
//!   `frost_signer_core::SeTransport`.

use alloc::vec::Vec;
use core::cell::RefCell;

use blake2b_simd::Params as Blake2bParams;
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Key, Nonce,
};
use embassy_stm32::gpio::Output;
use embassy_stm32::i2c::{I2c, Master};
use embassy_stm32::mode::Blocking;
use embassy_time::{Duration, Timer};
use frost_signer_core::{
    validate_pin_format, ChannelProtocol, SeAttestation, SeCapabilities, SeError, SeKind,
    SeSessionInfo, SeTransport, ShareKek,
};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey as X25519Public, StaticSecret as X25519Secret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const OPTIGA_I2C_ADDR: u8 = 0x30;
const REG_DATA: u8 = 0x80;
const REG_DATA_REG_LEN: u8 = 0x81;
const REG_I2C_STATE: u8 = 0x82;
const REG_SOFT_RESET: u8 = 0x88;

const OID_PIN_COUNTER: u16 = 0xE120;
const OID_MONOTONIC_EPOCH: u16 = 0xE121;
const OID_SLOT_BASE: u16 = 0xF1D0;

const APDU_GET_DATA_OBJECT: u8 = 0x01;
const APDU_SET_DATA_OBJECT: u8 = 0x02;
const APDU_HANDSHAKE_SHIELDED: u8 = 0x20;
const APDU_PIN_UNLOCK: u8 = 0x30;
const APDU_ATTEST: u8 = 0x31;
const APDU_WIPE: u8 = 0x3F;

const OPTIGA_NVM_BYTES: u32 = 10 * 1024;
const OPTIGA_MAX_SLOT_BYTES: usize = 240;
const MAX_PIN_ATTEMPTS: u8 = 5;

#[derive(Zeroize, ZeroizeOnDrop)]
struct ShieldedKeys {
    tx_key: [u8; 32],
    rx_key: [u8; 32],
    tx_counter: u64,
    rx_counter: u64,
    session_id: [u8; 32],
    device_pubkey: [u8; 32],
}

struct OptigaInner<'d> {
    i2c: I2c<'d, Blocking, Master>,
    rst_n: Output<'d>,
    shielded: Option<ShieldedKeys>,
    frame_seq: u8,
    remaining_pin_tries: u8,
    vault_wiped: bool,
}

/// Hardware I2C3 driver for Infineon `OPTIGA Trust M` implementing [`SeTransport`].
pub struct OptigaTrustMDriver<'d> {
    inner: RefCell<OptigaInner<'d>>,
}

impl<'d> OptigaTrustMDriver<'d> {
    pub fn new(i2c: I2c<'d, Blocking, Master>, rst_n: Output<'d>) -> Self {
        Self {
            inner: RefCell::new(OptigaInner {
                i2c,
                rst_n,
                shielded: None,
                frame_seq: 0,
                remaining_pin_tries: MAX_PIN_ATTEMPTS,
                vault_wiped: false,
            }),
        }
    }

    /// Hardware warm reset via `SE_OPTIGA_RST_N` (`PC2`) + IFX-I2C soft reset.
    pub async fn init(&self) -> Result<(), SeError> {
        {
            let mut st = self.inner.borrow_mut();
            st.shielded = None;
            st.rst_n.set_low();
        }
        Timer::after(Duration::from_millis(5)).await;
        {
            let mut st = self.inner.borrow_mut();
            st.rst_n.set_high();
        }
        Timer::after(Duration::from_millis(20)).await;
        let mut st = self.inner.borrow_mut();
        st.i2c
            .blocking_write(OPTIGA_I2C_ADDR, &[REG_SOFT_RESET, 0x00, 0x00])
            .map_err(|_| SeError::TransportIo)?;
        st.wait_ready()
    }

    pub fn remaining_pin_tries(&self) -> u8 {
        self.inner.borrow().remaining_pin_tries
    }
}

impl OptigaInner<'_> {
    fn wait_ready(&mut self) -> Result<(), SeError> {
        let mut st = [0u8; 4];
        for _ in 0..200 {
            if self
                .i2c
                .blocking_write_read(OPTIGA_I2C_ADDR, &[REG_I2C_STATE], &mut st)
                .is_ok()
                && (st[0] & 0x80) == 0
            {
                return Ok(());
            }
            cortex_m::asm::delay(16_000);
        }
        Err(SeError::TransportIo)
    }

    fn wait_response_ready(&mut self) -> Result<(), SeError> {
        let mut st = [0u8; 4];
        for _ in 0..200 {
            if self
                .i2c
                .blocking_write_read(OPTIGA_I2C_ADDR, &[REG_I2C_STATE], &mut st)
                .is_ok()
                && (st[0] & 0x40) != 0
            {
                return Ok(());
            }
            cortex_m::asm::delay(16_000);
        }
        Err(SeError::TransportIo)
    }

    fn ifx_transceive(&mut self, apdu: &[u8]) -> Result<Vec<u8>, SeError> {
        if apdu.len() + 6 > 300 {
            return Err(SeError::SlotOverflow {
                max_len: 294,
                actual_len: apdu.len(),
            });
        }
        let mut frame = [0u8; 304];
        let fctr = (self.frame_seq & 0x03) << 2;
        self.frame_seq = self.frame_seq.wrapping_add(1);

        frame[0] = REG_DATA;
        frame[1] = fctr;
        frame[2] = (apdu.len() >> 8) as u8;
        frame[3] = (apdu.len() & 0xFF) as u8;
        frame[4..4 + apdu.len()].copy_from_slice(apdu);
        let fcs = crc16_ccitt_ifx(&frame[1..4 + apdu.len()]);
        frame[4 + apdu.len()] = (fcs >> 8) as u8;
        frame[5 + apdu.len()] = (fcs & 0xFF) as u8;

        self.i2c
            .blocking_write(OPTIGA_I2C_ADDR, &frame[..6 + apdu.len()])
            .map_err(|_| SeError::TransportIo)?;

        self.wait_response_ready()?;

        let mut hdr = [0u8; 2];
        self.i2c
            .blocking_write_read(OPTIGA_I2C_ADDR, &[REG_DATA_REG_LEN], &mut hdr)
            .map_err(|_| SeError::TransportIo)?;
        let total = usize::from(u16::from_be_bytes(hdr)).min(304);
        if total < 5 {
            return Err(SeError::ChannelAuthFailed);
        }

        let mut raw = [0u8; 304];
        self.i2c
            .blocking_write_read(OPTIGA_I2C_ADDR, &[REG_DATA], &mut raw[..total])
            .map_err(|_| SeError::TransportIo)?;
        let payload_len = usize::from(u16::from_be_bytes([raw[1], raw[2]]));
        if payload_len + 5 > total {
            return Err(SeError::ChannelAuthFailed);
        }
        let expected = crc16_ccitt_ifx(&raw[..3 + payload_len]);
        let actual = u16::from_be_bytes([raw[3 + payload_len], raw[4 + payload_len]]);
        if expected != actual {
            return Err(SeError::ChannelAuthFailed);
        }
        Ok(raw[3..3 + payload_len].to_vec())
    }

    fn shielded_apdu(&mut self, plaintext_apdu: &[u8]) -> Result<Vec<u8>, SeError> {
        let (tx_key, tx_counter) = {
            let s = self.shielded.as_mut().ok_or(SeError::ChannelNotEstablished)?;
            let c = s.tx_counter;
            s.tx_counter = s.tx_counter.checked_add(1).ok_or(SeError::ChannelAuthFailed)?;
            (Zeroizing::new(s.tx_key), c)
        };
        let mut nonce = [0u8; 12];
        nonce[4..12].copy_from_slice(&tx_counter.to_le_bytes());
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&*tx_key));
        let sealed = cipher
            .encrypt(Nonce::from_slice(&nonce), plaintext_apdu)
            .map_err(|_| SeError::ChannelAuthFailed)?;

        let resp_ct = self.ifx_transceive(&sealed)?;

        let (rx_key, rx_counter) = {
            let s = self.shielded.as_mut().ok_or(SeError::ChannelNotEstablished)?;
            let c = s.rx_counter;
            s.rx_counter = s.rx_counter.checked_add(1).ok_or(SeError::ChannelAuthFailed)?;
            (Zeroizing::new(s.rx_key), c)
        };
        let mut rx_nonce = [0u8; 12];
        rx_nonce[4..12].copy_from_slice(&rx_counter.to_le_bytes());
        let rx_cipher = ChaCha20Poly1305::new(Key::from_slice(&*rx_key));
        rx_cipher
            .decrypt(Nonce::from_slice(&rx_nonce), resp_ct.as_slice())
            .map_err(|_| SeError::ChannelAuthFailed)
    }
}

impl SeTransport for OptigaTrustMDriver<'_> {
    fn capabilities(&self) -> SeCapabilities {
        SeCapabilities {
            kind: SeKind::OptigaTrustM,
            max_pin_attempts: MAX_PIN_ATTEMPTS,
            nvm_bytes: OPTIGA_NVM_BYTES,
            has_hardware_monotonic_counter: true,
            encrypted_channel_protocol: ChannelProtocol::OptigaShieldedI2c,
        }
    }

    fn open_secure_channel(
        &mut self,
        host_ephemeral_seed: &[u8; 32],
    ) -> Result<SeSessionInfo, SeError> {
        let mut st = self.inner.borrow_mut();

        // Real X25519 ECDH handshake over I2C3: transmit ONLY the ephemeral public key,
        // NEVER the raw secret seed, and enforce contributory DH output.
        let host_secret = X25519Secret::from(*host_ephemeral_seed);
        let host_pub = X25519Public::from(&host_secret);

        let mut req = [0u8; 33];
        req[0] = APDU_HANDSHAKE_SHIELDED;
        req[1..33].copy_from_slice(host_pub.as_bytes());

        let resp = st.ifx_transceive(&req)?;
        if resp.len() < 72 {
            return Err(SeError::ChannelAuthFailed);
        }
        let mut se_eph_bytes = [0u8; 32];
        se_eph_bytes.copy_from_slice(&resp[0..32]);
        let mut device_pubkey = [0u8; 32];
        device_pubkey.copy_from_slice(&resp[32..64]);
        let mut epoch_bytes = [0u8; 8];
        epoch_bytes.copy_from_slice(&resp[64..72]);
        let monotonic_epoch = u64::from_le_bytes(epoch_bytes);

        let se_eph_pub = X25519Public::from(se_eph_bytes);
        let shared = host_secret.diffie_hellman(&se_eph_pub);
        if !shared.was_contributory() {
            return Err(SeError::ChannelAuthFailed);
        }

        // Bind X25519 ECDH shared secret with transcript (host_pub || se_eph_pub || device_pubkey)
        // in HKDF-SHA256 so passive I2C sniffers cannot recover session keys.
        let mut transcript_salt = [0u8; 96];
        transcript_salt[0..32].copy_from_slice(host_pub.as_bytes());
        transcript_salt[32..64].copy_from_slice(&se_eph_bytes);
        transcript_salt[64..96].copy_from_slice(&device_pubkey);

        let hk = Hkdf::<Sha256>::new(Some(&transcript_salt), shared.as_bytes());
        let mut okm = Zeroizing::new([0u8; 96]);
        hk.expand(b"OPTIGA-SHIELDED-I2C-X25519-V1", &mut *okm)
            .map_err(|_| SeError::ChannelAuthFailed)?;

        let mut tx_key = Zeroizing::new([0u8; 32]);
        let mut rx_key = Zeroizing::new([0u8; 32]);
        let mut session_id = [0u8; 32];
        tx_key.copy_from_slice(&okm[0..32]);
        rx_key.copy_from_slice(&okm[32..64]);
        session_id.copy_from_slice(&okm[64..96]);

        st.shielded = Some(ShieldedKeys {
            tx_key: *tx_key,
            rx_key: *rx_key,
            tx_counter: 0,
            rx_counter: 0,
            session_id,
            device_pubkey,
        });

        Ok(SeSessionInfo {
            kind: SeKind::OptigaTrustM,
            session_id,
            device_pubkey,
            monotonic_epoch,
            pin_retries_remaining: st.remaining_pin_tries,
            vault_wiped: st.vault_wiped,
        })
    }

    fn is_channel_open(&self) -> bool {
        self.inner.borrow().shielded.is_some()
    }

    fn close_secure_channel(&mut self) {
        self.inner.borrow_mut().shielded = None;
    }

    fn provision_vault(
        &mut self,
        initial_pin: &[u8],
        master_entropy: &[u8; 32],
    ) -> Result<(), SeError> {
        validate_pin_format(initial_pin)?;
        let pin_hash = hash_pin(initial_pin);
        let mut apdu = Zeroizing::new(Vec::with_capacity(67));
        apdu.push(APDU_SET_DATA_OBJECT);
        apdu.extend_from_slice(&OID_PIN_COUNTER.to_be_bytes());
        apdu.extend_from_slice(&*pin_hash);
        apdu.extend_from_slice(master_entropy);

        let mut st = self.inner.borrow_mut();
        let resp = st.shielded_apdu(&apdu)?;
        if resp.first().copied() != Some(0x00) {
            return Err(SeError::TransportIo);
        }
        st.remaining_pin_tries = MAX_PIN_ATTEMPTS;
        st.vault_wiped = false;
        Ok(())
    }

    fn unlock_and_derive_kek(&mut self, pin: &[u8]) -> Result<ShareKek, SeError> {
        validate_pin_format(pin)?;
        let pin_hash = hash_pin(pin);
        let mut apdu = Zeroizing::new([0u8; 35]);
        apdu[0] = APDU_PIN_UNLOCK;
        apdu[1..3].copy_from_slice(&OID_PIN_COUNTER.to_be_bytes());
        apdu[3..35].copy_from_slice(&*pin_hash);

        let mut st = self.inner.borrow_mut();
        let resp = Zeroizing::new(st.shielded_apdu(&*apdu)?);
        match resp.first().copied() {
            Some(0x00) if resp.len() >= 33 => {
                st.remaining_pin_tries = MAX_PIN_ATTEMPTS;
                let mut kek = [0u8; 32];
                kek.copy_from_slice(&resp[1..33]);
                Ok(ShareKek::new(kek))
            }
            Some(0xE1) => {
                let left = resp.get(1).copied().unwrap_or(0);
                st.remaining_pin_tries = left;
                Err(SeError::WrongPin {
                    retries_remaining: left,
                })
            }
            Some(0xE2) => {
                st.remaining_pin_tries = 0;
                st.vault_wiped = true;
                st.shielded = None;
                Err(SeError::PinLockedOutAndWiped)
            }
            _ => Err(SeError::TransportIo),
        }
    }

    fn current_monotonic_epoch(&self) -> Result<u64, SeError> {
        let mut st = self.inner.borrow_mut();
        let apdu = [
            APDU_GET_DATA_OBJECT,
            (OID_MONOTONIC_EPOCH >> 8) as u8,
            (OID_MONOTONIC_EPOCH & 0xFF) as u8,
        ];
        let resp = st.shielded_apdu(&apdu)?;
        if resp.first().copied() != Some(0x00) || resp.len() < 9 {
            return Err(SeError::TransportIo);
        }
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&resp[1..9]);
        Ok(u64::from_le_bytes(raw))
    }

    fn advance_monotonic_epoch(&mut self, expected_prev_epoch: u64) -> Result<u64, SeError> {
        let mut apdu = [0u8; 11];
        apdu[0] = APDU_SET_DATA_OBJECT;
        apdu[1..3].copy_from_slice(&OID_MONOTONIC_EPOCH.to_be_bytes());
        apdu[3..11].copy_from_slice(&expected_prev_epoch.to_le_bytes());

        let mut st = self.inner.borrow_mut();
        let resp = st.shielded_apdu(&apdu)?;
        match resp.first().copied() {
            Some(0x00) if resp.len() >= 9 => {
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
            Some(0xE3) if resp.len() >= 9 => {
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
        if data.len() > OPTIGA_MAX_SLOT_BYTES {
            return Err(SeError::SlotOverflow {
                max_len: OPTIGA_MAX_SLOT_BYTES,
                actual_len: data.len(),
            });
        }
        let oid = OID_SLOT_BASE.wrapping_add(slot_id);
        let mut apdu = Zeroizing::new(Vec::with_capacity(3 + data.len()));
        apdu.push(APDU_SET_DATA_OBJECT);
        apdu.extend_from_slice(&oid.to_be_bytes());
        apdu.extend_from_slice(data);

        let mut st = self.inner.borrow_mut();
        let resp = st.shielded_apdu(&apdu)?;
        if resp.first().copied() != Some(0x00) {
            return Err(SeError::TransportIo);
        }
        Ok(())
    }

    fn read_nvm_slot(&self, slot_id: u16) -> Result<Vec<u8>, SeError> {
        let oid = OID_SLOT_BASE.wrapping_add(slot_id);
        let apdu = [APDU_GET_DATA_OBJECT, (oid >> 8) as u8, (oid & 0xFF) as u8];
        let mut st = self.inner.borrow_mut();
        let resp = st.shielded_apdu(&apdu)?;
        match resp.first().copied() {
            Some(0x00) => Ok(resp[1..].to_vec()),
            Some(0xE4) => Err(SeError::SlotEmpty(slot_id)),
            _ => Err(SeError::TransportIo),
        }
    }

    fn erase_nvm_slot(&mut self, slot_id: u16) -> Result<(), SeError> {
        self.store_nvm_slot(slot_id, &[])
    }

    fn attest(&self, challenge: &[u8; 32]) -> Result<SeAttestation, SeError> {
        let mut apdu = [0u8; 33];
        apdu[0] = APDU_ATTEST;
        apdu[1..33].copy_from_slice(challenge);

        let mut st = self.inner.borrow_mut();
        let device_pubkey = st
            .shielded
            .as_ref()
            .ok_or(SeError::ChannelNotEstablished)?
            .device_pubkey;
        let resp = st.shielded_apdu(&apdu)?;
        if resp.first().copied() != Some(0x00) || resp.len() < 105 {
            return Err(SeError::AttestationFailed);
        }
        let mut epoch_bytes = [0u8; 8];
        epoch_bytes.copy_from_slice(&resp[1..9]);
        let mut firmware_digest = [0u8; 32];
        firmware_digest.copy_from_slice(&resp[9..41]);
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&resp[41..105]);

        Ok(SeAttestation {
            kind: SeKind::OptigaTrustM,
            device_pubkey,
            challenge: *challenge,
            monotonic_epoch: u64::from_le_bytes(epoch_bytes),
            firmware_digest,
            signature,
        })
    }

    fn emergency_tamper_wipe(&mut self) -> Result<(), SeError> {
        let mut st = self.inner.borrow_mut();
        if st.shielded.is_some() {
            let _ = st.shielded_apdu(&[APDU_WIPE]);
        }
        st.shielded = None;
        st.vault_wiped = true;
        st.remaining_pin_tries = 0;
        st.rst_n.set_low();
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

fn crc16_ccitt_ifx(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= u16::from(b);
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0x8408;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}
