#![no_std]
#![no_main]

extern crate alloc;

mod board;
mod buttons;
mod camera;
mod display;
mod fsm;
#[cfg(feature = "se-optiga")]
mod se_optiga;
#[cfg(not(feature = "se-optiga"))]
mod se_tropic01;
mod tamper;

use core::mem::MaybeUninit;
use core::panic::PanicInfo;
use embassy_executor::Spawner;
use embedded_alloc::LlffHeap as Heap;

use crate::board::Board;
use crate::buttons::NavButtons;
use crate::camera::{DvpCamera, YUV422_FRAME_WORDS};
use crate::display::St7789Display;
use crate::fsm::{ActiveSe, SignerFsm};
#[cfg(feature = "se-optiga")]
use crate::se_optiga::OptigaTrustMDriver;
#[cfg(not(feature = "se-optiga"))]
use crate::se_tropic01::Tropic01Driver;

/// Bounded 256 KiB heap arena inside STM32U585's 768 KiB contiguous main SRAM1+2+3.
/// Stays 100% free for `QrUrReceiver` (<=160 KiB DoS cap) and `frost-signer-core`.
const HEAP_SIZE: usize = 256 * 1024;
static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];

/// Dedicated static 153,600-byte DCMI camera DMA arena (compacted in-place to 76,800-byte
/// grayscale plane) so QVGA frame capture consumes ZERO heap during QR scanning.
static mut CAMERA_FRAME_ARENA: [u32; YUV422_FRAME_WORDS] = [0u32; YUV422_FRAME_WORDS];

#[global_allocator]
static HEAP: Heap = Heap::empty();

#[embassy_executor::main]
async fn main(_spawner: Spawner) -> ! {
    // 1. Initialize bounded embedded heap allocator.
    // SAFETY: Called once at startup prior to any dynamic allocation.
    unsafe {
        HEAP.init(core::ptr::addr_of_mut!(HEAP_MEM) as usize, HEAP_SIZE);
    }

    // 2. Configure STM32U585VIT6 @ 160 MHz (16 MHz HSE -> PLL1, HSI -> RNG, USB HSI48 disabled).
    let p = embassy_stm32::init(board::clock_config());

    // 3. Initialize all STM32U585VIT6 peripherals matching `hardware/pinmux.json` 1:1 (incl. hardware RNG).
    let mut b = Board::init(p);

    // 4. Arm hardware enclosure tamper detection (`TAMP_OUT1=PA0 -> SW6 -> TAMP_IN1=PC13`)
    //    seeded with 128 bits from STM32U585's NIST SP800-90B hardware TRNG BEFORE any SE session.
    let atseed_words = [
        b.trng.next_u32(),
        b.trng.next_u32(),
        b.trng.next_u32(),
        b.trng.next_u32(),
    ];
    tamper::arm_hardware_tamper(atseed_words);

    let display = St7789Display::new(b.lcd_spi, b.lcd_cs_n, b.lcd_dc, b.lcd_rst_n);
    let camera = DvpCamera::new(b.camera_dcmi, b.camera_sccb, b.camera_rst_n, b.camera_pwdn);
    let buttons = NavButtons::new(b.btn_up, b.btn_down, b.btn_left, b.btn_right, b.btn_ok);

    // 5. Select Route A (TROPIC01 SPI2 primary) or Route B (OPTIGA Trust M I2C3 fallback).
    #[cfg(feature = "se-optiga")]
    let se = {
        let optiga = OptigaTrustMDriver::new(b.optiga_i2c, b.optiga_rst_n);
        let _ = optiga.init().await;
        let _ = (b.tropic_spi, b.tropic_cs_n, b.tropic_gpo_int, b.se_pwr_en_n);
        ActiveSe::Optiga(optiga)
    };

    #[cfg(not(feature = "se-optiga"))]
    let se = {
        let tropic = Tropic01Driver::new(
            b.tropic_spi,
            b.tropic_cs_n,
            b.tropic_gpo_int,
            b.se_pwr_en_n,
        );
        let _ = tropic.power_reset().await;
        let _ = (b.optiga_i2c, b.optiga_rst_n);
        ActiveSe::Tropic01(tropic)
    };

    // Keep MCO camera XCLK and backlight PWM alive for the entire firmware lifetime.
    let _keep_alive = (b.camera_xclk, b.lcd_bl_pwm);

    // SAFETY: `main` runs once and hands exclusive ownership of `CAMERA_FRAME_ARENA` to `SignerFsm`.
    let camera_arena = unsafe { &mut *core::ptr::addr_of_mut!(CAMERA_FRAME_ARENA) };

    // 6. Run the air-gapped Zcash FROST Hardware Signer FSM.
    let mut fsm = SignerFsm::new(
        display,
        camera,
        camera_arena,
        buttons,
        se,
        b.trng,
        b.led_status_g,
        b.led_tamper_r,
    );
    fsm.run().await
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    // Defense-in-depth: wipe Backup SRAM & secret scratchpad on any firmware panic.
    tamper::zeroize_backup_and_session_sram();
    cortex_m::interrupt::disable();
    loop {
        cortex_m::asm::wfi();
    }
}
