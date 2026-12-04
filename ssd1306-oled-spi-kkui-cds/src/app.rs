//! 应用描述表：首页 → 光敏页 / 设置菜单 / 关于页。
//!
//! 光敏页把模板里的波形页换掉了：主循环每拍读一次光敏电阻，光照百分比写进 [`LIGHT_PCT`]，
//! 页面 `on_tick` 发现数值变了就要求重画，所以屏上的光线条数与亮度条永远跟传感器同步。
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
    /// 光敏电阻测得的光照百分比（0–100）；主循环写，光敏页读。
    LIGHT_PCT: i32 = 0,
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
    /// 传感器型号。
    SENSOR_TEXT = "GL5528",
}

/// 光敏电阻本体左边界（像素）。
const BODY_X: i16 = 6;
/// 光敏电阻本体顶部 Y（像素）。
const BODY_Y: i16 = 18;
/// 光敏电阻本体宽高（像素）。
const BODY_W: u16 = 16;
const BODY_H: u16 = 16;
/// 本体内部两条蛇形光导条之间的行距（像素）。
const STRIPE_STEP: i16 = 4;
/// 两条引脚在 x 上相对本体的偏移（像素）与长度。
const LEG_OFFSETS: [i16; 2] = [4, 12];
const LEG_LEN: u16 = 12;
/// 入射光线：贴着本体上方排列的短竖线，随光照变长。
const RAY_COUNT: i16 = 4;
const RAY_STEP: i16 = 4;
const RAY_BOTTOM: i16 = 12;
/// 右侧文字列（像素）。
const TEXT_X: i16 = 30;
/// 亮度条外框位置与尺寸（像素）。
const BAR_X: i16 = TEXT_X;
const BAR_Y: i16 = 38;
const BAR_W: u16 = 88;
const BAR_H: u16 = 8;
/// 亮度条内缩 1 px 后的填充区。
const BAR_INSET: i16 = 1;
/// 填充区最大宽度（像素）。
const BAR_FILL_MAX: u16 = BAR_W - 2 * BAR_INSET as u16;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct CdsState {
    /// 上一次画出来的光照百分比，用来判断这一拍要不要重画。
    percent: i32,
}

/// 自绘页：光敏电阻示意图 + 亮度条，摇杆确定键 / 长按返回关闭。
struct Cds {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<CdsState>,
}

impl Cds {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(CdsState { percent: -1 }),
        }
    }
}

impl CustomPageHandler for Cds {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let percent = LIGHT_PCT.get();
        let mut state = self.state.get();
        if state.percent == percent {
            return false;
        }
        state.percent = percent;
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
        let percent = self.state.get().percent;
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 本体：外框 + 两条光导条，下面伸出两条引脚——LDR 就是这个样子。
        frame.draw_frame(BODY_X + x_offset, BODY_Y, BODY_W, BODY_H);
        let mut stripe = BODY_Y + STRIPE_STEP - 1;
        while stripe < BODY_Y + BODY_H as i16 - 1 {
            frame.draw_hline(BODY_X + 2 + x_offset, stripe, BODY_W - 4);
            stripe += STRIPE_STEP;
        }
        for offset in LEG_OFFSETS {
            frame.draw_vline(BODY_X + offset + x_offset, BODY_Y + BODY_H as i16, LEG_LEN);
        }

        // 入射光线：全黑只剩 1 px 的点，光照越强拉得越长。
        let ray_len = 1 + percent * 3 / 100;
        let ray_len = ray_len as i16;
        for index in 0..RAY_COUNT {
            let x = BODY_X + 1 + index * RAY_STEP + x_offset;
            frame.draw_vline(x, RAY_BOTTOM - ray_len, ray_len as u16);
        }

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        let mut text = [0u8; 8];
        frame.draw_text(TEXT_X + x_offset, 0, "CDS");
        frame.draw_text(TEXT_X + x_offset, 16, format_percent(percent, &mut text));
        frame.draw_frame(BAR_X + x_offset, BAR_Y, BAR_W, BAR_H);
        let filled = percent.clamp(0, 100) as u16 * BAR_FILL_MAX / 100;
        if filled > 0 {
            for row in 0..(BAR_H - 2 * BAR_INSET as u16) {
                frame.draw_hline(
                    BAR_X + BAR_INSET + x_offset,
                    BAR_Y + BAR_INSET + row as i16,
                    filled,
                );
            }
        }
        frame.draw_text(TEXT_X + x_offset, 48, "OK=BACK");
        frame.reset_clip();
    }
}

/// 把光照百分比写成 `62%`，缓冲区至少 8 字节；越界值先夹回 0–100。
fn format_percent(percent: i32, buffer: &mut [u8; 8]) -> &str {
    let value = percent.clamp(0, 100) as u8;
    let mut len = 0;
    if value >= 10 {
        buffer[len] = b'0' + value / 10;
        len += 1;
    }
    buffer[len] = b'0' + value % 10;
    buffer[len + 1] = b'%';
    len += 2;
    core::str::from_utf8(&buffer[..len]).unwrap_or("?")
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
/// 页面：光敏。
static ROUTE_CDS: PageRoute = PageRoute::Custom(&CDS);
/// 光敏页实例。
static CDS: Cds = Cds::new();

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
        label: Phrase::new("Light", "光敏"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_CDS,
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
        name: Phrase::new("Sensor", "传感器"),
        value: &SENSOR_TEXT,
    },
];

/// 整个应用描述表。
pub static APP: App = App {
    root_page: &ROUTE_HOME,
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_CDS],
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
