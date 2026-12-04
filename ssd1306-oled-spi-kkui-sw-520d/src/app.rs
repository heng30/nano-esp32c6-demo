//! 应用描述表：首页 → 震动页 / 设置菜单 / 关于页。
//!
//! 震动页把模板里的波形页换掉了：主循环每拍读一次 SW-520D 震动开关，把平滑后的强度写进
//! [`SHAKE_LEVEL`]，页面 `on_tick` 在强度或动画相位变了时要求重画——球跟着抖、波纹往外扩、
//! 底部强度条同步变长，所以屏上的动静跟手上的力气是同步的。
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
    /// 震动强度 `0..=100`；主循环写，震动页读。
    SHAKE_LEVEL: i32 = 0,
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
    SENSOR_TEXT = "SW-520D",
}

/// 满幅强度，与 [`SHAKE_LEVEL`] 的上限一致。
const FULL_LEVEL: i32 = 100;
/// 抖动动画每格的时长（毫秒）。
const ANIM_MS: u32 = 40;
/// 球的静止圆心 x。
const BALL_X: i16 = 40;
/// 球的静止圆心 y。
const BALL_Y: i16 = 34;
/// 球的半径（像素）。
const BALL_R: u16 = 8;
/// 抖动偏移表：满幅时球心按这张表绕着静止位置转一圈。
const JITTER: [(i16, i16); 8] = [
    (0, 0),
    (6, -3),
    (-5, 4),
    (4, 6),
    (-6, -2),
    (5, -5),
    (-4, 3),
    (-2, 1),
];
/// 波纹最内圈半径（像素）。
const RING_MIN: u16 = 10;
/// 波纹半径跨度：从 [`RING_MIN`] 往外扩这么多就回到最内圈。
const RING_SPAN: u16 = 9;
/// 相邻两环的相位差，错开才不会三环叠成一条。
const RING_STEP: u16 = 3;
/// 满幅时画几道环。
const MAX_RINGS: i32 = 3;
/// 强度条左端 x。
const BAR_X: i16 = 2;
/// 强度条所在行。
const BAR_Y: i16 = 56;
/// 强度条宽度（像素）。
const BAR_W: u16 = 124;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct ShakeState {
    /// 上一次画出来的强度。
    level: i32,
    /// 抖动动画的格号，静止时固定为 0。
    phase: u8,
}

/// 自绘页：震动的球与波纹，摇杆确定键 / 长按返回关闭。
struct Shake {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<ShakeState>,
}

impl Shake {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(ShakeState { level: 0, phase: 0 }),
        }
    }
}

impl CustomPageHandler for Shake {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let level = SHAKE_LEVEL.get();
        // 静止时相位钉在 0，只有强度变了才重画；在震时每 ANIM_MS 推进一格。
        let phase = if level > 0 { (now / ANIM_MS) as u8 } else { 0 };
        let mut state = self.state.get();
        if state.level == level && state.phase == phase {
            return false;
        }
        state.level = level;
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
        let level = state.level.clamp(0, FULL_LEVEL);
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 球心按 JITTER 偏，偏移量乘强度：静止时就是个不动的圆，晃起来才跳。
        let (dx, dy) = JITTER[state.phase as usize % JITTER.len()];
        let ball_x = BALL_X + x_offset + (dx as i32 * level / FULL_LEVEL) as i16;
        let ball_y = BALL_Y + (dy as i32 * level / FULL_LEVEL) as i16;
        frame.draw_disc(ball_x, ball_y, BALL_R);

        // 波纹从球心往外扩，强度越高环越多；半径随相位增长，所以看着是往外走的。
        for ring in 0..level * MAX_RINGS / FULL_LEVEL {
            let radius = RING_MIN + (state.phase as u16 + ring as u16 * RING_STEP) % RING_SPAN;
            frame.draw_circle(BALL_X + x_offset, BALL_Y, radius);
        }

        // 转场时页面会横向平移，文字与条都要跟着 x_offset 走，否则两页会重叠。
        frame.draw_text(2 + x_offset, 0, "SHAKE");
        frame.draw_text(
            BALL_X + BALL_R as i16 + 14 + x_offset,
            22,
            if level > 0 { "VIB" } else { "QUIET" },
        );
        // 强度条：点线是量程，实心段是当前强度。
        let mut x = BAR_X;
        while x < BAR_X + BAR_W as i16 {
            frame.draw_vline(x + x_offset, BAR_Y, 1);
            x += 2;
        }
        if level > 0 {
            frame.draw_hline(
                BAR_X + x_offset,
                BAR_Y,
                (level * BAR_W as i32 / FULL_LEVEL) as u16,
            );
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
/// 页面：震动。
static ROUTE_SHAKE: PageRoute = PageRoute::Custom(&SHAKE);
/// 震动页实例。
static SHAKE: Shake = Shake::new();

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
        label: Phrase::new("Shake", "震动"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_SHAKE,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_SHAKE],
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
