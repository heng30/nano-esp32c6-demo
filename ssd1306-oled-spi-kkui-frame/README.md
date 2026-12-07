
> 已从 YG1006 光敏二极管 + ADC 改成 3 脚数字模块（`GND` / `VCC` / `DO` + 3362 微调电位器），改完尚未烧录实测。

# ssd1306-oled-spi-kkui-frame

在 `ssd1306-oled-spi-kkui-template` 的基础上接一个**火焰传感器**，模板里的波形页换成 **火焰页**：
屏上画一只火苗，传感器看到火苗时实心、没有火苗时只剩轮廓，右侧写着 `ON` / `OUT`。
传感器在 `src/flame.rs` 里自带消抖，主循环每拍把状态写进 `app::FLAME_LIT`，
火焰页在 `on_tick` 里发现状态变了才重画，所以屏和真实的火焰永远同步。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 传感器：3 脚数字模块（板载比较器 + 3362 微调电位器），`DO` 直接出高低电平，固件只读电平 + 消抖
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

### 火焰传感器（3 脚数字模块，带 3362 微调电位器）

| 模块丝印 | 接到 | 说明 |
|---|---|---|
| GND | GND | |
| VCC | 3V3 | **接 3V3**：模块 5 V 供电时 `DO` 会推到 5 V，超 C6 的 IO 耐压 |
| DO | GPIO4 | 数字输出，内部上拉兜底（模块没接时读到稳定的「无火」） |

模块板上是「光敏管 → 比较器 → `DO`」，**门限完全由 3362 电位器定**，固件里没有门限可调。

- 调灵敏度：没有火源时 `DO` 应为高（屏上 `OUT`），把火源靠近后转电位器，转到 `DO` 刚好翻低（屏上 `ON`）为止，
  再往回调一点点留余量，免得日光灯、白炽灯也把它点着。
- 极性：`src/flame.rs` 顶部 `ACTIVE_LEVEL` 默认 `Level::Low`（有火拉低）；接的模块若反过来，改这一个常量。
  开机日志 `flame do active=<bool>` 是拿当前电平对 `ACTIVE_LEVEL` 比的，没有火源时应当是 `false`。
- GPIO4 只是普通数字输入，不再占 ADC，摇杆的 ADC1 归自己独占。

### 判定

- 只有「电平 + 消抖」：连续 3 拍（15 ms）读数一致才翻转状态，状态翻转时打一行 `flame detected` / `flame out`。
- 迟滞、基线、噪声自适应全部在硬件里（比较器 + 电位器），换模块、换灵敏度都不用改代码。

### 接不上时看日志

| 症状 | 原因 | 处理 |
|---|---|---|
| 开机 `flame do active=true`，没有火源却一直报 `ON` | 电位器拧过头（门限太低），或 `DO` 短路到地 | 逆时针（多数模块）退回门限，直到没有火源时 `active=false` |
| 火凑上去也不翻，屏永远是 `OUT` | 电位器门限太高，或 `DO` 没接到 GPIO4（内部上拉让它恒高） | 先把电位器拧到另一头试，再查 `DO` 这根线 |
| 屏上一闪一闪 | 火源在门限附近抖动 | 把门限再拉开一点，或离火源近一点 |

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
[INFO ] flame do active=false (trimmer sets the threshold, swap ACTIVE_LEVEL if inverted)
[INFO ] flame detected
[INFO ] flame out
[INFO ] t=5000ms page=4 sel=1 dialog=false flame=false frames=3 flush=1120us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 火焰）。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、
长按确定 = 返回上一页；火焰页里按压或长按都是返回。

## 扩展点

- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- 想让火苗跟着火势变：数字模块只给「有/没有」，要做大小得换回模拟量——模块若带 `AO` 脚，
  把它接到 GPIO4 走 ADC 并按读数缩放 `FLAME_ROWS` 的半宽。
- 灵敏度全部在电位器上，换模块或调门限都不用改代码。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本，改那边要同步。
