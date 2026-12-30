# ssd1306-oled-spi-kkui-joystick-mp3

SSD1306 128×64 OLED 上的 **MP3 播放器**：首页三个入口（音乐 / 卡信息 / 设置），
「音乐」列出 microSD 卡上的 `.mp3` 与子目录，选中文件就用 `threepm` 定点解码、
从 I2S 送到 MAX98357A 播放；播放页是转盘 + 曲名 + 已播/总时长 + 三个控制按钮（上一曲 / 暂停播放 / 下一曲）。

与 [`../ssd1306-oled-spi-kkui-mp3/`](../ssd1306-oled-spi-kkui-mp3/README.md) 是同一份应用，区别只在**输入**：
原来上 / 下 / 确定三个按键换成一个 B103267 双轴摇杆（上 / 下 / 左 / 右 + 按压确定），
屏的 CS / DC 因此从 GPIO0 / GPIO1 挪到 GPIO10 / GPIO11，把 GPIO0 / GPIO1 让给摇杆的两轴 ADC。

- `src/app.rs`、`src/app/`、`src/card.rs`、`src/fat32.rs`、`src/link.rs`、`src/player.rs`、`src/settings.rs`、
  `src/bus.rs`、`src/display.rs`、`src/shared.rs`、`src/cshim/` 都是 `ssd1306-oled-spi-kkui-mp3/` 的副本，
  改那边要同步；本目录只多一个 `src/joystick.rs`。

上位机 [`../mp3-desktop/`](../mp3-desktop/README.md) 通过 USB CDC 列目录、切目录、删文件、
上传 / 下载 MP3。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`，UI 用 `kk-ui-rs 0.6`
- 文件系统：`embedded-sdmmc 0.10`（块设备 + FAT32 卷 + 目录/文件 API），
  格式化补丁是 `src/fat32.rs`（从 `ssd1306-oled-spi-kkui-folder` 复制，改那边要同步）；
  只认 **8.3 短名**，长名会被拒，上位机上传前会自己压成短名
- 解码：`threepm`（ThreePM，libhelix 派生的定点解码器，C6 没有 FPU）
- 音频：I2S0 + AHB_GDMA 64 KB 环形 DMA（`dma_tx_stream_buffer!`），整首只 `write` 一次，MP3 按帧推进环，环满等描述符归还
- 日志：defmt over RTT（不是串口）

## 接线

屏和 SD 卡共用一条 SPI2（C6 的 SPI0/1 被 flash 独占），各自一根 CS、各自切时钟
（屏 8 MHz、卡 20 MHz / 开卡 400 kHz）。

| 信号 | C6 | 接到 |
|---|---|---|
| SCLK | GPIO20 | 屏 D0/SCL **和** 卡 SCK |
| MOSI | GPIO21 | 屏 D1/SDA **和** 卡 MOSI |
| MISO | GPIO22 | 只接卡 MISO |
| 屏 CS | GPIO10 | 屏 CS |
| 屏 DC | GPIO11 | 屏 DC（数据/命令选择） |
| 屏 RES | GPIO2 | 屏 RES（复位，低有效） |
| 卡 CS | GPIO23 | 卡 CS |

| I2S | C6 | 接到 |
|---|---|---|
| BCLK | GPIO4 | MAX98357A BCLK |
| LRC | GPIO5 | MAX98357A LRC |
| DIN | GPIO6 | MAX98357A DIN |

| 电源 | |
|---|---|
| 屏 VCC | 3V3（**不要接 5 V**） |
| 卡 VCC | **5V**（带 74HC125 的卡座模块板上有 LDO，接 3V3 会掉压导致卡不启动） |
| 功放 VIN | 5V（MAX98357A 板载稳压） |
| 扬声器 | 功放 `+` / `-` 接 4–8 Ω 喇叭 |

- 屏是 3.3 V 器件，且必须是能把 DC 引出来的 7 针 SPI 版本；4 针 I2C 模块不能用。
- I2S 只用 I2S0 + DMA_CH0，不需要 `esp-alloc`。

## 摇杆

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| +5V | 供电（丝印写 5V，实际给 3.3V） | 3V3 |
| VRX | X 轴模拟电压 | GPIO0（ADC1_CH0） |
| VRY | Y 轴模拟电压 | GPIO1（ADC1_CH1） |
| SW | 按键，按下对地闭合 | GPIO18（内部上拉） |

- **供电必须接 3V3**：电位器满偏时输出跟随 VCC，5 V 会超过 ADC 输入范围。
- **VRX/VRY 只能接 GPIO0–GPIO6**：C6 的 ADC1 只有这 7 个通道，GPIO10/11/18 没有 ADC。
- 方向键：推杆到哪根轴偏离得更多就报哪个方向（一次推斜不会连走两行），死区 100 / ±1000；
  按压当确定键，内部上拉、按下为低。
- 键位变化时打一行 `keys=02 x=0 y=708 raw_x=3760 raw_y=4001`（`01` 上 / `02` 下 / `04` 确定 / `08` 左 / `10` 右，可叠加），对着 RTT 日志就能验方向；开机基准顶到量程两端（开机时手扶着杆）会打 `joystick x axis pinned` 警告，那一侧方向会永远出不来，松开重新上电即可。
- kk-ui 0.6 在分发前把左右折成上下的等价键，所以左 / 右与上 / 下同效；
  消抖（20 ms）、长按重复、**长按确定（≥400 ms）= 返回**都由 kk-ui 负责，`src/joystick.rs` 只报这一拍按住哪几个键。

## 操作

| 位置 | 短按确定 | 长按确定 |
|---|---|---|
| 首页 | 进入选中的入口 | — |
| 设置 | 播放模式（单曲 / 循环 / 随机）弹选项框、进恢复系统 | 返回首页 |
| 音乐列表 | 目录进下一级，`.mp3` 开播 | 返回上一级（根目录时回首页） |
| 播放页（普通） | 进控制模式，焦点落在转盘上 | 停止播放并回列表 |
| 播放页（控制） | 焦点在按钮上执行动作，焦点在转盘上返回列表 | 退出控制模式 |
| 确认框 | 由弹窗自己处理 | 等同取消 |

列表第一行固定是 `..`。上 / 下（含左 / 右）循环滚动。

播放页进控制模式后，推杆上下在转盘与三个按钮（上一曲 / 暂停播放 / 下一曲）之间移动焦点：
焦点按钮反白显示、转盘外加一个圆环；确定键执行，长按确定退回普通模式。

## 上位机

```bash
cd ../mp3-desktop
cargo run --release -- ls                       # 一条命令
cargo run --release                             # 进 REPL
```

命令：`ls`、`cd <名字>`、`pwd`、`rm <名字>`、`mkdir <名字>`、`upload <本地> [远端名]`、`download <远端> [本地路径]`。
`rm` 只能删文件或空目录，非空目录会回 `ERR directory not empty`（板子上没有递归删除）。
上传 / 下载有进度条。板子那一侧的协议见 `src/link.rs`。

## 卡上格式

- 卡挂不上 FAT 卷时会**自动格式化**（无分区表的 FAT 卷，引导扇区在 0 号块），
  桌面上直接挂 `/dev/sdX` 就能读写同样的文件名；「恢复系统 → 格式化卡」也是这套。
- 只列 `.mp3`（大小写不敏感）与子目录，最多 4 层、单目录 32 条。
- 文件名只认 8.3 短名（`embedded-sdmmc` 写不了长名目录项）：上位机 `upload` 会把本地文件名
  压成大写短名（`My Long Song.mp3` → `MYLONGSO.MP3`），板子侧再校验一次，非法就回 `ERR bad name (8.3 only)`。

## 已知限制

- 上传按 4 KB 一块「主机发 `DATA <n>` → 板子落盘 → 回 `OK`」往返，实测 2 MB 约 10 秒；下载不设上限。
- 上传 / 下载时播放会卡顿：两者共用同一条 SPI2 与同一个执行器线程，卡操作都是阻塞的。
- `src/card.rs` 里的 `self_test()` 是排查卡/上传问题用的开机自检，`main.rs` 的 `SD_SELF_TEST` 平时关着。
- `threepm` 需要交叉 C 工具链，构建前先 `nix-shell`：

  ```bash
  nix-shell --run 'cargo run --release'
  ```

  `CPATH` 指向 `src/cshim/include`（12 个极简 C 头）挡住宿主 glibc 头；
  `AR_*` 必须是 binutils 的 `riscv32-none-elf-ar`（`gcc-ar` 会失败）。
- 播放页的已播时长 = 已解出的文件字节 ÷ 文件大小 × 总时长；总时长由首帧比特率与文件大小估，CBR 准，VBR 会有偏差。
- 播放模式在「设置」里，确定键弹出选项框：`single` 单曲循环、`loop` 播完接同目录下一首（到末尾回绕）、`random` 随机挑同目录里另一首。
- 设置存在卡根目录的 `SETTINGS.CFG`（一行 `repeat=<0 单曲 / 1 循环 / 2 随机>`），开机挂载后读回，改设置时整份重写；文件缺失或格式不对就用默认值 `1`。
- 换采样率的曲子会重配 I2S（44.1 kHz ↔ 48 kHz 无需重启）。
- 格式化 16 GB 卡要几十秒（写 FAT 表），期间屏上只有一圈 loading。
