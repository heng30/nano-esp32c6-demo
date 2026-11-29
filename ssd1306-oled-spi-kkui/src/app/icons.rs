//! 图标自绘页：电池、无线、箭头与转圈四个绘制助手，转圈随时间转。
//!
//! 128×64 上排成两行两列：标签在上、图元在下，页标题省掉（放不下第五行）。

use kk_ui::{
    CustomPageHandler, Frame, InputAction, InputEvent, PageRoute, Runtime, Shared, draw_battery,
    draw_chevron, draw_spinner, draw_wifi,
};

use super::tables::{APP_NOW, PHRASE_ARROWS, PHRASE_BATTERY, PHRASE_SPINNER, PHRASE_WIFI};

/// 转圈每格停留的毫秒数。
const SPIN_STEP_MS: u32 = 120;
/// 左列与右列的左边距（像素）。
const COLUMN_LEFT: i16 = 2;
const COLUMN_RIGHT: i16 = 66;
/// 上排与下排标签的顶边（像素）。
const ROW_TOP: i16 = 0;
const ROW_BOTTOM: i16 = 32;
/// 标签底边到图元中心的距离（像素）。
const GLYPH_DY: i16 = 24;

/// 图标页的帧间状态。
#[derive(Clone, Copy)]
struct IconsState {
    /// 转圈走到第几格。
    phase: u8,
    /// 进入页面的时间戳，毫秒。
    entered_at: u32,
}

impl IconsState {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            phase: 0,
            entered_at: 0,
        }
    }
}

/// 图标自绘页。
pub(super) struct Icons {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<IconsState>,
}

impl Icons {
    /// 初始状态。
    pub const fn new() -> Self {
        Self {
            state: Shared::new(IconsState::new()),
        }
    }
}

impl Default for Icons {
    fn default() -> Self {
        Self::new()
    }
}

impl CustomPageHandler for Icons {
    fn on_enter(&self, _ui: &mut Runtime, _page: &'static PageRoute) {
        let mut state = IconsState::new();
        state.entered_at = APP_NOW.get();
        self.state.set(state);
    }

    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let mut state = self.state.get();
        let phase = (now.wrapping_sub(state.entered_at) / SPIN_STEP_MS % 8) as u8;
        if phase == state.phase {
            return false;
        }
        state.phase = phase;
        self.state.set(state);
        true
    }

    fn on_draw(
        &self,
        ui: &mut Runtime,
        _page: &'static PageRoute,
        x_offset: i16,
        clip_x: i16,
        clip_width: u16,
    ) {
        let state = self.state.get();
        let frame: &mut Frame<'_> = ui.frame_mut();
        let (width, height) = (frame.width(), frame.height());
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        frame.draw_text(COLUMN_LEFT + x_offset, ROW_TOP, PHRASE_BATTERY.get());
        for (index, level) in [0u16, 2048, 4096].into_iter().enumerate() {
            let x = COLUMN_LEFT + index as i16 * 20 + x_offset;
            draw_battery(frame, x, ROW_TOP + GLYPH_DY - 3, level);
        }

        frame.draw_text(COLUMN_RIGHT + x_offset, ROW_TOP, PHRASE_WIFI.get());
        draw_wifi(frame, COLUMN_RIGHT + x_offset, ROW_TOP + 28, true);
        draw_wifi(frame, COLUMN_RIGHT + 24 + x_offset, ROW_TOP + 28, false);

        frame.draw_text(COLUMN_LEFT + x_offset, ROW_BOTTOM, PHRASE_ARROWS.get());
        draw_chevron(
            frame,
            COLUMN_LEFT + x_offset,
            ROW_BOTTOM + GLYPH_DY,
            false,
            5,
        );
        draw_chevron(
            frame,
            COLUMN_LEFT + 24 + x_offset,
            ROW_BOTTOM + GLYPH_DY,
            true,
            5,
        );

        frame.draw_text(COLUMN_RIGHT + x_offset, ROW_BOTTOM, PHRASE_SPINNER.get());
        draw_spinner(
            frame,
            width - 14 + x_offset,
            ROW_BOTTOM + GLYPH_DY - 1,
            7,
            state.phase,
        );
        frame.reset_clip();
    }
}
