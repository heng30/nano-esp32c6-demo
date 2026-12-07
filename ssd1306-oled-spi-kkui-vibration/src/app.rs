//! 应用描述表：首页 → 马达页 / 设置菜单 / 关于页。
//!
//! 马达页把模板里的波形页换掉了：主循环按摇杆 X 轴改占空比，写进 [`MOTOR_DUTY`] 的同时也写
//! 进 LEDC，所以屏上偏心块抖动的幅度跟真马达是同一拍；[`MOTOR_ON`] 为假时占空比输出 0，
//! 马达停、画面也静止。
//! 摇杆**短按确定**翻转马达开关，**长按确定**退回首页。
//! 设置项的「模拟 flash」就是内存里的 [`Shared`] 单元，断电不保留。

use defmt::info;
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
    /// 马达占空比，单位千分之一（`0..=1000`）；主循环写，马达页读。
    MOTOR_DUTY: i32 = 500,
    /// 马达开关；马达页按确定键翻转，主循环据此决定要不要输出占空比。
    MOTOR_ON: bool = false,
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
    SENSOR_TEXT = "Vibra motor",
}

/// 占空比满量程，与 [`MOTOR_DUTY`] 的单位一致。
pub const DUTY_FULL: i32 = 1000;
/// 马达页在 [`page_slot`] 里的值（`APP.routes` 的下标 + 1），主循环用它挡着，
/// 免得在菜单里推摇杆就把马达抽起来。
pub const MOTOR_SLOT: u8 = 4;
/// 抖动动画每格的时长（毫秒）。
const ANIM_MS: u32 = 40;
/// 偏心块绕着马达中心抖动的位置表，满幅时按这张表转一圈。
const JITTER: [(i16, i16); 8] = [
    (0, 0),
    (3, -1),
    (-2, 2),
    (2, 3),
    (-3, -1),
    (3, -3),
    (-2, 1),
    (-1, 0),
];
/// 马达壳体中心 x。
const MOTOR_CX: i16 = 34;
/// 马达壳体中心 y。
const MOTOR_CY: i16 = 32;
/// 马达壳体外径（像素）。
const MOTOR_R: u16 = 15;
/// 偏心块半径（像素）。
const LOBE_R: u16 = 4;
/// 右侧文字列（像素）。
const TEXT_X: i16 = 56;
/// 右侧进度条位置与尺寸（像素）。
const BAR_Y: i16 = 32;
/// 右侧进度条宽度（像素）。
const BAR_WIDTH: u16 = 66;
/// 右侧进度条高度（像素）。
const BAR_HEIGHT: u16 = 10;
/// 震动波纹离壳体的横向距离（像素）。
const RIPPLE_GAP: i16 = 2;
/// 满幅时每侧画几条波纹。
const MAX_RIPPLES: i32 = 2;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct MotorState {
    /// 上一次画出来的占空比。
    duty: i32,
    /// 上一次画出来的开关状态。
    on: bool,
    /// 抖动动画的格号，停着时固定为 0。
    phase: u8,
}

/// 自绘页：抖动的震动马达，摇杆确定键开关、长按返回。
struct Motor {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<MotorState>,
}

impl Motor {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(MotorState {
                duty: 0,
                on: false,
                phase: 0,
            }),
        }
    }
}

impl CustomPageHandler for Motor {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        match event.action {
            // 短按只翻转马达开关，不离开页面；长按确定性会被 kk-ui 折成 Back。
            InputAction::Ok => {
                let on = !MOTOR_ON.get();
                MOTOR_ON.set(on);
                info!("motor {}", if on { "on" } else { "off" });
            }
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let on = MOTOR_ON.get();
        let duty = MOTOR_DUTY.get();
        // 停着时相位钉在 0，不白刷帧；转起来每 ANIM_MS 推进一格。
        let phase = if on && duty > 0 {
            (now / ANIM_MS) as u8
        } else {
            0
        };
        let mut state = self.state.get();
        if state.on == on && state.duty == duty && state.phase == phase {
            return false;
        }
        state.on = on;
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
        let state = self.state.get();
        let duty = if state.on {
            state.duty.clamp(0, DUTY_FULL)
        } else {
            0
        };
        let (dx, dy) = JITTER[state.phase as usize % JITTER.len()];
        let off_x = (dx as i32 * duty / DUTY_FULL) as i16;
        let off_y = (dy as i32 * duty / DUTY_FULL) as i16;
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 壳体常亮，偏心块跟着震动相位在壳里偏：幅度乘占空比，停了就回到圆心。
        let cx = MOTOR_CX + x_offset;
        frame.draw_circle(cx, MOTOR_CY, MOTOR_R);
        frame.draw_disc(cx + off_x, MOTOR_CY + off_y, LOBE_R);

        // 两侧波纹：占空比越高画得越多，长度跟着相位伸缩，看着像往外震。
        let ripples = duty * MAX_RIPPLES / DUTY_FULL;
        let reach = 2 + (state.phase as i16 & 3);
        for index in 0..ripples as i16 {
            let gap = RIPPLE_GAP + index * 3;
            let half = reach - index;
            frame.draw_vline(
                cx - MOTOR_R as i16 - gap,
                MOTOR_CY - half,
                (half * 2 + 1) as u16,
            );
            frame.draw_vline(
                cx + MOTOR_R as i16 + gap,
                MOTOR_CY - half,
                (half * 2 + 1) as u16,
            );
        }

        // 转场时页面会横向平移，文字与条都要跟着 x_offset 走，否则两页会重叠。
        frame.draw_text(2 + x_offset, 0, "VIBRA");
        frame.draw_text(TEXT_X + x_offset, 16, if state.on { "RUN" } else { "STOP" });
        draw_progress_bar(
            frame,
            TEXT_X + x_offset,
            BAR_Y,
            BAR_WIDTH,
            BAR_HEIGHT,
            if state.on { (state.duty + 5) / 10 } else { 0 } as u16,
            100,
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
/// 页面：马达。
static ROUTE_MOTOR: PageRoute = PageRoute::Custom(&MOTOR);
/// 马达页实例。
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

/// 首页入口；第一项就是默认选中的入口，所以马达页排在最前面。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("Motor", "马达"),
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
