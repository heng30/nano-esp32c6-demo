//! 应用描述表：首页 → 电机页 / 设置菜单 / 关于页。
//!
//! 电机页把模板里的波形页换掉了：主循环每拍按摇杆 Y 轴改占空比，写进 [`MOTOR_DUTY`]
//! 的同时也写进 LEDC，屏上的叶轮和真电机的转速是同一拍；页面 `on_tick` 发现占空比或
//! 叶轮相位变了才要求重画。设置项的「模拟 flash」就是内存里的 [`Shared`] 单元，断电不保留。

use kk_ui::{
    App, BoolBinding, CustomPageHandler, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow,
    InputAction, InputEvent, IntBinding, MenuAction, MenuItem, MenuPage, PageRoute, Phrase,
    Runtime, Shared, Texts, draw_progress_bar,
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
    /// 当前 PWM 占空比，单位千分之一（`0..=1000`）；主循环写，电机页读。
    MOTOR_DUTY: i32 = 0,
    /// 叶轮相位，`0..BLADE_POINTS.len()`；主循环按占空比推进，屏上的桨叶跟着转。
    MOTOR_PHASE: u16 = 0,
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

/// 叶轮中心 X（像素）。
const HUB_X: i16 = 22;
/// 叶轮中心 Y（像素）。
const HUB_Y: i16 = 34;
/// 叶轮外圈半径（像素）。
const HUB_RADIUS: u16 = 17;
/// 桨叶尖端相对中心的偏移：圆周 16 等分（每份 22.5°），半径 13。
pub const BLADE_POINTS: [(i16, i16); 16] = [
    (0, -13),
    (5, -12),
    (9, -9),
    (12, -5),
    (13, 0),
    (12, 5),
    (9, 9),
    (5, 12),
    (0, 13),
    (-5, 12),
    (-9, 9),
    (-12, 5),
    (-13, 0),
    (-12, -5),
    (-9, -9),
    (-5, -12),
];
/// 三条桨叶之间的相位差：16 等分下取 5 与 11，约等于三等分。
const BLADE_OFFSETS: [usize; 3] = [0, 5, 11];
/// 占空比满量程，与 [`MOTOR_DUTY`] 的单位一致。
pub const DUTY_FULL: i32 = 1000;
/// 右侧文字列（像素）。
const TEXT_X: i16 = 46;
/// 右侧进度条位置与尺寸（像素）。
const BAR_X: i16 = 46;
/// 右侧进度条 Y（像素）。
const BAR_Y: i16 = 32;
/// 右侧进度条宽度（像素）。
const BAR_WIDTH: u16 = 74;
/// 右侧进度条高度（像素）。
const BAR_HEIGHT: u16 = 10;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct MotorState {
    /// 上一次画出来的占空比。
    duty: i32,
    /// 上一次画出来的叶轮相位。
    phase: u16,
}

/// 自绘页：直流电机转速，摇杆确定键 / 长按返回关闭。
struct Motor {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<MotorState>,
}

impl Motor {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(MotorState { duty: 0, phase: 0 }),
        }
    }
}

/// 把 `0..=100` 的百分比写成定长 4 字节、右侧对齐的 `NNN%` / ` NN%` / `  N%`。
fn percent_text(pct: i32, buf: &mut [u8; 4]) -> &str {
    *buf = *b"   %";
    let mut value = pct.clamp(0, 100);
    for slot in (0..3).rev() {
        buf[slot] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    core::str::from_utf8(buf).unwrap_or("???")
}

impl CustomPageHandler for Motor {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let duty = MOTOR_DUTY.get();
        let phase = MOTOR_PHASE.get();
        let mut state = self.state.get();
        if state.duty == duty && state.phase == phase {
            return false;
        }
        state.duty = duty;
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
        let duty = MOTOR_DUTY.get().clamp(0, DUTY_FULL);
        let phase = MOTOR_PHASE.get() as usize;
        let mut text = [0u8; 4];
        let percent = percent_text((duty + 5) / 10, &mut text);
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 叶轮：外圈常亮，轴心实心；只有转着的时候才画桨叶，停了就是一只静止的圆。
        let hub_x = HUB_X + x_offset;
        frame.draw_circle(hub_x, HUB_Y, HUB_RADIUS);
        if duty != 0 {
            for offset in BLADE_OFFSETS {
                let (dx, dy) = BLADE_POINTS[(phase + offset) & (BLADE_POINTS.len() - 1)];
                frame.draw_line(hub_x, HUB_Y, hub_x + dx, HUB_Y + dy);
            }
        }
        frame.draw_disc(hub_x, HUB_Y, 2);

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        frame.draw_text(TEXT_X + x_offset, 0, "MOTOR");
        frame.draw_text(TEXT_X + x_offset, 16, percent);
        draw_progress_bar(
            frame,
            BAR_X + x_offset,
            BAR_Y,
            BAR_WIDTH,
            BAR_HEIGHT,
            duty as u16,
            DUTY_FULL as u16,
        );
        frame.draw_text(
            TEXT_X + x_offset,
            46,
            if duty == 0 { "STOP" } else { "RUN" },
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
/// 页面：电机。
static ROUTE_MOTOR: PageRoute = PageRoute::Custom(&MOTOR);
/// 电机页实例。
static MOTOR: Motor = Motor::new();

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
        label: Phrase::new("Motor", "电机"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_MOTOR,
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

/// 电机页在 [`APP.routes`] 里的槽位，主循环只在它上面响应调速。
pub const MOTOR_SLOT: u8 = 4;

/// 整个应用描述表。
pub static APP: App = App {
    root_page: &ROUTE_HOME,
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_MOTOR],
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
