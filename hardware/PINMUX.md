# STM32U585VIT6 (LQFP100) Authoritative Pinmux & Bus Allocation

> **Datasheet Verification**: Every pin number, port mapping, alternate function (`AF0`–`AF15`), and power-pin constraint below has been programmatically cross-checked against STMicroelectronics **DS13086** (`STM32U585xx`), **AN5373** (*Getting started with STM32U5 MCU hardware development*), and the machine-readable `embassy-rs/stm32-data-generated` chip database (`STM32U585VI.json` & `STM32U585RI.json`).

---

## 1. Mandatory Package Upgrade: Why `STM32U585VIT6` (LQFP100) Replaces LQFP64 (`STM32U585RIT6`)

An exact audit of `STM32U585RI.json` (LQFP64) revealed **fatal, unresolvable peripheral collisions** when combining an 8-bit DCMI parallel camera with an SPI LCD, an SPI Secure Element (`TROPIC01`), an isolated fallback I2C Secure Element (`OPTIGA Trust M`), hardware `TAMP_IN1`, 5-way navigation buttons, and debug UART/SWD:

| Signal / Bus | LQFP64 (`STM32U585RIT6`) Constraint | Collision Impact |
| :--- | :--- | :--- |
| `DCMI_D5`, `VSYNC`, `D6`, `D7` | Exclusively pinned to `PB6`, `PB7`, `PB8`, `PB9` | **Completely wipes out `I2C1` and `I2C4`** |
| `DCMI_D4` | Exclusively pinned to `PC11` | Collides with `SPI3_MISO` and `USART3_RX` |
| `DCMI_PIXCLK` & `DCMI_HSYNC` | Exclusively pinned to `PA6` and `PA4` | Collides with `SPI1_MISO` (`PA6`) and `SPI1_NSS` (`PA4`) |
| `I2C2` vs `SPI2` | `PB11` absent on LQFP64; `I2C2` (`PB10/PB13/PB14`) overlaps `SPI2` (`PB10/PB13/PB14`) | **Cannot isolate Camera SCCB I2C from fallback SE I2C** |
| Total available I/O | Only 47 GPIOs after power/reset/SWD/OSC | Zero routing headroom for 43+ required functional signals |

**Locked Decision**: Upgrade primary MCU to **`STM32U585VIT6`** (**LQFP100**, `14×14 mm`, `0.5 mm` pitch, non-SMPS internal-LDO variant `STM32U585VITx`, LCSC **`C5270985`**, DigiKey **`497-STM32U585VIT6-ND`**, 2 MB Flash, 786 KB SRAM, TrustZone-M, **zero wireless radio**).

- **0 pin collisions** across all 100 pins (`50` functional + `18` power/reset + `2` physically air-gapped USB + `30` spare GPIOs = `100` pins).
- **0 EXTI interrupt line collisions** (`EXTI7, 8, 9, 10, 11, 12` uniquely mapped across buttons and `SE_GPO_INT`).
- **4 completely separate serial buses** so untrusted peripherals (camera/LCD) never share a bus with the Secure Element:
  - `DCMI` + `I2C4` -> Camera (`OV2640` / `GC0308`)
  - `SPI1` -> Display (`ST7789` 2.4" IPS LCD)
  - `SPI2` -> Primary Secure Element (`TROPIC01` QFN32)
  - `I2C3` -> Fallback Secure Element (`OPTIGA Trust M` `SLS32AIA010MH` USON-10)
  - `USART1` -> Internal diagnostic pogo pads only

---

## 2. Complete Functional Pinmux Table (`STM32U585VIT6` LQFP100)

### 2.1 Camera Subsystem — 8-Bit DVP (`DCMI` + `I2C4` SCCB + `RCC_MCO`)
*24-pin 0.5 mm FPC ZIF connector (`J2`, `AFC01-S24FCC-00`, LCSC `C262276`, bottom-contact, standard AI-Thinker / DVP OV2640/GC0308 pinout).*

| LQFP100 Pin | STM32 Port | Schematic Net | Peripheral & Signal | Alt Func | Direction | Electrical / Layout Notes |
| :---: | :---: | :--- | :--- | :---: | :---: | :--- |
| **63** | `PC6` | `CAM_D0` | `DCMI_D0` | `AF10` | Input | Camera `Y2` (OV2640) / `D0` (GC0308) |
| **64** | `PC7` | `CAM_D1` | `DCMI_D1` | `AF10` | Input | Camera `Y3` / `D1` |
| **65** | `PC8` | `CAM_D2` | `DCMI_D2` | `AF10` | Input | Camera `Y4` / `D2` |
| **66** | `PC9` | `CAM_D3` | `DCMI_D3` | **`AF4`** | Input | Camera `Y5` / `D3` *(DS13086: AF4 on PC9)* |
| **3** | `PE4` | `CAM_D4` | `DCMI_D4` | `AF10` | Input | Camera `Y6` / `D4` |
| **84** | `PD3` | `CAM_D5` | `DCMI_D5` | **`AF4`** | Input | Camera `Y7` / `D5` *(DS13086: AF4 on PD3)* |
| **4** | `PE5` | `CAM_D6` | `DCMI_D6` | `AF10` | Input | Camera `Y8` / `D6` |
| **5** | `PE6` | `CAM_D7` | `DCMI_D7` | `AF10` | Input | Camera `Y9` / `D7` |
| **55** | `PD8` | `CAM_HSYNC` | `DCMI_HSYNC` | `AF10` | Input | Camera `HREF` |
| **56** | `PD9` | `CAM_PIXCLK` | `DCMI_PIXCLK` | `AF10` | Input | Camera `PCLK` (`33 Ω` series damping resistor at FPC) |
| **93** | `PB7` | `CAM_VSYNC` | `DCMI_VSYNC` | `AF10` | Input | Camera `VSYNC` (sole `DCMI_VSYNC` pin on LQFP100) |
| **67** | `PA8` | `CAM_XCLK` | `RCC_MCO` | `AF0` | Output | `12–24 MHz` clock output (`33 Ω` series damping) |
| **59** | `PD12` | `CAM_SCCB_SCL` | `I2C4_SCL` | `AF4` | Open-Drain | `4.7 kΩ` pull-up to `2V8_CAM` (isolated from SE) |
| **60** | `PD13` | `CAM_SCCB_SDA` | `I2C4_SDA` | `AF4` | Open-Drain | `4.7 kΩ` pull-up to `2V8_CAM` (isolated from SE) |
| **57** | `PD10` | `CAM_RST_N` | `GPIO_OUT` | — | Output | Active-low camera reset (`10 kΩ` pull-up to `2V8_CAM`) |
| **58** | `PD11` | `CAM_PWDN` | `GPIO_OUT` | — | Output | Active-high power-down (`10 kΩ` pull-down to `GND`) |

### 2.2 Display Subsystem — 2.4" IPS SPI LCD (`ST7789`, `240×320`, `SPI1` + `TIM3`)
*Low-profile 1×8 2.54 mm straight pin header (`J3`, `PZ254-1-08-Z-8.5`, LCSC `C2894931`, exact `2.50 mm` insulator standoff height; total LCD stack `2.50 + 3.00 = 5.50 mm`).*

| LQFP100 Pin | STM32 Port | Schematic Net | Peripheral & Signal | Alt Func | Direction | Electrical / Layout Notes |
| :---: | :---: | :--- | :--- | :---: | :---: | :--- |
| **30** | `PA5` | `LCD_SCK` | `SPI1_SCK` | `AF5` | Output | Up to `40 MHz` SPI1 + GPDMA (`33 Ω` series damping) |
| **32** | `PA7` | `LCD_MOSI` | `SPI1_MOSI` | `AF5` | Output | Display SPI data (`PA6` Pin 31 reserved spare `SPI1_MISO`) |
| **29** | `PA4` | `LCD_CS_N` | `GPIO_OUT` | — | Output | Active-low chip select (`10 kΩ` pull-up to `3V3`) |
| **33** | `PC4` | `LCD_DC` | `GPIO_OUT` | — | Output | Data (`1`) / Command (`0`) |
| **34** | `PC5` | `LCD_RST_N` | `GPIO_OUT` | — | Output | Active-low reset (`10 kΩ` pull-up to `3V3`) |
| **35** | `PB0` | `LCD_BL_PWM` | `TIM3_CH3` | `AF2` | Output | Hardware PWM backlight dimming (`10 kΩ` pull-down) |

### 2.3 Primary Secure Element — `TROPIC01` QFN32 (`SPI2`, Route A Default)
*Dedicated shielded `SPI2` bus (Mode 0: `CPOL=0, CPHA=0`, MSB-first, `3.3 V`). TROPIC01 QFN32 pins: VCC=`1,11,24`, GND=`2,10,12,23`, GPO=`4`, SPI_SDI=`5`, SPI_SDO=`6`, SPI_SCK=`7`, SPI_CS=`8`, NC=`3,9,13-22,25-32`.*

| LQFP100 Pin | STM32 Port | Schematic Net | Peripheral & Signal | Alt Func | Direction | Electrical / Layout Notes |
| :---: | :---: | :--- | :--- | :---: | :---: | :--- |
| **52** | `PB13` | `SE_SPI_SCK` | `SPI2_SCK` | `AF5` | Output | TROPIC01 Pin 7 `SPI_SCK` |
| **53** | `PB14` | `SE_SPI_MISO` | `SPI2_MISO` | `AF5` | Input | TROPIC01 Pin 6 `SPI_SDO` |
| **54** | `PB15` | `SE_SPI_MOSI` | `SPI2_MOSI` | `AF5` | Output | TROPIC01 Pin 5 `SPI_SDI` |
| **51** | `PB12` | `SE_SPI_CS_N` | `GPIO_OUT` | — | Output | TROPIC01 Pin 8 `SPI_CS` (`10 kΩ` pull-up `R6` tied to **`SE_3V3`** — prevents back-powering during power-cycle reset) |
| **47** | `PB10` | `SE_GPO_INT` | `GPIO_IN (EXTI10)` | — | Input | TROPIC01 Pin 4 `GPO` (unique `EXTI10` line) |
| **46** | `PE15` | `SE_PWR_EN_N` | `GPIO_OUT` | — | Output | **Active-LOW** power enable for `Q2` (`AO3401A` P-MOS, `R18` `10 kΩ` pull-down to `GND`): **`LOW` = `SE_3V3` ON (normal run)**, **`HIGH` = `SE_3V3` OFF (hard reset)**. Firmware must drive `SPI2` SCK/MOSI/CS LOW while `PE15` is HIGH to prevent ESD diode back-powering. |

### 2.4 Fallback Secure Element — `Infineon OPTIGA Trust M` (`SLS32AIA010MH` USON-10, `I2C3`, Route B)
*Populated on Route B BOM (DNP on Route A). USON-10 pins: GND=`1`, SDA=`3`, SCL=`8`, RST=`9`, VDD=`10`, NC=`2,4,5,6,7`.*

| LQFP100 Pin | STM32 Port | Schematic Net | Peripheral & Signal | Alt Func | Direction | Electrical / Layout Notes |
| :---: | :---: | :--- | :--- | :---: | :---: | :--- |
| **15** | `PC0` | `SE_I2C_SCL` | `I2C3_SCL` | `AF4` | Open-Drain | OPTIGA Pin 8 `SCL` (`4.7 kΩ` pull-up to `3V3`, 1 MHz Fast-Mode+) |
| **16** | `PC1` | `SE_I2C_SDA` | `I2C3_SDA` | `AF4` | Open-Drain | OPTIGA Pin 3 `SDA` (`4.7 kΩ` pull-up to `3V3`) |
| **17** | `PC2` | `SE_OPTIGA_RST_N` | `GPIO_OUT` | — | Output | OPTIGA Pin 9 `RST` active-low (`10 kΩ` pull-up to `3V3`) |

### 2.5 5-Way Tactile Navigation Buttons (`EXTI7, 8, 9, 11, 12`)
*All switches active-low to `GND` with `100 nF` hardware debounce capacitor + MCU internal pull-up. `PE10` intentionally skipped so `EXTI10` belongs exclusively to `PB10` (`SE_GPO_INT`).*

| LQFP100 Pin | STM32 Port | Schematic Net | EXTI Line | Switch Ref | Function |
| :---: | :---: | :--- | :---: | :---: | :--- |
| **38** | `PE7` | `BTN_UP` | `EXTI7` | `SW1` | Navigate Up / Increment PIN digit |
| **39** | `PE8` | `BTN_DOWN` | `EXTI8` | `SW2` | Navigate Down / Decrement PIN digit |
| **40** | `PE9` | `BTN_LEFT` | `EXTI9` | `SW3` | Navigate Left / Back / Cancel |
| **42** | `PE11` | `BTN_RIGHT` | `EXTI11` | `SW4` | Navigate Right / Next field |
| **43** | `PE12` | `BTN_OK` | `EXTI12` | `SW5` | Confirm / OK (hold ≥ 1.5 s = Cancel/Abort) |

### 2.6 Physical Enclosure Anti-Tamper (`TAMP` Hardware Backup-SRAM Auto-Erase)

| LQFP100 Pin | STM32 Port | Schematic Net | Peripheral & Signal | Notes |
| :---: | :---: | :--- | :--- | :--- |
| **7** | `PC13` | `TAMP_IN1` | `TAMP_IN1` | Wired to internal **`SPST-NO`** long-travel SMD detector switch `SW6` (`C&K HDT0001`, `1.05 mm` travel, held **closed** when enclosure is shut). Opening the enclosure allows `SW6` to **open**, breaking the circuit and triggering immediate hardware zeroization of STM32U5 Backup SRAM & cryptographic registers. |
| **23** | `PA0` | `TAMP_OUT1` | `TAMP_OUT1` | **Default Active Tamper Mode (`R19` 0Ω POP, `R24` DNP)**: drives STM32U5 PRNG active tamper stream through closed `SW6` into `TAMP_IN1` (stops static jumper-wire bypass). **Optional Passive Mode (`R19` DNP, `R24` 0Ω POP to `GND`)**: enable STM32U5 internal `TAMP_IN1` pull-up/precharge (`TAMPPUDIS=0`) so closed `SW6` pulls `PC13` LOW and lid-open triggers rising-edge tamper! |
| **6** | `VBAT` | `VBAT_RET` | Backup Domain Power | Supplied by `3V3` through dual Schottky `D3` (`BAT54C`, LCSC `C2135`). Optional DNP retention footprint (`C_VBAT_OPT` 0.22 F supercap / CR1220 holder) documented for powered-off tamper persistence; default build is strictly **battery-free** for multi-year cold storage. |

### 2.7 Internal Manufacturing Debug Pogo Pads, Clocks & LEDs
*No external debug openings in enclosure; SWD/UART pogo pads live on Bottom layer inside the tamper-sealed housing.*

| LQFP100 Pin | STM32 Port | Schematic Net | Peripheral & Signal | Alt Func | Notes |
| :---: | :---: | :--- | :--- | :---: | :--- |
| **72** | `PA13` | `SWDIO` | `SYS_JTMS-SWDIO` | `AF0` | Internal pogo pad `TP_SWDIO` |
| **76** | `PA14` | `SWCLK` | `SYS_JTCK-SWCLK` | `AF0` | Internal pogo pad `TP_SWCLK` |
| **89** | `PB3` | `SWO` | `SYS_JTDO-SWO` | `AF0` | Internal pogo pad `TP_SWO` |
| **14** | `NRST` | `NRST` | System Reset | — | `10 kΩ` pull-up, `100 nF` to `GND`, pogo pad `TP_NRST` |
| **68** | `PA9` | `DBG_UART_TX` | `USART1_TX` | `AF7` | Internal pogo pad `TP_UART_TX` (disabled in production RDP) |
| **69** | `PA10` | `DBG_UART_RX` | `USART1_RX` | `AF7` | Internal pogo pad `TP_UART_RX` |
| **94** | `PH3` | `BOOT0` | `PH3-BOOT0` | — | `10 kΩ` pull-down to `GND`; internal recovery pad `TP_BOOT0` |
| **8, 9** | `PC14, PC15` | `OSC32_IN/OUT` | `RCC_LSE` | — | `32.768 kHz` crystal `Y2` (`C32346`, `22 pF` load caps) for RTC/TAMP |
| **12, 13** | `PH0, PH1` | `OSC_IN/OUT` | `RCC_HSE` | — | `16 MHz` crystal `Y1` (`C13738`, `12 pF` load caps) for 160 MHz PLL1 |
| **1** | `PE2` | `LED_STATUS_G` | `GPIO_OUT` | — | Green status LED (`LED1`, `470 Ω` current limit) |
| **2** | `PE3` | `LED_TAMPER_R` | `GPIO_OUT` | — | Red warning/tamper LED (`LED2`, `470 Ω` current limit) |

### 2.8 Physically Air-Gapped USB Pins & Power Pins

- **Air-Gapped USB Data**: MCU `PA11` (Pin 70, `USB_DM`) and `PA12` (Pin 71, `USB_DP`) are **explicitly No-Connect (NC)**, and USB-C receptacle `J1` (`DP1/DN1/DP2/DN2/SBU1/SBU2`) are **physically unconnected with zero copper traces**. Only `VBUS`, `GND`, `CC1` (`5.1 kΩ` to `GND`), and `CC2` (`5.1 kΩ` to `GND`) are wired.
- **Power Pins (`18` pins total)**:
  - `VDD` (Pins `11, 28, 50, 75, 100`) -> `3V3`, each with dedicated `100 nF` `0603` decoupling (`C14663`) + `4.7 µF` bulk.
  - `VSS` (Pins `10, 27, 49, 74, 99`) -> `GND` (short direct vias to Layer 2 solid ground plane).
  - `VCAP` (Pin `48`) -> `4.7 µF` `0603` low-ESR MLCC (`C19666`) directly to Pin 49 `VSS` (per DS13086/AN5373).
  - `VDDA` (Pin `22`) & `VREF+` (Pin `21`) -> `3V3A` via `120 Ω` ferrite bead `FB1` (`BLM18PG121SN1D`, `C14709`) + `100 nF` + `1 µF`; `VSSA` (Pin `19`) & `VREF-` (Pin `20`) -> `GND`.
  - `VDDUSB` (Pin `73`) -> `3V3` + `100 nF` per AN5373 (never left floating; USB peripheral remains permanently clock-gated off in firmware).
  - `VBAT` (Pin `6`) -> `VBAT_RET` (`3V3` via `BAT54C` Schottky `D3`, optional DNP supercap pad).

---

## 3. Power-Only USB-C Input Protection & Multi-Rail LDO Tree

```
USB-C J1 (Power-Only: CC1/CC2 = 5.1k to GND; D+/D-/SBU = PHYSICALLY UNCONNECTED)
  │
  ▼ VBUS_RAW (5V nominal)
[F1] PPTC Resettable Fuse 500mA (1206L050/15YR, LCSC C151162)
  │
  ▼ VBUS_FUSED
[D1] TVS Diode SMBJ5.0A (LCSC C266662, Cathode→VBUS_FUSED, Anode→GND)
  │
  ▼
[Q1] P-MOS Reverse-Polarity Protection AO3401A (LCSC C15127)
     Drain (Pin 3) = VBUS_FUSED | Source (Pin 2) = 5V_PROT
     Gate  (Pin 1) = VBUS_GATE → R3 (100kΩ) to GND + D2 Zener 6.8V (BZT52C6V8, C2120, K→5V_PROT, A→Gate)
  │
  ▼ 5V_PROT  (TP_5V test point)
  ├──► [U2] AP2112K-3.3TRG1 (600mA, C51118) ──► 3V3 (TP_3V3) ──► MCU, TROPIC01/OPTIGA, ST7789 LCD, LEDs
  │                                               └──► [U4] ME6211C15M5G-N (500mA, C53100) ──► 1V5_CAM (Camera DVDD)
  └──► [U3] ME6211C28M5G-N  (500mA, C53099) ──► 2V8_CAM (TP_2V8) ──► Camera AVDD & DOVDD (low-noise analog rail)
```

- **Default Build**: Battery-free USB-C power-only for multi-year cold-storage reliability (zero Li-Po swelling/degradation). Optional `D_BAT_DNP` (`SS34` `C8678`) ORing footprint is left **DNP** in both Route A and Route B BOMs.
