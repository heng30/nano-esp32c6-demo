# p169h002-ctp-lcd-imu

在 **P169H002-CTP**（1.69 寸 240×280 IPS，ST7789V 驱动）上跑 [ecsui](../ecsui)，
把 **MPU-6050** 六轴姿态画成一架跟着板子转的**彩色喷气客机**（白机身、深蓝腰线、
深色舷窗与驾驶舱玻璃、灰色机翼、四台翼下发动机），背景是黑色星空与地球夜面/城市灯光，
星空与灯光向后（左）视差滚动制造向前飞行的视差；**红 / 绿 / 蓝三根机体坐标轴**放在右上角
52×52 的深色角标底板里（X / Y / Z，上方有同色图例），不再压在飞机上；**滑动屏幕**可以
左右改变相机偏航角、上下改变相机俯仰角（镜头视角），下半屏是加速度、角速度、倾角与
片上温度四行读数。

| 项目 | 规格 |
| --- | --- |
| 屏型号 | P169H002-CTP（P&O / Polcd） |
| 分辨率 | 240 × 280，RGB 竖条纹，262K 色 |
| 显示驱动 | ST7789V，4 线 SPI |
| 传感器 | MPU-6050 / MPU-6500（InvenSense，3 轴加速度 + 3 轴陀螺 + 片上温度） |
| 传感器接口 | I2C，7 位地址 0x68（ADO 接 GND） |
| 触摸 | 电容单点 CST816T（I2C，地址 0x15，GPIO20/21 软件 bit-bang） |
| 供电 | 3.3 V |

## 接线

屏走 18 pin、0.5 mm 间距 FPC，配 `FPC-0.5-18P` 转接板出 2×7 排针。转接板丝印只有 14 个名字：
`TRST TINT TMISO GND PWR SCK DC` / `TSCL BUSY TSDA VCC CS SDA RST`。
触摸用 CST816T（I2C 地址 0x15）：`TSCL` / `TSDA` / `TRST` 接 GPIO20 / 21 / 22，
`TINT` / `TMISO` / `BUSY` 不接。

| 转接板 | 功能 | ESP32-C6 |
| --- | --- | --- |
| GND | 地 | GND |
| VCC | 逻辑电源 3V3 | 3V3 |
| PWR | 背光使能，**高电平点亮** | GPIO19 |
| SCK | LCD SPI 时钟 | GPIO6 |
| SDA | LCD SPI 数据（MOSI） | GPIO7 |
| CS | LCD 片选 | GPIO10 |
| DC | LCD 命令/数据选择 | GPIO11 |
| RST | LCD 复位 | GPIO18 |
| TSCL | 触摸 I2C 时钟（软件 bit-bang） | GPIO20 |
| TSDA | 触摸 I2C 数据（软件 bit-bang） | GPIO21 |
| TRST | 触摸复位 | GPIO22 |
| TINT | 触摸中断 | 不接（轮询寄存器） |
| TMISO / BUSY | SPI 触摸预留 | 不接 |

MPU-6050 模块（GY-521 那种 8 脚板）：

| 模块脚 | 功能 | ESP32-C6 |
| --- | --- | --- |
| VCC | 电源 | 3V3 |
| GND | 地 | GND |
| SCL | I2C 时钟 | GPIO2 |
| SDA | I2C 数据 | GPIO3 |
| ADO | 地址选择，**接 GND 才是 0x68** | GND |
| XDA | 辅助 I2C 数据（外挂磁罗盘用） | 不接 |
| XCL | 辅助 I2C 时钟 | 不接 |
| INT | 数据就绪中断（本示例轮询） | 不接 |

- **VCC 接 3V3**：模块把 SDA/SCL 上拉到 VCC，接 5 V 会把总线拉到 5 V，超 C6 的 IO 耐压。
- **C6 只有一个 I2C0**：MPU-6050 用硬件 I2C0（GPIO2/3），触摸 CST816T 用 GPIO20/21
  开漏软件 I2C（约 100 kHz）；屏占用的 GPIO6 / 7 / 10 / 11 / 18 / 19 与触摸 20 / 21 / 22
  全部避开。板子排针上剩下的可用脚只有 GPIO0–5（12 / 13 是 USB、16 / 17 是 UART0、
  8 是板载 WS2812B、9 是 BOOT 键、15 是 JTAG 源 strapping），传感器取 **GPIO2 / GPIO3**：
  两者都不是 strapping 脚，C6 上它们的第二功能（FSPIQ / FSPICS…）本示例没用到。
- ADO 悬空时地址不确定，模块会时灵时不灵；接 GND（0x68）或接 3V3（0x69）二选一，
  接 3V3 要把 `src/mpu6050.rs` 顶部的 `ADDRESS` 改成 0x69。
- 全部信号 3.3 V，屏和触摸 IC 都没有 5 V 耐受。

## 依赖

界面框架 `ecsui` 不在本仓，根 `Cargo.toml` 里是 `ecsui = { path = "../ecsui" }`，
指向与本仓并列的 `ecsui` 工作副本；没有这份源码时本示例编译不过。

## 运行

```bash
cd p169h002-ctp-lcd-imu
cargo run --release      # 构建 + 烧录 + RTT 日志
```

正常开机日志：

```
[INFO ] st7789 ready 240x280
[INFO ] touch: cst816t
[INFO ] mpu6050 whoami=0x70
[INFO ] mpu6050 ready
```

`whoami` 打 0x68 是 MPU-6050、0x70 是 MPU-6500，两个都算正常。
传感器不通时是 `mpu6050 not found on i2c0, check SCL/SDA/ADO and module power`，
之后每 128 帧一条 `mpu6050 read failed`；此时飞机停在初始姿态、四行读数全是 0。

## 实现要点

- **芯片 ID 实测是 0x70 不是 0x68**：市面上标着 MPU-6050 的模块多数焊的是 **MPU-6500**，
  两者 `WHO_AM_I`（0x75）分别读 0x68 / 0x70，而 0x3B 起的测量寄存器与 0x6B 的电源管理完全一致，
  所以驱动照 MPU-6050 写就行。`init()` 两个 ID 都收，别按 0x68 硬判（否则会误报 not found）。
- **传感器驱动**：`src/mpu6050.rs` 是寄存器级的，只做「复位 → 配量程 → 突发读 14 字节」。
  量程固定 ±2g（16384 LSB/g）与 ±250 °/s（131 LSB/(°/s)），DLPF 44 Hz、采样率 200 Hz。
  `read()` 返回的都是定点整数（mg / 0.1 °/s / 0.1 °C），界面不用再换算。
- **采样系统**：`src/app.rs` 的 `#[ecsui::system] sample_sensor` 每帧（8 ms）读一次，
  写进一枚 `Signal<Readout>`，飞机与四行文字全是它的绑定。读失败就 `return`，
  保留上一帧姿态，不会因为一次 I2C 抖动把画面清零。
- **姿态算法**：横滚 / 俯仰由加速度反算（静止时只测到重力，不漂）；偏航没有参考量，
  只能对 Z 轴陀螺积分，**会缓慢漂移** —— 这是 MPU-6050 单独一颗时的固有限制，
  要绝对航向得加磁罗盘（走模块的 XDA/XCL 辅助 I2C）或换 9 轴。
- **旋转顺序必须与反算的角同源**：加速度反算出的 roll / pitch 是机体 **X → Y → Z**
  （ZYX）欧拉角，所以 `rotate()` 也得先绕 X 横滚、再绕 Y 俯仰、最后绕 Z 偏航。
  顺序反过来在只有单轴倾斜时结果恰好相同（`Rx·Ry` 与 `Ry·Rx` 单轴退化成一个），
  一旦同时横滚 + 俯仰就会绕错轴 —— 排查时别只试一个轴。
- **机头沿 +X（红轴）**：模型坐标 `X` 前（机头）、`Y` 两侧机翼、`Z` 上，
  姿态角与轴一一对应（roll 绕 X 横滚、pitch 绕 Y 俯仰、yaw 绕 Z 偏航）。
  相机视角放在姿态之后：把机体 X 投到屏幕 x（水平朝右）、Z 投到屏幕 y（向上），
  先绕屏幕 X 轴俯视相机俯仰角（默认 20°）把 Y 向的左右机翼分开，再绕屏幕 Y 轴偏
  相机偏航角（默认 -25°）露出前 3/4 与发动机进气道；机头 y 分量仍为 0，
  静止时就是水平平飞、机头不会朝上。相机角存在 `Readout.cam_tilt_d10` /
  `cam_yaw_d10` 里（单位 0.1°），由手势更新，传感器刷 `Readout` 时保留这两个字段。
- **触摸与滑动手势**：`src/touch.rs` 用开漏 GPIO bit-bang 软件 I2C（每半周期 5 µs，约
  100 kHz）轮询 CST816T：开机读 ChipID 0xA7 确认 0xB5，写 0xFB=0 / 0xFE=1 关闭自动复位与
  自动休眠，之后每拍读 0x01 起 6 字节转 `PointerDown/Move/Up` 推入 `BoardSurface` 单槽。
  `app.rs` 最后挂一层全屏透明 view 接收 `DragStart`（记录起始 `cam_yaw_d10`/`cam_tilt_d10`）
  与 `DragMove`：横向 3.5 单位（0.1°/px）改偏航、纵向 3.0 改俯仰，偏航夹在 -100°..60°、
  俯仰夹在 -30°..75°，所有飞机/机体轴 `Path` 都读同一个 `Readout` 信号实时重投影。
- **没有三角函数**：`core` 里没有 `f32::sin`/`cos`/`sqrt`/`atan2`，`sin_cos_deg` 用象限归约
  加泰勒展开、`atan2_deg` 用 `[-1, 1]` 上的一阶 minimax 多项式（误差 < 1e-4 rad）、
  `sqrt` 用牛顿迭代。C6 没有 FPU，这些运算全是软浮点；每帧的投影器 `Projector` 会把三个
  姿态角的 sin/cos 只算一次，供同一图层所有顶点复用。
- **彩色飞机**：每层一个颜色，用 `Path` 填多边形（ecsui 的矢量填充只有填充没有 EvenOdd 描边）：
  远侧机翼与发动机舱、远侧平尾（灰蓝阴影）→ 垂尾 → 机身/腹部阴影/深蓝腰线与辅助细腰线/
  驾驶舱与 13 扇客舱舷窗 → 近侧平尾与机翼 → 发动机挂架/近侧两台发动机舱/深色进气道，
  共 13 个姿态绑定图层；屏幕没有抗锯齿描边，所有立体感靠固定相机俯视/偏航下的多边形投影
  与明暗配色。透视是弱的（`1 / (1 - z × 0.18)`），飞机视图是 `CUBE_VIEW = 200`、
  左上角 `(20, 0)`、`PLANE_HALF = 68`，机头/尾尖/翼尖仍在视图内。
- **三根彩色轴**：`axis_path()` 与飞机共用同一套 `Projector`，投到右上角的独立 52×52
  视图（`AXIS_LEFT = 180`、`AXIS_TOP = 16`、`AXIS_LEN = 18 px`），叠一块深色圆角底板，
  三根轴各一个 `Image` 图层；不再画在飞机原点，避免遮住机身与舷窗。
- **背景**：静态层是 4 条弧形地球带（大气外晕/亮晕/地表主体/地平线亮边）与黑色太空底；
  星空（110 颗暗星 + 18 颗亮星 + 3 颗四角星）、暖色/亮白两档城市灯光是滚动层。
  `ScrollState` 存三档 Q8 相位（周期 240 px）：暗星 5 Q8/ms、亮星 9、城市灯光 30，
  `scroll_background` 系统按 `DeltaTimeMs` 推进；每层把同一 240 宽路径左右各铺一份、
  用 `prop::TranslateX` 分别平移 `-offset` 与 `240 - offset` 无缝回绕，无需每帧重建背景 `Path`。
- **屏**：`src/display.rs` 自己发 ST7789 命令（不自带帧缓冲），240×280 的可视区在
  240×320 显存里纵向居中，窗口坐标要加 `Y_OFFSET = 20`；SPI 40 MHz，脏区按行递交。
- **字节序**：`FramebufSurface` 用 `ColorFormat::RGB565Swapped`，写出来的两字节正好是
  ST7789 要的高字节在前，flush 回调不用再转换。
- **堆**：384 KB（帧缓冲 131 KB + 16 个矢量图层与背景路径的控件树/渲染缓存；320 KB 会首次渲染时分配 320 B 失败）。

## 文档

| 文件 | 内容 |
| --- | --- |
| [`doc/PS-MPU-6000A-00v3.4.pdf`](doc/PS-MPU-6000A-00v3.4.pdf) | MPU-6000/MPU-6050 Product Specification rev 3.4（52 页，电气参数、量程与灵敏度表） |
| [`doc/RM-MPU-6000A-00v4.0.pdf`](doc/RM-MPU-6000A-00v4.0.pdf) | MPU-6000/MPU-6050 Register Map and Descriptions rev 4.0（46 页，寄存器地址与位定义） |

两份手册的官方直链（invensense.tdk.com）现在返回 503，这里存的是公开镜像：规格书取自
`cdn.sparkfun.com`，寄存器手册取自 `olimex.com`。寄存器手册另有 rev 4.2，地址与 rev 4.0
完全一致，只改了描述文字。

屏的两份芯片级手册在 [`../p169h002-ctp-lcd-ecsui-template/doc/`](../p169h002-ctp-lcd-ecsui-template/doc/)：
`ST7789V_v1.6.pdf` 与 `CST816D_datasheet_En_V1.3.pdf`（后者只作触摸寄存器参考，本示例不用触摸）。
