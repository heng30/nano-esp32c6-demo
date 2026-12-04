# ssd1306-oled-spi-kkui-baike-SN74HC595N

在 `ssd1306-oled-spi-kkui-template` 的基础上接一块 [`baike`](../baike/README.md) 单个数码管，
段线不走 GPIO 而由 **SN74HC595N** 串入并出驱动（八段只占三根控制线）。
模板里的波形页换成 **LED 页**：屏上画的正是 595 那八路输出——A–G 七段加 DP 共八只发光二极管，
点亮的段实心、熄灭的段只留细边框；摇杆上下改数字、确定键切小数点，主循环把同一份段码推给 595，
所以屏和数码管永远同步。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 数码管：共阴管子（公共端 3、8 脚接 GND），595 输出拉高点亮，段码表在 `src/digit.rs`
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

### SN74HC595N（DIP-16）

手册：[`SN74HC595.pdf`](SN74HC595.pdf)（TI SCLS041J，SNx4HC595 8 位串入并出移位寄存器，
脚位与电气参数以它为准；已导入 `hardware_search` 的 `sn74hc595/` 索引）。
引脚排布：左下角为1，右上角为9，逆时针排布。

| 595 脚 | 名称 | 接到 | 说明 |
|---|---|---|---|
| 14 | SER / DS | GPIO0 | 串行数据 |
| 11 | SRCLK / SHCP | GPIO1 | 移位时钟 |
| 12 | RCLK / STCP | GPIO4 | 锁存时钟 |
| 13 | `/OE` | GND | 常开（拉高会整片输出高阻） |
| 10 | `/SRCLR` | 3V3 | 常清无效，拉低会清空移位寄存器 |
| 16 | VCC | 3V3 | |
| 8 | GND | GND | |
| 9 | QH' | 悬空 | 级联才用 |

八路输出串 220–330Ω 到数码管对应的段脚（脚位以 [`baike/README.md`](../baike/README.md) 的实测表为准）：

| 595 输出 | 数码管段 | 数码管脚 |
|---|---|---|
| QA（15） | A | 7 |
| QB（1） | B | 6 |
| QC（2） | C | 4 |
| QD（3） | D | 2 |
| QE（4） | E | 1 |
| QF（5） | F | 9 |
| QG（6） | G | 10 |
| QH（7） | DP | 5 |
| — | COM | 3、8 → GND |

- 位序就是段码的 bit0..7：QA 是 bit0（A），QH 是 bit7（DP），代码里先发最高位。
- **VCC 只能接 3V3**：手册 6.3 的 VIH 在 VCC = 4.5 V 时是 3.15 V（5 V 供电约 3.5 V），
  ESP32 的 3.3 V 高电平顶不到，换 5 V 供电会整片乱码。
- 3.3 V 下输出高电平的源电流只剩几 mA（手册只在 4.5 V 保证 ±6 mA），段电阻取 150–220Ω
  更亮；八段全亮（数字 8 加小数点）总电流仍远低于单脚 ±35 mA、整片 ±70 mA 的极限。
  数码管公共端仍直接接 GND，不要串总电阻。
- 每段各自串限流电阻，别只在 COM 上串一只：那样显示不同数字时亮度会跟着变。

### 摇杆（B103267 / KY-023）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| +5V | 供电（丝印写 5V，实际给 3.3 V） | 3V3 |
| VRX | X 轴模拟电压 | GPIO2（ADC1_CH2） |
| VRY | Y 轴模拟电压 | GPIO3（ADC1_CH3） |
| SW | 按键，按下对地闭合 | GPIO21（内部上拉） |

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] 595 mask=bf
[INFO ] first frame flushed
[INFO ] keys=02 x=0 y=1000 raw_x=3830 raw_y=4081
[INFO ] 595 mask=86
[INFO ] t=5000ms page=1 sel=0 dialog=false frames=4 flush=1120us
```

`595 mask=` 每变一次打一行，就是屏上 LED 页画的那八只发光二极管。
`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 LED）。

摇杆操作：首页上下选入口、按压进页；LED 页上下改数字（0↔9 环绕）、按压切小数点、
长按按压返回上一页。

## 实现要点

- 段码只有一份：`app::led_mask()` 从 LED 页的状态算出 `FONT[digit] | DP`，
  主循环发现它变了才 `Shift595::write()` 一次（8 拍移位 + 1 个锁存脉冲），并打一行日志。
  屏上的 `on_draw` 也用同一个函数，所以不会出现「屏显示 3、数码管显示 8」。
- 七段在屏上的位置由 `segment_rect()` 按段框 + 笔画粗细算出来，实心画点亮的段、
  只画边框表示熄灭的段；小数点用 `draw_disc` / `draw_circle`。
- `src/digit.rs` 的 `FONT` 与 `baike/src/main.rs` 同一张表，改一个字要两边一起改。
- `src/display.rs` 是 `ssd1306-oled-spi-kkui/src/display.rs` 的副本，改那边要同步。
- 换共阳管子：段码取反（`mask ^ 0xFF`）、COM 改接 3V3，`FONT` 不用动。
