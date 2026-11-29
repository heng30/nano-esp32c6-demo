# ssd1306-oled-spi-kkui-fractal

用 [kk-ui-rs](https://crates.io/crates/kk-ui-rs) 0.5 在 0.96 寸 SSD1306 128×64 OLED（SPI）上跑
**曼德博集合缩放动画**：整屏逐像素算分形，按 8×8 有序抖动压成 1 bit，左上角叠一行放大倍数。

- 栈：`esp-hal 1.2` + `kk-ui-rs 0.5`（开 `cjk-fonts`，字模 16×16）。没有 async 也没有 RTOS：
  主循环就是一个阻塞循环，入口用 `#[esp_hal::main]`。
- 画布：kk-ui-rs 的 1 bit 帧缓冲（128×64 = 1024 字节）与 SSD1306 的 GDDRAM 逐字节一致，
  一帧就是一次连续 SPI 写，**不放大、不做位序转换**；`src/display.rs` 与
  `ssd1306-oled-spi-kkui/`、`ssd1306-oled-spi-kkui-music/` 的同名文件内容相同（改一处要同步）。
- 页面：整页是一个 `CustomPageHandler` 自绘页（`src/fractal.rs`），根页面就是它，没有首页菜单、
  没有绑定表也没有弹窗。`on_tick` 把毫秒时间换算成这一帧的取景，`on_draw` 用 `draw_pixel`
  逐像素画进画布。
- 镜头：视野以海马谷的边界点 `(-0.77568377, 0.13646737)` 为轴缩小，同时中心朝左上（集合
  外侧）越让越开——让开的量按 `0.45 × 视野 × (1 - 1/zoom)` 走，正好抵消「视野缩进集合内部」
  的趋势。于是画面里始终同时有集合内部（黑块）、边界（白线）和背景（稀点），不会整屏死黑。
  三角波往返，一轮 120 秒（推进 60 秒 + 退回 60 秒），上电即自动播，没有按键。
- 着色：迭代次数 → 抖动覆盖率 0–63（线性），集合内部不画（黑），越贴近边界画得越密（白），
  远处背景只剩稀疏点；就 1 bit 屏能给出的「灰度」。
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
[INFO ] t=5000ms zoom=x1 frames=12 render=180000us flush=1100us
```

`render=` 是每帧算整屏分形的耗时（`--release` 下量级在几十到两百毫秒），`flush=` 是整块
1024 字节 @8 MHz 的递交时间。**debug 构建跑不到能看的速度**，分形计算必须 `--release`。

## 说明

- **为什么只放大到 16×**：坐标与迭代全走 Q16.16 定点（C6 无 FPU，软浮点太慢）。再放大下去
  每次乘法的截断误差会和像素宽度同量级，画面出现斜向格纹。要更深就换 i64 的 Q32.32，
  代价是每次迭代从 3 次 32 位乘法变成 3 次 64 位乘法。
- **迭代上限随放大深度走**（`max_iter = 64 + level * 40`）：深层边界外的点逃逸得更慢，
  固定 48 次会把整屏压成一片黑或一片白。
- **为什么中心要「让开」**：直接把中心锁在边界点上，zoom 4 时集合内部会占满 82% 的像素
  （实测），画面就是一块死黑；按 `1 - 1/zoom` 往外让能把它压回 25–45%。
- 抖动矩阵是编译进 `src/fractal.rs` 的 8×8 Bayer 表（64 级），覆盖率按 `iter / max_iter`
  线性取值：参考图那种「深背景 + 亮边界」的对比，在 1 bit 上只有线性映射给得出来。
- 帧率取决于当前深度：全景一层每帧几千次迭代，最深处（16×）约一百万次，
  `--release` 下后者在百毫秒量级，也就是深层几帧每秒。
- 画布高度必须是 8 的倍数：帧缓冲按 `width * ceil(height / 8)` 布局，`flush` 里直接
  按整块递交，非 8 倍数会错位。
