# ltvox（纯 Rust）

`ltvox-esp32c3` 的纯 Rust 重写（`#![no_std]`、无 C/asm），提供三部分：

- `text::text_plan`：照上游 `text8.cpp` 的中英文本前端，输出逐字节兼容的 `CH8P0001` P8 计划；
- `model` / `synth`：解析 `D64R1033` 声学模型、`LV16S601`/`02`/`03` 声线、`N16V32V1` 声码器，
  做定点 Q19 编码/解码/调度与声码器渲染，输出 16 kHz 单声道 PCM（200 点/帧）；
- `assets`：编译期内嵌上游模型与词库。

## 用法

```rust
let mut engine = ltvox::Engine::new(
    assets::ACOUSTIC, assets::VOCODER, assets::SPEAKER01, assets::SPEAKER_SIGS[0], assets::LEXICON,
).unwrap();
let mut plan = [0u8; 54768];
let (n, _) = ltvox::text::text_plan(&mut scratch, assets::LEXICON, "你好。", 3, &mut plan).unwrap();
engine.say_plan(&plan[..n], &mut |pcm| { /* 200 i16 samples */ }).unwrap_or_default();
```

嵌入式可改用 `Engine::init_in_place` + `alloc::boxed::Box::new_uninit()` 把 130 KB 的引擎状态放堆里。
`MAX_PHONES = 128`：单计划声子数超限时 `say_plan` 返回失败，调用方应把文本切短（或给 `text_plan`
更小缓冲收到 `-6` 再切半）。

## 验证

```bash
cd lib/ltvox
cargo test --release --target x86_64-unknown-linux-gnu --test engine
```

`tests/engine.rs` 用三段金样（中文、英文、数字/日期）核对 `text_plan` 长度/声子数、
`say_plan` 采样点数与 PCM CRC32。金样由上游 C 引擎（`ltvox-esp32c3` 的 CMake 配置）交叉跑出。
`examples/plan_text.rs` 与 `examples/run_plan.rs` 可在宿主机单独 dump 计划或 PCM；`examples/render_presets.rs` 会读取 `p169h002-ctp-lcd-ecsui-ltvox/assets/presets.txt` 并把四段语音合成/编码成该示例的 `preset0..3.adpcm` 资源。

## 已知限制

- 没有实现上游的 `CH8_C3_PACK`/P16 打包乘加与 `CH8_C3_WIDE`（4/32 行批量推理），也没有做
  `ch8_say_utf8` 的 `Chunk`/流式追加协议；`say_plan` 按整段计划解码（内部分块 64 帧，带平滑 overlap），
  实测在 ESP32-C6 上约 2.1× 实时。
- 混入英文的文本计划不再做上游的 `left/right` 静音裁剪（`ch8_text_plan` 的 P8 仍带该字段，
  但 `Engine::say_plan` 保留首尾静音）；纯中文/纯英文样本的 PCM 已与上游逐样本对齐。
- `models/` 与 `licenses/` 来自上游仓库（Apache-2.0；词库另见 `NOTICE` 与 `licenses/`）。
