# ssd1306-oled-spi-kkui-sound

在 `ssd1306-oled-spi-kkui-template` 的基础上接一颗 **3 脚声音传感器模块（GND / VCC / OUT）**，
模板里的波形页换成 **声音页**：左边是麦克风本体，右边五根电平条——有声音时按相位表跳动，
安静时只剩一条基线；底下一行 `LOUD` / `SILENT` / `PAUSED`。
**摇杆按下翻转是否检测**（关掉后画面冻在最后一帧、标题变成 `SOUND OFF`），长按确定退回首页。

> 模块的 `OUT` 是板载比较器的数字输出（板上有电位器定门限），不是模拟麦克风信号，
> 所以这里没有真实波形可画。要 AO 采样的波形见 `ssd1306-oled-spi-kkui-microphone/`。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 传感器：`OUT` 是推挽数字输出，走 GPIO4（不占 ADC）+ 内部上拉，固件只读电平、做消抖，
  见 `src/sound.rs`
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

- 供电接 5 V 会让电位器满偏输出超出 ADC 量程，模块丝印的 `+5V` 必须接 3V3。
- 两轴只能接 GPIO0–GPIO6：C6 的 ADC1 只有这 7 个通道。
- 回中基准开机采 32 次取平均（机械中点不在量程一半，实测常在 3700 以上）；
  死区与归一化参数见 `src/joystick.rs` 顶部常量。

### 声音传感器（3 脚数字模块，丝印 `GND VCC OUT`）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| VCC | 供电 | 3V3 |
| OUT | 超过门限时为低电平 | GPIO4（内部上拉） |

- 门限完全由模块上的 3362 电位器决定，固件不参与：上电后调电位器，直到安静时不亮、
  拍手/说话时亮；`t=…ms … out=…` 那行日志里的 `out` 是**未消抖**的原始电平，最适合对着调。
- `OUT` 极性不同的模块（有声音变高）把 `src/sound.rs` 顶部的 `ACTIVE_LEVEL` 改成 `Level::High`。
- 消抖 2 拍（10 ms）；声音是脉冲式的，消抖后再保持 200 ms，屏上才看得清。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] sound out active=false (trimmer sets the threshold, swap ACTIVE_LEVEL if inverted)
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] sound loud
[INFO ] event 1
[INFO ] t=5000ms page=1 sel=0 dialog=false on=true loud=false out=false frames=6 flush=1120us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 声音）。
声音页：摇杆按下 = 开关检测，长按确定 = 返回首页。

## 扩展点

- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- 换输入：`main` 只依赖 `joystick.keys()` 返回的按键位掩码，换成按键或编码器只改这一处
  （编码器走 `kk_ui::Input::encoder_delta`）。
- `src/display.rs` 是 `ssd1306-oled-spi-kkui/src/display.rs` 的副本，改那边要同步；
  `src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/joystick.rs` 的副本，同理。
