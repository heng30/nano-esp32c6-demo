# ssd1306-oled-spi-kkui-rain

在 `ssd1306-oled-spi-kkui-template` 的基础上接一颗 **雨滴传感器模块（GND / VCC / DO / AO）**，
模板里的波形页换成 **雨量页**：屏上是一屏落雨动画 + 一条雨量条，右上角 `WET` / `DRY` 是模块
比较器（DO）的判断结果。主循环每拍读一次 AO 折成 0–100 %，水珠按雨量变多、变快；摇杆确定键 /
长按确定退回首页。

> 雨量传感器的 AO 是**慢慢变**的量（水滴停留在梳齿上、蒸发），画滚动波形基本是一条直线，
> 所以这里画的是雨量条 + 落雨动画，不是示波器。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 采样：AO 走 ADC1_CH4（GPIO4）+ 校准曲线读毫伏，见 `src/rain.rs`；DO 是模块自己的比较器输出
  （内部上拉），只当「有没有超过电位器阈值」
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

### 雨滴传感器模块（LM393 比较器 + 梳齿感应板，四针 `GND VCC DO AO`）

| 模块 | 接到 | 说明 |
|------|------|------|
| GND | GND | 控制板与感应板都接地（感应板那两根线按模块丝印接控制板） |
| VCC | 3V3 | **不要接 5 V**：AO 跟着 VCC 走，5 V 时干态读数顶到 5 V 超 ADC 量程，DO 也会被拉到 5 V 超 GPIO 耐压 |
| AO | GPIO4（ADC1_CH4） | 模拟输出，**干时接近 VCC、越湿越低**，靠分压随梳齿间电阻变化 |
| DO | GPIO5（内部上拉） | 数字输出，模块上的蓝色电位器调阈值 |

- C6 只有 GPIO0–GPIO6 是 ADC1 通道，摇杆已经占了 GPIO2/GPIO3，所以 AO 用 GPIO4。
- DO 用内部上拉：比较器是开集输出，不接上拉时会悬空、读到假触发。
- DO 极性由模块决定（有的「湿了拉低」、有的「湿了拉高」）。默认按 **高 = 超过阈值** 判，
  实测反着来就把 `src/rain.rs` 里的 `DO_ACTIVE_HIGH` 改成 `false`。
- 电位器逆时针拧到底 = 阈值最高（几乎不触发），顺时针拧则沾一点水就翻转；DO 只影响屏上那行
  `WET` / `DRY`，**不影响雨量百分比**。
- 感应板别一直泡在水里：梳齿之间长期直流偏置会电解腐蚀，测完擦干。

## 雨量怎么来的

`src/rain.rs` 每拍 `read_oneshot` 一次 AO（约 20 µs），毫伏数按两根常量线性折成百分比：

```text
percent = (DRY_MV - mV) * 100 / (DRY_MV - WET_MV)   夹在 0–100
```

- `DRY_MV = 3000`（梳齿干燥）、`WET_MV = 300`（连成一片水膜）；换模块或换供电后按实测改这两个常量，
  别指望一套标定通吃。
- 百分比再过一级 1/4 的一阶低通，水珠断续滴落时条不会来回跳。
- 开机自检：读 16 次取平均并打一行 `rain ao …mV`；`< 50 mV` 打 WARN 提示 AO 没接上或者梳齿已经
  泡在水里。

页面动画由 `on_tick` 决定：`now` 除以「一格耗时」得到水珠落到第几格（干 200 ms/格、满湿 50 ms/格，
8 格铺满 24 px 的水珠区），水滴数量按雨量从 1 涨到 5；雨量、DO 状态、动画格三项任一变化才要一帧。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] rain ao 2980mV do=low wet=0%
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] rain do over threshold
[INFO ] t=5000ms page=4 sel=0 dialog=false wet=true rain=63% ao=912mV frames=214 flush=1090us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 雨量）。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、
长按确定 = 返回上一页；雨量页里按下就是退出。

## 扩展点

- 想要「多久没下雨就报警」：在 `src/rain.rs` 里记下最后一次 `percent` 跨过某个门限的时刻，
  主循环拿 `Instant` 差出来交给页面画倒计时。
- 想让阳光直射导致的缓慢漂移不影响读数：把 `DRY_MV` 换成一个上电时采到的、之后只允许缓慢下降的基线。
- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 报校验错误）。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本，改那边要同步；
  本目录的 `joystick.rs` 比模板多一个 `Joystick::adc()` 借出 ADC1 的方法（雨滴传感器与摇杆共用一个 ADC）。
