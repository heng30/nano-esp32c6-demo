//! 应用描述表：首页 → 红外收发自绘页 / 设置菜单 / 关于页。
//!
//! 红外页把模板里的波形页换掉了：上半屏左右两栏分别画发送端与接收端的涟漪动画，
//! 状态行是当前阶段或选中的预设标签，下半屏两行是发出去和收回来的
//! `地址/命令` 十六进制。摇杆上下换预设、按确定发出、长按确定返回。
//! 加页面就往这里加条目：一个 `PageRoute` 静态 + 表项，再把路由登记进
//! [`App::routes`] 供初始化校验。

use defmt::info;
use kk_ui::{
    App, BoolBinding, CustomPageHandler, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow,
    InputAction, InputEvent, IntBinding, MenuAction, MenuItem, MenuPage, PageRoute, Phrase,
    Runtime, Shared, Texts, cos_q12,
    icons::{ICON_ABOUT, ICON_SETTINGS, ICON_WAVE},
    sin_q12,
};

use crate::nec::{self, PRESETS, Phase, View};

kk_ui::event_ids! {
    /// 事件：亮度被改。
    EVENT_BRIGHTNESS_CHANGED,
    /// 事件：开关被翻。
    EVENT_SWITCH_CHANGED,
}

kk_ui::shared! {
    /// 屏幕亮度百分比。
    BRIGHTNESS: i32 = 80,
    /// 演示开关。
    DEMO_SWITCH: bool = true,
}

kk_ui::texts! {
    /// 显示屏型号。
    SCREEN_TEXT = "128x64",
    /// UI 库名。
    DRIVER_TEXT = "kk-ui-rs",
    /// 模板版本。
    VERSION_TEXT = "0.1.0",
    /// 输入设备。
    INPUT_TEXT = ("Joystick", "摇杆"),
    /// 链路。
    LINK_TEXT = "NEC 38kHz",
}

/// 动画每格的时长（毫秒）。
const ANIM_MS: u32 = 110;
/// 发送端（左栏）涟漪的圆心。
const TX_CENTER: (i16, i16) = (12, 15);
/// 接收端（右栏）涟漪的圆心。
const RX_CENTER: (i16, i16) = (115, 15);
/// 三圈涟漪的半径。
const RADII: [i16; 3] = [5, 10, 15];
/// 发送端半圆弧的角度区间（朝右）。
const TX_ARC: (i32, i32) = (-60, 60);
/// 接收端半圆弧的角度区间（朝左）。
const RX_ARC: (i32, i32) = (120, 240);
/// `地址/命令` 十六进制文本的缓冲长度，实际只用前 5 字节。
const HEX_LEN: usize = 8;

/// 自绘页的帧间状态，用来判断这一拍要不要重画。
#[derive(Clone, Copy, PartialEq, Eq)]
struct IrState {
    /// 动画帧号，只在传输进行时递增。
    anim: u16,
    /// 上一次画过的链路快照。
    view: View,
    /// 选中的预设下标，摇杆上下改。
    pick: u8,
}

/// 自绘页：左右两栏的收发动画 + 发送/接收文本。
struct IrPage {
    /// 上一次画出去的状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<IrState>,
    /// 摇杆刚选中的预设下标。必须与 `state` 分开：`on_tick` 比的是「画过的」与「要画的」，
    /// 输入直接改 `state` 会让比较永远相等，页面再也不重画。
    pick: Shared<u8>,
}

impl IrPage {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(IrState {
                anim: 0,
                view: View::idle(),
                pick: 0,
            }),
            pick: Shared::new(0),
        }
    }

    /// 摇杆上下换预设，首尾相接。
    fn step(&self, delta: i8) {
        let count = PRESETS.len() as i8;
        let pick = (self.pick.get() as i8 + delta).rem_euclid(count) as u8;
        self.pick.set(pick);
        // TEMP: 确认摇杆上下真的改了选中项。
        info!("pick={} {}", pick, PRESETS[pick as usize].label);
    }
}

impl CustomPageHandler for IrPage {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        // TEMP: 确认摇杆方向键有没有到自绘页。
        info!(
            "input {}",
            match event.action {
                InputAction::Up => "up",
                InputAction::Down => "down",
                InputAction::Left => "left",
                InputAction::Right => "right",
                InputAction::Ok => "ok",
                InputAction::Back => "back",
            }
        );
        match event.action {
            InputAction::Up => self.step(1),
            InputAction::Down => self.step(-1),
            InputAction::Ok => {
                let preset = &PRESETS[self.pick.get() as usize];
                nec::send(preset.address, preset.command);
            }
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let view = nec::VIEW.get();
        let anim = if view.phase == Phase::Active {
            (now / ANIM_MS) as u16
        } else {
            0
        };
        let state = IrState {
            anim,
            view,
            pick: self.pick.get(),
        };
        if state == self.state.get() {
            return false;
        }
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
        let (tx_cx, tx_cy) = (TX_CENTER.0 + x_offset, TX_CENTER.1);
        let (rx_cx, rx_cy) = (RX_CENTER.0 + x_offset, RX_CENTER.1);
        let frame: &mut Frame<'_> = ui.frame_mut();
        let (width, height) = (frame.width(), frame.height());
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 上半屏动画、下半屏两行文本。
        frame.draw_hline(0, 31, width as u16);
        frame.draw_disc(tx_cx, tx_cy, 3);
        frame.draw_disc(rx_cx, rx_cy, 3);

        let step = (state.anim % 3) as usize;
        match state.view.phase {
            // 左边一圈圈把载波推出去，右边一圈圈收进来。
            Phase::Active => {
                arc(frame, tx_cx, tx_cy, RADII[step], TX_ARC);
                arc(frame, rx_cx, rx_cy, RADII[2 - step], RX_ARC);
            }
            Phase::Done => {
                for radius in RADII {
                    arc(frame, tx_cx, tx_cy, radius, TX_ARC);
                    arc(frame, rx_cx, rx_cy, radius, RX_ARC);
                }
            }
            Phase::Idle | Phase::Failed => {}
        }

        // 状态行只显示阶段。
        let status = match state.view.phase {
            Phase::Idle => "READY",
            Phase::Active => "SENDING",
            Phase::Done => "OK",
            Phase::Failed => "NO LINK",
        };
        let status_x = (width - frame.text_width(status) as i16) / 2;
        frame.draw_text(status_x + x_offset, 14, status);

        // TX 行永远是「下一次按确定会发的那一帧」，摇杆一动这里就跟着变；回环结果单独一行。
        let preset = &PRESETS[state.pick as usize];
        let mut buf = [0u8; HEX_LEN];
        frame.draw_text(2 + x_offset, 32, "TX");
        frame.draw_text(
            22 + x_offset,
            32,
            hex_pair(&mut buf, (preset.address, preset.command)),
        );
        frame.draw_text(70 + x_offset, 32, preset.label);
        if state.view.phase != Phase::Idle {
            frame.draw_text(2 + x_offset, 48, "RX");
            frame.draw_text(22 + x_offset, 48, hex_pair(&mut buf, state.view.recv));
        }
        frame.reset_clip();
    }
}

/// 一圈以 `(cx, cy)` 为心、`deg0..=deg1` 为角度区间的圆弧（角度是度）。
fn arc(frame: &mut Frame<'_>, cx: i16, cy: i16, radius: i16, (deg0, deg1): (i32, i32)) {
    let mut deg = deg0;
    while deg <= deg1 {
        let angle = deg << 8;
        let x = (cos_q12(angle) * radius as i32) >> 12;
        let y = (sin_q12(angle) * radius as i32) >> 12;
        frame.draw_pixel(cx + x as i16, cy + y as i16);
        deg += 5;
    }
}

/// 把（地址, 命令）写成 `AA/CC`，借用调用方的缓冲区。
fn hex_pair(buf: &mut [u8; HEX_LEN], (address, command): (u8, u8)) -> &str {
    const DIGITS: [u8; 16] = *b"0123456789ABCDEF";
    buf[0] = DIGITS[(address >> 4) as usize];
    buf[1] = DIGITS[(address & 0x0F) as usize];
    buf[2] = b'/';
    buf[3] = DIGITS[(command >> 4) as usize];
    buf[4] = DIGITS[(command & 0x0F) as usize];
    core::str::from_utf8(&buf[..5]).unwrap_or("?")
}

/// 页面：首页。
pub static ROUTE_HOME: PageRoute = PageRoute::Home(&HomePage { items: &HOME_ITEMS });
/// 页面：设置。
static ROUTE_SETTINGS: PageRoute = PageRoute::Menu(&MenuPage {
    title: Phrase::new("Settings", "设置"),
    items: &SETTINGS_ITEMS,
    states: None,
});
/// 页面：关于。
static ROUTE_ABOUT: PageRoute = PageRoute::Info(&InfoPage {
    title: Phrase::new("About", "关于"),
    rows: &ABOUT_ROWS,
});
/// 页面：红外收发。
static ROUTE_IR: PageRoute = PageRoute::Custom(&IR_PAGE);
/// 红外页实例。
static IR_PAGE: IrPage = IrPage::new();

/// 整数编辑器绑定：屏幕亮度。
static INT_BRIGHTNESS: IntBinding = IntBinding {
    title: Phrase::new("Brightness", "屏幕亮度"),
    value: &BRIGHTNESS,
    minimum: 10,
    maximum: 100,
    step: 5,
    unit: "%",
    changed_event: EVENT_BRIGHTNESS_CHANGED,
};

/// 开关编辑器绑定：演示开关。
static BOOL_SWITCH: BoolBinding = BoolBinding {
    title: Phrase::new("Switch", "开关"),
    value: &DEMO_SWITCH,
    changed_event: EVENT_SWITCH_CHANGED,
};

/// 首页入口；第一项就是默认选中项，所以红外页放最前。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("IR", "红外"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_IR,
    },
    HomeItem {
        label: Phrase::new("Settings", "设置"),
        icon: HomeIcon::Static(ICON_SETTINGS),
        target: &ROUTE_SETTINGS,
    },
    HomeItem {
        label: Phrase::new("About", "关于"),
        icon: HomeIcon::Static(ICON_ABOUT),
        target: &ROUTE_ABOUT,
    },
];

/// 设置页条目。
static SETTINGS_ITEMS: [MenuItem; 2] = [
    MenuItem {
        label: Phrase::new("Brightness", "屏幕亮度"),
        action: MenuAction::Int(&INT_BRIGHTNESS),
    },
    MenuItem {
        label: Phrase::new("Switch", "开关"),
        action: MenuAction::Bool(&BOOL_SWITCH),
    },
];

/// 关于页行表。
static ABOUT_ROWS: [InfoRow; 5] = [
    InfoRow {
        name: Phrase::new("Display", "显示屏"),
        value: &SCREEN_TEXT,
    },
    InfoRow {
        name: Phrase::new("UI", "界面库"),
        value: &DRIVER_TEXT,
    },
    InfoRow {
        name: Phrase::new("Link", "链路"),
        value: &LINK_TEXT,
    },
    InfoRow {
        name: Phrase::new("Version", "版本"),
        value: &VERSION_TEXT,
    },
    InfoRow {
        name: Phrase::new("Input", "输入"),
        value: &INPUT_TEXT,
    },
];

/// 整个应用描述表。
pub static APP: App = App {
    root_page: &ROUTE_HOME,
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_IR],
    int_bindings: &[&INT_BRIGHTNESS],
    bool_bindings: &[&BOOL_SWITCH],
    line_inputs: &[],
    confirm_descs: &[],
    texts: Texts {
        return_text: Phrase::new("Back", "返回"),
        cancel_text: Phrase::new("Cancel", "取消"),
        confirm_text: Phrase::new("OK", "确定"),
        on_text: Phrase::new("On", "开"),
        off_text: Phrase::new("Off", "关"),
        message_title: Phrase::new("Message", "提示"),
    },
};

/// 当前页面在 [`APP.routes`] 里的下标 + 1，`0` 表示尚未初始化；路由句柄本身给不了 defmt。
pub fn page_slot(page: Option<&'static PageRoute>) -> u8 {
    let Some(page) = page else { return 0 };
    match APP
        .routes
        .iter()
        .position(|route| core::ptr::eq(*route, page))
    {
        Some(index) => index as u8 + 1,
        None => 0,
    }
}
