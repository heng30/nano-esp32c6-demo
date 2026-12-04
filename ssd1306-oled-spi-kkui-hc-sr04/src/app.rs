//! 应用描述表：首页 → 测距自绘页 / 设置菜单 / 关于页。
//!
//! 测距页把模板里的波形页换掉了：上半是声波从发射端打到目标墙再回来的动画，
//! 目标墙的横坐标按读数线性移动，右上角是距离、左下角是回波宽度。
//! 加页面就往这里加条目：一个 `PageRoute` 静态 + 表项，再把路由登记进 [`App::routes`]
//! 供初始化校验。设置项的「模拟 flash」就是内存里的 [`Shared`] 单元，断电不保留。

use kk_ui::{
    App, BoolBinding, CustomPageHandler, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow,
    InputAction, InputEvent, IntBinding, MenuAction, MenuItem, MenuPage, PageRoute, Phrase,
    Runtime, Shared, Texts,
    icons::{ICON_ABOUT, ICON_SETTINGS, ICON_WAVE},
};

use crate::sonar::{self, Reading};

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
    SENSOR_TEXT = "HC-SR04",
}

/// 动画每格的时长（毫秒）。
const ANIM_MS: u32 = 45;
/// 一程动画的格数：去程与回程各走这么多格。
const ANIM_FRAMES: u16 = 10;
/// 声波走的基线 y；上下各留一行 16 px 的字。
const BEAM_Y: i16 = 32;
/// 发射端的圆心 x。
const SENSOR_X: i16 = 8;
/// 目标墙能画到的最右 x。
const WALL_MAX_X: i16 = 122;
/// 画布对应到的最远距离（cm）：再远的墙都贴在右边缘。
const SCALE_CM: u16 = 200;

/// 自绘页的帧间状态，用来判断这一拍要不要重画。
#[derive(Clone, Copy, PartialEq, Eq)]
struct SonarState {
    /// 动画帧号。
    anim: u16,
    /// 上一次画过的读数。
    reading: Reading,
}

/// 自绘页：声波往返动画 + 距离读数，摇杆确定键 / 长按返回关闭。
struct SonarPage {
    /// 帧间状态；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<SonarState>,
}

impl SonarPage {
    /// 初始状态。
    const fn new() -> Self {
        Self {
            state: Shared::new(SonarState {
                anim: 0,
                reading: Reading::idle(),
            }),
        }
    }
}

impl CustomPageHandler for SonarPage {
    fn on_input(&self, ui: &mut Runtime, _page: &'static PageRoute, event: InputEvent) {
        if matches!(event.action, InputAction::Ok | InputAction::Back) {
            ui.custom_request_close();
        }
    }

    fn on_tick(&self, _ui: &mut Runtime, _page: &'static PageRoute, now: u32) -> bool {
        let state = SonarState {
            anim: (now / ANIM_MS) as u16,
            reading: sonar::VIEW.get(),
        };
        if state == self.state.get() {
            return false;
        }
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
        let (width, height) = (frame.width(), frame.height());
        frame.set_clip(clip_x, 0, clip_width, height as u16);

        // 第一行：左边是传感器型号，右边右对齐读数。
        frame.draw_text(2 + x_offset, 0, "HC-SR04");
        let value = match state.reading.echo {
            true => ValueText::new(state.reading.cm),
            false => ValueText::blank(),
        };
        let value_x = width - frame.text_width(value.as_str()) as i16 - 2;
        frame.draw_text(value_x + x_offset, 0, value.as_str());

        // 声波基线 + 发射端。
        frame.draw_hline(SENSOR_X + x_offset, BEAM_Y, (WALL_MAX_X - SENSOR_X) as u16);
        frame.draw_vline(SENSOR_X + x_offset, BEAM_Y - 4, 9);
        frame.draw_disc(SENSOR_X + x_offset, BEAM_Y, 2);

        // 目标墙：回波正常时是实线，量程外是右边缘的点线。
        let wall = wall_x(&state.reading);
        if state.reading.echo {
            frame.draw_vline(wall + x_offset, BEAM_Y - 12, 25);
            frame.draw_vline(wall + x_offset + 1, BEAM_Y - 12, 25);
        } else {
            let mut dy = -12;
            while dy <= 12 {
                frame.draw_pixel(WALL_MAX_X + x_offset, BEAM_Y + dy);
                dy += 4;
            }
        }

        // 脉冲：一格一格从发射端走到墙上再走回来。
        let travel = (wall - SENSOR_X - 2).max(4);
        let step = state.anim % (2 * ANIM_FRAMES);
        let done = if step < ANIM_FRAMES {
            step
        } else {
            2 * ANIM_FRAMES - step
        };
        let ping_x = SENSOR_X + 2 + travel * done as i16 / ANIM_FRAMES as i16;
        frame.draw_pixel(ping_x + x_offset, BEAM_Y - 3);
        frame.draw_pixel(ping_x + x_offset, BEAM_Y - 2);
        frame.draw_pixel(ping_x + x_offset + 1, BEAM_Y - 3);
        frame.draw_pixel(ping_x + x_offset + 1, BEAM_Y - 2);
        frame.draw_pixel(ping_x + x_offset, BEAM_Y - 1);

        // 第二行：回波宽度与状态。
        let status = match state.reading.echo {
            true => "ECHO OK",
            false => "NO ECHO",
        };
        frame.draw_text(2 + x_offset, height - 16, status);
        if state.reading.micros > 0 {
            let micros = MicrosText::new(state.reading.micros);
            let micros_x = width - frame.text_width(micros.as_str()) as i16 - 2;
            frame.draw_text(micros_x + x_offset, height - 16, micros.as_str());
        }
        frame.reset_clip();
    }
}

/// 读数映射到目标墙的 x：线性压缩到 [`SENSOR_X`]..[`WALL_MAX_X`]。
fn wall_x(reading: &Reading) -> i16 {
    let cm = reading.cm.min(SCALE_CM) as i32;
    let span = (WALL_MAX_X - SENSOR_X - 2) as i32;
    SENSOR_X + 2 + (span * cm / SCALE_CM as i32) as i16
}

/// 距离读数的小缓冲：库不格式化数字，自己写。
struct ValueText {
    /// 内容字节，未用部分补 0。
    bytes: [u8; 8],
}

impl ValueText {
    /// `"123cm"`；超过三位数时直接取后三位没有意义，量程就 4 m。
    fn new(cm: u16) -> Self {
        let mut bytes = [0u8; 8];
        let mut cursor = 0;
        let hundreds = cm / 100;
        if hundreds > 0 {
            bytes[cursor] = b'0' + hundreds as u8;
            cursor += 1;
        }
        if cm >= 10 {
            bytes[cursor] = b'0' + (cm / 10 % 10) as u8;
            cursor += 1;
        }
        bytes[cursor] = b'0' + (cm % 10) as u8;
        cursor += 1;
        bytes[cursor..cursor + 2].copy_from_slice(b"cm");
        Self { bytes }
    }

    /// 没有回波时的占位。
    fn blank() -> Self {
        let mut bytes = [0u8; 8];
        bytes[..3].copy_from_slice(b"---");
        Self { bytes }
    }

    /// 裁到第一个 0。
    fn as_str(&self) -> &str {
        let end = self.bytes.iter().position(|b| *b == 0).unwrap_or(0);
        core::str::from_utf8(&self.bytes[..end]).unwrap_or("?")
    }
}

/// 回波宽度的小缓冲。
struct MicrosText {
    /// 内容字节，未用部分补 0。
    bytes: [u8; 10],
}

impl MicrosText {
    /// `"1234us"`。
    fn new(micros: u32) -> Self {
        let mut bytes = [0u8; 10];
        let mut digits = [0u8; 6];
        let mut count = 0;
        let mut rest = micros;
        loop {
            digits[count] = b'0' + (rest % 10) as u8;
            rest /= 10;
            count += 1;
            if rest == 0 {
                break;
            }
        }
        for (index, slot) in bytes[..count].iter_mut().enumerate() {
            *slot = digits[count - 1 - index];
        }
        bytes[count..count + 2].copy_from_slice(b"us");
        Self { bytes }
    }

    /// 裁到第一个 0。
    fn as_str(&self) -> &str {
        let end = self.bytes.iter().position(|b| *b == 0).unwrap_or(0);
        core::str::from_utf8(&self.bytes[..end]).unwrap_or("?")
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
/// 页面：超声测距。
pub static ROUTE_SONAR: PageRoute = PageRoute::Custom(&SONAR_PAGE);
/// 测距页实例。
static SONAR_PAGE: SonarPage = SonarPage::new();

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

/// 首页入口；第一项就是默认选中项，所以测距页放最前。
static HOME_ITEMS: [HomeItem; 3] = [
    HomeItem {
        label: Phrase::new("Sonar", "测距"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_SONAR,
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
    routes: &[&ROUTE_HOME, &ROUTE_SETTINGS, &ROUTE_ABOUT, &ROUTE_SONAR],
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

/// 当前是不是停在测距页；测一次会阻塞几十毫秒，不在这一页就不测。
pub fn on_sonar(page: Option<&'static PageRoute>) -> bool {
    page.is_some_and(|page| core::ptr::eq(page, &ROUTE_SONAR))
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
