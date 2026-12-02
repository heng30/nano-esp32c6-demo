//! 运行时演示页：页签栏、扫描线填充、整数三角、定时器、帧耗时与设置落盘状态。
//!
//! 只有上下键的设备没有横向轴，所以页签用上/下键切换，确定与返回都退出本页，
//! 这样自动演示也能正常走出去。

use kk_ui::{
    CustomPageHandler, Frame, InputAction, InputEvent, Locale, PageRoute, Runtime, SettingState,
    Shared, TabBar, TimerMode, atan2_q8, cos_q12, draw_tab_bar, locale, sin_q12,
};

use super::handlers::format_u32;
use super::nvs::{KEY_LEVEL, KEY_SWITCH};
use super::tables::*;

/// 页签数量。
const TAB_COUNT: u8 = 3;
/// 页签栏顶边。
const TAB_BAR_Y: i16 = 16;
/// 内容区顶边：页签栏 16 px + 指示条 2 px，再留 4 px 懈。
const CONTENT_Y: i16 = 40;
/// 定时器页的行距（像素），比字形矮 1 px——页签与页脚之间只剩 60 px，四行 16 px 放不下。
const ROW_HEIGHT: i16 = 15;
/// 定时器周期（毫秒）。
const TICK_MS: u32 = 250;
/// 波形采样点数：加两个底角正好 30 个顶点，落在多边形填充的上限之内。
const POINTS: usize = 28;

/// 演示页的帧间状态。
#[derive(Clone, Copy)]
struct DemoState {
    /// 页签栏。
    tabs: TabBar,
    /// 进入页面的时刻。
    entered_at: u32,
    /// 上次画到的角度，Q8 度。
    angle_q8: i32,
    /// 上次看到的定时器计数。
    ticks: u32,
}

impl DemoState {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            tabs: TabBar::EMPTY,
            entered_at: 0,
            angle_q8: -1,
            ticks: u32::MAX,
        }
    }
}

/// 运行时演示页。
pub(super) struct RuntimePage {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<DemoState>,
}

impl RuntimePage {
    /// 初始状态。
    pub const fn new() -> Self {
        Self {
            state: Shared::new(DemoState::new()),
        }
    }

    /// 当前指针角度，Q8 度；每帧转几度，肉眼能看出在动。
    fn angle_at(now: u32) -> i32 {
        ((now / 25) % 360) as i32 * 256
    }
}

impl Default for RuntimePage {
    fn default() -> Self {
        Self::new()
    }
}

impl CustomPageHandler for RuntimePage {
    fn on_enter(&self, ui: &mut Runtime, _page: &'static PageRoute) {
        let mut state = DemoState::new();
        state.entered_at = APP_NOW.get();
        self.state.set(state);
        TICKS.set(0);
        // 定时器只入队事件，计数与重画都在应用侧，库不持有回调指针。
        ui.set_timer(
            0,
            TimerMode::Every,
            TICK_MS,
            EVENT_TIMER_TICK,
            APP_NOW.get(),
        );
    }

    fn on_leave(&self, ui: &mut Runtime, _page: &'static PageRoute) {
        ui.cancel_timer(0);
    }

    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        let mut state = self.state.get();
        match event.action {
            InputAction::Ok | InputAction::Back => {
                ui.custom_request_close();
            }
            InputAction::Up | InputAction::Down => {
                let step = event.steps as u8 % TAB_COUNT;
                let now = APP_NOW.get();
                let next = if event.action == InputAction::Up {
                    (state.tabs.selected() + TAB_COUNT - step) % TAB_COUNT
                } else {
                    (state.tabs.selected() + step) % TAB_COUNT
                };
                state.tabs.select(next, TAB_COUNT, now);
                self.state.set(state);
                ui.invalidate();
            }
            // 左右在分发前已折成上下，页面收不到。
            InputAction::Left | InputAction::Right => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let mut state = self.state.get();
        let mut changed = false;
        let ticks = TICKS.get();
        if ticks != state.ticks {
            state.ticks = ticks;
            changed = true;
        }
        let angle = Self::angle_at(now);
        if angle != state.angle_q8 {
            state.angle_q8 = angle;
            // 只有停在「数学」页时角度变化才影响画面。
            changed |= state.tabs.selected() == 1;
        }
        if state.tabs.is_animating(now) {
            changed = true;
        }
        self.state.set(state);
        changed
    }

    fn on_draw(
        &self,
        ui: &mut Runtime,
        _page: &'static PageRoute,
        x_offset: i16,
        clip_x: i16,
        clip_width: u16,
    ) {
        let mut state = self.state.get();
        let current = locale();
        let now = APP_NOW.get();
        let stats = ui.frame_stats();
        let switch_state = ui.setting_state(KEY_SWITCH);
        let level_state = ui.setting_state(KEY_LEVEL);

        let frame: &mut Frame<'_> = ui.frame_mut();
        let (width, height) = (frame.width(), frame.height());
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        let title = PHRASE_RUNTIME_TITLE.pick(current);
        let title_x = (width - frame.text_width(title) as i16) / 2;
        frame.draw_text(title_x + x_offset, 0, title);
        let titles = [
            PHRASE_TAB_GRAPH.pick(current),
            PHRASE_TAB_MATH.pick(current),
            PHRASE_TAB_TIMER.pick(current),
        ];
        draw_tab_bar(
            frame,
            8 + x_offset,
            TAB_BAR_Y,
            (width - 16) as u16,
            &titles,
            &mut state.tabs,
            now,
        );

        match state.tabs.selected() {
            1 => draw_math(frame, x_offset, state.angle_q8, current),
            2 => draw_timer(
                frame,
                x_offset,
                state.ticks,
                stats.average_us,
                switch_state,
                level_state,
                current,
            ),
            _ => draw_graph(frame, x_offset, state.entered_at, now),
        }

        frame.draw_hline(4 + x_offset, height - 18, (width - 8) as u16);
        frame.draw_text(4 + x_offset, height - 16, PHRASE_FOOTER.pick(current));
        frame.reset_clip();
        self.state.set(state);
    }
}

/// 「图形」页：用扫描线多边形填充正弦面积图。
fn draw_graph(frame: &mut Frame<'_>, x_offset: i16, entered_at: u32, now: u32) {
    let width = frame.width();
    let baseline = CONTENT_Y + 46;
    let amplitude = 30;
    let phase_q8 = ((now.wrapping_sub(entered_at) / 20) % 360) as i32 * 256;
    let left = 4 + x_offset;
    let span = (width - 8).max(1);
    let mut points = [(0i16, 0i16); POINTS + 2];
    for index in 0..POINTS {
        let x = left + (span as i32 * index as i32 / (POINTS as i32 - 1)) as i16;
        let deg_q8 = index as i32 * (360 * 256 / POINTS as i32) + phase_q8;
        // 只取正半周：面积图贴着基线往上长，负半周不填，看着才像图。
        let value = sin_q12(deg_q8).max(0);
        let y = baseline - (value * amplitude / 4096) as i16;
        points[index + 1] = (x, y);
    }
    points[0] = (points[1].0, baseline + 1);
    points[POINTS + 1] = (points[POINTS].0, baseline + 1);
    frame.fill_polygon(&points);
    frame.draw_hline(left, baseline + 1, span as u16);
}

/// 「数学」页：画圆与指针，再用反正切反算角度，验证三角与反三角互逆。
fn draw_math(frame: &mut Frame<'_>, x_offset: i16, angle_q8: i32, current: Locale) {
    let cx = frame.width() / 2 + x_offset;
    let cy = CONTENT_Y + 22;
    let radius = 20;
    frame.draw_circle(cx, cy, radius as u16);
    let dx = (cos_q12(angle_q8) * radius / 4096) as i16;
    let dy = (sin_q12(angle_q8) * radius / 4096) as i16;
    frame.draw_line(cx, cy, cx + dx, cy - dy);
    frame.draw_disc(cx, cy, 2);

    let degrees = (atan2_q8(dy as i32, dx as i32) / 256 + 360) % 360;
    let mut buffer = [0u8; 20];
    let number = format_u32(degrees as u32, "\u{b0}", &mut buffer);
    let label = PHRASE_ANGLE.pick(current);
    let label_width = frame.text_width(label) as i16;
    let number_width = frame.text_width(number) as i16;
    let line_y = CONTENT_Y + 44;
    let start = cx - (label_width + number_width + 4) / 2;
    frame.draw_text(start, line_y, label);
    frame.draw_text(start + label_width + 4, line_y, number);
}

/// 「计时」页：定时器计数、帧耗时与两条设置的落盘状态。
fn draw_timer(
    frame: &mut Frame<'_>,
    x_offset: i16,
    ticks: u32,
    average_us: u32,
    switch_state: Option<SettingState>,
    level_state: Option<SettingState>,
    current: Locale,
) {
    let mut buffer = [0u8; 20];
    let left = 6 + x_offset;
    let mut y = CONTENT_Y;

    let count = format_u32(ticks, "", &mut buffer);
    draw_line(frame, left, y, PHRASE_TICKS.pick(current), count);
    y += ROW_HEIGHT;
    let average = format_u32(average_us, "us", &mut buffer);
    draw_line(frame, left, y, PHRASE_AVERAGE.pick(current), average);
    y += ROW_HEIGHT;
    draw_line(
        frame,
        left,
        y,
        PHRASE_SWITCH.pick(current),
        state_text(switch_state, current),
    );
    y += ROW_HEIGHT;
    draw_line(
        frame,
        left,
        y,
        PHRASE_LEVEL.pick(current),
        state_text(level_state, current),
    );
}

/// 一行「标签: 值」，值固定从同一列开始。
fn draw_line(frame: &mut Frame<'_>, x: i16, y: i16, label: &str, value: &str) {
    frame.draw_text(x, y, label);
    frame.draw_text(x + 68, y, value);
}

/// 设置状态的说法：干净 / 待写 / 失败 / 受保护。
fn state_text(state: Option<SettingState>, current: Locale) -> &'static str {
    match state {
        Some(SettingState::Clean) | None => PHRASE_CLEAN.pick(current),
        Some(SettingState::Pending) => PHRASE_PENDING.pick(current),
        Some(SettingState::Failed { protected: false }) => PHRASE_FAILED.pick(current),
        Some(SettingState::Failed { protected: true }) => PHRASE_PROTECTED.pick(current),
    }
}
