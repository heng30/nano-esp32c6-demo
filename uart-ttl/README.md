# uart-ttl

外部 USB-TTL 模块（CH340 / CP2102 / PL2303 之类）经 **UART1** 与板子通信：收到什么原样吐回去，
每秒再主动发一行心跳。用来验证「板子 ↔ 上位机」这条串口线是不是通的。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 串口：UART1，**115200** 8N1，异步收发（`read_async` + `embedded_io_async::Write`）
- 日志：`defmt` over RTT（**不是串口**，串口工具里看不到日志）

## 为什么不用 GPIO16/17

GPIO16/17 是 UART0 的默认脚，**板载 CH343P 固定焊在这两个脚上**。它由板载 3V3 供电，即使自己那个
Type-C 不插，TXD 也一直在推挽输出空闲高电平（实测把 GPIO17 当普通输入采样，500 ms 窗口里
`flips=0 high=416666`，恒高；往外部模块灌 2000 字节也一个跳变都没有）。外部模块的 TXD 接上去
就是和它硬顶，打不过就是打不过，现象是「心跳能收（GPIO16 是板子输出，两个输入并联不冲突）、
但发不进来」。所以走 UART1，落在没人用的 GPIO4/GPIO5。

## 接线

| USB-TTL 模块 | C6 | 说明 |
|---|---|---|
| GND | GND | **必须共地**，不共地收到的全是乱码 |
| TXD | GPIO5 | 模块发 → 板子收（U1RXD） |
| RXD | GPIO4 | 板子发 → 模块收（U1TXD） |
| VCC | **不接** | 模块自己有 USB 供电；接 5V 也不要接到 C6 的 3V3 上 |

模块的 I/O 电平选 **3.3 V**（有 5V/3.3V 跳线的一定拨到 3.3 V）。

## 跑

```bash
cd uart-ttl
cargo build --release
espflash flash --chip esp32c6 --port /dev/ttyACM0 \
  ../target/riscv32imac-unknown-none-elf/release/uart-ttl
```

espflash 会一次写入 bootloader + 分区表 + app，烧完自动复位，**板子独立运行**，不占探针。

回显一起消失；`probe-rs download` 直烧 ELF 段也不行，这条固件走 IDF bootloader 布局，烧完起不来。

要看 RTT 日志时另开一个终端挂上去（不影向板子运行）：

```bash
probe-rs attach --chip=esp32c6 target/riscv32imac-unknown-none-elf/release/uart-ttl
```

另开一个终端：

```bash
# 收发都在一个终端里：打一行回车，板子原样吐回来，每秒还插一行 [hb]
picocom -b 115200 /dev/ttyUSB0
# 本机没装的话直接走 nix：
# nix shell nixpkgs#picocom -c picocom -b 115200 /dev/ttyUSB0
```

屏上（串口终端里）应该看到：

```
hello
[hb] up=3s rx=7B
```

`[hb]` 是心跳，`up` 是开机秒数，`rx` 是累计收到的字节数。心跳会插进回显流中间，这是有意的：
不插的话没有数据时根本分不清是「板子没发东西」还是「线没接对」。

## 排错

| 现象 | 原因 |
|---|---|
| `lsusb` 里根本没有新设备 | USB 线是充电线（只有电源两芯），或插的是不通数据的口/扩展坞。设备都没枚举，跟驱动无关 |
| 一个字节都没有 | TXD/RXD 反了，或者没共地 |
| 只有乱码 | 波特率不对（固件 115200），或模块电平跳线在 5 V |
| 能收不能发 | 模块 RXD 没接到 GPIO4 |
| RTT 没日志 | 正常现象——日志走 RTT，不串口 |
| 一插上就复位 | 模块的 DTR/RTS 接到了板子的 EN/IO0；本仓的自动复位电路只在板载 CH343 那条路上，外接模块一般不会，但别把模块的 DTR 接到 S2 |
