# ssd1306-oled-spi-kkui

把 `kk-ui-rs 0.5`（[KK_UI](https://gitee.com/keysking/kk_ui) 的 Rust 移植）的**模拟例子**
（`kk-ui-rs/examples/sim`）移植到 0.96 寸 SSD1306 128×64 OLED 上：首页图标选择器、
设置菜单、数据监测、波形 / 数学 / 图标 / 控件 / 动图 / 运行时六个自绘页、组件与取值控件
演示、关于设备，以及整数 / 开关 / 单行文本编辑器、确认框、消息框、Toast 与加载弹窗。
中英双语可切，设置项写进模拟 flash。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（crates.io，只开 `BasicMode`，horizontal 寻址整帧一次 `draw`）+ `embedded-hal-bus` 的 `ExclusiveDevice` 按事务翻转 CS，SPI 8 MHz，只用 5 根 GPIO
- UI：`kk-ui-rs 0.5`（crates.io，只依赖 `core`，开 `cjk-fonts` 内嵌 16×16 中文点阵与
  `anim-icons` 动图，动图只编进被引用的那 10 个 32×32 图标，约 35 KB flash）。
  画布就是屏的 GDDRAM：128×64 的 1 bit 帧缓冲（1024 字节）与 SSD1306 的页式布局逐字节一致，
  所以一帧就是一次连续 SPI 写，**不放大、不做位序转换**
- 菜单行高 16 px，128×64 一屏 4 行；弹窗与首页图标组按画布高度垂直居中
- 刷新：只在 UI 报告 `take_frame_ready()` 时整帧递交，全屏一次约 1 ms（1024 字节 @8 MHz），
  日志每 5 秒打印一次 `flush=` 平均值
- 日志：`defmt` over RTT（不是串口）

## 接线

7 针 SPI 模块（丝印可能是 `GND VCC D0 D1 RES DC CS`，也可能是 `GND VCC SCL SDA RES DC CS`）：

| 屏丝印 | C6 | 说明 |
|--------|----|------|
| GND | GND | |
| VCC | 3V3 | 3.3 V，**不要接 5 V** |
| D0 / SCL / CLK | GPIO6 | SPI 时钟（SCLK） |
| D1 / SDA / MOSI | GPIO7 | SPI 数据（MOSI） |
| RES | GPIO2 | 复位，低有效 |
| DC | GPIO1 | 数据/命令选择，低=命令 |
| CS | GPIO0 | 片选，低有效 |

- 4 针 I2C 模块（只有 GND/VCC/SCL/SDA）**不能用**：本示例走 SPI，模块背面需要能把
  DC 引出来的 7 针版本。
- 屏是 3.3 V 器件，C6 的 GPIO 也是 3.3 V，不需要电平转换。
- 时钟 8 MHz，低于 SSD1306 的 10 MHz 上限；接线长或排线质量差时可把 `SPI_FREQ_MHZ` 调低。

## 按键

三个外接轻触按钮，另一头接 GND；GPIO 内部上拉，按下为低：

| 按钮 | C6 | 含义 |
|------|----|------|
| 上 | GPIO10 | 光标上移 / 数值增大 |
| 下 | GPIO11 | 光标下移 / 数值减小 |
| 确认 | GPIO18 | 进入 / 提交 / 关闭弹窗 |

消抖 15 ms（`DEBOUNCE_MS`），按住不放不会重复触发。没有自动演示：界面只响应按键，
不去按就一直停在当前页。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] t=5003ms page=1 sel=0 dialog=false frames=12 flush=1123us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 数据监测、4 波形、5 关于设备、
6 组件演示、7 取值控件、8 数学、9 图标、10 控件、11 动图、12 运行时）。

## 说明

- `src/app.rs` 与 `src/app/` 是 `kk-ui-rs 0.5` 自带 `examples/sim/app/` 的副本：图标只剩
  首页「数学」用的 `src/assets/math.bin`（从库的 `examples/sim/assets/math.bin` 原样拷来，
  另外四个首页图标由库里 `kk_ui::icons` 提供），模拟例子专用的 `autoplay.rs` 没有移植
  （板上是三个实体按键）。
- 与上游唯一的排版差别是画布尺寸：0.5 的 `examples/sim` 按 160×120 写的，这块屏只有
  128×64（16 px 字形一屏 4 行），所以 `icons` / `gadgets` / `anims` / `runtime` 四页按
  64 px 重排过，页标题与页脚提示在放不下的地方省掉了（`runtime` 的「计时」页也因此只
  显示三行，档位的落盘状态没上屏）。`wave` 把标题与 FPS 挤到同一行、波形上移 8 px。
- 设置项的「模拟 flash」是 `src/app/nvs.rs` 里内存中的定长记录表，断电不保留，所以
  关于页如实写「断电保留：否」。
- 亮度控制：SSD1306 有 `0x81` 对比度命令，但 UI 的亮度绑定约定是「屏不支持调光就上报
  不支持」，本示例沿用这条路径——第一次 `process_events` 后「屏幕亮度」条目会被置灰并
  弹一次 Toast，其余条目正常可用。
- 屏幕手册：驱动 IC 的 `SSD1306` Rev 1.1、同规格 7 针 128×64 模块规格书
  （`WEO012864ZWPP3N00000`）与 Waveshare 0.96" OLED 用户手册都已导入本地数据手册库
  （`hardware_search` 可查命令表、GDDRAM 布局与引脚/时序），原件另有一份在 `doc/`。
  卖家的 `WGSD E6045A` 是店铺 SKU、没有公开手册，引脚与命令以这三份为准。
- 画布高度必须是 8 的倍数：帧缓冲按 `width * ceil(height / 8)` 布局，`flush` 里直接
  按整块递交，非 8 倍数会错位。
