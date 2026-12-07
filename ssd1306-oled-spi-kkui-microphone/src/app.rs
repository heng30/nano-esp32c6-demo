//! 应用描述表：首页 → 麦克风页 / 设置菜单 / 关于页。
//!
//! 麦克风页把模板里的波形页换掉了：主循环每拍采一段 AO 推进 [`TRACE`]，页面 `on_tick`
//! 发现滚动缓冲或状态变了就要一帧，所以屏上的波形是真空的采样、不是合成曲线；
//! 摇杆按下翻转 [`RECORDING`] 起停采样，长按确定退回首页。
//! 设置项的「模拟 flash」就是内存里的 [`Shared`] 单元，断电不保留。

use defmt::info;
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

/// 示波器滚动缓冲的列数，等于屏宽。
const TRACE_COLS: usize = crate::display::WIDTH as usize;
/// 音量百分比对应的峰值偏移（mV）：喊到这儿就算 100 %。
const LEVEL_FULL_MV: i32 = 600;
/// 音量低通分母：新值占 1/4。
const LEVEL_DIV: i32 = 4;
/// 波形区的中心 Y（像素），上下各留 16 px，正好塞进两条文字行之间。
const WAVE_CENTER: i16 = 32;
/// DO 指示灯外框左上角 X 与边长（像素）。
const LAMP_X: i16 = 112;
const LAMP_SIZE: u16 = 10;

/// 示波器滚动缓冲。
#[derive(Clone, Copy)]
pub struct Trace {
    /// 每列相对波形中心的纵向偏移（像素，正数向下）。
    columns: [i8; TRACE_COLS],
    /// 下一次写入的列，同时也是最旧的一列。
    cursor: u8,
}

impl Trace {
    /// 空缓冲。
    const EMPTY: Self = Self {
        columns: [0; TRACE_COLS],
        cursor: 0,
    };
}

kk_ui::shared! {
    /// 屏幕亮度百分比。
    BRIGHTNESS: i32 = 80,
    /// 演示开关。
    DEMO_SWITCH: bool = true,
    /// 是否在采样（摇杆按下翻转）。
    RECORDING: bool = false,
    /// 示波器滚动缓冲。
    TRACE: Trace = Trace::EMPTY,
    /// 平滑后的音量百分比（0–100）。
    LEVEL: i32 = 0,
    /// 模块 DO 的状态：`true` = 超过阈值。
    SOUND: bool = false,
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
    SENSOR_TEXT = "Mic AO/DO",
}

/// 把一拍采样推进滚动缓冲，同时更新音量与 DO 状态。
pub fn push_samples(columns: &[i8], peak_mv: i32, sound: bool) {
    let mut trace = TRACE.get();
    for column in columns {
        trace.columns[trace.cursor as usize] = *column;
        trace.cursor = ((trace.cursor as usize + 1) % TRACE_COLS) as u8;
    }
    TRACE.set(trace);
    let target = (peak_mv * 100 / LEVEL_FULL_MV).clamp(0, 100);
    LEVEL.set(LEVEL.get() + (target - LEVEL.get()) / LEVEL_DIV);
    SOUND.set(sound);
}

/// 自绘页的帧间状态：只留判断「要不要重画」需要的量。
#[derive(Clone, Copy)]
struct MicState {
    /// 上一次画出来时的写指针。
    cursor: u8,
    /// 上一次画出来时是否在采样。
    running: bool,
    /// 上一次画出来的音量。
    level: i32,
    /// 上一次画出来的 DO 状态。
    sound: bool,
}

/// 自绘页：滚动示波波形 + 音量 + DO 指示灯。
struct Mic {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<MicState>,
}

impl Mic {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(MicState {
                cursor: 0,
                running: false,
                level: -1,
                sound: false,
            }),
        }
    }
}

impl CustomPageHandler for Mic {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        match event.action {
            // 按下 = 起停采样，不退出页面；长按确定在库那边折成 Back。
            InputAction::Ok => {
                let running = !RECORDING.get();
                RECORDING.set(running);
                info!("mic recording={}", running);
            }
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let trace = TRACE.get();
        let running = RECORDING.get();
        let level = LEVEL.get();
        let sound = SOUND.get();
        let state = self.state.get();
        if state.cursor == trace.cursor
            && state.running == running
            && state.level == level
            && state.sound == sound
        {
            return false;
        }
        self.state.set(MicState {
            cursor: trace.cursor,
            running,
            level,
            sound,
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
        let trace = TRACE.get();
        let frame: &mut Frame<'_> = ui.frame_mut();
        let (width, height) = (frame.width(), frame.height());
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 转场时页面会横向平移，所有坐标都要跟着 x_offset 走。
        frame.draw_text(2 + x_offset, 0, "MIC");
        let running = if state.running { "REC" } else { "PAUSE" };
        frame.draw_text(
            width - frame.text_width(running) as i16 - 2 + x_offset,
            0,
            running,
        );

        // 波形：从最旧的一列画到最新的一列，新采样永远在右边出现。
        let mut previous_y = WAVE_CENTER;
        for x in 0..width {
            let index = (state.cursor as usize + x as usize) % TRACE_COLS;
            let y = WAVE_CENTER + trace.columns[index] as i16;
            if x != 0 {
                frame.draw_line(x - 1 + x_offset, previous_y, x + x_offset, y);
            }
            previous_y = y;
        }

        // 底部：音量百分比 + DO 指示灯，实心 = 模块比较器判到有声音。
        let mut text = [0u8; 8];
        frame.draw_text(
            2 + x_offset,
            height - 16,
            format_level(state.level, &mut text),
        );
        frame.draw_frame(LAMP_X + x_offset, height - 14, LAMP_SIZE, LAMP_SIZE);
        if state.sound {
            frame.draw_box(
                LAMP_X + 3 + x_offset,
                height - 11,
                LAMP_SIZE - 6,
                LAMP_SIZE - 6,
            );
        }
        frame.reset_clip();
    }
}

/// 把音量写成 `LV 62%`，缓冲区至少 8 字节；越界值先夹回 0–100。
fn format_level(level: i32, buffer: &mut [u8; 8]) -> &str {
    let value = level.clamp(0, 100) as u8;
    buffer[0] = b'L';
    buffer[1] = b'V';
    buffer[2] = b' ';
    let mut len = 3;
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
/// 页面：麦克风。
static ROUTE_MIC: PageRoute = PageRoute::Custom(&MIC);
/// 麦克风页实例。
static MIC: Mic = Mic::new();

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
        label: Phrase::new("Sound", "声音"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_MIC,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_MIC],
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

/// 当前页是不是麦克风页：采样只在那一页做，别的页面不必白烧 ADC。
pub fn on_mic(page: Option<&'static PageRoute>) -> bool {
    page.is_some_and(|page| core::ptr::eq(page, &ROUTE_MIC))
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
