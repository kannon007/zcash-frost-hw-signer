//! OV2640 / GC0308 DVP Camera Driver over STM32U585 DCMI + GPDMA + I2C4 (SCCB).
//!
//! Captures QVGA `320x240` frames in YUV422 over 8-bit DCMI and extracts the 8-bit
//! grayscale luminance (`Y`) plane (`76,800` bytes) directly for QR decoding.

use embassy_stm32::dcmi::{Dcmi, Error as DcmiError};
use embassy_stm32::gpio::Output;
use embassy_stm32::i2c::{Error as I2cError, I2c, Master};
use embassy_stm32::mode::Blocking;
use embassy_stm32::peripherals;
use embassy_time::{Duration, Timer};

pub const CAM_WIDTH: usize = 320;
pub const CAM_HEIGHT: usize = 240;
pub const GRAYSCALE_FRAME_BYTES: usize = CAM_WIDTH * CAM_HEIGHT; // 76,800 bytes
/// YUV422 packed frame = 2 bytes per pixel (Y0, U, Y1, V) = 38,400 u32 words (153,600 bytes).
/// To keep static SRAM well under STM32U585 budget, we support single-buffer in-place
/// YUV422->Y8 capture in a dedicated reusable arena OR direct 8-bit grayscale stream.
pub const YUV422_FRAME_WORDS: usize = (CAM_WIDTH * CAM_HEIGHT * 2) / 4;

const OV2640_SCCB_ADDR: u8 = 0x30;
const GC0308_SCCB_ADDR: u8 = 0x21;

const OV2640_PID_HIGH: u8 = 0x26;
const GC0308_CHIP_ID: u8 = 0x9B;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraSensor {
    Ov2640,
    Gc0308,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraError {
    SccbBus(I2cError),
    UnknownSensor(u8),
    DcmiCapture(DcmiError),
}

/// Minimal OV2640 register sequence for QVGA (320x240) YUV422 output (DSP bank + sensor bank).
const OV2640_QVGA_YUV422_REGS: &[(u8, u8)] = &[
    (0xFF, 0x01), // Select sensor register bank
    (0x12, 0x80), // COM7: software reset
    (0x11, 0x01), // CLKRC: internal clock divider
    (0x12, 0x40), // COM7: CIF/QVGA preview mode
    (0x04, 0x28), // REG04: horizontal/vertical scan defaults
    (0x17, 0x11), // HSTART
    (0x18, 0x43), // HSTOP
    (0x19, 0x00), // VSTART
    (0x1A, 0x4B), // VSTOP
    (0x32, 0x09), // REG32
    (0xFF, 0x00), // Select DSP register bank
    (0xE0, 0x04), // RESET: DVP reset
    (0xC2, 0x08), // CTRL0: YUV422 output enable
    (0xDA, 0x00), // IMAGE_MODE: YUV422
    (0xD7, 0x03), // R_DVP_SP
    (0x51, 0x90), // H_SIZE = 320 / 4 = 80 (scaled via ZMOW)
    (0x52, 0x60), // V_SIZE
    (0x5A, 0x50), // ZMOW: output width 320 (0x50 * 4)
    (0x5B, 0x3C), // ZMOH: output height 240 (0x3C * 4)
    (0x5C, 0x00), // ZMHH
    (0xE0, 0x00), // Release DVP reset
];

/// Minimal GC0308 register sequence for QVGA (320x240) YUV422 (Y-first) grayscale-friendly capture.
const GC0308_QVGA_YUV422_REGS: &[(u8, u8)] = &[
    (0xFE, 0x00), // Page 0
    (0x03, 0x01), // Exposure high
    (0x04, 0x2C), // Exposure low
    (0x0F, 0x00), // Subsampling / windowing page
    (0x14, 0x10), // CISCTL_MODE1: orientation normal
    (0x24, 0xA2), // OUTPUT_FMT: YCbYCr (Y at even bytes)
    (0x25, 0x0F), // SYNC_MODE: VSYNC/HSYNC active polarity
    (0x26, 0x03), // OUTPUT_EN: enable D0..D7 + PCLK + HSYNC + VSYNC
    (0x56, 0x01), // Subsample enable (640x480 -> 320x240 QVGA)
    (0x57, 0x02), // Row subsample 2x
    (0x58, 0x02), // Col subsample 2x
    (0x59, 0x11), // Pixel skip ratio
    (0x22, 0x57), // AAAA_EN: auto exposure / white balance enabled for QR contrast
];

pub struct DvpCamera<'d> {
    dcmi: Dcmi<'d, peripherals::DCMI>,
    sccb: I2c<'d, Blocking, Master>,
    rst_n: Output<'d>,
    pwdn: Output<'d>,
    sensor: Option<CameraSensor>,
}

impl<'d> DvpCamera<'d> {
    pub fn new(
        dcmi: Dcmi<'d, peripherals::DCMI>,
        sccb: I2c<'d, Blocking, Master>,
        rst_n: Output<'d>,
        pwdn: Output<'d>,
    ) -> Self {
        Self {
            dcmi,
            sccb,
            rst_n,
            pwdn,
            sensor: None,
        }
    }

    /// Power-cycle, hardware-reset, probe SCCB for OV2640 or GC0308, and upload QVGA register table.
    pub async fn init(&mut self) -> Result<CameraSensor, CameraError> {
        // Wake sensor from PWDN and toggle active-low reset.
        self.pwdn.set_low();
        self.rst_n.set_low();
        Timer::after(Duration::from_millis(10)).await;
        self.rst_n.set_high();
        Timer::after(Duration::from_millis(20)).await;

        // 1. Try probing OV2640 (bank 0x01, reg 0x0A == 0x26).
        if self.sccb_write(OV2640_SCCB_ADDR, 0xFF, 0x01).is_ok() {
            if let Ok(pid) = self.sccb_read(OV2640_SCCB_ADDR, 0x0A) {
                if pid == OV2640_PID_HIGH {
                    for &(reg, val) in OV2640_QVGA_YUV422_REGS {
                        self.sccb_write(OV2640_SCCB_ADDR, reg, val)?;
                        if reg == 0x12 && val == 0x80 {
                            Timer::after(Duration::from_millis(15)).await;
                        }
                    }
                    self.sensor = Some(CameraSensor::Ov2640);
                    return Ok(CameraSensor::Ov2640);
                }
            }
        }

        // 2. Fallback probe GC0308 (reg 0x00 == 0x9B).
        let chip_id = self.sccb_read(GC0308_SCCB_ADDR, 0x00)?;
        if chip_id == GC0308_CHIP_ID {
            for &(reg, val) in GC0308_QVGA_YUV422_REGS {
                self.sccb_write(GC0308_SCCB_ADDR, reg, val)?;
            }
            self.sensor = Some(CameraSensor::Gc0308);
            return Ok(CameraSensor::Gc0308);
        }

        Err(CameraError::UnknownSensor(chip_id))
    }

    pub fn sensor(&self) -> Option<CameraSensor> {
        self.sensor
    }

    /// Place camera sensor into low-power PWDN when not actively scanning QR frames.
    pub fn standby(&mut self) {
        self.pwdn.set_high();
    }

    /// Wake camera sensor from PWDN before QR scanning.
    pub async fn wake(&mut self) {
        self.pwdn.set_low();
        Timer::after(Duration::from_millis(10)).await;
    }

    /// Capture one QVGA `320x240` YUV422 frame over DCMI+GPDMA into a static `153,600`-byte
    /// arena and compact the `76,800`-byte 8-bit grayscale luminance (`Y`) plane **in-place**
    /// into bytes `0..76_800` (zero heap allocation, leaving the entire 256 KiB heap free for
    /// `QrUrReceiver`).
    pub async fn capture_qvga_grayscale_in_place<'a>(
        &mut self,
        frame_arena: &'a mut [u32; YUV422_FRAME_WORDS],
    ) -> Result<&'a [u8], CameraError> {
        self.dcmi
            .capture(frame_arena.as_mut_slice())
            .await
            .map_err(CameraError::DcmiCapture)?;

        // SAFETY: `[u32; YUV422_FRAME_WORDS]` is contiguous initialized memory of length
        // `YUV422_FRAME_WORDS * 4 == 153_600` bytes; viewing as `&mut [u8]` has alignment 1.
        let bytes = unsafe {
            core::slice::from_raw_parts_mut(
                frame_arena.as_mut_ptr() as *mut u8,
                YUV422_FRAME_WORDS * 4,
            )
        };

        // In-place compaction: word `i` starts at `4*i` (`[Y0, U0, Y1, V0]`), and we write
        // `Y0 -> 2*i`, `Y1 -> 2*i + 1`. Because `2*i + 1 < 4*i` for all `i >= 1` (and for
        // `i == 0` we read both `bytes[0]` and `bytes[2]` before writing `bytes[0..2]`),
        // compaction never overwrites unread Y pixels.
        for i in 0..YUV422_FRAME_WORDS {
            let src = i * 4;
            let dst = i * 2;
            let y0 = bytes[src];
            let y1 = bytes[src + 2];
            bytes[dst] = y0;
            bytes[dst + 1] = y1;
        }

        Ok(&bytes[..GRAYSCALE_FRAME_BYTES])
    }

    fn sccb_write(&mut self, addr: u8, reg: u8, val: u8) -> Result<(), CameraError> {
        self.sccb
            .blocking_write(addr, &[reg, val])
            .map_err(CameraError::SccbBus)
    }

    fn sccb_read(&mut self, addr: u8, reg: u8) -> Result<u8, CameraError> {
        let mut out = [0u8; 1];
        self.sccb
            .blocking_write_read(addr, &[reg], &mut out)
            .map_err(CameraError::SccbBus)?;
        Ok(out[0])
    }
}
