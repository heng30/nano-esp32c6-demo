# nano-esp32c6-demos

nanoESP32-C6 开发板的 Rust 裸机（`no_std`）示例集合，一个 cargo workspace 管所有成员。
统一技术栈：`esp-hal 1.2` + `esp-rtos` + `embassy`，目标 `riscv32imac-unknown-none-elf`，
日志一律 `defmt` over RTT（**不是串口**）。

## 板子规格

nanoESP32-C6（MuseLab v1.0），模组为 `ESP32-C6-WROOM-1-N16`（芯片 rev v0.1，MAC `40:4c:ca:5f:ca:14`）：

| 项目 | 规格 |
|---|---|
| 核心 | 单核 32 位 RISC-V（HP），最高 160 MHz；另有 20 MHz LP 核 |
| SRAM | 512 KB HP + 16 KB LP |
| ROM | 320 KB |
| Flash | 16 MB Quad SPI（模组内的片外 flash，非片上） |
| PSRAM | 无 |
| 无线 | Wi-Fi 6（2.4 GHz）、BLE 5.3、802.15.4（Thread / Zigbee） |
| USB | 两个 Type-C：原生 USB-Serial-JTAG + CH343P（挂 UART0） |
| 供电 | USB-C 5 V，板载 AMS1117 稳到 3.3 V |
| 板载外设 | WS2812B RGB（GPIO8）、S1 = GPIO9（BOOT）、S2 = CHIP_PU（RST） |

512 KB SRAM 不是全给程序的：`esp-hal` 的 `ld/esp32c6/memory.x` 里 `RAM` 段只有 `0x6E610`（≈441 KB），
另有 64 KB 要等二级 bootloader 退出才释放，余下留给 flash cache。**没有 PSRAM**，几个字节以上的
缓冲只能放 `.bss`（`ili9341-lcd` 三个效果的帧缓冲合计约 157 KB），写新效果前先算总占用。

上表由 `espflash board-info` 实测（走 `/dev/ttyACM0` 的 UART 路，会复位板子进 flash stub）：
前者报 `Flash size: 16MB`，`probe-rs` 本身不报 flash 容量。

## 示例

| 目录 | 内容 | 接线文档 |
|---|---|---|
| `http-ping/` | 起 WiFi AP（`esp32c6` / `12345678` / `192.168.2.1`），`GET /ping` 回 `pong` 并闪板载 RGB，内置 DHCP 服务端 | crate 内常量为准 |
| `rainbow/` | 板载 WS2812B（GPIO8）彩虹循环，`esp-hal-smartled` + RMT，无 embassy | 见 `src/main.rs` 注释 |
| `uart-ttl/` | 外部 USB-TTL 模块经 UART1（TX=GPIO4 / RX=GPIO5，115200）与板子通信：收到什么原样回显，每秒再主动发一行心跳 | [链接](uart-ttl/README.md) |
| `micro-sd-spi/` | microSD 卡 SPI 挂 FAT32（`embedded-sdmmc`）：不是 FAT32 就格式化并建测试目录与文件，已是则报大小 + 递归列目录；**卡座 VCC 要接 5V** | [链接](micro-sd-spi/README.md) |
| `max-98357a-amp/` | MAX98357A I2S 单声道功放轮流播放内嵌 WAV 与 MP3（44.1 kHz 立体声，一轮约 16.7 s），`esp_hal::i2s` + DMA，MP3 用 `threepm` 定点解码 | [链接](max-98357a-amp/README.md) |
| `3461BS/` | 0.36 吋 4 位共阳数码管动态扫描，每秒加一 | [链接](3461BS/README.md) |
| `1588BS/` | 1.5 吋 8×8 共阳点阵逐行扫描，循环播放全亮/棋盘/心形/叉号四帧 | [链接](1588BS/README.md) |
| `baike/` | 10 脚单个**共阴**数码管（A–G + DP + 公共端）静态驱动，段选 GPIO0–7、公共端接 GND，0–9 每秒加一 | [链接](baike/README.md) |
| `ili9341-lcd/` | 240×320 ILI9341 屏，16 位 8080 并口（18 根 GPIO），`ili9341` + `embedded-graphics`，六个动画效果 + GB2312 中文点阵 | [链接](ili9341-lcd/README.md) |
| `ili9341-lcd-slint/` | 同一块屏跑 `slint` 界面（软件渲染 + 逐行刷屏），需要 `esp-alloc` | [链接](ili9341-lcd-slint/README.md) |
| `ili9341-lcd-lvgl/` | 同一块屏跑 `lvgl 9.6`（`lvgl-rust` 安全包装）：`lv_image` 旋转唱片 + `lv_line` 唱臂 + `lv_bar` 进度 + `lv_label` 滚动歌词，需要交叉 C 工具链（`nix-shell`） | [链接](ili9341-lcd-lvgl/README.md) |
| `ili9341-lcd-secondary-screen/` | 同一块屏当桌面副屏：串口或 WiFi（板子作 TCP 服务端，两者可同时）收上位机推来的 320×240 帧，只重画变化的 16×16 块 | [链接](ili9341-lcd-secondary-screen/README.md) |
| `ili9341-lcd-video-player/` | 无声视频播放器：AVI（MJPEG，320×240 原片内嵌）循环播到同一块屏，`zune-jpeg` 软解后就地压成 RGB565，复用 `ili9341-lcd` 的并口驱动，实测 8 fps | [链接](ili9341-lcd-video-player/README.md) |
| `p169h002-ctp-lcd-ecsui-template/` | P169H002-CTP 1.69 寸 240×280 屏（ST7789V 4 线 SPI + CST816T 电容触摸）上跑 `ecsui`：界面搬自 `ecsui/examples/sim` 的光圈 demo 并按竖屏重排，帧缓冲 RGB565 按脏区逐行推给屏，触点走 I2C 转成指针事件；FPC-0.5-18P 转接板的接线见 crate 内 README | [链接](p169h002-ctp-lcd-ecsui-template/README.md) |
| `p169h002-ctp-lcd-ecsui-clock/` | 同一块 240×280 屏上跑 `ecsui` 的三种风格时钟：科技（霓虹表盘 + 秒弧秒针）/ 山水（宣纸红日墨山 + 水纹飞鸟）/ 动漫（粉彩星星爱心卡片），上下左右滑动切换、循环，底部三点指示；时间从开机起点走时 | [链接](p169h002-ctp-lcd-ecsui-clock/README.md) |
| `p169h002-ctp-lcd-ecsui-adblock/` | 把 `esp32-c3-adblock`（Pi-hole 风格 DNS sinkhole，40-bit FNV-1a 哈希存 flash）移植到 ESP32-C6 + 同一块 169 屏：LittleFS（`littlefs-rust`，分区表双 OTA + 4 MB LittleFS）、DNS :53 拦截/上游转发、WiFi STA + AP 配网门户、网页仪表盘（封禁/自定义域名/暂停恢复/上游切换/blocklist 上传与 HTTPS 自动更新/网页固件 OTA）、mDNS `c6adblock.local`，屏上 ecsui 状态页 + 触摸暂停/恢复；堆 280 KB | [链接](p169h002-ctp-lcd-ecsui-adblock/README.md) |
| `p169h002-ctp-lcd-ecsui-ltvox/` | 同一块 240×280 屏 + 触摸 + MAX98357A I2S 功放上跑 **ltvox 纯 Rust 离线 TTS**（`lib/ltvox`）：播放列表页四段内置长文本（对话 / 重庆天气 / 飞行课 / 数字阅读），点卡片进入播放页并合成、播毕显示 finished，点 BACK 回列表；文本按标点切成 ≤32 字逐段 `text_plan` + `say_plan`，PCM 由 `src/audio.rs` 双缓冲 DMA 送 MAX98357A（BCLK=GPIO4 / LRC=GPIO5 / DIN=GPIO3）；堆 384 KB，实测合成 RTF≈2.1 | [链接](p169h002-ctp-lcd-ecsui-ltvox/README.md) |
| `p169h002-ctp-lcd-imu/` | 同一块 240×280 ST7789 屏上跑 `ecsui`：MPU-6050（I2C0，SCL=GPIO2 / SDA=GPIO3）每 8 ms 采一次，上半屏是星空/地球夜面与滚动城市灯光背景上的彩色喷气客机（13 个 `Path` 颜色图层）+ 右上角 52×52 角标里的红绿蓝三根机体轴（横滚/俯仰由加速度反算、偏航靠陀螺积分），固定 20° 俯视 + -25° 偏航视角，下半屏四行读数；`no_std` 没有 `f32` 三角函数，泰勒展开 + minimax 多项式 + 牛顿迭代自己写 | [链接](p169h002-ctp-lcd-imu/README.md) |
| `p169h002-ctp-lcd-fps/` | 同一块 240×280 ST7789 屏的刷屏上限测试：不跑 UI，逐档扫 20/40/60/80 MHz，各测「整块窗口一次设好」与「逐行设窗口」两种递交方式的 fps 与 kBps | [链接](p169h002-ctp-lcd-fps/README.md) |
| `ssd1306-oled-spi-kkui/` | 0.96 寸 SSD1306 128×64 OLED（SPI，5 根 GPIO）上跑 `kk-ui-rs 0.5` 的模拟例子：画布就是屏的 GDDRAM，整帧一次递交，12 个页面含动图/图标/控件/运行时四个自绘页 | [链接](ssd1306-oled-spi-kkui/README.md) |
| `ssd1306-oled-spi-kkui-music/` | 同一块屏用 `kk-ui-rs 0.5` 画音乐播放器：左边自绘转盘（纹路环 + 33⅓ rpm 标记线 + 唱臂唱针），右边曲名 / 进度条 / 两句歌词（当前句反白）；无按键，36 秒循环 | [链接](ssd1306-oled-spi-kkui-music/README.md) |
| `ssd1306-oled-spi-kkui-fractal/` | 同一块屏用 `kk-ui-rs 0.5` 跑曼德博集合缩放动画：自绘页逐像素算分形，Q16.16 定点，4×4 Bayer 抖动压成 1 bit，16× 放大往返 96 秒，左上角叠放大倍数 | [链接](ssd1306-oled-spi-kkui-fractal/README.md) |
| `ssd1306-oled-spi-kkui-folder/` | SSD1306 上的 microSD 文件管理器：文件夹 / 卡信息 / 恢复系统三入口，可新建、删除、看文本（带滚动条）、看 BMP、看文件信息；屏与卡共用 SPI2（SCLK=GPIO20 / MOSI=GPIO21） | [链接](ssd1306-oled-spi-kkui-folder/README.md) |
| `ssd1306-oled-spi-kkui-mp3/` | SSD1306 上的 MP3 播放器：音乐 / 卡信息 / 设置三入口，列出卡上 `.mp3` 与子目录，选中就解码（`threepm` 定点）并走 I2S 送 MAX98357A；文件系统用 `embedded-sdmmc`（只认 8.3 短名，上位机上传时自动压短名）；屏与卡共用 SPI2（SCLK=GPIO20 / MOSI=GPIO21） | [链接](ssd1306-oled-spi-kkui-mp3/README.md) |
| `ssd1306-oled-spi-kkui-joystick-mp3/` | 同上那份 MP3 播放器，但三个按键换成 B103267 双轴摇杆（上 / 下 / 左 / 右 + 按压确定），屏 CS / DC 因此挪到 GPIO10 / GPIO11、GPIO0 / GPIO1 让给摇杆两轴 ADC，VRX=GPIO0 / VRY=GPIO1 / SW=GPIO18 | [链接](ssd1306-oled-spi-kkui-joystick-mp3/README.md) |
| `ssd1306-oled-spi-kkui-joystick-inmp441-microphone/` | 摇杆 MP3 播放器加录音：首页多一个「录音」入口，进去是一只麦克风，按确定开录（脉动圆环 + 电平条 + 计时），INMP441（I2S 数字麦，SD=GPIO7，SCK/LRC 与功放共用 GPIO4/GPIO5）录成卡根 `/REC/RECnnnn.WAV` 的 16 bit 单声道 16 kHz；录的 WAV 也能在列表里回放 | [链接](ssd1306-oled-spi-kkui-joystick-inmp441-microphone/README.md) |
| `ssd1306-oled-spi-kkui-hw-040-mp3/` | 同上那份 MP3 播放器，但三个按键换成 HW-040 旋转编码器（EC11 同族）：拧出上 / 下走 kk-ui 的编码器增量，按压当确定键、长按当返回；CLK=GPIO0 / DT=GPIO1 / SW=GPIO18（全内部上拉），屏与卡接线同 `ssd1306-oled-spi-kkui-joystick-mp3/` | [链接](ssd1306-oled-spi-kkui-hw-040-mp3/README.md) |
| `ssd1306-oled-spi-kkui-template/` | SSD1306 + B103267 摇杆 + `kk-ui-rs 0.6` 的最小起步模板：首页三入口（设置 / 波形 / 关于），设置页给整数与开关编辑器，波形页是自绘页范例；屏 D0=GPIO18 / D1=GPIO19 / RES=GPIO20 / DC=GPIO10 / CS=GPIO11，摇杆 VRX=GPIO2 / VRY=GPIO3 / SW=GPIO21 | [链接](ssd1306-oled-spi-kkui-template/README.md) |
| `ssd1306-oled-spi-kkui-nes/` | 模板的波形页换成 **NES 模拟器**：内核用 `x-nes 0.1.2`（no_std 的 6502 + PPU，随仓带 `lib/x-nes` 补丁副本），内嵌开源 homebrew ROM（`roms/brix.nes`，打砖块，Aleff Correa，MIT），摇杆两轴当十字键、点按 = A、按住 0.5 秒 = START、按住 2.5 秒 = 退出；每帧把 256×240 按采样点压成 128×64 的 1 bit 画布（两端反白：背景纯黑、暗部与亮部全白，不抖动），整屏一次 `draw_xbm` 贴上去 | [链接](ssd1306-oled-spi-kkui-nes/README.md) |
| `ssd1306-oled-spi-kkui-baike-SN74HC595N/` | 模板的波形页换成 **LED 页**，并接上 `baike/` 那块单个数码管：段线不走 GPIO，由 **SN74HC595N** 串入并出驱动（DS=GPIO0 / SHCP=GPIO1 / STCP=GPIO4，八路 QA–QH → A–G + DP），屏上同步画出那八只发光二极管（点亮的段实心、熄灭的只留边框），摇杆上下改数字、确定键切小数点，主循环把同一份段码推给 595 | [链接](ssd1306-oled-spi-kkui-baike-SN74HC595N/README.md) |
| `ssd1306-oled-spi-kkui-ir/` | 模板的波形页换成红外收发自绘页：红外发射头 V1221（GND/VCC/DAT，DAT=GPIO4）发一帧 38 kHz 载波，接收头 V1222（GND/VCC/OUT，OUT=GPIO5）回环收回并解码，屏上左栏画发送、右栏画接收的两组涟漪，下半屏两行是发出去和收回来的文本；协议是自定义脉冲距离编码（8 字节 ASCII + 异或校验），按确定键循环发 4 句预设 | [链接](ssd1306-oled-spi-kkui-ir/README.md) |
| `ssd1306-oled-spi-kkui-ir-nec/` | 同一套屏 + 摇杆 + 红外对管，发的是**通用 NEC 遥控码**（38 kHz，地址 / 命令各 8 位带反码校验）：摇杆上下选预设键值（POWER / MODE / VOL+ / VOL- / MUTE / TEST），确定键发一帧，接收头回环收回后解出地址与命令，屏上两行显示 `地址/命令` 十六进制；编解码在本仓 `lib/ir-nec`，一帧 34 对脉冲码、67.5 ms | [链接](ssd1306-oled-spi-kkui-ir-nec/README.md) |
| `ssd1306-oled-spi-kkui-rc522/` | 模板的波形页换成 **IC 卡读写页**：RC522（MFRC522）与屏共用 SPI2（SCLK=GPIO18 / MOSI=GPIO19 共用，MISO=GPIO5 / CS=GPIO4 / RST=GPIO0，IRQ 不接），驱动用 crates.io 的 `mfrc522 0.8`（embedded-hal 1.0 的 `SpiDevice`，靠内部定时器轮询）；每 250 ms 寻卡 + 默认密钥 A 认证扇区 0 块 1 并读内容，摇杆上下切 READ / WRITE、WRITE 下按确定键把上次读到的 16 字节写回块 1（没读到过就写 `NANO-ESP32-C6-IC`），屏上是读卡器 / 卡片流动动画 + 模式状态 + UID + 块内容 ASCII | [链接](ssd1306-oled-spi-kkui-rc522/README.md) |
| `ssd1306-oled-spi-kkui-hc-sr04/` | 模板的波形页换成 **HC-SR04 超声测距动画**：停在「测距」页时每 200 ms 打一次 10 µs 触发、忙等量 ECHO 高电平宽度，按 `µs / 58 = cm` 换算，屏上画声波从发射端打到目标墙再返程的脉冲块，墙的横坐标按读数线性移动（0–200 cm 映射到 x=10–122），右上角是距离、左下角 `ECHO OK` / `NO ECHO`、右下角是 µs 宽度；TRIG=GPIO22、ECHO=GPIO23（5 V 输出必须 1k/2k 分压），VCC 接 5V，手册在 `doc/` | [链接](ssd1306-oled-spi-kkui-hc-sr04/README.md) |
| `ssd1306-oled-spi-kkui-frame/` | 模板的波形页换成 **火焰页**，并接上一只 **3 脚数字火焰模块**（`GND` / `VCC` / `DO` + 3362 微调电位器，板载比较器把光敏管电流跟电位器门限比）：VCC 接 **3V3**（接 5 V 时 `DO` 会推到 5 V 超 IO 耐压）、`DO` 接 GPIO4 当普通数字输入（内部上拉兜底）；`flame::FlameSensor` 只读电平 + 连续 3 拍消抖，门限、迟滞全在硬件上（`ACTIVE_LEVEL` 默认 `Low`，模块反相就改这一个常量），有火苗时屏上那只火苗实心、没有火苗只剩轮廓，右侧 `ON` / `OUT` | [链接](ssd1306-oled-spi-kkui-frame/README.md) |
| `ssd1306-oled-spi-kkui-sound/` | 模板的波形页换成 **声音页**，并接上一颗 **3 脚数字声音传感器模块**（`GND` / `VCC` / `OUT` + 3362 微调电位器，板载比较器把麦克风放大后的电平跟电位器门限比）：VCC 接 3V3、`OUT` 接 GPIO4 当普通数字输入（内部上拉兜底，门限与迟滞全在硬件上，`ACTIVE_LEVEL` 默认 `Low`，模块反相就改这一个常量）；`sound::SoundSensor` 连续 2 拍消抖后再保持 200 ms（声音是脉冲式的，不保持屏上根本看不清），屏左边画麦克风本体、右边五根电平条按相位表跳动、安静时只剩基线，底下一行 `LOUD` / `SILENT` / `PAUSED`；**摇杆按下 = 开关检测**（关掉后相位不再推进、画面冻在最后一帧、标题变 `SOUND OFF`），长按确定返回首页 | [链接](ssd1306-oled-spi-kkui-sound/README.md) |
| `ssd1306-oled-spi-kkui-lm35dz/` | 模板的波形页换成 **温度页**，并接上一颗 **LM35DZ 模拟温度传感器**（TO-92 三脚，平面朝自己从左到右 1=+Vs、2=Vout、3=GND）：`+Vs` 接 **5V**（手册下限 4 V）、`GND` 接 GND、`Vout` 接 GPIO4（ADC1_CH4）；读数走 esp-hal 的校准曲线直接拿毫伏（10 mV/°C、0 mV = 0 °C，所以 0.1 °C 与 1 mV 同值），每拍一次一阶低通后写进共享单元；屏左边一根温度计（水银柱按 0–100 °C 线性升降、右侧五道刻度），右边是当前温度与进页面以来的 MIN/MAX，开机贴地或顶格会打 WARN；手册在 `doc/` | [链接](ssd1306-oled-spi-kkui-lm35dz/README.md) |
| `ssd1306-oled-spi-kkui-sw-520d/` | 模板的波形页换成 **震动页**，并接上一颗 **SW-520D 震动开关**（两个脚的滚珠开关，无极性、不用供电）：一脚接 GND、一脚接 GPIO4 并开内部上拉；主循环 5 ms 采一次电平，每 100 ms 结算一个窗口，按窗口内**电平翻了几次边沿**算强度（12 次封顶=100，判据是边沿密度不是电平高低，所以开关装反或静止在导通状态都不用改代码），窗口之间按 15 衰减、约 0.7 s 平滑回零；屏中间一只球按 JITTER 表绕中心乱跳、外面 0–3 道波纹随强度往外扩、底部点线强度条同步变长，右侧 `VIB` / `QUIET`；有引线那端是导通触发端，建议朝下或平放（无引线端朝下时手册说「极不易触发」），手册在 `doc/sw-520d.pdf` | [链接](ssd1306-oled-spi-kkui-sw-520d/README.md) |
| `ssd1306-oled-spi-kkui-vibration/` | 模板的波形页换成 **震动马达页**，并接上一颗**三脚震动马达模块**（`GND` / `VCC` / `IN`，`IN` 是**驱动输入**不是输出）：`VCC` 接 3V3、`IN` 接 GPIO4 走 **LEDC**（低速定时器 0 + 通道 0，`Duty10Bit`，`PWM_FREQ_HZ = 10_000` 是请求值，esp-hal 的 2× 问题让引脚上实际 20 kHz）；停在马达页时摇杆 **X 轴**绝对位置当力度手柄（左 0%、回中 50%、右 100%，松手保持），同一拍写 LEDC 与 `app::MOTOR_DUTY`；**摇杆按下 = 开关马达**（`app::MOTOR_ON` 为假时输出 0%、马达停），长按确定返回首页，进页面默认 `STOP`；屏左边画壳体 + 偏心块（按 `JITTER` 表在壳里偏、偏移量乘力度），两侧波纹按力度决定条数并按 40 ms 相位伸缩，右侧 `VIBRA` / `RUN`\|`STOP` / 力度进度条 | [链接](ssd1306-oled-spi-kkui-vibration/README.md) |
| `ssd1306-oled-spi-kkui-sr301/` | 模板的波形页换成 **人体感应页**，并接上一颗 **SR301 人体红外感应模块**（PIR，3 脚 `GND`/`VCC`/`OUT`）：`VCC` 接 **5V**、`GND` 接 GND、`OUT` 接 GPIO4（内部下拉），有人时 `OUT` 出 3 V 高电平；左半屏同心圆在检测到人时中心实心、三道波纹往外扩，没人只剩静止轮廓，右半屏是 `DETECT` / `ON`\|`OFF` / `HUMAN`\|`IDLE`。**摇杆按下切检测开关**（关掉后主循环不再读传感器、波纹立即停住），长按确定退回首页 | 模块上电有 30–60 s 预热期，这段时间 `OUT` 会乱跳；灵敏度 / 延时是模块上的两只电位器，`H`/`L` 跳线决定重复触发与否，固件里没有可调项；`OUT` 是推挽 3 V 输出可以直接进 GPIO，不要接 5 V 到引脚；`src/sr301.rs` 是新增文件（电平 + 15 ms 消抖），`src/display.rs`/`src/joystick.rs` 是 template 的副本 |
| `ssd1306-oled-spi-kkui-hydz/` | 模板的波形页换成 **蜂鸣页**，并接上一只 **HYDZ HYT-1205 有源蜂鸣器**（5 V 额定、3~7 V、2.5±0.3 kHz、≤30 mA、85 dB）：蜂鸣器正极接 3V3、负极直挂 GPIO6（GPIO 当低边开关，**低电平响**，上电先拉高）；**进页面默认停止**（`on_enter` 清 `BUZZ_PLAYING`），确定键开播 / 暂停（长按确定仍是返回），主循环按 140 ms 响 + 70 ms 停的节拍开合，屏上画一只喇叭（响时壳体实心、右侧冒一对声波）+ `PLAYING` / `PAUSED`；只在蜂鸣页且没暂停时才通电，别的页面一直断电——有源蜂鸣器音高锁在 2.5 kHz、频率改不了，所以屏上不画音阶，听到的是节拍不是音阶；手册在 `doc/hyt-1205.pdf` | [链接](ssd1306-oled-spi-kkui-hydz/README.md) |
| `ssd1306-oled-spi-kkui-tone/` | 模板的波形页换成 **音调页**，并接上一只 **无源蜂鸣器**（裸管两脚，直挂 GPIO6）：无源蜂鸣器没有内部振荡器，音高完全由外部方波决定，所以走 **LEDC**（低速定时器 0 + 通道 0、10 bit 占空比、APB 时钟）在 GPIO6 上出 50% 方波，按十二平均律 C4(262 Hz)～B4(494 Hz) 每半音响 220 ms + 停 60 ms、升一个八度再降回来（一轮 6.72 s）；蜂鸣器正极接 3V3、负极接 GPIO6，不响时占空比 100%（恒高、两端无压差、不灌电流）；屏左边画圆形蜂鸣器（响时膜片实心 + 右侧两层声波），右边 `TONE` / 音名 / 频率 / `PLAYING`\|`PAUSED`；**进页面默认停止**（`on_enter` 清 `TONE_PLAYING`），确定键开播 / 暂停，长按确定返回 | [链接](ssd1306-oled-spi-kkui-tone/README.md) |
| `ssd1306-oled-spi-kkui-rectifier/` | 模板的波形页换成 **整流桥页**，并接上一只 **4×1N4007 搭的全波整流桥**：交流源是 LEDC 低速定时器 0 的**两路互补通道**（AC1=GPIO7 / AC2=GPIO6）——单个 GPIO 只能出 0–3.3 V 单极性、出不了负半周，两路取差模才是双极性正弦，占空比绕中点摆出 1 Hz，经两只 10 kΩ + 一只跨接在 AC 两端的 1 µF（差模截止约 8 Hz）滤掉 40 kHz 载波；差模进桥，桥的 **+ 直连 GPIO4（ADC1_CH4）**（`_11dB` + `AdcCalCurve` 直接读毫伏，整流峰值 1.9–2.4 V 不超量程）、**− 接 GND**，输出**不并滤波电容**（脉动直流正是要看的）；主循环每 5 ms 推一次占空比并读一次 ADC，屏上上半屏是输入正弦、中间一条虚线示意四只二极管、下半屏是 `|sin|` 实线叠实测毫伏虚线，左上 `AC 1Hz`、右上 `DC x.xxV` | **两路占空比必须互补**（只在 `ac::duties` 一处算，开机日志会打 0 / 1/4 / 1/2 周期三个点自检）；二极管方向接反 = 桥输出反极性、ADC 恒为 0 mV；并 10 µF 到 GND 后实测虚线会拉成一条水平线；PWM 请求 20 kHz 而引脚上真实 40 kHz（esp-hal 把 C6 的 APB 当 40 MHz），占空比按比例算所以不影响波形；`src/display.rs`/`src/joystick.rs` 是 template 的副本，改那边要同步 |
| `ssd1306-oled-spi-kkui-micro-servo/` | 模板的波形页换成 **伺服页**，并接上一只 **SG90 微型舵机**（三线，棕 GND / 红 5V / 橙 信号）：棕线接 GND、红线接 **外接 5 V（≥1 A，与板子共地）**、橙线接 GPIO7；舵机驱动直接用 crates.io 的 **`esp-hal-servo 0.4`**（纯 `esp-hal`、无 std）走 LEDC 低速定时器 0 + 通道 0，50 Hz、11 bit；脉宽窗口写在 `SERVO_FREQ_HZ = 25` + `SERVO_PULSE_NS = 860_000..4_300_000`（**esp-hal 把 C6 的 APB 当 40 MHz、实际 80 MHz，引脚真实脉宽只有标称值的一半、频率是请求值的两倍**，所以请求 25 Hz 才得到真 50 Hz；标称 860–4300 µs 实际跑出来是 430–2150 µs ↔ 0–180°），角度 → 占空比全交给库；停在伺服页时把摇杆 **X 轴**的绝对位置按 `(x + 1000) × 180 / 2000` 折算成角度（摇杆归一化用实测行程 2160…4081 而不是 ADC 满量程，否则推满只到 49°–172°），同一拍写 PWM 与 `app::SERVO_DEG`，所以屏上转臂和真舵机一起动（松手回中 = 90°），别的页面挡了一道、翻菜单时舵机不抽；屏左边画壳体 + 转轴 + 0–180° 摆动弧 + 转臂，右边角度 / 脉宽 / `LEFT`\|`CENTER`\|`RIGHT`；**红线别接板上 5V/VBUS**——实测接上后舵机启动电流把 VBUS 拉低、AMS1117 掉压、3V3 崩，屏直接熄灭、摇杆 ADC 也跟着乱；必须外接 5 V 并与板子共地，舵机电源脚并 470~1000 µF 电解；手册在 `SG90-servo-manual.pdf` | [链接](ssd1306-oled-spi-kkui-micro-servo/README.md) |
| `ssd1306-oled-spi-kkui-dc-motor/` | 模板的波形页换成 **电机页**，并接上一只 **直流电机**（裸 MOSFET 低边驱动，只能单向）：MOSFET 栅极（或 NPN 基极经 1 kΩ）接 **GPIO7**，源极接 GND，漏极接电机负极，电机正极接 **外接独立电源**（**必须与板子共地**，别用板上 5V/VBUS——电机启动电流会把 VBUS 拉低、3V3 崩、屏熄灭），续流二极管不能省；PWM 走 **LEDC** 低速定时器 0 + 通道 0、10 bit 占空比，`PWM_FREQ_HZ = 10_000` 是请求值（esp-hal 把 C6 的 APB 当 40 MHz，引脚上实际 20 kHz，听觉之外不啸叫；占空比按比例算、2× 不影响调速）——**驱动管优先低边 MOSFET（AO3400 之类）**（手头只有小功率 NPN 时按达林顿复合管接：S9013 前级 + S8050 后级、两颗 10 kΩ，Vce(sat) 0.9–1.2 V 吃约 20% 电压）：三极管（S9013）实测三条全踩过（只有推到 100% 才转、严重发烫、LED 当续流管把电机短路），原因是它关断只靠 BE 结放电、十几微秒才断，20 kHz 周期只有 50 µs，且大电流下 hFE 掉到 50–100、220 Ω 基极电阻给不出饱和电流，`Vce × Ic` 全变热；续流二极管必须**反向并联**（阴极色环接电机正极），LED 反向耐压只有 5 V、额定 20 mA，不能顶；停在电机页时摇杆 **Y 轴**当调速手柄——上推加速、下推减速、**松手保持当前占空比**（`duty ← clamp(duty − y × dt / 500, 0, 1000)`，满偏约 0.5 s 走满），同一拍写 PWM 与 `app::MOTOR_DUTY`；屏左边画叶轮（外圈 + 轴心 + 三条桨叶，相位按 `占空比 × 时间` 累加所以视觉转速跟着走，`duty = 0` 时不画桨叶），右边 `MOTOR` / 百分比 / 进度条 / `RUN`\|`STOP`；别的页面挡了一道，翻菜单时电机不抽 | [链接](ssd1306-oled-spi-kkui-dc-motor/README.md) |
| `ssd1306-oled-spi-kkui-relay/` | 模板的波形页换成 **继电器页**，并接上一只 **1 路 5 V 低电平触发继电器模块**（`GND` / `VCC` / `IN` 三脚，输出 `COM` / `NO` / `NC`）：`GND` 接 GND、`VCC` 接 **5V（板上 VBUS）**、`IN` 经**一只低边 NPN（S8050）/ N-MOSFET 的集电极/漏极**由 GPIO6 驱动——**不能直连**：模块 3.3 V 高电平关不断光耦（实测接 3.3 V 仍吸合、接 5 V 才释放），所以代码是**高电平吸合**、上电写 `Level::Low` 停在释放态（COM-NC 通），摇杆**确定键翻转通断**（长按确定仍是返回），主循环每拍把 `RELAY_ON` 落到引脚、只在变化时打 `relay closed in=low`；屏左边画线圈（吸合时整块反白、绕组线用 `DrawMode::Clear` 抠掉）、右边画 COM 触点按 8 拍在常闭/常开之间摆过去，右上角 `IN=LOW` / `IN=HIGH`、页脚 `COM-NO` / `COM-NC` + `ON` / `OFF`；**离开继电器页不断开**（锁存输出），再进页面就是当前状态；`IN` 必须走推挽输出——低电平要灌光耦那 1–4 mA、高电平要顶住模块内部上拉到 5 V 的电阻；模块若有 `VCC`–`JD-VCC` 跳线保持插着 | [链接](ssd1306-oled-spi-kkui-relay/README.md) |
| `ssd1306-oled-spi-kkui-mqtt/` | 模板的波形页换成 **MQTT 页**：板子以 STA 连 `R3`，用 `minimq 0.13`（no_std、无 alloc、async）经 `embassy_net` 的 `TcpSocket` + `embedded-tls 0.19`（TLS 1.3）主动连上位机 `mqtt-desktop` 里的 broker（8181 TLS 端点，MQTT 3.1.1 干净会话、QoS 0、keepalive 30 s），订阅 `c6/inbox`、每 5 秒发 `c6/telemetry`（`uptime=… seq=…`），摇杆短按确定再发一条 `c6/button`，长按确定退回首页；屏上四行分别是链路状态 / broker 地址 / 最近一条消息 / `TX n RX m`。**摇杆只用 SW 一根线**（首页只留 MQTT 一个入口，没有上/下可翻）：ESP32-C6 的 SAR ADC 在 radio 初始化后就被 PHY 接管，两轴恒读轨值，具体见该目录 README「已知限制」 | [链接](ssd1306-oled-spi-kkui-mqtt/README.md) |
| `ssd1306-oled-spi-kkui-cds/` | 模板的波形页换成 **光敏页**，并接上一颗 **GL5528 光敏电阻**（CdS，Φ5 两脚无极性）：**3V3 → 光敏电阻 → GPIO4（ADC1_CH4）→ 10 kΩ → GND** 分压，节点电压随光照上升；读数走 esp-hal 的校准曲线直接拿毫伏，按 `_11dB` 满量程 3100 mV 折成 0–100 %（是**节点电压**的百分比、不是 lux），每拍一次一阶低通后写进共享单元；屏左边画光敏电阻本体（外框 + 两条光导条 + 两条引脚），上方四道入射光线随光照拉长，右边是百分比与亮度条，开机日志打 `cds 1234mV 39%`，读数恒为 0 或贴着满量程会打 WARN；手册在 `doc/` | [链接](ssd1306-oled-spi-kkui-cds/README.md) |
| `ssd1306-oled-spi-kkui-microphone/` | 模板的波形页换成 **声音页**，并接上一颗 **高灵敏度麦克风模块**（四针 `GND VCC DO AO`，LM393 比较器 + 驻极体）：**AO → GPIO4（ADC1_CH4）、DO → GPIO5（内部上拉）**，模块 VCC 接 3V3；屏上是一条**真实采样的滚动示波波形**（128 列环形缓冲，每拍连采 4 点、等效 800 Hz、约 160 ms 窗口），直流偏置用一阶慢速低通跟踪后减掉，右上 `REC`/`PAUSE`，底下一行是 `LV 62%` 音量与 DO 指示灯；摇杆按下翻转是否采样、长按确定退回首页；**「录音」只到采样与显示**，没有 I2S 也没有存储，存不下也放不出 | [链接](ssd1306-oled-spi-kkui-microphone/README.md) |
| `ssd1306-oled-spi-kkui-rain/` | 模板的波形页换成 **雨量页**，接一颗**雨滴传感器模块**（四针 `GND VCC DO AO`，LM393 比较器 + 梳齿感应板）：**AO → GPIO4（ADC1_CH4）、DO → GPIO5（内部上拉）**，VCC 接 3V3；AO 干时接近 VCC、越湿越低，按 `DRY_MV` / `WET_MV` 折成 0–100 %，屏上是落雨动画（水珠按雨量变多变快）+ 雨量条 + 右上 `WET` / `DRY`，摇杆按下退回首页 | [链接](ssd1306-oled-spi-kkui-rain/README.md) |
| `ssd1306-oled-spi-kkui-zigbee/` | 模板的波形页换成 **ZigBee 状态卡**，板子当 **PAN 协调器**：协议栈用 crates.io 的 **`panweave 0.5`**（真 NWK/APS/ZDO/ZCL/BDB 实现，sans-io，板端只执行它的 `MacAction`），上电建网后每 60 s 刷一次入网窗口；屏上四行是 `OPEN PAN 0x…` / `ch11 addr 0x0000` / `kid1 last 0x…` / `tx… rx…`。**不用 C6 的 802.15.4 射频**：`esp-radio` 的 802.15.4 与 WiFi 互斥、仓里只有一块板，所以把 **UART0（板载 CH343，GPIO16/17，2 Mbaud）当空中接口**，帧走 `[0xA5, kind, len, payload]` 送到宿主机 `zigbee-desktop`，那头注入 panweave 的虚拟媒介；星型 / 网状的区别只在于虚拟媒介挡不挡「端节点 ↔ 协调器」直连 | [链接](ssd1306-oled-spi-kkui-zigbee/README.md) |
| `ssd1306-oled-secondary-screen/` | 同一块屏当桌面副屏：USB CDC / 板载 CH343 的 UART0 / WiFi（板子作 TCP 服务端）三条链路收上位机推来的 128×64 帧（8×4 格），`RGB565 → 1 bit` 用 4×4 Bayer 抖动，逐块刷两页 | [链接](ssd1306-oled-secondary-screen/README.md) |
| `step-motor-28byj-48/` | 28BYJ-48 步进电机经 ULN2003APG 驱动，每 100ms 一步，半步 8 拍与整步 4 拍轮流，IN1–IN4 = GPIO20–23 | [链接](step-motor-28byj-48/README.md) |
| `b103267-2-axis-joystick/` | B103267 双轴摇杆（PS2 摇杆 / KY-023）：VRX=GPIO0 / VRY=GPIO1 走 ADC1，SW=GPIO18 内部上拉，模块供电接 3V3 | [链接](b103267-2-axis-joystick/README.md) |
| `dht11/` | DHT11 温湿度传感器（3 针 GND / VCC / DAT）：DAT=GPIO18 走自写单总线时序，每 2.5s 把温湿度打印到 RTT，校验和不对就报 `read failed` 下轮重试 | [链接](dht11/README.md) |
| `dht11-2/` | 同一颗 DHT11、同一根 GPIO18，但时序不写在例子里，走本仓的 `lib/dht11`（crates.io `dht11 0.3.1` 的 embedded-hal 1.0 移植版），每 2.5s 打一行温湿度 | [链接](dht11-2/README.md) |
| `hw-040-rotary-encoder/` | HW-040 旋转编码器（EC11 / KY-040 同族）：CLK=GPIO0 / DT=GPIO1 两相正交轮询解码，SW=GPIO18 内部上拉，每格与每次按压各打一行 | [链接](hw-040-rotary-encoder/README.md) |
| `touch-sensor-ttp223/` | 3 针触摸开关模块（GND / VCC / SIG）：SIG=GPIO18，摸到出高电平；40ms 消抖后识别短按（切软件 TOG 自锁开关）/ 双击 / 长按（回跟随模式），板载 WS2812B（GPIO8）作指示灯 | 不做芯片型号识别（SIG 只是数字电平，读不出型号）；TOG 在固件里做，模块保持默认 momentary 输出 |
| `qapass-1602a-lcd/` | 1602A 字符屏，HD44780 4 位并行 | [链接](qapass-1602a-lcd/README.md) |
| `ble-server/` | BLE GATT server，`trouble-host` + `esp-radio`，二进制名 `server` | 无需外设 |
| `bilibili-follower/` | WiFi STA + 手写 HTTPS（`embedded-tls`），每分钟打印 B 站某 UP 主的粉丝数 | [链接](bilibili-follower/README.md) |
| `ble-led/` | BLE 控制的板载 RGB 灯：手机写 `on`/`off`，`trouble-host` + `esp-hal-smartled` | [链接](ble-led/README.md) |
| `minio-rs/` | Minino OS 的 Rust 移植：BOOT 键菜单（Portal / wardriving / 802.15.4）、SSD1306 菜单、microSD 落盘、NV 持久化；WiFi 与 802.15.4 是两种不能同固件的形态 | [链接](minio-rs/README.md) |
| `kk-ui-rs`（crates.io） | KK_UI（单色菜单 UI）的 Rust 移植库（只依赖 `core`，画布尺寸由应用给定）：页式 1 bit 画布、首页/菜单/信息页/自绘页、编辑器与弹窗；被 `ili9341-lcd-kkui/`（160×120 原样）与 `ssd1306-oled-spi-kkui/`（128×64 重排）引用 | 版本与特性登记在根 `Cargo.toml`（`cjk-fonts` + `anim-icons`）；库源码不在本仓 |
| `openc6-bios-rs/` | OpenC6 BIOS 微内核（从上游 ESP-IDF C 项目移植）：U-Mode PMP 沙箱 + `ecall`、日志式环形 flash 文件系统、Micro UNIX Shell、Wi-Fi AP/STA + BIOS Setup Web UI、PXE/OTA | [链接](openc6-bios-rs/README.md) |

`secondary-screen-desktop/`、`mp3-desktop/`、`mqtt-desktop/`、`zigbee-desktop/` 与 `lib/` 里的 `screen-capture`、`screen-capture-wayland-wlr` 是**宿主机** crate（Wayland 抓屏 + 三个命令行上位机），
不编进固件、也不进 riscv32 的构建路径：上位机用法见 [secondary-screen-desktop/README.md](secondary-screen-desktop/README.md)。

`esp32c6-top50/`（只读的上游仓库克隆与报告）已 exclude，不参与构建。

## 环境

- `rust-toolchain.toml` 声明的 stable + `rust-src` + `riscv32imac-unknown-none-elf`，`rustup` 会自动装
- `probe-rs` 及 ESP32-C6 调试探针（USB-JTAG）
- 引脚表以各目录 `README.md` 为准（nanoESP32-C6 实际只引出部分 GPIO）

## 构建与烧录

**必须 `cd` 进子目录操作**：各 crate 有自己的 `.cargo/config.toml`（runner、`rustflags`、`DEFMT_LOG` 各不相同），
产物统一落在仓根 `target/`。

```bash
cd rainbow
cargo check           # 交叉编译检查，不碰板子
cargo build --release # lto = "fat"，慢
cargo run             # 构建 + 烧录 + RTT 日志（需探针）
cargo clippy
cargo fmt
```

**不要用 `--workspace`**：仓根没有 `[build] target`，且 workspace 级构建会把所有成员的特性取并集，
纯显示例程会被强行拉进 WiFi+BLE 并集，报 `no global memory allocator found`。一个一个 crate 编。

探针是独占的，另一个终端里的 `cargo run` / `probe-rs` 还开着会占不到设备。

## 日志

- `defmt` + `rtt-target`，`main` 开头 `rtt_target::rtt_init_defmt!();`，串口工具里看不到任何东西
  （例外：`rainbow/` 不要日志，`DEFMT_LOG="off"`、不用 `rtt-target`、`#[panic_handler]` 自己实现）
- `DEFMT_LOG` 已写死在各自 `.cargo/config.toml` 的 `[env]`；`defmt` 1.x 缺省只保留 error，改级别改那里
- 已跑起来的固件可单独挂日志：`probe-rs attach target/riscv32imac-unknown-none-elf/release/<bin> --chip esp32c6`
- `release` 下需 `debug = 2` 才有日志位置，根 `[profile.release]` 已带，别删

## 依赖约定

版本只在根 `Cargo.toml` 的 `[workspace.dependencies]` 出现，成员一律 `xx.workspace = true`；
全部 `default-features = false`。只有 `esp-hal` / `esp-rtos` / `esp-radio` / `esp-alloc` 允许成员
用 `features` 追加——并集会把 WiFi+BLE 整套塞进纯显示例程。

升级依赖：改根 `Cargo.toml` → 根 `Cargo.lock` 刷新 → 逐个目录 `cargo build`。`esp-hal` 升级会连带
`ble-server` / `ble-led` 的 `trouble-host` API。

## 约定

- `#![no_std]` + `#![no_main]`，`edition = "2024"`
- 注释与文档用中文；`struct` / `enum` / `const` / `fn` 写 `///`
- **改引脚必须同步改该目录 `README.md` 的接线表**，那是本仓唯一的硬件文档真源
- 入口两种写法不通用：`http-ping` 用 `#[esp_hal::main]` + 手动 `esp_rtos::start`，
  其它用 `#[esp_rtos::main]`；`#[panic_handler]` 全仓每个 crate 只能有一份
- 提交用显式路径 `git add <文件>`，中文提交信息，行首 `[+]` / `[-]` / `[*]`
