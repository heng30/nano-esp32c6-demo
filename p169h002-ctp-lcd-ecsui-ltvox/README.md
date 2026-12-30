# p169h002-ctp-lcd-ecsui-ltvox

把上游 **ltvox-esp32c3**（ESP32-C3 离线中文/英文 TTS，16 kHz 单声道定点模型）
用**纯 Rust** 移植到 ESP32-C6 + P169H002-CTP 240×280 触摸屏，并用 MAX98357A I2S 功放播放：

- 界面是 `ecsui`：**播放列表页 → 播放页**。列表页四张卡片（Dialogue / Chongqing Weather /
  Flight Lesson / Reading & Numbers），点一张进入播放页：先在板端一次推理出整段语音（屏幕显示
  `INFERRING` 与循环亮点动画，同时把 PCM 以 IMA ADPCM 压进 flash 原始区），推理完成后自动切到
  `NOW PLAYING` 用波形动画播放；播完显示 `FINISHED · tap BACK for playlist`，点 `BACK` 回列表页，
  播放中 `BACK` 可立即停止。
- 文本在固件内按标点切成 ≤32 字的段落，再逐段 `ltvox::text::text_plan` 生成 P8 计划并合成；
  一段超过引擎单计划上限时再二分。整段合成完后才从 flash 读回播放，播放阶段 CPU 只做 ADPCM
  解码与 I2S 环形 DMA 补给，不再受推理速度影响。
- 引擎在仓内独立的 `lib/ltvox`：模型权重、词库、声学模型与声码器推理全部是 Rust，**没有 C/asm**。
  本目录只做板级外设、UI、flash 缓存与 I2S 输出。
- 模型、词库、声线（`01.spk`）原样内嵌在 `lib/ltvox/assets/models/`（来源与许可见
  `lib/ltvox/LICENSE`、`lib/ltvox/NOTICE`）。

## 接线

### P169H002-CTP 屏 + 触摸（与 `p169h002-ctp-lcd-ecsui-template/` 相同）

| 转接板 | 功能 | ESP32-C6 |
| --- | --- | --- |
| GND | 地 | GND |
| VCC | 逻辑/触摸电源 3V3 | 3V3 |
| PWR | 背光使能，**高电平点亮** | GPIO19 |
| SCK | LCD SPI 时钟 | GPIO6 |
| SDA | LCD SPI 数据（MOSI） | GPIO7 |
| CS | LCD 片选 | GPIO10 |
| DC | LCD 命令/数据选择 | GPIO11 |
| RST | LCD 复位 | GPIO18 |
| TSCL | 触摸 I2C 时钟 | GPIO20 |
| TSDA | 触摸 I2C 数据 | GPIO21 |
| TRST | 触摸复位 | GPIO22 |
| TINT / TMISO / BUSY | 触摸中断 / SPI 触摸 MISO / 忙 | 不接 |

全部信号 3.3 V，勿接 5 V。屏与触摸详细说明见
[`p169h002-ctp-lcd-ecsui-template/README.md`](../p169h002-ctp-lcd-ecsui-template/README.md)。

### MAX98357A I2S 功放

| MAX98357A | ESP32-C6 / 电源 | 说明 |
| --- | --- | --- |
| VIN | 3V3 | 模块自带稳压，2.5–5.5 V 均可 |
| GND | GND | 必须共地 |
| BCLK | GPIO4 | I2S 位时钟 |
| LRC | GPIO5 | I2S 声道时钟 |
| DIN | GPIO3 | I2S 数据（空闲 GPIO；屏/触摸占用了其余脚） |
| SD | 悬空 | 悬空 = 使能，按 (L+R)/2 混音 |
| GAIN | 悬空 | 悬空 = 9 dB；接 GND = 15 dB，接 VIN = 3 dB |

喇叭接模块 `+` / `-`（BTL 输出，不能把任一端接地）。播放阶段把 16 kHz 单声道 PCM 复制到左右声道
（`Channels::STEREO`）写进 16 KB 环形 DMA（16×1 KB? 实际 8 个 2 KB 描述符首尾相接），只 `tx.write`
一次启动，避免换块重置 I2S 带来的咔声。

## 构建与运行

```bash
cd p169h002-ctp-lcd-ecsui-ltvox
cargo run --release      # 构建 + 烧录 + RTT 日志
```

`--release` 必须：`ltvox` 包在根 `Cargo.toml` 里单独提高到 `opt-level = 3`，debug 构建合成分辨率
与速度都不可用；且 `HEAP_SIZE = 384 KB`（引擎约 130 KB、计划缓冲 8 KB、ecsui 帧缓冲/控件树
约 208 KB，实测空闲约 19–24 KB）。RTT 日志走 `defmt`，不是串口。

启动日志类似：

```text
[INFO ] st7789 ready 240x280
[INFO ] touch: cst816t
[INFO ] ltvox tts ready, heap_free=60996
[INFO ] preset 0 start heap_free=24048
[INFO ] preset 0 done ok=true samples=175400 elapsed_ms=23515 heap_free=24048
```

**性能提示**：当前纯 Rust 标量版给声码器的仿射层加了 8 帧批处理（复用权重），实测对话
（10.96 s 音频）板端推理约 20 s（含 flash 写入与推理动画约 26 s），所以采用「先完整推理、再播放」
流程；播放本身连续无卡顿。要缩短等待需移植上游 C3 的 P16 双行打包内积与 wide 批量推理。

## 实现要点

- **引擎接口**：`ltvox::Engine::init_in_place` 在堆上原地初始化约 130 KB 的引擎（避免在主任务栈
  上构造大对象）；`Engine::say_plan` 以 200 点为一块把 PCM 回调给 `Speaker::push`。
- **文本前端**：`lib/ltvox/src/text.rs` + `lex.rs` 是上游 `text8.cpp` / `han.inc` / `eng.inc` /
  `normalize.inc` / `assistant.inc` 的 Rust 重写，输出与 C 版逐字节一致的 P8 计划。
- **核心推理**：`fixed.rs`（Q19 定点、正弦/exp 查表、FFT）与 `synth.rs`（声学编码器/解码器、
  时长与韵律调度、声码器）逐样本对齐 C 版（见 `lib/ltvox/tests/engine.rs` 金样）。
- **界面**：`src/app.rs` 用一个 `Signal<UiState>` 在两个视图层间切换（`prop::Visible` 绑定），
  点击卡片只置 `REQUEST` 与页面状态；主循环先把播放页刷出来，再同步调用引擎与 `speaker.finish()`
  等播完，最后把 `done` 置上。
- **触摸**：`src/touch.rs` 为 template 的副本（`cst816t` 轮询、关自动休眠/自动复位）。
  屏驱动 `src/display.rs`、Surface `src/surface.rs` 也均来自 template，改 template 要同步。
- **flash 缓存**：`src/store.rs` 把推理产出的 PCM 按 IMA ADPCM（4 bit/样本）写到 flash 偏移
  `0xC00000` 的原始区（16 MB flash 末尾 4 MB 避开 app 镜像），按 4 KB 扇区边攒边擦写；播放时用
  `FlashStorage::read_nor` 流式读回解码，只需记采样点数，不再占大块 RAM。
- **环形 DMA**：`src/audio.rs` 用一个 16 KB 自描述符环（8 个 2 KB 描述符首尾相接）承载播放，主循环
  按播放进度半环预写、播完总采样后把已播槽填零再停；播放期间每 8 ms 处理触摸/动画，`BACK` 可取消。
- **动画**：不走 ecsui 控件，由 `src/anim.rs` 直接写屏（省实体与堆）：推理画 6 列×3 行 7 px 圆点，激活波按列逐层传递并带拖尾（60 ms 一步）；播放画宽 4、间隔 4 的细均衡器柱横向铺满并向上跳动（80 ms 一步）；切换阶段前擦掉动画区，推理阶段由 `Writer::push` 的 emit 回调节流重绘。
