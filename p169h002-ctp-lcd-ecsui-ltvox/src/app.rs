//! P169H002 240×280 触摸屏上的 ltvox 播放器：播放列表页 → 播放页。

use alloc::{rc::Rc, string::String, string::ToString};
use core::sync::atomic::{AtomicU8, Ordering};

use ecsui::app::App;
use ecsui::core::reactive::Signal;
use ecsui::ecs::{Entity};
use ecsui::input::event::gesture::GestureSelectors;
use ecsui::types::{Color, Dimension};
use ecsui::ui::Widget;
use ecsui::ui::element::{text, view};
use ecsui::ui::layout::{LayoutStyle, Position};
use ecsui::ui::property::prop;

use crate::surface::BoardSurface;

pub const WIDTH: u16 = 240;
pub const HEIGHT: u16 = 280;

const BG: Color = Color::rgb(15, 18, 24);
const CARD: Color = Color::rgb(27, 32, 43);
const EDGE: Color = Color::rgb(54, 62, 78);
const TEXT: Color = Color::rgb(233, 237, 245);
const LABEL: Color = Color::rgb(144, 154, 172);
const ACCENT: Color = Color::rgb(88, 196, 160);

pub const PRESET_COUNT: usize = 4;
/// 待播放的预设下标（255 = 无请求）。
pub static REQUEST: AtomicU8 = AtomicU8::new(255);

/// 播放页阶段：板端推理中。
pub const PHASE_INFER: u8 = 1;
/// 播放页阶段：播放中。
pub const PHASE_PLAY: u8 = 2;
/// 播放页阶段：已播完。
pub const PHASE_DONE: u8 = 3;

/// 当前界面状态：列表页 / 播放页。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct UiState {
    /// 0 = 播放列表，1 = 播放页。
    pub page: u8,
    /// 选中的预设下标。
    pub preset: u8,
    /// 播放页阶段（`PHASE_*`）。
    pub phase: u8,
}
impl UiState {
    pub const LIST: Self = Self { page: 0, preset: 0, phase: 0 };
}

pub const PRESET_NAMES: [&str; PRESET_COUNT] = [
    "Dialogue",
    "Chongqing Weather",
    "Flight Lesson",
    "Reading & Numbers",
];

pub const PRESETS: [&str; PRESET_COUNT] = [
    "重庆进近，早上好。请确认今天的天气。早上好，重庆现在多云，能见度良好。Runway two zero, cleared to land.收到，准备降落。",
    "Good morning! 我是你的 AI 助理，轻语。今天是十二月二十日，星期天。我帮你看了重庆今天的天气。中心城区阴天间多云，预计最低气温五度，最高九度。早上出门，毛衣外面加件羽绒服，鞋子选防滑的。昨天刚下过雨，山城的石阶可能还有点滑。如果今天没什么急事，不妨约朋友吃个 Sunday brunch，等午后暖和一点，再去北滨路走走。江边风凉，记得带条围巾。要是打算开车上山看雪，出发前先查一下路况，有些山路可能还结着冰。好啦，今天就慢慢来。祝你周末愉快！",
    "欢迎来到周末飞行小课堂！今天，我们来试飞这架小飞机。Good morning, pilots! Are you ready for your first flight? 先看看左边的指示灯。Green means go. 绿灯亮了，我们就能出发啦！把机头对准风吹来的方向，拿稳机身，轻轻往前跑。Three, two, one, let it go! 看，它飞起来了！先别急着转弯。Keep the wings level. 就这样，稳稳地飞过那棵大树。现在慢慢向左转，跟着草地上的影子绕一圈。Time to come home. 调低一点油门，对准前面的跑道。Easy does it. 好，漂亮！What a lovely landing! 把今天的飞行记录保存下来，下次咱们再飞远一点儿。",
    "音乐会延迟了，主帅乐进下令进攻。银行还没开业，你说行就行。笛子吹得还不错，你欠我的钱该还了。调频98.6MHz，电量85%，支付宝到账123.52元。",
];

pub fn build(app: &mut App<BoardSurface>, state: Rc<Signal<UiState>>) -> Entity {
    let root = app
        .spawn_root()
        .bg_color(BG)
        .layout(LayoutStyle {
            width: Dimension::px(i32::from(WIDTH)),
            height: Dimension::px(i32::from(HEIGHT)),
            ..Default::default()
        })
        .id();

    app.compose(root, move |cx| {
        // ---------------- 播放列表页 ----------------
        let vis = state.clone();
        let title = cx.mount(
            text("LTVOX TTS")
                .position(Position::Absolute)
                .left(16)
                .top(12)
                .font_size(10)
                .text_color(TEXT),
        );
        let s = vis.clone();
        cx.bind_property::<prop::Visible>(title, move || s.get().page == 0);
        let sub = cx.mount(
            text("offline neural speech · select a passage")
                .position(Position::Absolute)
                .left(16)
                .top(34)
                .font_size(5)
                .text_color(LABEL),
        );
        let s = vis.clone();
        cx.bind_property::<prop::Visible>(sub, move || s.get().page == 0);

        for i in 0..PRESET_COUNT {
            let top = 56 + i as i32 * 46;
            let tap_state = state.clone();
            let card = cx.mount(
                view()
                    .position(Position::Absolute)
                    .left(8)
                    .top(top)
                    .width(224)
                    .height(40)
                    .bg_color(CARD)
                    .border_color(EDGE)
                    .border_width(1)
                    .border_radius(8)
                    .on(Widget::Tap, "open playback", move |_| {
                        REQUEST.store(i as u8, Ordering::Relaxed);
                        tap_state.set(UiState {
                            page: 1,
                            preset: i as u8,
                            phase: PHASE_INFER,
                        });
                    }),
            );
            let s = state.clone();
            cx.bind_property::<prop::Visible>(card, move || s.get().page == 0);
            let name = cx.mount(
                text(PRESET_NAMES[i].to_string())
                    .position(Position::Absolute)
                    .left(20)
                    .top(top + 7)
                    .font_size(8)
                    .text_color(TEXT),
            );
            let s = state.clone();
            cx.bind_property::<prop::Visible>(name, move || s.get().page == 0);
            let num = cx.mount(
                text(alloc::format!("passage {}", i + 1))
                    .position(Position::Absolute)
                    .left(20)
                    .top(top + 24)
                    .font_size(5)
                    .text_color(ACCENT),
            );
            let s = state.clone();
            cx.bind_property::<prop::Visible>(num, move || s.get().page == 0);
        }

        // ---------------- 播放页 ----------------
        let card = cx.mount(
            view()
                .position(Position::Absolute)
                .left(8)
                .top(48)
                .width(224)
                .height(172)
                .bg_color(CARD)
                .border_color(EDGE)
                .border_width(1)
                .border_radius(10),
        );
        let s = state.clone();
        cx.bind_property::<prop::Visible>(card, move || s.get().page == 1);

        let head = cx.mount(
            text("INFERRING")
                .position(Position::Absolute)
                .left(20)
                .top(20)
                .font_size(7)
                .text_color(ACCENT),
        );
        let s = state.clone();
        cx.bind_property::<prop::Visible>(head, move || s.get().page == 1);
        let head_state = state.clone();
        cx.bind_property::<prop::TextContent>(head, move || {
            match head_state.get().phase {
                PHASE_INFER => "INFERRING",
                PHASE_PLAY => "NOW PLAYING",
                PHASE_DONE => "FINISHED",
                _ => "READY",
            }
            .to_string()
        });

        let name = cx.mount(
            text("")
                .position(Position::Absolute)
                .left(20)
                .top(64)
                .font_size(10)
                .text_color(TEXT),
        );
        let s = state.clone();
        cx.bind_property::<prop::Visible>(name, move || s.get().page == 1);
        let name_state = state.clone();
        cx.bind_property::<prop::TextContent>(name, move || {
            let st = name_state.get();
            let i = (st.preset as usize).min(PRESET_COUNT - 1);
            String::from(PRESET_NAMES[i])
        });

        let sub = cx.mount(
            text("")
                .position(Position::Absolute)
                .left(20)
                .top(92)
                .font_size(6)
                .text_color(LABEL),
        );
        let s = state.clone();
        cx.bind_property::<prop::Visible>(sub, move || s.get().page == 1);
        let sub_state = state.clone();
        cx.bind_property::<prop::TextContent>(sub, move || {
            match sub_state.get().phase {
                PHASE_INFER => "inferring speech on board...",
                PHASE_PLAY => "playing from flash buffer",
                PHASE_DONE => "finished · tap BACK for playlist",
                _ => "ready",
            }
            .to_string()
        });

        let hint = cx.mount(
            text("16 kHz · LTVOX-RS · 200 samples / hop")
                .position(Position::Absolute)
                .left(20)
                .top(156)
                .font_size(5)
                .text_color(LABEL),
        );
        let s = state.clone();
        cx.bind_property::<prop::Visible>(hint, move || s.get().page == 1);

        let back_state = state.clone();
        let back = cx.mount(
            view()
                .position(Position::Absolute)
                .left(20)
                .top(186)
                .width(200)
                .height(26)
                .bg_color(Color::rgb(33, 38, 45))
                .border_color(EDGE)
                .border_width(1)
                .border_radius(6)
                .on(Widget::Tap, "back to playlist", move |_| {
                    let cur = back_state.get();
                    back_state.set(UiState {
                        page: 0,
                        preset: cur.preset,
                        phase: 0,
                    });
                }),
        );
        let s = state.clone();
        cx.bind_property::<prop::Visible>(back, move || {
            let st = s.get();
            st.page == 1 && st.phase == PHASE_DONE
        });
        let back_label = cx.mount(
            text("BACK")
                .position(Position::Absolute)
                .left(104)
                .top(195)
                .font_size(7)
                .text_color(TEXT),
        );
        let s = state.clone();
        cx.bind_property::<prop::Visible>(back_label, move || {
            let st = s.get();
            st.page == 1 && st.phase == PHASE_DONE
        });
        let wait_state = state.clone();
        let wait = cx.mount(
            text("")
                .position(Position::Absolute)
                .left(20)
                .top(195)
                .font_size(6)
                .text_color(LABEL),
        );
        let s = state.clone();
        cx.bind_property::<prop::Visible>(wait, move || {
            let st = s.get();
            st.page == 1 && (st.phase == PHASE_INFER || st.phase == PHASE_PLAY)
        });
        cx.bind_property::<prop::TextContent>(wait, move || {
            match wait_state.get().phase {
                PHASE_INFER => "INFERRING - PLEASE WAIT",
                _ => "PLAYING - PLEASE WAIT",
            }
            .to_string()
        });
    });

    root
}
