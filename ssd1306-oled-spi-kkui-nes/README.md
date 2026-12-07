# ssd1306-oled-spi-kkui-nes

SSD1306 128×64 OLED + B103267 摇杆 + `kk-ui-rs 0.6` 上跑 **NES 模拟器**：
模板的波形页换成 NES 页，内嵌一个开源 homebrew ROM（`roms/brix.nes`，打砖块，Aleff Correa，MIT 许可），
摇杆当手柄。首页三入口（**NES** / 设置 / 关于）的第一项就是 NES，开机光标默认停在它上面。内核用 crates.io 的 `x-nes 0.1.2`（no_std 的 6502 + PPU），本示例只负责把手柄喂进去、
把 256×240 的画面压成 128×64 的 1 bit 画布。

内嵌的 **Brick Breaker** 是打砖块：摇杆左右移动挡板、按住 A 瞄准发球，推一下就能看出摇杆通不通。
它需要按几次 START 才从说明画面进游戏（之后 START 是暂停），所以开场只自动补一次 START。

**先说清楚**：256×240 塞进 128×64 黑白屏，每个输出像素对应 2×3.75 个源像素，
而且为了帧率只采样块中心那一个点（见「性能改造」）。大块图形（方块、地形、子弹）看得清，
小字和细节会糊。这是个技术演示，不是掌机。

- 栈：`esp-hal 1.2` + `esp-rtos` + `embassy`（`#[esp_rtos::main]`）
- 显示：`ssd1306 0.10`（`BasicMode` + horizontal 寻址，整帧 1024 字节一次 `draw`），SPI 8 MHz
- UI：`kk-ui-rs 0.6`；NES 页是一个 `CustomPageHandler`，`on_draw` 一次 `draw_xbm` 贴满整屏
- 模拟器：`x-nes`（随仓带补丁副本 `lib/x-nes`，见下文「依赖补丁」）
- 日志：`defmt` over RTT（不是串口）

## 接线

与 `ssd1306-oled-spi-kkui-template/` 完全相同。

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

4 针 I2C 模块（只有 GND/VCC/SCL/SDA）不能用：本示例走 SPI，模块必须能把 DC 引出来。

### 摇杆（B103267 / KY-023）

| 模块 | 功能 | 接到 |
|---|---|---|
| GND | 地 | GND |
| +5V | 供电（丝印写 5V，实际给 3.3 V） | 3V3 |
| VRX | X 轴模拟电压 | GPIO2（ADC1_CH2） |
| VRY | Y 轴模拟电压 | GPIO3（ADC1_CH3） |
| SW | 按键，按下对地闭合 | GPIO21（内部上拉） |

- 供电接 5 V 会让电位器满偏输出超出 ADC 量程，模块丝印的 `+5V` 必须接 3V3。
- 两轴只能接 GPIO0–GPIO6：C6 的 ADC1 只有这 7 个通道。

## 手柄映射

NES 要 8 个键，摇杆只有两轴 + 一颗按键，所以这么凑：

| NES | 摇杆 |
|---|---|
| 十字键 | 两轴各自判方向，**可以按出斜向**（死区 ±100） |
| A | 点一下 SW |
| START | **按住 SW 0.35 秒**（保持 3 帧再发，避免被游戏漏采） |
| 退出游戏 | **按住 SW 2.5 秒** |
| B / SELECT | 无（没有第二个物理键） |

单键三档：点按 = A，按住 0.35 秒 = START，按住 2.5 秒 = 退出。kk-ui 自己的「长按确定当返回」
在 NES 页里被忽略，退出只认 2.5 秒那一档——否则 0.35 秒发 START 时会直接退出游戏。

另外进页面后的 **1.5 秒内会自动补一次 START**（很多游戏停在标题/说明画面等 START）；
只补一次是因为 START 在游戏里就是暂停，多补会把刚开起来的游戏按停。brix 需要按几次 START
才进游戏，之后靠按住 0.35 秒手动再发。
离开 NES 页时模拟器不推进，回来接着跑。

## 画面处理（`src/nes.rs`）

1. **采样而不是平均**：输出像素 `(x, y)` 只取源图 `(2x + 1, y0 + 行数/2)` 这一个点
   （240/64 = 3.75 = 15/4，整数算，C6 没有 FPU）。块平均要采 8 个点，等于整个 256×240
   全渲染，帧率直接掉一半以上；实测采样后画面反而更锐利（块是实心的，不会被平均成灰）。
2. 调色板索引查 64 项 BT.601 亮度表，然后取本帧的**最暗 / 中位 / 最亮**三个亮度当标尺
   （帧间做 1/4 平滑，静止画面不抖）。
3. **两端反白**：中位向两侧各扩一半当作「背景带」，带内压成纯黑、带外（更暗或更亮）全白，
   **不做抖动**。原因是抖动在这里帮倒忙——游戏背景占大半屏，一抖就是满屏棋盘格，
   把只占几个像素的人物彻底淹掉。实测 Falling 的 5%～95% 分位只有 78 级宽，
   人物（亮度 0）和背景（84）一起被压进暗部，屏幕上看就是一团黑。

   代价是彻底放弃灰阶：画面只剩「背景黑 + 物体白」。对 NES 这种本来就 2～3 个色块的画面
   这反而更清楚，但换成层次丰富的画面就会丢细节。

采样点同时喂给 PPU：`Ppu::set_sample(Some((x0, 步长, 行位图)))` 让 PPU **只渲染这 64 行 × 128 列**，
每帧 8192 个像素而不是 61440 个。代价是行内不再有 mid-frame 效果，sprite-0 hit 也只在采样点上判定。

## 内存

无 PSRAM，全部落 `.bss`（`llvm-size` 实测 `.bss` 约 191 KB）：

| 用途 | 大小 |
|---|---|
| `x-nes` 的 `Bus`（含 PPU 自带的 `[u8; 61440]` 索引帧） | ~70 KB |
| 引擎自己的亮度中间值 + 输出画布 | ~9 KB |
| `esp-alloc` 堆（`Rom`/`Mapper` 用 `Vec`/`Box` 装 PRG 与 CHR） | 96 KB |
| kk-ui 的画布与状态 | ~1 KB |

ROM 本身用 `include_bytes!` 进 flash，只占 flash 不占 RAM。

## 依赖补丁

`x-nes 0.1.2` 的 no_std 路径是坏的：`crate-type` 里没有 `extern crate alloc`，
关掉 `std` 特性后 `mapper/` 与 `rom.rs` 里的 `Box`/`Vec`/`vec!` 全都未定义；
它还在 `lib.rs` 末尾挂了一个 `#[panic_handler]`，与 `panic-rtt-target` 撞 lang item。
所以本仓在 `lib/x-nes/` 带了一份副本，只改这两处（补 `extern crate alloc;` 与各文件的 `use alloc::…`、
删掉自带的 panic handler），其余源码与上游 0.1.2 一字不差。上游修好后改回 crates.io 版本即可。

## 运行

```bash
cargo run --release
```

**必须 `--release`**：`Bus` 和中间缓冲都是静态初始化的，debug 构建会先在栈上把整个结构体造一遍，
8 KB 的主栈装不下。RTT 里启动日志是这样：

```text
[INFO ] ssd1306 ready 128x64
[INFO ] joystick center x=… y=…
[INFO ] nes rom 24592 bytes mapper=0 prg=16384 chr=8192
[INFO ] kk_ui init: ok canvas=128x64
[INFO ] first frame flushed
[INFO ] t=5000ms page=4 sel=1 frames=… flush=…us nes=… emu=…us
```

`page=` 是 `APP.routes` 里的下标 + 1（1 首页、2 设置、3 关于、4 NES）；
`nes=` 是这 5 秒跑完的帧数、`emu=` 是单帧平均耗时（模拟 + 压画面的总时间）。

**实测约 17～18 fps**（`nes=85 emu=52289us`、`nes=93 emu=51675us` 两条 5 秒样本，
`flush=1159us`）。从最初的 4 fps（`emu=245035us`）提上来的过程见下一节。

## 性能改造（4 fps → 18 fps）

全部改动都在 `lib/x-nes`，**默认行为不变**，由调用方通过开关打开；
每个改动都用「同一份 ROM 跑 900 帧、逐帧哈希对比」验证，`flags` 打开的路径也逐项验过。

| 改动 | 实测（宿主机 ms/帧） | 说明 |
|---|---|---|
| 基线 | 2.061 | 逐像素 PPU + 每 dot 推进 |
| 整行渲染 | 1.844 | 每 8 像素块查一次 nametable/pattern，精灵图案按行预取 |
| dot 快进 | 1.038 | 一条扫描线只有 cycle 1/256/257/340 有副作用，其余直接加计数 |
| 采样渲染 | 0.706 | 只渲染 64 行 × 128 列（`set_sample`） |
| 关音频 | 0.607 | `Apu::set_audio_enabled(false)`：APU 每周期都在跑 f64/f32 混音，**C6 没有 FPU** |
| 无 DMC + 懒 PPU 同步 | 0.44 | `Bus::dmc_enabled` / `Bus::lazy_ppu_sync` |
| 精灵列位图、`next_of` 退化、时间戳 u64→u32 | 0.44 | 去掉每像素的精灵循环、每指令的数组遍历 |

**`Mapper` 千万别去掉 `Box`**：把 `Nrom` 内联进枚举后整个 `Mapper` 变成 40 KB，每次访存都在抖 cache，
宿主机从 0.44 掉到 0.24 ms/帧是**退回 `Box` 之后**的数字。这一条踩了才知道。

C6 上的对应实测：`emu` 245 ms → 73 ms（采样）→ 54 ms（关音频+无 DMC+懒同步）→ 51 ms（去掉
NES 页的 5 ms 节拍延迟）。**24 fps 没做到**，差 30%：单帧还要 51 ms 而 24 fps 是 41.7 ms。
剩下的开销在 6502 解释器本身（每条指令约 160 条宿主机指令、3 次总线访问各带一轮地址分派），
再往下要重写指令分派与总线层，不是这一轮的量。

踩过的坑：

- `tick_batch` 的事件点必须按 **`tick` 进入时的 `cycle`** 算（`cy == 0/1/256/257/339`）。
  第一版按推进后的值算，把 `cy == 1`（vblank 置位 + 整行渲染）快进掉了，游戏卡在等 vblank 的死循环。
- `iram` 特性（把热函数塞进 `.rwtext`）**实测更慢**（74.5 ms vs 73.0 ms），别开。
- 关 `Bus::open_bus_enabled` 能再省 15%，但 900 帧哈希会变——这个 ROM 确实依赖开放总线值，
  所以默认保持开启。


## 已知限制

- **约 17～18 fps**：能用，但离 24 fps 还差 30%（见上一节）。
- **B 键没有**：只有一颗物理键，需要 B 的游戏玩不全。
- **MMC3 不支持**（`x-nes` 的 mapper 表里是空实现），换 ROM 要挑 NROM/UxROM/CNROM/MMC1/AxROM/GxROM。
- 1 bit 下采样后小字与细精灵不可辨；`roms/README.md` 里写了换 ROM 的注意事项。
- `src/display.rs` 是 `ssd1306-oled-spi-kkui/src/display.rs` 的副本，改那边要同步；
  `src/joystick.rs` 是模板的副本 + 一个 `Reading`（两轴各自归一化，给 NES 判斜向用）。
