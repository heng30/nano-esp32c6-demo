# ssd1306-oled-spi-kkui-ir-nec

SSD1306 128×64 OLED（7 针 SPI）+ B103267 摇杆 + 红外收发对管（V1221 发射 / V1222 接收）
的**单板回环**示例，这次发的是**通用遥控码**：摇杆上下选一个预设键值，按确定键发一帧
38 kHz 载波的 NEC 码，接收头回环收到后用同一套解码逻辑解出地址与命令，
屏上左栏画发送、右栏画接收，下半屏两行是发出去和收回来的 `地址/命令` 十六进制。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，
  128×64 的 1 bit 帧缓冲（1024 字节）整块递交
- 红外：RMT 通道 0 发（硬件 38 kHz 载波调制）、通道 2 收（2 块通道 RAM = 96 个脉冲码），
  1 tick = 1 µs；收发放在单独的 embassy 任务里，UI 循环不被收帧的空闲门限卡住
- 编解码：本仓的 [`lib/ir-nec`](../lib/ir-nec)（只依赖 `core`，`cargo test` 在宿主机跑）
- 日志：`defmt` over RTT（不是串口）

## 接线

### 屏（7 针 SPI 模块，丝印 `GND VCC D0 D1 RES DC CS`）

| 屏丝印 | C6 | 说明 |
|--------|----|------|
| GND | GND | |
| VCC | 3V3 | 3.3 V，**不要接 5 V** |
| D0 / SCL / CLK | GPIO18 | SPI 时钟（SCLK） |
| D1 / SDA / MOSI | GPIO19 | SPI 数据（MOSI） |
| RES | GPIO20 | 复位，低有效 |
| DC | GPIO10 | 数据/命令选择，低=命令 |
| CS | GPIO11 | 片选，低有效 |

### 摇杆（B103267 / KY-023）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| +5V | 供电（丝印写 5V，实际给 3.3 V） | 3V3 |
| VRX | X 轴模拟电压 | GPIO2（ADC1_CH2） |
| VRY | Y 轴模拟电压 | GPIO3（ADC1_CH3） |
| SW | 按键，按下对地闭合 | GPIO21（内部上拉） |

- 两轴只能接 GPIO0–GPIO6：C6 的 ADC1 只有这 7 个通道。
- 回中基准开机采 32 次取平均；死区与归一化参数见 `src/joystick.rs` 顶部常量。

### 红外发射头（V1221，丝印 `GND VCC DAT`）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| VCC | 供电 | 3V3 |
| DAT | 信号输入，**直接由载波驱动** | GPIO4 |

### 红外接收头（V1222，丝印 `GND VCC OUT`）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| VCC | 供电 | 3V3（模块支持 2.7–5.5 V） |
| OUT | 数字输出，检测到 38 kHz 载波时**输出低** | GPIO5 |

- 两件要对射：发射头正对接收头，间距 5–20 cm 最容易成；贴在一起反而会被 AGC 压掉。
  间距不合适时日志是 `nec rx timeout` 或 `nec mismatch`，屏上打 `NO LINK`。
- 接收头输出的空闲电平是高：屏幕上接收栏没有动画时先量 OUT 是不是被拉低了（接线/供电）。

## 协议（标准 NEC，38 kHz）

| 段 | 宽度 |
|---|---|
| 引导 | 9000 µs 载波 + 4500 µs 静默 |
| bit 0 | 560 µs 载波 + 560 µs 静默 |
| bit 1 | 560 µs 载波 + 1690 µs 静默 |
| 帧 | `地址 / !地址 / 命令 / !命令` 各 1 字节，每字节 LSB 在前 |
| 收尾 | 560 µs 载波，之后空闲 |

- 一帧 34 对脉冲码（68 个 RMT 码），约 67.5 ms 发完；接收端靠 **12 ms** 静默判帧结束
  （必须大于 9 ms 的引导载波段，见下面的坑），等回环的超时 300 ms。
- 解码容差：引导 ±20%，数据位 ±25%（遥控器与一体接收头的脉宽离散度比码表大得多）。
  反码对不上就当帧没收到——这是 NEC 唯一的校验。
- 重复帧（按住键时遥控器只发 9000 + 2250 µs 的引导、不带载荷）不被认；
  shortcut: 要按遥控器长按语义做就得让 `decode` 返回「重复帧」而不是 `None`。
- 码宽用的是 RMT 通道 tick，`Rmt::new(80 MHz)` + 通道 `clk_divider(80)` → 1 tick = 1 µs。

踩过的坑（TRM 35.3.3 与实测各占一半，与自定义协议那版共用）：

- **载波宽度不是通道 tick，而是 `rmt_sclk`（80 MHz）周期**，写进寄存器的值还要 +1。
  38 kHz 要填 `with_carrier_high(701)` / `with_carrier_low(1402)`（702 + 1403 = 2105 个
  `rmt_sclk` → 38.0 kHz，占空比 1/3）。按 tick 写成 9/17 会得到 3 MHz 的「载波」，
  接收头当普通白光处理，只能抖一下就没有下文。
- **帧尾要再补一个载波段**，否则最后一位的静默会和帧尾空闲合并成一段，接收端永远把最后一位读成 1，
  反码必然对不上。
- 接收头输出有载波时是低电平，但开机自检拿发射码表直接回解时又是高——所以极性不写死，
  由最先出现的那段长引导自己的电平决定（`ir-nec` 的 `pulses_from_spans`）。
- **接收的空闲门限必须大于 9 ms 的引导载波段**。RMT 的空闲门限量的是「多久没有边沿」，
  而 9 ms 引导载波是一整段平电平，门限填 4 ms 会在引导段中间就把接收掐断：日志表现为
  `nec rx 1 codes, 0 pulse pairs`，收到的是一个全零的结束标记码。填 12 ms 后实测
  6 个预设全部 `nec rx 34 codes, 34 pulse pairs` + `nec ok`（引导实测 8998/4489 µs，
  位载波 556–586 µs，位间隔 543–576 / 1690 µs 附近，解码容差够用）。

## 电流限制（别照着「1 A 脉冲」去设计）

IR333-A 的规格是**连续 100 mA**，1 A 峰值只在脉宽 ≤100 µs、占空比 ≤1% 的条件下允许。
38 kHz / 1/3 占空比的载波在每个载波段里都以 1/3 时间导通（引导段长 9 ms），早已超出这个条件，
所以驱动按连续 100 mA 算：本板 DAT 由 GPIO4 直推，模块内串限流电阻，实际峰值只有几十毫安、
载波占空比下平均值更小。**不要**为了「更远的距离」把电流提到几百毫安。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] rmt clock 80000000 Hz
[INFO ] nec codec self-check done
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] nec tx addr=00 cmd=45
[INFO ] nec rx 68 codes, 34 pulse pairs
[INFO ] nec ok addr=00 cmd=45
```

首页三个入口：红外 / 设置 / 关于（红外排第一，开机默认就选中它）。进「红外」页后：

- 摇杆**上/下**换预设（`POWER` / `MODE` / `VOL+` / `VOL-` / `MUTE` / `TEST`，首尾相接），
  空闲时状态行显示预设标签、`TX` 行就是「按下去会发的那一帧」；
- 按**确定**发出并等回环，状态行依次是 `SENDING` → `OK` / `NO LINK`；
- **长按确定**返回首页。

预设表在 `src/nec.rs` 顶部的 `PRESETS`：换成自家遥控器的地址与键值即可（标签只用于显示，
对应哪台设备不保证）。地址与命令都是 8 位，16 位地址的扩展 NEC 不在 `ir-nec` 里。

## 注意

- 发射头 DAT 走的是**裸红外 LED** 的驱动脚（模块内没有振荡器），所以 38 kHz 载波由 RMT 硬件产生；
  换成自带振荡器的「逻辑电平使能」型发射模块会变成双重调制，需要把 `carrier_modulation` 关掉。
- 两颗器件的原厂手册放在 `ssd1306-oled-spi-kkui-ir/doc/`：
  接收头 `irm1838b_38khz_receiver.pdf`（载波 / burst 门限 / 输出极性）、
  发射头 `ir333a_940nm_ir_led.pdf`（940 nm LED 的脉冲电流与视角），不在本目录重复一份。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/` 同名文件的副本，改那边要同步；
  `src/app.rs` 是 `ssd1306-oled-spi-kkui-ir/` 的同名文件按 NEC 页改写。
- 开机自检会把每个预设编码再解一遍，码表或常量改坏时日志里先出现 `codec self-check failed`。
- 与 `ssd1306-oled-spi-kkui-ir/` 的区别只有一个：那边是自定义脉冲距离编码（自家两端才认得），
  这边是可被真实电视机 / 机顶盒认的 NEC 码，因此屏幕上也从「文本」换成了「地址/命令」。
