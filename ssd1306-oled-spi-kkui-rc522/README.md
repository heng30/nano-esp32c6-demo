# ssd1306-oled-spi-kkui-rc522

SSD1306 128×64 OLED（7 针 SPI）+ B103267 双轴摇杆 + RC522（MFRC522）13.56 MHz
读写器的 IC 卡示例：进页面后是一张「读卡器 + 卡片」的图，摇杆上下切
**读 / 写 / 清空**三种模式，都只在按下确定键时执行一次。没有卡时每 500 ms 探一次场，
探到卡就停下，不再自动读。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`）
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）
- 读卡器：crates.io 的 `mfrc522 0.8`（embedded-hal 1.0 的 `SpiDevice`），不接 IRQ——
  卡不在场时 MFRC522 内部定时器几毫秒就报超时，轮询足够快
- SPI 两片共用一条总线，跑 **1 MHz**：RC522 手册标称 10 MHz，但连续 FIFO 读写在实际
  接线（面包板 / 长线）上容易坏帧，1 MHz 下开机连读 `VersionReg` 100 次全对
- 日志：`defmt` over RTT（不是串口）

## 接线

### 屏（7 针 SPI 模块，丝印 `GND VCC D0 D1 RES DC CS`）

| 屏丝印 | C6 | 说明 |
|--------|----|------|
| GND | GND | |
| VCC | 3V3 | 3.3 V，**不要接 5 V** |
| D0 / SCL / CLK | GPIO18 | SPI 时钟（与 RC522 共用） |
| D1 / SDA / MOSI | GPIO19 | SPI 数据（与 RC522 共用） |
| RES | GPIO20 | 复位，低有效 |
| DC | GPIO10 | 数据/命令选择，低=命令 |
| CS | GPIO11 | 片选，低有效 |

### RC522（8 针模块，丝印 `SDA SCK MOSI MISO IRQ GND RST 3.3V`）

| RC522 丝印 | C6 | 说明 |
|------------|----|------|
| SDA / NSS | GPIO4 | 片选；丝印写 SDA，但这是 SPI 的 CS，不是 I2C |
| SCK | GPIO18 | 与屏共用 |
| MOSI | GPIO19 | 与屏共用 |
| MISO | GPIO5 | 共享 SPI2 后唯一新增的数据线 |
| IRQ | 不接 | 驱动轮询，不用中断脚 |
| GND | GND | |
| RST | GPIO0 | 复位，低有效 |
| 3.3V | 3V3 | **模块是 3.3 V 器件，接 5 V 会烧** |

C6 只有 SPI2 可用（SPI0/1 被 flash 独占），所以屏与 RC522 共用 SCLK / MOSI，
各自一条 CS 由 `embedded-hal-bus` 的 `RefCellDevice` 按事务翻转，频率统一 8 MHz。

### 摇杆（B103267 / KY-023）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| +5V | 供电（丝印写 5V，实际给 3.3 V） | 3V3 |
| VRX | X 轴模拟电压 | GPIO2（ADC1_CH2） |
| VRY | Y 轴模拟电压 | GPIO3（ADC1_CH3） |
| SW | 按键，按下对地闭合 | GPIO21（内部上拉） |

## 读卡页

```text
┌──────────────────────────────────────────────┐
│ [读卡器]   · · ·              [卡片]         │  y=0..16  动画带
│ READ                              NO CARD    │  y=16     模式 + 状态（READ / WRITE / CLEAR）
│ UID 404CCA5F                                 │  y=32     UID
│ NANO-ESP32-C6-IC                             │  y=48     块内容 ASCII
└──────────────────────────────────────────────┘
```

| 状态词 | 含义 |
|---|---|
| `CARD` | 卡在位，等你按确定 |
| `READ OK` | 读到块内容 |
| `WROTE` | 写成功 |
| `CLEARED` | 清空成功：缓存丢了，块也写成了 0 |
| `NO CARD` | 场里没有卡应答（卡拿走后最多 500 ms 就翻过来） |
| `AUTH FAIL` | 有卡但用默认密钥认证没过 |
| `FAIL` | 卡拒绝了读写（CRC 错、状态不对） |

- 上半屏左边是读卡器（圆角框 + 线圈），右边是卡片；有卡时卡上出现芯片。
- **平时画面是静止的**：只有刚读写完的那 0.9 秒会出现涟漪和流动的点（读是卡 → 读卡器，
  写是读卡器 → 卡），之后自动停。
- `UID` 行是防冲突阶段拿到的 4 字节 UID（单级，MIFARE Classic 1K 够用）；清空后显示成
  `--------`。
- 最后一行是块内容的 ASCII 视图，不可打印字节显示成 `.`。

## 三种模式

| 模式 | 按确定键做什么 |
|---|---|
| `READ` | 认证后读块 1，16 字节存进缓存 |
| `WRITE` | 认证后写块 1：有缓存就写缓存，没有就写一串随机值 |
| `CLEAR` | 清缓存 + 清空屏上的 UID，并把块 1 写成 16 字节 0 |

**不自动读块**。主循环只在两种情况下碰读卡器：

1. **按间隔探测**（`CARD_PROBE_MS = 500`，不管有没有卡）：只寻卡拿 UID，不认证、不读块。
   卡放上来状态词从 `NO CARD` 变 `CARD`，拿走又变回 `NO CARD`，UID 行同时变回 `--------`。
2. **按下确定键**：做一次完整的寻卡 + 认证 + 读 / 写 / 清空。

所以卡在位时 SPI 上只有每 500 ms 的一次寻卡（几毫秒），画面是静止的；只有按确定键才会
真正读写块。

一轮里寻卡会重试 2 次（`PROBE_TRIES`）：失败一次要等 25 ms 硬件超时，试多了会把 UI 卡住。

**关键：每轮开头必须 `HALT` 掉上一张卡**。读完一块后卡停在 ACTIVE、RC522 的 Crypto1
状态也跟着留着，不先 `hlta()` + `stop_crypto1()` 就寻不到它，日志表现是「偶尔读到一次、
之后一直 timeout」。这个调用在 `src/card.rs` 的 `session()` 开头。

## 读 / 写语义

一轮的顺序是：`HALT` 上一张卡 → `WUPA`（失败再 `REQA`）→ 一级防冲突 → 选卡 →
默认密钥 A 认证块 1 → 读 / 写 / 清空 → 再 `HALT`。

- **写的块固定是 MIFARE Classic 1K 扇区 0 的块 1**：块 0 是厂商块（写不进去，硬写会把卡锁死），
  块 3 是扇区尾存密钥。
- **密钥写死出厂默认值 `FF FF FF FF FF FF`**（密钥 A）。改过密钥的卡会停在 `AUTH FAIL`。
- 写的内容是**上一次读到的 16 字节**；一次都没读到过就写一串**随机值**
  （`src/card.rs` 的 `random_payload()`，用当前毫秒做种子的 xorshift32）。所以典型用法是：
  先放进一张源卡读一遍，再放目标卡按确定键写进去；没读过就按写，卡上会是一串乱码，
  屏上那行 ASCII 显示成 `.` 混合。
- 写只在你按确定键时发生；离开读卡页会把挂起的请求清掉，免得回来顺手把卡写了。
- 写成功后没有额外的回读校验：想核对就再按一次 `READ`。

**清空模式**（摇杆上下切到 `CLEAR`，按确定）：

- 先把手里缓存的内容和屏上的 UID 都清掉（`saved` 清零、块内容显示成 16 个 `.`、
  UID 行变 `--------`），卡上那块清不掉也一样清。
- 再对卡里的块 1 写 16 字节 `0x00`；卡不在场或认证失败就只有缓存被清，状态报 `NO CARD` / `AUTH FAIL`。
- 一次按键只执行一次：卡不在场时请求直接作废，不会挂到下一张卡上，要清就再按一次。

## 运行

```bash
cd ssd1306-oled-spi-kkui-rc522
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] rc522 ready version=92
[INFO ] joystick center x=3824 y=3824
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] card mode=Read present=true result=Read
[INFO ] card mode=Write present=true result=Written
[INFO ] card mode=Clear present=true result=Cleared
[INFO ] t=5000ms page=4 sel=0 dialog=false frames=41 flush=1120us
```

`page=4` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 IC 卡）。
固件默认开机直接进读卡页（`src/main.rs` 的 `AUTO_ENTER_IC`），长按确定退回首页。

## 扩展点

- 换块号：改 `src/card.rs` 顶部的 `BLOCK`；换密钥改 `KEY`，改完记得同步 README。
  清空写的也是同一个块（`BLANK` 常量），换块号会一起跟着走。
- 换驱动：读卡全在 `src/card.rs`，`wupa` / `select` / `mf_authenticate` / `mf_read` /
  `mf_write` 都是 `mfrc522` 的 API。库的 `select` 会走 4/7/10 字节 UID 的级联，但屏上只显示
  前 4 字节；这个示例只验证过 4 字节 UID 的 MIFARE Classic 1K。
- 换输入：`main` 只依赖 `joystick.keys()` 返回的按键位掩码，换成按键或编码器只改这一处。
- `src/display.rs` 是 `ssd1306-oled-spi-kkui-template/src/display.rs` 的分叉版（改成共享总线），
  改模板那边要手动同步。
- `src/joystick.rs` 与模板逐字相同，改模板那边要同步。
