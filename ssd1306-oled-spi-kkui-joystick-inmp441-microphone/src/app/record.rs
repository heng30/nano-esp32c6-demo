//! 录音页：左边 `icons/mic.bin` 那只麦克风（垂直居中），右边状态 / 已录时长 / 电平条；
//! 录制时图标外圈套脉动圆环，右上角闪一个点。
//!
//! 普通状态什么都不画动，按确定开始录；再按一次结束并落盘。长按确定 = 结束并返回。

use kk_ui::{
    CustomPageHandler, Frame, InputAction, InputEvent, PageRoute, Runtime, Shared, draw_xbm,
};

use crate::{
    app::{ICON_MIC, Request, STATE},
    recorder,
};

/// 32×32 麦克风图标的左上角：横向留 8 px，纵向在 64 px 画布上居中。
const ICON_X: i16 = 8;
const ICON_Y: i16 = (crate::display::HEIGHT as i16 - 32) / 2;
/// 右列左边界。
const COL_X: i16 = 52;
/// 状态文字与时长所在行。
const STATE_Y: i16 = 1;
const TIME_Y: i16 = 17;
/// 电平条：8 根，底边对齐。
const BARS: usize = 8;
const BAR_W: u16 = 6;
const BAR_GAP: i16 = 3;
const BAR_BASE_Y: i16 = 60;
/// 第一根条的高度，最后一根最高。
const BAR_MIN_H: i16 = 4;
const BAR_STEP_H: i16 = 2;

/// 页面每帧的读数。
#[derive(Clone, Copy, PartialEq, Eq)]
struct Readout {
    /// 正在录。
    recording: bool,
    /// 已录时长（毫秒）。
    ms: u32,
    /// 峰值电平 0–100。
    level: u16,
    /// 出过错。
    error: bool,
    /// 闪烁相位：录制时红点与圆环靠它动。
    phase: u16,
}

impl Readout {
    /// 空白。
    const BLANK: Self = Self {
        recording: false,
        ms: 0,
        level: 0,
        error: false,
        phase: 0,
    };
}

/// 录音页。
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

/// 录音页句柄。
pub static PAGE: Page = Page::new();

impl CustomPageHandler for Page {
    fn on_input(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, event: InputEvent) {
        let recording = recorder::status().recording;
        match event.action {
            InputAction::Ok => {
                if recording {
                    recorder::stop();
                } else {
                    recorder::start();
                }
            }
            InputAction::Back => {
                if recording {
                    recorder::stop();
                }
                STATE.with(|state| state.request = Some(Request::Back));
            }
            // 左右在分发前已折成上下，页面收不到。
            InputAction::Up | InputAction::Down | InputAction::Left | InputAction::Right => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, now: u32) -> bool {
        let status = recorder::status();
        let readout = Readout {
            recording: status.recording,
            ms: status.ms,
            level: status.level,
            error: status.error,
            // 闪烁只在录制时有意义；停下来相位归零，红点不再亮
            phase: if status.recording {
                ((now % 600) / 100) as u16
            } else {
                0
            },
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

        // 录制中：两圈由内向外膨胀的环，绕着图标、相位错开半拍
        if state.recording {
            for step in 0..2 {
                let phase = (state.phase + step * 3) % 6;
                let radius = 19 + phase;
                frame.draw_circle(ICON_X + x_offset + 16, ICON_Y + 16, radius);
            }
        }
        draw_xbm(frame, ICON_X + x_offset, ICON_Y, 32, 32, ICON_MIC);

        // 录制中右上角闪一个实心点
        if state.recording && state.phase < 3 {
            frame.draw_disc(ICON_X + x_offset + 30, 6, 2);
        }

        let x = COL_X + x_offset;
        let status = if state.error {
            "Failed"
        } else if state.recording {
            "REC"
        } else {
            "Ready"
        };
        frame.draw_text(x, STATE_Y, status);

        let secs = state.ms / 1000;
        let mut buf = [0u8; 8];
        let time = crate::card::fmt_str(&mut buf, format_args!("{}:{:02}", secs / 60, secs % 60));
        frame.draw_text(x, TIME_Y, time);

        // 电平条：亮起来的根数跟电平走，条高从左到右递增
        let lit = (state.level as usize * BARS / 100).min(BARS);
        for index in 0..BARS {
            let bar_x = x + index as i16 * (BAR_W as i16 + BAR_GAP);
            let bar_h = BAR_MIN_H + index as i16 * BAR_STEP_H;
            let top = BAR_BASE_Y - bar_h;
            frame.draw_hline(bar_x, BAR_BASE_Y, BAR_W);
            if index < lit {
                frame.draw_box(bar_x, top, BAR_W, bar_h as u16);
            }
        }

        frame.reset_clip();
    }
}
