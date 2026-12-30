//! 播放页动画：推理时画 3 行 × 6 列神经网络节点，播放时画向上跳动的均衡器柱。
//! 直接写屏（不走 ecsui 实体），省掉大量控件与堆分配。

use crate::display::Display;

const fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3)
}

const CARD: u16 = rgb565(27, 32, 43);
const EDGE: u16 = rgb565(54, 62, 78);
const ACCENT: u16 = rgb565(88, 196, 160);
const SWEEP: u16 = rgb565(0, 236, 255);
const GLOW: u16 = rgb565(42, 112, 92);
const DIM: u16 = rgb565(24, 54, 48);

/// 动画区域：x=20..220，y=100..152（位于 sub 与 hint 文字之间）。
const REGION_X: u16 = 20;
const REGION_Y: u16 = 100;
const REGION_W: u16 = 200;
const REGION_H: u16 = 52;

/// 擦掉动画区，恢复卡片底色。
pub fn clear(display: &mut Display<'_>) {
    display.fill_rect(REGION_X, REGION_Y, REGION_W, REGION_H, CARD);
}

/// 推理动画：3 行 × 6 列节点（7 px），激活波按列从输入层传到输出层。
pub fn draw_infer(display: &mut Display<'_>, tick: u16) {
    let t = tick as usize % 26;
    for col in 0..6usize {
        for row in 0..3usize {
            let fire = col * 3 + row;
            let age = (t + 26 - fire) % 26;
            let color = match age {
                0 => SWEEP,
                1 => ACCENT,
                2 => GLOW,
                3 => DIM,
                _ => EDGE,
            };
            let cx = 45 + col as u16 * 30;
            let cy = 111 + row as u16 * 13;
            display.draw_dot(cx, cy, color);
        }
    }
}

/// 播放动画：宽 4、间隔 4 的细均衡器柱横向铺满动画区，高度按节拍上下跳动（方向向上）。
pub fn draw_play(display: &mut Display<'_>, tick: u16) {
    const BAR_W: u16 = 4;
    const BAR_GAP: u16 = 4;
    let bars = (REGION_W + BAR_GAP) / (BAR_W + BAR_GAP);
    let used = bars * BAR_W + (bars - 1) * BAR_GAP;
    let x0 = REGION_X + (REGION_W - used) / 2;
    clear(display);
    let t = tick as i32;
    for i in 0..bars {
        let level = (t * 3 + i as i32 * 5).rem_euclid(8);
        let h = 8 + level * 4;
        let x = x0 + i * (BAR_W + BAR_GAP);
        let color = if (t + i as i32) % 2 == 0 { ACCENT } else { SWEEP };
        display.fill_rect(x, 147 - h as u16, BAR_W, h as u16, color);
    }
}
