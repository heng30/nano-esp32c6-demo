# p169h002-ctp-lcd-ecsui-template

在 **P169H002-CTP**（1.69 寸 240×280 IPS，ST7789V 驱动 + CST816T 电容触摸）上跑
[ecsui](../ecsui) 的模拟器示例：界面来自 `ecsui/examples/sim/demo.rs` 的光圈 demo，
把宿主机的 egui 窗口换成真实屏 + 真实触摸。

| 项目 | 规格 |
| --- | --- |
| 型号 | P169H002-CTP（P&O / Polcd） |
| 尺寸 | 1.69 寸，33.13 × 41.13 × 3.61 mm，可视区 27.97 × 32.63 mm |
| 分辨率 | 240 × 280，RGB 竖条纹，262K 色 |
| 显示驱动 | ST7789V，4 线 SPI |
| 触摸 | 电容单点，CST816T（I2C，地址 0x15） |
| 接口 | 18 pin、0.5 mm 间距 FPC，配 `FPC-0.5-18P` 转接板出 2×7 排针 |
| 供电 | 3.3 V |

转接板丝印只有 14 个名字，18 pin 里的另外几根（多路 GND、VDDIO）在板上并联：
`TRST TINT TMISO GND PWR SCK DC` / `TSCL BUSY TSDA VCC CS SDA RST`。
其中 `TMISO` / `BUSY` 是给 SPI 触摸变体留的，CST816T 是 I2C，这两根不用接。

## 接线

| 转接板 | 功能 | ESP32-C6 |
| --- | --- | --- |
| GND | 地 | GND |
| VCC | 逻辑/触摸电源 3V3 | 3V3 |
| PWR | 背光使能，**高电平点亮** | GPIO19 |
| SCK | LCD SPI 时钟 | GPIO6 |
| SDA | LCD SPI 数据（MOSI） | GPIO7 |
| CS | LCD 片选 | GPIO10 |
| DC | LCD 命令/数据选择 | GPIO11 |
| RST | LCD 复位 | GPIO18 |
| TSCL | 触摸 I2C 时钟 | GPIO20 |
| TSDA | 触摸 I2C 数据 | GPIO21 |
| TRST | 触摸复位 | GPIO22 |
| TINT | 触摸中断 | 不接（固件轮询寄存器） |
| TMISO | SPI 触摸的数据输出 | 不接 |
| BUSY | SPI 触摸的忙信号 | 不接 |

- 全部信号 3.3 V，不要接 5 V：屏和触摸 IC 都没有 5 V 耐受。
- PWR 的极性没在手册里写死，这块屏实测是**高电平点亮**（`src/main.rs` 的 `BACKLIGHT_ON`）。
  拉低时全黑但 SPI 一切正常，按这个现象就能判断极性。
- 触摸 I2C 不通时屏照样能亮、SPI 也照样正常，两者互不影响。开机日志那行 `touch:` 会说清楚是
  `cst816t`、`i2c present, unknown chip` 还是 `nothing on 0x15`（后者先查 TSDA/TSCL/TRST 和排线）。

## 依赖

界面框架 `ecsui` 不在本仓，根 `Cargo.toml` 里是 `ecsui = { path = "../ecsui" }`，
指向与本仓并列的 `ecsui` 工作副本；没有这份源码时本示例编译不过。

## 运行

```bash
cd p169h002-ctp-lcd-ecsui-template
cargo run --release      # 构建 + 烧录 + RTT 日志
```

必须 `--release`：demo 每帧要光栅化整屏路径加 131 KB 的 SPI 递交，debug 构建慢到没法看。

## 实现要点

- **屏**：`src/display.rs` 自己发 ST7789 命令（不自带帧缓冲，`FramebufSurface` 已经有一份）。
  240×280 的可视区在 240×320 显存里纵向居中，窗口坐标要加 `Y_OFFSET = 20`。
  SPI 40 MHz，脏区按行递交，一次 `CASET`/`RASET` + 一行像素。
- **字节序**：`FramebufSurface` 用 `ColorFormat::RGB565Swapped`，写出来的两字节正好是
  ST7789 要的高字节在前，flush 回调不用再转换。
- **触摸**：`src/touch.rs` 每拍读 `0x01` 起 6 字节（手势、点数、XH/XL、YH/YL），
  按下沿 / 移动 / 抬起分别翻成 `PointerDown` / `PointerMove` / `PointerUp`。
  事件只留一个槽，主循环每 8 ms 取一次。
- **触摸灵敏度靠关两个默认行为**：CST816T 出厂 `0xFE = 0`（2 s 无触摸进 standby，
  进 standby 后第一下触摸只唤醒、不上报）与 `0xFB = 5`（5 s 有触摸但无有效手势就复位芯片，
  长按拖拽会被打断）。`Cst816::init()` 把 `0xFB` 写 0、`0xFE` 写 1，代价是动态模式常开、
  多约 1.6 mA。不写这两个寄存器，屏会表现出「闲置后要点两下」「短按要按住很久才认」。
- **时钟**：ecsui 在 `no_std` 上要外部注入时钟，`main` 里 `set_clock(clock_ns)` 用
  `esp_hal::time::Instant` 的微秒数乘 1000。
- **界面**：`src/app.rs` 是 `ecsui/examples/sim/demo.rs` 的重排版，360×258 的左右并排改成
  240×280 的上下堆叠，去掉了右侧直方图（竖屏放不下），其余控件、信号绑定、闪光衰减系统照抄。
- **没有三角函数**：`core` 里没有 `f32::sin`/`cos`，`polar()` 用象限归约 + 泰勒展开自己算
  （`sin_cos_deg`），误差 < 2e-4，48 段画圆看不出来。
- **堆**：320 KB（帧缓冲 131 KB + ecsui 的控件树与渲染缓存）。

## 文档

| 文件 | 内容 |
| --- | --- |
| [`doc/ST7789V_v1.6.pdf`](doc/ST7789V_v1.6.pdf) | Sitronix ST7789V 控制器手册（v1.6，316 页，命令表在这里） |
| [`doc/CST816D_datasheet_En_V1.3.pdf`](doc/CST816D_datasheet_En_V1.3.pdf) | Hynitron CST816 系列触摸控制器手册；官网上没有单独的 CST816T 公开手册，寄存器布局与这份同族文档一致 |
| `board.png` | FPC-0.5-18P 转接板照片（丝印即上面的接线表） |

模块本身（P169H002-CTP）的规格书 P&O 只在销售渠道提供，公开网页上的数据源都要登录，
这里只留了上面两份芯片级手册；面板参数整理在上面的表格里。
