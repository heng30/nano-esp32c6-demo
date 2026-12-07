//! 应用描述表：首页 → 声音页 / 设置菜单 / 关于页。
//!
//! 声音页把模板里的波形页换掉了：主循环每拍读一次声音传感器，状态写进
//! [`SOUND_LEVEL`]，页面 `on_tick` 发现状态变了就要求重画，所以屏上的电平条
//! 永远跟传感器听到的一致。摇杆按下翻转 [`SOUND_ENABLED`]（关掉检测时画面冻住、
//! 标题改成 `OFF`），长按确定退回首页。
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
    /// 是否在检测声音（摇杆按下翻转）；声音页自己写。
    SOUND_ENABLED: bool = true,
    /// 传感器此刻是否听到声音；主循环写，声音页读。
    SOUND_LEVEL: bool = false,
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

/// 动画每一步的时长（毫秒）。
const PHASE_MS: u32 = 120;
/// 电平条个数。
const BARS: usize = 5;
/// 一层动画的条数（相位循环 [`BAR_STEPS`] 档），每档给 [`BARS`] 根条的高度（像素）。
const BAR_STEPS: usize = 4;
/// 每档每根条的高度：看着像随机跳，其实写死，省掉随机源。
const BAR_HEIGHTS: [[u8; BARS]; BAR_STEPS] = [
    [10, 20, 8, 24, 14],
    [22, 8, 26, 12, 18],
    [8, 16, 12, 20, 10],
    [16, 26, 20, 8, 24],
];
/// 安静时的条高（像素），只留一根基线。
const QUIET_BAR_HEIGHT: u8 = 3;
/// 第一根条的左边界（像素）。
const BARS_X: i16 = 50;
/// 相邻两根条的间距（像素）。
const BAR_PITCH: i16 = 12;
/// 条的宽度（像素）。
const BAR_WIDTH: u16 = 8;
/// 条的基线 Y（像素），条从这里往上长。
const BARS_BASE_Y: i16 = 46;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct SoundState {
    /// 当前动画相位，`0..BAR_STEPS`。
    phase: u8,
    /// 上一次画出来的「检测开着吗」。
    enabled: bool,
    /// 上一次画出来的「有声音吗」。
    loud: bool,
}

/// 自绘页：麦克风 + 跳动的电平条，摇杆确定键翻转检测、长按确定返回。
struct Sound {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<SoundState>,
}

impl Sound {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(SoundState {
                phase: 0,
                enabled: true,
                loud: false,
            }),
        }
    }
}

impl CustomPageHandler for Sound {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        match event.action {
            InputAction::Ok => SOUND_ENABLED.set(!SOUND_ENABLED.get()),
            InputAction::Back => {
                ui.custom_request_close();
            }
            _ => {}
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let enabled = SOUND_ENABLED.get();
        let loud = SOUND_LEVEL.get();
        let mut state = self.state.get();
        // 关掉检测（或安静）时相位不再推进，画面就停在最后一帧上。
        let phase = if enabled && loud {
            (now / PHASE_MS % BAR_STEPS as u32) as u8
        } else {
            state.phase
        };
        if state.phase == phase && state.enabled == enabled && state.loud == loud {
            return false;
        }
        state.phase = phase;
        state.enabled = enabled;
        state.loud = loud;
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
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height();
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 左边是麦克风本体：拾音头 + 支架 + 立杆。
        frame.draw_rbox(14 + x_offset, 16, 18, 18, 6);
        frame.draw_vline(10 + x_offset, 30, 9);
        frame.draw_vline(36 + x_offset, 30, 9);
        frame.draw_hline(10 + x_offset, 38, 27);
        frame.draw_vline(23 + x_offset, 39, 7);

        // 右边是电平条：有声音时按相位表跳，安静时只剩基线。
        let heights = if state.loud && state.enabled {
            BAR_HEIGHTS[state.phase as usize]
        } else {
            [QUIET_BAR_HEIGHT; BARS]
        };
        for (index, &bar_height) in heights.iter().enumerate() {
            let x = BARS_X + index as i16 * BAR_PITCH + x_offset;
            frame.draw_box(x, BARS_BASE_Y - bar_height as i16, BAR_WIDTH, bar_height as u16);
        }

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        frame.draw_text(
            2 + x_offset,
            0,
            if state.enabled { "SOUND ON" } else { "SOUND OFF" },
        );
        frame.draw_text(
            2 + x_offset,
            48,
            if !state.enabled {
                "PAUSED"
            } else if state.loud {
                "LOUD"
            } else {
                "SILENT"
            },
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
/// 页面：声音。
static ROUTE_SOUND: PageRoute = PageRoute::Custom(&SOUND);
/// 声音页实例。
static SOUND: Sound = Sound::new();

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
        target: &ROUTE_SOUND,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_SOUND],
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
