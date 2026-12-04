# ssd1306-oled-spi-kkui-sw-520d

在 `ssd1306-oled-spi-kkui-template` 的基础上接一颗 **SW-520D 震动开关**，模板里的波形页换成
**震动页**：中间一只球，晃起来球在中心周围乱跳、外面一圈圈波纹往外扩、底部强度条跟着变长，
停下来只剩一个静止的实心圆，右侧写着 `VIB` / `QUIET`。主循环每 5 ms 采一次开关电平、
每 100 ms 结算一次震动强度写进 `app::SHAKE_LEVEL`，震动页在强度或动画格变了时才重画，
所以屏上的动静和手上的力气是同步的。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 传感器：SW-520D（**两个脚**的滚珠开关，无极性、无供电），一脚接 GND、一脚接 GPIO4（内部上拉），
  纯数字输入，手册在 `doc/sw-520d.pdf`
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

### 震动开关（SW-520D，两个脚）

| 开关脚 | 接到 | 说明 |
|---|---|---|
| 任一脚 | GND | 开关是干接点，没有极性 |
| 另一脚 | GPIO4 | 数字输入，**必须开内部上拉**，开关只对地闭合 |
| — | 不需要电阻、不需要供电 | 纯机械滚珠开关 |

摆位比接线更容易踩坑：

- 有引线（镀金引脚）的那一端是**导通触发端**，无引线的一端是开路端。手册写的是：触发端低于水平
  面 15° 以上时静止即导通；无引线端朝下时**晃动极难触发**。所以把有引线的那端朝下、或者平放，
  灵敏度最好；反过来装只会在剧烈敲击时偶尔导通。
- 开关水平放置时最容易晃出脉冲，这也是本例推荐的装法。
- 除了震动，缓慢翻转本身也会让状态在导通/断开之间变一次，所以「把板子慢慢歪一下」只出 1 个边沿、
  强度上不去，这是刻意的：强度算的是**边沿密度**，不是电平。

### 强度怎么算

- 主循环 5 ms 一拍，每 20 拍（100 ms）结算一个窗口：数这一个窗口里电平翻了几次边沿。
- `边沿数 / 12` 就是本窗口的强度百分比（12 次封顶，相当于 120 Hz 的抖动），
  再和「上一次强度按 15 衰减」取大：手停下后强度不会立刻归零，而是约 0.7 s 平滑回零，
  屏上的球与波纹也一样慢慢平息。
- 判据是边沿密度而不是电平高低，所以**开关装反、或者静止时正好处在导通状态，都不用改代码**：
  静止恒高、静止恒低都是 `QUIET`。
- 只有跨过 `ACTIVE_LEVEL = 20` 时才打一行日志，晃的时候不会刷屏；参数都在 `src/shake.rs` 顶部。

### 接不上时看日志

| 症状 | 原因 | 处理 |
|---|---|---|
| 开机 `shake sensor idle level low`，怎么晃都是 `level=0` | 开关静止在导通状态（触发端朝下），而且晃动没让它断开过 | 正常现象，直接把板子晃起来；若真的纹丝不动，查这两根线是否接到 GPIO4/GND |
| 晃动时日志里 `level=` 一直是 0 | 无引线端朝下（手册里的「极不易触发」摆法），或 GPIO4 上拉没开 | 把有引线的一端朝下或平放 |
| 什么都不做也偶尔报 `active` | 桌面在震（风扇、音箱）、或线太松在晃 | 换个稳的台面，或者把 `SATURATE_EDGES` 调大 |
| 一动就跳到 100 再秒掉 | 手感一下太猛，边沿数一个窗口就封顶 | 正常，强度条本来就是「这一下多猛」而不是位移 |
| 反过来只显示 `QUIET` / 球不动，但日志里 `idle level` 在高低之间乱跳 | 开关那端没接 GND（引脚悬空、内部上拉把它拉成随机噪声） | 先查 GND 那根线 |

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] shake sensor idle level high
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] keys=08 x=-1000 y=0 raw_x=4081 raw_y=3830
[INFO ] shake active level=50 edges=6
[INFO ] shake quiet level=35 edges=0
[INFO ] t=5000ms page=4 sel=0 dialog=false level=0 frames=38 flush=1120us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 震动）。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、
长按确定 = 返回上一页；震动页里按压或长按都是返回（进页面后晃板子就行，不用按键）。

## 扩展点

- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 里报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- 想按方向而不是强度画：把 `ShakeSensor::read()` 换成返回最近一次边沿的方向
  （`pin.is_high()` 的跳变方向），球就能朝晃的方向偏，而不是绕圈乱跳。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本，改那边要同步。
