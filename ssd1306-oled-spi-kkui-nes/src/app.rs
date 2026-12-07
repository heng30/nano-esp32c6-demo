//! 应用描述表：首页 → 设置菜单 / 关于页 / NES 自绘页。
//!
//! NES 页只负责把主循环压好的 1 bit 画布贴到屏上：模拟器本体在 `nes.rs`，
//! 由 `main` 在停在 NES 页时逐帧推进，结果写进 [`nes::FRAME`]，页面靠帧号判重画。

use kk_ui::{
    App, BoolBinding, CustomPageHandler, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow,
    InputEvent, IntBinding, MenuAction, MenuItem, MenuPage, PageRoute, Phrase, Runtime, Shared,
    Texts,
    icons::{ICON_ABOUT, ICON_MONITOR, ICON_SETTINGS},
};

use crate::nes;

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
    /// 内置的测试游戏。
    ROM_TEXT = "Sliding Blaster",
    /// 输入设备。
    INPUT_TEXT = ("Joystick", "摇杆"),
}

/// 按住确定键多久算「退出游戏」（毫秒）；比 START 的阈值长得多。
pub const EXIT_HOLD_MS: u32 = 2500;

/// 主循环写进来的「确定键已按住的时长」，0 表示没按。
pub static HOLD_MS: Shared<u32> = Shared::new(0);

/// 自绘页状态：上一次画出来的帧号，没变就不重画。
struct NesPage {
    /// 已显示帧号。
    shown: Shared<u32>,
}

impl NesPage {
    /// 初始状态：一帧都没画过。
    const fn new() -> Self {
        Self {
            shown: Shared::new(u32::MAX),
        }
    }
}

impl CustomPageHandler for NesPage {
    fn on_enter(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute) {
        self.shown.set(u32::MAX);
    }

    fn on_input(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, event: InputEvent) {
        // 确定键在游戏页里是 A 键与 START，kk-ui 的长按返回这里不认，
        // 退出改由 [`EXIT_HOLD_MS`] 自己判定（按住更久）。
        let _ = event;
    }

    fn on_tick(&self, ui: &mut Runtime<'_>, _page: &'static PageRoute, _now: u32) -> bool {
        if HOLD_MS.get() >= EXIT_HOLD_MS {
            HOLD_MS.set(0);
            ui.custom_request_close();
            return true;
        }
        let seq = nes::FRAME.get().seq;
        if seq == self.shown.get() {
            return false;
        }
        self.shown.set(seq);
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
        let snapshot = nes::FRAME.get();
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height() as u16;
        frame.set_clip(clip_x, 0, clip_width, height);
        // 画布就是整屏 128×64，转场时按 x_offset 平移。
        kk_ui::draw_xbm(
            frame,
            x_offset,
            0,
            nes::WIDTH as u16,
            nes::HEIGHT as u16,
            &snapshot.bits,
        );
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
/// 页面：NES。
static ROUTE_NES: PageRoute = PageRoute::Custom(&NES_PAGE);
/// NES 页实例。
static NES_PAGE: NesPage = NesPage::new();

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

/// 首页入口：NES 排第一，开机光标默认停在它上面。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("NES", "NES"),
        icon: HomeIcon::Static(ICON_MONITOR),
        target: &ROUTE_NES,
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
        name: Phrase::new("Game", "游戏"),
        value: &ROM_TEXT,
    },
    InfoRow {
        name: Phrase::new("UI", "界面库"),
        value: &DRIVER_TEXT,
    },
    InfoRow {
        name: Phrase::new("Input", "输入"),
        value: &INPUT_TEXT,
    },
];

/// 整个应用描述表。
pub static APP: App = App {
    root_page: &ROUTE_HOME,
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_NES],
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

/// 是否停在 NES 页；主循环只在这页推进模拟器，翻菜单时游戏暂停。
pub fn on_nes_page(page: Option<&'static PageRoute>) -> bool {
    page.is_some_and(|page| core::ptr::eq(page, &ROUTE_NES))
}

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
