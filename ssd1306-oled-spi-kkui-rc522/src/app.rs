//! 应用描述表：首页 → IC 卡读写自绘页 / 设置菜单 / 关于页。
//!
//! 把模板的波形页换成 IC 卡页：上半屏一条 16 px 高的动画带（左边读卡器、右边卡片、
//! 中间按读/写方向流动的点），下面三行是模式与状态、UID、块内容。
//! 摇杆上下切读 / 写 / 清空模式、按确定执行一次，长按确定返回。
//! 主循环把每轮读卡结果塞进 [`VIEW`]，本页只负责画；操作请求由 [`REQ`] 传出去。

use kk_ui::{
    App, BoolBinding, CustomPageHandler, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow,
    InputAction, InputEvent, IntBinding, MenuAction, MenuItem, MenuPage, PageRoute, Phrase,
    Runtime, Shared, Texts,
    icons::{ICON_ABOUT, ICON_SETTINGS, ICON_WAVE},
};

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
    /// 读卡器。
    READER_TEXT = "RC522",
}

/// 动画每格的时长（毫秒）。
const ANIM_MS: u32 = 120;
/// 读卡器框图：左上角与尺寸。
const READER: (i16, i16, u16, u16) = (2, 2, 28, 12);
/// 读卡器的线圈圆心。
const READER_CENTER: (i16, i16) = (16, 8);
/// 卡片框图：左上角与尺寸。
const CARD: (i16, i16, u16, u16) = (94, 3, 30, 10);
/// 数据流动的起点（读卡器一侧）与终点（卡片一侧）。
const LINK: (i16, i16) = (32, 90);

/// 读卡器对卡片做的一次操作。
#[derive(Clone, Copy, PartialEq, Eq, defmt::Format)]
pub enum Mode {
    /// 读块内容。
    Read,
    /// 把上次读到的内容写回块；没读过就写一串随机值。
    Write,
    /// 清掉手里缓存的内容、清空屏上的 UID，并把块写成 16 字节 0。
    Clear,
}

/// 一次操作的结果。
#[derive(Clone, Copy, PartialEq, Eq, defmt::Format)]
pub enum OpResult {
    /// 还没跑过。
    Idle,
    /// 读成功。
    Read,
    /// 写成功。
    Written,
    /// 清空成功：缓存清了，块也写成了 0。
    Cleared,
    /// 场里没卡。
    NoCard,
    /// 有卡但认证没过。
    Auth,
    /// 卡拒绝了读写。
    Failed,
}

/// 页面要画的卡片快照，由主循环写、本页读。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CardView {
    /// 卡在场。
    pub present: bool,
    /// UID 的前 4 字节（单级防冲突，够 MIFARE Classic 1K）。
    pub uid: [u8; 4],
    /// UID 有效；清空后置 false，屏上显示成横线而不是全 0。
    pub uid_valid: bool,
    /// 块 1 的内容（读出来的，或刚写进去的）。
    pub block: [u8; 16],
    /// 手里有一份可用内容：读到过，或刚写成功。
    pub saved: bool,
    /// 上一次操作的结果。
    pub result: OpResult,
    /// 上一次失败的驱动错误名，只在日志里用；没有错误时是空串。
    pub detail: &'static str,
    /// 动画持续到这个时刻（毫秒，0 表示静止）；只有刚读写完的那一小会儿在动。
    pub anim_until: u32,
}

impl CardView {
    /// 上电初值：没有卡、没有内容。
    pub const EMPTY: Self = Self {
        present: false,
        uid: [0; 4],
        uid_valid: false,
        block: [0; 16],
        saved: false,
        result: OpResult::Idle,
        detail: "",
        anim_until: 0,
    };
}

/// 当前卡片快照。
pub static VIEW: Shared<CardView> = Shared::new(CardView::EMPTY);
/// 页面上选的模式。
pub static MODE: Shared<Mode> = Shared::new(Mode::Read);
/// 操作请求：页面按下确定键时置起，主循环跑完一轮就清掉。
pub static REQ: Shared<Option<Mode>> = Shared::new(None);

/// 自绘页的帧间状态，用来判断这一拍要不要重画。
#[derive(Clone, Copy, PartialEq, Eq)]
struct IcState {
    /// 动画帧号。
    anim: u8,
    /// 当前模式。
    mode: Mode,
    /// 上一次画过的卡片快照。
    view: CardView,
}

/// 自绘页：读卡器 + 卡片的读写动画与三行状态。
struct IcPage {
    /// 上一次画出去的状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<IcState>,
}

impl IcPage {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(IcState {
                anim: 0,
                mode: Mode::Read,
                view: CardView::EMPTY,
            }),
        }
    }
}

impl CustomPageHandler for IcPage {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        match event.action {
            InputAction::Up | InputAction::Down => {
                MODE.set(match MODE.get() {
                    Mode::Read => Mode::Write,
                    Mode::Write => Mode::Clear,
                    Mode::Clear => Mode::Read,
                });
            }
            InputAction::Ok => {
                REQ.set(Some(MODE.get()));
            }
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let view = VIEW.get();
        // 只有刚读写完的那一小会儿有动画，平时静止，也就没必要按节拍重画。
        let anim = if now < view.anim_until {
            ((now / ANIM_MS) % 3) as u8 + 1
        } else {
            0
        };
        let state = IcState {
            anim,
            mode: MODE.get(),
            view,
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
        let frame: &mut Frame<'_> = ui.frame_mut();
        let (width, height) = (frame.width(), frame.height());
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 动画带：左边读卡器 + 线圈，右边卡片 + 芯片，中间按方向流动的点。
        let (reader_x, reader_y, reader_w, reader_h) = READER;
        frame.draw_rframe(reader_x + x_offset, reader_y, reader_w, reader_h, 2);
        frame.draw_circle(READER_CENTER.0 + x_offset, READER_CENTER.1, 3);
        let (card_x, card_y, card_w, card_h) = CARD;
        frame.draw_rframe(card_x + x_offset, card_y, card_w, card_h, 2);
        if state.view.present {
            // 卡在场就在卡上画芯片；涟漪和流动的点只在刚读写完那一小会儿出现。
            frame.draw_box(card_x + 3 + x_offset, card_y + 3, 4, 4);
            if state.anim != 0 {
                let step = (state.anim - 1) % 3;
                let radius = 5 + step as u16;
                frame.draw_circle(READER_CENTER.0 + x_offset, READER_CENTER.1, radius);
                for offset in 0..3i16 {
                    let phase = (step as i16 + offset * 3) % 9;
                    let x = match state.mode {
                        Mode::Read => LINK.1 - phase * 6,
                        Mode::Write | Mode::Clear => LINK.0 + phase * 6,
                    };
                    frame.draw_pixel(x + x_offset, READER_CENTER.1 - 1);
                    frame.draw_pixel(x + x_offset, READER_CENTER.1 + 1);
                }
            }
        }

        // 第二行：模式 + 状态。
        let mode_text = match state.mode {
            Mode::Read => "READ",
            Mode::Write => "WRITE",
            Mode::Clear => "CLEAR",
        };
        frame.draw_text(2 + x_offset, 16, mode_text);
        let status = status_text(&state.view);
        let status_x = width - frame.text_width(status) as i16 - 2;
        frame.draw_text(status_x + x_offset, 16, status);

        // 第三行：UID，清空后显示成横线。
        let mut uid = [0u8; 8];
        frame.draw_text(2 + x_offset, 32, "UID");
        if state.view.uid_valid {
            frame.draw_text(34 + x_offset, 32, hex(&mut uid, &state.view.uid));
        } else {
            frame.draw_text(34 + x_offset, 32, "--------");
        }

        // 第四行：块内容的 ASCII 视图，可打印面积满一行 16 字节。
        let mut text = [0u8; 16];
        frame.draw_text(x_offset, 48, ascii(&mut text, &state.view.block));
        frame.reset_clip();
    }
}

/// 状态词：没卡优先报 `NO CARD`，卡在位时才看上一次操作的结果。
fn status_text(view: &CardView) -> &'static str {
    if !view.present {
        return "NO CARD";
    }
    match view.result {
        OpResult::Read => "READ OK",
        OpResult::Written => "WROTE",
        OpResult::Cleared => "CLEARED",
        OpResult::Auth => "AUTH FAIL",
        OpResult::Failed => "FAIL",
        OpResult::Idle | OpResult::NoCard => "CARD",
    }
}

/// 把 4 字节写成 8 位十六进制。
fn hex<'a>(buf: &'a mut [u8; 8], bytes: &[u8; 4]) -> &'a str {
    const DIGITS: [u8; 16] = *b"0123456789ABCDEF";
    for (index, byte) in bytes.iter().enumerate() {
        buf[index * 2] = DIGITS[(byte >> 4) as usize];
        buf[index * 2 + 1] = DIGITS[(byte & 0x0F) as usize];
    }
    core::str::from_utf8(buf).unwrap_or("?")
}

/// 16 字节的 ASCII 视图，不可打印字符显示成 `.`。
fn ascii<'a>(buf: &'a mut [u8; 16], bytes: &[u8; 16]) -> &'a str {
    for (slot, byte) in buf.iter_mut().zip(bytes) {
        *slot = if byte.is_ascii_graphic() || *byte == b' ' {
            *byte
        } else {
            b'.'
        };
    }
    core::str::from_utf8(buf).unwrap_or("?")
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
/// 页面：IC 卡。
pub static ROUTE_IC: PageRoute = PageRoute::Custom(&IC_PAGE);
/// IC 卡页实例。
static IC_PAGE: IcPage = IcPage::new();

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

/// 首页入口；第一项是默认选中项，所以 IC 卡页放最前。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("IC Card", "IC 卡"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_IC,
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
        name: Phrase::new("Reader", "读卡器"),
        value: &READER_TEXT,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_IC],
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

/// IC 卡页在 [`APP.routes`] 里的下标 + 1，用来判断当前是不是在读卡页。
pub const IC_SLOT: u8 = 4;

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
