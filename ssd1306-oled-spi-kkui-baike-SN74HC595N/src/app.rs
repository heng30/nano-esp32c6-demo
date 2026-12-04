//! 应用描述表：首页 → LED 页（SN74HC595N 驱动的数码管）/ 设置菜单 / 关于页。
//!
//! LED 页把模板里的波形页换掉了：屏上画的就是 595 那八路输出——
//! A–G 七段加 DP 共八只发光二极管，点亮的段实心、熄灭的段只留细边框，
//! 数字与小数点由摇杆改，主循环把同一份段码推给 595，屏和数码管永远一致。

use kk_ui::{
    App, BoolBinding, CustomPageHandler, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow,
    InputAction, InputEvent, IntBinding, MenuAction, MenuItem, MenuPage, PageRoute, Phrase,
    Runtime, Shared, Texts,
    icons::{ICON_ABOUT, ICON_SETTINGS, ICON_WAVE},
};

use crate::digit::{DP_BIT, mask};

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
    /// 数码管驱动。
    DRIVER_595_TEXT = "SN74HC595N",
}

/// 数码管在屏上的左上角 X（像素）。
const DIGIT_X: i16 = 10;
/// 数码管在屏上的左上角 Y（像素）。
const DIGIT_Y: i16 = 8;
/// 段框宽（像素）。
const DIGIT_W: i16 = 34;
/// 段框高（像素），A 在顶面、D 在底面。
const DIGIT_H: i16 = 48;
/// 笔画粗细（像素），也就是一只 LED 段的宽度。
const STROKE: i16 = 4;
/// 小数点圆心相对段框右下角的偏移。
const DP_OFFSET: (i16, i16) = (8, -2);
/// 小数点半径（像素）。
const DP_RADIUS: u16 = 2;

/// 自绘页的帧间状态。
#[derive(Clone, Copy, PartialEq, Eq)]
struct LedState {
    /// 当前数字，`0..=9`。
    digit: u8,
    /// 小数点是否点亮。
    dp: bool,
}

/// 自绘页：七段数码管，摇杆改数字。
struct LedPage {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<LedState>,
}

impl LedPage {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(LedState { digit: 0, dp: true }),
        }
    }
}

impl CustomPageHandler for LedPage {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        let mut state = self.state.get();
        match event.action {
            // kk-ui 在分发前已把左 / 右折成上 / 下。
            InputAction::Up => state.digit = (state.digit + 9) % 10,
            InputAction::Down => state.digit = (state.digit + 1) % 10,
            InputAction::Ok => state.dp = !state.dp,
            InputAction::Back => {
                ui.custom_request_close();
                return;
            }
            InputAction::Left | InputAction::Right => return,
        }
        self.state.set(state);
        ui.invalidate();
    }

    fn on_draw(
        &self,
        ui: &mut Runtime,
        _page: &'static PageRoute,
        x_offset: i16,
        clip_x: i16,
        clip_width: u16,
    ) {
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        let mask = led_mask();
        for segment in 0..7u8 {
            let (x, y, w, h) = segment_rect(segment);
            if mask & (1 << segment) != 0 {
                frame.draw_box(x + x_offset, y, w, h);
            } else {
                frame.draw_frame(x + x_offset, y, w, h);
            }
        }
        let dp = (
            DIGIT_X + DIGIT_W + DP_OFFSET.0,
            DIGIT_Y + DIGIT_H + DP_OFFSET.1,
        );
        if mask & DP_BIT != 0 {
            frame.draw_disc(dp.0 + x_offset, dp.1, DP_RADIUS);
        } else {
            frame.draw_circle(dp.0 + x_offset, dp.1, DP_RADIUS);
        }

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        frame.draw_text(60 + x_offset, 8, "HC595");
        frame.draw_text(60 + x_offset, 26, "UP/DN");
        frame.draw_text(60 + x_offset, 44, "OK=DP");
        frame.reset_clip();
    }
}

/// A–G 某一段在屏上的矩形 `(x, y, 宽, 高)`，数字段就是那只 LED 段的外框。
fn segment_rect(segment: u8) -> (i16, i16, u16, u16) {
    let (x, y, w, h, t) = (DIGIT_X, DIGIT_Y, DIGIT_W, DIGIT_H, STROKE);
    let mid = y + h / 2 - t / 2;
    let half = (h / 2 - t - t / 2) as u16;
    match segment {
        0 => (x + t, y, (w - 2 * t) as u16, t as u16),
        1 => (x + w - t, y + t, t as u16, half),
        2 => (x + w - t, mid + t, t as u16, half),
        3 => (x + t, y + h - t, (w - 2 * t) as u16, t as u16),
        4 => (x, mid + t, t as u16, half),
        5 => (x, y + t, t as u16, half),
        _ => (x + t, mid, (w - 2 * t) as u16, t as u16),
    }
}

/// 当前要送进 595 的段码位图；屏上画的与主循环推给数码管的是同一份。
pub fn led_mask() -> u8 {
    let state = LED_PAGE.state.get();
    mask(state.digit, state.dp)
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
/// 页面：数码管。
static ROUTE_LED: PageRoute = PageRoute::Custom(&LED_PAGE);
/// 数码管页实例。
static LED_PAGE: LedPage = LedPage::new();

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

/// 首页入口；第一项就是默认选中项，所以数码管页放最前。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("LED", "数码管"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_LED,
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
        name: Phrase::new("Driver", "数码管"),
        value: &DRIVER_595_TEXT,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_LED],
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
