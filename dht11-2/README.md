# DHT11 温湿度传感器（`lib/dht11` 驱动版）

和 [`dht11/`](../dht11/README.md) 接同一颗传感器、同一根线，但时序不写在例子里，而是走本仓的
[`lib/dht11`](../lib/dht11/src/lib.rs)——crates.io 上 `dht11 0.3.1`（plorefice/dht11-rs）的
embedded-hal 1.0 移植版。每 2.5s 读一次，温湿度打印到 defmt 日志。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 日志：`defmt` over RTT（不是串口）

## 接线

与 [`dht11/`](../dht11/README.md) 完全相同：

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| VCC | 供电 | 3V3 |
| DAT | 单总线数据（模块自带 10kΩ 上拉） | GPIO18（内部上拉，`set_high` 时关掉输出驱动） |

## 运行

```sh
cargo run --release      # probe-rs 烧写并挂 RTT
```

预期日志：

```
dht11 (lib/dht11) ready
humidity=59.0%RH temperature=27.9C
```

失败时打 `read failed: timeout` / `read failed: crc mismatch`，下一轮自动重试。

## 为什么还要一层引脚包装

`lib/dht11` 的引脚约束是 embedded-hal 1.0 的 `InputPin + OutputPin`，其中
**`set_high()` 必须是开漏「释放总线」语义**（单总线靠上拉抬电平，推挽输出高会和传感器的下拉对打）。
esp-hal 的 `Flex` 正好能分开开关输出驱动与输入缓冲，所以 `src/main.rs` 里的 `Dht11Pin` 把它包成：

- `set_low()` → 定电平后 `set_output_enable(true)`
- `set_high()` → `set_output_enable(false)`（释放，靠上拉）

延时直接用 `esp_hal::delay::Delay`，它已实现 embedded-hal 1.0 的 `DelayNs`，不需要包装。

## 实现要点

- 位判定是库内 `wait_for_pulse()` 数 `delay_us(1)` 的循环次数，26–28µs 与 70µs 的比值够大，
  C6 上判得出来；抗中断能力不如 `dht11/` 里直接读 `Instant` 的写法。
- `Measurement` 的单位是十分之一（`temperature: i16`、`humidity: u16`），日志里拆成整数 + 一位小数。
- 上游 0.3.1 只用开漏引脚语义、不支持 esp-hal 的 1.0 trait，`lib/dht11` 的改动就是把 trait 换成
  1.0、删掉只对 Cortex-M 有效的 `dwt` 特性；时序与算法与上游逐行一致。
