# ssd1306-oled-spi-kkui-zigbee

SSD1306 128×64 OLED（7 针 SPI）+ B103267 摇杆 + [`panweave`](https://crates.io/crates/panweave)
的 **ZigBee 协调器**：上电建 PAN、每 60 s 刷一次入网窗口（BDB 窗口本身 180 s，等于常开），屏上第二页是网络状态卡。
PC 侧上位机 [`zigbee-desktop`](../zigbee-desktop/) 跑真 ZigBee 路由器与端节点，
通过 **UART0（板载 CH343，GPIO16/17，2 Mbaud）**与板子交换 802.15.4 MAC 帧。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 协议栈：`panweave 0.5`（`crypto-software`）——NWK / APS / ZDO / ZCL / BDB 3.1 都是它的实现，
  板端只负责把 `MacAction` 执行掉、把收到的帧喂回去（sans-io）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`；首页 设置 / ZigBee / 关于，ZigBee 页是自绘的状态卡
- 日志：`defmt` over RTT（数据链路走 UART0，探针不受影响，日志照常看）

## 拓扑

```mermaid
flowchart LR
  board["ESP32-C6<br/>本示例<br/>Coordinator (PAN 中心)"]
  host["zigbee-desktop<br/>虚拟媒介 + 串口桥"]
  rtr["虚拟 Router"]
  ed["虚拟 EndDevice"]
  board <-->|"UART0 (CH343)<br/>MAC 帧 / 信道通知"| host
  host <-->|"VirtualMedium"| rtr
  host <-->|"VirtualMedium"| ed
  rtr <-.->|"星型时挡掉<br/>网状时保留"| ed
```

- **星型**：端节点与协调器直连，一跳。
- **网状**：端节点到协调器的直连被挡掉，只能经路由器两跳（`Device_annce` 与 ZDO 请求都要过路由器）。
  注意 permit-join 是**按设备**的：协调器开了窗口不代表路由器也开，上位机在路由器入网后还会让它自己
  `open_network()`，否则端节点挂在路由器上会一直拿不到密钥（对端报 `NoKey`）。

节点之间走的是 panweave 的真协议栈，只有「空气」换成了串口 + 虚拟媒介：
C6 的 802.15.4 射频在 `esp-radio 1.0.0-beta.1` 里与 WiFi 互斥，而本仓只有一块板，
PC 也没有 802.15.4 射频，所以真机上没法让三个真节点互听。

## 接线

屏与摇杆的接线与 [`ssd1306-oled-spi-kkui-template`](../ssd1306-oled-spi-kkui-template/README.md)
**完全相同**（屏 SCLK=GPIO18 / MOSI=GPIO19 / RES=GPIO20 / DC=GPIO10 / CS=GPIO11，
摇杆 VRX=GPIO2 / VRY=GPIO3 / SW=GPIO21），不重复列。

数据链路走板载 CH343P 那颗 Type-C（`/dev/ttyUSB*` 或 `/dev/ttyACM*`），UART0 用默认引脚，
固件里显式写成 GPIO16 = U0TXD、GPIO17 = U0RXD，**不用再接线**：

| 板子 | 上位机 |
|---|---|
| GPIO16 (U0TXD) → CH343P → Type-C | `/dev/ttyACM1`（CH343，编号会变） |
| GPIO17 (U0RXD) ← CH343P ← Type-C | 同上 |
| 原生 Type-C（`USB_SERIAL_JTAG`） | 留给 `probe-rs` 烧录 / RTT 日志 |

波特率 2 Mbaud，两边必须一致（固件 `UART_BAUD`、上位机 `--baud`）。

## 串口帧协议

与 `zigbee-desktop/src/link.rs` 必须一致：

| 方向 | 格式 |
|---|---|
| 双边 | `[0xA5, kind, len, payload...]` |
| 板子 → PC | `kind = 0`：MAC 帧（不带 FCS，≤125 字节） |
| 板子 → PC | `kind = 1`：信道通知，载荷 1 字节，虚拟媒介要跟着换信道，否则帧全被丢 |
| PC → 板子 | 只有 `kind = 0` |

## 每秒一个累积计数器

协调器每秒给**最近一个入网的设备**发一帧应用数据，payload 就是 `u32` 小端计数器：

| 项 | 值 |
|---|---|
| 端点 | 1（On/Off Light，`endpoints::device_into` 就地填进节点表） |
| cluster | `0xFC00`（manufacturer-specific 段的自定义 cluster） |
| 命令 | cluster-specific `0x00` |
| 方向 | server → client |
| 间隔 | 1000 ms，`src/zigbee.rs` 的 `COUNTER_INTERVAL_MS` |

对端只要注册了 1 号端点就能收到；自定义 cluster 在接收端没有实例，panweave 会把它当作
**响应**上报（`StackEvent::ZclResponse`），所以上位机两种事件都认。

## 屏上的状态卡

```text
OPEN PAN 0x1A2B
ch11 addr 0x0000
kid1 last 0x796F
t12 r9 c345
```

第一行在没建好网时是 `FORMING`；`kid` 是已授权的子设备数，`last` 是最近一个子设备的短地址，
`t`/`r` 是串口上的收发帧数，`c` 是已经发出去的累积计数器。数据来自 `src/zigbee.rs` 里对 `StackEvent` 的处理，
页面只读 `app::VIEW`。

## 运行

两边的顺序无所谓：板子每 60 s 刷一次入网窗口，上位机随时 steering 就成。

```bash
# 1. 板子（需要探针，日志走 RTT）
cargo run --release

# 2. 上位机（另一条 USB 线接 CH343 那颗 Type-C）
cd ../zigbee-desktop
cargo run --release -- --topology mesh
# 串口省略时自动找 1a86:55d3；显式指定用 --serial /dev/ttyACM1
# 打开串口时 DTR 会复位板子，板子重启后重新建网，属预期现象
```

## 已知限制

- **没有用射频**。这是本示例最大的妥协：`Radio` 那一段被换成了串口，协议栈是真的，波形不是。
  换两块 C6（或一块 C6 + 一个 802.15.4 dongle）时，把 `src/zigbee.rs` 里
  `run_actions` / `pump_link` 换成 `esp-radio` 的 `ieee802154` 驱动
  （`esp-radio` 要开 `unstable` + `ieee802154`，并且**不能同时开 WiFi**），协议层一行都不用改。
- 上位机一打开 CH343，DTR 会把板子复位（`ESP-ROM:esp32c6…` 横幅会混进串口，协议靠 `0xA5`
  帧头重同步，不会被当成帧）；板子重启后重新建网，上位机在下一个入网窗口 steering 即可。
- 持久化用 `MemoryStorage`（RAM），复位后 PAN、信道、密钥全部重来；`TestRng` 是确定性伪随机，
  密钥可预测——都只适合演示。
- 入网窗口走 `Stack::permit_join_network(180)`（直写 NIB + 广播给路由器）而**不是** BDB 的
  `open_network()`：后者在 commissioning procedure 忙时返回 `Node(Busy)` 且**不延长窗口**，
  周期调用等于没刷，上位机晚起就会吃到 `JoinFailed(NotPermitted)`。
- 能量检测恒返回 0（串口上量不到能量），所以建网固定落在主信道列表的第一个信道（11）。
