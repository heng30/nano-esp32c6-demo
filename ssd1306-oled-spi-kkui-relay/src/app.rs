//! 应用描述表：首页 → 继电器页 / 设置菜单 / 关于页。
//!
//! 继电器页把模板里的波形页换掉了：左边是线圈，右边是 COM 触点摆到常开（NO）或
//! 常闭（NC）。摇杆确定键翻转 [`RELAY_ON`]，主循环据此拉低 / 拉高 IN 脚，
//! 页面 `on_tick` 按 `pos` 逐步摆动衔铁，所以屏上的触点和继电器吸合同步；
//! 长按确定（= 返回）退回首页，**离开页面不会断开继电器**（它是锁存输出）。

use kk_ui::{
    App, BoolBinding, CustomPageHandler, DrawMode, Frame, HomeIcon, HomeItem, HomePage, InfoPage,
    InfoRow, InputAction, InputEvent, IntBinding, MenuAction, MenuItem, MenuPage, PageRoute,
    Phrase, Runtime, Shared, Texts,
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
    /// 继电器吸合（COM-NO 通）；确定键翻转，主循环读。
    RELAY_ON: bool = false,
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

/// 衔铁摆动总步数；每拍走一步，8 拍 × 5 ms 约 40 ms 的吸合动画。
pub const SWING_STEPS: i16 = 8;
/// 常闭（释放态）触点的 y 坐标。
const ARM_NC_Y: i16 = 42;
/// 常开（吸合态）触点的 y 坐标。
const ARM_NO_Y: i16 = 22;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct RelayState {
    /// 上一次画出来的吸合状态。
    on: bool,
    /// 衔铁当前步数，`0` = 停在常闭侧，[`SWING_STEPS`] = 停在常开侧。
    pos: i16,
}

/// 自绘页：线圈 + 触点随继电器吸合摆动。
struct Relay {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<RelayState>,
}

impl Relay {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(RelayState { on: false, pos: 0 }),
        }
    }
}

impl CustomPageHandler for Relay {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        match event.action {
            InputAction::Ok => RELAY_ON.set(!RELAY_ON.get()),
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let on = RELAY_ON.get();
        let target = if on { SWING_STEPS } else { 0 };
        let mut state = self.state.get();
        let pos = match target.cmp(&state.pos) {
            core::cmp::Ordering::Greater => state.pos + 1,
            core::cmp::Ordering::Less => state.pos - 1,
            core::cmp::Ordering::Equal => state.pos,
        };
        if state.on == on && state.pos == pos {
            return false;
        }
        state.on = on;
        state.pos = pos;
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
        let on = RELAY_ON.get();
        let frame: &mut Frame<'_> = ui.frame_mut();
        frame.set_clip(clip_x, 0, clip_width, frame.height() as u16);
        let left = x_offset;

        // 线圈：吸合时整块反白（实心 + 抠掉绕组线），释放时只留边框。
        let (cx, cy, cw, ch) = (4 + left, 20, 22, 26);
        if on {
            frame.draw_box(cx, cy, cw, ch);
            frame.set_draw_mode(DrawMode::Clear);
        } else {
            frame.draw_frame(cx, cy, cw, ch);
        }
        for y in [cy + 6, cy + 10, cy + 14, cy + 18] {
            frame.draw_hline(cx + 3, y, cw - 6);
        }
        frame.set_draw_mode(DrawMode::Set);

        // 线圈 → COM 引线。
        frame.draw_hline(cx + cw as i16, 32, 12);
        frame.draw_box(cx + cw as i16 + 12, 30, 5, 5);

        // 衔铁：按步数在常开 / 常闭两点间插值。
        let tip = ARM_NC_Y - (ARM_NC_Y - ARM_NO_Y) * state.pos / SWING_STEPS;
        let pivot = cx + cw as i16 + 15;
        frame.draw_line(pivot, 32, pivot + 50, tip);
        frame.draw_box(pivot + 50, tip - 2, 5, 5);

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        frame.draw_text(2 + left, 0, "RELAY");
        frame.draw_text(66 + left, 0, if on { "IN=LOW" } else { "IN=HIGH" });
        frame.draw_text(2 + left, 48, if on { "COM-NO" } else { "COM-NC" });
        frame.draw_text(102 + left, 48, if on { "ON" } else { "OFF" });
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
/// 页面：继电器。
static ROUTE_RELAY: PageRoute = PageRoute::Custom(&RELAY);
/// 继电器页实例。
static RELAY: Relay = Relay::new();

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

/// 首页入口：继电器排第一，kk-ui 默认选中的就是第 0 项。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("Relay", "继电器"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_RELAY,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_RELAY],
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
