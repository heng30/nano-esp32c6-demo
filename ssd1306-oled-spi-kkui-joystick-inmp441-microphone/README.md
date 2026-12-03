# ssd1306-oled-spi-kkui-joystick-inmp441-microphone

在 [`../ssd1306-oled-spi-kkui-joystick-mp3/`](../ssd1306-oled-spi-kkui-joystick-mp3/README.md) 那份摇杆 MP3 播放器上加了**录音**：
首页多一个「录音」入口，进去是一只麦克风，按确定开录、再按一次结束，
麦克风（INMP441，I2S 数字输出）的 16 bit / 16 kHz 单声道 PCM 直接落成卡上 `/REC/RECnnnn.WAV`，
录下来的 WAV 也能在「文件夹」列表里直接回放。

- 「文件夹」列表照旧：子目录 + `.mp3` + `.wav`，8.3 短名、`..` 在第一行、光标循环滚动、长按确定退上一级
- 录与放**共用 I2S0**（C6 只有一个 I2S）：播放任务在每首歌开始时现建 TX、结束时丢掉，
  录音任务等到播放端交还实例才建 RX，见 `src/audio.rs`
- `src/app.rs`、`src/app/browse.rs`、`src/app/player.rs`、`src/app/transfer.rs`、`src/card.rs`、`src/fat32.rs`、
  `src/link.rs`、`src/player.rs`、`src/settings.rs`、`src/bus.rs`、`src/display.rs`、`src/shared.rs`、`src/joystick.rs`、
  `src/cshim/` 都是 `ssd1306-oled-spi-kkui-joystick-mp3/` 的副本（`player.rs` 改了 I2S 归属与 WAV 播放），改那边要同步；
  本目录只多 `src/audio.rs`、`src/recorder.rs`、`src/app/record.rs` 与 `icons/mic.bin`

## 接线

屏、SD 卡、摇杆、功放四者与 `ssd1306-oled-spi-kkui-joystick-mp3/` 完全相同，只多一只 INMP441。

| 信号 | C6 | 接到 |
|---|---|---|
| SCLK | GPIO20 | 屏 D0/SCL **和** 卡 SCK |
| MOSI | GPIO21 | 屏 D1/SDA **和** 卡 MOSI |
| MISO | GPIO22 | 只接卡 MISO |
| 屏 CS / DC / RES | GPIO10 / GPIO11 / GPIO2 | 屏 |
| 卡 CS | GPIO23 | 卡 CS |
| 摇杆 VRX / VRY / SW | GPIO0 / GPIO1 / GPIO18 | B103267（供电必须 3V3） |

| I2S | C6 | 接到 |
|---|---|---|
| BCLK | GPIO4 | MAX98357A **和** INMP441 SCK |
| LRC | GPIO5 | MAX98357A **和** INMP441 WS |
| DIN | GPIO6 | MAX98357A DIN |
| SD | GPIO7 | 只接 INMP441 SD |

| INMP441 | 接到 |
|---|---|
| VDD | 3V3（1.62–3.63 V 器件，**不要接 5 V**） |
| GND | GND |
| L/R | GND（接地选**左**声道，数据落在 I2S 的第一个槽） |
| SCK / WS | 与功放共用的 GPIO4 / GPIO5 |
| SD | GPIO7（只要这一根是输入，其余三根都是 I2S 主出） |

- BCLK/LRC 必须共用：C6 只有一个 I2S，时钟引脚只有一套，麦和功放各接一根线并联即可。
- INMP441 输出 24 bit，MSB 在前，占 32 bit 槽的高 24 位；`recorder.rs` 取每个 4 字节字的**高** 16 位当样本，右声道那半个槽丢掉。
- 供电同上位机无关：屏 VCC 3V3，卡座 5V，功放 VIN 5V。

## 操作

| 位置 | 短按确定 | 长按确定 |
|---|---|---|
| 首页 | 进入选中的入口（录音 / 文件夹 / 卡信息 / 设置） | — |
| 文件夹列表 | 目录进下一级，`.mp3` / `.wav` 开播 | 返回上一级（根目录时回首页） |
| 录音页 | 开始 / 结束录音 | 结束录音并返回 |
| 播放页 | 进控制模式（焦点在转盘上） | 停止播放并回列表 |

- 录音页待机时麦克风静止；录制中麦克风外套两圈脉动的环、右上角闪点、右边按电平亮起 8 根柱子，下面跟着已录时长。
- 录完回到待机，时长停在最后一次；再录就是新的一份 `RECnnnn.WAV`。
- `REC` 目录是卡根下的普通目录，可以从「文件夹」列表进去回放，也可以插电脑直接拿 WAV。

## 卡上格式

- 录音：`/REC/REC0001.WAV` 起，标准 44 字节 PCM 头，16 bit、单声道、16 kHz，约 32 KB/s（1 分钟 ≈ 1.9 MB）。
- 结束时先 `seek(0)` 把真正的长度写回头部，再关文件（FAT 链与目录项在这一步落盘）；
  录到一半掉电会留下一个头里长度是 0 的 WAV。
- 播放列表认 `.mp3` 与 `.wav`，WAV 只支持 16 bit PCM 的单 / 双声道（板子自己录的就是这种）。

## 已知限制

- 录音和播放不能同时：进录音页会先停掉正在放的那首（`player::stop()` + 等 TX 实例释放，最多 500 ms）。
- WAV 回放按 16 bit 直接送 I2S，8 bit / 24 bit / 浮点 WAV 会提示 `wav: unsupported header` 并跳过。
- 录音没有自动分卷也没有时长上限：按卡上剩余空间录，写卡失败就结束当前这段并标 `Failed`。
- 录音与播放都要 `nix-shell`（`threepm` 的 C 源码要交叉工具链）：

  ```bash
  nix-shell --run 'cargo run --release'
  ```
