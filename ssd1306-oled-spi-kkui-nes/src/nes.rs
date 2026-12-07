//! NES 模拟器：`x-nes` 跑 CPU/PPU，每帧把 256×240 的画面压成 128×64 的 1 bit 画布。
//!
//! 屏幕只有 128×64 个黑白点，所以每个输出像素只取源图对应块里的一点（块中心），
//! 这样 PPU 每帧只需要渲染 64 行 × 128 列 = 8192 个像素（整帧是 61440），
//! 渲染开销降到 1/7.5。
//!
//! 灰度到 1 bit 用的是「两端反白」：取本帧的**最暗、中位、最亮**三个亮度当标尺，
//! 中位上下各取一半宽度当一条「背景带」，带内压成纯黑、带外（更暗或更亮）全白。
//! 原因是抖动在这里帮倒忙：游戏背景通常占大半屏，一抖动就变成密集的棋盘格，
//! 把只占几个像素的人物彻底淹掉（实测 Falling 的 5%～95% 分位只有 78 级宽，
//! 人物和背景一起被压进暗部）。放弃灰阶换清晰度，是这块屏上更划算的取舍。
//!
//! 只有一根摇杆可用：两轴 → 十字键（可同时按出斜向），按压 → A，
//! 按压时上推 → START、下推 → SELECT；B 恒为 0（没有第二个物理键）。

use defmt::info;
use kk_ui::Shared;
use nes::{bus::Bus, cpu::CpuRp2a03, rom::Rom, tick};
use static_cell::StaticCell;

use crate::joystick::Reading;

/// 内嵌的测试 ROM：Brick Breaker（brix，Aleff Correa，MIT 许可，mapper 0，16 KB PRG）。
///
/// 打砖块：摇杆左右移动挡板、按住 A 瞄准发球，方向键改一下挡板位置就能看出来，
/// 比之前那个「开场是说明画面、方向键无关」的 ROM 更适合当验证用例。
const ROM: &[u8] = include_bytes!("../roms/brix.nes");

/// 源帧宽度（像素）。
const FRAME_WIDTH: usize = 256;
/// 输出画布宽度（像素）。
pub const WIDTH: usize = 128;
/// 输出画布高度（像素）。
pub const HEIGHT: usize = 64;
/// 每条扫描行的字节数：每字节 8 个横向像素，与 `kk_ui::draw_xbm` 的行优先布局一致。
const STRIDE: usize = WIDTH / 8;
/// 整幅画布的字节数。
pub const BITS_LEN: usize = STRIDE * HEIGHT;

/// NES 调色板 64 色的亮度（BT.601），索引是 PPU 输出的调色板下标。
const LUMA: [u8; 64] = [
    84, 31, 28, 30, 32, 33, 27, 32, 34, 36, 38, 35, 36, 0, 0, 0, //
    151, 69, 71, 71, 72, 71, 69, 71, 78, 79, 75, 74, 74, 0, 0, 0, //
    237, 140, 136, 137, 144, 143, 144, 147, 148, 150, 148, 149, 146, 60, 0, 0, //
    237, 197, 193, 195, 200, 197, 196, 200, 198, 198, 199, 199, 199, 161, 0, 0, //
];

/// 输出像素 `(x, y)` 对应的源像素坐标：列取块中心（每 2 列取 1 列），
/// 行取 240/64 = 3.75 行一块的中间那一行。
const fn sample_at(x: usize, y: usize) -> (usize, usize) {
    let row0 = y * 15 / 4;
    let next = (y + 1) * 15 / 4;
    let rows = if next > row0 + 1 { next - row0 } else { 1 };
    (x * 2 + 1, row0 + rows / 2)
}

/// 交给 PPU 的采样参数：列从 1 开始每 2 列取一个，行位图里是 64 个采样行。
fn sample_pattern() -> (u16, u16, [u64; 4]) {
    let mut rows = [0u64; 4];
    for y in 0..HEIGHT {
        let (_, sy) = sample_at(0, y);
        rows[sy >> 6] |= 1u64 << (sy & 63);
    }
    (1, 2, rows)
}

/// 模拟器本体。
pub struct Nes {
    /// 6502 核。
    cpu: CpuRp2a03,
    /// 总线：RAM、PPU（含 256×240 的索引帧）、APU、手柄、mapper。
    bus: &'static mut Bus,
    /// 下采样用的 128×64 亮度中间值。
    luma: [u8; WIDTH * HEIGHT],
    /// 输出画布。
    bits: [u8; BITS_LEN],
    /// 本帧最暗亮度（平滑后）。
    lo: u8,
    /// 本帧亮度中位数（平滑后），用来定位「背景带」。
    med: u8,
    /// 本帧最亮亮度（平滑后）。
    hi: u8,
    /// 三个标尺是否已经初始化过。
    window_ready: bool,
}

/// 总线占位：PPU 自带 256×240 的索引帧，整个结构约 70 KB，必须落 `.bss`。
static BUS: StaticCell<Bus> = StaticCell::new();
/// 引擎占位：中间缓冲再加 9 KB，同样不能放 `main` 的栈。
static ENGINE: StaticCell<Nes> = StaticCell::new();

/// 上电初始化：装 ROM、建 mapper 并复位；之后卡在标题画面等 START。
pub fn start() -> &'static mut Nes {
    let rom = Rom::new(ROM).expect("bad ines rom");
    info!(
        "nes rom {} bytes mapper={} prg={} chr={}",
        ROM.len(),
        rom.mapper_id,
        rom.prg.len(),
        rom.chr.len()
    );
    let bus = BUS.init(Bus::new(rom.create_mapper()));
    bus.ppu.set_sample(Some(sample_pattern()));
    // 这块屏没有声音输出：关掉 APU 的采样生成，只留帧序列器（IRQ 依赖它）。
    // APU 每个 CPU 周期都要做 f64/f32 混音，C6 没有 FPU，这笔开销在软件模拟下很贵。
    bus.apu.set_audio_enabled(false);
    // 不用 DMC 采样，省掉每指令一次的 DMC 记账。
    bus.dmc_enabled = false;
    // 普通 RAM/PRG 访问不再每周期同步 PPU，只在碰 PPU 寄存器或指令末尾补齐。
    bus.lazy_ppu_sync = true;
    let mut cpu = CpuRp2a03::new(0);
    nes::reset(&mut cpu, bus);
    ENGINE.init(Nes {
        cpu,
        bus,
        luma: [0; WIDTH * HEIGHT],
        bits: [0; BITS_LEN],
        lo: 0,
        med: 128,
        hi: 255,
        window_ready: false,
    })
}

impl Nes {
    /// 跑完一整帧并返回压好的 1 bit 画布。
    ///
    /// `start_pulse` 为真时本帧按一次 START（由主循环按住确定的时长算出来）。
    pub fn run_frame(&mut self, reading: Reading, start_pulse: bool) -> &[u8; BITS_LEN] {
        self.set_pad(reading, start_pulse);
        loop {
            tick(&mut self.cpu, self.bus);
            if self.bus.ppu.frame_complete {
                self.bus.ppu.frame_complete = false;
                break;
            }
        }
        self.compose();
        &self.bits
    }

    /// 把一拍的摇杆读数写进 1 号手柄。
    fn set_pad(&mut self, reading: Reading, start_pulse: bool) {
        let pad = &mut self.bus.pad1;
        pad.left = reading.x < 0;
        pad.right = reading.x > 0;
        pad.up = reading.y < 0;
        pad.down = reading.y > 0;
        pad.a = reading.pressed;
        // 只有一颗物理键：短按 = A，按住 0.5 s = START（主循环给脉冲），
        // 所以 SELECT / B 拿不到。
        pad.start = start_pulse;
        pad.select = false;
        pad.b = false;
    }

    /// 采集采样点亮度 + 抖动，写进 [`Nes::bits`]。
    fn compose(&mut self) {
        let frame = &self.bus.ppu.frame;
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let (sx, sy) = sample_at(x, y);
                self.luma[y * WIDTH + x] = LUMA[(frame[sy * FRAME_WIDTH + sx] & 0x3F) as usize];
            }
        }

        // 本帧的三个亮度标尺：最暗、中位、最亮。
        let total = (WIDTH * HEIGHT) as u32;
        let mut hist = [0u16; 256];
        for value in self.luma.iter() {
            hist[*value as usize] += 1;
        }
        let lo = hist.iter().position(|count| *count > 0).unwrap_or(0) as u8;
        let hi = hist.iter().rposition(|count| *count > 0).unwrap_or(255) as u8;
        let mut seen = 0u32;
        let mut med = lo;
        for (value, count) in hist.iter().enumerate() {
            seen += *count as u32;
            if seen * 2 >= total {
                med = value as u8;
                break;
            }
        }

        // 帧间平滑：画面静止时标尺不抖，切换场景时慢慢跟随。
        let blend = |old: u8, new: u8| ((old as u16 * 3 + new as u16) / 4) as u8;
        if self.window_ready {
            self.lo = blend(self.lo, lo);
            self.med = blend(self.med, med);
            self.hi = blend(self.hi, hi);
        } else {
            self.lo = lo;
            self.med = med;
            self.hi = hi;
            self.window_ready = true;
        }
        let (lo, med, hi) = (self.lo as u16, self.med as u16, self.hi as u16);
        // 背景带：中位向两侧各扩一半，带内纯黑、带外全白。
        let low_gate = lo + (med.saturating_sub(lo)) / 2;
        let high_gate = med + (hi.saturating_sub(med)) / 2;

        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let raw = self.luma[y * WIDTH + x] as u16;
                let index = y * STRIDE + (x >> 3);
                let mask = 1u8 << (x & 7);
                if raw <= low_gate || raw >= high_gate {
                    self.bits[index] |= mask;
                } else {
                    self.bits[index] &= !mask;
                }
            }
        }
    }
}

/// 主循环写好、自绘页读出的当前帧：`seq` 每推进一帧加一，页面靠它判断要不要重画。
#[derive(Clone, Copy)]
pub struct Snapshot {
    /// 帧号。
    pub seq: u32,
    /// 128×64 的 1 bit 画布，行优先、每字节 8 个横向像素。
    pub bits: [u8; BITS_LEN],
}

/// 当前帧的共享单元。
pub static FRAME: Shared<Snapshot> = Shared::new(Snapshot {
    seq: 0,
    bits: [0; BITS_LEN],
});
