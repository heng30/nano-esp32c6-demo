# AGENTS.md

本仓是 **ESP32-C6 的 Rust 裸机示例集合**，一个 **cargo workspace**：根 `Cargo.toml` 统一管理版本、
特性、profile 与工具链，每个子目录是一个 member crate（各自 `.cargo/config.toml`，因为 runner 和
`rustflags` 各不相同）。所有示例同一技术栈：`esp-hal 1.2` + `esp-rtos` + `embassy`，
目标三元组 `riscv32imac-unknown-none-elf`，日志一律 `defmt` over RTT。

本文件随当前工作目录加载；改哪个子目录的例子就先看对应 `README.md` 的接线表。

## 板子（实测）

nanoESP32-C6（MuseLab v1.0），模组 `ESP32-C6-WROOM-1-N16`，芯片 rev v0.1，MAC `40:4c:ca:5f:ca:14`：

- **Flash 16 MB**（Quad SPI，在模组里，不在片上）、**512 KB HP SRAM + 16 KB LP SRAM**、320 KB ROM，**无 PSRAM**。
  `ld/esp32c6/memory.x` 的 `RAM` 段只有 `0x6E610`（≈441 KB），另 64 KB 等二级 bootloader 退出才释放，
  剩余给 flash cache——帧缓冲这类大缓冲区一律落 `.bss`，加新效果前先算总占用。
- 核：单核 RISC-V HP 最高 160 MHz（LP 核 20 MHz）。
- 复核命令：`espflash board-info`（走 `/dev/ttyACM0` 的 CH343 UART 路，会把板子复位进 flash stub）；
  `probe-rs` 只报芯片型号，**不报 flash 容量**。
- 板载外设：WS2812B（GPIO8）、S1=GPIO9（BOOT）、S2=CHIP_PU（RST）；两个 Type-C（原生 USB-Serial-JTAG + CH343P）。

## 仓库地图

| 目录 | 内容 | 注意 |
|---|---|---|
| `http-ping/` | 本目录：起 WiFi AP（`esp32c6` / `12345678` / 网关 `192.168.2.1`），80 端口响应 `GET /ping` 回 `pong` 并闪 RGB LED（GPIO8），内置 DHCP 服务端 | `curl http://192.168.2.1/ping` 验证；本 crate 自带 `#[panic_handler]` |
| `bilibili-follower/` | 连 WiFi（STA，DHCP）每分钟走 HTTPS 查 B 站粉丝数并打日志：`embedded-tls 0.19`（`rsa` 特性）+ 手写 `GET`，无 `reqwless` | 根 `Cargo.toml` 里 `der` 的钉版是必须的（见注释）；证书链不校验 |
| `3461BS/` | 4 位数码管动态扫描（GPIO0–4 段选、GPIO10/11/18/19 位选） | |
| `assets/` | 仓库公共资源：`unifont.bdf`（GNU Unifont 17.0.04 点阵字库，9 MB，OFL 1.1 / GPLv2+ 双许可） | 只读大文件，`ili9341-lcd/build.rs` 抠 GB2312 字模用；换版本要同步 `assets/README.md` |
| `1588BS/` | 8×8 共阳点阵逐行扫描：行 ROW1–8 接 GPIO0–7、列 COL1–8 接 GPIO10/11/18–23，循环播放 4 帧图案 | 行串 1kΩ 限流；接线见 `1588BS/README.md` |
| `baike/` | 10 脚单位数码管（共阴，A–G + DP + 两个公共端，静态驱动）：段选 GPIO0–7、公共端（3/8 脚）接 GND，0–9 每秒加一 | 引脚以**实测**为准（`3&8=COM`，与 `baike/1digit-7seg-LTS-360.pdf` 的 `1&6=COM` 不同），见 `README.md` |
| `ili9341-lcd/` | 240×320 屏，16 位 8080 并口 + `ili9341`/`embedded-graphics`，占 18 根 GPIO，六个动画效果 + GB2312 中文点阵 | 内置 `build.rs` 生成字模 |
| `ili9341-lcd-slint/` | 同一块屏跑 `slint 1.19`：软件渲染 + 逐行刷屏，8 页效果轮播（`src/effects/` 一个效果一个文件，最后一页是音乐播放器：Rust 画唱片/唱臂/进度条 + Slint 画滚动歌词），`esp-alloc` 256 KB 堆 | 软件渲染器**不支持 `Path` / `transform`**，几何只能 Rust 逐像素画；构建期必须嵌 TTF；接线表指向 `ili9341-lcd/README.md`；Slint 是 GPLv3/商业双许可 || `ili9341-lcd-slint/` | 同一块屏跑 `slint 1.19`：软件渲染 + 逐行刷屏，8 页效果轮播（`src/effects/` 一个效果一个文件，最后一页是音乐播放器：Rust 画唱片/唱臂/进度条 + Slint 画滚动歌词），`esp-alloc` 256 KB 堆 | 软件渲染器**不支持 `Path` / `transform`**，几何只能 Rust 逐像素画；构建期必须嵌 TTF；接线表指向 `ili9341-lcd/README.md`；Slint 是 GPLv3/商业双许可 |
| `ili9341-lcd-lvgl/` | 同一块屏跑 `lvgl 9.6`，走 `lvgl-rust 0.3.1` 安全包装（两页：音乐播放器页 `lv_image` 旋转唱片 + `lv_line` 唱臂 + `lv_bar` 进度 + `lv_label` 歌词；36 秒后插播 30 秒客厅控制面板 `src/home.rs`，`lv_arc` 恒温盘 + `lv_switch` + `lv_slider` + `lv_button`），控件只留 4 字节 `Handle`、每帧重新解析，`#![no_std]` 且不用 alloc | 唯一需要 C 工具链的示例：先 `nix-shell`（`shell.nix` 给 riscv32 交叉 GCC/binutils/libclang），nolibc 的头由 `src/cshim/include` 顶替、`.cargo/config.toml` 里用 `CPATH` 注入；`CPATH` 是绝对路径，换机器要改；LVGL 配置是本目录的 `lvgl-config/lv_conf.h`（`DEP_LV_CONFIG_PATH`），`LV_USE_OBJ_ID` 那三行不能删，加控件要同时看 `LVGL_RUST_HANDLE_SLOTS`（默认 32，现设 64）；默认只开 montserrat 14 字体 |
| `ili9341-lcd-secondary-screen/` | 同一块屏当桌面副屏：USB CDC（`/dev/ttyACM*`）、板载 CH343 的 UART0、WiFi TCP 服务端（连 `R3` 热点，`TCP_PORT = 8080`）三条链路同时收上位机推来的 320×240 帧，按 16×16 tile 局部刷新 | 屏接线同 `ili9341-lcd/`，见 [`README.md`](ili9341-lcd-secondary-screen/README.md)；协议常量在 `src/link/protocol.rs`（`link/` 下按职责拆成 protocol/pool/tile/render/serve），要与 `secondary-screen-desktop/src/link.rs` 同步改；这是本仓第二个拉 `esp-radio` + `esp-alloc` 的显示例程 |
| `ili9341-lcd-video-player/` | 同一块屏的无声视频播放器：AVI 用 `include_bytes!` 内嵌（`assets/videos/test-320x240-without-audio.avi`，320×240 MJPEG、25 fps、218 帧，原样铺满），`zune-jpeg 0.5` 软解后就地压成 RGB565，走 `ili9341-lcd` 那套并口驱动（GPIO 直写 `out` + `ili9341 0.6`），实测 8 fps（decode 65 ms + draw 52 ms）循环；屏右上角叠 `NNN fps` | 屏驱动**不自己实现**：`src/display.rs` 是 `ili9341-lcd/src/display.rs` 的副本，改那边要同步；PARL_IO + DMA 试过并否掉（10 MHz 出向左倾斜的平行四边形、5 MHz 出斜纹网格；PCNT 实测 25,600 像素多 67 个脉冲且散在整段流里，不可补偿），完整测量表在该目录 README，不要再重走；I2S 并行在 esp-hal 1.2 是 `#[cfg(esp32)]`；堆 368 KB（解码 RGB 230.4 KB 就地压包，256 KB 会在帧尾分配失败） |
| `ssd1306-oled-spi-kkui/` | 0.96 寸 SSD1306 128×64 OLED（SPI）上跑 `kk-ui-rs 0.5` 的模拟例子（`examples/sim/app`，12 个路由：首页/设置/监测/波形/关于/组件/取值/数学/图标/控件/动图/运行时）；画布就是屏的 GDDRAM，1 bit 帧缓冲整块一次递交；SCLK=GPIO6 / MOSI=GPIO7 / CS=GPIO0 / DC=GPIO1 / RES=GPIO2 | 屏驱动走 `ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧一次 `draw`），CS 由 `embedded-hal-bus::spi::ExclusiveDevice` 按事务翻转；根 `Cargo.toml` 给 `kk-ui-rs` 开了 `cjk-fonts` + `anim-icons`；`src/app/` 是上游副本但 `icons`/`gadgets`/`anims`/`runtime` 四页按 128×64 重排过（上游按 160×120），`autoplay.rs` 没移植；画布高度必须是 8 的倍数 |
| `ssd1306-oled-spi-kkui-folder/` | 同一块 SSD1306 上的 microSD 文件管理器：首页三入口（文件夹 / 卡信息 / 恢复系统），列表可进目录、新建文件（kk-ui 的 LineInput 输入 8.3 短名）、打开 `.TXT`（按屏宽折行 + 右侧滚动条）、打开 `.BMP`（1 bit 与 24 bit，Bayer 抖动压成单色）、看文件信息、删除（列表长按确定 → 动作菜单），「恢复系统」重新格式化并写示例文本 + 两张 BMP + 子目录 | **屏与卡共用 SPI2**（C6 只有 SPI2 可用）：SCLK=GPIO20 / MOSI=GPIO21 / MISO=GPIO22，屏 CS=GPIO0 / DC=GPIO1 / RES=GPIO2，卡 CS=GPIO23——屏的 D0/D1 不再接 GPIO6/7；`src/bus.rs` 自实现 `SpiDevice`（每事务切频率 + 翻 CS），`src/card.rs` 用 `impl BlockDevice for &'static Card` 让格式化与挂载共用同一块卡；卡座 VCC 仍必须 5V；`src/fat32.rs` 与 `micro-sd-spi/` 同源，改那边要同步 |
| `ssd1306-oled-spi-mirui/` | 同一块 SSD1306 128×64 OLED 上用 `mirui 0.57`（`no_std` + alloc）画音乐播放器：左边 `#[view]` 自绘转盘（纹路环 + 33⅓ rpm 标记线 + 唱臂唱针），右边曲名 / `ProgressBar` / 三行歌词（当前行反白）；帧缓冲是 mirui 的 RGB565，flush 回调里按亮度压成 1 bit 再整块写 GDDRAM | 接线与 `ssd1306-oled-spi-kkui/` 完全相同（SCLK=GPIO6 / MOSI=GPIO7 / CS=GPIO0 / DC=GPIO1 / RES=GPIO2）；mirui 在 `no_std` 上没有时钟源，`EspClock` 插件把 `esp_hal::time::Instant` 接给 `core::time::set_clock`；盘面只画白线（唱臂是白的，白盘面会让它消失）；没有按键，自动循环 3 首 36 s |
| `ssd1306-oled-spi-kkui-mp3/` | 同一块屏的 MP3 播放器：首页三入口（音乐 / 卡信息 / 设置），设置页含播放模式（single / loop / random，弹选项框）与恢复系统，列表只列 `.mp3` 与子目录，选中就 `threepm` 定点解码 + I2S0 双缓冲送 MAX98357A（BCLK=GPIO4 / LRC=GPIO5 / DIN=GPIO6）；屏与 SD 共用 SPI2（SCLK=GPIO20 / MOSI=GPIO21 / MISO=GPIO22、屏 CS=GPIO0 / DC=GPIO1 / RES=GPIO2、卡 CS=GPIO23），UI 走 `kk-ui-rs 0.5` | **第三个需要交叉 C 工具链的示例**（`threepm`），先 `nix-shell`；`src/cshim/include` 是 `max-98357a-amp/` 那套头的副本；文件系统是 `embedded-sdmmc 0.10` + 从 `ssd1306-oled-spi-kkui-folder` 复制的 `src/fat32.rs`，只认 8.3 短名（长名靠上位机上传前压短名）；卡挂不上就自动格式化成无分区表的 FAT 卷；播放设置存卡根 `SETTINGS.CFG`（开机读回）；上传走 4 KB 一块的 `DATA <n>` + `OK` 分块协议（CDC 无流控，整块灌会丢字节）；UI / 播放 / CDC 三个 future 用 `join3` 跑在同一个执行器线程上，卡操作全同步阻塞且不跨 await |
| `ssd1306-oled-spi-kkui-joystick-mp3/` | 把 `ssd1306-oled-spi-kkui-mp3/` 的操作从三个按键换成 B103267 双轴摇杆：**屏 CS / DC 改成 GPIO10 / GPIO11**（RES 仍 GPIO2，卡 CS 仍 GPIO23），腾出 GPIO0 / GPIO1 给摇杆 VRX / VRY（C6 只有 GPIO0–6 是 ADC1），SW=GPIO18 内部上拉当确定键 | 除 `src/joystick.rs` 外全是 `ssd1306-oled-spi-kkui-mp3/` 的副本（含 `src/app/`、`card.rs`、`fat32.rs`、`link.rs`、`player.rs`、`settings.rs`、`cshim/`），改那边要同步；摇杆每拍只报「按住哪个键」，消抖 / 长按重复 / 长按确定=返回都交给 kk-ui 0.6；两轴同时出死区时取偏离更大的那根轴（否则推斜一次走两行），死区 100 / ±1000，回中基准开机采 32 次；左 / 右由 kk-ui 在分发前折成上 / 下 |
| `ssd1306-oled-spi-kkui-joystick-inmp441-microphone/` | `ssd1306-oled-spi-kkui-joystick-mp3/` 加录音：首页四入口（录音 / 文件夹 / 卡信息 / 设置，文件夹用 `icons/folder.bin`、录音用 `icons/mic.png` 转的 32×32 XBM），录音页自绘麦克风 + 脉动圆环 + 8 根电平条，INMP441 走 I2S0 RX（SD=GPIO7，BCLK/LRC 与 MAX98357A 共用 GPIO4/GPIO5）录成 `/REC/RECnnnn.WAV`（16 bit 单声道 16 kHz，44 字节标准头，收尾 seek(0) 回写长度）；列表同时列 `.mp3` 与 `.wav`，WAV 走裸 PCM 直出 | **C6 只有一个 I2S0**，录与放不共存：`src/audio.rs` 用 `steal()` 按方向现建 TX/RX（引脚随之重新路由），播放任务每首歌开建、结束即丢，录音任务先 `player::stop()` 再等 `audio::tx_alive()` 落到假才建 RX；`src/recorder.rs` 是新增任务（`join4` 里第四个 future），`src/app/record.rs` 是新增页面；除这两处与 `player.rs`（按需建 TX + WAV 播放）、`card.rs`（`.wav` 入列 + `/REC` 建目录/续号）外全是 `ssd1306-oled-spi-kkui-joystick-mp3/` 的副本，改那边要同步；同样要 `nix-shell` |
| `ssd1306-oled-spi-kkui-hw-040-mp3/` | `ssd1306-oled-spi-kkui-joystick-mp3/` 的输入换成一个 HW-040 旋转编码器（EC11 同族）：拧出上 / 下走 `kk_ui::Input::encoder_delta`，按压当确定键、长按当返回；CLK=GPIO0 / DT=GPIO1 / SW=GPIO18（三根线全内部上拉），屏 CS=GPIO10 / DC=GPIO11 / RES=GPIO2、卡共用 SPI2 的接线与 joystick 版完全相同 | 除 `src/rotary.rs`（正交解码跳变表 + 每卡位 2 步折算）外全是 `ssd1306-oled-spi-kkui-joystick-mp3/` 的副本，改那边要同步；主轴 5 ms 采一拍，快拧会丢格但不乱跳；同样要 `nix-shell` |
| `ssd1306-oled-spi-kkui-template/` | SSD1306 128×64 OLED + B103267 摇杆 + `kk-ui-rs 0.6` 的最小起步模板（不是 demo 副本）：首页三入口（设置 / 波形 / 关于）、`MenuAction::Int`/`Bool` 两个绑定、一个正弦自绘页；屏 D0=GPIO18 / D1=GPIO19 / RES=GPIO20 / DC=GPIO10 / CS=GPIO11，摇杆 VRX=GPIO2 / VRY=GPIO3 / SW=GPIO21 | 只 4 个文件：`src/app.rs`（页面表 + 自绘页）、`src/joystick.rs`、`src/display.rs`（`ssd1306-oled-spi-kkui/` 同名文件的副本，改那边要同步）、`src/main.rs`；摇杆回中基准开机采 32 次、死区 100 / ±1000，键位消抖与长按返回交给 kk-ui；**摇杆 VRX/VRY 只能接 GPIO0–GPIO6**（C6 的 ADC1 只这 7 个通道），模块 `+5V` 脚必须接 3V3 |
| `ssd1306-oled-spi-kkui-nes/` | 模板的波形页换成 **NES 模拟器**：内核是 crates.io `x-nes 0.1.2`，ROM `roms/brix.nes`（Brick Breaker 打砖块，Aleff Correa，MIT，24,592 B，mapper 0）用 `include_bytes!` 内嵌；摇杆两轴独立判方向（可斜），单键三档：点按 = A、按住 0.5 s = 一帧 START、按住 2.5 s = 退出（kk-ui 自己的长按返回在这个页面被忽略，否则 0.5 s 发 START 时会直接退出）；只有停在 NES 页主循环才 `run_frame`，画面按采样点取亮度 → 用「最暗/中位/最亮」三标尺做两端反白（背景纯黑、暗部与亮部全白，**不抖动**）压成 1 bit | **`x-nes 0.1.2` 的 no_std 路径是坏的**（没写 `extern crate alloc`，关 std 后 `Box`/`Vec` 全未定义），且它自带 `#[panic_handler]` 会与 `panic-rtt-target` 撞 lang item，所以仓里 `lib/x-nes/` 是只改这两处的副本，上游修好后改回 crates.io；必须 `cargo run --release`（debug 会把 ~80 KB 的 `Bus`/引擎在栈上造一遍）；`Bus` ~70 KB + 引擎 9 KB + `esp-alloc` 96 KB 堆都在 `.bss`（约 191 KB）；MMC3 未支持，换 ROM 只能挑 NROM/UxROM/CNROM/MMC1/AxROM/GxROM；`src/display.rs` 是 `ssd1306-oled-spi-kkui/` 的副本、`src/joystick.rs` 是模板副本 + `Reading`；**实测约 17～18 fps**（`nes=85 emu=52289us`，1 帧模拟 51 ms；最初是 4 fps / 245 ms）：提速全在 `lib/x-nes`——整行渲染、dot 快进（事件点按 tick 进入时的 cycle 算，`cy==1` 不能快进）、`Ppu::set_sample` 只渲染 64×128、`set_audio_enabled(false)`（APU 每周期跑 f64 混音，C6 没有 FPU）、`dmc_enabled` / `lazy_ppu_sync`、精灵列位图、去 `Box`；`iram` 特性实测更慢别开，`open_bus_enabled` 关掉能再省 15% 但会改变这个 ROM 的帧哈希；24 fps 还差 30%，瓶颈在 6502 解释器本身 |
| `ssd1306-oled-spi-kkui-zigbee/` | 模板的波形页换成 **ZigBee 状态卡**：板子当 PAN 协调器，协议栈用 `panweave 0.5`（真 NWK/APS/ZDO/ZCL/BDB，sans-io，板端只执行 `MacAction`、喂 `on_radio_frame`），上电建网、每 60 s 刷一次入网窗口（BDB 窗口 180 s，等于常开），屏上四行是 PAN/信道/短地址/子设备与收发计数 | **不用 C6 的 802.15.4 射频**：`esp-radio` 的 `ieee802154` 与 WiFi 互斥（build.rs 里断言）、仓里只有一块板，所以把 UART0（板载 CH343，GPIO16=U0TXD / GPIO17=U0RXD，2 Mbaud，两边必须一致）当空中接口，帧格式 `[0xA5, kind, len, payload]`（kind 0 = MAC 帧、1 = 信道通知）与 `zigbee-desktop/src/link.rs` 必须一起改；原生 USB-CDC 不能用——它和 RTT 抢 `USB_SERIAL_JTAG`，一初始化 probe-rs 就掉线；上位机打开 CH343 时的 DTR 会复位板子，属预期；持久化是 `MemoryStorage`、随机源是 `TestRng`，都不适合真部署；入网窗口用 `Stack::permit_join_network(180)` 每 60 s 刷一次，**不要**换成 BDB 的 `open_network()`——后者 procedure 忙时返回 `Node(Busy)` 且不延长窗口，重复调用等于没刷；`src/display.rs`、`src/joystick.rs` 是 template 的副本 |
| `ssd1306-oled-secondary-screen/` | 同一块 SSD1306 128×64 OLED 当桌面副屏：`link/` 五个子模块（protocol/pool/tile/render/serve）从 `ili9341-lcd-secondary-screen/` 整份搬来，只把面板几何改成 128×64（8×4 = 32 块）、`SCALE_DEFAULT` 保持 1，`tile.rs` 把解码后的 16×16 RGB565 交给 `display.draw_tile`：亮度 `(2R+5G+B)/8` 与 4×4 Bayer 阈值比较压成 1 bit，写进与 GDDRAM 同布局的 1024 字节镜像后只刷它盖住的两页（256 B）；三条链路（USB CDC + UART0 2 Mbaud + WiFi TCP `R3`:8080）与参考实现相同 |上位机 `secondary-screen-desktop/` 不用改：它从 `0x85` 拿几何信息，128×64 是 16 的倍数即可；`POOL_BLOCKS` 从 13 降到 4（一整帧只 32 块，槽池按 worst-case 16.6 KB 消息算仍占约 66 KB）；屏驱动是 `ssd1306-oled-spi-kkui/` 那套 `ssd1306 0.10` + `ExclusiveDevice`，接线表指向该目录 |
| `ssd1306-oled-spi-kkui-baike-SN74HC595N/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）外接 `baike/` 的单个数码管，段线交给 **SN74HC595N** 移位寄存器：DS=GPIO0、SHCP=GPIO1、STCP=GPIO4，`/OE` 接 GND、`/SRCLR` 接 3V3，QA–QH 串 220–330Ω 到 A–G + DP（共阴，COM 接 GND）；模板的波形页换成 LED 页，屏上按 `segment_rect()` 画出八只发光二极管（点亮实心、熄灭留边框） | 段码只有一份：`app::led_mask()` 由 LED 页状态算出 `FONT[digit] | DP`，`on_draw` 与主循环推 595 用的是同一个函数，`Shift595::write()` 先发最高位（先移进去的会被挤到 QH）；`src/digit.rs` 的 `FONT` 与 `baike/src/main.rs` 同一张表，改一边要同步；`src/app.rs`/`src/joystick.rs`/`src/display.rs` 分别是 template 的副本，改那边要同步 |
| `ssd1306-oled-spi-kkui-ir/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加红外自发自收：模板的波形页换成红外页，左栏画发送涟漪、右栏画接收涟漪，下半屏两行是发出去（TX）与收回来（RX）的文本 | 红外链路的 `src/ir.rs` 是新增文件：RMT 通道 0 发（`carrier_modulation` 硬件出 38 kHz，DAT=GPIO4）、通道 2 收（memsize 2 = 96 个脉冲码，OUT=GPIO5），`Rmt::new(80 MHz)` + 通道分频 80 → 1 tick = 1 µs，但**载波高/低宽度用的是 `rmt_sclk`（80 MHz）周期、不是通道 tick**（寄存器值再 +1，38 kHz 填 701/1402；按 tick 填 9/17 会得到 3 MHz，接收头完全不认）；帧尾还要补一个载波段，否则最后一位的静默会和帧尾空闲合并、最后一位永远读成 1；解码把短于 300 µs 的反向毛刺并进相邻段（AGC 在长载波段里会漏）；收发放在独立 embassy 任务里用 `join` 并发、`with_timeout` 兜底 600 ms，界面通过 `kk_ui::Shared<View>` 拿快照（不阻塞 UI 循环）；协议是自定义脉冲距离编码（引导 8 ms + 每 bit 1 ms 载波，间隔 1/3 ms 表 bit，8 字节 ASCII + 异或校验），开机自检会把每个预设编码再解一遍；发射头必须是**裸 LED** 型（V1221 的 DAT 直接驱动 LED，载波由 RMT 出），换自带振荡器的使能型模块要关掉 `carrier_modulation`；两件对射间距 5–20 cm，太近反而被 AGC 压掉 |
| `ssd1306-oled-spi-kkui-ir-nec/` | 同一套屏 + 摇杆 + 红外对管（接线与 `ssd1306-oled-spi-kkui-ir/` 完全一样），换成发**通用 NEC 遥控码**：摇杆上下在 6 个预设（`POWER`/`MODE`/`VOL+`/`VOL-`/`MUTE`/`TEST`，表在 `src/nec.rs` 顶部 `PRESETS`）间切换，确定键发一帧、长按返回；空态状态行显示预设标签、`TX` 行就是「按下去会发的那一帧」，下半屏两行是发出去与收回来的 `地址/命令` 十六进制 | 编解码**不在本目录**：`src/nec.rs` 只做 RMT 通道 + 24 行汇总逻辑，码表/容差/极性对齐全走 `lib/ir-nec`；`decode` 用引导段自身电平定极性（接收头有载波时输出低，开机自检拿发射码表回解时又是高），反码对不上就当帧没收到，重复帧（9000 + 2250 µs）也返回 `None`；载波高/低仍按 `rmt_sclk` 周期填 701/1402、通道分频 80 得 1 tick = 1 µs、空闲门限 4 ms（必须大于最长位间隔 1690 µs）；**别按「1 A 脉冲」设计驱动**——IR333-A 的 1 A 只在 ≤100 µs / ≤1% 占空比下允许，38 kHz 1/3 占空按连续 100 mA 算；`src/display.rs`/`src/joystick.rs`/`src/app.rs` 分别是 template 与 ir 版的副本 |
| `ssd1306-oled-spi-kkui-hc-sr04/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 HC-SR04 超声测距：模板的波形页换成测距页，声波脉冲从左边发射端走到右边的目标墙再回来，墙的横坐标按读数线性移动（`SCALE_CM = 200` 映射到 `x = 10..122`），右上角是距离 cm、左下角 `ECHO OK` / `NO ECHO`、右下角是 ECHO 宽度 µs | HC-SR04 的 `GND VCC TRIG ECHO` 四脚：**VCC 接 5V**、TRIG=GPIO22、ECHO=GPIO23 必须经 1k/2k 分压（模块 5 V 器件，ECHO 是 5 V 推挽输出，直连是在赌 C6 的 IO 耐压）；`src/sonar.rs` 是新增文件，用 `esp_hal::time::Instant` 忙等读 ECHO 电平（不起 RMT / 输入捕获），读数写进 `kk_ui::Shared<Reading>` 的 `VIEW` 供页面画；测一次会阻塞最长约 27 ms，所以 `main` 只在 `app::on_sonar(ui.current_page())` 为真时按 `MEASURE_INTERVAL_MS = 200` 触发，别改成无条件测；模块手册在 `doc/hc-sr04.pdf` |
| `ssd1306-oled-spi-kkui-frame/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **3 脚数字火焰模块**（`GND` / `VCC` / `DO` + 3362 微调电位器，板载比较器把光敏管电流跟电位器门限比，DO 直接出高低电平）：VCC 接 **3V3**（接 5 V 时 DO 推到 5 V 会超 IO 耐压）、DO 接 GPIO4 当普通数字输入（内部上拉兜底）；`flame::FlameSensor` 只读电平 + 连续 3 拍（15 ms）消抖，门限/迟滞/噪声自适应全部没了（比较器 + 电位器在硬件里），极性靠顶部 `ACTIVE_LEVEL`（默认 `Low`，有火拉低，模块反相就改这一个常量），开机打 `flame do active=<bool>` 供对照。模板的波形页换成火焰页，`on_draw` 按 `FLAME_ROWS` 表逐档扫火苗（26 档 × 2 行，`(中轴 x, 半宽)`，半宽在三分之二高度处最大、中轴随高度漂移所以火苗微微右歪），亮时每档 `draw_hline` 填满、灭时只画左右两条 `draw_vline` 边（1–2 px 宽的顶部几档一律填实，否则会散成点） | 只管「有/没有」：模块若带 `AO` 脚，接 GPIO4 走 ADC 才能做出火势大小；电位器拧过头会一直报 `ON`（没火源时 `active` 应为 `false`）、门限太高则火凑上去也不翻；摇杆的 ADC1 不再被借出去，`joystick.rs` 已去掉 `adc()` 借出口；`src/display.rs`、`src/joystick.rs` 是 `ssd1306-oled-spi-kkui-template/` 的副本，改那边要同步 |
| `ssd1306-oled-spi-kkui-sound/` | 模板的波形页换成声音页：接 3 脚数字声音模块（`GND`/`VCC`/`OUT`，见 `frame/` 那套比较器模块），`OUT` 接 GPIO4 + 内部上拉，屏左边麦克风、右边五根电平条按相位表跳，摇杆按下翻转检测开关（关掉后画面冻住、标题 `SOUND OFF`） | `src/sound.rs` 是新增文件（2 拍消抖 + 200 ms 保持，`ACTIVE_LEVEL` 默认 `Low`）；`src/display.rs`/`src/joystick.rs` 是 template 的副本，`src/app.rs` 是 frame 版的改写，改那边要同步 |
| `ssd1306-oled-spi-kkui-lm35dz/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **LM35DZ 模拟温度传感器**（TO-92 三脚，平面朝自己：1=+Vs→**5V**、2=Vout→GPIO4（ADC1_CH4）、3=GND）：模板的波形页换成温度页，左边温度计（管身 + 球泡，水银柱按 0–100 °C 线性升降，右侧 0/25/50/75/100 五道刻度），右边当前温度与进页面以来的 MIN/MAX，主循环每拍采一次 ADC 写进 `app::TEMP_DECI`、`on_tick` 发现变了才重画 | 读数走 `enable_pin_with_cal::<_, AdcCalCurve<_>>`（要 `unstable` 特性，根 `Cargo.toml` 已开）直接拿毫伏，衰减选 `_6dB`（约 1750 mV 满量程），0.1 °C 与 1 mV 是同一个数、内部一律用 0.1 °C 计价；`src/lm35.rs` 是一阶低通（新值占 1/4）+ 开机自检（`<30 mV` 报没接、`>1700 mV` 报顶到量程）；**`+Vs` 必须接 5V**（手册下限 4 V，接 3V3 超范围）；`src/joystick.rs` 是模板的副本 + `adc()` 借出口（ADC1 分时给摇杆与传感器）；手册在 `doc/lm35.pdf` |
| `ssd1306-oled-spi-kkui-sw-520d/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **SW-520D 震动开关**（两个脚的滚珠开关，无极性无供电：一脚 GND、一脚 GPIO4 内部上拉）：模板的波形页换成震动页，球按 `JITTER` 表绕中心乱跳、波纹按强度往外扩、底部点线强度条同步，`on_tick` 在强度或动画格变了才重画 | 强度判据是**一个 100 ms 窗口里电平翻了几次边沿**（`SATURATE_EDGES = 12` 封顶）而不是电平高低，所以开关装反、静止时停在导通状态都不影响；窗口之间按 `DECAY = 15` 衰减，手停下约 0.7 s 平滑回零，跨过 `ACTIVE_LEVEL = 20` 才打一行日志；摆位比接线更容易踩坑——有引线的导通触发端要朝下或平放，无引线端朝下时手册说晃动「极不易触发」；`src/shake.rs` 是新增文件，`src/display.rs`/`src/joystick.rs` 是 template 的副本，改那边要同步；手册在 `doc/sw-520d.pdf` |
| `ssd1306-oled-spi-kkui-vibration/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **三脚震动马达模块**（`GND` / `VCC` / `IN`，`IN` 是**驱动输入**、不是检测输出，给电平马达就转）：`VCC` 接 3V3、`IN` 接 GPIO4 走 **LEDC**（低速定时器 0 + 通道 0，`DriveMode::PushPull`，`Duty10Bit`），模板的波形页换成马达页——壳体 `draw_circle` + 偏心块 `draw_disc` 按 `JITTER` 表在壳里偏（偏移乘力度）、两侧波纹按力度决定条数并按 `ANIM_MS` 相位伸缩、右侧 `VIBRA` / `RUN`\|`STOP` / `draw_progress_bar` 力度条 | 力度是摇杆 **X 轴绝对映射**（`(x + 1000) / 2` → `MOTOR_DUTY` 千分之一单位，回中 50%），只在马达页生效（`app::page_slot(..) == app::MOTOR_SLOT`），菜单里推摇杆不会让马达抽；**摇杆按下 = 开关马达**：页内 `InputAction::Ok` 翻转 `app::MOTOR_ON`，`InputAction::Back`（长按确定）才退页，主循环 `duty = if on { MOTOR_DUTY } else { 0 }` 再折成百分比写 LEDC（关掉输出 0% = 恒低），只在百分比变化时 `set_duty` 并打 `motor duty N%` 日志；`MOTOR_ON` 默认 `false`（进页面不震），离开页面状态保留；`src/joystick.rs` 是 template 副本 + `axis_x()`，`src/display.rs` 同样是副本，改那边要同步；esp-hal 修掉 `ls_freq_hw` 后要把 `PWM_FREQ_HZ` 改回 `20_000` |
| `ssd1306-oled-spi-kkui-sr301/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **SR301 人体红外感应模块**（PIR，3 脚 `GND` / `VCC` / `OUT`：`VCC` 接 **5V**、`GND` 接 GND、`OUT`→GPIO4 走 **ADC1_CH4**；这颗模块**没有电位器**，`OUT` 是传感头直出的模拟电平，实测没人 0 V、有人约 1.8 V，低于 GPIO 数字门限 0.75×3.3 V≈2.5 V，按 `Input` 读会永远判低）：模板的波形页换成感应页，左半屏圆心 `(33,34)`，有人时中心 `draw_disc` 实心 + 三道 `draw_circle` 按相位往外扩（`RING_MIN`=9 / `RING_SPAN`=15 / `RING_STEP`=5，`ANIM_MS`=90），没人或停检测时只留静止轮廓；右半屏三行是 `DETECT` / `ON`\|`OFF` / `HUMAN`\|`IDLE`（停检测时为 `-`） | **摇杆按下（确定键）切检测开关**：页内 `InputAction::Ok` 翻转 `app::DETECT_ON`（关掉时顺手清 `HUMAN_PRESENT`，否则屏上停最后一帧实心态），`InputAction::Back`（长按确定）才退页；主循环只在 `DETECT_ON` 为真时 `sensor.read(joystick.adc())`，关着就完全不碰传感器；`src/sr301.rs` 是新增文件（`enable_pin_with_cal::<_, AdcCalCurve<_>>` 读毫伏，阈值 `PRESENT_MV`=900，`DEBOUNCE_TICKS`=3 即 15 ms 消抖，翻转打 `sr301 human 1793mV` / `sr301 idle 6mV`）；ADC1 归摇杆独占，`Joystick::adc()` 借出口供传感器分时读；模块上电有 **30–60 s 预热期**；`src/display.rs`/`src/joystick.rs` 是 template 的副本，改那边要同步 |
| `ssd1306-oled-spi-kkui-hydz/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **HYDZ HYT-1205 有源蜂鸣器**（5 V 额定 3~7 V、2.5±0.3 kHz、≤30 mA、85 dB@10 cm，裸管两脚无极性）：模板的波形页换成蜂鸣页——中间一只喇叭（响时壳体实心 + 右侧一对声波），左下 `PLAYING` / `PAUSED`，主循环写 `app::BUZZ_ON`、`on_tick` 发现 `BUZZ_ON` 或 `BUZZ_PLAYING` 变了才重画；**进页面默认停**（`on_enter` 里清 `BUZZ_PLAYING`），确定键翻转 `BUZZ_PLAYING`，长按确定退回首页 | **有源蜂鸣器内部自带振荡器，音高锁在 2.5 kHz 附近，发不出 12 平均律**，所以屏上刻意不画音阶，只有 140 ms 响 + 70 ms 停的节拍（`app::tone_on` 按累计播放时间取模，暂停时计数不推进、恢复后接着数）；两脚无极性，现在是**直挂 GPIO**：`3V3 → 蜂鸣器正极`、`蜂鸣器负极 → GPIO6`，GPIO 当低边开关所以**低电平响**（上电写 `Level::High` 免得开机就叫）；手册额定 ≤30 mA 超 C6 单个 IO 的推荐驱动，只适合 140 ms 短鸣，要长鸣得串 S8050（高电平响，`set_low`/`set_high` 对调）；蜂鸣器只在 `page==BUZZ_SLOT(4)` 且播放中才通电，别的页面一直断电（免得菜单里滴滴叫）；`src/display.rs`、`src/joystick.rs` 是 template 的副本，改那边要同步；手册在 `doc/hyt-1205.pdf` |
| `ssd1306-oled-spi-kkui-tone/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **无源蜂鸣器**（裸管两脚）：模板的波形页换成音调页——左边圆形蜂鸣器（响时膜片 `draw_disc` 实心 + 右侧两层声波），右边 `TONE` / 音名 / 频率 / `PLAYING`\|`PAUSED`；主循环写 `app::TONE_ON` / `app::TONE_NOTE`，`on_tick` 三者任一变了才重画 | 这里终于能出真正的十二平均律：`esp_hal::ledc` 低速定时器 0 + 通道 0 在 GPIO6 上出 50% 方波，`app::NOTE_HZ` 从 C4 262 Hz 到 B4 494 Hz；**换音只能改分频**——`channel.configure(Config { timer: &timer, .. })` 拿走的是定时器的不可变引用，之后借不到 `&mut` 做 `timer.configure()`，所以开机配一次音高，之后每次换音走 `TimerHW::configure_hw(divisor)` + `update_hw()`（`divisor = (src_hz << 8) / freq / 2^10`（C6 的 APB 实测 40 MHz，等价于 `10 000 000 / f`，C4–B4 落在 20 200～38 200，仍在 256～262 143 的合法区间））；不响时把占空比设 100%（恒高，蜂鸣器两端无压差），别用 0%（那是把 3V3 直接压在音圈上，一直灌 30 mA）；进页面默认停（`on_enter` 清 `TONE_PLAYING`），确定键开播 / 暂停，长按确定返回；无源蜂鸣器额定 20–30 mA 也超 C6 单 IO 推荐值，直挂只适合这种短鸣，长鸣要串 S8050（代码不用改）；`src/display.rs`、`src/joystick.rs` 是 template 的副本，改那边要同步 |
| `ssd1306-oled-spi-kkui-micro-servo/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **SG90 微型舵机**：模板的波形页换成伺服页——左边舵机壳体 `draw_frame` + 转轴 `draw_circle` + 0–180° 摆动弧（15° 一节点折线，以竖直为中心左右对称：0° 左水平 / 90° 正上 / 180° 右水平）+ 跟着动的转臂，右边 `SERVO` / 角度 / 脉宽 / `LEFT`\|`CENTER`\|`RIGHT` | 舵机三线：棕 = GND、红 = **外接 5 V（≥1 A）+ 与板子共地**（4.8–6 V；**别接板上 5V/VBUS**：实测舵机启动把 VBUS 拉低后 AMS1117 掉压、3V3 崩，屏直接熄灭、ADC 一起乱；也别接 3V3 或 GPIO，空载 ~90 mA、堵转 700 mA）、橙 = GPIO7 走 **`esp-hal-servo 0.4`**（crates.io，纯 `esp-hal`）的 `Servo::new`，LEDC 低速定时器 0 + 通道 0、50 Hz、`Duty11Bit`，标定就是 `ServoConfig { pulse_width_ns: SERVO_PULSE_NS, ..ServoConfig::sg90(Duty11Bit) }`；`SERVO_FREQ_HZ = 25` + `SERVO_PULSE_NS = 860_000..4_300_000`——**esp-hal 在 ESP32-C6 上把 APB 当 40 MHz（实际 80 MHz），所以引脚真实脉宽 = `pulse_width_ns` 的一半、频率 = 请求值的两倍**：实测 `LEDC_TIMER0_CONF`（`0x6000_70A0`）`= 0x0030_D40B`（`clk_div=100000` 即按 40 MHz 算）、计数器 `0x6000_70A4` 回绕周期在请求 50 Hz 时只有 10 ms（100 Hz），改成 25 Hz 后 20 ms（真 50 Hz）；因此标称 860–4300 µs 的引脚真实脉宽是 **430–2150 µs ↔ 0–180°**，正是 SG90 手册范围。标定弯路：`sg90()` 默认 500–2400 顶死左限位堵转、1.0–2.0 ms 只走约 60°、760 µs–1.95 ms 约 90° 且不对称（差点误判成「只有 90° 行程」）、860 µs–2.50 ms 约 150°；**esp-hal 修掉 `ls_freq_hw` 后要把 `SERVO_FREQ_HZ` 写回 50、`SERVO_PULSE_NS` 改回真实脉宽 `500_000..2_500_000`**，核对方式是数 100 ms 内 `0x6000_70A4` 回绕次数（应为 20000 µs 一个周期）；`SERVO_MAX_DEG` / `app::TRAVEL_DEG` / `ServoConfig::max_angle` 三处必须同为 180（max_angle 不同步会把输出角度压掉）；改角度只调 `servo.set_angle(deg as f32)`，定时器要 `&'static`（放 `StaticCell`）；角度由摇杆 X 轴绝对位置映射（`angle_from_x`，死区内 x = 0 → 90°）；`joystick::normalize` 的两端用实测行程 `ADC_RAW_LOW = 2160` / `ADC_RAW_HIGH = 4081` 而不是 ADC 满量程，否则推满只出 `-450…+915`、角度被夹在 49°–172°，主循环用 `page_slot == app::SERVO_SLOT` 挡着，只在伺服页才动舵机；`src/joystick.rs` 是模板副本 + 存下归一化后的 `x`/`y` 并给出 `axis_x()`；`src/display.rs` 同样是副本，改那边要同步 |
| `ssd1306-oled-spi-kkui-dc-motor/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **一只直流电机**（裸 MOSFET 低边驱动、**只能单向**）：模板的波形页换成电机页——左边叶轮（`draw_circle` 外圈 + `draw_disc` 轴心 + 三条 `draw_line` 桨叶，16 等分方向表 `BLADE_POINTS`，三条取偏移 0/5/11），右边 `MOTOR` / 百分比 / `draw_progress_bar` / `RUN`\|`STOP`，`on_tick` 只在 `MOTOR_DUTY` 或 `MOTOR_PHASE` 变了才重画 | MOSFET 栅极（或 NPN 基极经 1 kΩ）接 **GPIO7**、源极 GND、漏极接电机负极，电机正极接**外接独立电源并与板子共地**；**别用板上 5V/VBUS 给电机供电**（启动把 VBUS 拉低→AMS1117 掉压→3V3 崩，舵机示例已踩过），续流二极管不能省（1N4148 只够小电机，空心杯以上用 1N4007/SS34）；PWM 走 `esp_hal::ledc` 低速定时器 0 + 通道 0（`Duty10Bit`、`LSGlobalClkSource::APBClk`），`PWM_FREQ_HZ = 10_000` 是请求值——esp-hal 把 C6 的 APB 当 40 MHz（实际 80 MHz），引脚上真实 20 kHz，占空比按比例算所以 2× 不影响调速，**esp-hal 修掉 `ls_freq_hw` 后要写回 20_000**；**驱动管优先低边 MOSFET（AO3400，栅极串 100 Ω）**；手头只有小功率 NPN 时按**达林顿复合管**接（S9013 前级 → S8050 后级，前级 10 kΩ 限流、后级 B 串 10 kΩ 下拉，等效 β≈10000、Ib 需求降到 0.05 mA），代价是 Vce(sat) 升到 0.9–1.2 V、吃掉约 20% 电机电压：S9013 三极管实测三条全踩过——关断只靠 BE 结放电、十几微秒才断，20 kHz 周期 50 µs 会把低占空比脉冲吃掉大半（「推到 100% 才转」）、大电流下 hFE 掉到 50–100 导致 220 Ω 基极电阻给不出饱和电流而严重发烫（壳功耗只有 625 mW）、用 LED 当续流管等于正向并联短路电机；续流二极管必须**反向并联**（阴极色环接电机正极、阳极接电机负极），型号 1N4007 / SS34；调速是积分式 `duty ← clamp(duty − y × dt / 500, 0, 1000)`（`app::MOTOR_DUTY` 单位千分之一），松手回中 `y = 0` 就保持，主循环用 `page_slot == app::MOTOR_SLOT` 挡着只在电机页响应；叶轮相位按 `duty × dt` 累加到 `angle_acc` 再 `/3000 % 16`，小占空比下不会因整除被吃成静止，`duty = 0` 时不画桨叶；`src/joystick.rs` 是模板副本 + 存下归一化后的 Y 值并给出 `axis_y()`，`src/display.rs` 同样是副本，改那边要同步 |
| `ssd1306-oled-spi-kkui-relay/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **1 路 5V 低电平触发继电器模块**：`GND`→GND、`VCC`→**5V（板上 VBUS）**、`IN` 经**一只低边 NPN（S8050，基极串 1 kΩ）/ N-MOSFET 的集电极/漏极**由 GPIO6 驱动（**不能直连**），输出侧 `COM`/`NO`/`NC` 是干接点（吸合才 COM-NO）；模板的波形页换成继电器页——左边线圈（吸合时实心反白，绕组线用 `DrawMode::Clear` 抠）、右边 COM 触点按 `SWING_STEPS = 8` 拍在常闭（y=42）与常开（y=22）之间插值摆动，右上角 `IN=LOW`/`IN=HIGH`、页脚 `COM-NO`/`COM-NC` 加 `ON`/`OFF` | 模块 IN 是光耦 LED 阴极串电阻到 `VCC`，**实测 IN 接 GND 吸合、接 3.3V 仍吸合、接 5V 才释放**——3.3 V 高电平关不断它，所以必须串低边三极管把 IN 在「0 V」与「悬空」之间切，代码因此是**高电平吸合**（上电 `Level::Low` 停在释放态 COM-NC），确定键翻转 `app::RELAY_ON`、长按确定仍返回；主循环每拍落到引脚、只在变化时打日志，**离开页面不断开**（锁存输出）；别改用开漏输出代替三极管（引脚高阻会浮到 `VCC − Vf ≈ 3.8V`，正好压在 ESD 钳位上、模块照样吸着）；`VCC` 不能接 3V3（线圈吸不动），也别指望模块跳线 `JD-VCC`（默认保持插着）；`src/display.rs`、`src/joystick.rs` 是 template 的副本，改那边要同步 |
| `ssd1306-oled-spi-kkui-mqtt/` | 模板的波形页换成 MQTT 页：板子 STA 连 `R3`，用 `minimq 0.13`（no_std、无 alloc、async，MQTT 3.1.1 干净会话、QoS 0、keepalive 30 s）经 `embassy_net` 的 `TcpSocket` + `embedded-tls 0.19`（TLS 1.3、`Aes128GcmSha256`）连上位机 `mqtt-desktop/` 里嵌的 broker 的 8181 TLS 端点，订阅 `c6/inbox`、每 5 秒发 `c6/telemetry`，摇杆短按确定发 `c6/button`、长按返回；屏上四行是链路状态 / broker 地址 / 最近消息 / `TX n RX m` | 屏的接线与 `ssd1306-oled-spi-kkui-template/` 相同，**摇杆只接 SW（GPIO21），两轴不用**——ESP32-C6 上 `WifiController::new()` 一初始化，radio 的 PHY 就把 SAR ADC 接管了，两轴此后恒读轨值 4081（实测：开机采中心值 `x=3825 y=3953` 正常，一秒内就死在 4081，ADC 建在 radio 前后、以及用 `TrngSource::new`+`drop` 写回 SAR 的 PCR 寄存器都救不回来；esp-hal 1.2.3 没移植 IDF 的 `sar_periph_ctrl`/modem clock 抢锁，别再重走）；因此首页只留 MQTT 一个入口（没有上/下可翻），输入在 `src/button.rs`（不碰 ADC，短按=确定、长按=返回）；`src/mqtt.rs` 顶部的 `BROKER_IP` / `BROKER_PORT` 要跟着上位机的网段与 `--tls-port` 改（现在是实测 `192.168.175.161:8181`）；TLS **用 `UnsecureProvider` 只加密不校验证书链**（no_std 无时钟，链验证要 webpki），随机源是包了一层 `CryptoRng` 的 `Rng`——摇杆占着 ADC1，`TrngSource::new(rng, adc1)` 拿不到；主循环用异步 `Timer` 节拍而不是模板的阻塞 `Delay`，否则同一执行器线程上的网络任务会饿死；`src/display.rs` 是模板的副本，改那边要同步 |
| `ssd1306-oled-spi-kkui-rc522/` | 模板的波形页换成 **IC 卡读写页**：屏 + 摇杆接线与 `ssd1306-oled-spi-kkui-template/` 完全相同，外接 RC522（MFRC522）读卡器，与屏共用 SPI2（MISO=GPIO5 / CS=GPIO4 / RST=GPIO0，IRQ 不接）；读卡驱动用 crates.io 的 `mfrc522 0.8`（embedded-hal 1.0 的 `SpiDevice`，靠 MFRC522 内部定时器轮询，无卡时几毫秒返回），`src/card.rs` 只编排一轮会话；**每轮开头必须 `hlta()` + `stop_crypto1()`**，否则上一轮读过的卡停在 ACTIVE、Crypto1 状态残留，下一轮寻卡直接超时（表现是「偶尔读到一次、之后一直 NO CARD」）；SPI 与屏共用一条总线并跑 **1 MHz**（1 MHz 下 VersionReg 连读 100 次全对，更高频率会坏帧）；开机自检连读 VersionReg 100 次、每 5 秒日志打 `scan=`/`hit=` 成功率；每 250 ms 一轮寻卡 + 密钥 A `FF×6` 认证块 1 并读内容，摇杆上下切 READ / WRITE、WRITE 下按确定键把上次读到的 16 字节写回块 1（没读到过写固定文本 `NANO-ESP32-C6-IC`）；离开页面会清掉挂起的写请求 | **块号与密钥写死在 `src/card.rs` 顶部**（块 1 是 MIFARE Classic 1K 扇区 0 的用户块，块 0 是厂商块写了会锁卡、块 3 是密钥区）；`src/display.rs` 是 template 同名文件的分叉版（把 `ExclusiveDevice` 换成共享总线的 `RefCellDevice`），`src/joystick.rs` 是逐字副本，改模板那边要同步；库的 `select` 会走 4/7/10 字节 UID 级联，但屏上只显示前 4 字节，示例只验证过 4 字节 UID 的 MIFARE Classic 1K |
| `ssd1306-oled-spi-kkui-cds/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加 **GL5528 光敏电阻**：`3V3 → LDR → GPIO4（ADC1_CH4）→ 10 kΩ → GND`，模板的波形页换成光敏页——左边光敏电阻本体 + 两条引脚、上方四道入射光线随光照变长，右边百分比与亮度条，主循环每拍采一次写进 `app::LIGHT_PCT`、`on_tick` 发现变了才重画 | `enable_pin_with_cal::<_, AdcCalCurve<_>>` 直接拿毫伏，`percent = mV * 100 / 3100`（`_11dB` 满量程），**百分比是节点电压、不是照度**（GL5528 的 γ≈0.7 曲线非线性，要真 lux 得反算阻值再做对数）；10 kΩ 下拉与 10 lux 亮阻（10–20 kΩ）对齐，换成 4.7 k/33 k 也不用改代码；**下拉电阻不能省**，ADC 脚高阻；`<10 mV` 报「LDR 没接上」、`≥3050 mV` 报「节点被短到 3V3」；`src/joystick.rs` 是模板副本 + `adc()` 借出口；手册在 `doc/gl5528_datasheet_en.pdf` |
| `ssd1306-oled-spi-kkui-microphone/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加一颗 **高灵敏麦克风模块**（四针 `GND VCC DO AO`，LM393 比较器 + 驻极体）：模板的波形页换成声音页，**AO=GPIO4（ADC1_CH4）、DO=GPIO5（内部上拉）**，屏上是一条真实采样的滚动示波波形（128 列环形缓冲，右上 `REC`/`PAUSE`，底下一行 `LV 62%` + DO 指示灯），摇杆按下翻转是否采样、长按确定退回 | 「录音」只到「采样并显示」：模块没有 I2S、本示例也无存储介质，存不下也放不出；`src/mic.rs` 每拍连采 `BURST = 4` 点（等效 800 Hz、160 ms 窗口），直流偏置用 `baseline += (mV - baseline) / 1024` 一阶慢速低通跟踪后减掉，`MV_PER_PX = 60` 打到 ±16 px、超 ±960 mV 削平；音量按 600 mV 峰满幅、1/4 低通；**模块 VCC 必须接 3V3**（AO 偏置 = VCC/2，接 5V 会顶满 ADC 且 DO 超 GPIO 耐压）；DO 是开集输出故开内部上拉，只影响指示灯与日志、不影响波形；只在该页且 `RECORDING` 为真时才采样；`src/display.rs`/`src/joystick.rs` 是 template 的副本（joystick 多一个 `adc()` 借出口），改那边要同步 |
| `ssd1306-oled-spi-kkui-rain/` | 同一套屏 + 摇杆（接线与 `ssd1306-oled-spi-kkui-template/` 完全相同）加**雨滴传感器模块**（LM393 比较器控制板 + 梳齿感应板，四针 `GND VCC DO AO`）：**AO=GPIO4（ADC1_CH4）、DO=GPIO5（内部上拉）**，VCC 接 3V3；模板的波形页换成雨量页——顶行 `RAIN` + 右上 `WET`/`DRY`（DO）、中间落雨动画（水珠数按雨量 1→5、每格耗时 200→50 ms）、下方雨量条与百分比，`on_tick` 在雨量 / DO / 动画格三项任一变化时才重画 | AO 是**干时高、越湿越低**（`DRY_MV = 3000` / `WET_MV = 300` 折成 0–100 %，换模块改这两个常量），百分比过一次 1/4 低通；DO 极性默认高 = 超阈值，反着来改 `rain.rs` 的 `DO_ACTIVE_HIGH`；梳齿别长期泡水（直流偏置会电解腐蚀）；`src/display.rs`、`src/joystick.rs` 是 template 的副本（`joystick.rs` 多一个 `adc()` 借出口），改那边要同步 |
| `ssd1306-oled-spi-kkui-music/` | 同一块 SSD1306 上用 `kk-ui-rs 0.5`（`cjk-fonts`，不开 alloc、不开 RTOS）画音乐播放器：整页是一个 `CustomPageHandler` 自绘页（`src/music.rs`），左转盘（`draw_circle`/`draw_disc`/`draw_line`）+ 右曲名 / `draw_progress_bar` / 当前句反白 + 下一句；无按键，36 s 循环 | 接线同 `ssd1306-oled-spi-kkui/`（SCLK=GPIO6 / MOSI=GPIO7 / CS=GPIO0 / DC=GPIO1 / RES=GPIO2）；`src/display.rs` 是 `ssd1306-oled-spi-kkui/src/display.rs` 的副本，改那边要同步；字模固定 16×16（半角 8 宽），一屏 4 行，所以比 mirui 版少一行歌词、右列一行最多 8 个 ASCII 字符；反白靠 `DrawMode::Clear` 抠字，画完必须切回 `Set` |
| `ssd1306-oled-spi-kkui-fractal/` | 同一块 SSD1306 上用 `kk-ui-rs 0.5` 跑曼德博集合缩放动画：整页一个 `CustomPageHandler`（`src/fractal.rs`），`on_draw` 里 Q16.16 定点逐像素迭代（C6 无 FPU）、迭代次数线性映射成 8×8 Bayer 覆盖率（64 级），集合内部留黑、越贴边界画得越密；镜头以海马谷边界点 `(-0.77568377, 0.13646737)` 为轴缩小视野，中心同时按 `0.45 × 视野 × (1 - 1/zoom)` 朝左上（集合外侧）让开，放大到 16× 再退回，120 s 一轮；左上角 `draw_text` 叠放大倍数 | 接线同 `ssd1306-oled-spi-kkui/`；**中心必须让开**——锁死在边界点时 zoom 4 的内部黑占 82%，画面整片死黑，让开后压回 25–45%；`max_iter = 64 + level·40` 随深度递增；最多只放大 16×（Q16.16 再深会出斜向格纹，要更深得换 i64 Q32.32）；`src/display.rs` 是 `ssd1306-oled-spi-kkui/` 同名文件的副本，改那边要同步 |
| `mp3-desktop/` | `ssd1306-oled-spi-kkui-mp3` 的上位机（**宿主机**、命令行）：经 USB CDC 跑 `ls` / `cd` / `pwd` / `rm` / `mkdir` / `upload` / `download`，支持 REPL 与单条命令两种用法，上传下载带进度条 | 只在宿主机编译；协议常量与固件 `ssd1306-oled-spi-kkui-mp3/src/link.rs` 必须一起改 |
| `mqtt-desktop/` | `ssd1306-oled-spi-kkui-mqtt` 的上位机（**宿主机**、命令行）：一个进程里嵌 `rumqttd 0.20` 当 broker（v4 / MQTT 3.1.1 两个端点：8080 明文 + 8181 TLS 1.3，配置在 `src/broker.toml`，不开 WebSocket / console）＋ `rumqttc 0.25` 订阅 `c6/#` 按行打印（`--plain` 才走明文）；`-p 主题:载荷` 发完退出 | 只在宿主机编译（`cd mqtt-desktop && cargo run`），不要加 `--target`；证书在 `certs/`（`gen-certs.sh` 生成的自签 CA + server，私钥随仓库公开、仅开发用，SAN 写死宿主机 IP，换 IP 要重生成否则 `rumqttc` 报 `InvalidCertificate`），broker 端 `capath` / `certpath` / `keypath` 在启动时被覆盖成 `CARGO_MANIFEST_DIR` 下的绝对路径；客户端 id 带进程号，否则两个同 id 客户端会互相把对方踢下线；`-p` 发完必须继续 poll 半秒，否则请求只排在客户端队列里、根本没写到 broker |
| `zigbee-desktop/` | `ssd1306-oled-spi-kkui-zigbee` 的上位机（**宿主机**、命令行）：`clap` 选串口（省略则找 VID 1A86）与波特率/拓扑，串口槽位 0 代表板子，PC 侧跑 panweave 的虚拟 Router + EndDevice；`zigbee-desktop` 的 `--serial` 收 `/dev/tty*`（如 `/dev/ttyACM1`），自动探测优先 1a86:55d3 并跳过探针那条 303a:1001；每次运行按启动时刻派生新 IEEE（复用同一 IEEE 重跑会因协调器里的旧记录反复 `NoKey`）；`--topology mesh` 起完路由器后先让它自己 `open_network()`（permit-join 按设备，协调器开窗口不等于路由器开，漏了端节点会一直 `NoKey`），再用 `VirtualMedium::block` 挡掉「端节点 ↔ 协调器」直连，逼出两跳，`star` 则让端节点一跳入网 | 只在宿主机编译；虚拟时间跟着 `std::time::Instant` 走，与板子的真时钟同步；串口分帧解析有 3 个单测（`cargo test`）；协议常量与固件 `src/link.rs` 必须同步 |
| `secondary-screen-desktop/` | 副屏上位机（**宿主机**、命令行）：`clap` 参数选输出/串口/WiFi/帧率，Wayland 抓屏整幅缩放到板子上报的分辨率后分块 diff；`--serial` 与 `--host` 可同时给：帧内抢占式（共用一个原子游标，快的链路抢得多）+ 一帧在飞（整帧推完才换帧，否则出条纹），带宽相加 | 只在宿主机编译；依赖走 `workspace = true` |
| `lib/dht11` | DHT11 驱动的 embedded-hal **1.0** 移植版（源自 crates.io `dht11 0.3.1`，plorefice/dht11-rs，MIT OR Apache-2.0）：保留上游的握手 / 40 位 / 校验算法与 `Measurement`（十分之一单位），把 trait 换成 `InputPin + OutputPin + DelayNs`，删掉只对 Cortex-M 有效的 `dwt` 特性，不带 defmt | `set_high()` 沿用上游的开漏语义（释放总线），引脚必须是 `ErrorType<Error = E> + InputPin + OutputPin`；包名与示例目录 `dht11/` 冲突，那个示例的包名已改为 `dht11-raw` |
| `lib/ir-nec` | NEC 红外协议编解码，**纯 `core`、零依赖**：`encode(address, command)` 出 34 对 mark/space 微秒（帧尾补载波段）、`decode` 校验引导 / 数据位容差与反码、`pulses_from_spans` 把「电平 + 宽度」采集规整成脉冲对（极性由最先出现的长引导自定，丢 AGC 短毛刺）；4 个用例 `cd lib/ir-nec && cargo test` 在宿主机跑 | 不认重复帧与扩展 NEC 的 16 位地址；容差与码宽都在文件顶部常量里，改协议先看那儿 |
| `lib/screen-capture`、`lib/screen-capture-wayland-wlr` | 宿主机抓屏库（源自上游 `heng30/wayshot`）：`zwlr_screencopy_v1` 实现 + 类型/trait 定义 | 同为宿主机 crate，别指望能编到 riscv32；抓屏常量与 `secondary-screen-desktop/src/link.rs` 无关 |
| `step-motor-28byj-48/` | 28BYJ-48 五线四相减速步进电机，经 ULN2003APG 达林顿阵列驱动：每 100ms 走一步，半步 8 拍（800ms/圈）与整步 4 拍（400ms/圈）轮流，IN1–IN4 = GPIO20–23 | 手册 `28BYJ-48.pdf`、`ULN2003.pdf`（TI ULN2003A，与 Toshiba APG 同族）放在本目录，接线见 `README.md` |
| `b103267-2-axis-joystick/` | B103267 双轴摇杆模块（PS2 摇杆 / KY-023）：每 100ms 读一次两轴，归一化到 ±1000 后映射 8 个方向打日志，SW 按下/松开各打一行（60ms 消抖）；VRX=GPIO0、VRY=GPIO1、SW=GPIO18（内部上拉） | **VRX/VRY 只能接 GPIO0–GPIO6**（C6 的 ADC1 通道就这 7 个，GPIO10/11/18 没有 ADC）；模块 `+5V` 脚必须接 3V3，接 5V 会超 ADC 输入范围；手册 `KY-023-joystick-module.pdf` 在本目录 |
| `dht11/` | DHT11 温湿度传感器（3 针 GND/VCC/DAT 模块，crate 名 `dht11-raw`，因为 `dht11` 已被 `lib/dht11` 占用）：一根线自写单总线时序，起始信号拉低 20ms 后释放，靠 `Instant` 轮询测高电平宽度（26–28µs=0 / 70µs=1）读 5 字节并校验，每 2.5s 打一行温湿度；DAT=GPIO18（Flex 引脚，输出完 `set_output_enable(false)` 转上拉输入） | 模块自带 10kΩ 上拉，VCC 接 3V3（接 5V 会把 DAT 拉到 5V 超 GPIO 耐压）；**必须 `--release`**，dev profile 的轮询循环太慢会漏脉冲 |
| `dht11-2/` | 与 `dht11/` 同一接线（DAT=GPIO18），但不用自写时序，走本仓 `lib/dht11`：`Dht11::perform_measurement(&mut delay)` 每 2.5s 一次，日志打带一位小数的温湿度 | 仍需 `src/main.rs` 里的 `Dht11Pin` 包装：库要求 `set_high()` 是开漏「释放总线」语义（实现为 `set_output_enable(false)`），照字面推挽输出高会与传感器下拉打架；延时不用包装，`esp_hal::delay::Delay` 已实现 embedded-hal 1.0 的 `DelayNs` |
| `hw-040-rotary-encoder/` | HW-040 旋转编码器（EC11 / KY-040 同族）：1ms 轮询两相电平走 16 项相位跳变表，累加满 2 步算一格（这颗是半周期编码器，照手册的 4 步写会变成拧两格才计一格），日志打 `position` 与方向，SW 按下/松开各打一行（5ms 消抖）：CLK=GPIO0、DT=GPIO1、SW=GPIO18（内部上拉） | 方向反了是对调 CLK/DT 两根线，不是改代码；两次采样跨过整个卡位时表给 0，只丢一步不乱跳 |
| `touch-sensor-ttp223/` | 3 针电容触摸开关模块（GND / VCC / SIG）：SIG=GPIO18（内部下拉），摸到出高电平，10ms 轮询 + 40ms 消抖；松手时手势判定短按（<600ms，切软件 TOG 自锁开关）/ 双击（<300ms 内第二击，只打日志）/ 长按（≥600ms，退回跟随模式）；板载 WS2812B（GPIO8，`esp-hal-smartled` + RMT）作指示灯 | **没有型号识别**：SIG 仅是推挽数字电平，型号只印在丝印/焊盘上，固件测不出来；TOG 在固件里用 `latch` 布尔量做，模块保持默认 momentary 输出（改焊盘需拆焊）；模块只能接 3V3，接 5V 会把 SIG 拉到 5V 超 GPIO 耐压；LED 只在状态翻转时写一帧 |
| `qapass-1602a-lcd/` | 1602A 字符屏，HD44780 4 位并行 | |
| `rainbow/` | 板载 WS2812B（GPIO8）彩虹循环，`esp-hal-smartled` + RMT，无 embassy | `DEFMT_LOG="off"`，不用 `rtt-target`；`#[panic_handler]` 自己实现 |
| `micro-sd-spi/` | microSD 卡走 SPI 挂 FAT32：`embedded-sdmmc 0.10` 负责卡初始化、块读写、目录与文件操作，`src/fat32.rs` 只补「判断是不是 FAT32」和「写 MBR + 空 FAT32 分区」两件事；不是 FAT32 就先格式化再建测试目录与文件，已是 FAT32 就报大小并递归列目录；SCK=GPIO20 / MOSI=GPIO21 / MISO=GPIO22 / CS=GPIO23 | **卡座 VCC 必须接 5V**（带 74HC125 的模块板上有 LDO），接 3V3 会掉压导致卡不启动、MISO 恒低、SPI 报 `CardNotFound`；`src/diagnose.rs` 开机先读四线电平再手撸 CMD0，`response=0x01` 才算接线对；embedded-sdmmc 挂载要求 MBR 分区表，裸卷报 `Partition type not supported`；只认 8.3 短名 |
| `max-98357a-amp/` | MAX98357A I2S 功放轮流播放内嵌 `assets/videos/test.wav`（8 s）与 `test.mp3`（8.7 s）：`esp_hal::i2s::master` + AHB_GDMA，BCLK=GPIO4 / LRC=GPIO5 / DIN=GPIO6；MP3 用 `threepm`（ThreePM，libhelix 派生的**定点**解码器，C6 无 FPU，纯 Rust 浮点解码器跑不动实时） | **第二个需要交叉 C 工具链的示例**：先 `nix-shell max-98357a-amp/shell.nix`；`AR_*` 必须是 binutils 的 `riscv32-none-elf-ar`（`gcc-ar` 会失败），`CPATH` 指向 `src/cshim/include` 挡宿主 glibc 头；音频在 flash 里，DMA 读不了 flash，按 64 KB 一块拷进 `.bss` 的 `DmaTxBuf` 再送；只用 I2S0 + DMA_CH0，不需要 `esp-alloc` / `esp-radio`；接线见 `max-98357a-amp/README.md` |
| `ble-server/` | BLE 示例，`trouble-host` + `esp-radio`；二进制名 `server`（`[[bin]]` 指定） | `.cargo/config.toml` 里多一条 `build-std = ["core"]`；链接参数直接写在 `rustflags`，**不用 `build.rs`** |
| `ble-led/` | BLE 控制板载 WS2812B：SIG `0x1815`/`0x2BE2` 特性写 ASCII `on`/`off`，`trouble-host` + `esp-hal-smartled` | 同上：`build-std` + `rustflags` 给链接参数，无 `build.rs`；接线见 `ble-led/README.md` |
| `esp32c6-top50/` | 抓下来做参考的上游仓库克隆 + 报告（`REPORT.md`、`BARE-CHIP-ONLY.md`） | **只读**，已 gitignore，不要改、不要当本仓代码提交 |
| `kk-ui-rs` | KK_UI 单色菜单 UI 的 Rust 移植库（只依赖 `core`，画布尺寸由应用给定）：页式 1 bit 画布、首页/菜单/信息页/自绘页、编辑器与弹窗；本仓从 crates.io 引 **0.5**（`cjk-fonts` + `anim-icons`），源码不在本仓 | 两个板端示例各自带着 `examples/sim/app/` 的副本：`ssd1306-oled-spi-kkui/` 按 128×64 重排过，`ili9341-lcd-kkui/`（160×120）与上游逐字相同；升级只改根 `Cargo.toml` 的版本号，再把 `examples/sim/app/` 重新拷两份、各自补回排版差异 |
| `openc6-bios-rs/` | OpenC6 BIOS 微内核（从上游 ESP-IDF C 项目移植）：U-Mode PMP 沙箱 + `ecall` 系统调用、日志式环形 flash 文件系统、ZC6 压缩、Micro UNIX Shell、Wi-Fi AP/STA + BIOS Setup Web UI、PXE/OTA | 自带全局汇编 trap 向量表（`.rwtext`，必须 IRAM）；`src/web/index.html` 直接来自上游；`Rompass__openc6-bios` 是指向 `esp32c6-top50/` 的只读符号链接 |

## 依赖约定（workspace）

- **版本只在根 `Cargo.toml` 出现**，成员里一律 `xx.workspace = true`，不写版本号；
  根里版本号只保留两位（`"1.2"` 而非 `"1.2.2"`），唯一例外是 `esp-radio` 这种只有预发布的
  （`"1.0.0-beta.1"` 写全）。
  **例外：`kk-ui-rs` 将要独立发布到 crates.io**，它的依赖版本与 `version`/`edition` 都写死在
  自己的 `Cargo.toml` 里，不用 `workspace = true`；它用到的 `png`/`eframe`/`clap`/`image`
  也不在根 `[workspace.dependencies]` 登记，升级只改 `kk-ui-rs/Cargo.toml` 一处。
- **全部依赖 `default-features = false`**，特性按实际用到的最小集合显式列出。
- 绝大多数依赖各成员需要同一套特性，直接写根里；**只有 `esp-hal` / `esp-rtos` / `esp-radio` /
  `esp-alloc` 允许成员用 `features = [...]` 追加**——它们的并集会把 WiFi+BLE 整套塞进纯显示的
  例程，还必须带 `esp-alloc` 全局分配器。新增成员时先看它到底要不要 `esp-radio`。
- `version` / `edition` 由根的 `[workspace.package]` 提供，成员写 `version.workspace = true`、
  `edition.workspace = true`（`kk-ui-rs` 除外，见上）。
- **宿主机 crate**：`secondary-screen-desktop/`、`mp3-desktop/`、`mqtt-desktop/`、`lib/screen-capture`、`lib/screen-capture-wayland-wlr` 的依赖
  同样登记在根 `[workspace.dependencies]`，成员只写 `xx.workspace = true`（`screen-capture` 的
  `wayland-client` 额外带 `optional = true`）。三者只用根里的
  `version.workspace` / `edition.workspace`，构建/测试不加 `--target`；`lib/` 两个 crate 不继承根的
  license/readme/authors（上游移植）。
  **`clap` 是 `default-features = false` 的唯一例外**：命令行要保留默认的 std/help/usage/color，
  否则 `--help` 与参数报错都会残缺。
- `[profile.*]` 只在根生效，成员里写会被忽略（cargo 会警告）；改编译选项去根 `Cargo.toml`。
- 工具链只在根 `rust-toolchain.toml` 声明（`channel = "stable"`，当前落到 `1.100.0`），
  成员目录不再各自一份。
- 依赖升级：改根 `Cargo.toml` 一处 → 根 `Cargo.lock` 统一刷新 → 六个目录逐个 `cargo build`。
  `esp-hal` 一档升级会连带 `trouble-host`（`server.rs`/`headset.rs` 的 `Stack`/`AttributeServer`
  API 变动很频繁，升级后先 `cargo build` 这两个 crate）。

## 本地环境（踩过的坑）

- **`cargo run` 就是烧录 + 跑**：`.cargo/config.toml` 里 runner 是 `probe-rs run --chip=esp32c6`，
  需要 USB 调试探针插着。探针是独占的——另一个终端里的 `probe-rs` / `cargo run` 还在跑就先停掉，
  否则报占用或抢到一半。
- **日志是 RTT，不是串口**：`defmt` + `rtt-target`，`main` 开头必须 `rtt_target::rtt_init_defmt!();`。
  串口工具看不到任何东西，别去 `minicom` 里找日志。
- **`DEFMT_LOG` 必须显式设置**：`defmt` 1.x 在环境变量缺失时只保留 error 级别，
  `info!` 会被编译成空操作。已在 `.cargo/config.toml` 的 `[env]` 里写死 `DEFMT_LOG = "info"`，
  改日志级别改这里，而不是在代码里加 `if`。
- **release 下要 `debug = 2` 才有日志位置**：否则 defmt 输出 `<invalid location: defmt frame-index: N>`。
  根 `[profile.release]` 已带 `debug = 2`，不要删。
- **链接脚本顺序**：`rustflags` 里 `-Tdefmt.x` 必须在 `-Tlinkall.x` **之前**，`linkall.x` 最后。
- **不要用 `build.rs` 传链接参数**：一律写在各目录 `.cargo/config.toml` 的 `rustflags`（`ble-server`、`ble-led` 已按此改）。
- **`#[panic_handler]` 只能有一份**：`http-ping` 自己实现了（`defmt::error!` + `software_reset`），
  再加 `panic-rtt-target` 会重复定义符号，链接失败。
- 入口两种写法：`http-ping` 用 `#[esp_hal::main]` + 手动 `esp_rtos::start(timg0.timer0, ...)`；
  其它示例用 `#[esp_rtos::main]`。两者不通用，照抄时连同一起来。
- `esp_rtos::start` 的第二个参数现在是 `peripherals.FROM_CPU_INTR0`；`SoftwareInterruptControl`
  和 `SW_INTERRUPT` 在 `esp-hal 1.2` 已删除。
- `defmt` 是公共特性，`esp-hal`/`esp-rtos`/`esp-radio` 在根上统一开着，所有示例都能打出栈内日志。
- BLE 两个 crate 的 `esp-alloc` 必须带 `compat`（给 WiFi/BLE 的 C 代码提供 `malloc`/`free`），
  去掉会出现 `undefined symbol: malloc_internal` 链接错误。

## 硬件工具（`hardware-*` / `gpio_*`）

日常开发仍用 `cargo run`；下面的工具用于**在没有打开代码编辑器流程时**摸板子状态、查手册、单独烧镜像。
它们会真改硬件状态，动作前先想清楚。

| 工具 | 什么时候用 |
|---|---|
| `hardware_devices` | 接板子后第一步：看有没有串口、VID:PID、配置里的设备别名 |
| `hardware_board_info` | 确认探针后面是哪颗芯片、架构、内存图（有探针时实测，否则回退内置表） |
| `hardware_memory_map` | 要 flash/RAM 地址区间时（DMA 缓冲区、`StaticCell` 位置排查） |
| `hardware_memory_read` | 读实时内存/寄存器，hex dump，单次 ≤256 字节；查外设寄存器是否被正确配置 |
| `hardware_flash` | 单独烧 `.elf`/`.hex`/`.uf2`/`.bin`；**ESP 用 ESP-IDF bootloader 布局时要 `format: "idf"`**，裸 `.bin` 必须给 `address`。日常改动别用它，`cargo run` 更省事 |
| `hardware_search` | 查本地数据手册（ESP32-C6 手册与 nanoESP32-C6 板图在 `datasheets/nano-esp32c6/`）：引脚复用、电气参数、外设寄存器、errata |
| `hardware_datasheet_import` | 新器件手册 PDF 归位到 `datasheets/<板/芯片>/`，自动切章节 MD 并重建 `overview.md`；之后用 `hardware_search` 查 |
| `hardware_datasheet_tidy` | 导入后的章节 MD 混着页眉页脚/水印时清一遍 |
| `gpio_read` | 读某个 GPIO 电平（板子号码），排查接线/上下拉/输出是否生效 |
| `device_*`、`arduino_upload`、`gpio_rpi_read` | 与本仓无关（MicroPython / Arduino / 树莓派），别对 ESP32-C6 的 Rust 示例用 |

查器件参数**先 `hardware_search`**，不要去猜、也不要翻 `esp32c6-top50/` 里某个素未谋面的仓库当权威。

## 代码约定

- `#![no_std]` + `#![no_main]`，`edition = "2024"`；有 `alloc` 需求先 `extern crate alloc;` 并
  `esp_alloc::heap_allocator!(size: ...)`。
- **注释用中文，代码里的字符串一律英文**：`defmt` 日志、`panic!`/`expect` 的错误信息都用英文，
  只有注释和 `///` 文档注释用中文——中文字符串在 RTT 里只安字节打印，排查时还得反查源码。
- `struct`/`enum` 及其字段与变体、`const`/`static`、`fn` 都要写 `///`，
  字段注释写“是什么 + 单位/取值”；不复述名字、不给显然的代码加废话注释。
- `const` 抽出来放文件顶部（SSID、端口、超时这类），别散在函数里。
- 定时/超时常量用 `Duration`；`Rate::from_mhz` 之类不带裸数字。
- **改引脚必须同步改该目录 `README.md` 的接线表**：现有 README 都有一张「接线」表格，
  这是本仓唯一的硬件文档真源，代码里不重复列引脚。
- 新增器件：手册 PDF 用 `hardware_datasheet_import` 归位，接线表写进该目录 README，再写代码。

## 构建 / 检查

```bash
cd http-ping          # 必须 cd 进子目录：runner/rustflags 来自各目录的 .cargo/config.toml
cargo check           # 交叉检查，不碰板子
cargo build --release # lto = "fat"，慢
cargo run             # 构建 + 烧录 + RTT 日志（需探针）
cargo clippy
cargo fmt             # 仓内无 rustfmt.toml、无 git hook，格式靠自觉
```

- **`cargo check --workspace` / `cargo build --workspace` 会失败**：仓根没有 `[build] target`，
  默认按宿主编译；即使加了 `--target`，workspace 级构建会把所有成员的特性取并集，显示例程被
  强行拉进 WiFi+BLE 并集，报 `no global memory allocator found`。**一个一个 crate 编**。
- 产物统一在仓根 `target/`（`/target` 已在 `.gitignore`），各成员不再有自己的 `target/`。

宿主机两个 crate 反过来：`cd secondary-screen-desktop && cargo run` / `cargo test`，**不要**给它们加 `--target`；
上位机的 `cargo test` 有 4 个单测（分块 diff + 协议打包）。

`make` 等任务本仓没有；CI 也没有，全靠本地。

## 提交

- 中文提交信息，逐行前缀：新增 `[+]`、删除 `[-]`、修改 `[*]`，行间不留空行，顺序 新增 > 删除 > 修改。
- 用显式路径 `git add <文件>`，**不要** `git add -A` / `git add .`（`target/`、`esp32c6-top50/` 会被误收）。
- 纯格式化（`cargo fmt`）与逻辑改动分开提交。
- 没被要求就别自动提交。
