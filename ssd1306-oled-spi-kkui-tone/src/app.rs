//! 应用描述表：首页 → 音调页 / 设置菜单 / 关于页。
//!
//! 音调页把模板里的波形页换掉了：停在音调页且处于播放状态时，主循环按 [`tone_step`]
//! 的节拍换音、并让 LEDC 在 GPIO6 上出对应频率的方波，同时把「这一拍响不响、响第几个
//! 半音」写进 [`TONE_ON`] / [`TONE_NOTE`]，页面 `on_tick` 发现状态变了就重画，
//! 所以屏上的蜂鸣器、声波、音名跟耳朵听到的是同一拍。
//! 摇杆确定键切播放 / 暂停（进页面默认停），长按确定（= 返回）退回首页。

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
    /// 这一拍是否在响；主循环写，音调页读。
    TONE_ON: bool = false,
    /// 这一拍的半音下标，`0..12`（C4 起一个八度）；主循环写，音调页读。
    TONE_NOTE: u8 = 0,
    /// 音调页是否处于播放状态；默认停，进页重定清，确定键翻转，主循环读。
    TONE_PLAYING: bool = false,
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

/// 音调页在 [`APP::routes`] 里的下标 + 1。
pub const TONE_SLOT: u8 = 4;
/// 一个半音响多久（毫秒）。
const NOTE_ON_MS: u32 = 220;
/// 两个半音之间的停顿（毫秒）。
const NOTE_GAP_MS: u32 = 60;
/// 一个八度的半音数。
pub const SEMITONE_COUNT: u8 = 12;

/// 十二平均律频率（Hz）：C4 起一个八度，`262 * 2^(n/12)` 四舍五入。
pub const NOTE_HZ: [u32; SEMITONE_COUNT as usize] =
    [262, 277, 294, 311, 330, 349, 370, 392, 415, 440, 466, 494];
/// 半音音名，下标与 [`NOTE_HZ`] 对齐。
const NOTE_NAMES: [&str; SEMITONE_COUNT as usize] = [
    "C4", "C#4", "D4", "D#4", "E4", "F4", "F#4", "G4", "G#4", "A4", "A#4", "B4",
];
/// 半音频率的显示文本，下标与 [`NOTE_HZ`] 对齐。
const NOTE_HZ_TEXT: [&str; SEMITONE_COUNT as usize] = [
    "262Hz", "277Hz", "294Hz", "311Hz", "330Hz", "349Hz", "370Hz", "392Hz", "415Hz", "440Hz",
    "466Hz", "494Hz",
];

/// 按累计播放时间算这一拍响不响、响第几个半音：半音阶升一个八度再降回来，循环。
pub fn tone_step(progress: u32) -> (bool, u8) {
    let period = NOTE_ON_MS + NOTE_GAP_MS;
    let step = progress / period;
    let index = (step % SEMITONE_COUNT as u32) as u8;
    let note = if (step / SEMITONE_COUNT as u32) % 2 == 1 {
        SEMITONE_COUNT - 1 - index
    } else {
        index
    };
    (progress % period < NOTE_ON_MS, note)
}

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct ToneState {
    /// 上一次画出来的播放状态。
    playing: bool,
    /// 上一次画出来的响/停。
    on: bool,
    /// 上一次画出来的半音下标。
    note: u8,
}

/// 自绘页：无源蜂鸣器随方波振动，屏上同步画膜片、声波与音名。
struct Tone {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<ToneState>,
}

impl Tone {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(ToneState {
                playing: false,
                on: false,
                note: 0,
            }),
        }
    }
}

impl CustomPageHandler for Tone {
    fn on_enter(&self, _ui: &mut Runtime, _page: &'static PageRoute) {
        TONE_PLAYING.set(false);
    }

    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        match event.action {
            InputAction::Ok => TONE_PLAYING.set(!TONE_PLAYING.get()),
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, _now: u32) -> bool {
        let mut state = self.state.get();
        let (playing, on, note) = (TONE_PLAYING.get(), TONE_ON.get(), TONE_NOTE.get());
        if state.playing == playing && state.on == on && state.note == note {
            return false;
        }
        state.playing = playing;
        state.on = on;
        state.note = note;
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
        let (playing, on, note) = (TONE_PLAYING.get(), TONE_ON.get(), TONE_NOTE.get());
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);
        let left = x_offset;

        // 无源蜂鸣器：圆形壳体 + 两条引脚，响的时候膜片实心、右侧冒三层声波。
        frame.draw_circle(28 + left, 28, 12);
        if on {
            frame.draw_disc(28 + left, 28, 4);
        }
        frame.draw_vline(23 + left, 40, 9);
        frame.draw_vline(33 + left, 40, 9);
        if on {
            for (x, half) in [(42, 5), (48, 8)] {
                frame.draw_line(x + left, 28 - half, x + 3 + left, 28);
                frame.draw_line(x + 3 + left, 28, x + left, 28 + half);
            }
        }

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        frame.draw_text(56 + left, 0, "TONE");
        frame.draw_text(56 + left, 16, NOTE_NAMES[note as usize]);
        frame.draw_text(56 + left, 32, NOTE_HZ_TEXT[note as usize]);
        frame.draw_text(56 + left, 48, if playing { "PLAYING" } else { "PAUSED" });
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
/// 页面：音调。
static ROUTE_TONE: PageRoute = PageRoute::Custom(&TONE);
/// 音调页实例。
static TONE: Tone = Tone::new();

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
        label: Phrase::new("Tone", "音调"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_TONE,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_TONE],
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
