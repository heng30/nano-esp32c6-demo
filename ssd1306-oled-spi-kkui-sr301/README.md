# ssd1306-oled-spi-kkui-sr301

在 `ssd1306-oled-spi-kkui-template` 的基础上接一颗 **SR301 人体红外感应模块**（PIR，3 脚
`GND` / `VCC` / `OUT`），模板里的波形页换成**人体感应页**：左半屏是同心圆，检测到人时中心实心、
三道波纹一圈圈往外扩；没人（或检测被关掉）时只剩静止的轮廓。右半屏三行是 `DETECT` 开关状态、
`ON` / `OFF`、以及 `HUMAN` / `IDLE` / `-`。

**摇杆按下（确定键）切检测开关**：关掉后主循环不再读传感器、波纹立即停住；长按确定（= 返回）
退回首页。开关状态是全局的，在别的页面待着也照样生效。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 传感器：SR301（PIR，3–12 V 供电；`OUT` 不是数字脚——实测**没人 0 V、有人约 1.8 V**，
  低于 GPIO 的高电平门限（0.75 × 3.3 V ≈ 2.5 V），所以走 ADC 读毫伏再比阈值）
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

### SR301 人体感应模块（3 脚）

| 模块 | 功能 | 接到 | 说明 |
|---|---|---|---|
| GND | 地 | GND | |
| VCC | 供电 | 5V（VBUS） | 手册 3–12 V；接 3V3 是下限边界，接 5 V 更稳 |
| OUT | 模拟电平 | GPIO4（ADC1_CH4） | 没人约 0 V、有人约 1.8 V；阈值 `PRESENT_MV = 900`，读数按毫伏打进日志 |

几点容易踩的坑：

- **`OUT` 别当数字脚读**：这颗模块没有电位器、没有比较器，`OUT` 是传感头直出的模拟电平，
  有人约 1.8 V。1.8 V 落在 GPIO 数字输入的「既非高也非低」区间（低于 2.5 V），
  `pin.level()` 会一直判成低电平，屏上就永远 `IDLE`——所以本示例走 ADC，用毫伏比 `PRESENT_MV`。
- 模块上电后有 **30–60 s 预热期**，这段时间读数会乱跳、屏上可能一直 `HUMAN`。这不是接线问题，
  等一分钟。
- 灵敏度与延时旋钮都没有：这颗模块上只有一根 3 针排线，感应距离（约 3–7 m）与输出保持时间
  是固件/硬件定死的，改不了。想改判定门限就改 `src/sr301.rs` 顶部的 `PRESENT_MV`
  （现在 900 mV，正好落在 0 V 与 1.8 V 中间；日志里 `out=` 那一列就是实时读数）。
- 感应头对着空调出风口、暖气片、阳光直射的窗台都会误触发：PIR 看的是红外热源的**移动**，
  而且它对「静止的人」会逐渐不敏感——这是 PIR 本身的特性，不是接触不良。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] sr301 out 4mV
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] sr301 human 1793mV
[INFO ] sr301 idle 6mV
[INFO ] t=5000ms page=4 sel=0 dialog=false detect=true human=false out=5mV frames=38 flush=1120us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 人体感应）。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下；感应页里**短按确定**切检测开关
（日志 `detect=true/false`），**长按确定**退回首页。

## 接不上时看日志

| 症状 | 原因 | 处理 |
|---|---|---|
| 一直 `human=false`，手在传感器上方挥也没反应 | 模块没预热够、`VCC` 没接、或 `OUT` 接错脚 | 等 60 s；看日志 `out=` 那一列，手在感应范围内挥时它应该从 0 跳到 1.8 V 左右 |
| 日志里 `out=` 有 1.8 V 但屏上还是 `IDLE` | `PRESENT_MV` 被改大了 | 把 `src/sr301.rs` 的 `PRESENT_MV` 调回 900 以下 |
| 一直 `human=true` 不回落 | 还在预热期，或感应头前方有热源 | 等一分钟；挪开暖气/空调出风口 |
| 手都没动就反复 `human` / `idle` | 感应头对着热源（空调、暖气、窗）或供电不稳 | 挪位置；`VCC` 不要和舵机/电机共一个 5 V |
| 屏上 `DETECT ON` 但波纹不动 | 没人（正常） | 挥手触发一次，看日志是否出 `sr301 human` |
| 短按确定没任何反应 | 按键被长按判定吃掉（kk-ui 长按 ≥ 一段时长算返回） | 点一下就松，别按住不放 |

## 扩展点

- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 里报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- 想统计进出次数：在 `src/sr301.rs` 的翻转分支里累加一个计数，再用一个 `Shared` 传给页面。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本，改那边要同步。
