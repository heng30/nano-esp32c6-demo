# mp3-desktop

[`../ssd1306-oled-spi-kkui-mp3/`](../ssd1306-oled-spi-kkui-mp3/README.md) 的上位机：
通过 USB CDC（板子的原生 USB 口，`/dev/ttyACM*`）列目录、切目录、删文件、上传与下载 MP3。

## 用法

```bash
cargo run --release -- ls                       # 一条命令，执行完就退
cargo run --release                             # 进 REPL，一行一条命令
cargo run --release -- --port /dev/ttyACM0 ls   # 指定串口
```

命令（REPL 与命令行一致）：

| 命令 | 作用 |
|---|---|
| `ls` | 列当前目录：`D <大小> <名字>` / `F <大小> <名字>`，最后一行为 `OK <条数>` |
| `cd <名字>` | 进子目录；`cd ..` 退一级，`cd /` 回根 |
| `pwd` | 打印板子上的当前路径 |
| `rm <名字>` | 删一个文件或**空**目录（非空目录回 `ERR directory not empty`） |
| `mkdir <名字>` | 建一个空子目录（8.3 短名） |
| `upload <本地> [远端名]` | 上传；不给远端名就把本地文件名压成 8.3 短名（`My Long Song.mp3` → `MYLONGSO.MP3`） |
| `download <远端> [本地路径]` | 下载；不给本地路径就用远端文件名 |
| `help`、`quit` | REPL 内使用 |

上传 / 下载的进度条写 stderr，结果写 stdout。板子只认 FAT 的 8.3 短名（大写、主体 ≤8、扩展名 ≤3，
非法字符换 `_`），所以 `upload` 默认帮你转换，转了之后打印的是板子上的名字。
命令与文件名的分隔是第一个空格，**名字里的空格原样保留**（`upload song.mp3 My Song.mp3`）。

## 协议

与固件 `ssd1306-oled-spi-kkui-mp3/src/link.rs` 一一对应，改一边要同步另一边：

```text
ls                    ->  D <size> <name> / F <size> <name> … 然后 OK <count>
cd <name> | cd .. | cd /
                      ->  OK
pwd                   ->  OK <path>
rm <name>             ->  OK（文件或空目录）
mkdir <name>          ->  OK
upload <name> <size>  ->  READY <块大小>，之后主机反复「发 DATA <n> 行 + n 字节」，
                         板子每块落盘回 OK；全部收完再回一次 OK
download <name>       ->  OK <size>，之后跟 <size> 字节原始数据
```

出错一律回 `ERR <reason>`。分块是为了给这条 CDC 加流控：一次性灌几百 KB 会把板子的
RX FIFO 冲爆、丢字节，板子就永远等不满 `size`。`--baud` 对原生 USB CDC 无效，只有拿 UART 接板子时才需要。

## 说明

- 依赖 `clap`（命令行）与 `serialport 4.10`（关掉 `libudev`，走 sysfs 枚举，不需要 udev 头文件）。
- 不给 `--port` 时自动挑第一个 USB 串口；板子同时插着 CH343 与原生 USB 时应显式指定 `/dev/ttyACM0`。
- 打开串口不会复位板子（板子的 RTT 日志仍在探针那条路上），但重插 USB 后设备号可能变。
