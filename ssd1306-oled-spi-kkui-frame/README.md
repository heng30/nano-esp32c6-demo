
> 例子有问题，没有通过测试，可能是传感器坏了获赠接线有问题

# ssd1306-oled-spi-kkui-frame

在 `ssd1306-oled-spi-kkui-template` 的基础上接一个**火焰传感器**，模板里的波形页换成 **火焰页**：
屏上画一只火苗，传感器看到火苗时实心、没有火苗时只剩轮廓，右侧写着 `ON` / `OUT`。
传感器在 `src/flame.rs` 里自带消抖，主循环每拍把状态写进 `app::FLAME_LIT`，
火焰页在 `on_tick` 里发现状态变了才重画，所以屏和真实的火焰永远同步。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 传感器：YG1006 光敏二极管（外形和 5 mm LED 一样，只有两个脚），反偏接在 ADC 节点上，按「偏离上电基线多少」判亮灭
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

### 火焰传感器（YG1006 光敏二极管，两个脚）

| 管子脚 | 接到 | 说明 |
|---|---|---|
| **阳极**（正极，长脚） | 3V3 | 管子正极接电源 |
| **阴极**（负极，短脚） | GPIO4（ADC1_CH4） | ADC 节点 |
| — | 电阻：GPIO4 与 GND 之间 | 把光电流换成电压；**不能省**，ADC 脚本身是高阻，没有它读不到任何变化。**推荐 470 kΩ～1 MΩ**，40 kΩ 也能用但只剩几十计数余量（见下面算式） |

> 这颗是**红外光敏管**，正极（长脚/阳极）接 3V3、负极（短脚/阴极）落在 ADC 节点，节点再经电阻到 GND。
> 接好后按读数验：黑暗基线贴着 0、火源靠近能抬高几百到两千多计数才是对的；反之就把两个脚掉头。

- 黑暗下读数应该贴着 0（几十计数以内），红外靠近时明显抬高就是接对了。
- 电阻怎么选：实测这只管子的反向光电流只有 **µA 级**（打火机靠近约 1–2 µA），节点电压 = 电流 × 电阻。
  `_11dB` 档满量程约 3.1 V，1 个计数 ≈ 0.76 mV：**1 MΩ** 上 1.4 µA ≈ 1.4 V ≈ 1800 计数（实测），余量最大；
  **40 kΩ** 只到 56 mV ≈ 70 计数，信号小到快贴住 ADC 噪声。阻值大了噪声也大（高阻 + ADC 采样时间固定），
  但门限是开机按噪声自适应的，所以 1 MΩ 也不会误报。
- GPIO4 只能接 GPIO0–GPIO6（C6 的 ADC1 就这 7 个通道），而且 GPIO2 / GPIO3 已被摇杆占走。

### 判定门限

- 判据是「读数与上电基线的偏移量」，不是绝对门限，所以换电阻、甚至把管子掉个头（读数往反方向走）都不用改代码。
- 两档门限开机自定：`FlameSensor::new` 采 64 次基线，取平均当基线、取峰峰值当噪声，
  **点亮门限 = 噪声 × 4**（夹在 `MIN_ON_DELTA` 40 到 `MAX_ON_DELTA` 3000 之间），**熄灭门限 = 点亮门限 / 2**。
  高阻（1 MΩ）下噪声大、门限自动抬高；小阻（40 kΩ）下信号只有几十计数、门限压到下限也不会卡死。
- 门限之外的消抖：连续 3 拍（15 ms）读数一致才翻转状态。
- 基线在 `FlameSensor::new` 里采 64 次取平均，**上电时别把火源搁在管子旁边**，否则基线被抬高，
  拿走火源反而报 `detected`；**换线、换电阻之后必须复位重新上电**，否则基线还是上一套接线的值。
- 开机打一行 `flame baseline <n> noise=<峰峰> on=<点亮门限> off=<熄灭门限>`，对着它调电阻或门限；
  `raw=` 每 5 秒随状态日志一起打。

### 接不上时看日志

| 症状 | 原因 | 处理 |
|---|---|---|
| `WARN flame baseline <n> sits mid-scale, check diode polarity`，基线落在 500–3500 | 两个脚接反了（正极没接到 3V3），或节点根本没接上 | 掉头：阳极（长脚）去 3V3、阴极（短脚）去 GPIO4 |
| 打火机点火时屏上火苗闪一下 ON 随即回 OUT，`raw=` 平时几乎不动 | 同上：稳态没有信号，只有点火瞬间的强光推得动读数 | 同上，掉头后稳态读数应稳定抬高几百到两千计数 |
| 拆掉管子、只留电阻到 GND，基线仍不接近 0 | 电阻没接到 GPIO4，或电阻另一头没接 GND（ADC 脚悬空时读数是中间值乱跳） | 先查这一段线，再接管子 |
| `raw=` 在中间值上来回晃 ±100 以上 | 节点悬空或面包板接触不良 | 重新插紧管脚与电阻 |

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
[INFO ] flame baseline 12
[INFO ] flame detected raw=1843 base=12
[INFO ] flame out raw=15 base=12
[INFO ] t=5000ms page=4 sel=1 dialog=false flame=false raw=15 frames=3 flush=1120us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 火焰）。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、
长按确定 = 返回上一页；火焰页里按压或长按都是返回。

## 扩展点

- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- 想让火苗大小跟着火势走：`flame::FlameSensor::raw()` 已经给出原始计数，把它喂进 `FLAME_LIT`
  之外的第二个共享单元，`on_draw` 里按计数缩放 `FLAME_ROWS` 的半宽即可。
- 换限流电阻（40 kΩ 换 1 MΩ 会明显变灵敏）不用改代码，门限会随噪声重量。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本，改那边要同步；
  本目录的 `joystick.rs` 比模板多一个 `Joystick::adc()` 借出 ADC1 的方法（火焰传感器与摇杆共用一个 ADC）。
