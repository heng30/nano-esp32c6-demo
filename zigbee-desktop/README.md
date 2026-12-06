# zigbee-desktop

[`ssd1306-oled-spi-kkui-zigbee`](../ssd1306-oled-spi-kkui-zigbee/) 的上位机：板子是 PAN 协调器，
这里在 PC 上跑 **虚拟路由器 + 虚拟端节点**，两边经 **UART0（板载 CH343，2 Mbaud）**交换
802.15.4 MAC 帧。

- 协议栈：`panweave 0.5`（开 `std`）——与板端同一份 NWK / APS / ZDO / ZCL / BDB 实现
- 媒介：`panweave` 自带的 `VirtualMedium`；槽位 0 是板子（帧走串口），槽位 1、2 是 PC 侧节点
- 时间：虚拟时钟跟着 `std::time::Instant` 走，与板子的真实时钟同步
- 串口：`serialport 4.10`（关 `libudev`，走 sysfs 枚举），设备名形如 `/dev/ttyACM1`
- 节点身份：每次运行按启动时刻派生一对新 IEEE 地址——协调器里还留着上次同名设备的旧记录时，
  地址分配与密钥下发会走到失效的短地址上，对端表现是反复 `JoinFailed(NoKey)`

## 拓扑

```mermaid
flowchart LR
  board["板子<br/>Coordinator"]
  host["zigbee-desktop<br/>（本 crate）"]
  rtr["Router<br/>0x00EE..0002"]
  ed["EndDevice<br/>0x00EE..0003"]
  board <-->|"UART0 (CH343, 2 Mbaud)"| host
  host <-->|VirtualMedium| rtr
  host <-->|VirtualMedium| ed
```

- `--topology star`：只起端节点，`steer()` 直接找协调器，一跳。
- `--topology mesh`（默认）：先起路由器等它入网，再让它自己 `open_network()`（permit-join 是按设备
  的，协调器开窗口不等于路由器开），然后用 `VirtualMedium::block` 把「端节点 ↔ 协调器」这条直连挡掉，
  端节点只能经路由器两跳入网。

## 运行

```bash
# 先烧板子
cd ../ssd1306-oled-spi-kkui-zigbee && cargo run --release

# 再起上位机（另一条 USB 线接 CH343 那颗 Type-C）；--serial 省略时自动找 1a86:55d3
cargo run --release -- --topology mesh --seconds 90
```

日志是 panweave 的 `Event` 原始 Debug 输出：`[router] Stack(Joined { .. })`、
`[end] Stack(DeviceAnnounce { .. })` 这类；板子每秒发的累积计数器单独打一行
`[end] counter 123`——**这就是"当前收到的数字"**，1 秒涨 1。结束时会打出虚拟媒介的帧数
与两个节点的短地址。

计数器帧走 ZigBee 网络（自定义 cluster `0xFC00` + cluster-specific 命令 `0x00`，payload 为
`u32` 小端），不是串口旁路；网状拓扑下它要经路由器两跳才能到端节点。

## 参数

| 参数 | 默认 | 说明 |
|---|---|---|
| `-s, --serial <PATH>` | 自动（VID 1A86） | 板子的 CH343 串口设备，例如 `/dev/ttyACM1`（编号会随插拔互换，先用 `ls -l /dev/serial/by-id/` 确认） |
| `-b, --baud <N>` | 2000000 | 必须与固件 `UART_BAUD` 一致 |
| `-t, --topology <star\|mesh>` | `mesh` | 见上 |
| `--seconds <N>` | 90 | 跑多久后退出 |

## 串口协议

`[0xA5, kind, len, payload...]`，与固件 `src/link.rs` **必须一起改**：
`kind` 0 = MAC 帧，1 = 信道通知（板子换信道时下发，虚拟媒介跟着换）。

## 测试

```bash
cargo test
```

覆盖分帧解析的三条路径：噪声前缀重同步、半帧等待、坏长度字段后重新找帧头。
