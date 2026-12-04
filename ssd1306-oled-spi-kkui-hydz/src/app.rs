//! 应用描述表：首页 → 蜂鸣页 / 设置菜单 / 关于页。
//!
//! 蜂鸣页把模板里的波形页换掉了：停在蜂鸣页且处于播放状态时，主循环按 [`tone_on`]
//! 的节拍开关有源蜂鸣器，同时把「这一拍响不响」写进 [`BUZZ_ON`]，
//! 页面 `on_tick` 发现状态变了就重画，所以屏上的喇叭与声波跟声音同步；
//! 摇杆确定键切播放 / 暂停（进页面默认停、不自动响），长按确定（= 返回）退回首页。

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
    /// 这一拍是否真的在响；主循环写，蜂鸣页读。
    BUZZ_ON: bool = false,
    /// 蜂鸣页是否处于播放状态；默认停，进页重定清，确定键翻转，主循环读。
    BUZZ_PLAYING: bool = false,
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
}

/// 蜂鸣页在 [`APP::routes`] 里的下标 + 1。
pub const BUZZ_SLOT: u8 = 4;
/// 一个响/停周期里响多久（毫秒）。
const TONE_ON_MS: u32 = 140;
/// 一个响/停周期里停多久（毫秒）。
const TONE_GAP_MS: u32 = 70;

/// 按累计播放时间算这一拍该不该响：响 [`TONE_ON_MS`]、停 [`TONE_GAP_MS`]，循环。
pub fn tone_on(progress: u32) -> bool {
    progress % (TONE_ON_MS + TONE_GAP_MS) < TONE_ON_MS
}

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct BuzzState {
    /// 上一次画出来的播放状态。
    playing: bool,
    /// 上一次画出来的响/停。
    on: bool,
}

/// 自绘页：喇叭与声波随蜂鸣器开合，确定键切播放 / 暂停。
struct Buzz {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<BuzzState>,
}

impl Buzz {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(BuzzState {
                playing: false,
                on: false,
            }),
        }
    }
}

impl CustomPageHandler for Buzz {
    fn on_enter(&self, _ui: &mut Runtime, _page: &'static PageRoute) {
        BUZZ_PLAYING.set(false);
    }

    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        match event.action {
            InputAction::Ok => BUZZ_PLAYING.set(!BUZZ_PLAYING.get()),
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let mut state = self.state.get();
        let (playing, on) = (BUZZ_PLAYING.get(), BUZZ_ON.get());
        if state.playing == playing && state.on == on {
            return false;
        }
        state.playing = playing;
        state.on = on;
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
        let (playing, on) = (BUZZ_PLAYING.get(), BUZZ_ON.get());
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);
        let left = x_offset;

        // 喇叭：响的时候壳体变实心。
        if on {
            frame.draw_box(40 + left, 26, 10, 12);
        } else {
            frame.draw_frame(40 + left, 26, 10, 12);
        }
        frame.draw_line(50 + left, 26, 66 + left, 16);
        frame.draw_line(50 + left, 37, 66 + left, 47);
        frame.draw_vline(66 + left, 16, 32);

        // 响的时候右侧冒一对声波；暂停时换成两条竖杠。
        if !playing {
            frame.draw_box(74 + left, 24, 4, 16);
            frame.draw_box(82 + left, 24, 4, 16);
        } else if on {
            for (x, half) in [(72, 8), (80, 11)] {
                frame.draw_line(x + left, 32 - half, x + 3 + left, 32);
                frame.draw_line(x + 3 + left, 32, x + left, 32 + half);
            }
        }

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        frame.draw_text(2 + left, 0, "BUZZ");
        frame.draw_text(2 + left, 48, if playing { "PLAYING" } else { "PAUSED" });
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
/// 页面：蜂鸣。
static ROUTE_BUZZ: PageRoute = PageRoute::Custom(&BUZZ);
/// 蜂鸣页实例。
static BUZZ: Buzz = Buzz::new();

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

/// 首页入口。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("Settings", "设置"),
        icon: HomeIcon::Static(ICON_SETTINGS),
        target: &ROUTE_SETTINGS,
    },
    HomeItem {
        label: Phrase::new("Buzz", "蜂鸣"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_BUZZ,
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
        name: Phrase::new("UI", "界面库"),
        value: &DRIVER_TEXT,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_BUZZ],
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
