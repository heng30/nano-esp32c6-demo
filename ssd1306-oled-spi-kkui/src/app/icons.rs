//! 图标自绘页：电池、无线、箭头与转圈四个绘制助手，转圈随时间转。
//!
//! 128×64 上四行铺满：左侧标签、右侧图元，页标题省掉（放不下第五行）。

use kk_ui::{
    CustomPageHandler, Frame, InputAction, InputEvent, PageRoute, Runtime, Shared, draw_battery,
    draw_chevron, draw_spinner, draw_wifi,
};

use super::tables::{APP_NOW, PHRASE_ARROWS, PHRASE_BATTERY, PHRASE_SPINNER, PHRASE_WIFI};

/// 转圈每格停留的毫秒数。
const SPIN_STEP_MS: u32 = 120;
/// 文字左边缘（像素）。
const TEXT_X: i16 = 2;
/// 图标组右边缘到画布右边的留白（像素），四行靠它右对齐。
const ICON_RIGHT: i16 = 2;
/// 行高（像素）：四行 16 px 正好铺满 64 px 高的画布。
const ROW_HEIGHT: i16 = 16;
/// 电池本体高度（像素）；本体宽 `BATTERY_SIZE * 2 - 1`。
const BATTERY_SIZE: i16 = 6;
/// 电池图标宽度（像素）。
const BATTERY_W: i16 = BATTERY_SIZE * 2 - 1;
/// 相邻两个电池图标的左上角间距（像素）。
const BATTERY_STEP: i16 = 20;
/// 电池图标个数。
const BATTERY_COUNT: i16 = 3;
/// Wi-Fi 图标半径（像素）；图标宽 `WIFI_SIZE * 7 / 5 + 1`。
const WIFI_SIZE: i16 = 8;
/// Wi-Fi 图标宽度（像素）。
const WIFI_W: i16 = WIFI_SIZE * 7 / 5 + 1;
/// 两个 Wi-Fi 图标的左边缘间距（像素）。
const WIFI_STEP: i16 = 24;
/// 箭头图标的 `size`（像素），宽度也是它。
const CHEVRON_SIZE: i16 = 5;
/// 两个箭头的左边缘间距（像素）。
const CHEVRON_STEP: i16 = 20;
/// 转圈指示器的半径（像素）。
const SPINNER_RADIUS: i16 = 7;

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

        let right = width - ICON_RIGHT;
        let mut y = 0;

        frame.draw_text(TEXT_X + x_offset, y, PHRASE_BATTERY.get());
        let top = y + (ROW_HEIGHT - BATTERY_SIZE) / 2;
        let battery_x = right - (BATTERY_COUNT - 1) * BATTERY_STEP - BATTERY_W;
        for (index, level) in [0u16, 2048, 4096].into_iter().enumerate() {
            let x = battery_x + index as i16 * BATTERY_STEP;
            draw_battery(frame, x + x_offset, top, level, BATTERY_SIZE);
        }

        y += ROW_HEIGHT;
        frame.draw_text(TEXT_X + x_offset, y, PHRASE_WIFI.get());
        let wifi_cy = y + ROW_HEIGHT / 2;
        let wifi_x = right - WIFI_STEP - WIFI_W;
        draw_wifi(frame, wifi_x + x_offset, wifi_cy, true, WIFI_SIZE);
        draw_wifi(frame, wifi_x + WIFI_STEP + x_offset, wifi_cy, false, WIFI_SIZE);

        y += ROW_HEIGHT;
        frame.draw_text(TEXT_X + x_offset, y, PHRASE_ARROWS.get());
        let arrow_cy = y + ROW_HEIGHT / 2;
        let arrow_x = right - CHEVRON_STEP - CHEVRON_SIZE;
        draw_chevron(frame, arrow_x + x_offset, arrow_cy, false, CHEVRON_SIZE);
        draw_chevron(frame, arrow_x + CHEVRON_STEP + x_offset, arrow_cy, true, CHEVRON_SIZE);

        y += ROW_HEIGHT;
        frame.draw_text(TEXT_X + x_offset, y, PHRASE_SPINNER.get());
        draw_spinner(
            frame,
            right - SPINNER_RADIUS + x_offset,
            y + ROW_HEIGHT / 2,
            SPINNER_RADIUS,
            state.phase,
        );
        frame.reset_clip();
    }
}
