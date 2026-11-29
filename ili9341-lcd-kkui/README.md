# ili9341-kkui-demo

把 `kk-ui-rs 0.5`（[KK_UI](https://gitee.com/keysking/kk_ui) 的 Rust 移植）跑在野火 2.8 寸
ILI9341 屏上，内容是官方标准 Demo 的原样移植：首页图标选择器、设置菜单、数据监测、波形 /
数学 / 图标 / 控件 / 动图 / 运行时六个自绘页、组件与取值控件演示、关于设备，以及整数 /
开关 / 单行文本编辑器、确认框、消息框、Toast 与加载弹窗。中英双语可切，设置项写进模拟
flash，没人按键盘时 `Autoplay` 自己走遍每个页面。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ili9341 0.6`（`graphics` 特性）+ `embedded-graphics-core`，8080-16 位并口
  由本目录的 `display.rs` 打时序
- UI：`kk-ui-rs 0.5`（crates.io，只依赖 `core`，开 `cjk-fonts` 与 `anim-icons`，动图只编
  进被引用的 32×32 图标），画布尺寸由本例子给定：160×120 的
  1 bit 画布**放大 2 倍铺满** 320×240 的屏，黑底白字。菜单因此能显示 6 行，首页图标组
  与弹窗按画布高度垂直居中；换成别的画布只改 `CANVAS_WIDTH`/`CANVAS_HEIGHT`（行高仍 16 px）
- 刷新：`display::blit_canvas` 每条逻辑行展开成物理行后整行递交，全屏一次约 34 ms（≈29 fps
  上限），日志里每 5 秒打印一次 `blit=` 平均值
- 日志：`defmt` over RTT（不是串口）

## 接线

### 数据总线

| 屏 | C6 | 屏 | C6 |
|----|----|----|----|
| D0 | GPIO0 | D8 | GPIO8 |
| D1 | GPIO1 | D9 | GPIO10 |
| D2 | GPIO2 | D10 | GPIO11 |
| D3 | GPIO3 | D11 | GPIO18 |
| D4 | GPIO4 | D12 | GPIO19 |
| D5 | GPIO5 | D13 | GPIO20 |
| D6 | GPIO6 | D14 | GPIO21 |
| D7 | GPIO7 | D15 | GPIO22 |

数组下标和位序一一对应：`data[0]` = D0，`data[15]` = D15。

### 控制线

| 屏丝印 | C6 | 说明 |
|--------|----|------|
| **RS** / DC | GPIO15 | 寄存器选择，低=命令，高=数据 |
| WR | GPIO23 | 写脉冲，上升沿锁存 |
| RST | 板子 RST 排针 | 与 C6 的 EN 共复位；也可拉 3V3 靠上电复位 |

### 屏侧固定电平

| 屏丝印 | 接到 | 说明 |
|--------|------|------|
| CS | GND | 常选中 |
| RD | 3V3 | 只写不读（RD 低有效） |
| LCD_BK / BL | **GND** | 背光**低电平点亮**，接 3V3 会黑屏 |
| GND / VCC | GND / 3V3 | |

### 按键

板载 **BOOT** 键（GPIO9，内部弱上拉，按下为低）：

| 操作 | 含义 |
|------|------|
| 短按（不足 700 ms） | `确定` |
| 按住超过 700 ms | `向下` |

没有第三个键：没人操作时 `app::Autoplay` 每 500 ms 按当前界面状态注入一次按键
（见 `src/app/autoplay.rs`），界面会自己走遍各页与各类弹窗。

## 运行

```bash
cargo run --release
```

`release` 是必须的：dev 构建慢一到多个数量级，8080 写时序会撑不住。

RTT 日志正常时是这样：

```text
[INFO ] ili9341 ready 320x240
[INFO ] kk_ui init: ok
[INFO ] first frame flushed
[INFO ] t=5004ms page=1 frames=19
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 数据监测、4 波形、5 关于设备、
6 组件演示、7 取值控件、8 数学、9 图标、10 控件、11 动图、12 运行时），自动演示会让它
不断变化。

## 说明

- `kk-ui-rs` 走 crates.io 0.5（版本登记在仓库根 `Cargo.toml`），`src/app.rs` 与
  `src/app/` 是库自带 `examples/sim/app/` 的副本：画布尺寸与上游一致（160×120），所以除
  「屏幕尺寸」文案（`SCREEN_INFO = "160x120@2x"`）外没有排版改动。图标只剩首页「数学」
  用的 `src/assets/math.bin`（与库的 `examples/sim/assets/math.bin` 同一份），另外四个由
  库里 `kk_ui::icons` 提供。
- 设置项的「模拟 flash」是 `src/app/nvs.rs` 里内存中的定长记录表，断电不保留，所以关于页
  如实写「断电保留：否」。
- 唯一的按键是板载 BOOT（GPIO9）：短按当「确定」，按住超过 `LONG_PRESS_MS` 当「向下」；
  `Autoplay` 每 `AUTOPLAY_INTERVAL_MS` 注入一次按键（含编码器增量，文本编辑器的长标签靠
  它滑到行尾），界面状态 15 秒不变就重建 `Autoplay` 防止卡在某个弹窗里。
- 亮度控制：C 版 Demo 会调 `OLED_SetContrast()`，本屏背光直接接 GND、没有可调光通路，
  所以照 UI 的约定如实上报「不支持」——第一次 `process_events` 后「屏幕亮度」条目会被
  置灰（带 ⊘ 标记）并弹一次 Toast。其余条目都是正常可用的。
- 「屏幕尺寸」一栏写 `160x120@2x`、「刷新方式」写 `Blocking`，与真实呈现方式一致。
- 8080 并口占掉 18 根 GPIO，其中 GPIO8 是板载 WS2812B 的数据脚（会乱闪，功能无影响），
  GPIO15 是 JTAG 源选择 strapping（默认 eFuse 下被忽略）。
