# ssd1306-oled-spi-kkui-ir

SSD1306 128×64 OLED（7 针 SPI）+ B103267 摇杆 + 红外收发对管（V1221 发射 / V1222 接收）
的**单板回环**示例：按确定键发一句预设文本，屏上左栏画发送、右栏画接收，
传输结束后下半屏显示发出去的文本和回环收到的文本。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，
  128×64 的 1 bit 帧缓冲（1024 字节）整块递交
- 红外：RMT 通道 0 发（硬件 38 kHz 载波调制）、通道 2 收（2 块通道 RAM = 96 个脉冲码），
  1 tick = 1 µs；收发放在单独的 embassy 任务里，UI 循环不被收帧的空闲门限卡住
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
  间距不合适时日志是 `ir rx timeout` 或 `ir mismatch`，屏上打 `NO LINK`。
- 接收头输出的空闲电平是高：屏幕上接收栏没有动画时先量 OUT 是不是被拉低了（接线/供电）。

## 协议

自定义脉冲距离编码，不兼容通用遥控器（两端都是自家固件）：

| 段 | 宽度 |
|---|---|
| 引导 | 8 ms 载波 + 8 ms 静默 |
| bit 0 | 1 ms 载波 + 1 ms 静默 |
| bit 1 | 1 ms 载波 + 3 ms 静默 |
| 帧 | 8 字节 ASCII 文本（不足补 0）+ 1 字节异或校验，MSB 在前 |

一帧约 74 个脉冲码、230 ms 发完；接收端靠 25 ms 静默判帧结束，超时 600 ms。
码宽用的是 RMT 通道 tick，`Rmt::new(80 MHz)` + 通道 `clk_divider(80)` → 1 tick = 1 µs；
开机日志里的 `longest span`（最长一段宽度）应该是 8000 左右，差得远就是分频算错了。

两个踩过的坑（TRM 35.3.3 与实测各占一半）：

- **载波宽度不是通道 tick，而是 `rmt_sclk`（80 MHz）周期**，写进寄存器的值还要 +1。
  38 kHz 要填 `with_carrier_high(701)` / `with_carrier_low(1402)`（702 + 1403 = 2105 个
  `rmt_sclk` → 38.0 kHz，占空比 1/3）。按 tick 写成 9/17 会得到 3 MHz 的「载波」，
  接收头当普通白光处理，只能抖一下就没有下文。
- **帧尾要再补一个载波段**，否则最后一位的静默会和帧尾空闲合并成一段，接收端永远把最后一位读成 1，
  校验和必然对不上。解码端还会把短于 300 µs 的反向毛刺（AGC 在长载波段里漏的）并进相邻段。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] rmt clock 80000000 Hz
[INFO ] ir codec self-check done
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] ir tx "HELLO" 74 codes
[INFO ] ir rx 75 codes, longest mark 8001 ticks
[INFO ] ir ok "HELLO"
```

首页三个入口：红外 / 设置 / 关于（红外排第一，开机默认就选中它）。进「红外」页后按确定键发下一句预设
（`HELLO` / `ESP32C6` / `IR LINK` / `PING OK` 循环），长按确定返回。

## 注意

- `doc/` 里放的是模块上两颗器件的原厂手册：
  接收头 `irm1838b_38khz_receiver.pdf`（载波 / burst 门限 / 输出极性）、
  发射头 `ir333a_940nm_ir_led.pdf`（940 nm LED 的脉冲电流与视角），来历见 `doc/README.md`。
- 发射头 DAT 走的是**裸红外 LED** 的驱动脚（模块内没有振荡器），所以 38 kHz 载波由 RMT 硬件产生；
  换成自带振荡器的「逻辑电平使能」型发射模块会变成双重调制，需要把 `carrier_modulation` 关掉。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/` 同名文件的副本，改那边要同步。
- 开机自检会把每个预设编码再解一遍，协议或常量改坏时日志里先出现 `codec self-check failed`。
