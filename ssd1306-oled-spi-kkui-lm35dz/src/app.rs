//! 应用描述表：首页 → 温度页 / 设置菜单 / 关于页。
//!
//! 温度页把模板里的波形页换掉了：主循环每拍把 LM35DZ 的读数写进 [`TEMP_DECI`]，
//! 页面 `on_tick` 发现温度变了才要求重画，所以温度计的水银柱和数字永远跟传感器同步。
//! 页面自己捎带记着这一趟的最小 / 最大值，退出再进来就重新统计。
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
    /// LM35DZ 当前温度，单位 0.1 °C；主循环写，温度页读。
    TEMP_DECI: i32 = 0,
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
    SENSOR_TEXT = "LM35DZ",
}

/// 温度计管身左边界（像素）。
const TUBE_X: i16 = 13;
/// 温度计管身宽度（像素）。
const TUBE_W: u16 = 9;
/// 管身顶部 Y，对应 [`SCALE_MAX_DECI`]。
const TUBE_TOP: i16 = 8;
/// 管身底部 Y，对应 [`SCALE_MIN_DECI`]，再往下被球泡盖住。
const TUBE_BOTTOM: i16 = 44;
/// 球泡圆心与半径。
const BULB_X: i16 = 16;
const BULB_Y: i16 = 50;
const BULB_R: u16 = 7;
/// 水银柱在管身里占的横向范围（`TUBE_X + 2 ..= TUBE_X + 6`）。
const MERCURY_INSET: i16 = 2;
/// 水银柱宽度（像素）。
const MERCURY_W: i16 = 5;
/// 刻度范围：0–100 °C 铺满整根管子，超出就顶到头。
const SCALE_MIN_DECI: i32 = 0;
const SCALE_MAX_DECI: i32 = 1000;
/// 刻度线长度（像素），画在管身右侧。
const TICK_LEN: u16 = 3;
/// 右侧文字列（像素）。
const TEXT_X: i16 = 28;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct TempState {
    /// 上一次画出来的温度（0.1 °C），用来判断这一拍要不要重画。
    deci: i32,
    /// 进页面以来的最低温度（0.1 °C）。
    min: i32,
    /// 进页面以来的最高温度（0.1 °C）。
    max: i32,
}

/// 自绘页：温度计 + 数字，摇杆确定键 / 长按返回关闭。
struct Temp {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<TempState>,
}

impl Temp {
    /// 初始状态；`min` / `max` 先用 `i32::MAX` / `MIN` 占位，第一拍就会被真实读数顶掉。
    const fn new() -> Self {
        Self {
            state: Shared::new(TempState {
                deci: i32::MIN,
                min: i32::MAX,
                max: i32::MIN,
            }),
        }
    }
}

// 温度计的 0 °C 在管底、100 °C 在管顶，水银柱的顶端按线性插值往上走。
impl CustomPageHandler for Temp {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let deci = TEMP_DECI.get();
        let previous = self.state.get();
        // 首拍时 min/max 还是占位值，这一拍会顺带把范围拉到真实读数上，所以要重画。
        let state = TempState {
            deci,
            min: previous.min.min(deci),
            max: previous.max.max(deci),
        };
        self.state.set(state);
        state.deci != previous.deci || state.min != previous.min || state.max != previous.max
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

        // 管身与球泡：管底那几行会被球泡圆周盖住，看起来就是一根连起来的温度计。
        frame.draw_frame(
            TUBE_X + x_offset,
            TUBE_TOP,
            TUBE_W,
            (TUBE_BOTTOM - TUBE_TOP) as u16,
        );
        frame.draw_circle(BULB_X + x_offset, BULB_Y, BULB_R);

        // 水银柱：球泡填实，管身里一条竖条从当前温度顶到管底。
        let level = mercury_y(state.deci);
        frame.draw_disc(BULB_X + x_offset, BULB_Y, BULB_R - 1);
        for x in MERCURY_INSET..MERCURY_INSET + MERCURY_W {
            frame.draw_vline(
                TUBE_X + x + x_offset,
                level,
                (TUBE_BOTTOM - level + 1) as u16,
            );
        }

        // 0 / 25 / 50 / 75 / 100 °C 五道刻度，位置与柱子同一套映射。
        for step in 0..=4 {
            let deci = SCALE_MIN_DECI + (SCALE_MAX_DECI - SCALE_MIN_DECI) * step / 4;
            frame.draw_hline(
                TUBE_X + TUBE_W as i16 + 1 + x_offset,
                mercury_y(deci),
                TICK_LEN,
            );
        }

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        let mut text = [0u8; 16];
        frame.draw_text(TEXT_X + x_offset, 0, "TEMP");
        frame.draw_text(
            TEXT_X + x_offset,
            16,
            format_temp("", state.deci, &mut text),
        );
        let mut text = [0u8; 16];
        frame.draw_text(
            TEXT_X + x_offset,
            32,
            format_temp("MIN ", state.min, &mut text),
        );
        let mut text = [0u8; 16];
        frame.draw_text(
            TEXT_X + x_offset,
            48,
            format_temp("MAX ", state.max, &mut text),
        );
        frame.reset_clip();
    }
}

/// 把温度（0.1 °C）映射成水银柱顶端的 Y，超出量程就贴到管子两端。
fn mercury_y(deci: i32) -> i16 {
    let clamped = deci.clamp(SCALE_MIN_DECI, SCALE_MAX_DECI) - SCALE_MIN_DECI;
    let span = (TUBE_BOTTOM - TUBE_TOP) as i32;
    TUBE_BOTTOM - (clamped * span / (SCALE_MAX_DECI - SCALE_MIN_DECI)) as i16
}

/// 把 `label` 与温度（0.1 °C）写成 `MIN 24.1C`，缓冲区至少 16 字节；超长时按写满截断。
fn format_temp<'a>(label: &str, deci: i32, buffer: &'a mut [u8; 16]) -> &'a str {
    let mut len = label.len().min(buffer.len());
    buffer[..len].copy_from_slice(&label.as_bytes()[..len]);
    let value = deci.clamp(-999, 9999);
    let magnitude = value.unsigned_abs();
    if value < 0 {
        buffer[len] = b'-';
        len += 1;
    }
    // 小数点是「0.1 °C」那一档，整数部分得先砍掉最后一位再逐位吐出来。
    let whole = magnitude / 10;
    let mut divisor = 1000;
    let mut started = false;
    while divisor > 0 {
        let digit = (whole / divisor) % 10;
        if digit != 0 || started || divisor == 1 {
            buffer[len] = b'0' + digit as u8;
            len += 1;
            started = true;
        }
        divisor /= 10;
    }
    buffer[len] = b'.';
    buffer[len + 1] = b'0' + (magnitude % 10) as u8;
    buffer[len + 2] = b'C';
    len += 3;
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
/// 页面：温度。
static ROUTE_TEMP: PageRoute = PageRoute::Custom(&TEMP);
/// 温度页实例。
static TEMP: Temp = Temp::new();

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
        label: Phrase::new("Temp", "温度"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_TEMP,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_TEMP],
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
