# ssd1306-oled-spi-kkui-cds

在 `ssd1306-oled-spi-kkui-template` 的基础上接一颗 **GL5528 光敏电阻（CdS）**，模板里的波形页
换成 **光敏页**：左边是光敏电阻本体（外框 + 两条光导条 + 两条引脚），上方四道入射光线随光照变长，
右边是光照百分比与一根亮度条。主循环每拍采一次 ADC 写进 `app::LIGHT_PCT`，光敏页 `on_tick`
发现数值变了才重画，所以光线与亮度条永远跟手挡住它的手同步。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 传感器：GL5528（Φ5 两脚，无极性）与 10 kΩ 组成分压，节点走 ADC1_CH4（GPIO4），
  用 esp-hal 的校准曲线读成毫伏，见 `src/cds.rs`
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

### 光敏电阻（GL5528，两个脚，无极性）

分压是 **3V3 → 光敏电阻 → GPIO4 节点 → 10 kΩ → GND**：

| 连接 | 说明 |
|---|---|
| 3V3 → 光敏电阻一端 | 供电侧，随便哪一端都行（无极性） |
| 光敏电阻另一端 → GPIO4 | ADC 节点（ADC1_CH4） |
| GPIO4 → 10 kΩ → GND | 下拉电阻：把光敏电阻的阻值变化换成电压，**不能省**；ADC 脚是高阻，只接管子读不到任何变化 |

- 光越强光敏电阻越小、节点电压越高：全黑约 30 mV（GL5528 暗阻 ≥1 MΩ），
  室内灯下一两百到一千多毫伏，手机闪光灯怼上去直接顶到 3.1 V 满量程。
- 10 kΩ 是与 GL5528 的 10 lux 亮阻（10–20 kΩ）对齐的选择：节点在常用光段正好落在半边量程，
  两头都不容易饱和。换成 4.7 kΩ 会整体偏低、33 kΩ 会偏高，`FULL_MV` 不用改。
- 只买得到带 `AO` / `DO` 的三针模块也可以直接用：`VCC`→3V3、`GND`→GND、`AO`→GPIO4，
  模块自带的 10 kΩ 就是这只下拉，`DO` 不用接。
- C6 只有 GPIO0–GPIO6 是 ADC1 通道，摇杆已经占了 GPIO2/GPIO3，这里用 GPIO4。
- 手册在 [`doc/`](doc/README.md)（SENBA / LIDA 原版 GL5528 手册）。

## 读数怎么来的

`src/cds.rs` 走 `enable_pin_with_cal::<_, AdcCalCurve<_>>`，`read_oneshot` 直接返回毫伏，
再按 `_11dB` 档的满量程（约 3100 mV）折成百分比：`percent = mV * 100 / 3100`，夹在 0–100。
百分比是**节点电压的百分比**、不是照度（lux）——光敏电阻的照度-阻值曲线是斜的（γ≈0.7），
要真 lux 得先按曲线反算阻值，再做对数换算，这个示例不做这件事。
每拍做一次一阶低通（新值占 1/4），否则末位数字会一直跳。

开机打一行 `cds 1234mV 39%`：读数恒为 0 多半是光敏电阻那一侧没接上（节点被 10 kΩ 拉到底），
读数贴着 3140 mV 说明节点短到 3V3（10 kΩ 掉了或管子被短路），两种都会在日志里 WARN。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] cds 1234mV 0%
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] keys=08 x=-1000 y=0 raw_x=4081 raw_y=3830
[INFO ] t=5000ms page=4 sel=1 dialog=false light=39% raw=1234mV frames=3 flush=1120us
```

`cds` 那一行的百分比还是 0 是正常的：低通从 0 往上爬，一拍之后就到了真值附近。
`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 光敏）。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、
长按确定 = 返回上一页；光敏页里按压或长按都是返回。

## 扩展点

- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- 想显示真正照度：在 `Cds` 里把毫伏换成光敏电阻阻值 `R = 10k * mV / (3.3V - mV)`，
  再按手册的 γ 曲线反算 lux，屏上换掉百分比文字即可。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本，改那边要同步；
  本目录的 `joystick.rs` 比模板多一个 `Joystick::adc()` 借出 ADC1 的方法（光敏电阻与摇杆共用一个 ADC）。
