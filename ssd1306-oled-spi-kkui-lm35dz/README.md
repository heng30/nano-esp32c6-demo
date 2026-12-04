# ssd1306-oled-spi-kkui-lm35dz

在 `ssd1306-oled-spi-kkui-template` 的基础上接一颗 **LM35DZ 模拟温度传感器**，模板里的波形页
换成 **温度页**：左边一根温度计（水银柱按读数升降、右侧 0/25/50/75/100 °C 五道刻度），
右边是当前温度与进页面以来的最小 / 最大值。主循环每拍采一次 ADC 写进 `app::TEMP_DECI`，
温度页 `on_tick` 发现数值变了才重画，所以柱子与数字永远跟传感器同步。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 传感器：LM35DZ（TO-92 三脚，D 档）10 mV/°C、0 mV = 0 °C，走 ADC1_CH4（GPIO4），
  用 esp-hal 的校准曲线读成毫伏，见 `src/lm35.rs`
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

### LM35DZ（TO-92，平面朝自己，脚朝下，从左到右 1-2-3）

| 脚 | 手册名 | 接到 | 说明 |
|---|---|---|---|
| 1 | +Vs | **5V** | 手册下限 4 V，接 3V3 会超出手册范围、读数不作保证 |
| 2 | Vout | GPIO4（ADC1_CH4） | 10 mV/°C，5 V 供电时最高 1.5 V，进 3.3 V 的 GPIO 安全 |
| 3 | GND | GND | |

- 买到的如果是带丝印的三针模块板（`VCC` / `GND` / `OUT`），按丝印接，`VCC` 同样给 5 V；
  模块自带的滤波电容不影响读数，但要是板上串了分压电阻，换算系数就得跟着改。
- C6 只有 GPIO0–GPIO6 是 ADC1 通道，摇杆已经占了 GPIO2/GPIO3，这里用 GPIO4。
- 空心脚不要接错：`+Vs` 与 `GND` 反接会让管子发烫且读数恒为 0。
- 手册在 [`doc/`](doc/README.md)（TI 原版 LM35 系列数据手册）。

## 读数怎么来的

LM35DZ 输出与摄氏温度成正比，比例正好 **10 mV/°C**、0 °C 时 0 mV，所以
「0.1 °C」与「1 mV」是同一个数：`src/lm35.rs` 内部一律用 0.1 °C 计价，屏上除以 10 显示。
`enable_pin_with_cal::<_, AdcCalCurve<_>>` 会按片内 eFuse 的校准值把 12 bit 计数换算成毫伏，
不用自己凑满量程；衰减档选 `_6dB`（约 1750 mV 满量程，够到 175 °C），`_11dB` 的 3 V 量程
会把分辨率白白摊薄。

每拍做一次一阶低通（新值占 1/4），否则末位数字一直在跳；跟随速度约 40 ms，看看室温足够了。
温度页的刻度只画到 100 °C，读数超出就顶在管子两端。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] lm35 291mV
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] t=5000ms page=1 sel=0 dialog=false temp=254mv=254deci frames=4 flush=1120us
```

`lm35 291mV` 就是 29.1 °C（这行报毫伏而不是温度：低通还在从 0 往上爬，第一拍的温度不准）。
两种 WARN 的含义：

| 日志 | 含义 |
|---|---|
| `lm35 reads 0mV, check Vout->GPIO4 / GND / Vs->5V` | 读数贴地：Vout 没接上、`+Vs` 没上电，或管脚接反 |
| `lm35 reads 17xxmV, above the 6dB range` | 顶到 `_6dB` 的上限，读数不可信（通常是接错电源轨） |

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 温度）。摇杆方向键：上下移动
光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、长按确定 = 返回上一页。

## 精度说明

- 手册标 LM35DZ 在 25 °C 处 ±1.0 °C（LM35A 才是 ±0.5 °C，丝印带 `A` 的才是那一档）。
- 5 V 供电、25 °C 时管子自热约 0.08 °C（静止空气），贴着热源测空气温度仍然准。
- 屏上只显示一位小数，别拿它当实验室温度计。

## 扩展点

- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- 换传感器（DHT11、DS18B20）：只需让 `src/lm35.rs` 的 `read` 仍然返回 0.1 °C，
  `main` 里那两行和温度页都不用动。
- `src/display.rs` 是 `ssd1306-oled-spi-kkui/src/display.rs` 的副本，
  `src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/joystick.rs` 的副本（多了个
  `adc()` 借出口），改那两边要同步。
