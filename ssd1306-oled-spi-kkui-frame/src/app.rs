//! 应用描述表：首页 → 火焰页 / 设置菜单 / 关于页。
//!
//! 火焰页把模板里的波形页换掉了：主循环每拍读一次火焰传感器，状态写进
//! [`FLAME_LIT`]，页面 `on_tick` 发现状态变了就要求重画，
//! 所以屏上的火苗永远跟传感器看到的一致（有火苗=实心，熄灭=只剩轮廓）。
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
    /// 火焰传感器当前是否看到火苗；主循环写，火焰页读。
    FLAME_LIT: bool = false,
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

/// 火焰最上面一档的 Y（像素）。
const FLAME_TOP_Y: i16 = 6;
/// 火焰轮廓每档占的行数（像素）。
const BAND_HEIGHT: i16 = 2;
/// 火焰轮廓：从火尖到底部每 [`BAND_HEIGHT`] 行一档，`(中轴 x, 半宽)`。
///
/// 火尖偏右、身子往左鼓、底部收圆，半宽在三分之二高度处最大，画出来是一只
/// 微微右歪的火苗；中轴随高度漂移是刻意的，别改成常数。
const FLAME_ROWS: [(i16, i16); 26] = [
    (36, 1),
    (35, 2),
    (33, 2),
    (31, 3),
    (32, 4),
    (33, 5),
    (32, 6),
    (30, 7),
    (29, 8),
    (29, 9),
    (30, 10),
    (31, 11),
    (32, 12),
    (33, 13),
    (33, 14),
    (33, 15),
    (33, 15),
    (33, 14),
    (32, 13),
    (32, 12),
    (32, 11),
    (32, 10),
    (32, 9),
    (32, 8),
    (32, 6),
    (32, 4),
];
/// 右侧文字列（像素）。
const TEXT_X: i16 = 62;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct FlameState {
    /// 上一次画出来的亮灭，用来判断这一拍要不要重画。
    lit: bool,
}

/// 自绘页：火焰亮灭，摇杆确定键 / 长按返回关闭。
struct Flame {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<FlameState>,
}

impl Flame {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(FlameState { lit: false }),
        }
    }
}

impl CustomPageHandler for Flame {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let lit = FLAME_LIT.get();
        let mut state = self.state.get();
        if state.lit == lit {
            return false;
        }
        state.lit = lit;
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
        let lit = FLAME_LIT.get();
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 逐档扫成火苗：亮着填满整行，熄灭只留左右两条边（顶部只 1–2 px 宽的档
        // 画边会散成点，那几档一律填实）。
        for (band, (center, half)) in FLAME_ROWS.iter().enumerate() {
            let y = FLAME_TOP_Y + band as i16 * BAND_HEIGHT;
            let left = center - half + x_offset;
            let right = center + half + x_offset;
            if lit || right - left < 3 {
                for row in 0..BAND_HEIGHT {
                    frame.draw_hline(left, y + row, (right - left + 1) as u16);
                }
            } else {
                frame.draw_vline(left, y, BAND_HEIGHT as u16);
                frame.draw_vline(right, y, BAND_HEIGHT as u16);
            }
        }

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        frame.draw_text(TEXT_X + x_offset, 4, "FLAME");
        frame.draw_text(TEXT_X + x_offset, 22, if lit { "ON" } else { "OUT" });
        frame.draw_text(TEXT_X + x_offset, 40, "OK=BACK");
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
/// 页面：火焰。
static ROUTE_FLAME: PageRoute = PageRoute::Custom(&FLAME);
/// 火焰页实例。
static FLAME: Flame = Flame::new();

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
        label: Phrase::new("Flame", "火焰"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_FLAME,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_FLAME],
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
