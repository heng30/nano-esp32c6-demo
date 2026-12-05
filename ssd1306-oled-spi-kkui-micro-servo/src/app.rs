//! 应用描述表：首页 → 伺服页 / 设置菜单 / 关于页。
//!
//! 模板里的波形页换成了伺服页：主循环在伺服页上把摇杆 X 轴的绝对位置折算成 0–180°，
//! 一边写进 [`SERVO_DEG`] 驱动 SG90 的 PWM，一边让页面把同一个角度画出来，
//! 所以屏上的转臂和真舵机是同一拍动的。其他页面不动舵机，免得翻菜单时它跟着抽。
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
    /// 舵机目标角度（整度，0–180）；主循环写，伺服页读。
    SERVO_DEG: i32 = 90,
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
    /// 舵机型号。
    SERVO_TEXT = "SG90",
}

/// 伺服页在 [`APP`] 的 `routes` 里的下标 + 1，与 [`page_slot`] 的返回值比对用。
pub const SERVO_SLOT: u8 = 4;

/// 摇杆 X 轴满量程（归一化后的 ±1000）。
const AXIS_FULL: i32 = 1000;
/// 舵机行程（度），与 `main` 里 `ServoConfig::max_angle` 一致。
const TRAVEL_DEG: i32 = 180;

/// 摆动弧的半圆半径（像素）：转臂长度。
const ARC_R: i16 = 22;
/// 转轴圆心。
const SHAFT_X: i16 = 26;
const SHAFT_Y: i16 = 40;
/// 转轴盖帽半径（像素）。
const SHAFT_R: u16 = 3;
/// 舵机壳体（转轴下方那一截）。
const CASE_X: i16 = 4;
const CASE_Y: i16 = 44;
const CASE_W: u16 = 44;
const CASE_H: u16 = 14;
/// 半圆弧按 15° 一个节点折线拟合。
const ARC_STEP_DEG: i32 = 15;
/// 右侧文字列 X。
const TEXT_X: i16 = 56;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct ServoState {
    /// 上一次画出来的角度（度），用来判断这一拍要不要重画。
    deg: i32,
}

/// 自绘页：舵机 + 角度读数，摇杆确定键 / 长按返回关闭。
struct Servo {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<ServoState>,
}

impl Servo {
    /// 初始状态；用不可能的角度占位，第一拍必定重画。
    const fn new() -> Self {
        Self {
            state: Shared::new(ServoState { deg: -1 }),
        }
    }
}

impl CustomPageHandler for Servo {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let deg = SERVO_DEG.get();
        let previous = self.state.get();
        if previous.deg == deg {
            return false;
        }
        self.state.set(ServoState { deg });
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
        let deg = self.state.get().deg;
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);
        let left = x_offset;

        // 摆动范围：0–90° 的弧（以竖直为中心左右对称），转臂顶端沿着它走。
        let mut previous = arc_point(0);
        let mut step = ARC_STEP_DEG;
        while step <= TRAVEL_DEG {
            let point = arc_point(step);
            frame.draw_line(previous.0 + left, previous.1, point.0 + left, point.1);
            previous = point;
            step += ARC_STEP_DEG;
        }

        // 壳体 + 转轴 + 转臂，转臂末端点一个小圆当舵盘。
        frame.draw_frame(CASE_X + left, CASE_Y, CASE_W, CASE_H);
        frame.draw_circle(SHAFT_X + left, SHAFT_Y, SHAFT_R);
        let tip = arc_point(deg);
        frame.draw_line(SHAFT_X + left, SHAFT_Y, tip.0 + left, tip.1);
        frame.draw_disc(tip.0 + left, tip.1, 1);

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        let mut deg_text = *b"000 deg";
        format_num(deg as u16, &mut deg_text[..3]);
        frame.draw_text(TEXT_X + left, 0, "SERVO");
        frame.draw_text(TEXT_X + left, 16, as_text(&deg_text));
        frame.draw_text(TEXT_X + left, 32, "SPAN180");
        frame.draw_text(TEXT_X + left, 48, direction(deg));
        frame.reset_clip();
    }
}

/// 摇杆 X 轴（-1000..=1000）折算成 0–90°：松手回中就是 45°。
pub fn angle_from_x(x: i32) -> i32 {
    (x.clamp(-AXIS_FULL, AXIS_FULL) + AXIS_FULL) * TRAVEL_DEG / (2 * AXIS_FULL)
}

/// 角度在弧上的落点；弧以竖直为中心左右对称：0° 在左水平、90° 在正上方、180° 在右水平。
/// 也就是把 0–180° 平移到标准极角上再取点，与摇杆左右同向。
fn arc_point(deg: i32) -> (i16, i16) {
    let radius = ARC_R as i32;
    let angle = deg + (180 - TRAVEL_DEG) / 2;
    (
        SHAFT_X - (radius * cos_milli(angle) / 1000) as i16,
        SHAFT_Y - (radius * sin_milli(angle) / 1000) as i16,
    )
}

/// 正弦的 Bhaskara 近似，0–180° 输入、返回 0..=1000（误差 <2%，画弧足够）。
const fn sin_milli(deg: i32) -> i32 {
    let u = deg * (180 - deg);
    if u <= 0 {
        return 0;
    }
    4 * u * 1000 / (40500 - u)
}

/// 余弦：`cos(θ) = sin(90° - θ)`，右侧半周按对称取负号。
const fn cos_milli(deg: i32) -> i32 {
    if deg <= 90 {
        sin_milli(90 - deg)
    } else {
        -sin_milli(deg - 90)
    }
}

// 自检：正弦近似在 0/90/180° 三点的端点值。
const _: () = assert!(sin_milli(0) == 0 && sin_milli(90) == 1000 && sin_milli(180) == 0);

/// 角度对应的方向文案；行程是 90°，两端各留 1/4 当 CENTER。
fn direction(deg: i32) -> &'static str {
    if deg < TRAVEL_DEG / 4 {
        "LEFT"
    } else if deg > TRAVEL_DEG * 3 / 4 {
        "RIGHT"
    } else {
        "CENTER"
    }
}

/// 把 `v` 按 `buf` 的位数写成十进制，左侧补零。
fn format_num(mut v: u16, buf: &mut [u8]) {
    for slot in buf.iter_mut().rev() {
        *slot = b'0' + (v % 10) as u8;
        v /= 10;
    }
}

/// 定宽数字缓冲区转字符串；内容全是 ASCII，不会失败。
fn as_text(bytes: &[u8]) -> &str {
    core::str::from_utf8(bytes).unwrap_or("?")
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
/// 页面：伺服。
static ROUTE_SERVO: PageRoute = PageRoute::Custom(&SERVO);
/// 伺服页实例。
static SERVO: Servo = Servo::new();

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
        label: Phrase::new("Servo", "伺服"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_SERVO,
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
        name: Phrase::new("Servo", "舵机"),
        value: &SERVO_TEXT,
    },
];

/// 整个应用描述表。
pub static APP: App = App {
    root_page: &ROUTE_HOME,
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_SERVO],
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
