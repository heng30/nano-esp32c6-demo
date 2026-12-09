# p169h002-ctp-lcd-fps

P169H002-CTP（1.69 寸 240×280 ST7789V）的**刷屏上限测试**：不跑 UI，只量把一整帧
RGB565 推给屏要多久，顺带扫 SPI 时钟找稳定上限。屏和接线与
[`../p169h002-ctp-lcd-ecsui-template`](../p169h002-ctp-lcd-ecsui-template) 是同一块，
只用到其中的显示部分（触摸不接、不初始化）。

## 接线

| 屏（转接板丝印） | ESP32-C6 | 说明 |
| --- | --- | --- |
| SCK | GPIO6 | SPI2 SCLK |
| SDA | GPIO7 | SPI2 MOSI，本示例只写不读 |
| CS | GPIO10 | 片选，低有效 |
| DC | GPIO11 | 命令/数据选择，低电平是命令 |
| RST | GPIO18 | 硬复位 |
| PWR | GPIO19 | 背光，**高电平点亮**（实测） |
| TSCL / TSDA / TRST / TINT / TMISO / BUSY | 不接 | 触摸不参与本测试 |
| VCC / GND | 3V3 / GND | 全部信号 3.3 V，不要接 5 V |

## 测什么

每档 SPI 时钟（20 / 40 / 60 / 80 MHz）跑两种递交方式，各测 500 ms：

| mode | 做法 | 对应 |
| --- | --- | --- |
| `full` | 整块窗口一次设好，连着写 240×280×2 = 134,400 字节 | 屏 + SPI 的理论上限 |
| `rows` | 每行设一次 `CASET`/`RASET` 再写一行 | `p169h002-ctp-lcd-ecsui-template` 的递交方式 |

两者之差就是**逐行设窗口**多花的命令开销，也是把整帧递交改成一整块能省下的时间。

日志形如：

```
[INFO ] ideal spi=40MHz fps=37          # 40 MHz 带宽 / 134,400 字节 的理想值
[INFO ] spi=40MHz mode=full frames=19 fps=37 kBps=4940
[INFO ] spi=40MHz mode=rows frames=16 fps=31 kBps=4137
```

- `fps` 按 `blit` 实际耗时算，帧内容的准备（渐变/灰阶/色块 + 顶部标签）在计时之外，不影响数字。
- `kBps` 是实测 SPI 吞吐，与 `mhz / 8 × 1000` 一比就知道这条总线的效率。
- 画面：上面 RGB 渐变、中间 16 级灰阶、下面 R/G/B/W 四块，右下留黑；整幅图每帧向左上卷 2 px，
  用运动本身证明在刷（不用整帧翻色，那会变成肉眼频闪）。
  某档时钟下看到色块串色、渐变出斜纹或整片花屏，就是这档过不去（面包板 + 杜邦线的常见结果），
  以日志里不花屏的最高档为准。

## 运行

```bash
cd p169h002-ctp-lcd-fps
cargo run --release      # 构建 + 烧录 + RTT 日志
```

一次扫完四档就停在那里（`bench done`），要重测按一下复位键。

## 已知取舍

- 递交走 `Spi::write` 阻塞写，字节由 CPU 喂进 FIFO。若某档实测 `kBps` 明显低于
  `mhz / 8 × 1000`，说明瓶颈在 CPU 而不是 SPI，换 DMA（`Spi::with_dma` + `DmaTxBuf`）才能量到真上限。
- 只测「把数据推出去要多久」。ST7789 收完数据还要自己扫描到面板，SPI 带宽不是面板的物理刷新率；
  这一项没接口可读，只能靠肉眼判断有没有丢帧。
