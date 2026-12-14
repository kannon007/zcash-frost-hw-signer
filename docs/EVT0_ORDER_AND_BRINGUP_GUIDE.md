# JLCPCB EVT-0 打样下单清单 & 首板无烟调试指南 (Order & Bench Bring-Up SOP)

**适用版本 (Hardware Revision):** REV 1.1（EasyEDA Pro Web V4 `4.1.128` 实测 `pcb drc: passed: true / 0 violations`、`pcb check: ERROR=0`、`71/71` 多引脚网络全布通）  
**生产制造文件目录 (Verified Fab Package):** [`hardware/easyeda/fab/`](../hardware/easyeda/fab/)（完整 SHA-256 校验索引见 [`EXPORT_MANIFEST.md`](../hardware/easyeda/fab/EXPORT_MANIFEST.md)）  
**权威引脚与原理图参考:** [`hardware/PINMUX.md`](../hardware/PINMUX.md) · [`schematic_complete.pdf`](../hardware/easyeda/fab/schematic_complete.pdf) · [`HARDWARE_DFM_AND_ASSEMBLY.md`](./HARDWARE_DFM_AND_ASSEMBLY.md)

> [!TIP]
> **EVT-0 最快验证策略 (Recommended Fast-Track):** 建议首批打样 **5 片 4 层 PCB**，优先贴片 **2–3 片 Route B (`OPTIGA Trust M` `C539250`)** 零等待现货方案，最快 1 周内跑通 `STM32U585` + 电源保护 + 屏幕 + 摄像头 QR + 加密 SE + 2-of-3 FROST 实机联调；同时预留 **2–3 片裸板/客供贴片** 给旗舰 **Route A (`TROPIC01`)** 工程样品或 `$19` `MIKROE-6559` Click 飞线联调。

---

## 1. 嘉立创 (JLCPCB) 4 层 PCB 下单参数清单

直接上传 [`hardware/easyeda/fab/gerber_zcash_frost_signer.zip`](../hardware/easyeda/fab/gerber_zcash_frost_signer.zip)（`409,232 B`，含 18 个完整 RS-274X + Excellon 钻孔文件），按以下参数逐项核对：

| 嘉立创下单选项 (JLCPCB Parameter) | 锁定参数 (Exact Setting) | 说明与工程约束 (Engineering Note) |
| :--- | :--- | :--- |
| **板子层数 (Layers)** | **`4` 层 (4-Layer)** | `Top (GTL)` / `Inner1 GND (G1)` / `Inner2 3V3 (G2)` / `Bottom (GBL)`（正片实心铺铜，兼容 `easyeda-api-sdk#44`） |
| **板子尺寸 (Dimensions)** | **`56.00 × 108.00 mm`** | 四角圆角 `R = 2.50 mm`；外形公差已按极端正公差 `+0.10 mm`/边完成外壳校核 |
| **层压结构 (Layer Stackup)** | **`JLC04161H-7628`** | 外层 `1 oz` / 内层 `0.5 oz` 标准免费 4 层结构 |
| **板厚 (PCB Thickness)** | **`1.6 mm`** | 标称 `1.60 mm`；3D 外壳已按极端正公差 **`1.72 mm`** 留足 `+0.06 mm` 轴向间隙 |
| **表面处理 (Surface Finish)** | **沉金 (`ENIG-RoHS`)** *(推荐)* / 无铅喷锡 (`LeadFree HASL`) | **Route A (`0.4 mm` QFN-32 `TROPIC01`) 与量产顶针焊盘 (`TP_*`) 必选沉金 ENIG**；仅做 Route B 快速低成本 EVT-0 验证时可选无铅喷锡 |
| **最小过孔 (Min Via Hole / Pad)** | **`0.25 mm / 0.45 mm`** | 全板共 `445` 个标准通孔过孔，无盲埋孔、无微孔，不触发高难度加价 |
| **最小线宽 / 线距 (Trace / Space)** | **`0.127 mm / 0.127 mm`** (`5 mil / 5 mil`) | 远宽松于嘉立创 4 层 `3.5 mil` 工艺极限 |
| **打样数量 (Quantity)** | **`5` 片**（EVT-0 建议 SMT `2–5` 片） | 至少需要 **2 片实体板** 才能完成完整的双机 2-of-3 Air-Gapped FROST 签名演示 |
| **客编位置 (Mark on PCB)** | **指定位置 / 去客编** | 避免客编丝印压盖正面 UI 丝印或背面 `TP_*` 测试点 |
| **阻焊颜色 (Solder Mask)** | 哑黑 (Matte Black) 或 绿色 (Green) | 哑黑配合 MJF PA12 黑色外壳观感最佳；首板调试也可选绿色方便肉眼查线 |

---

## 2. SMT 贴片文件上传与双路线 DNP (不贴) 精确拆分表

### 2.1 上传文件与正反面工艺说明
在嘉立创 SMT 页面上传 [`hardware/easyeda/fab/`](../hardware/easyeda/fab/) 中的官方导出文件：
- **BOM 文件:** [`BOM_easyeda_official.csv`](../hardware/easyeda/fab/BOM_easyeda_official.csv)（UTF-16LE TSV，`34` 行 / `83` 个器件，`34/34` 全带立创编号 `C` 码；包含 Route A 与 Route B 两套 SE 器件，**下单时务必按下方表格取消勾选未启用路线的 DNP 位号！**）
- **坐标文件 (CPL):** [`CPL_easyeda_official.csv`](../hardware/easyeda/fab/CPL_easyeda_official.csv)（UTF-16LE TSV，`99/99` 完整封装：`12` 个 Top 正面 + `87` 个 Bottom 背面）
- *(对照参考：预拆分单路线成本 BOM 见 [`BOM_routeA_tropic01.csv`](../hardware/bom/BOM_routeA_tropic01.csv) 与 [`BOM_routeB_optiga.csv`](../hardware/bom/BOM_routeB_optiga.csv)，完整器件 UUID 映射见 [`BOM_easyeda_pro.csv`](../hardware/easyeda/BOM_easyeda_pro.csv)。)*

> [!IMPORTANT]
> **单面 SMT vs 双面 SMT 省钱提示:**
> - **背面 (`Bottom`, `87` 封装)** 包含全部高密度芯片与细间距器件：`U1` (`STM32U585VIT6` LQFP100)、`U5`/`U6` 安全芯片、`J2` (`0.5 mm` 24-pin 摄像头 FPC 座)、`U2–U4` LDO、`Q1/Q2`、`F1/D1/D2/D3`、`Y1/Y2` 及所有阻容与 `14` 个 `TP_*` 裸盘——**必须交由嘉立创 SMT 贴片**。
> - **正面 (`Top`, `12` 封装)** 仅包含：`J1` (USB-C)、`SW1–SW5` (5 颗大封装按键)、`SW6` (`HDT0001` 防拆开关)、`LED1/LED2`、`R16/R17` (`0805`) 以及直插排针 `J3` (`PZ254-1-08-Z-8.5` THT)。预算充足可选**双面 SMT**（`J3` 为插件，通常留空手动焊接即可）；追求最低 EVT-0 费用可选**仅贴背面 (Bottom Only)**，正面 12 颗器件纯手焊非常轻松。
> - **摄像头核电 LDO `U4` 选型提醒:** 默认 `U4 = ME6211C15M5G-N` (`C53100`, **`1.5 V`**) 适配 **`OV2640`**；若外接 **`GC0308`**（需 `1.8 V` DVDD），请将 `U4` 替换为 `ME6211C18M5G-N` (`C82941`, **`1.8 V`**)。

### 2.2 全板 `99` 个封装精确总账核对 (`POP + DNP = 99`)

| 统计维度 | Route B — 推荐快车道 (`OPTIGA Trust M`) | Route A — 旗舰主线 (`TROPIC01`) |
| :--- | :--- | :--- |
| **共享必贴器件 (Shared POP)** | `72` 颗（含直插 `J3`） | `72` 颗（含直插 `J3`） |
| **本路线专属贴片 (Route-Only POP)** | **`5` 颗:** `U6`, `R7`, `R12`, `R13`, `C18` | **`6` 颗:** `U5`, `Q2`, `R6`, `R18`, `C17`, `C22` |
| **本路线实际焊接总数 (Total POP)** | **`77` 颗** | **`78` 颗** |
| **需在官方 BOM 中取消勾选的另一路线器件 (Route DNP)** | **`6` 颗:** `U5`, `Q2`, `R6`, `R18`, `C17`, `C22` | **`5` 颗:** `U6`, `R7`, `R12`, `R13`, `C18` |
| **永久不贴 / 裸焊盘项 (Always DNP / PCB-Only)** | **`16` 项:** `D_BAT_DNP`, `R24`, `14 × TP_*` *(官方 BOM 已自动剔除，仅见于 CPL)* | **`16` 项:** `D_BAT_DNP`, `R24`, `14 × TP_*` *(官方 BOM 已自动剔除，仅见于 CPL)* |
| **总封装校验 (`POP + Route DNP + Always DNP`)** | `77 + 6 + 16 = 99` (**100% 一致**) | `78 + 5 + 16 = 99` (**100% 一致**) |
| **100 片量产单价参考 (BOM / 整机含壳屏摄)** | **`$13.423`** / **`$27.473 USD`** | **`$16.530`** / **`$30.580 USD`** |

---

### 2.3 Route B (`OPTIGA Trust M` — 推荐 EVT-0 快车道) 精确 DNP 操作表

使用 [`BOM_easyeda_official.csv`](../hardware/easyeda/fab/BOM_easyeda_official.csv) 下单 **Route B** 时，请确认以下 **6 个 Route A 专属位号全部设为 DNP（不贴）**，并核对合并行的数量变化：

| 状态 | 位号 (Designator) | 型号 / 参数 (MPN / Value) | 立创编号 (LCSC #) | 在 `BOM_easyeda_official.csv` 中的操作说明 |
| :---: | :--- | :--- | :---: | :--- |
| **POP** | `U6` | `SLS32AIA010MH` (`OPTIGA Trust M`, USON-10) | `C539250` | **必贴**（若立创缺货，可用 DigiKey `448-SLS32AIA010MHXTMA1CT-ND` 客供或手焊） |
| **POP** | `R7`, `R12`, `R13`, `C18` | `R7` (`10 kΩ`), `R12/R13` (`4.7 kΩ`), `C18` (`100 nF`) | `C17414` / `C17673` / `C14663` | **保留必贴**（`OPTIGA` 复位上拉、`I2C3` 上拉与去耦电容） |
| **DNP** | **`U5`** | `TROPIC01` (QFN-32) | `C9900253832` | **整行取消勾选 / DNP**（`C9900253832` 仅封装库，非现货） |
| **DNP** | **`Q2`** | `AO3401A` (SOT-23) | `C15127` | 所在行原为 `Q1,Q2` (`Qty=2`) $\rightarrow$ **仅保留 `Q1`，取消 `Q2` (`Qty=1`)** |
| **DNP** | **`R6`, `R18`** | `10 kΩ` `0805` (`0805W8F1002T5E`) | `C17414` | 所在行原为 `10` 颗 (`R4..R11,R18,R23`) $\rightarrow$ **取消 `R6, R18` (`Qty=8`)** |
| **DNP** | **`C17`** | `100 nF` `0603` (`CC0603KRX7R9BB104`) | `C14663` | 所在行原为 `20` 颗 (`C6..C19,C29..C34`) $\rightarrow$ **取消 `C17` (`Qty=19`，保留 `C18`)** |
| **DNP** | **`C22`** | `4.7 µF` `0603` (`CL10A475KO8NNNC`) | `C19666` | 所在行原为 `C20,C21,C22` (`Qty=3`) $\rightarrow$ **取消 `C22`，保留 `C20,C21` (`Qty=2`)** |
| **始终 DNP** | `D_BAT_DNP`, `R24`, `14 × TP_*` | `SS34` (`C8678`), `0 Ω` (`C17477`), `14` 裸焊盘 | — | 官方 BOM 已排除；确认 CPL 中不要额外配料（`TP_1V5`, `TP_2V8`, `TP_3V3`, `TP_5V`, `TP_BOOT0`, `TP_GND`, `TP_NRST`, `TP_SWCLK`, `TP_SWDIO`, `TP_SWD_3V3`, `TP_SWD_GND`, `TP_SWO`, `TP_UART_RX`, `TP_UART_TX`） |

---

### 2.4 Route A (`TROPIC01` — 旗舰开源 SE 路线) 采购方案与精确 DNP 操作表

> [!NOTE]
> **TROPIC01 供货实情:** `C9900253832` 为立创 EDA 专业版系统封装目录号，**并非 LCSC 现货库存**。EVT-0 阶段有两条零卡点落地路径：
> 1. **直接客供 / 样品手焊 (`DIRECT-TROPIC01`, `$5.500` @ 100u):** 向 Tropic Square 官方或授权代理申领/采购 `TROPIC01-QFN32` 裸片，走**嘉立创客供料 (JLCPCB Consigned Parts)** 贴片；或先让嘉立创贴完其余 `77` 颗器件，收到板子后在**底部加热台 (`底部加热台`)** 上完成 `U5` QFN-32 焊接。
> 2. **零等待 `$19` `MIKROE-6559` Click 开发板飞线方案:** 直接采购现成的 **`MIKROE-6559` (TROPIC01 Click，约 `$19`)**，EVT-0 板上留空 `U5` 焊盘，用 `< 5 cm` 短绞线从 `U5` 焊盘/`R6`/`C22` 处引出 `SPI2` (`PB13 SCK`, `PB14 MISO`, `PB15 MOSI`, `PB12 CS_N`, `PB10 GPO`) + 受控电源 `SE_3V3` (经 `Q2` 输出) + `GND` 至 `MIKROE-6559`，当天即可实测真片 `Noise_XX` 加密通道与抗回滚计数器！

使用 [`BOM_easyeda_official.csv`](../hardware/easyeda/fab/BOM_easyeda_official.csv) 下单 **Route A** 时，请确认以下 **5 个 Route B 专属位号全部设为 DNP（不贴）**：

| 状态 | 位号 (Designator) | 型号 / 参数 (MPN / Value) | 立创编号 (LCSC #) | 在 `BOM_easyeda_official.csv` 中的操作说明 |
| :---: | :--- | :--- | :---: | :--- |
| **POP / 客供** | **`U5`** | `TROPIC01` (QFN-32 `4×4 mm` `0.4 mm` 间距) | `C9900253832` / `DIRECT-TROPIC01` | 客供贴片或留空后用底部加热台焊 / 接 `MIKROE-6559` |
| **POP** | `Q2`, `R6`, `R18`, `C17`, `C22` | `AO3401A`, `10 kΩ ×2`, `100 nF`, `4.7 µF` | `C15127` / `C17414` / `C14663` / `C19666` | **全部保留必贴**（`Q2` 电源隔离开关与 `SE_3V3` 域去耦/上拉） |
| **DNP** | **`U6`** | `SLS32AIA010MH` (`OPTIGA Trust M`) | `C539250` | **整行取消勾选 / DNP** |
| **DNP** | **`R7`** | `10 kΩ` `0805` (`0805W8F1002T5E`) | `C17414` | 所在行原为 `10` 颗 (`R4..R11,R18,R23`) $\rightarrow$ **取消 `R7` (`Qty=9`，保留 `R6, R18`)** |
| **DNP** | **`R12`, `R13`** | `4.7 kΩ` `0805` (`0805W8F4701T5E`) | `C17673` | 所在行原为 `R12,R13,R14,R15` (`Qty=4`) $\rightarrow$ **取消 `R12, R13`，保留 `R14, R15` 摄像头 `I2C4` (`Qty=2`)** |
| **DNP** | **`C18`** | `100 nF` `0603` (`CC0603KRX7R9BB104`) | `C14663` | 所在行原为 `20` 颗 (`C6..C19,C29..C34`) $\rightarrow$ **取消 `C18` (`Qty=19`，保留 `C17`)** |
| **始终 DNP** | `D_BAT_DNP`, `R24`, `14 × TP_*` | `SS34` (`C8678`), `0 Ω` (`C17477`), `14` 裸焊盘 | — | 同 Route B，始终不贴 |

---

## 3. 板外采购件、外壳 3D 打印与调试工具清单

| 类别 | 器件 / 工具名称 | 规格型号 / 采购来源 | 关键注意事项 (Must-Check) |
| :--- | :--- | :--- | :--- |
| **显示屏 (`DISP1`)** | 2.4 寸 ST7789 IPS SPI 彩屏 (`240×320`) | `GMT024-08-SPI-ST7789`（8-pin `2.54 mm` 排针，`42.7 × 60.3 × 3.0 mm`，约 `$3.40`） | 上电前务必核对模块引脚顺序与 `J3` 一致：`GND / VCC(3V3) / SCL(PA5) / SDA(PA7) / RES(PC5) / DC(PC4) / CS(PA4) / BLK(PB0)`；`J3` 务必用 `2.50 mm` 矮塑胶排针 `PZ254-1-08-Z-8.5` (`C2894931`) 防止顶壳！ |
| **摄像头 (`CAM1`)** | 24-pin `0.5 mm` DVP 摄像头模组 | **`OV2640`** (默认配 `1.5 V` `U4` `C53100`) 或 **`GC0308`** (需把 `U4` 换 `1.8 V` `C82941`)，`65°` FOV，近焦 `10–25 cm`（约 `$1.95`） | 标准 AI-Thinker / DVP 24-pin 下接软排线引脚序；严禁插反金手指方向 |
| **防拆微动 (`SW6`)** | C&K / Littelfuse 长行程检测开关 | `HDT0001`（立创 `C221648` / DigiKey `CKN10412CT-ND`，`SPST-NO`，`3.35 mm` 自由高 / `3.05 mm` 触发 / `2.30 mm` 死点，约 `$0.22`） | 若立创 SMT 缺货可先设为 DNP 后手焊；注意定位柱方向及引脚 `1-2`、`3-4` 内部配对 |
| **3D 外壳 (`MECH1`)** | 两片式手握外壳 + 5 键帽 | 直接打印 [`hardware/enclosure/`](../hardware/enclosure/) 中的 [`enclosure_top.stl`](../hardware/enclosure/enclosure_top.stl)、[`enclosure_bottom.stl`](../hardware/enclosure/enclosure_bottom.stl)、[`enclosure_buttons.stl`](../hardware/enclosure/enclosure_buttons.stl) | **推荐嘉立创三维猴 MJF PA12 尼龙** (`±0.15 mm` 已精确校核)；也可用 **Bambu Lab AMS / FDM**（`PLA+`/`PETG`/`ASA`，`0.12–0.16 mm` 层高，外表面朝下平放打印，装壳前卡尺实测顶盖防拆凸台 `Z = 10.45 mm`） |
| **紧固件与泡棉** | M2.5 螺丝 + 热熔螺母 + 屏幕垫圈 | `4× M2.5 × 10 mm` 梅花/内六角螺丝 + `4× M2.5` 黄铜热熔螺母 + `0.80 mm` PORON 泡棉垫 | 热熔螺母埋入底壳 `H1..H4` 柱内时保持垂直齐平，勿溢料阻挡 PCB 坐落台阶 (`Z = 6.20 mm`) |
| **烧录与串口** | `ST-Link V2` (或 `V3` / `CMSIS-DAP`) + `USB-TTL (3.3V)` | 配 `1.27/2.54 mm` 探针夹或细飞线接背面 `TP_SWDIO / TP_SWCLK / TP_NRST / TP_SWD_3V3 / TP_SWD_GND` | 可同步接 `TP_UART_TX (PA9)` / `TP_UART_RX (PA10)` 观察调试日志 |
| **仪器与返修台** | 限流直流电源 (`5V/150mA`)、万用表、体视显微镜、`底部加热台` | Miniware `MHP30/MHP50` 或红外底部预热台 + `T12-K` 刀头烙铁 | **绝对禁止用热风枪吹 `J2` 24-pin FPC 座！** |

---

## 4. 八步无烟首板调试与验收清单 (8-Step Smoke-Free Bring-Up SOP)

> [!CAUTION]
> **首板调试两条铁律:**
> 1. **未通过第 1–2 步电源测量前，严禁插接 2.4" LCD 屏幕与 24-pin 摄像头排线！**
> 2. **任何 `J2` (`AFC01-S24FCC-00`, `C262276`) 24-pin `0.5 mm` FPC 座的补焊/返修，必须使用「底部加热台 (`150–165 °C` 预热) + 细刀头烙铁」，严禁顶部热风枪直吹！** 热风枪会瞬间烤化翻盖锁扣与 `0.5 mm` 弹片导致永久接触不良或短路。

### Step 1 — 断电目检、万用表对地阻值与 USB 物理气隙验收
1. **20× 显微镜目检:** 确认所有 IC 1 脚圆点方向正确（`U1`, `U5`/`U6`, `U2–U4`, `J2`）、二极管阴极线方向正确（`D1` `SMBJ5.0A`、`D2` `BZT52C6V8`、`LED1` 1 脚为阴极 `K` / `LED2` 2 脚为阴极 `K`），`U1` (LQFP100) 与 `J2` (24-pin FPC) 无连锡桥接。
2. **各电源轨对 `TP_GND` 阻值测试（断电状态，电容充电稳定后应 `> 10 kΩ`；若 `< 50 Ω` 立即停机排查短路！）:**
   - `VBUS_RAW` (`J1` VBUS 引脚) vs `TP_GND`
   - `TP_5V` (`5V_PROT`) vs `TP_GND`
   - `TP_3V3` (`3V3`) vs `TP_GND`
   - `TP_2V8` (`2V8_CAM`) vs `TP_GND`
   - `TP_1V5` (`1V5_CAM`) vs `TP_GND`
   - *(仅 Route A)* `SE_3V3` (`C22` 焊盘) vs `TP_GND`
3. **USB-C 物理气隙验收 (Air-Gap Iron Law):**
   - 测量 `J1` `CC1` / `CC2` 对 `TP_GND` 阻值：各为 **`5.1 kΩ ± 1%`** (`R1`/`R2`)。
   - 测量 `J1` `D+` / `D-` (`A6/A7/B6/B7`) 对 MCU `PA11` (Pin 70) / `PA12` (Pin 71) 及 `GND`/`3V3`：必须全部为 **无穷大开路 (`OL`)**！

### Step 2 — 限流 `5.0 V / 150 mA` 首次上电与输入保护链验证
1. 使用可调直流电源经 USB-C 供电线施加 **`5.00 V`，限流设为 `150 mA`**（未烧录空板静态电流通常 `< 30 mA`；若触发限流立即断电排查）。
2. 用万用表以 `TP_GND` 为参考，逐一核对电源测试点：
   - **`TP_5V` (`5V_PROT`):** **`4.95 – 5.00 V`**（验证 `F1` `500 mA` 自恢复保险丝导通、`D1` `SMBJ5.0A` 无击穿、`Q1` `AO3401A` P-MOS 正常导通且压降 `< 30 mV`）。
   - **`TP_3V3` (`3V3`, `U2` `AP2112K-3.3`):** **`3.30 V ± 2%`** (`3.23 – 3.37 V`)。
   - **`TP_2V8` (`2V8_CAM`, `U3` `ME6211C28`):** **`2.80 V ± 2%`** (`2.74 – 2.86 V`)。
   - **`TP_1V5` (`1V5_CAM`, `U4` `ME6211C15`, 由 `3V3` 降压供电):** **`1.50 V ± 2%`** (`1.47 – 1.53 V`；若改贴 `GC0308` 专用 `C82941` 则为 `1.80 V ± 2%`)。
3. **防反接保护验证注意事项 (Reverse-Polarity Bench Check):**
   - 本板采用单向 TVS `D1` (`SMBJ5.0A`) + 自恢复保险丝 `F1` (`1206L050/15YR`) + `Q1` (`AO3401A` P-MOS, `D=VBUS_FUSED`, `S=5V_PROT`, `G=R3 100 kΩ + D2 BZT52C6V8`) 三级保护。
   - 如需在单块验证板上做反接测试，**必须将直流电源限流设为 `<= 50 mA` 再反接 `-5.0 V`**（此时 `D1` 正向钳位约 `-0.7 V` 保护后端，同时 `Q1` $V_{GS} \ge 0$ 彻底关断，测得 **`TP_5V ≈ 0.00 V`**、`3V3/2V8/1V5 = 0 V`）；切勿用无保护大电流电源长时间反接导致 `D1` 过热。

### Step 3 — SWD 连接、`firmware-stm32u5` 编译烧录与串口诊断
1. 将 `ST-Link V2` 接至背面内部顶针焊盘：`TP_SWDIO` (`PA13`)、`TP_SWCLK` (`PA14`)、`TP_NRST` (`NRST`)、`TP_SWD_3V3`、`TP_SWD_GND`，执行 `probe-rs info` 确认识别到 **`STM32U585VIT6` (ARM Cortex-M33)**。
2. *(裸板开盖调试提示：)* 固件默认开启硬件主动防拆 (`PA0 -> SW6 -> PC13`)。未装外壳前，`SW6` 处于常开状态，建议用镊子/短路帽临时短接 `SW6` 焊盘，或在裸板早期验证时加 `--features passive-tamper`（配 `R19` DNP / `R24` `0 Ω` 接地并短接 `PC13` 到地）。
3. 编译并烧录对应路线固件：
   ```bash
   # Route B (OPTIGA Trust M — EVT-0 快车道默认推荐)
   (cd crates/firmware-stm32u5 && cargo build --release --target thumbv8m.main-none-eabihf --no-default-features --features se-optiga)
   probe-rs run --chip STM32U585VITx crates/firmware-stm32u5/target/thumbv8m.main-none-eabihf/release/firmware-stm32u5

   # Route A (TROPIC01 — 旗舰开源 SE 默认特性)
   (cd crates/firmware-stm32u5 && cargo build --release --target thumbv8m.main-none-eabihf)
   probe-rs run --chip STM32U585VITx crates/firmware-stm32u5/target/thumbv8m.main-none-eabihf/release/firmware-stm32u5
   ```
4. **串口诊断检查 (`USART1` `PA9/PA10`):** 背面已引出 `TP_UART_TX` (`PA9`) 与 `TP_UART_RX` (`PA10`)，可通过 `3.3 V` USB-TTL 接入查看自检启动日志（量产锁死 RDP Level 2 前关闭调试输出；系统严禁向串口打印任何私钥、KEK 或 Nonce）。

### Step 4 — 硬件 TRNG (`p.RNG`)、安全芯片加密通道与 `PE15`/`R6` 零反灌验证
1. **时钟与真随机数:** 确认 `16 MHz` 外部晶振 `Y1` 起振、`PLL1` 锁定 `160 MHz`、`HSI` 驱动的 NIST SP 800-90B 硬件 `p.RNG` 输出正常，且 `HSI48` 始终关闭（USB 物理气隙）。
2. **Route B (`OPTIGA Trust M`, `I2C3` `PC0/PC1/PC2`, `400 kHz`, 7-bit 地址 `0x30`):**
   - 示波器/逻辑分析仪确认 `PC2` (`SE_OPTIGA_RST_N`) 复位脉冲正常，读取 `REG_I2C_STATE (0x82)` 就绪。
   - 验证 Shielded I²C 加密通道握手、硬件 PIN 校验/5 次错误自动擦除（可在测试槽位验证）、单调防回滚计数器递增及硬件认证签名。
3. **Route A (`TROPIC01`, `SPI2` `PB12..PB15` + `PB10 EXTI10`, `4 MHz` Mode 0):**
   - **`PE15` (`SE_PWR_EN_N`) 高边开关与 `R6` 零反灌必测项:**
     * `PE15 = LOW`（正常工作）$\rightarrow$ 实测 `C22` 处 `SE_3V3 = 3.30 V`。
     * `PE15 = HIGH`（硬件断电复位，`Tropic01Driver::power_reset()` 同步拉低 `SPI2` `SCK/MOSI/CS_N`）$\rightarrow$ 实测 `SE_3V3` 与 `PB12` (`SE_SPI_CS_N`) 必须干净跌落至 **`< 0.10 V`**！确认 `R6` (`10 kΩ`) 接在受控 `SE_3V3` 而非常电 `3V3`，**彻底消除 ESD 二极管寄生反灌漏电**。
   - 验证 `Noise_XX` 加密通道 (`X25519 + HKDF-SHA256 + ChaCha20-Poly1305`)、PIN 校验与单调计数器递增。

### Step 5 — 2.4" ST7789 SPI1 液晶 Clear-Sign UI、5 向按键与双色 LED 验收
1. **先断电！** 将 2.4 寸 `ST7789` 模块焊装/插装到正面 `J3` (`PZ254-1-08-Z-8.5` `C2894931`，确保塑胶座底面紧贴 PCB，`2.50 mm` 高度无翘起)，再次核对 `VCC/GND` 极性后上电。
2. 验收项目：
   - **背光:** `PB0` (`TIM3_CH3` `20 kHz` PWM, `80%` 占空比) 均匀点亮背光。
   - **显示:** `SPI1` (`PA5/PA7/PA4/PC4/PC5`, `20 MHz` DMA) 清晰渲染 `240×320` Clear-Sign 界面与二维码扫描行输出（无花屏、无反色/镜像错位）。
   - **5 向按键:** 逐个按下 `SW1 UP (PE7/EXTI7)`、`SW2 DOWN (PE8/EXTI8)`、`SW3 LEFT (PE9/EXTI9)`、`SW4 RIGHT (PE11/EXTI11)`、`SW5 OK (PE12/EXTI12)`，确认无连击抖动、无与 `PB10 (EXTI10)` 中断冲突。
   - **LED 极性:** 确认 `LED1` 绿灯 (`PE2`, `KT-0603G`) 与 `LED2` 红灯 (`PE3`, `KT-0603R`) 亮度正常。

### Step 6 — 摄像头 (`OV2640` / `GC0308`) DCMI QVGA 采图与活体二维码扫码验收
1. **先断电！** 轻掀背面 `J2` (`AFC01-S24FCC-00`, `C262276`) 下接 ZIF 锁扣，将摄像头 24-pin 软排线**金手指朝下（面向 PCB 焊盘）**垂直插到底并扣紧锁扣。
2. 上电验收：
   - 示波器核对 `PA8` (`CAM_XCLK`, `RCC_MCO` 经 `33 Ω` `R20`) 输出干净的 **`16 MHz`** 时钟。
   - 核对 `I2C4` SCCB (`PD12/PD13`, `100 kHz`, `4.7 kΩ` `R14/R15` 上拉至 `2V8_CAM`) 成功读出传感器芯片 ID，且与 `I2C3` 安全芯片总线完全隔离无串扰。
   - 核对 `DCMI + GPDMA1_CH0` 将 `320×240` YUV422 帧直接采集到 `150 KiB` (`153,600 B`) 静态 `CAMERA_FRAME_ARENA` 并原地压缩为 `76,800 B` 灰度图（零堆占用）。
   - 在距离镜头 `10–25 cm` 处用手机/电脑屏幕播放 `zcash-frost-coordinator` 生成的 `ur:zcash-pczt` 动态二维码，验收 `qr-ur-transport` 实时识别与多片 UR 喷泉重组。

### Step 7 — 主动防拆 (`SW6` `HDT0001` `PA0 -> PC13`) 擦除与外壳试装验收 (`1.72 mm` / `+0.10 mm`)
1. **外壳无应力试装 (Mechanical Dry-Fit):**
   - 将装好屏与摄像头的 PCB 放入 `enclosure_bottom.stl`：确认四周落槽顺滑（按 `56.20 × 108.20 mm` 极端正公差设计 `+0.15 mm`/边间隙，无卡死），后置摄像头镜筒平齐落入 `8.80 × 8.80 mm` 凹槽。
   - 放好 5 颗键帽 (`enclosure_buttons.stl`) 与 LCD 周边 `0.80 mm` PORON 防尘垫，合上 `enclosure_top.stl` 并拧入 `4× M2.5 × 10 mm` 螺丝：确认 5 颗按键回弹清脆无自按（`+0.05 mm` 自由预行程）、USB-C 插头完全插入 `1.80 mm` 双壳胶套凹槽（`6.55 mm` 全深度咬合）。
   - **防拆凸台校验:** 合壳后顶盖实心凸台 (`Z = 10.45 mm`) 应稳妥压合 `SW6` (`HDT0001`) 且保留 `>= +0.08 mm` 防压死余量（即使在 `1.72 mm` 极端厚板 + `-0.15 mm` 壳体公差下）。
2. **主动防拆实时擦除实测:**
   - 锁紧外壳上电，向 STM32U5 Backup SRAM (`0x4003_6400`, `2 KiB`) 写入非零测试标记字节（此时 `PA0` `TAMP_OUT1` 经 `R19` `0 Ω` 与闭合的 `SW6` 向 `PC13` `TAMP_IN1` 输送 `p.RNG` 随机主动防拆序列）。
   - 拧松顶盖螺丝将外壳撬开 **`>= 0.5 mm`** $\rightarrow$ `SW6` 断开 $\rightarrow$ 确认立即触发 `TAMP` 硬件中断、`LED2` 红灯报警、屏幕进入 `TamperWiped` 提示，且读回 **`0x4003_6400` 全部 2 KiB Backup SRAM 均为 `0x0000_0000`**！

### Step 8 — 双实体机离线 2-of-3 Orchard FROST 端到端演示（含 60 秒 ZCG 演示视频脚本）
1. 在联网电脑（观察钱包 / 协调器，**零花费私钥**）启动 `zcash-frost-coordinator`：
   ```bash
   cargo run --release -p host-coordinator-cli -- ceremony --ascii-qr --memo "ZCG EVT-0 Physical 2-of-3 FROST Demo"
   ```
2. 用 **2 台实机 EVT-0 硬件签名器（Signer #1 + Signer #2）** 完成全离线光学签名闭环：
   - 两台设备分别扫入 `ur:zcash-pczt` $\rightarrow$ 在 `2.4"` 屏上核对收款 Unified Address、金额、矿工费与 Memo $\rightarrow$ 输入 PIN 解锁 SE $\rightarrow$ 按 `OK` 确认（SE 单调计数器 +1）$\rightarrow$ 输出 `ur:zcash-frost-r1` 动态二维码。
   - 协调器汇总两台设备的 R1 并展示对方承诺码 $\rightarrow$ 两台设备扫入对方 R1 $\rightarrow$ 校验 `epoch` 与 `ZIP-244` 摘要后签出 R2 分片并立即 `zeroize` 擦除 Nonce $\rightarrow$ 输出 `ur:zcash-frost-r2` 动态二维码。
   - 协调器聚合生成最终 `ZIP-312` RedPallas `SpendAuth` 签名并通过上游 `pczt::Signer` 验签，提取原交易广播至 **Zcash Testnet**！

#### 60 秒 ZCG Grant 演示视频分镜脚本 (60-Second ZCG Demo Video Script)
| 时间轴 | 镜头内容 (Visual Shot) | 核心技术证明点 (Key Message for ZCG Reviewers) |
| :---: | :--- | :--- |
| **`0:00–0:10`** | 桌面特写 2 台装配完成的硬件签名器 + 1 台裸 PCB 背面（特写 `STM32U585`、`SE`、`J2` 摄像头与空置无走线的 USB-C `D+/D-`） | 100% 开源 4 层自研硬件、零 Wi-Fi/BLE 射频芯片、纯供电 USB-C 物理气隙、`$27–$31` BOM |
| **`0:10–0:25`** | 电脑端 `zcash-frost-coordinator` 展示 `ur:zcash-pczt` 动态 QR $\rightarrow$ Signer #1 摄像头扫入 $\rightarrow$ 屏幕清晰显示 Orchard `u1...` 地址/金额/手续费/Memo $\rightarrow$ 按键输入 PIN 并确认 | 主机侧 Halo2 证明 + 硬件端离线独立 `ZIP-244` Clear-Sign 验签，无盲签风险 |
| **`0:25–0:42`** | Signer #1 与 Signer #2 依次通过屏幕动画 QR 交换 `ur:zcash-frost-r1` 与 `ur:zcash-frost-r2` | 真正的双设备物理离线 2-of-3 Orchard FROST 门限签名，每轮强制推进 SE 硬件单调计数器防 Nonce 重用 |
| **`0:42–0:52`** | 协调器终端显示聚合后的 RedPallas `SpendAuth` 签名 `PASS` 与 Zcash Testnet 交易哈希 (TXID) 上链确认 | 真密码学、真链上可验证的屏蔽门限交易 |
| **`0:52–1:00`** | 拧开一台测试机外壳 `>= 0.5 mm` 瞬间触发 `SW6` 红灯报警与 `TAMPER WIPED` 屏幕提示 + 切入 GitHub 开源仓与 CI 全绿画面 | 物理主动防拆即刻清零 + 透明可复现编译 (`Dockerfile.reproducible`) + 完整 KiCad/EasyEDA 开源交付 |
