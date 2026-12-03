//! 播放页：左边转盘与唱臂，右边曲名、已播/总时长与三个控制按钮。
//!
//! 盘面只画线不填白，否则唱臂整段消失。转角按毫秒时间现算，进度取自播放任务写的
//! [`player::now`]。普通模式只显示；按确定进控制模式，上下键在转盘与三个按钮间接力，
//! 按确定执行，焦点在转盘上按确定就返回上一页。

use kk_ui::{
    CustomPageHandler, DrawMode, Frame, InputAction, InputEvent, PageRoute, Runtime, Shared,
    cos_q12, sin_q12,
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
/// 转盘视觉转速（度/秒）：半速，整圈 3.6 秒。
const DEG_PER_S: u32 = 100;
/// 转一整圈的时间（毫秒）。
const TURN_MS: u32 = 3_600_000 / DEG_PER_S;
/// 右列左边界：让开唱臂支点在盘外右上那一段。
const COL_X: i16 = 54;
/// 曲名行的左边界：比右列再让开 4 px，躲开唱臂支点那个圆。
const TITLE_X: i16 = COL_X + 4;
/// 时间行的纵坐标。
const TIME_Y: i16 = 21;
/// 三个圆形按钮的圆心横坐标。
///
/// `draw_circle` 半径 10 横跨 21 px，圆心间距 25 才有 4 px 净空隙；三个圆在右列居中。
const BTN_CX: [i16; 3] = [65, 90, 115];
/// 圆心纵坐标：圆底到屏底留 4 行。
const BTN_CY: i16 = 49;
/// 按钮半径。
const BTN_R: u16 = 10;
/// 焦点下标：0 是转盘，1–3 是按钮；`NO_FOCUS` 表示还在普通模式。
const NO_FOCUS: u8 = 0xFF;
/// 最后一个焦点下标。
const FOCUS_MAX: u8 = 3;

/// 页面每帧的读数。
#[derive(Clone, Copy, PartialEq)]
struct Readout {
    /// 曲名。
    title: Name,
    /// 播放进度，0–1000，只用来摆唱针。
    progress: u16,
    /// 盘面转角，0–359 度。
    spin: u16,
    /// 是否还在放（停了转盘就不转）。
    active: bool,
    /// 是否暂停。
    paused: bool,
    /// 已播时长（毫秒）。
    pos_ms: u32,
    /// 估算的总时长（毫秒）。
    dur_ms: u32,
    /// 焦点下标，`NO_FOCUS` 表示不在控制模式。
    focus: u8,
}

impl Readout {
    /// 空读数。
    const BLANK: Self = Self {
        title: Name::EMPTY,
        progress: 0,
        spin: 0,
        active: false,
        paused: false,
        pos_ms: 0,
        dur_ms: 0,
        focus: NO_FOCUS,
    };
}

/// 播放页。
pub struct Page {
    /// 帧间读数；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<Readout>,
    /// 控制模式的焦点；`NO_FOCUS` 表示普通模式。
    focus: Shared<u8>,
}

impl Page {
    /// 初始状态。
    pub const fn new() -> Self {
        Self {
            state: Shared::new(Readout::BLANK),
            focus: Shared::new(NO_FOCUS),
        }
    }
}

/// 播放页句柄。
pub static PAGE: Page = Page::new();

impl CustomPageHandler for Page {
    fn on_enter(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute) {
        self.focus.set(NO_FOCUS);
    }

    fn on_input(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, event: InputEvent) {
        let focus = self.focus.get();
        match (focus, event.action) {
            // 长按确定（任何模式下）都退出播放页
            (_, InputAction::Back) => request(Request::Back),
            // 左右在分发前已折成上下，页面收不到。
            (_, InputAction::Left | InputAction::Right) => {}
            // 普通模式：确定进控制模式
            (NO_FOCUS, InputAction::Ok) => self.focus.set(0),
            (NO_FOCUS, _) => {}
            // 控制模式：上下换焦点
            (_, InputAction::Up) => self
                .focus
                .set(if focus == 0 { FOCUS_MAX } else { focus - 1 }),
            (_, InputAction::Down) => self.focus.set((focus + 1) % (FOCUS_MAX + 1)),
            // 焦点在转盘上按确定就返回，按钮上按确定就执行动作
            (0, InputAction::Ok) => {
                self.focus.set(NO_FOCUS);
                request(Request::Back);
            }
            (1, InputAction::Ok) => request(Request::Prev),
            (2, InputAction::Ok) => request(Request::Toggle),
            (_, InputAction::Ok) => request(Request::Next),
        }
    }

    fn on_tick(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, now: u32) -> bool {
        let now_ms = now;
        let now = player::now();
        let readout = Readout {
            title: now.title,
            progress: now.progress(),
            spin: if now.active && !now.paused {
                (now_ms % TURN_MS * DEG_PER_S / 1000) as u16
            } else {
                self.state.get().spin
            },
            active: now.active,
            paused: now.paused,
            pos_ms: now.pos_ms(),
            dur_ms: now.dur_ms,
            focus: self.focus.get(),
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

        // 焦点在转盘上时套一圈，提示「按确定就返回」。
        if state.focus == 0 {
            frame.draw_circle(DISC_C.0, DISC_C.1, DISC_R + 3);
        }

        let x = COL_X + x_offset;
        frame.draw_text(TITLE_X + x_offset, 0, state.title.as_str());

        let mut played_buf = [0u8; 8];
        let mut total_buf = [0u8; 8];
        let played = clock(state.pos_ms, &mut played_buf);
        let total = clock(state.dur_ms, &mut total_buf);
        let mut buf = [0u8; 24];
        let time = crate::card::fmt_str(&mut buf, format_args!("{}/{}", played, total));
        frame.draw_text(x, TIME_Y, time);

        let icons = if state.paused {
            [Icon::Prev, Icon::Play, Icon::Next]
        } else {
            [Icon::Prev, Icon::Pause, Icon::Next]
        };
        for (index, icon) in icons.iter().enumerate() {
            let cx = BTN_CX[index] + x_offset;
            if state.focus == index as u8 + 1 {
                // 焦点按钮反白：先填实，再用 Clear 把图标抠成黑
                frame.draw_disc(cx, BTN_CY, BTN_R);
                frame.set_draw_mode(DrawMode::Clear);
            } else {
                frame.draw_circle(cx, BTN_CY, BTN_R);
            }
            draw_icon(frame, cx, BTN_CY, *icon);
            frame.set_draw_mode(DrawMode::Set);
        }

        frame.reset_clip();
    }
}

/// 圆按钮里的图标：上一曲 / 播放 / 暂停 / 下一曲。
#[derive(Clone, Copy, PartialEq)]
enum Icon {
    /// `|◀`
    Prev,
    /// `▶`
    Play,
    /// `||`
    Pause,
    /// `▶|`
    Next,
}

/// 图标高度：圆直径 20，留 4–5 px 边。
const ICON_H: u16 = 11;
/// 播放三角的宽度。
const ICON_W: i16 = 9;

/// 以 `(cx, cy)` 为中心画一个图标，颜色跟随当前绘制模式。
fn draw_icon(frame: &mut Frame<'_>, cx: i16, cy: i16, icon: Icon) {
    let top = cy - ICON_H as i16 / 2;
    match icon {
        Icon::Next => {
            triangle(frame, cx - 6, top, true);
            frame.draw_box(cx + 4, top, 2, ICON_H);
        }
        Icon::Prev => {
            frame.draw_box(cx - 6, top, 2, ICON_H);
            triangle(frame, cx - 3, top, false);
        }
        Icon::Play => triangle(frame, cx - 4, top, true),
        Icon::Pause => {
            frame.draw_box(cx - 5, top, 3, ICON_H);
            frame.draw_box(cx + 2, top, 3, ICON_H);
        }
    }
}

/// 实心三角，高 [`ICON_H`]、宽 [`ICON_W`]；`right` 为真时尖朝右。
fn triangle(frame: &mut Frame<'_>, x: i16, top: i16, right: bool) {
    let rows = ICON_H as i32;
    let mid = (rows - 1) / 2;
    for row in 0..rows {
        // 中间行最宽，上下两头收到 1 px
        let span = rows - 1 - 2 * (row - mid).abs();
        let width = (ICON_W as i32 * span / (rows - 1)).max(1);
        let left = if right { x } else { x + ICON_W - width as i16 };
        frame.draw_box(left, top + row as i16, width as u16, 1);
    }
}

/// 登记一条待办请求。
fn request(request: Request) {
    STATE.with(|state| state.request = Some(request));
}

/// 把毫秒写成 `m:ss`。
fn clock(ms: u32, buf: &mut [u8; 8]) -> &str {
    let secs = ms / 1000;
    crate::card::fmt_str(buf, format_args!("{}:{:02}", secs / 60, secs % 60))
}

/// 自 12 点方向顺时针 `angle`（Q8 度）、距盘心 `r` 像素处的点。
fn radial(angle: i32, r: i32) -> (i16, i16) {
    (
        DISC_C.0 + (sin_q12(angle) * r / 4096) as i16,
        DISC_C.1 - (cos_q12(angle) * r / 4096) as i16,
    )
}
