//! STM32U585VIT6 (LQFP100) Board Support Package (BSP).
//!
//! Pin assignments match `hardware/pinmux.json` and `hardware/PINMUX.md` 1:1 with
//! zero pin collisions, zero EXTI line collisions, and physically air-gapped USB
//! (`PA11`/`PA12` unused; no USB transceiver clock or driver enabled).

use embassy_stm32::dcmi::{self, Config as DcmiConfig, Dcmi, HSyncDataInvalidLevel, PixelClockPolarity, VSyncDataInvalidLevel};
use embassy_stm32::exti::{self, ExtiInput};
use embassy_stm32::gpio::{Level, Output, OutputType, Pull, Speed};
use embassy_stm32::i2c::{self, Config as I2cConfig, I2c};
use embassy_stm32::mode::{Async, Blocking};
use embassy_stm32::rcc::{
    mux::Rngsel, AHBPrescaler, APBPrescaler, Hse, HseMode, Mco, McoConfig, McoPrescaler,
    McoSource, Pll, PllDiv, PllMul, PllPreDiv, PllSource, Sysclk, VoltageScale,
};
use embassy_stm32::rng::{self, Rng};
use embassy_stm32::spi::{self, Config as SpiConfig, MODE_0, Spi};
use embassy_stm32::time::Hertz;
use embassy_stm32::timer::low_level::CountingMode;
use embassy_stm32::timer::simple_pwm::{PwmPin, SimplePwm};
use embassy_stm32::{bind_interrupts, dma, peripherals, Config};

bind_interrupts!(pub struct Irqs {
    DCMI_PSSI => dcmi::InterruptHandler<peripherals::DCMI>;
    RNG => rng::InterruptHandler<peripherals::RNG>;
    GPDMA1_CHANNEL0 => dma::InterruptHandler<peripherals::GPDMA1_CH0>;
    GPDMA1_CHANNEL1 => dma::InterruptHandler<peripherals::GPDMA1_CH1>;
    GPDMA1_CHANNEL2 => dma::InterruptHandler<peripherals::GPDMA1_CH2>;
    GPDMA1_CHANNEL3 => dma::InterruptHandler<peripherals::GPDMA1_CH3>;
    I2C3_EV => i2c::EventInterruptHandler<peripherals::I2C3>;
    I2C3_ER => i2c::ErrorInterruptHandler<peripherals::I2C3>;
    I2C4_EV => i2c::EventInterruptHandler<peripherals::I2C4>;
    I2C4_ER => i2c::ErrorInterruptHandler<peripherals::I2C4>;
    EXTI7 => exti::InterruptHandler<embassy_stm32::interrupt::typelevel::EXTI7>;
    EXTI8 => exti::InterruptHandler<embassy_stm32::interrupt::typelevel::EXTI8>;
    EXTI9 => exti::InterruptHandler<embassy_stm32::interrupt::typelevel::EXTI9>;
    EXTI10 => exti::InterruptHandler<embassy_stm32::interrupt::typelevel::EXTI10>;
    EXTI11 => exti::InterruptHandler<embassy_stm32::interrupt::typelevel::EXTI11>;
    EXTI12 => exti::InterruptHandler<embassy_stm32::interrupt::typelevel::EXTI12>;
});

/// Build the 160 MHz STM32U585VIT6 clock configuration from the 16 MHz HSE crystal (Y1).
/// HSI48 / USB clocks are explicitly disabled to enforce the air-gapped power-only USB-C policy.
pub fn clock_config() -> Config {
    let mut cfg = Config::default();
    cfg.rcc.voltage_range = VoltageScale::RANGE1;
    cfg.rcc.hse = Some(Hse {
        freq: Hertz(16_000_000),
        mode: HseMode::Oscillator,
    });
    cfg.rcc.hsi = true; // 16 MHz internal HSI clocks STM32U585 NIST SP800-90B hardware TRNG
    cfg.rcc.hsi48 = None; // USB physically air-gapped (PA11/PA12 NC)
    cfg.rcc.mux.rngsel = Rngsel::HSI;
    cfg.rcc.pll1 = Some(Pll {
        source: PllSource::HSE,
        prediv: PllPreDiv::DIV1, // 16 MHz
        mul: PllMul::MUL20,      // 320 MHz VCO
        divp: Some(PllDiv::DIV16),
        divq: Some(PllDiv::DIV16),
        divr: Some(PllDiv::DIV2), // 160 MHz SYSCLK
    });
    cfg.rcc.sys = Sysclk::PLL1_R;
    cfg.rcc.ahb_pre = AHBPrescaler::DIV1;
    cfg.rcc.apb1_pre = APBPrescaler::DIV1;
    cfg.rcc.apb2_pre = APBPrescaler::DIV1;
    cfg.rcc.apb3_pre = APBPrescaler::DIV1;
    cfg
}

/// All strongly-typed STM32U585VIT6 board peripherals wired 1:1 with `hardware/pinmux.json`.
pub struct Board {
    // Camera DCMI + SCCB (OV2640 / GC0308)
    pub camera_dcmi: Dcmi<'static, peripherals::DCMI>,
    pub camera_sccb: I2c<'static, Blocking, i2c::Master>,
    pub camera_xclk: Mco<'static, peripherals::MCO>,
    pub camera_rst_n: Output<'static>,
    pub camera_pwdn: Output<'static>,

    // ST7789 2.4" IPS SPI LCD (240x320)
    pub lcd_spi: Spi<'static, Async, spi::mode::Master>,
    pub lcd_cs_n: Output<'static>,
    pub lcd_dc: Output<'static>,
    pub lcd_rst_n: Output<'static>,
    pub lcd_bl_pwm: SimplePwm<'static, peripherals::TIM3>,

    // Primary SE: TROPIC01 (isolated SPI2; PE15 = SE_PWR_EN_N active-LOW enable via Q2 AO3401A)
    pub tropic_spi: Spi<'static, Async, spi::mode::Master>,
    pub tropic_cs_n: Output<'static>,
    pub tropic_gpo_int: ExtiInput<'static, Async>,
    pub se_pwr_en_n: Output<'static>,

    // Fallback SE: OPTIGA Trust M (isolated I2C3)
    pub optiga_i2c: I2c<'static, Blocking, i2c::Master>,
    pub optiga_rst_n: Output<'static>,

    // 5-Way Tactile Navigation Buttons (Active-Low PU, unique EXTI lines)
    pub btn_up: ExtiInput<'static, Async>,
    pub btn_down: ExtiInput<'static, Async>,
    pub btn_left: ExtiInput<'static, Async>,
    pub btn_right: ExtiInput<'static, Async>,
    pub btn_ok: ExtiInput<'static, Async>,

    // Status & Tamper LEDs
    pub led_status_g: Output<'static>,
    pub led_tamper_r: Output<'static>,

    // STM32U585 NIST SP800-90B Hardware TRNG
    pub trng: Rng<'static, peripherals::RNG>,
}

impl Board {
    /// Initialize all STM32U585VIT6 board peripherals per `hardware/pinmux.json`.
    pub fn init(p: embassy_stm32::Peripherals) -> Self {
        // 1. Camera XCLK (PA8 -> MCO AF0, 16 MHz HSE pass-through)
        let mut mco_cfg = McoConfig::default();
        mco_cfg.prescaler = McoPrescaler::DIV1;
        mco_cfg.speed = Speed::VeryHigh;
        let camera_xclk = Mco::new(p.MCO, p.PA8, McoSource::HSE, mco_cfg);

        // 2. Camera DCMI 8-bit parallel interface (PC6..PC9, PE4, PD3, PE5, PE6, PB7, PD8, PD9)
        let mut dcmi_cfg = DcmiConfig::default();
        dcmi_cfg.vsync_level = VSyncDataInvalidLevel::High;
        dcmi_cfg.hsync_level = HSyncDataInvalidLevel::Low;
        dcmi_cfg.pixclk_polarity = PixelClockPolarity::RisingEdge;
        let camera_dcmi = Dcmi::new_8bit(
            p.DCMI,
            p.GPDMA1_CH0,
            Irqs,
            p.PC6, // CAM_D0 (AF10)
            p.PC7, // CAM_D1 (AF10)
            p.PC8, // CAM_D2 (AF10)
            p.PC9, // CAM_D3 (AF4)
            p.PE4, // CAM_D4 (AF10)
            p.PD3, // CAM_D5 (AF4)
            p.PE5, // CAM_D6 (AF10)
            p.PE6, // CAM_D7 (AF10)
            p.PB7, // CAM_VSYNC (AF10)
            p.PD8, // CAM_HSYNC (AF10)
            p.PD9, // CAM_PIXCLK (AF10)
            dcmi_cfg,
        );

        // 3. Camera SCCB (I2C4: SCL=PD12 AF4, SDA=PD13 AF4) — electrically isolated from SE I2C3
        let mut sccb_cfg = I2cConfig::default();
        sccb_cfg.frequency = Hertz(100_000);
        let camera_sccb = I2c::new_blocking(p.I2C4, p.PD12, p.PD13, sccb_cfg);
        let camera_rst_n = Output::new(p.PD10, Level::High, Speed::Low);
        let camera_pwdn = Output::new(p.PD11, Level::Low, Speed::Low);

        // 4. Display ST7789 2.4" IPS (SPI1 TX-only DMA: SCK=PA5, MOSI=PA7, CS=PA4, DC=PC4, RST=PC5, BL=PB0 TIM3_CH3)
        let mut lcd_spi_cfg = SpiConfig::default();
        lcd_spi_cfg.mode = MODE_0;
        lcd_spi_cfg.frequency = Hertz(20_000_000);
        lcd_spi_cfg.gpio_speed = Speed::VeryHigh;
        let lcd_spi = Spi::new_txonly(p.SPI1, p.PA5, p.PA7, p.GPDMA1_CH1, Irqs, lcd_spi_cfg);
        let lcd_cs_n = Output::new(p.PA4, Level::High, Speed::High);
        let lcd_dc = Output::new(p.PC4, Level::High, Speed::High);
        let lcd_rst_n = Output::new(p.PC5, Level::High, Speed::Low);
        let bl_ch3 = PwmPin::new(p.PB0, OutputType::PushPull);
        let mut lcd_bl_pwm = SimplePwm::new(
            p.TIM3,
            None,
            None,
            Some(bl_ch3),
            None,
            Hertz(20_000),
            CountingMode::EdgeAlignedUp,
        );
        lcd_bl_pwm.ch3().set_duty_cycle_fraction(80, 100);
        lcd_bl_pwm.ch3().enable();

        // 5. Primary SE TROPIC01 (SPI2 DMA: SCK=PB13, MISO=PB14, MOSI=PB15, CS=PB12, GPO=PB10 EXTI10, SE_PWR_EN_N=PE15)
        //    Hardware polarity (#18): Q2 (AO3401A P-MOS) + R18 pull-down -> PE15=LOW powers TROPIC01 ON!
        let mut se_spi_cfg = SpiConfig::default();
        se_spi_cfg.mode = MODE_0;
        se_spi_cfg.frequency = Hertz(4_000_000);
        se_spi_cfg.gpio_speed = Speed::High;
        let tropic_spi = Spi::new(
            p.SPI2,
            p.PB13,
            p.PB15,
            p.PB14,
            p.GPDMA1_CH2,
            p.GPDMA1_CH3,
            Irqs,
            se_spi_cfg,
        );
        let tropic_cs_n = Output::new(p.PB12, Level::High, Speed::High);
        let tropic_gpo_int = ExtiInput::new(p.PB10, p.EXTI10, Pull::Up, Irqs);
        let se_pwr_en_n = Output::new(p.PE15, Level::Low, Speed::Low);

        // 6. Fallback SE OPTIGA Trust M (I2C3: SCL=PC0 AF4, SDA=PC1 AF4, RST=PC2)
        let mut optiga_i2c_cfg = I2cConfig::default();
        optiga_i2c_cfg.frequency = Hertz(400_000);
        let optiga_i2c = I2c::new_blocking(p.I2C3, p.PC0, p.PC1, optiga_i2c_cfg);
        let optiga_rst_n = Output::new(p.PC2, Level::High, Speed::Low);

        // 7. 5-Way Nav Buttons (Active-Low PU, PE7/PE8/PE9/PE11/PE12 — PE10 intentionally skipped!)
        let btn_up = ExtiInput::new(p.PE7, p.EXTI7, Pull::Up, Irqs);
        let btn_down = ExtiInput::new(p.PE8, p.EXTI8, Pull::Up, Irqs);
        let btn_left = ExtiInput::new(p.PE9, p.EXTI9, Pull::Up, Irqs);
        let btn_right = ExtiInput::new(p.PE11, p.EXTI11, Pull::Up, Irqs);
        let btn_ok = ExtiInput::new(p.PE12, p.EXTI12, Pull::Up, Irqs);

        // 8. UI LEDs (PE2 Green status, PE3 Red tamper) + STM32U585 Hardware TRNG
        let led_status_g = Output::new(p.PE2, Level::Low, Speed::Low);
        let led_tamper_r = Output::new(p.PE3, Level::Low, Speed::Low);
        let trng = Rng::new(p.RNG, Irqs);

        Self {
            camera_dcmi,
            camera_sccb,
            camera_xclk,
            camera_rst_n,
            camera_pwdn,
            lcd_spi,
            lcd_cs_n,
            lcd_dc,
            lcd_rst_n,
            lcd_bl_pwm,
            tropic_spi,
            tropic_cs_n,
            tropic_gpo_int,
            se_pwr_en_n,
            optiga_i2c,
            optiga_rst_n,
            btn_up,
            btn_down,
            btn_left,
            btn_right,
            btn_ok,
            led_status_g,
            led_tamper_r,
            trng,
        }
    }
}
