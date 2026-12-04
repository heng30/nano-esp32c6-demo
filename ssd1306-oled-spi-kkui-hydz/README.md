# ssd1306-oled-spi-kkui-hydz

在 `ssd1306-oled-spi-kkui-template` 的基础上接一只 **HYDZ HYT-1205 有源蜂鸣器**，
模板里的波形页换成**蜂鸣页**：中间一只喇叭（响的时候壳体变实心、右侧冒出一对声波），
左下角写着 `PLAYING` / `PAUSED`。主循环按 `app::tone_on` 的节拍开关蜂鸣器并把
「这一拍响不响」写进 `app::BUZZ_ON`，蜂鸣页在 `on_tick` 里发现状态变了才重画，
所以屏上的喇叭与声波跟耳朵听到的完全同步。

**进入蜂鸣页默认是停止状态，按确定键开播、再按一次暂停，长按确定（= 返回）退回首页。**
`on_enter` 里会把 `BUZZ_PLAYING` 清成 `false`，所以每次进页面都是静音的，不会一进去就吵。
有源蜂鸣器内部自带振荡器，音高锁在 2.5±0.3 kHz、频率改不了，所以屏上不画音阶，
只画喇叭和声波：听到的就是 140 ms 响 + 70 ms 停的节拍。想要真音阶得换**无源**蜂鸣器 + LEDC PWM 变频。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`（`cjk-fonts` + `anim-icons`）；画布就是屏的 GDDRAM，1024 字节整块递交
- 蜂鸣器：HYDZ HYT-1205（5 V 额定、3~7 V、2.5±0.3 kHz、≤30 mA、85 dB@10 cm），
  手册在 `doc/hyt-1205.pdf`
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

### 蜂鸣器（HYT-1205，裸管两脚，直挂 GPIO）

| 蜂鸣器脚 | 接到 | 说明 |
|---|---|---|
| **正极**（长脚 / `+` 丝印那边） | 3V3 | 手册额定 5 V、工作 3~7 V；3V3 也在范围内，只是声压低一点 |
| **负极**（短脚） | GPIO6 | GPIO 拉低才灌电流、蜂鸣器响；上电先拉高所以不会一开机就叫 |

- **低电平响**：蜂鸣器串在 3V3 与 GPIO 之间，GPIO 当低边开关，所以 `main` 里上电写
  `Level::High`、响的时候 `set_low()`。
- 两脚都**没有极性标识**（内部是电磁式 + 驱动线路），接反了照响，只是手册写明正极接电源；
  装反也测不出区别，不用管方向。
- shortcut: 手册额定电流 ≤30 mA，C6 单个 IO 的推荐驱动只有 20 mA 量级，直挂是拿 IO 当开关管用。
  现在这套 140 ms 响 + 70 ms 停的短鸣没问题，但别让它长时间连续响；要长鸣就在
  GPIO6 与负极之间串一个 S8050（`GPIO6 → 1 kΩ → 基极`、`蜂鸣器负极 → 集电极`、`发射极 → GND`），
  代码改成高电平响（`Level::Low` / `set_low()` 与 `set_high()` 对调）。
- GPIO6 是随便挑的空脚：屏占了 10/11/18/19/20，摇杆占了 2/3/21，剩下的 0/1/4/5 里
  4 和 5 是 strapping 脚（上电时不能拉高），8/9 是启动模式与板载 WS2812B，所以取 GPIO6。
- 想让声音更响：把正极那端接 **5V**（手册 3~7 V 都行），GPIO 侧不用改。

### 节拍参数

参数都在 `src/app.rs` 顶部：

| 常量 | 值 | 含义 |
|---|---|---|
| `TONE_ON_MS` | 140 | 每个周期响多久 |
| `TONE_GAP_MS` | 70 | 每个周期停多久 |

一个完整周期 = 140 + 70 = 210 ms，即屏上那对声波每秒冒大约 4.8 次。
能响多久、停多久都由 GPIO6 的开合决定；音高由蜂鸣器自己定，软件改不了。

### 播放状态

| 共享单元 | 谁写 | 含义 |
|---|---|---|
| `BUZZ_PLAYING` | 蜂鸣页的 `on_input`（确定键翻转） | 是否播放；暂停时累计播放时间不再推进 |
| `BUZZ_ON` | 主循环 | 这一拍是否真的在响，蜂鸣页据此画实心声波 |

`main` 每拍算 `active = playing && page_slot(...) == BUZZ_SLOT`：只有停在蜂鸣页（`page=4`）
且没暂停时才给 GPIO6 上电，别的页面一直断电，免得在菜单里滴滴叫。
暂停再恢复时从停下的那一拍继续，不会重新从头数。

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
[INFO ] t=5000ms page=4 sel=0 dialog=false play=true buzz=true frames=38 flush=1120us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 蜂鸣）；
`play=` 是播放状态、`buzz=` 是这一拍是否在响。
摇杆方向键：上下移动光标、左右由 kk-ui 在分发前折成上下、按压 = 确定、
长按确定 = 返回上一页；蜂鸣页里**按压 = 播放 / 暂停**，长按才是返回。

## 接不上时看日志

| 症状 | 原因 | 处理 |
|---|---|---|
| 屏上声波在冒但完全没声音 | 两脚都接到 3V3 或都接到 GPIO，或者蜂鸣器坏了 | 先用 3V3 与 GND 直接碰蜂鸣器两脚（一秒以内）听有没有 2.5 kHz 的响 |
| 一直响不停 | GPIO6 那根线被短到 GND | 拔掉负极那根线，声音应立刻停 |
| 声音很轻、沙哑 | 正极接的是 3V3，且 GPIO 灌电流不够（线太长、接触不良） | 换 5V 供电；别用 4.7 kΩ 串在负极上（那是给三极管基极用的） |
| 屏上一直 `PAUSED`、按确定也不变 | 摇杆 SW（GPIO21）没接通，确定键根本按不到 | 看日志 `keys=` 里有没有 `10`（`KEY_OK` 位） |

## 扩展点

- 换真音阶：把有源蜂鸣器换成**无源**的，GPIO6 从 `Output` 改成 `esp_hal::ledc` 的 PWM 通道，
  按十二平均律的频率改 `duty`/`freq`，屏上这套喇叭 / 声波不用动。
- 加页面：在 `src/app.rs` 里写一个 `static ROUTE_XXX: PageRoute`，把表项挂到首页或菜单，
  再登记进 `APP.routes`（漏登记会在 `ui.init()` 里报校验错误）。
- 自绘页：实现 `CustomPageHandler`，`on_draw` 里必须按 `x_offset` 平移坐标、按
  `clip_x` / `clip_width` 调 `frame.set_clip`，画完 `reset_clip`；转场时整页会被横向平移。
- `src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/src/` 的副本，改那边要同步。
