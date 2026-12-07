# ssd1306-oled-spi-kkui-microphone

在 `ssd1306-oled-spi-kkui-template` 的基础上接一颗 **高灵敏度麦克风模块（GND / VCC / DO / AO）**，
模板里的波形页换成 **声音页**：屏上是一条**真实的**滚动示波波形（主循环每拍采一段 AO 推进入
128 列的环形缓冲），右上角 `REC` / `PAUSE`，底下一行是音量百分比与 DO 指示灯。
摇杆按下翻转是否采样（屏上的波形随之动 / 冻住），长按确定退回首页。

> 「录音」只到「采样并显示」这一步：模块只有 DO / AO 两个输出，没有 I2S、本示例也没有落到
> 存储介质，所以既存不下声音、也放不出来。要真录音见 `ssd1306-oled-spi-kkui-joystick-inmp441-microphone/`。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 采样：AO 走 ADC1_CH4（GPIO4）+ 校准曲线读毫伏，直流偏置用一阶慢速低通跟踪后减掉，
  见 `src/mic.rs`；DO 是模块自己的比较器输出（开集，内部上拉），只当「有没有超过阈值的声音」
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

### 麦克风模块（LM393 比较器 + 驻极体，四针 `GND VCC DO AO`）

| 模块 | 接到 | 说明 |
|------|------|------|
| GND | GND | |
| VCC | 3V3 | **不要接 5 V**：AO 的直流偏置跟着 VCC 走，5 V 供电时偏置就有 2.5 V，稍有声音就顶到 ADC 满量程；DO 也会被拉到 5 V 超 GPIO 耐压 |
| AO | GPIO4（ADC1_CH4） | 模拟输出，静音时约 VCC/2 的直流偏置，叠加话音后的交流分量才是波形 |
| DO | GPIO5（内部上拉） | 数字输出，模块上的蓝色电位器调阈值；拉低 = 超过阈值（板上 LED 同时亮） |

- C6 只有 GPIO0–GPIO6 是 ADC1 通道，摇杆已经占了 GPIO2/GPIO3，所以 AO 用 GPIO4。
- DO 用内部上拉：模块上那颗比较器是开集输出，不接上拉时会悬空、读到假「有声音」。
  真不想要 DO 就把这根线拔了，读数恒为高，屏上的指示灯一直空着，波形不受影响。
- 电位器逆时针拧到底等于阈值最高（几乎不触发），顺时针拧则一点动静就点亮；`DO` 只影响屏上
  那个小方块与日志里的 `mic do sound/silent`，**不影响波形与音量百分比**。
- 模块叫声越小越灵敏：这类模块把驻极体的微弱信号先过一级/两级三极管，底噪也跟着放大，
  静音时波形仍会有细碎抖动，属正常。

## 波形怎么来的

`src/mic.rs` 每拍连采 `BURST = 4` 个点（一次 `read_oneshot` 约 20 µs），每个点做两件事：

1. 用一阶慢速低通跟踪直流偏置（`baseline += (mV - baseline) / 1024`，约 1.3 s 跟一次漂移），
   减掉它就是交流波形，再按 60 mV/px 换算成纵向像素偏移，超出 ±960 mV 就削平；
2. 取这一拍的峰值 |偏移| 折成 0–100 % 的音量（600 mV 算满），再做 1/4 的一阶低通。

4 列/拍 × 200 拍/秒 → 等效 800 Hz 采样率、128 列约 160 ms 窗口。**这是示波器，不是录音**：
看得见声音的包络与低频变化，看不清基频，也存不下来。

帧刷新由页面 `on_tick` 决定：滚动指针、起停状态、音量、DO 四项任一变化才要一帧，
暂停时什么都不变，屏上就停在最后一格。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] mic ao 1642mV do=high
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] mic recording=true
[INFO ] mic do sound
[INFO ] t=5000ms page=4 sel=0 dialog=false rec=true level=37% ao=1731mV frames=612 flush=1120us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 声音）。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、
长按确定 = 返回上一页；声音页里按下是起停采样、长按确定才退出。

开机那行 `mic ao` 是自检：`< 50 mV` 打 WARN 提示 AO 没接上（或模块没供电），
贴着 3050 mV 打 WARN 提示节点被拉到 VCC。

## 扩展点

- 想给波形自动增益：把 `mic.rs` 里固定的 `MV_PER_PX` 换成一个跟 `peak` 走的除数，
  注意要留爬升/回落的迟滞，否则安静时会把底噪放大成满屏。
- 想要频谱：这一路的采样是连续 4 点、之后跳 5 ms，做不出可用 FFT；要频谱得改用 I2S 麦克风
  （见 `ssd1306-oled-spi-kkui-joystick-inmp441-microphone/`）。
- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 报校验错误）。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本，改那边要同步；
  本目录的 `joystick.rs` 比模板多一个 `Joystick::adc()` 借出 ADC1 的方法（麦克风与摇杆共用一个 ADC）。
