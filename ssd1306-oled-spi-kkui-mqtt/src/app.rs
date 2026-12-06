//! 首页 → MQTT 自绘页 / 关于页。
//!
//! MQTT 页只是观察窗：网络任务在 `mqtt.rs`，它把链路状态、最近一条消息和收发计数写进
//! 下面的 [`Shared`] 单元，页面每拍比对快照，变了才重绘。确定键短按发布一条 `c6/button`，
//! 长按确定（`InputAction::Back`）退回首页。

use core::fmt::Write;

use heapless::String;
use kk_ui::{
    App, CustomPageHandler, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow, InputAction,
    InputEvent, PageRoute, Phrase, Runtime, Shared, Texts,
    icons::{ICON_ABOUT, ICON_MONITOR},
};

use crate::mqtt;

/// 屏上一行消息的字节容量。
const LINE_LEN: usize = 32;
/// MQTT 页每行的像素高度：全局字体 16 px，64 px 正好四行。
const ROW_HEIGHT: i16 = 16;

/// 订阅的下行主题：`mqtt-desktop -p` 默认发这里。
pub const INBOX_TOPIC: &str = "c6/inbox";
/// 每 5 秒的遥测主题。
pub const TELEMETRY_TOPIC: &str = "c6/telemetry";
/// 摇杆确定键触发的主题。
pub const BUTTON_TOPIC: &str = "c6/button";

/// MQTT 链路状态。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// 没连上 broker（WiFi 未就绪、TCP 失败或会话断了）。
    Down,
    /// TCP 已连、CONNACK 已回、订阅已发。
    Up,
}

/// 一条消息：定长字节 + 有效长度，按 UTF-8 边界截断。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// 内容字节，未用部分补 0。
    bytes: [u8; LINE_LEN],
    /// 有效字节数。
    len: u8,
}

impl Line {
    /// 空消息。
    pub const EMPTY: Self = Self {
        bytes: [0; LINE_LEN],
        len: 0,
    };

    /// 截断到 [`LINE_LEN`]；末尾不完整的 UTF-8 序列直接丢掉，避免画出半个汉字。
    pub fn from_bytes(source: &[u8]) -> Self {
        let mut bytes = [0u8; LINE_LEN];
        let take = source.len().min(LINE_LEN);
        bytes[..take].copy_from_slice(&source[..take]);
        let mut len = take;
        while len > 0 && core::str::from_utf8(&bytes[..len]).is_err() {
            len -= 1;
        }
        Self {
            bytes,
            len: len as u8,
        }
    }

    /// 有效内容（一定是合法 UTF-8）。
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

kk_ui::shared! {
    /// 链路状态。
    LINK: Link = Link::Down,
    /// DHCP 拿到的本机 IPv4。
    LOCAL_IP: [u8; 4] = [0, 0, 0, 0],
    /// 最近一条收到的消息。
    INBOX: Line = Line::EMPTY,
    /// `[已发布, 已收到]` 条数。
    COUNTS: [u32; 2] = [0, 0],
    /// 确定键按下次数；MQTT 任务看到它变了就发一条。
    BUTTONS: u32 = 0,
}

/// 页面的重绘判据。
#[derive(Clone, Copy, PartialEq, Eq)]
struct Snapshot {
    /// 链路状态。
    link: Link,
    /// 最近一条消息。
    inbox: Line,
    /// 收发计数。
    counts: [u32; 2],
}

/// 自绘页：四行状态（链路 / broker / 消息 / 收发计数）。
struct MqttView {
    /// 上一次画过的快照。
    last: Shared<Snapshot>,
}

impl MqttView {
    /// 初始快照与静态单元一致，开机第一拍就会画一次。
    const fn new() -> Self {
        Self {
            last: Shared::new(Snapshot {
                link: Link::Down,
                inbox: Line::EMPTY,
                counts: [0, 0],
            }),
        }
    }
}

impl CustomPageHandler for MqttView {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        match event.action {
            InputAction::Ok => BUTTONS.set(BUTTONS.get().wrapping_add(1)),
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let snapshot = Snapshot {
            link: LINK.get(),
            inbox: INBOX.get(),
            counts: COUNTS.get(),
        };
        if snapshot == self.last.get() {
            return false;
        }
        self.last.set(snapshot);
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
        let link = LINK.get();
        let inbox = INBOX.get();
        let counts = COUNTS.get();
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        let status = match link {
            Link::Up => "MQTT UP",
            Link::Down => "MQTT DOWN",
        };
        frame.draw_text(2 + x_offset, 0, status);

        // broker 地址排第二行：连不上时先看这里对不对。
        let mut broker: String<24> = String::new();
        let _ = write!(broker, "{}", mqtt::BROKER_IP);
        frame.draw_text(2 + x_offset, ROW_HEIGHT, broker.as_str());

        frame.draw_text(2 + x_offset, ROW_HEIGHT * 2, inbox.as_str());

        let mut counters: String<24> = String::new();
        let _ = write!(counters, "TX {} RX {}", counts[0], counts[1]);
        frame.draw_text(2 + x_offset, ROW_HEIGHT * 3, counters.as_str());
        frame.reset_clip();
    }
}

/// 页面：首页。
pub static ROUTE_HOME: PageRoute = PageRoute::Home(&HomePage { items: &HOME_ITEMS });
/// 页面：MQTT 状态。
static ROUTE_MQTT: PageRoute = PageRoute::Custom(&MQTT_VIEW);
/// 页面：关于。
static ROUTE_ABOUT: PageRoute = PageRoute::Info(&InfoPage {
    title: Phrase::new("About", "关于"),
    rows: &ABOUT_ROWS,
});
/// MQTT 页实例。
static MQTT_VIEW: MqttView = MqttView::new();

/// 首页入口。
static HOME_ITEMS: [HomeItem; 2] = [
    HomeItem {
        label: Phrase::new("MQTT", "MQTT"),
        icon: HomeIcon::Static(ICON_MONITOR),
        target: &ROUTE_MQTT,
    },
    HomeItem {
        label: Phrase::new("About", "关于"),
        icon: HomeIcon::Static(ICON_ABOUT),
        target: &ROUTE_ABOUT,
    },
];

kk_ui::texts! {
    /// 显示屏型号。
    SCREEN_TEXT = "128x64",
    /// 客户端库。
    CLIENT_TEXT = "minimq",
    /// 固件版本。
    VERSION_TEXT = "0.1.0",
}

/// 关于页行表。
static ABOUT_ROWS: [InfoRow; 3] = [
    InfoRow {
        name: Phrase::new("Display", "显示屏"),
        value: &SCREEN_TEXT,
    },
    InfoRow {
        name: Phrase::new("Client", "客户端"),
        value: &CLIENT_TEXT,
    },
    InfoRow {
        name: Phrase::new("Version", "版本"),
        value: &VERSION_TEXT,
    },
];

/// 整个应用描述表。
pub static APP: App = App {
    root_page: &ROUTE_HOME,
    routes: &[&ROUTE_HOME, &ROUTE_MQTT, &ROUTE_ABOUT],
    int_bindings: &[],
    bool_bindings: &[],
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
