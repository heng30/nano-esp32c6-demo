//! 应用描述表：首页 → 雨量页 / 设置菜单 / 关于页。
//!
//! 雨量页把模板里的波形页换掉了：主循环每拍读一次雨滴传感器，雨量百分比与 DO 状态写进
//! [`RAIN_PCT`] / [`WET`]，页面 `on_tick` 发现数值或动画格变了就要一帧，所以屏上的水珠
//! 与雨量条永远跟传感器同步。设置项的「模拟 flash」就是内存里的 [`Shared`] 单元，断电不保留。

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

/// 水珠下落动画的格数：一格 3 px，8 格正好铺满 24 px 的水珠区。
const DROP_STEPS: i16 = 8;
/// 每格多少像素。
const DROP_PITCH: i16 = 3;
/// 水珠区顶部 Y（像素）。
const DROP_Y: i16 = 16;
/// 各水滴的横坐标（像素）。
const DROP_X: [i16; 5] = [10, 34, 58, 82, 106];
/// 低于这个百分比就当干燥，水珠不动、也不画。
const DRY_PCT: i32 = 5;
/// 雨量条外框位置与尺寸（像素）。
const BAR_X: i16 = 4;
const BAR_Y: i16 = 40;
const BAR_W: u16 = 120;
const BAR_H: u16 = 6;
/// 雨量条内缩 1 px 后的填充区。
const BAR_INSET: i16 = 1;
/// 填充区最大宽度（像素）。
const BAR_FILL_MAX: u16 = BAR_W - 2 * BAR_INSET as u16;

kk_ui::shared! {
    /// 屏幕亮度百分比。
    BRIGHTNESS: i32 = 80,
    /// 演示开关。
    DEMO_SWITCH: bool = true,
    /// 雨量百分比（0–100）；主循环写，雨量页读。
    RAIN_PCT: i32 = 0,
    /// 模块 DO 的状态：`true` = 超过阈值。
    WET: bool = false,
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
    SENSOR_TEXT = "Rain AO/DO",
}

/// 自绘页的帧间状态：只留判断「要不要重画」需要的量。
#[derive(Clone, Copy)]
struct RainState {
    /// 上一次画出来的雨量百分比。
    percent: i32,
    /// 上一次画出来的 DO 状态。
    wet: bool,
    /// 上一次画出来的动画格。
    phase: u8,
}

/// 自绘页：落雨动画 + 雨量条，摇杆确定键 / 长按返回关闭。
struct Rain {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<RainState>,
}

impl Rain {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(RainState {
                percent: -1,
                wet: false,
                phase: 0,
            }),
        }
    }
}

impl CustomPageHandler for Rain {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let percent = RAIN_PCT.get();
        let wet = WET.get();
        let phase = drop_phase(now, percent);
        let state = self.state.get();
        if state.percent == percent && state.wet == wet && state.phase == phase {
            return false;
        }
        self.state.set(RainState {
            percent,
            wet,
            phase,
        });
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
        let (width, height) = (frame.width(), frame.height());
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 转场时页面会横向平移，所有坐标都要跟着 x_offset 走。
        frame.draw_text(2 + x_offset, 0, "RAIN");
        let status = if state.wet { "WET" } else { "DRY" };
        frame.draw_text(
            width - frame.text_width(status) as i16 - 2 + x_offset,
            0,
            status,
        );

        // 落雨：雨量越大水珠越多、掉得越快；每滴用一个 2×3 的小方块当水珠。
        if state.percent >= DRY_PCT {
            let drops = (state.percent / 20 + 1).min(DROP_X.len() as i32) as usize;
            for (index, x) in DROP_X[..drops].iter().enumerate() {
                let cell = (state.phase as i16 + index as i16 * 3) % DROP_STEPS;
                frame.draw_box(x + x_offset, DROP_Y + cell * DROP_PITCH, 2, 3);
            }
        }

        frame.draw_frame(BAR_X + x_offset, BAR_Y, BAR_W, BAR_H);
        let filled = state.percent.clamp(0, 100) as u16 * BAR_FILL_MAX / 100;
        if filled > 0 {
            for row in 0..(BAR_H - 2 * BAR_INSET as u16) {
                frame.draw_hline(
                    BAR_X + BAR_INSET + x_offset,
                    BAR_Y + BAR_INSET + row as i16,
                    filled,
                );
            }
        }

        let mut text = [0u8; 8];
        frame.draw_text(4 + x_offset, 48, format_percent(state.percent, &mut text));
        frame.reset_clip();
    }
}

/// 一格动画的耗时：越湿掉得越快（干 200 ms、满湿 50 ms）。
fn drop_period_ms(percent: i32) -> u32 {
    (200 - percent.clamp(0, 100) as u32 * 3 / 2).max(50)
}

/// 这一拍水珠走到第几格；干燥时停在 0 格。
fn drop_phase(now: u32, percent: i32) -> u8 {
    if percent < DRY_PCT {
        0
    } else {
        (now / drop_period_ms(percent) % DROP_STEPS as u32) as u8
    }
}

/// 把雨量写成 `62%`，缓冲区至少 8 字节；越界值先夹回 0–100。
fn format_percent(percent: i32, buffer: &mut [u8; 8]) -> &str {
    let value = percent.clamp(0, 100) as u8;
    let mut len = 0;
    if value >= 100 {
        buffer[len] = b'1';
        buffer[len + 1] = b'0';
        buffer[len + 2] = b'0';
        len += 3;
    } else {
        if value >= 10 {
            buffer[len] = b'0' + value / 10;
            len += 1;
        }
        buffer[len] = b'0' + value % 10;
        len += 1;
    }
    buffer[len] = b'%';
    core::str::from_utf8(&buffer[..len + 1]).unwrap_or("?")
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
/// 页面：雨量。
static ROUTE_RAIN: PageRoute = PageRoute::Custom(&RAIN);
/// 雨量页实例。
static RAIN: Rain = Rain::new();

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
        label: Phrase::new("Rain", "雨量"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_RAIN,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_RAIN],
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

/// 当前页是不是雨量页：采样只在那一页做，别的页面不必白烧 ADC。
pub fn on_rain(page: Option<&'static PageRoute>) -> bool {
    page.is_some_and(|page| core::ptr::eq(page, &ROUTE_RAIN))
}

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
