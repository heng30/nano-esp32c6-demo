# ssd1306-oled-spi-kkui-tone

在 `ssd1306-oled-spi-kkui-template` 的基础上接一只**无源蜂鸣器**，模板里的波形页换成
**音调页**：左边一只圆形蜂鸣器（响的时候膜片实心、右侧冒两层声波），右边是
`TONE` / 音名 / 频率 / `PLAYING`|`PAUSED`。

无源蜂鸣器没有内部振荡器，音高完全由外部方波决定，所以这里用 **LEDC** 在 GPIO6 上出
50% 占空比的方波，按十二平均律换频率：C4(262 Hz) 起一个八度、升上去再降回来，每个半音
响 220 ms、停 60 ms。主循环把「这一拍响不响、响第几个半音」写进
`app::TONE_ON` / `app::TONE_NOTE`，音调页在 `on_tick` 里发现状态变了才重画，
所以屏上的音名、膜片振动和耳朵听到的是同一拍。

**进入音调页默认是停止状态，按确定键开播、再按一次暂停，长按确定（= 返回）退回首页。**
`on_enter` 里会把 `TONE_PLAYING` 清成 `false`，所以每次进页面都是静音的。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 发声：LEDC 低速定时器 0 + 通道 0，10 bit 占空比分辨率，APB 时钟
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

### 无源蜂鸣器（裸管两脚，直挂 GPIO6）

| 蜂鸣器脚 | 接到 | 说明 |
|---|---|---|
| **正极**（长脚 / `+` 丝印那边） | 3V3 | 手册额定 5 V、工作 3~7 V；3V3 也能响，声压小一点 |
| **负极**（短脚） | GPIO6 | LEDC 出方波；不响时恒高，两端没电压差，不灌电流 |

- **无源（passive）才有音高**：内部没有振荡器，给直流只会「哒」一声，必须靠方波；
  反过来有源（active）蜂鸣器内部自带振荡器，音高锁死在 2.5 kHz 左右，换个型号之前别把代码搬过去。
- 50% 占空比的方波对极性不敏感，正负极接反了也照样响，只是手册要求正极接电源。
- shortcut: 无源蜂鸣器额定电流也是 20–30 mA 量级，而 C6 单个 IO 的推荐驱动只有 20 mA 上下，
  直挂只适合这种 220 ms 一段的短鸣；要长鸣就在 GPIO6 与负极之间串一个 S8050
  （`GPIO6 → 1 kΩ → 基极`、`蜂鸣器负极 → 集电极`、`发射极 → GND`），代码不用改。
- GPIO6 是随便挑的空脚：屏占了 10/11/18/19/20，摇杆占了 2/3/21，剩下的 0/1/4/5 里
  4 和 5 是 strapping 脚（上电时不能拉高），8/9 是启动模式与板载 WS2812B，所以取 GPIO6。

### 音阶参数

参数都在 `src/app.rs` 顶部：

| 常量 | 值 | 含义 |
|---|---|---|
| `NOTE_ON_MS` | 220 | 一个半音响多久 |
| `NOTE_GAP_MS` | 60 | 两个半音之间停多久 |
| `SEMITONE_COUNT` | 12 | 一个八度的半音数 |
| `NOTE_HZ` | 262…494 | 十二平均律频率，C4 起一个八度 |

一个完整周期 = 220 + 60 = 280 ms，12 个半音升上去、再 12 个降回来，共 6.72 s 一轮。

### 怎么换音：改分频，不改定时器配置

LEDC 的通道在 `configure` 时拿走定时器的**不可变**引用（`Config { timer: &timer }`），
之后再想 `timer.configure(...)` 就借不到 `&mut`。所以只在开机配一次音高，每次换音走
`TimerHW::configure_hw(divisor)` + `update_hw()`，两者都只要 `&self`：

```text
divisor = (时钟源 Hz << 8) / 目标频率 / 2^占空比位数
```

C6 的 APB 实测 40 MHz（日志 `ledc ready src=40000000Hz`），所以分频就是 `10 000 000 / f`，
C4–B4 落在 20 200～38 200 之间，都在 LEDC 允许的 256～262 143 区间内；
分频是 Q8.8 定点，相对误差约 `1/(分频×256)`（十万分之一量级），听不出偏差。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ledc ready src=40000000Hz precision=1024
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=3908 y=3909
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] t=5000ms page=4 sel=0 dialog=false play=true on=true note=3 frames=44 flush=1108us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 音调）；
`play=` 是播放状态、`on=` 是这一拍是否在响、`note=` 是这一拍的半音下标（0 = C4、9 = A4）。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、
长按确定 = 返回上一页；音调页里**按压 = 播放 / 暂停**，长按才是返回。

## 接不上时看日志

| 症状 | 原因 | 处理 |
|---|---|---|
| 屏上膜片在跳但完全没声音 | 蜂鸣器是**有源**的（音高固定，方波也只会出一个音），或两脚接在同一个电位上 | 拿 3V3 碰两脚只「哒」一声就是无源；确认负极接的是 GPIO6、正极接 3V3 |
| 只有一个音高、音名却一直在变 | 同上，有源蜂鸣器不会跟着频率走 | 换成无源蜂鸣器 |
| 声音很小、沙哑 | 3V3 供电 + 直挂 IO，电流不够 | 正极改接 5V，或串三极管 |
| 一直响不停 | GPIO6 被短到 GND | 拔掉负极那根线，声音应立刻停 |
| 屏上一直 `PAUSED`、按确定也不变 | 摇杆 SW（GPIO21）没接通，确定键按不到 | 看日志 `keys=` 里有没有 `04`（`KEY_OK` 位） |

## 扩展点

- 换曲子：把 `tone_step` 换成查一张 `[(音名下标, 时长 ms); N]` 的旋律表，`main` 那边不用动。
- 换音量：`SOUND_DUTY_PCT` 改成 30 之类的声音会小一点（方波占空比不改频率）。
- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 里报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本，改那边要同步。
