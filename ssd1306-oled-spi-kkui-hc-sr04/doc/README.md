# doc/

| 文件 | 用途 |
|---|---|
| `hc-sr04.pdf` | HC-SR04 超声测距模块手册（ElecFreaks 版，3 页）：量程 2 cm–4 m、精度 3 mm、40 kHz 八周期载波、TRIG 10 µs 脉冲、`µs / 58 = cm`、建议测量周期 ≥60 ms |

- 来源：<https://cdn.sparkfun.com/datasheets/Sensors/Proximity/HCSR04.pdf>（SparkFun 镜像的 ElecFreaks 版）。
- 手册里的引脚丝印顺序是 `Vcc Trig Echo GND`，手上这块模块印的是 `GND VCC TRIG ECHO`；
  按**模块丝印**接，功能一一对应，别照手册那张图从左往右数。
- 手册只给「Working Voltage DC 5 V」，没给 ECHO 输出电平；5 V 供电时 ECHO 就是 5 V 推挽输出，
  进 3.3 V 的 GPIO 必须分压（接法见上一级 `README.md`）。
- 手册的 3 mm 精度是模块模拟部分的标称值，代码里 `µs / 58` 的量化步长就是 1.7 cm，别拿它当毫米级尺子。
