# ssd1306-oled-spi-kkui-mqtt

SSD1306 128×64 OLED（7 针 SPI）+ B103267 摇杆的确定键 + `minimq` 的 **MQTT 3.1.1 客户端**：
板子以 STA 连 `R3` 热点，主动用 **TCP + TLS 1.3** 连上位机进程 [`mqtt-desktop`](../mqtt-desktop/)
里嵌的 broker（8181 端点），订阅 `c6/inbox`、每 5 秒发一条 `c6/telemetry`，摇杆确定键再发
一条 `c6/button`。首页只有一个 MQTT 入口，短按进入、长按退回（摇杆两轴不可用，原因见
文末「已知限制」）。
屏上的 MQTT 页显示链路状态、broker 地址、最近一条消息和收发计数。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- MQTT：`minimq 0.13`——no_std、无 alloc、async 会话，协议 3.1.1 干净会话、QoS 0、
  keepalive 30 s
- 传输：`embassy_net` 的 `TcpSocket` 外面包一层 `embedded-tls 0.19`（TLS 1.3，
  `Aes128GcmSha256`）；两者都实现 `embedded_io_async` 的 `Read + Write + ErrorType`，
  所以 `minimq` 看到的就是一个普通字节流。**只加密、不校验证书链**（见文末「已知限制」）
- UI：`kk-ui-rs 0.6`；画布就是屏的 GDDRAM，整帧一次 `draw`；输入是摇杆的 SW 一根线
  （短按 = 确定、长按 = 返回，消抖与长短按都在 `kk-ui` 里）
- 日志：`defmt` over RTT（不是串口）

## 拓扑

```mermaid
flowchart LR
  host["上位机<br/>mqtt-desktop<br/>rumqttd broker :8080 明文 / :8181 TLS<br/>+ rumqttc 看板"]
  ap["R3 热点"]
  board["ESP32-C6<br/>这个示例<br/>minimq client"]
  host -. "(1) broker 挂在 R3 网段" .- ap
  ap <-->|"(2) DHCP"| board
  board -->|"(3) TCP 8181 + TLS 1.3（自签证书）"| host
  board -->|"PUBLISH c6/telemetry 每 5 s<br/>PUBLISH c6/button 按键时"| host
  host -->|"PUBLISH c6/inbox"| board
```

broker 不在板子上：C6 只有 512 KB SRAM，跑一个 broker 不划算，进程内嵌 `rumqttd` 更省事。

## 主题

| 方向 | 主题 | 载荷 | 触发 |
|---|---|---|---|
| 板子 → 上位机 | `c6/telemetry` | `uptime=<秒> seq=<序号>` | 每 5 秒 |
| 板子 → 上位机 | `c6/button` | `counter=<累计按键次数>` | MQTT 页短按确定 |
| 上位机 → 板子 | `c6/inbox` | 任意文本（屏上截到 32 字节） | `mqtt-desktop -p` |

全部 QoS 0，丢了不重发；`c6/#` 一条过滤器就能看全。

## broker 地址

`src/mqtt.rs` 顶部的 `BROKER_IP` / `BROKER_PORT` 必须指向上位机在 R3 网段的地址（当前写的是
实测值 `192.168.175.161:8181`，换机器/换网络要改；`8181` 是 `mqtt-desktop` 的 TLS 端点）：

```bash
ip -4 addr show | grep 'inet 192.168'     # 在跑 mqtt-desktop 的机器上看
```

端口用 `8181`（TLS）/ `8080`（明文）而不是 MQTT 惯例的 1883 / 8883：开发机的防火墙只放行
`1935 / 8080 / 8181 / 9090`，连 1883 会立刻收到 RST（板上表现为
`tcp connect: "ConnectionReset"`）。要换端口就同时改 `BROKER_PORT` 与上位机的 `--tls-port`，
并确认它在放行列表里。

改完 `cargo run --release`。板子自己拿到的地址会打在日志里（`wifi up` 之后），MQTT 页第二行
显示的是它要连的 broker——连不上先看这一行对不对。

## 接线

与 [`ssd1306-oled-spi-kkui-template`](../ssd1306-oled-spi-kkui-template/README.md) 完全相同。

### 屏（7 针 SPI 模块，丝印 `GND VCC D0 D1 RES DC CS`）

| 屏丝印 | C6 | 说明 |
|--------|----|------|
| GND | GND | |
| VCC | 3V3 | 3.3 V，**不要接 5 V** |
| D0 / SCL / CLK | GPIO18 | SPI 时钟（SCLK） |
| D1 / SDA / MOSI | GPIO19 | SPI 数据（MOSI） |
| RES | GPIO20 | 复位，低有效 |
| DC | GPIO10 | 数据/命令选择，低=命令 |
| CS | GPIO11 | 片选，低有效 |

4 针 I2C 模块（只有 GND/VCC/SCL/SDA）不能用：这里走 SPI，模块必须能把 DC 引出来。

### 摇杆（B103267 / KY-023）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| +5V | 供电（丝印写 5V，实际给 3.3 V） | 3V3 |
| VRX | X 轴模拟电压 | **不用**（ADC1 被 radio 占了，见「已知限制」） |
| VRY | Y 轴模拟电压 | **不用** |
| SW | 按键，按下对地闭合 | GPIO21（内部上拉） |

- 只接了 SW，两轴（GPIO2 / GPIO3）可以完全不接：`WifiController::new()` 一起来，
  ESP32-C6 的 SAR ADC 就只剩恒定轨值，摇杆推不推都一样。
- 供电接 5 V 会让电位器满偏输出超出 ADC 量程，丝印的 `+5V` 必须接 3V3。

## 操作

首页只有一个入口（MQTT），按一下就进去；因为摇杆上/下不可用，这里没有别的入口可翻。

进 MQTT 页之后：

- **短按确定**：发一条 `c6/button`，页面留着；
- **长按确定**（≥ 400 ms）：退回首页（kk-ui 的 `InputAction::Back`）。

## 运行

先起上位机（它同时是 broker 和看板）：

```bash
cd ../mqtt-desktop && cargo run
```

再烧板子：

```bash
cargo run --release
```

RTT 日志正常时是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] kk_ui init: ok canvas=128x64, broker 192.168.175.161:8181
[INFO ] joined `R3`
[INFO ] local ip 192.168.175.147
[INFO ] tcp connected to broker
[INFO ] tls handshake done
[INFO ] Connected with a fresh broker session
[INFO ] mqtt up, subscribed `c6/inbox`
[INFO ] <- `c6/inbox` [104, 101, 108, 108, 111]
[INFO ] -> `c6/button` counter=1
[INFO ] keys=04
[INFO ] keys=00
```

（上面这串是实测输出；`local ip` 是 DHCP 分给板子的地址，broker 连不上时先对照它和
`BROKER_IP` 是不是同一个网段。）

上位机侧看到的是：

```text
broker listening on 0.0.0.0:8080
subscribed ["c6/#"], waiting for messages
[c6/telemetry] uptime=5 seq=1
[c6/button] counter=1
```

往屏上推一行字：

```bash
cd ../mqtt-desktop && cargo run -- -p c6/inbox:hello
```

## 已知限制

- **TLS 只加密、不校验证书链**：板端用 `embedded-tls` 的 `UnsecureProvider`——no_std 下没有
  可信时钟，链验证要 `webpki` + 时间，所以这层只保证链路加密，中间人仍可冒充 broker。
  上位机那一侧（`rumqttc` + rustls）是**真的在校验** `certs/ca.crt` 与 SAN。
- **随机源是芯片 RNG 外设而不是 TRNG**：`TrngSource` 要独占 ADC1 且不能跨任务共享，所以
  只能在 `Rng` 外面包一层 `TlsRng` 声明 `CryptoRng`（WiFi 起来后 radio 会给 RNG 喂熵）。
- **摇杆两轴上不了**（重要）：ESP32-C6 只有一路 SAR ADC，`WifiController::new()` 一初始化，
  radio 的 PHY 就把它接管了，两个通道此后恒定读到轨值 `4081`（实测：开机采中心值还是
  `x=3825 y=3953`，之后一秒都不到就死在 `4081`，推摇杆读数一动不动）。换三种写法都不行——
  ADC 建在 `WifiController::new()` 之前、之后，以及在建之前用 `TrngSource::new` + 立刻
  `drop` 把 SAR 的 PCR 寄存器写回默认态（这一下能恢复几十毫秒，随后又被抢走）。根子是
  esp-hal 1.2.3 没有移植 ESP-IDF 的 `sar_periph_ctrl` / modem clock 抢锁（IDF 侧对应
  *"Fixed wrong ADC reading issue caused by ADC and WiFi power conflict on ESP32C6"*），
  应用层没有干净的绕法。所以本示例的输入只用 SW 这一根数字线，`src/button.rs` 不碰 ADC。
- **只有 QoS 0**：broker 没收到就是没收到，没有重传。
- `minimq` 的 MQTT 缓冲是 512 B 收 / 1 KB 发，超长的入站消息会被 broker 侧拒绝，`c6/inbox`
  的载荷请控制在 32 字节内（屏上也只能显示这么多）。
- 断线重连是 2 秒一次、无退避；握手失败、keepalive 超时都走同一条路。
