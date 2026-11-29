# ssd1306-oled-spi-kkui-music

用 [kk-ui-rs](https://crates.io/crates/kk-ui-rs) 0.5 在 0.96 寸 SSD1306 128×64 OLED（SPI）上画一个
**音乐播放器页**：左边自绘转盘（纹路环 + 随 33⅓ rpm 转动的标记线 + 沿纹路向外爬的唱针与唱臂），
右边是曲名、进度条与两句歌词（当前句反白）。

- 栈：`esp-hal 1.2` + `kk-ui-rs 0.5`（开 `cjk-fonts` 内嵌 16×16 点阵）。没有 async 也没有 RTOS：
  主循环就是一个阻塞循环，入口用 `#[esp_hal::main]`。
- 画布：kk-ui-rs 的 1 bit 帧缓冲（128×64 = 1024 字节）与 SSD1306 的 GDDRAM 逐字节一致，
  所以一帧就是一次连续 SPI 写，**不放大、不做位序转换**；`src/display.rs` 与
  `ssd1306-oled-spi-kkui/` 的同名文件内容相同（改那边要同步）。
- 页面：整页是一个 `CustomPageHandler` 自绘页（`src/music.rs`），根页面就是它，没有首页菜单、
  没有绑定表也没有弹窗。`on_tick` 把毫秒时间换算成转角 / 进度 / 歌词并返回是否需要重画，
  `on_draw` 用 kk-ui 的 `draw_circle` / `draw_disc` / `draw_line` / `draw_box` /
  `draw_progress_bar` 直接画进画布。
- 播放：3 首歌共 36 秒循环（与 `ili9341-lcd-lvgl` 音乐页、`ssd1306-oled-spi-mirui` 同一套节奏），
  **没有按键**，上电即自动播放。
- 日志：`defmt` over RTT（不是串口）。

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
- 时钟 8 MHz，低于 SSD1306 的 10 MHz 上限；接线长或排线质量差时可把 `SPI_FREQ_MHZ` 调低。

## 运行

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] t=5000ms frames=232 flush=1123us
```

`frames=` 是这 5 秒真正推到屏上的帧数（kk-ui 的整帧间隔是 20 ms，上限 50 fps），
`flush=` 是每次整块 1024 字节 @8 MHz 的递交时间。

## 说明

- **比 mirui 那版少一行歌词**：kk-ui-rs 的字模固定 16×16（ASCII 半角 8 宽、16 高），
  128×64 一屏只放得下 4 行，右列 70 px 塞不进「曲名 + 进度条 + 三行歌词」。这里保留
  曲名与进度条，下面两行是当前句（白底黑字）与下一句。
- 曲名与歌词都按半角 8 px 宽画，右列 70 px 一行**最多 8 个 ASCII 字符**，改文案先数字符。
- 盘面刻意只画白线、盘体留黑：唱臂也是白的，盘面填白会让唱臂整段消失（与 mirui 版同样的取舍）。
- 当前句反白靠 `DrawMode::Clear`：先 `draw_box` 铺白底，再切到 Clear 画字，画完必须切回 Set，
  否则后面画的图元会变成挖空。
- 中文字库由 `cjk-fonts` 特性从 unifont 生成并整体编进镜像（约 245 KB flash），本页只用到
  ASCII，但 kk-ui-rs 的半角宽度也来自这套表，所以这个特性不能关。
- 画布高度必须是 8 的倍数：帧缓冲按 `width * ceil(height / 8)` 布局，`flush` 里直接
  按整块递交，非 8 倍数会错位。
