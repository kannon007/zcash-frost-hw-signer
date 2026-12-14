//! ST7789 2.4" IPS SPI+DMA Display Driver (240x320 RGB565) and embedded-graphics UI screens.
//!
//! Uses a compact strip buffer rather than a 153 KiB full framebuffer so SRAM stays well
//! within STM32U585 budgets while supporting crisp Clear-Sign screens and animated QR rendering.

use core::fmt::Write as _;
use embassy_stm32::gpio::Output;
use embassy_stm32::mode::Async;
use embassy_stm32::spi::{Error as SpiError, Spi, mode::Master};
use embassy_time::{Duration, Timer};
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::geometry::{OriginDimensions, Point, Size};
use embedded_graphics::mono_font::ascii::{FONT_6X10, FONT_9X15_BOLD};
use embedded_graphics::mono_font::MonoTextStyle;
use embedded_graphics::pixelcolor::{Rgb565, RgbColor};
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{PrimitiveStyle, Rectangle};
use embedded_graphics::text::Text;
use heapless::String;
use qr_ur_transport::{QrMatrix, RGB565_BLACK, RGB565_WHITE};

pub const LCD_WIDTH: u16 = 240;
pub const LCD_HEIGHT: u16 = 320;

/// Bounded DMA transfer chunk (240 pixels * 10 rows * 2 bytes = 4,800 bytes).
const STRIP_ROWS: usize = 10;
const STRIP_BUF_BYTES: usize = (LCD_WIDTH as usize) * STRIP_ROWS * 2;

// ST7789 command opcodes
const CMD_SWRESET: u8 = 0x01;
const CMD_SLPOUT: u8 = 0x11;
const CMD_NORON: u8 = 0x13;
const CMD_INVON: u8 = 0x21;
const CMD_DISPON: u8 = 0x29;
const CMD_CASET: u8 = 0x2A;
const CMD_RASET: u8 = 0x2B;
const CMD_RAMWR: u8 = 0x2C;
const CMD_MADCTL: u8 = 0x36;
const CMD_COLMOD: u8 = 0x3A;

/// Clear-Sign transaction summary shown on the hardware LCD prior to user confirmation.
pub struct ClearSignSummary<'a> {
    pub recipient_preview: &'a str,
    pub amount_zatoshis: u64,
    pub fee_zatoshis: u64,
    pub change_zatoshis: u64,
    pub memo_preview: &'a str,
    pub sighash_hex_prefix: &'a str,
    pub action_count: usize,
}

pub struct St7789Display<'d> {
    spi: Spi<'d, Async, Master>,
    cs_n: Output<'d>,
    dc: Output<'d>,
    rst_n: Output<'d>,
    strip_buf: [u8; STRIP_BUF_BYTES],
}

impl<'d> St7789Display<'d> {
    pub fn new(
        spi: Spi<'d, Async, Master>,
        cs_n: Output<'d>,
        dc: Output<'d>,
        rst_n: Output<'d>,
    ) -> Self {
        Self {
            spi,
            cs_n,
            dc,
            rst_n,
            strip_buf: [0u8; STRIP_BUF_BYTES],
        }
    }

    /// Execute full ST7789 hardware reset & IPS initialization sequence (240x320 RGB565).
    pub async fn init(&mut self) -> Result<(), SpiError> {
        self.cs_n.set_high();
        self.rst_n.set_low();
        Timer::after(Duration::from_millis(20)).await;
        self.rst_n.set_high();
        Timer::after(Duration::from_millis(120)).await;

        self.write_cmd(CMD_SWRESET).await?;
        Timer::after(Duration::from_millis(150)).await;

        self.write_cmd(CMD_SLPOUT).await?;
        Timer::after(Duration::from_millis(120)).await;

        // 16-bit RGB565 pixel format
        self.write_cmd_data(CMD_COLMOD, &[0x55]).await?;
        // Portrait 240x320, RGB order
        self.write_cmd_data(CMD_MADCTL, &[0x00]).await?;
        // IPS panel color inversion ON
        self.write_cmd(CMD_INVON).await?;
        self.write_cmd(CMD_NORON).await?;
        self.write_cmd(CMD_DISPON).await?;
        Timer::after(Duration::from_millis(20)).await;

        self.fill_screen_dma(Rgb565::BLACK).await
    }

    async fn write_cmd(&mut self, cmd: u8) -> Result<(), SpiError> {
        self.dc.set_low();
        self.cs_n.set_low();
        let res = self.spi.write(&[cmd]).await;
        self.cs_n.set_high();
        res
    }

    async fn write_cmd_data(&mut self, cmd: u8, data: &[u8]) -> Result<(), SpiError> {
        self.write_cmd(cmd).await?;
        if !data.is_empty() {
            self.dc.set_high();
            self.cs_n.set_low();
            let res = self.spi.write(data).await;
            self.cs_n.set_high();
            res?;
        }
        Ok(())
    }

    fn write_cmd_blocking(&mut self, cmd: u8) -> Result<(), SpiError> {
        self.dc.set_low();
        self.cs_n.set_low();
        let res = self.spi.blocking_write(&[cmd]);
        self.cs_n.set_high();
        res
    }

    fn write_data_blocking(&mut self, data: &[u8]) -> Result<(), SpiError> {
        self.dc.set_high();
        self.cs_n.set_low();
        let res = self.spi.blocking_write(data);
        self.cs_n.set_high();
        res
    }

    fn set_window_blocking(&mut self, x0: u16, y0: u16, x1: u16, y1: u16) -> Result<(), SpiError> {
        self.write_cmd_blocking(CMD_CASET)?;
        self.write_data_blocking(&[
            (x0 >> 8) as u8,
            (x0 & 0xFF) as u8,
            (x1 >> 8) as u8,
            (x1 & 0xFF) as u8,
        ])?;
        self.write_cmd_blocking(CMD_RASET)?;
        self.write_data_blocking(&[
            (y0 >> 8) as u8,
            (y0 & 0xFF) as u8,
            (y1 >> 8) as u8,
            (y1 & 0xFF) as u8,
        ])?;
        self.write_cmd_blocking(CMD_RAMWR)
    }

    /// Fill the entire 240x320 screen using async GPDMA strip transfers.
    pub async fn fill_screen_dma(&mut self, color: Rgb565) -> Result<(), SpiError> {
        let raw = embedded_graphics::pixelcolor::raw::RawU16::from(color).into_inner();
        let hi = (raw >> 8) as u8;
        let lo = (raw & 0xFF) as u8;
        for px in self.strip_buf.chunks_exact_mut(2) {
            px[0] = hi;
            px[1] = lo;
        }

        self.set_window_blocking(0, 0, LCD_WIDTH - 1, LCD_HEIGHT - 1)?;
        self.dc.set_high();
        self.cs_n.set_low();

        let strips = (LCD_HEIGHT as usize) / STRIP_ROWS;
        for _ in 0..strips {
            if let Err(e) = self.spi.write(&self.strip_buf).await {
                self.cs_n.set_high();
                return Err(e);
            }
        }
        self.cs_n.set_high();
        Ok(())
    }

    /// Screen 1: PIN Entry UI (never renders raw PIN digits, only masked asterisks).
    pub async fn render_pin_entry(
        &mut self,
        digits_entered: usize,
        remaining_attempts: u8,
        se_label: &str,
    ) -> Result<(), SpiError> {
        self.fill_screen_dma(Rgb565::BLACK).await?;
        let header = MonoTextStyle::new(&FONT_9X15_BOLD, Rgb565::YELLOW);
        let body = MonoTextStyle::new(&FONT_6X10, Rgb565::WHITE);
        let warn = MonoTextStyle::new(&FONT_6X10, Rgb565::CSS_ORANGE);

        let _ = Text::new("ZCASH FROST SIGNER", Point::new(28, 30), header).draw(self);
        let _ = Text::new("AIR-GAPPED 2-OF-3 SE VAULT", Point::new(34, 50), body).draw(self);

        let mut se_line: String<40> = String::new();
        let _ = write!(se_line, "SE: {}", se_label);
        let _ = Text::new(&se_line, Point::new(16, 80), body).draw(self);

        let _ = Text::new("ENTER 6-DIGIT PIN:", Point::new(16, 120), header).draw(self);

        let mut masked: String<24> = String::new();
        for idx in 0..6 {
            let _ = masked.push(if idx < digits_entered { '*' } else { '_' });
            let _ = masked.push(' ');
        }
        let _ = Text::new(&masked, Point::new(40, 155), header).draw(self);

        let mut tries: String<40> = String::new();
        let _ = write!(tries, "ATTEMPTS LEFT: {} (AUTO-WIPE)", remaining_attempts);
        let _ = Text::new(&tries, Point::new(16, 210), warn).draw(self);
        let _ = Text::new("UP/DN: DIGIT  OK: CONFIRM", Point::new(24, 285), body).draw(self);
        Ok(())
    }

    /// Screen 2: DKG 2-of-3 Setup & Ceremony Progress screen.
    pub async fn render_dkg_setup(
        &mut self,
        participant_id: u16,
        threshold: u16,
        max_signers: u16,
        stage_label: &str,
    ) -> Result<(), SpiError> {
        self.fill_screen_dma(Rgb565::BLACK).await?;
        let header = MonoTextStyle::new(&FONT_9X15_BOLD, Rgb565::CYAN);
        let body = MonoTextStyle::new(&FONT_6X10, Rgb565::WHITE);

        let _ = Text::new("FROST DKG CEREMONY", Point::new(28, 32), header).draw(self);
        let mut cfg_line: String<40> = String::new();
        let _ = write!(
            cfg_line,
            "SCHEME: {}-OF-{}  SIGNER #{}",
            threshold, max_signers, participant_id
        );
        let _ = Text::new(&cfg_line, Point::new(16, 72), body).draw(self);
        let _ = Text::new("CURVE: RedPallas (ZIP-312)", Point::new(16, 96), body).draw(self);
        let _ = Text::new("STAGE:", Point::new(16, 136), header).draw(self);
        let _ = Text::new(stage_label, Point::new(16, 160), body).draw(self);
        let _ = Text::new("OK: CONTINUE   LEFT: CANCEL", Point::new(16, 290), body).draw(self);
        Ok(())
    }

    /// Screen 3: Clear-Sign ZIP-374 PCZT Review (Recipient, Amount, Fee, Change, Memo, Sighash).
    pub async fn render_pczt_review(
        &mut self,
        summary: &ClearSignSummary<'_>,
    ) -> Result<(), SpiError> {
        self.fill_screen_dma(Rgb565::BLACK).await?;
        let header = MonoTextStyle::new(&FONT_9X15_BOLD, Rgb565::GREEN);
        let label = MonoTextStyle::new(&FONT_6X10, Rgb565::YELLOW);
        let value = MonoTextStyle::new(&FONT_6X10, Rgb565::WHITE);

        let _ = Text::new("CLEAR-SIGN ORCHARD TX", Point::new(18, 26), header).draw(self);

        let mut line: String<48> = String::new();
        let _ = Text::new("RECIPIENT:", Point::new(12, 54), label).draw(self);
        let _ = Text::new(summary.recipient_preview, Point::new(12, 68), value).draw(self);

        let _ = write!(
            line,
            "SEND:   {}.{:08} ZEC",
            summary.amount_zatoshis / 100_000_000,
            summary.amount_zatoshis % 100_000_000
        );
        let _ = Text::new(&line, Point::new(12, 98), value).draw(self);

        line.clear();
        let _ = write!(
            line,
            "FEE:    {}.{:08} ZEC",
            summary.fee_zatoshis / 100_000_000,
            summary.fee_zatoshis % 100_000_000
        );
        let _ = Text::new(&line, Point::new(12, 118), value).draw(self);

        line.clear();
        let _ = write!(
            line,
            "CHANGE: {}.{:08} ZEC",
            summary.change_zatoshis / 100_000_000,
            summary.change_zatoshis % 100_000_000
        );
        let _ = Text::new(&line, Point::new(12, 138), value).draw(self);

        line.clear();
        let _ = write!(line, "ORCHARD ACTIONS: {}", summary.action_count);
        let _ = Text::new(&line, Point::new(12, 162), value).draw(self);

        let _ = Text::new("MEMO:", Point::new(12, 188), label).draw(self);
        let _ = Text::new(summary.memo_preview, Point::new(12, 202), value).draw(self);

        let _ = Text::new("ZIP-244 SIGHASH:", Point::new(12, 232), label).draw(self);
        let _ = Text::new(summary.sighash_hex_prefix, Point::new(12, 246), value).draw(self);

        let _ = Text::new("OK: SIGN   LEFT: REJECT", Point::new(28, 296), header).draw(self);
        Ok(())
    }

    /// Screen 4: Animated UR QR Code Display using zero-framebuffer RGB565 DMA scanlines.
    pub async fn render_qr_matrix_dma(
        &mut self,
        matrix: &QrMatrix,
        frame_index: usize,
        frame_total: usize,
        title: &str,
    ) -> Result<(), SpiError> {
        let header_bg = Rectangle::new(Point::new(0, 0), Size::new(LCD_WIDTH as u32, 36))
            .into_styled(PrimitiveStyle::with_fill(Rgb565::BLACK));
        let _ = header_bg.draw(self);
        let header = MonoTextStyle::new(&FONT_6X10, Rgb565::YELLOW);
        let _ = Text::new(title, Point::new(10, 22), header).draw(self);

        // Stream 240x240 centered QR scanlines directly via SPI1+GPDMA (480 bytes per row).
        let qr_region_h: usize = 240;
        let qr_top_y: u16 = 40;
        if let Ok(layout) = matrix.compute_layout(LCD_WIDTH as usize, qr_region_h, 4) {
            self.set_window_blocking(0, qr_top_y, LCD_WIDTH - 1, qr_top_y + (qr_region_h as u16) - 1)?;
            self.dc.set_high();
            self.cs_n.set_low();
            let mut row_u16 = [RGB565_WHITE; LCD_WIDTH as usize];
            for y in 0..qr_region_h {
                matrix.render_rgb565_scanline(&layout, y, &mut row_u16, RGB565_BLACK, RGB565_WHITE);
                for (i, &px) in row_u16.iter().enumerate() {
                    let be = px.to_be_bytes();
                    self.strip_buf[i * 2] = be[0];
                    self.strip_buf[i * 2 + 1] = be[1];
                }
                if let Err(e) = self.spi.write(&self.strip_buf[..(LCD_WIDTH as usize) * 2]).await {
                    self.cs_n.set_high();
                    return Err(e);
                }
            }
            self.cs_n.set_high();
        }

        let footer_bg = Rectangle::new(Point::new(0, 284), Size::new(LCD_WIDTH as u32, 36))
            .into_styled(PrimitiveStyle::with_fill(Rgb565::BLACK));
        let _ = footer_bg.draw(self);

        let mut footer: String<40> = String::new();
        let _ = write!(footer, "UR FRAME {}/{}  OK:DONE", frame_index + 1, frame_total.max(1));
        let _ = Text::new(&footer, Point::new(20, 306), header).draw(self);
        Ok(())
    }

    /// Screen 5: High-Contrast Hardware Tamper Wiped Alert.
    pub async fn render_tamper_wiped(&mut self, tamper_status_reg: u32) -> Result<(), SpiError> {
        self.fill_screen_dma(Rgb565::RED).await?;
        let title = MonoTextStyle::new(&FONT_9X15_BOLD, Rgb565::WHITE);
        let body = MonoTextStyle::new(&FONT_6X10, Rgb565::WHITE);

        let _ = Text::new("!! TAMPER DETECTED !!", Point::new(24, 60), title).draw(self);
        let _ = Text::new("ENCLOSURE TAMP_IN1 TRIPPED", Point::new(30, 100), body).draw(self);
        let _ = Text::new("BKPSRAM & SECRET RAM WIPED", Point::new(30, 122), body).draw(self);
        let _ = Text::new("SE KEY SLOTS LOCKED", Point::new(50, 144), body).draw(self);

        let mut flags: String<40> = String::new();
        let _ = write!(flags, "TAMP_SR: 0x{:08X}", tamper_status_reg);
        let _ = Text::new(&flags, Point::new(48, 190), body).draw(self);
        let _ = Text::new("DEVICE HALTED FOR SAFETY", Point::new(36, 250), body).draw(self);
        Ok(())
    }
}

impl OriginDimensions for St7789Display<'_> {
    fn size(&self) -> Size {
        Size::new(u32::from(LCD_WIDTH), u32::from(LCD_HEIGHT))
    }
}

impl DrawTarget for St7789Display<'_> {
    type Color = Rgb565;
    type Error = SpiError;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(coord, color) in pixels {
            if coord.x < 0
                || coord.y < 0
                || coord.x >= i32::from(LCD_WIDTH)
                || coord.y >= i32::from(LCD_HEIGHT)
            {
                continue;
            }
            let x = coord.x as u16;
            let y = coord.y as u16;
            let raw = embedded_graphics::pixelcolor::raw::RawU16::from(color).into_inner();
            self.set_window_blocking(x, y, x, y)?;
            self.write_data_blocking(&raw.to_be_bytes())?;
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        let clipped = area.intersection(&self.bounding_box());
        if clipped.size.width == 0 || clipped.size.height == 0 {
            return Ok(());
        }
        let x0 = clipped.top_left.x as u16;
        let y0 = clipped.top_left.y as u16;
        let x1 = x0 + (clipped.size.width as u16) - 1;
        let y1 = y0 + (clipped.size.height as u16) - 1;

        self.set_window_blocking(x0, y0, x1, y1)?;
        let raw = embedded_graphics::pixelcolor::raw::RawU16::from(color).into_inner();
        let hi = (raw >> 8) as u8;
        let lo = (raw & 0xFF) as u8;
        let total_bytes = (clipped.size.width as usize) * (clipped.size.height as usize) * 2;
        let chunk_cap = self.strip_buf.len().min(total_bytes);
        for px in self.strip_buf[..chunk_cap].chunks_exact_mut(2) {
            px[0] = hi;
            px[1] = lo;
        }

        self.dc.set_high();
        self.cs_n.set_low();
        let mut remaining = total_bytes;
        while remaining > 0 {
            let n = remaining.min(chunk_cap);
            if let Err(e) = self.spi.blocking_write(&self.strip_buf[..n]) {
                self.cs_n.set_high();
                return Err(e);
            }
            remaining -= n;
        }
        self.cs_n.set_high();
        Ok(())
    }
}
