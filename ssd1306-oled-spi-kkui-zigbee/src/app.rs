//! 应用描述表：首页 → 设置菜单 / 关于页 / 自绘 ZigBee 页。
//!
//! 与 `ssd1306-oled-spi-kkui-template` 同构，只把「波形」页换成 ZigBee 状态卡：
//! 卡片读的是 [`VIEW`]，由 `zigbee.rs` 每收到一帧/每入网一个设备就改一格。

use core::fmt::Write as _;

use kk_ui::{
    App, BoolBinding, CustomPageHandler, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow,
    InputAction, InputEvent, IntBinding, MenuAction, MenuItem, MenuPage, PageRoute, Phrase,
    Runtime, Shared, Texts,
    icons::{ICON_ABOUT, ICON_MONITOR, ICON_SETTINGS},
};

use crate::zigbee::View;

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
    /// 协议栈。
    STACK_TEXT = "panweave",
    /// 模板版本。
    VERSION_TEXT = "0.1.0",
    /// 输入设备。
    INPUT_TEXT = ("Joystick", "摇杆"),
}

/// 协调器状态卡的唯一真源，板端 ZigBee 任务写、页面读。
pub static VIEW: Shared<View> = Shared::new(View::new());

/// 自绘页：四行状态卡。
struct ZigBeeCard {
    /// 上一帧画过的快照，只用来判断要不要重画。
    shown: Shared<View>,
}

impl ZigBeeCard {
    const fn new() -> Self {
        Self {
            shown: Shared::new(View::new()),
        }
    }
}

impl CustomPageHandler for ZigBeeCard {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let view = VIEW.get();
        if self.shown.get().seq == view.seq {
            return false;
        }
        self.shown.set(view);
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
        let view = VIEW.get();
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        let mut first = heapless::String::<16>::new();
        let mut second = heapless::String::<16>::new();
        let mut third = heapless::String::<16>::new();
        let mut fourth = heapless::String::<16>::new();
        if view.formed {
            let _ = write!(first, "OPEN PAN 0x{:04X}", view.pan);
        } else {
            let _ = write!(first, "FORMING");
        }
        let _ = write!(second, "ch{:02} addr 0x{:04X}", view.channel, view.short);
        let _ = write!(third, "kid{} last 0x{:04X}", view.kids, view.last);
        let _ = write!(fourth, "t{} r{} c{}", view.tx, view.rx, view.counter);

        for (row, text) in [&first, &second, &third, &fourth].iter().enumerate() {
            frame.draw_text(2 + x_offset, row as i16 * 16, text);
        }
        frame.reset_clip();
    }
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
/// 页面：ZigBee 状态卡。
static ROUTE_ZIGBEE: PageRoute = PageRoute::Custom(&ZIGBEE_CARD);
/// 状态卡实例。
static ZIGBEE_CARD: ZigBeeCard = ZigBeeCard::new();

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

/// 首页入口。kk-ui 没有「设置默认选中」的接口，默认选中的就是第 0 项，
/// 所以 ZigBee 页排在第一位。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("ZigBee", "ZigBee"),
        icon: HomeIcon::Static(ICON_MONITOR),
        target: &ROUTE_ZIGBEE,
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
static ABOUT_ROWS: [InfoRow; 4] = [
    InfoRow {
        name: Phrase::new("Display", "显示屏"),
        value: &SCREEN_TEXT,
    },
    InfoRow {
        name: Phrase::new("Stack", "协议栈"),
        value: &STACK_TEXT,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_ZIGBEE],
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
