# DHT11 温湿度传感器

3 针模块（GND / VCC / DAT）只有一根数据线，走自定义单总线协议：主机拉低 ≥18ms 当起始信号，
传感器回一段应答脉冲，然后逐位用**高电平宽度**区分 0（26–28µs）和 1（70µs）。ESP32-C6 +
esp-hal 引脚位操作驱动，每 2.5s 读一次，温湿度打印到 defmt 日志。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 日志：`defmt` over RTT（不是串口）

## 接线

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| VCC | 供电 | 3V3 |
| DAT | 单总线数据（模块自带 10kΩ 上拉） | GPIO18（内部上拉，读位时切输入） |

- DAT 选 GPIO18：避开 USB 12/13、strapping 8/9/15、串口 16/17。
- 供电别接 5V——模块的上拉电阻会把 DAT 拉到 VCC，超 GPIO 耐压。
- 模块自带 10kΩ 上拉就够了；裸传感器要自己串 4.7–10kΩ 到 3V3，只靠内部上拉（约 45kΩ）
  边沿会很软，读数容易校验失败。

## 运行

```sh
cargo run --release      # probe-rs 烧写并挂 RTT
```

预期日志（**未上板实测**，只有编译验证过）：

```
dht11 ready
humidity=45%RH temperature=24C
humidity=45%RH temperature=24C
```

读失败（超时或校验和不符）打 `read failed: Timeout("bit start")` 之类，下一轮自动重试。

## 实现要点

- `Flex` 引脚一根线两用：起始信号阶段开输出驱动，发完 `set_output_enable(false)` 释放成
  上拉输入，之后就只读。
- 计时靠 `esp_hal::time::Instant` 轮询：`wait()` 等指定电平，同时返回等到的时长，
  高电平时长 > 45µs 判 1。没有用中断，也没有用 RMT。
- **时序敏感，必须 `--release`**：数字是微秒级，dev profile 的轮询循环慢到会漏掉脉冲。
- 每步都有 200µs 超时，传感器没接/接错时会打超时而不是死等。

## 手册

`DHT11.pdf`（D-Robotics 英文翻译版，10 页，奥松原版数据手册）：供电 3–5.5V、
湿度 20–90%RH ±5%、温度 0–50°C ±2°C、采样间隔 ≥1s。已导入 `hardware_search` 索引，
查时序/电气参数直接搜 `dht11`。
