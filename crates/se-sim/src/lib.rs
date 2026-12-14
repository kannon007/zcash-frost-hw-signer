#![no_std]

//! `#![no_std] + alloc` behavioral Secure Element simulators for local PC and QEMU Cortex-M33 testing.
//!
//! Provides:
//! - [`Tropic01Simulator`]: Primary open RISC-V Secure Element (`SPI + Noise_XX`, ~237 KiB NVM).
//! - [`OptigaTrustMSimulator`]: Fallback Infineon Secure Element (`I2C Shielded Connection`, 10 KiB NVM).

extern crate alloc;

pub mod optiga;
pub mod tropic01;

pub use frost_signer_core;
pub use optiga::{
    OptigaTrustMSimulator, OPTIGA_DEFAULT_MAX_PIN_ATTEMPTS, OPTIGA_MAX_SLOT_BYTES, OPTIGA_NVM_BYTES,
};
pub use tropic01::{
    Tropic01Simulator, TROPIC01_DEFAULT_MAX_PIN_ATTEMPTS, TROPIC01_MAX_SLOT_BYTES,
    TROPIC01_NVM_BYTES,
};
