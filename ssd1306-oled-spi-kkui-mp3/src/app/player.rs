//! 播放页：左边转盘与唱臂，右边曲名、进度条与百分比。
//!
//! 与 `ssd1306-oled-spi-kkui-music` 那页同样的取盘面画法：盘面只画线不填白，
//! 否则唱臂整段消失。转角按毫秒时间现算，进度取自播放任务写的 [`player::now`]。

use kk_ui::{
    CustomPageHandler, DrawMode, Frame, InputAction, InputEvent, PageRoute, Runtime, Shared,
    cos_q12, draw_progress_bar, sin_q12,
};

use crate::{
    app::{Request, STATE},
    card::Name,
    player,
};

/// 盘心（像素）。
const DISC_C: (i16, i16) = (28, 36);
/// 唱片半径。
const DISC_R: u16 = 22;
/// 中心标签半径：纹路从这里开始。
const LABEL_R: u16 = 7;
/// 纹路环间隔（像素）。
const GROOVE_STEP: u16 = 5;
/// 唱臂支点，在盘外右上。
const PIVOT: (i16, i16) = (53, 5);
/// 唱针行程：进度 0 在标签外沿，进度 1000 在盘边内侧。
const NEEDLE_R0: i32 = LABEL_R as i32 + 2;
const NEEDLE_R1: i32 = DISC_R as i32 - 3;
/// 唱针所在方位的角度（度），右上。
const NEEDLE_DEG: i32 = 42;
/// 转速 33⅓ rpm ≈ 200°/s。
const DEG_PER_S: u32 = 200;
/// 转一整圈的时间（毫秒）。
const TURN_MS: u32 = 3_600_000 / DEG_PER_S;
/// 右列左边界：让开唱臂支点在盘外右上那一段。
const COL_X: i16 = 56;
/// 右列宽度（到屏右边留 2 px）。
const COL_W: u16 = 126 - COL_X as u16;
/// 曲名行。
const TITLE_Y: i16 = 0;
/// 进度条。
const BAR_Y: i16 = 17;
const BAR_H: u16 = 5;
/// 百分比行。
const PCT_Y: i16 = 26;

/// 页面每帧的读数。
#[derive(Clone, Copy, PartialEq)]
struct Readout {
    /// 曲名。
    title: Name,
    /// 播放进度，0–1000。
    progress: u16,
    /// 盘面转角，0–359 度。
    spin: u16,
    /// 是否还在放（停了转盘就不转）。
    active: bool,
}

impl Readout {
    /// 空读数。
    const BLANK: Self = Self {
        title: Name::EMPTY,
        progress: 0,
        spin: 0,
        active: false,
    };
}

/// 播放页。
pub struct Page {
    /// 帧间读数；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<Readout>,
}

impl Page {
    /// 初始状态。
    pub const fn new() -> Self {
        Self {
            state: Shared::new(Readout::BLANK),
        }
    }
}

/// 播放页句柄。
pub static PAGE: Page = Page::new();

impl CustomPageHandler for Page {
    fn on_input(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            STATE.with(|state| state.request = Some(Request::Back));
        }
    }

    fn on_tick(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, now: u32) -> bool {
        let now_ms = now;
        let now = player::now();
        let readout = Readout {
            title: now.title,
            progress: now.progress(),
            spin: if now.active {
                (now_ms % TURN_MS * DEG_PER_S / 1000) as u16
            } else {
                self.state.get().spin
            },
            active: now.active,
        };
        if readout == self.state.get() {
            return false;
        }
        self.state.set(readout);
        true
    }

    fn on_draw(
        &self,
        ui: &mut Runtime<'_>,
        _page: &'static PageRoute,
        x_offset: i16,
        clip_x: i16,
        clip_width: u16,
    ) {
        let state = self.state.get();
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height() as u16;
        frame.set_clip(clip_x, 0, clip_width, height);

        // 盘面只画线、盘体留黑：唱臂也是白的，填白盘面会让它整段消失。
        frame.draw_circle(DISC_C.0, DISC_C.1, DISC_R);
        let mut r = LABEL_R + GROOVE_STEP;
        while r < DISC_R - 1 {
            frame.draw_circle(DISC_C.0, DISC_C.1, r);
            r += GROOVE_STEP;
        }
        frame.draw_disc(DISC_C.0, DISC_C.1, LABEL_R);
        frame.set_draw_mode(DrawMode::Clear);
        frame.draw_disc(DISC_C.0, DISC_C.1, 2);
        frame.set_draw_mode(DrawMode::Set);

        // 转动：从标签外沿甩到盘边的一条白线，绕盘心扫过去。
        let spin = state.spin as i32 * 256;
        let (inner_x, inner_y) = radial(spin, LABEL_R as i32);
        let (outer_x, outer_y) = radial(spin, DISC_R as i32 - 3);
        frame.draw_line(inner_x, inner_y, outer_x, outer_y);

        // 唱臂：支点到唱针，针头比臂粗一格。
        let reach = NEEDLE_R0 + (NEEDLE_R1 - NEEDLE_R0) * state.progress as i32 / 1000;
        let (needle_x, needle_y) = radial(NEEDLE_DEG * 256, reach);
        frame.draw_line(PIVOT.0, PIVOT.1, needle_x, needle_y);
        frame.draw_disc(PIVOT.0, PIVOT.1, 2);
        frame.draw_box(needle_x - 1, needle_y - 1, 3, 3);

        let x = COL_X + x_offset;
        frame.draw_text(x, TITLE_Y, state.title.as_str());
        draw_progress_bar(frame, x, BAR_Y, COL_W, BAR_H, state.progress, 1000);
        let mut buf = [0u8; 16];
        let text = if state.active {
            crate::card::fmt_str(&mut buf, format_args!("{}%", state.progress / 10))
        } else {
            "stopped"
        };
        frame.draw_text(x, PCT_Y, text);
        frame.draw_text(x, PCT_Y + 16, "OK = Back");

        frame.reset_clip();
    }
}

/// 自 12 点方向顺时针 `angle`（Q8 度）、距盘心 `r` 像素处的点。
fn radial(angle: i32, r: i32) -> (i16, i16) {
    (
        DISC_C.0 + (sin_q12(angle) * r / 4096) as i16,
        DISC_C.1 - (cos_q12(angle) * r / 4096) as i16,
    )
}
