# ssd1306-oled-spi-kkui-hc-sr04

SSD1306 128×64 OLED（7 针 SPI）+ B103267 摇杆 + **HC-SR04 超声测距**：进「测距」页后
每 200 ms 打一次 10 µs 触发脉冲、量一次 ECHO 宽度，按手册的 `µs / 58 = cm` 换成厘米，
屏上画声波从发射端打到目标墙再回来的动画，目标墙的横坐标跟着读数走。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，
  128×64 的 1 bit 帧缓冲（1024 字节）整块递交
- 测距：TRIG 输出 + ECHO 输入，忙等读电平（单核 160 MHz 下轮询抖动远小于模块误差），
  读数写在 `src/sonar.rs` 的 `VIEW` 共享单元里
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

4 针 I2C 模块（只有 GND/VCC/SCL/SDA）不能用：本示例走 SPI，模块必须能把 DC 引出来。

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
- 回中基准开机采 32 次取平均；死区与归一化参数见 `src/joystick.rs` 顶部常量。

### HC-SR04（4 针模块，引脚顺序 `GND VCC TRIG ECHO`）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| VCC | 供电，**手册要求 5 V** | 5V（板子的 VBUS/5V 脚） |
| TRIG | 触发输入，10 µs 高脉冲 | GPIO22 |
| ECHO | 回波输出，高电平宽度正比于距离 | GPIO23，**经分压** |

- **ECHO 是 5 V 输出，不能直连 GPIO**：串 1 kΩ 到 GPIO23、GPIO23 再串 2 kΩ 到 GND，
  分压后约 3.3 V。省掉这一步是在赌 C6 的 IO 耐压，别赌。
- VCC 接 3.3 V 也能跑（多数克隆板可以），但量程和稳定性按 5 V 标的，优先给 5 V。
- 软件给 ECHO 开了内部下拉：分压断开或线没插时读成常低，页面直接打 `NO ECHO`。
- 目标面要平整且不小于 0.5 m²（手册原话），斜放的板子/布面会让回波散掉。
- 两次触发至少隔 60 ms，这里取 200 ms；测量周期见 `src/main.rs` 的 `MEASURE_INTERVAL_MS`。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3824 y=3824
[INFO ] echo line high: pull-up=true pull-down=false
[INFO ] sonar 16cm 937us rise=2228us echo=true
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] sonar 10cm 604us rise=2227us echo=true
[INFO ] sonar 0cm 26800us rise=0us echo=false
[INFO ] event 1
[INFO ] t=5000ms page=1 sel=0 dialog=false frames=104 flush=1120us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 测距）。首页三个入口
「测距 / 设置 / 关于」，测距排第一，开机默认就选中它。摇杆方向键移动光标、按压 = 确定、
长按确定 = 返回上一页；测距页里按确定或返回都直接退回首页。

## 接不上时看日志

开机先量一次，之后在测距页里每 200 ms 一行。`echo=false` 时紧跟一行 `WARN` 说明卡在哪：

| 日志 | 含义 |
|---|---|
| `sonar no echo: echo never went high` | ECHO 一直没起来：TRIG 没到模块、模块没供电、或 ECHO 线没接 |
| `sonar no echo: echo stuck high` | ECHO 拉高后一直不落：面前没东西（超出 4 m）或有持续反射面 |
| `sonar no echo: echo pulse too short` | 回波短于 2 cm 的宽度，基本是把模块贴在目标上 |
| `sonar no echo: out of range` | 宽度超过 4 m，同上按超量程处理 |

`rise=` 是触发到 ECHO 起跳的时延，手上这块模块实测**恒定 2226–2230 µs**（模块自己的启动延时，
不随距离变），所以它只用来判断 ECHO 到底是「没来」还是「来了但宽度不对」；真正算距离的只有 `us`。
`us` 应该跟着目标走：实测 4 cm→281 µs、10 cm→604 µs、16 cm→957 µs，除以 58 就是厘米。
两者都不动、`us` 一直卡在 200–250 µs 才是串扰或目标贴在模块脸上。

`echo line high: pull-up=… pull-down=…` 是 GPIO23 的上电自检：上拉读成高、下拉读成低说明这根线
**什么都没接**（杜邦线没插、分压没焊、或接到别的脚去），这时后面的 `echo never went high` 就是必然的。
两次都读低说明线是通的（模块或分压把它拉住了）。

## 屏上的东西

| 位置 | 内容 |
|---|---|
| 左上 | `HC-SR04` |
| 右上 | 距离，单位 cm；没回波时是 `---` |
| 中间 | 声波基线、左边发射端圆点、右边目标墙（实线）、往返的脉冲块 |
| 左下 | `ECHO OK` / `NO ECHO` |
| 右下 | ECHO 高电平宽度（µs） |

目标墙的横坐标按 `0..200 cm` 线性映射到 `x = 10..122`，超过 200 cm 的墙都贴右边缘；
没回波时右边缘画成点线。改量程改 `src/app.rs` 的 `SCALE_CM`。

## 度量精度

- 手册标称 3 mm，但 `µs / 58` 这一步就只剩 1.7 cm 的分辨率；要更细就改成
  `µs * 100 / 583` 出毫米（`src/sonar.rs` 的 `US_PER_CM`）。
- 声速随温度变（343 m/s 是 20 °C 的值），室温偏差十几度时同一个距离会差 1 %–2 %；
  想补偿要额外挂一个温度传感器。
- 读数会跳 ±1 cm，属正常回声抖动；抓地板的斜射回波会比真距离长。

## 扩展点

- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- 换输入：`main` 只依赖 `joystick.keys()` 返回的按键位掩码，换成按键或编码器只改这一处。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/` 同名文件的副本，
  改那边要同步。
