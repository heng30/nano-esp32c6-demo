//! 应用描述表：首页 → 整流桥页 / 设置菜单 / 关于页。
//!
//! 整流桥页把模板里的波形页换掉了，一条实线把它分成上下两半：
//! 上半是 GPIO7 / GPIO6 交替输出的半波——正半周由 GPIO7 出（实线）、负半周由 GPIO6 出
//! （隔列画），每个过零点换一个引脚，连起来是一串拱门；
//! 下半是 GPIO4 实测出来的真实曲线（环形缓冲 64 点，2 px 一点），再叠一条横贯全屏的虚线
//! 表示有效电压（同一个缓冲的平均值）。
//! 上半走 [`crate::ac::sine_at`] 的理论相位，下半是硬件读数，两者对不上就是接线有问题。
//! 设置项的「模拟 flash」就是内存里的 [`Shared`] 单元，断电不保留。

use kk_ui::{
    App, BoolBinding, CustomPageHandler, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow,
    InputAction, InputEvent, IntBinding, MenuAction, MenuItem, MenuPage, PageRoute, Phrase,
    Runtime, Shared, Texts,
    icons::{ICON_ABOUT, ICON_SETTINGS, ICON_WAVE},
};

use crate::ac;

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
    /// 整流桥输出的瞬时毫伏；主循环每拍读 GPIO4 写进来，整流桥页读。
    DC_MV: u16 = 0,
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

/// 上部拱门的基线 Y，两路半波都从这条线往上长。
const AC_BASE_Y: i16 = 38;
/// 拱门高度（像素），对应单路满幅 3.3 V。
const AC_HEIGHT: i16 = 18;
/// 中间分隔实线 Y。
const SPLIT_Y: i16 = 40;
/// 下部区域基线 Y，实测曲线从这里往上长。
const DC_BASE_Y: i16 = 63;
/// 下部波形高度（像素），对应 ADC 满量程 [`ac::FULL_MV`]。
const DC_HEIGHT: i16 = 21;
/// 实测曲线的采样点数：2 px 一点，正好铺满 128 px。
const TRACE_POINTS: usize = 64;
/// 采样与重画步进（毫秒）：1 Hz 的波形 20 ms 挪约 1.3 像素，看着是连续滚动。
const VIS_MS: u32 = 20;
/// 有效电压虚线的打点步长（像素）。
const DASH_STEP: i16 = 4;
/// 有效电压虚线的每段长度（像素）。
const DASH_LEN: u16 = 2;
/// 右侧读数列（像素）。
const DC_TEXT_X: i16 = 64;

/// 自绘页的帧间状态。
#[derive(Clone, Copy)]
struct BridgeState {
    /// 当前采样步号（`now / VIS_MS`），画波形时再换算回毫秒。
    tick: u32,
    /// 实测毫伏的环形缓冲，最新的点写在 `head - 1` 处。
    trace: [u16; TRACE_POINTS],
    /// 下一个写入位置。
    head: u8,
    /// 环形缓冲的平均值，有效电压虚线与右上角数字都用它。
    avg: u16,
}

/// 自绘页：两路交替输出的半波 + 整流后的实测曲线，摇杆确定键 / 长按返回关闭。
struct Bridge {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<BridgeState>,
}

impl Bridge {
    /// 初始状态；`tick` 用 `u32::MAX` 占位，第一拍一定重画。
    const fn new() -> Self {
        Self {
            state: Shared::new(BridgeState {
                tick: u32::MAX,
                trace: [0; TRACE_POINTS],
                head: 0,
                avg: 0,
            }),
        }
    }
}

impl CustomPageHandler for Bridge {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let tick = now / VIS_MS;
        let mut state = self.state.get();
        if state.tick == tick {
            return false;
        }
        state.tick = tick;
        // 每步往环形缓冲里塞一个实测点，顺手算出平均：64 次加法对 50 fps 不算事。
        state.trace[state.head as usize] = DC_MV.get();
        state.head = ((state.head as usize + 1) % TRACE_POINTS) as u8;
        let sum: u32 = state.trace.iter().map(|value| *value as u32).sum();
        state.avg = (sum / TRACE_POINTS as u32) as u16;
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
        let when = state.tick.wrapping_mul(VIS_MS);
        let frame: &mut Frame<'_> = ui.frame_mut();
        let (width, height) = (frame.width(), frame.height());
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 上部：GPIO7 与 GPIO6 交替输出半波，每个过零点换一个引脚，画出来是一串拱门。
        let mut previous = AC_BASE_Y;
        for x in 0..width {
            let sine = ac::sine_at(x, when);
            let y = AC_BASE_Y - sine.abs() * AC_HEIGHT / ac::AMPLITUDE;
            if x != 0 {
                // 正半周由 GPIO7 出（实线），负半周由 GPIO6 出（隔列画，虚线感）；
                // 交替点正好是过零点，所以两种线型接不上是正常的。
                if sine >= 0 || x % 2 == 0 {
                    frame.draw_line(x - 1 + x_offset, previous, x + x_offset, y);
                }
            }
            previous = y;
        }

        // 中间实线：上半是 GPIO 的输出，下半是整流桥之后的电压。
        frame.draw_hline(x_offset, SPLIT_Y, width as u16);

        // 下部：GPIO4 实测曲线。环形缓冲里最旧的画左边、最新的画右边。
        let mut previous = DC_BASE_Y;
        for index in 0..TRACE_POINTS {
            let mv = state.trace[(state.head as usize + index) % TRACE_POINTS];
            let y = dc_level(mv);
            let x = index as i16 * (width / TRACE_POINTS as i16);
            if index != 0 {
                frame.draw_line(x - 2 + x_offset, previous, x + x_offset, y);
            }
            previous = y;
        }

        // 有效电压：环形缓冲的平均值，横贯全屏的虚线。
        let level = dc_level(state.avg);
        for x in (0..width).step_by(DASH_STEP as usize) {
            frame.draw_hline(x + x_offset, level, DASH_LEN);
        }

        // 转场时页面会横向平移，文字要跟着 x_offset 走，否则两页的文字会重叠。
        frame.draw_text(x_offset, 0, "AC 1Hz");
        frame.draw_text(DC_TEXT_X + x_offset, 0, "DC");
        let mut text = [0u8; 6];
        frame.draw_text(
            DC_TEXT_X + 16 + x_offset,
            0,
            volts_text(state.avg, &mut text),
        );
        frame.reset_clip();
    }
}

/// 毫伏映射成下部区域的 Y；超过满量程就贴到底。
fn dc_level(mv: u16) -> i16 {
    let mv = mv.min(ac::FULL_MV) as i32;
    DC_BASE_Y - (mv * DC_HEIGHT as i32 / ac::FULL_MV as i32) as i16
}

/// 把毫伏写成定长 `1.85V`；超过 9.999 V 的读数按满格显示。
fn volts_text(mv: u16, buf: &mut [u8; 6]) -> &str {
    let mv = mv.min(9999);
    buf[0] = b'0' + (mv / 1000) as u8;
    buf[1] = b'.';
    buf[2] = b'0' + (mv / 100 % 10) as u8;
    buf[3] = b'0' + (mv / 10 % 10) as u8;
    buf[4] = b'V';
    core::str::from_utf8(&buf[..5]).unwrap_or("?")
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
/// 页面：整流桥。
static ROUTE_BRIDGE: PageRoute = PageRoute::Custom(&BRIDGE);
/// 整流桥页实例。
static BRIDGE: Bridge = Bridge::new();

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

/// 首页入口：整流桥排第一，开机光标就停在它上面。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("Bridge", "整流桥"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_BRIDGE,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_BRIDGE],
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
