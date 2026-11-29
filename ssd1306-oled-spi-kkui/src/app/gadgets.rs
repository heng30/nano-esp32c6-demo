//! 控件自绘页：进度条、开关、滚动条与焦点框四个纯绘制助手，取值随时间来回走。
//!
//! 128×64 上四行 16 px，一行一个控件；标签在左、控件在右，页标题省掉。

use kk_ui::{
    CustomPageHandler, Frame, InputAction, InputEvent, PageRoute, Runtime, Scrollbar, Shared,
    draw_focus, draw_progress_bar, draw_switch,
};

use super::tables::{APP_NOW, PHRASE_FOCUS, PHRASE_PROGRESS, PHRASE_SCROLL, PHRASE_SWITCH};

/// 每格停留的毫秒数。
const STEP_MS: u32 = 120;
/// 一个来回的格数。
const STEPS: u32 = 200;
/// 滚动条的内容高度（像素）。
const SCROLL_CONTENT: i32 = 200;
/// 行高：四行正好铺满 64 px。
const ROW_HEIGHT: i16 = 16;

/// 控件页的帧间状态。
#[derive(Clone, Copy)]
struct GadgetsState {
    /// 当前进度，0..=100。
    phase: u16,
    /// 进入页面的时间戳，毫秒。
    entered_at: u32,
}

impl GadgetsState {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            phase: 0,
            entered_at: 0,
        }
    }
}

/// 控件自绘页。
pub(super) struct Gadgets {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<GadgetsState>,
}

impl Gadgets {
    /// 初始状态。
    pub const fn new() -> Self {
        Self {
            state: Shared::new(GadgetsState::new()),
        }
    }
}

impl Default for Gadgets {
    fn default() -> Self {
        Self::new()
    }
}

impl CustomPageHandler for Gadgets {
    fn on_enter(&self, _ui: &mut Runtime, _page: &'static PageRoute) {
        let mut state = GadgetsState::new();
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
        let phase = gadgets_phase(now.wrapping_sub(state.entered_at));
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
        let phase = self.state.get().phase;
        let frame: &mut Frame<'_> = ui.frame_mut();
        let (width, height) = (frame.width(), frame.height());
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 左边一列放标签，右边剩下的宽度全给控件；两种语言的标签宽度不同，控件跟着列宽走，
        // 这样长一点的英文标签不会压在控件上。
        let labels = [
            PHRASE_PROGRESS.get(),
            PHRASE_SWITCH.get(),
            PHRASE_SCROLL.get(),
            PHRASE_FOCUS.get(),
        ];
        let widest = labels
            .iter()
            .map(|text| frame.text_width(text) as i16)
            .max()
            .unwrap_or(0);
        let column = 2 + widest + 4;
        let room = (width - column - 2).max(5);
        let bar_width = room as u16;

        frame.draw_text(2 + x_offset, 0, labels[0]);
        draw_progress_bar(frame, column + x_offset, 3, bar_width, 10, phase, 100);

        let knob = (phase as u32 * 4096 / 100) as u16;
        let switch_width = ((room - 4) / 2).clamp(16, 26) as u16;
        frame.draw_text(2 + x_offset, ROW_HEIGHT, labels[1]);
        draw_switch(
            frame,
            column + x_offset,
            ROW_HEIGHT + 2,
            switch_width,
            12,
            true,
            knob,
        );
        draw_switch(
            frame,
            column + switch_width as i16 + 4 + x_offset,
            ROW_HEIGHT + 2,
            switch_width,
            12,
            false,
            4096 - knob,
        );

        let track = 12;
        let track_y = ROW_HEIGHT * 2 + 2;
        frame.draw_text(2 + x_offset, ROW_HEIGHT * 2, labels[2]);
        frame.draw_frame(column + x_offset, track_y, bar_width, track as u16);
        Scrollbar {
            x: column + x_offset + bar_width as i16 - 5,
            y: track_y,
            track,
            scroll: phase as i32 * (SCROLL_CONTENT - track as i32) / 100,
            content: SCROLL_CONTENT,
            viewport: track,
            thickness: 4,
            min_thumb: 6,
            line: true,
        }
        .draw(frame);

        frame.draw_text(2 + x_offset, ROW_HEIGHT * 3, labels[3]);
        draw_focus(
            frame,
            column + x_offset,
            ROW_HEIGHT * 3,
            bar_width,
            ROW_HEIGHT as u16,
            4,
        );
        frame.reset_clip();
    }
}

/// 按进入页面后的毫秒数算出一个来回的进度，0..=100。
fn gadgets_phase(elapsed: u32) -> u16 {
    let step = (elapsed / STEP_MS) % STEPS;
    if step <= STEPS / 2 {
        (step * 100 / (STEPS / 2)) as u16
    } else {
        ((STEPS - step) * 100 / (STEPS / 2)) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_ping_pongs_between_bounds() {
        assert_eq!(gadgets_phase(0), 0);
        assert_eq!(gadgets_phase(STEP_MS * 100), 100);
        assert_eq!(gadgets_phase(STEP_MS * 200), 0);
        assert!(gadgets_phase(STEP_MS * 150) < 100);
    }
}
