//! 应用描述表：首页 → 人体感应页 / 设置菜单 / 关于页。
//!
//! 感应页把模板里的波形页换掉了：主循环在 [`DETECT_ON`] 为真时每拍读一次 SR301，
//! 把「现在有没有人」写进 [`HUMAN_PRESENT`]，页面 `on_tick` 在状态或动画相位变了时要求重画——
//! 有人时中心的圈实心、三道波纹往外扩，没人时只剩静止的轮廓。
//! 摇杆按下（确定键，页面上短按）切 [`DETECT_ON`]：关掉后主循环不再读传感器、波纹立即停住，
//! 长按确定（= 返回）才退回首页。
//! 设置项的「模拟 flash」就是内存里的 [`Shared`] 单元，断电不保留。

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
    /// 是否在检测；确定键翻转，主循环据此决定要不要读传感器。
    DETECT_ON: bool = true,
    /// SR301 当前是否看到人；主循环写，感应页读。
    HUMAN_PRESENT: bool = false,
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
    /// 传感器。
    SENSOR_TEXT = "SR301",
}

/// 波纹圆心 x；左边留出半张屏画动画，右半张放文字。
const CENTER_X: i16 = 33;
/// 波纹圆心 y。
const CENTER_Y: i16 = 34;
/// 圆心实心点的半径（像素）。
const DOT_R: u16 = 3;
/// 最内圈半径（像素）。
const RING_MIN: u16 = 9;
/// 半径跨度：从 [`RING_MIN`] 往外扩这么多就回到最内圈。
const RING_SPAN: u16 = 15;
/// 相邻两道的相位差，错开才不会三道环叠在一起。
const RING_STEP: u16 = 5;
/// 一共画几道环。
const RINGS: u16 = 3;
/// 波纹动画每格的时长（毫秒）：一格挪一个像素，约 11 px/s。
const ANIM_MS: u32 = 90;
/// 右侧文字列（像素）。
const TEXT_X: i16 = 64;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct DetectState {
    /// 上一次画出来的「有人」。
    present: bool,
    /// 上一次画出来的检测开关。
    armed: bool,
    /// 波纹动画的格号，停检测时固定为 0。
    phase: u16,
}

/// 自绘页：人体感应波纹，短按确定切检测开关、长按确定返回。
struct Detect {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<DetectState>,
}

impl Detect {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(DetectState {
                present: false,
                armed: true,
                phase: 0,
            }),
        }
    }
}

impl CustomPageHandler for Detect {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        match event.action {
            InputAction::Ok => {
                let armed = !DETECT_ON.get();
                DETECT_ON.set(armed);
                // 关掉检测时把「有人」一起清掉，否则屏上会停在最后一帧的实心态。
                if !armed {
                    HUMAN_PRESENT.set(false);
                }
            }
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let present = HUMAN_PRESENT.get();
        let armed = DETECT_ON.get();
        // 只在「检测开着且有人」时推进相位，停住时画面完全静止。
        let phase = if armed && present {
            (now / ANIM_MS % RING_SPAN as u32) as u16
        } else {
            0
        };
        let mut state = self.state.get();
        if state.present == present && state.armed == armed && state.phase == phase {
            return false;
        }
        state.present = present;
        state.armed = armed;
        state.phase = phase;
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
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        let center_x = CENTER_X + x_offset;
        if state.present {
            frame.draw_disc(center_x, CENTER_Y, DOT_R);
            // 三道环各差一个相位，随相位往外走，有人时就是一圈圈从中心散出去。
            for ring in 0..RINGS {
                let radius = RING_MIN + (state.phase + ring * RING_STEP) % RING_SPAN;
                frame.draw_circle(center_x, CENTER_Y, radius);
            }
        } else {
            // 没人或停了检测：只留静止的轮廓，一眼能看出「没在动」。
            frame.draw_circle(center_x, CENTER_Y, DOT_R);
            frame.draw_circle(center_x, CENTER_Y, RING_MIN);
            frame.draw_circle(center_x, CENTER_Y, RING_MIN + RING_SPAN / 2);
        }

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        frame.draw_text(TEXT_X + x_offset, 4, "DETECT");
        frame.draw_text(TEXT_X + x_offset, 22, if state.armed { "ON" } else { "OFF" });
        frame.draw_text(
            TEXT_X + x_offset,
            40,
            if !state.armed {
                "-"
            } else if state.present {
                "HUMAN"
            } else {
                "IDLE"
            },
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
/// 页面：人体感应。
static ROUTE_DETECT: PageRoute = PageRoute::Custom(&DETECT);
/// 感应页实例。
static DETECT: Detect = Detect::new();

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
        label: Phrase::new("Detect", "人体感应"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_DETECT,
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
        name: Phrase::new("Sensor", "传感器"),
        value: &SENSOR_TEXT,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_DETECT],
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
