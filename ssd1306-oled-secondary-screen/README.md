# ssd1306-oled-secondary-screen

把 0.96 寸 SSD1306 128×64 OLED 当桌面副屏：上位机（`../secondary-screen-desktop/`）抓 Wayland 输出，
缩放成 128×64、按 16×16 分块 diff，只把变化的块推过来，板子抖动成 1 bit 后写屏。
**不做整屏刷新**，光标、时钟、窗口标题这类小改动只传几十到几百字节。

- 屏与接线：与 [`../ssd1306-oled-spi-kkui/`](../ssd1306-oled-spi-kkui/README.md) 完全一样
  （SPI，5 根 GPIO），本目录只是把屏当副屏用
- 帧协议、压缩编码、命令码与应答字段**与 [`../ili9341-lcd-secondary-screen/`](../ili9341-lcd-secondary-screen/README.md)
  完全一致**，包括上位机的 `--serial` / `--host` 参数，那边不用改一行；
  本文件只写不同之处
- 与那边的三处差别：面板几何（128×64，8×4 = 32 块）、`RGB565 → 1 bit` 的有序抖动、
  按 tile 刷两页而不是整块屏写窗口

## 与 ILI9341 版的差别

| 项 | ILI9341 320×240 | 本目录 |
|---|---|---|
| 上报几何 `0x85` | 320×240 | **128×64**（上位机要求宽高都是 16 的倍数，8×4 格） |
| 一整帧 tile 数 | 300 | **32** |
| 像素 | RGB565 原样写屏 | 亮度 + 4×4 Bayer 抖动压成 1 bit |
| 刷屏 | 每块设窗口写 16×16×2 字节 | 每块改 1 bit 帧缓冲后写它盖住的 2 页（256 字节） |
| 默认 `SCALE` | 1 | **1**（一帧只有 32 块，raw 16 KB，链路完全吃得下） |
| 依赖 | `ili9341` + `embedded-graphics` | 只多 `ssd1306` + `embedded-hal-bus` |

单色化：`Y = (2R + 5G + B) / 8`（R、G、B 各自展开到 8 位）与 `BAYER[y%4][x%4] × 16 + 8` 比较，
亮则置位、否则清位。固定阈值会把灰色区域整片归一（照片变剪影），抖动能把层次表现为网点。
代价是逐像素比较加 SPI 写屏都在 CPU 里做：每块写 256 字节（8 MHz 下约 0.26 ms，另加抖动的
256 次比较），全屏 32 块估算 10 ms 上下——比 ILI9341 版的一整屏 44 ms 还快，瓶颈不在屏。
这里没有实测数据，第一块表按 30 fps 跑起来后看上位机状态行的 `busy_ms` 再写。

三条链路（USB CDC、板载 CH343 的 UART0、WiFi TCP 服务端）与 ILI9341 版相同，同时开、协议一样，
`SSID` / `PASSWORD` / `TCP_PORT` / `UART_BAUD` 也都在 `src/main.rs` 顶部，换热点改那里重烧。

## 接线

与 [`../ssd1306-oled-spi-kkui/README.md`](../ssd1306-oled-spi-kkui/README.md#接线) 同一张表：
7 针 SPI 模块（能把 DC 引出来的那种），SCLK=GPIO6 / MOSI=GPIO7 / CS=GPIO0 / DC=GPIO1 / RES=GPIO2，
3.3 V 供电，SPI 8 MHz。4 针 I2C 模块不能用。

## 运行

```bash
# 板子：烧固件（执行后常驻收帧）
cargo run --release

# 上位机：见 ../secondary-screen-desktop/README.md
cargo run --manifest-path ../secondary-screen-desktop/Cargo.toml -- --serial /dev/ttyACM0 --verbose
```

`release` 不是必须的（这里没有并口时序），但 dev 构建的抖动 + SPI 会慢好几倍，仍然建议 `--release`。

上位机连上后会等板子上报几何信息（128×64、scale 1），收到就回确认，然后才开始推帧；
屏上第一帧是整屏 32 块全脏。

RTT 日志：

```bash
probe-rs attach target/riscv32imac-unknown-none-elf/release/ssd1306-oled-secondary-screen --chip esp32c6
```

**烧完 probe-rs 会掉线是正常的**：固件一接管 USB-Serial-JTAG，整条 USB 设备会重新枚举。
想一边看 RTT 一边推流，走 UART0（CH343，`--serial /dev/ttyACM0 --baud 2000000`）或 WiFi 那条链路。

## 注意

- 三条链路同时开着，但也**不要同时跑两个上位机进程**：两边帧号会互相冲突，画面会跳。
- WiFi 栈吃 RAM：`HEAP_SIZE = 72 KB` 堆 + `StaticCell<StackResources<3>>`；槽池
  `POOL_BLOCKS = 4`（每块约 16.6 KB，worst-case 消息按 32 块算），加缓冲前先 `size -A` 看一眼。
- 上位机的 `--scale 2/4/8/16` 照样能用：板上把每个源像素铺成 `N×N` 再抖动，字会糊成块但字节降到 `1/N²`。
- UART0 链路的 `RxConfig::with_fifo_full_threshold(16)` 不能删：默认 120 在 2 Mbaud 下只剩 40 µs 余量，
  esp-hal 会把在途消息整个冲掉（详见 ILI9341 版 README 的吞吐一节）。
- 屏的 RST 独占 GPIO2，与板子 EN 无关；`ssd1306` 的 `DisplayError` 没实现 `defmt::Format`，
  写屏失败只能打一行固定日志。
