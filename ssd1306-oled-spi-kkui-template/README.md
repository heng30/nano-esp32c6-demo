# ssd1306-oled-spi-kkui-template

SSD1306 128×64 OLED（7 针 SPI）+ B103267 双轴摇杆 + `kk-ui-rs` 的**最小起步模板**：
首页三个入口（设置 / 波形 / 关于），设置页是整数与开关编辑器，波形页是一个自绘页。
要写新示例就从这里改——`src/app.rs` 加页面，`src/joystick.rs` 换输入，
`src/display.rs` 不用动。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），CS 由
  `embedded-hal-bus` 的 `ExclusiveDevice` 按事务翻转，SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，
  128×64 的 1 bit 帧缓冲（1024 字节）整块递交，不放大、不做位序转换
- 输入：摇杆两轴（ADC1）+ 按压开关；摇杆每拍只报「按住哪个键」，消抖、长按重复、
  长按确定 = 返回都交给 kk-ui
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

4 针 I2C 模块（只有 GND/VCC/SCL/SDA）不能用：本模板走 SPI，模块必须能把 DC 引出来。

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

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] keys=08 x=-1000 y=0 raw_x=4081 raw_y=3830
[INFO ] event 1
[INFO ] t=5000ms page=1 sel=0 dialog=false frames=4 flush=1120us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 波形）。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、
长按确定 = 返回上一页。

## 扩展点

- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- 换输入：`main` 只依赖 `joystick.keys()` 返回的按键位掩码，换成按键或编码器只改这一处
  （编码器走 `kk_ui::Input::encoder_delta`）。
- `src/display.rs` 是 `ssd1306-oled-spi-kkui/src/display.rs` 的副本，改那边要同步。
