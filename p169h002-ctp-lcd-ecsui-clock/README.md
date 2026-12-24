# p169h002-ctp-lcd-ecsui-clock

在 **P169H002-CTP**（1.69 寸 240×280 ST7789V + CST816T 电容触摸）上跑 [ecsui](../ecsui)
的三种风格时钟：**科技 / 山水 / 动漫**，上下左右滑动循环切换。

| 项目 | 规格 |
| --- | --- |
| 型号 | P169H002-CTP（P&O / Polcd） |
| 分辨率 | 240 × 280，RGB 竖条纹，262K 色 |
| 显示驱动 | ST7789V，4 线 SPI |
| 触摸 | 电容单点，CST816T（I2C，地址 0x15） |
| 供电 | 3.3 V |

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
| TINT / TMISO / BUSY | 不接 | — |

SPI 40 MHz，脏区按行递交；触摸 I2C 跑 100 kHz（400 kHz 下 CST816T 读寄存器偶发失败）。完整说明与屏/触摸芯片手册见
[`../p169h002-ctp-lcd-ecsui-template/README.md`](../p169h002-ctp-lcd-ecsui-template/README.md)。

## 依赖

`ecsui` 不在本仓，根 `Cargo.toml` 里是 `ecsui = { path = "../ecsui" }`，
指向与本仓并列的 `ecsui` 工作副本；没有这份源码时本示例编译不过。

## 运行

```bash
cd p169h002-ctp-lcd-ecsui-clock
cargo run --release      # 构建 + 烧录 + RTT 日志
```

必须 `--release`。

## 实现要点

- **时间来源**：板子没有 RTC 也没有 WiFi，`src/app.rs` 的 `tick_clock` 系统每帧读
  `ecsui::core::time::clock_now_ns()`，从开机起点 `START_SECS = 10:08:00` 起算，
  整秒变化才写 `Signal<ClockTime>`，改起点改这个常量即可（跨零点自动取模）。
- **高分辨率字体**：默认字体是 8 px 点阵，放大成 32/48 px 会发虚。时间大字改用
  `src/clock_font.mirx`（FiraMono-Medium 子集，48 ppem，95 个可打印 ASCII，133 KiB，
  compile-time `include_bytes!` 进 flash），通过 `FontManager::add_static` 注册成
  `FontToken::custom("clock-hi")`，`font_size(48)` 与 ppem 一致走 1:1 原生光栅化。
  重新生成（在 ecsui 目录下）：
  ```bash
  cargo run --bin ecsui-tool --features tool -- font <FiraMono-Medium.ttf> \
      --out ../nano-esp32c6-demos/p169h002-ctp-lcd-ecsui-clock/src/clock_font.mirx --ppem 48
  ```
  小字标签继续用 8 px 默认点阵字体（1:1 不放大）。
- **三种风格**：每页一个全屏 `view`（各自背景色），`bind_visible` 绑到 `Signal<u8>` 当前页号；
  时间只显示 `HH:MM`（不显示秒），每页都用 44–52 px 的大号居中文字，一眼可读。
  - 科技：深色底、青色同心圆环与刻度、按秒走的进度弧 + 品红秒针、大号数字时间。
  - 山水：宣纸米色底、红日与三层墨色山峦剪影、浅色水纹与飞鸟、右下朱红印章。
  - 动漫：粉彩底、斜向彩带与蓝色波浪、四颗随秒旋转的四角星、爱心、白色圆角卡片装时间。
- **矢量图层**：`Image` + `Path` 每个图层只能一种颜色，坐标在 240×240 的 viewbox 里
  （`with_viewbox(WIDTH)`，屏上自动纵向居中，路径 y + 20 即屏 y）。
  环用 even-odd 双圆挖空，线段用细长四边形填充，秒弧是环形弧带。
  `no_std` 没有三角函数与 `sqrt`，自己写泰勒展开 + 象限归约 + 牛顿迭代。
- **堆**：384 KB（`HEAP_SIZE`）。320 KB 时 ecsui 控件树 + 帧缓冲占掉 293 KB，
  只剩 34 KB 空闲，每秒动画重绘的临时分配会在约 30 分钟后把堆耗尽 / 碎片化导致分配失败卡死；
  改 384 KB 后 `heap_free≈100 KB`，日志里每 2 s 打 `heap_used` / `heap_free` 方便观察。
  文本绑定用 `bind_text`（栈上定长缓冲，零分配），隐藏风格页的动画 `Path` 不再每秒重建。
- **滑动切换**：最上层一块全屏透明 `view` 挂 `DragStart` / `DragEnd`，压下记起点、
  竖起算总位移，主方向位移 ≥ 40 px 才切换。左/上滑前进，右/下滑后退，按 3 取模循环。
  底部三个圆点指示当前风格。

## 文档

| 文件 | 内容 |
| --- | --- |
| [`../p169h002-ctp-lcd-ecsui-template/README.md`](../p169h002-ctp-lcd-ecsui-template/README.md) | 同板的基础示例：接线说明、触摸灵敏度配置、屏与触摸芯片手册 |
