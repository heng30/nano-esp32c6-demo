# micro-sd-spi

microSD 卡走 SPI，用 `embedded-sdmmc 0.10` 挂 FAT32：

- 卡上**已经是 FAT32**（MBR 分区表，第一项是 FAT32 分区）：打印卡容量与文件系统大小
  （簇数 × 簇大小），然后递归列出全部目录与文件名。
- 卡上**不是 FAT32**（没格式化 / exFAT / FAT12 / FAT16 / 裸卷）：先打一行警告，再写一套
  MBR + 空 FAT32 分区（引导扇区 + FSInfo + 两份 FAT + 清空的根目录），接着建测试目录与文件，
  最后同样列出内容。

板子没有 RTC，新建文件的时间戳固定填 2026-01-01 00:00。日志走 defmt over RTT，串口看不到。

## 接线

| SD 卡座 | 板子 |
|---|---|
| VCC | **5V**（不是 3V3） |
| GND | GND |
| SCK | GPIO20 |
| MOSI | GPIO21 |
| MISO | GPIO22 |
| CS | GPIO23 |

**VCC 必须接 5V。** 带 74HC125 缓冲的卡座模块板上有 LDO，VCC 是 LDO 输入、卡和缓冲都吃 LDO 出来的
3.3V。接 3V3 时 LDO 掉压，卡根本不启动：现象是 `miso_idle=false`、`response=0x00`、SPI 侧报
`CardNotFound`，但四根线的 GPIO 映射完全正常（把 MISO 挪到空脚再读，内部上拉能拉高，说明芯片这边没问题）。

数据线都是 3.3V 逻辑，模块内部已经处理，不用外加电平转换。

## 上电自检

`src/diagnose.rs` 在 SPI 外设初始化之前先做两件事，结果直接打在日志头两行：

1. 四根线临时当输入上拉读一遍电平。
2. 绕开 SPI 外设、手动拉 CS 发一条 CMD0。

```
line levels sck=true mosi=true miso=false cs=true
bitbang cmd0: response=0x01 miso_idle=true
```

`response=0x01` 表示卡进了 idle 状态，接线与供电没问题；`0x00`/`0xFF` 说明卡没应答，
别再去调固件。MISO 空闲读低是这块模块的下拉电阻造成的，不影响（卡驱动时会拉高）。

自检跑完四根线原样交给 SPI 外设，接线确认无误后整份 `src/diagnose.rs` 可以删掉。

## 时钟

- 开卡阶段 400 kHz（SD 规范要求识别阶段不超过 400 kHz）。
- 挂载后切到 20 MHz：格式化要连写几兆字节的 FAT 表，400 kHz 下要等几十秒。
  线材长、接触差时先降到 10 MHz 试。

## 实现分工

- `embedded-sdmmc`：卡初始化、块读写、目录遍历、建文件/建目录。
- `src/fat32.rs`：只补 embedded-sdmmc 缺的两件事 —— 判断卷是不是 FAT32、写一个 MBR + 空 FAT32
  分区。簇大小按卡容量自动选（512 B ~ 32 KiB），单份 FAT 控制在 4 MiB 以内。

## 构建

```bash
cd micro-sd-spi
cargo run --release   # 构建 + 烧录 + RTT 日志（需探针）
cargo check           # 交叉检查，不碰板子
```

## 实测日志（16 GB 卡，首次上电）

```
line levels sck=false mosi=true miso=false cs=true
bitbang cmd0: response=0x01 miso_idle=true
sd card: 31116288 blocks
volume is not fat32 (sectors_per_cluster=32 fat_sectors=7594)
formatting card, all data will be lost
filesystem: 15922692096 bytes total (971844 clusters of 16384 bytes)
test files and directories created
listing:
TESTDIR [dir]
HELLO.TXT 19 bytes
  NESTED.TXT 27 bytes
  DEEP [dir]
    LEAF.TXT 10 bytes
done
```

再次上电（卡已是 FAT32）：

```
existing fat32 volume
filesystem: 15922692096 bytes total (971844 clusters of 16384 bytes)
listing:
TESTDIR [dir]
...
```

## 注意

- **格式化会清空整张卡**，插着有数据的卡上电前先想清楚。
- 只认 8.3 短名，不处理长文件名：卡上的 `照片001.jpg` 会显示成 `照片00~1.JPG` 这类短名。
  要长名得改用 `iterate_dir_lfn`。
- 递归深度上限 3 层，每层最多跟进 8 个子目录（`MAX_SUBDIRS` / `MAX_DEPTH`），
  受 embedded-sdmmc 只能同时打开 4 个目录的限制。
- 只做了 MBR，不做 GPT；大于 2 TiB 的卡不适用。
