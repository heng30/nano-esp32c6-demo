# p169h002-ctp-lcd-ecsui-adblock

把 `esp32-c6-adblock`（Arduino C++，DNS sinkhole）移植到 **ESP32-C6 + P169H002-CTP 屏**
的 Rust 工程：blocklist 仍是存 flash（LittleFS）的按升序排列 40-bit FNV-1a 哈希表，
DNS 查询走二分查找；同时提供 WiFi STA / AP 配网门户、网页仪表盘、blocklist 上传与
远端 HTTPS 自动更新、HTTP 固件 OTA，以及触摸屏上的状态页。

## 功能

- **DNS :53**：命中拦截表（含父域后缀）或封禁客户端回 `0.0.0.0`，其余转发上游并校验
  事务 ID、问题段与来源地址；支持暂停/恢复拦截与自动到期恢复。
- **网页仪表盘** `http://c6adblock.local`（mDNS）或板子 IP：`/stats.json`、封禁客户端、
  自定义域名增删、暂停/恢复、上游 DNS 切换、blocklist 文件上传、远端自动更新。
- **配网门户**：无凭据或 STA 连不上时扫描周边 AP，开开放热点 `C6-AdBlock-XXXX`，
  DNS 劫持 + 80 端口表单；保存后重启加入目标 WiFi；开机按住 BOOT（GPIO9）清除已存凭据。
- **固件 OTA**：网页 `/update` 上传 `espflash save-image` 生成的 `.bin`，写入另一 OTA 槽
  并切换启动分区。
- **屏**：240×280 状态页（ecsui）显示拦截/允许数、域名数、客户端数、本机 IP、上游 DNS、
  RSSI、芯片温度、堆余量与运行时间；触摸底部按钮暂停/恢复拦截。
- **持久化**：`/blocklist.bin`、`/custom.txt`、`/banned.txt`、`/update.cfg`、
  `/upstream.cfg`、`/wifi.cfg` 全在 LittleFS 分区。

## 接线

与 `p169h002-ctp-lcd-ecsui-template` 完全相同（FPC-0.5-18P 转接板）：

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
| BOOT 键 | 按住开机清除 WiFi 凭据 | GPIO9（板载） |

## 配置

编辑 `src/secrets.rs`：

- `WIFI_SSID` / `WIFI_PASS` 是编译期兜底凭据；留 `YOUR_WIFI_SSID` 时直接进配网门户。
- `WEB_USER` / `WEB_PASS` 是网页 Basic Auth 凭据；`OTA_PASS` 为预留网络 OTA 口令。
  保持 `CHANGE_ME_*` 占位符时 dashboard 会亮默认凭据警告，**改完再部署**。

## 构建与烧录

```bash
cd p169h002-ctp-lcd-ecsui-adblock
cargo check
cargo build --release
```

日常只改 Rust 代码后重烧应用（**只写 `0x20000` 的 `ota_0`，不擦 flash、不动
分区表/otadata/LittleFS**，保留配网与 blocklist）：

```bash
tools/flash-app.sh /dev/ttyACM0   # 端口省略时默认 /dev/ttyACM0，也可用 PORT=... 指定
```

需要**整片重烧（含清空文件系统）**时用：

```bash
tools/flash-full.sh /dev/ttyACM0   # 擦除整片 16MB flash，重写 bootloader/分区表/otadata/app
```

`flash-full.sh` 会擦掉 LittleFS 上的 WiFi 凭据、blocklist、自定义/封禁/更新配置，
重启后固件重新格式化 LittleFS；端口同样可省（默认 `/dev/ttyACM0`）或由 `PORT=...` 指定。

首次要写入自定义分区表（`partitions.csv` + `boot_app0.bin`：nvs + otadata + `ota_0`/`ota_1` 各 3 MB +
`littlefs` 6 MB，按 16 MB flash 布局）：

```bash
espflash partition-table --to-binary -o partitions.bin partitions.csv
ELF=../target/riscv32imac-unknown-none-elf/release/p169h002-ctp-lcd-ecsui-adblock
espflash save-image --chip esp32c6 "$ELF" app.bin
espflash write-bin --port /dev/ttyACM0 --non-interactive 0xe000 boot_app0.bin
espflash write-bin --port /dev/ttyACM0 --non-interactive 0x8000 partitions.bin
espflash write-bin --port /dev/ttyACM0 --non-interactive 0x20000 app.bin
espflash reset --port /dev/ttyACM0
```

分区表里没有 littlefs 时固件会回退到 `0x420000` 的 4 MB 区间（方便 `cargo run` 临时验证），
但没有 `otadata`/双 app 槽时网页 OTA 会报 `no ota slots`。

生成并上传 blocklist：

```bash
python3 tools/build_blocklist.py blocklist.bin        # 默认 ~100k 条目
# 启动后打开 http://<板子IP>/ → BLOCKLIST — UPLOAD → 选 blocklist.bin
```

也可以设一个远端 `blocklist.bin` URL 让设备定时拉取。文件名里带小写 `www.` 的查询会先
去掉前缀；自定义域名与封禁表会立即生效。`build_blocklist.py` 的 5 字节小端哈希格式与固件
`state::fnv40` 一致（开机自检 `example.com`）。

## 实现要点

- **内存**：C6 没有 PSRAM；`HEAP_SIZE = 280 KB`，LittleFS、DNS/HTTP/mDNS 缓冲区与任务
  future 放 `.bss`，常驻 RAM 只剩一级索引（1024 项 = 5 KB）、256 项直接映射缓存与二级扫描
  缓冲（约 8 KB）。堆越界最容易出现在 ecsui + WiFi + TLS 同时工作时，调大 `HEAP_SIZE`
  前先确认链接余量（`stack` 段至少留 16 KB）。
- **LittleFS**：走纯 Rust 的 `littlefs-rust 0.1`（无需交叉 C 工具链），`PartitionStorage`
  把 `esp-storage` 的 4 KB 扇区读写包成 `Storage`；分区挂不上会先格式化一次。
- **DNS**：`src/dns.rs` 用两个 UDP socket（:53 与上游临时端口）；上游转发按事务 ID +
  问题段字节 + 来源地址/端口三重校验，迟到应答不会串下一条查询。
- **HTTP**：手写最小 HTTP/1.1（`Connection: close`，一次请求一条连接）；multipart 上传
  按块流式写 LittleFS 或 OTA flash，不整包进内存。状态变更接口要求 Basic Auth +
  `X-Requested-With: c6-adblock`（防 CSRF）。
- **HTTPS 更新**：`src/remote.rs` 走 `embedded-tls` 的 `UnsecureProvider`（不校验证书链，
  原版也是 `setInsecure()`），支持 3xx 重定向、`Content-Length` 与 chunked 传输。
- **屏**：`src/display.rs`、`surface.rs`、`touch.rs` 是 `p169h002-ctp-lcd-ecsui-template/`
  的副本，改那边要同步；`src/app.rs` 用 ecsui 绝对定位布局绑定统计信号。

## 已知限制

- 网页客户端表的 **MAC 全为 `00:00:00:00:00:00`**：原版用 lwIP ARP 表查 MAC，
  `embassy-net` 没有暴露邻居缓存，当前只按 IPv4 识别客户端。
- 原版网络 `ArduinoOTA`（`pio run --upload-protocol espota`，UDP/TCP 3232 协议）未移植；
  固件升级走网页 `/update`。
- OTA 镜像只做最小校验（首字节 `0xE9`、大小范围、长度），不做完整镜像哈希/签名校验。
- 远端 blocklist 更新仍保留旧表直到新表校验通过；LittleFS 剩余空间不足以同时放新旧两份时
  更新会失败（原版在空间不足时会先释放旧表、失败则进入 fail-open）。
- 触摸屏只占用 GPIO20/21/22 与 ecsui 帧缓冲，不提供列表页；完整的客户端/自定义域名/
  更新配置都在网页端操作。

## 文档

| 文件 | 内容 |
| --- | --- |
| `partitions.csv` | 16 MB flash 分区表（双 3 MB OTA 槽 + 6 MB LittleFS）
| `boot_app0.bin` | 初始 otadata（让 bootloader 选中 `ota_0`；来自上游 Arduino 分区布局） |
| `tools/build_blocklist.py` | 从 hosts / 纯域名 / AdGuard 规则生成 5 字节哈希 blocklist |
| `src/page.html` | 网页仪表盘 HTML（沿用原项目） |
