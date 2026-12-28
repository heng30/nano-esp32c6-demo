//! 触摸屏上的 AdBlock 仪表盘：总览计数、网络信息与暂停/恢复按钮。

use alloc::{format, rc::Rc, string::String, string::ToString};
use core::fmt::Write as _;

use ecsui::app::App;
use ecsui::core::reactive::Signal;
use ecsui::ecs::Entity;
use ecsui::input::event::gesture::GestureSelectors;
use ecsui::types::{Color, Dimension};
use ecsui::ui::Widget;
use ecsui::ui::element::{text, view};
use ecsui::ui::layout::{LayoutStyle, Position};
use ecsui::ui::property::prop;

use crate::{blocklist, state, surface::BoardSurface};

/// 逻辑画布宽度（像素）。
pub const WIDTH: u16 = 240;
/// 逻辑画布高度（像素）。
pub const HEIGHT: u16 = 280;

const BG: Color = Color::rgb(13, 17, 23);
const CARD: Color = Color::rgb(22, 27, 34);
const EDGE: Color = Color::rgb(48, 54, 61);
const TEXT: Color = Color::rgb(201, 209, 217);
const LABEL: Color = Color::rgb(139, 148, 158);
const GREEN: Color = Color::rgb(63, 185, 80);
const RED: Color = Color::rgb(248, 81, 73);
const ORANGE: Color = Color::rgb(240, 136, 62);

/// 屏上快照，值变化才触发重绘。
#[derive(Clone, PartialEq)]
struct UiData {
    blocking: bool,
    resume_in: u32,
    blocked: u32,
    allowed: u32,
    domains: u32,
    clients: u32,
    custom: u32,
    banned: u32,
    ip: String,
    dns: String,
    rssi: i8,
    temp_deci: i32,
    heap_free: u32,
    uptime_secs: u32,
}

impl UiData {
    fn load() -> Self {
        let snapshot = state::snapshot();
        let ip = state::ip_from_octets(snapshot.ip).to_string();
        Self {
            blocking: snapshot.blocking,
            resume_in: if snapshot.blocking {
                0
            } else {
                state::resume_in_secs()
            },
            blocked: snapshot.blocked,
            allowed: snapshot.allowed,
            domains: blocklist::num_hashes(),
            clients: snapshot.clients.len() as u32,
            custom: snapshot.custom_count as u32,
            banned: snapshot.banned_count as u32,
            ip,
            dns: snapshot.dns.to_string(),
            rssi: snapshot.rssi,
            temp_deci: snapshot.temp_deci_c,
            heap_free: snapshot.heap_free,
            uptime_secs: snapshot.uptime_secs,
        }
    }
}

/// 插进 World 的快照信号。
struct UiState(Rc<Signal<UiData>>);

#[ecsui::system]
fn tick_ui(ui: res!(UiState)) {
    let next = UiData::load();
    if ui.0.get() != next {
        ui.0.set(next);
    }
}

fn uptime_text(secs: u32) -> String {
    format!(
        "{}d {}h {}m",
        secs / 86400,
        (secs % 86400) / 3600,
        (secs % 3600) / 60
    )
}

fn temp_text(deci: i32) -> String {
    let whole = deci / 10;
    let frac = (deci % 10).abs();
    format!("{whole}.{frac}C")
}

fn card(cx: &mut ecsui::ui::UiScope<'_>, top: i32, height: i32) -> Entity {
    cx.mount(
        view()
            .position(Position::Absolute)
            .left(8)
            .top(top)
            .width(224)
            .height(height)
            .bg_color(CARD)
            .border_color(EDGE)
            .border_width(1)
            .border_radius(8),
    )
}

/// 组装界面并返回根实体。
pub fn build(app: &mut App<BoardSurface>) -> Entity {
    let root = app
        .spawn_root()
        .bg_color(BG)
        .layout(LayoutStyle {
            width: Dimension::px(i32::from(WIDTH)),
            height: Dimension::px(i32::from(HEIGHT)),
            ..Default::default()
        })
        .id();
    let signal = Rc::new(Signal::new(UiData::load()));
    app.world.insert_resource(UiState(signal.clone()));
    app.add_system(tick_ui::system());

    app.compose(root, move |cx| {
        let title = cx.mount(
            text("C6 AdBlock")
                .position(Position::Absolute)
                .left(12)
                .top(10)
                .font_size(16)
                .text_color(TEXT),
        );
        let _ = title;

        // 状态卡片
        card(cx, 40, 54);
        let status = cx.mount(
            text("BLOCKING ON")
                .position(Position::Absolute)
                .left(16)
                .top(46)
                .font_size(12)
                .text_color(GREEN),
        );
        let status_signal = signal.clone();
        cx.bind_property::<prop::TextContent>(status, move || {
            let data = status_signal.get();
            if data.blocking {
                String::from("BLOCKING ON")
            } else if data.resume_in > 0 {
                format!("PAUSED {}s", data.resume_in)
            } else {
                String::from("PAUSED")
            }
        });
        let status_color = signal.clone();
        cx.bind_property::<prop::TextColor>(status, move || {
            if status_color.get().blocking {
                GREEN.into()
            } else {
                ORANGE.into()
            }
        });

        let counts = cx.mount(
            text("Blocked 0  Allowed 0")
                .position(Position::Absolute)
                .left(16)
                .top(72)
                .font_size(8)
                .text_color(LABEL),
        );
        let counts_signal = signal.clone();
        cx.bind_property::<prop::TextContent>(counts, move || {
            let data = counts_signal.get();
            format!("Blocked {}  Allowed {}", data.blocked, data.allowed)
        });

        // 统计卡片
        card(cx, 102, 62);
        let stats = cx.mount(
            text("Domains 0")
                .position(Position::Absolute)
                .left(16)
                .top(110)
                .font_size(8)
                .text_color(TEXT),
        );
        let stats_signal = signal.clone();
        cx.bind_property::<prop::TextContent>(stats, move || {
            let data = stats_signal.get();
            format!("Domains {}  Clients {}", data.domains, data.clients)
        });
        let custom = cx.mount(
            text("Custom 0  Banned 0")
                .position(Position::Absolute)
                .left(16)
                .top(128)
                .font_size(8)
                .text_color(LABEL),
        );
        let custom_signal = signal.clone();
        cx.bind_property::<prop::TextContent>(custom, move || {
            let data = custom_signal.get();
            format!("Custom {}  Banned {}", data.custom, data.banned)
        });

        // 网络与系统卡片
        card(cx, 174, 70);
        let ip = cx.mount(
            text("IP 0.0.0.0")
                .position(Position::Absolute)
                .left(16)
                .top(182)
                .font_size(8)
                .text_color(TEXT),
        );
        let ip_signal = signal.clone();
        cx.bind_property::<prop::TextContent>(ip, move || format!("IP {}", ip_signal.get().ip));
        let dns = cx.mount(
            text("DNS 9.9.9.9")
                .position(Position::Absolute)
                .left(16)
                .top(200)
                .font_size(8)
                .text_color(LABEL),
        );
        let dns_signal = signal.clone();
        cx.bind_property::<prop::TextContent>(dns, move || format!("DNS {}", dns_signal.get().dns));
        let env = cx.mount(
            text("RSSI 0  T 0.0C")
                .position(Position::Absolute)
                .left(16)
                .top(218)
                .font_size(8)
                .text_color(LABEL),
        );
        let env_signal = signal.clone();
        cx.bind_property::<prop::TextContent>(env, move || {
            let data = env_signal.get();
            format!("RSSI {}  T {}", data.rssi, temp_text(data.temp_deci))
        });
        let sys = cx.mount(
            text("HEAP 0KB  UP 0d 0h")
                .position(Position::Absolute)
                .left(16)
                .top(232)
                .font_size(8)
                .text_color(LABEL),
        );
        let sys_signal = signal.clone();
        cx.bind_property::<prop::TextContent>(sys, move || {
            let data = sys_signal.get();
            let mut s = String::new();
            let _ = write!(
                s,
                "HEAP {}KB  UP {}",
                data.heap_free / 1024,
                uptime_text(data.uptime_secs)
            );
            s
        });

        // 暂停/恢复按钮
        let button = cx.mount(
            view()
                .position(Position::Absolute)
                .left(16)
                .top(248)
                .width(208)
                .height(26)
                .bg_color(Color::rgb(33, 38, 45))
                .border_color(EDGE)
                .border_width(1)
                .border_radius(6)
                .on(Widget::Tap, "on Tap", move |_| {
                    state::toggle_pause_ui();
                }),
        );
        let _ = button;
        let button_text = cx.mount(
            text("PAUSE")
                .position(Position::Absolute)
                .left(96)
                .top(256)
                .font_size(8)
                .text_color(RED),
        );
        let button_signal = signal.clone();
        cx.bind_property::<prop::TextContent>(button_text, move || {
            let blocking = button_signal.get().blocking;
            String::from(if blocking { "PAUSE" } else { "RESUME" })
        });
        let button_color = signal;
        cx.bind_property::<prop::TextColor>(button_text, move || {
            if button_color.get().blocking {
                RED.into()
            } else {
                GREEN.into()
            }
        });
    });

    root
}
