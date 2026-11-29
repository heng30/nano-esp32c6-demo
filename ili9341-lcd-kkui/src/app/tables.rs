//! 应用描述表：路由、页面数据、绑定、事件编号与静态文案。
//!
//! 页面之间用 `&ROUTE_XXX` 句柄互相引用，`App.routes` 只是供初始化校验的无序清单。

use kk_ui::anim_icons::{ACTIVITY_32, PLAY_BUTTON_CIRCLED_SCALE_32};
use kk_ui::{
    App, BitsBinding, BoolBinding, ChipBinding, ChoiceBinding, ConfirmDesc, HomeIcon, HomeItem,
    HomePage, InfoPage, InfoRow, IntBinding, LineInput, LineInputBinding, MenuAction, MenuItem,
    MenuPage, PageRoute, Phrase, Texts,
    icons::{ICON_ABOUT, ICON_MONITOR, ICON_SETTINGS, ICON_WAVE},
};

use super::anims::Anims;
use super::gadgets::Gadgets;
use super::icons::Icons;
use super::math::MathPage;
use super::runtime::RuntimePage;
use super::wave::Wave;

kk_ui::event_ids! {
    /// 事件：亮度改变。
    EVENT_BRIGHTNESS_CHANGED,
    /// 事件：开关改变。
    EVENT_SWITCH_CHANGED,
    /// 事件：动画间隔改变。
    EVENT_INTERVAL_CHANGED,
    /// 事件：确认恢复默认。
    EVENT_RESET_CONFIRMED,
    /// 事件：取消恢复默认。
    EVENT_RESET_CANCELLED,
    /// 事件：弹出消息框。
    EVENT_SHOW_MESSAGE,
    /// 事件：消息框已确认。
    EVENT_MESSAGE_ACKNOWLEDGED,
    /// 事件：条目可见性改变。
    EVENT_ADVANCED_VISIBILITY_CHANGED,
    /// 事件：条目禁用改变。
    EVENT_DEMO_LOCK_CHANGED,
    /// 事件：普通操作示例。
    EVENT_ADVANCED_ACTION,
    /// 事件：弹出 Toast。
    EVENT_SHOW_TOAST,
    /// 事件：弹出加载弹窗。
    EVENT_SHOW_LOADING,
    /// 事件：分段档位改变。
    EVENT_LEVEL_CHANGED,
    /// 事件：位掩码改变。
    EVENT_CHANNELS_CHANGED,
    /// 事件：枚举选择改变。
    EVENT_REFRESH_CHANGED,
    /// 事件：设备名称改变。
    EVENT_DEVICE_NAME_CHANGED,
    /// 事件：转场效果改变。
    EVENT_TRANSITION_CHANGED,
    /// 事件：演示页的定时器到点。
    EVENT_TIMER_TICK,
    /// 事件：把设置写进模拟 flash。
    EVENT_SAVE_SETTINGS,
    /// 事件：界面语言改变。
    EVENT_LOCALE_CHANGED,
}

// 图标是 32×32 XBM，每个 128 字节。
kk_ui::icons! {
    ICON_MATH = "../assets/math.bin",
}

kk_ui::shared! {
    /// 分段单选：0 低、1 中、2 高。
    LEVEL: u8 = 1,
    /// 位掩码：4 个通道，初始开 0 号和 2 号。
    CHANNELS: u32 = 0b0101,
    /// 枚举选择：刷新率下标。
    REFRESH_INDEX: u16 = 1,
    BRIGHTNESS: i32 = 80,
    ANIMATION_INTERVAL: i32 = 20,
    DEMO_SWITCH: bool = true,
    SHOW_ITEM: bool = true,
    DISABLE_ITEM: bool = false,
    /// 页面转场是否用淡入淡出。
    FADE_TRANSITION: bool = false,
    /// 界面语言是否切到中文。
    CHINESE: bool = true,
    /// 演示页定时器已触发的次数。
    TICKS: u32 = 0,
}

kk_ui::phrases! {
    /// 演示页标题。
    PHRASE_RUNTIME_TITLE = ("Runtime", "运行时"),
    /// 页签：图形。
    PHRASE_TAB_GRAPH = ("Graph", "图形"),
    /// 页签：数学。
    PHRASE_TAB_MATH = ("Math", "数学"),
    /// 页签：计时。
    PHRASE_TAB_TIMER = ("Timer", "计时"),
    /// 演示页底部提示。
    PHRASE_FOOTER = ("Up/Down tabs, OK back", "上/下切页，确定返回"),
    /// 定时器计数。
    PHRASE_TICKS = ("Ticks", "计数"),
    /// 帧耗时平均。
    PHRASE_AVERAGE = ("Avg", "平均"),
    /// 角度。
    PHRASE_ANGLE = ("Angle", "角度"),
    /// 开关。
    PHRASE_SWITCH = ("Switch", "开关"),
    /// 档位。
    PHRASE_LEVEL = ("Level", "档位"),
    /// 设置已落盘。
    PHRASE_CLEAN = ("saved", "已存"),
    /// 设置待写。
    PHRASE_PENDING = ("pending", "待写"),
    /// 写入失败。
    PHRASE_FAILED = ("failed", "失败"),
    /// 被保护、不再自动写。
    PHRASE_PROTECTED = ("locked", "保护"),
    /// 保存成功提示。
    PHRASE_SAVED_TOAST = ("Settings saved", "设置已保存"),
    /// 保存失败提示。
    PHRASE_SAVE_FAILED_TOAST = ("Save failed", "保存失败"),
    /// 语言切换提示。
    PHRASE_LOCALE_TOAST = ("Language switched", "语言已切换"),
    /// 开关打开。
    PHRASE_ON = ("On", "开"),
    /// 开关关闭。
    PHRASE_OFF = ("Off", "关"),
    /// 亮度控制不可用。
    PHRASE_UNSUPPORTED = ("Unsupported", "不支持"),
    /// 等后台回话。
    PHRASE_WAITING = ("Waiting", "等待"),
    /// 亮度不支持的一次性提示。
    PHRASE_BRIGHTNESS_TOAST = ("Brightness unsupported", "亮度不支持"),
    /// 电源阶段：清醒。
    PHRASE_AWAKE = ("Awake", "正常"),
    /// 电源阶段：变暗。
    PHRASE_DIM = ("Dim", "变暗"),
    /// 电源阶段：息屏。
    PHRASE_SLEEP = ("Sleep", "息屏"),
    /// 整帧都脏。
    PHRASE_ALL_PAGES = ("All", "全部"),
    /// 消息框正文。
    PHRASE_CLOSE_HINT = ("Press OK to close", "确定关闭"),
    /// Toast 示例。
    PHRASE_TOAST_DEMO = ("This is a Toast", "这是 Toast 提示"),
    /// 加载弹窗文案。
    PHRASE_LOADING = ("Loading", "正在加载"),
    /// 设置已改。
    PHRASE_SETTINGS_UPDATED = ("Settings updated", "设置已更新"),
    /// 自定义操作已触发。
    PHRASE_ACTION_FIRED = ("Action fired", "操作已触发"),
    /// 转场效果已换。
    PHRASE_TRANSITION_SWITCHED = ("Transition switched", "转场已切换"),
    /// 组件状态已换。
    PHRASE_COMPONENTS_UPDATED = ("Components updated", "组件已更新"),
    /// 进度前缀：手动。
    PHRASE_MANUAL = ("Manual ", "手动 "),
    /// 进度前缀：自动。
    PHRASE_AUTO = ("Auto ", "自动 "),
    /// 波形页标题。
    PHRASE_TITLE_WAVE = ("Wave", "波形"),
    /// 动图页标题。
    PHRASE_TITLE_ANIMS = ("Animations", "动图"),
    /// 控件页标题。
    PHRASE_TITLE_GADGETS = ("Gadgets", "控件"),
    /// 图标页标题。
    PHRASE_TITLE_ICONS = ("Icons", "图标"),
    /// 进度条标签。
    PHRASE_PROGRESS = ("Progress", "进度"),
    /// 滚动条标签。
    PHRASE_SCROLL = ("Scroll", "滚动"),
    /// 焦点框标签。
    PHRASE_FOCUS = ("Focus", "焦点"),
    /// 电池图标标签。
    PHRASE_BATTERY = ("Battery", "电池"),
    /// Wi-Fi 图标标签。
    PHRASE_WIFI = ("Wi-Fi", "无线"),
    /// 箭头图标标签。
    PHRASE_ARROWS = ("Arrows", "箭头"),
    /// 转圈图标标签。
    PHRASE_SPINNER = ("Spinner", "转圈"),
}

kk_ui::texts! {
    /// 运行时长；数字与单位两种语言同形。
    UPTIME = "0s",
    /// 屏幕亮度百分比。
    BRIGHTNESS_TEXT = "80%",
    /// 开关当前档位（运行时会换成 On/Off 的双语文案）。
    SWITCH_TEXT = ("On", "开"),
    /// 动画间隔。
    INTERVAL_TEXT = "20ms",
    /// 亮度控制状态。
    BRIGHTNESS_STATE = ("Waiting", "等待"),
    /// 屏幕尺寸与缩放。
    SCREEN_INFO = "160x120@2x",
    /// 库名。
    DRIVER_INFO = "kk-ui-rs",
    /// 演示用的假版本号。
    VERSION_INFO = "0.1.0",
    /// 设备名称。
    DEVICE_INFO = "KK_UI",
    /// 刷新方式。
    REFRESH_INFO = "Blocking",
    /// 设置断电是否保留。
    YES_INFO = ("No", "否"),
    /// 波形页实测帧率。
    FPS_TEXT = "--",
    /// 自动推进的进度。
    PROGRESS_TEXT = ("Auto 0%", "自动 0%"),
    /// 空闲时长。
    IDLE_TEXT = "0s",
    /// 电源阶段。
    PHASE_TEXT = ("Awake", "正常"),
    /// 上一次变化的页数。
    DIRTY_TEXT = ("All", "全部"),
}

kk_ui::shared! {
    APP_STARTED_AT: u32 = 0,
    INFO_UPDATED_AT: u32 = 0,
    APP_NOW: u32 = 0,
    UPDATE_EPOCH: u32 = 0,
    /// 待补发的 Toast：覆盖层占用时先记下，下一帧再试。
    PENDING_TOAST: Option<(&'static str, u32)> = None,
    /// 加载弹窗的自动关闭时刻；0 表示没有等待关闭的加载弹窗。
    LOADING_UNTIL: u32 = 0,
    /// 亮度控制只上报一次「不支持」。
    BRIGHTNESS_REPORTED: bool = false,
}

kk_ui::menu_states! {
    /// 设置页条目状态（压缩成 2 bit 一项）。
    SETTINGS_STATES = [0, 0],
    /// 演示页条目状态。
    COMPONENT_STATES = [0, 0, 0],
}

/// 页面：首页。
pub(super) static ROUTE_HOME: PageRoute = PageRoute::Home(&HomePage { items: &HOME_ITEMS });
/// 页面：设置。
pub(super) static ROUTE_SETTINGS: PageRoute = PageRoute::Menu(&MenuPage {
    title: Phrase::new("Settings", "设置"),
    items: &SETTINGS_ITEMS,
    states: Some(&SETTINGS_STATES),
});
/// 页面：数据监测。
pub(super) static ROUTE_MONITOR: PageRoute = PageRoute::Info(&InfoPage {
    title: Phrase::new("Monitor", "数据监测"),
    rows: &MONITOR_ROWS,
});
/// 页面：波形。
pub(super) static ROUTE_WAVE: PageRoute = PageRoute::Custom(&WAVE);
/// 页面：关于设备。
pub(super) static ROUTE_ABOUT: PageRoute = PageRoute::Info(&InfoPage {
    title: Phrase::new("About", "关于设备"),
    rows: &ABOUT_ROWS,
});
/// 页面：组件演示。
pub(super) static ROUTE_COMPONENTS: PageRoute = PageRoute::Menu(&MenuPage {
    title: Phrase::new("Components", "组件演示"),
    items: &COMPONENT_ITEMS,
    states: Some(&COMPONENT_STATES),
});
/// 页面：取值控件演示。
pub(super) static ROUTE_CONTROLS: PageRoute = PageRoute::Menu(&MenuPage {
    title: Phrase::new("Controls", "取值控件"),
    items: &CONTROL_ITEMS,
    states: None,
});
/// 页面：数学。
pub(super) static ROUTE_MATH: PageRoute = PageRoute::Custom(&MATH);
/// 页面：图标绘制助手。
pub(super) static ROUTE_ICONS: PageRoute = PageRoute::Custom(&ICONS);
/// 页面：控件绘制助手。
pub(super) static ROUTE_GADGETS: PageRoute = PageRoute::Custom(&GADGETS);
/// 页面：动图演示。
pub(super) static ROUTE_ANIMS: PageRoute = PageRoute::Custom(&ANIMS);
/// 页面：运行时演示。
pub(super) static ROUTE_RUNTIME: PageRoute = PageRoute::Custom(&RUNTIME_PAGE);

/// 整数编辑器绑定：屏幕亮度。
pub(super) static INT_BRIGHTNESS: IntBinding = IntBinding {
    title: Phrase::new("Brightness", "屏幕亮度"),
    value: &BRIGHTNESS,
    minimum: 10,
    maximum: 100,
    step: 1,
    unit: "%",
    changed_event: EVENT_BRIGHTNESS_CHANGED,
};
/// 整数编辑器绑定：动画间隔。
pub(super) static INT_INTERVAL: IntBinding = IntBinding {
    title: Phrase::new("Interval", "动画间隔"),
    value: &ANIMATION_INTERVAL,
    minimum: 10,
    maximum: 100,
    step: 10,
    unit: "ms",
    changed_event: EVENT_INTERVAL_CHANGED,
};

/// 开关编辑器绑定：开关。
pub(super) static BOOL_SWITCH: BoolBinding = BoolBinding {
    title: Phrase::new("Switch", "开关"),
    value: &DEMO_SWITCH,
    changed_event: EVENT_SWITCH_CHANGED,
};
/// 开关编辑器绑定：显示条目。
pub(super) static BOOL_SHOW_ITEM: BoolBinding = BoolBinding {
    title: Phrase::new("Show item", "显示条目"),
    value: &SHOW_ITEM,
    changed_event: EVENT_ADVANCED_VISIBILITY_CHANGED,
};
/// 开关编辑器绑定：禁用条目。
pub(super) static BOOL_DISABLE_ITEM: BoolBinding = BoolBinding {
    title: Phrase::new("Disable item", "禁用条目"),
    value: &DISABLE_ITEM,
    changed_event: EVENT_DEMO_LOCK_CHANGED,
};
/// 开关编辑器绑定：界面语言。
pub(super) static BOOL_CHINESE: BoolBinding = BoolBinding {
    title: Phrase::new("Language", "界面语言"),
    value: &CHINESE,
    changed_event: EVENT_LOCALE_CHANGED,
};
/// 开关编辑器绑定：页面转场用淡入淡出。
pub(super) static BOOL_FADE: BoolBinding = BoolBinding {
    title: Phrase::new("Fade", "淡入淡出"),
    value: &FADE_TRANSITION,
    changed_event: EVENT_TRANSITION_CHANGED,
};

/// 分段单选绑定：音频档位。
pub(super) static CHIP_LEVEL: ChipBinding = ChipBinding {
    levels: &[
        Phrase::new("Low", "低"),
        Phrase::new("Mid", "中"),
        Phrase::new("High", "高"),
    ],
    value: &LEVEL,
    changed_event: EVENT_LEVEL_CHANGED,
};

/// 位掩码绑定：四个通道。
pub(super) static BITS_CHANNELS: BitsBinding = BitsBinding {
    title: Phrase::new("Channels", "通道"),
    labels: &[
        Phrase::new("Ch 1", "通道一"),
        Phrase::new("Ch 2", "通道二"),
        Phrase::new("Ch 3", "通道三"),
        Phrase::new("Ch 4", "通道四"),
    ],
    value: &CHANNELS,
    changed_event: EVENT_CHANNELS_CHANGED,
};

/// 枚举选择绑定：刷新率。
pub(super) static CHOICE_REFRESH: ChoiceBinding = ChoiceBinding {
    title: Phrase::new("Refresh rate", "刷新率"),
    labels: &[
        Phrase::new("30Hz", "30Hz"),
        Phrase::new("60Hz", "60Hz"),
        Phrase::new("120Hz", "120Hz"),
    ],
    value: &REFRESH_INDEX,
    changed_event: EVENT_REFRESH_CHANGED,
};

/// 设备名称，供单行输入框演示。
pub(super) static DEVICE_NAME: LineInput = LineInput::literal("KK_UI");

/// 文本绑定：设备名称。
pub(super) static LINE_INPUT_DEVICE: LineInputBinding = LineInputBinding {
    title: Phrase::new("Device name", "设备名称"),
    value: &DEVICE_NAME,
    changed_event: EVENT_DEVICE_NAME_CHANGED,
};

/// 确认框：恢复默认设置。
pub(super) static CONFIRM_RESET: ConfirmDesc = ConfirmDesc {
    text: Phrase::new(
        "Reset to defaults?\nBrightness included",
        "恢复默认设置？\n包含屏幕亮度",
    ),
    confirmed_event: EVENT_RESET_CONFIRMED,
    cancelled_event: EVENT_RESET_CANCELLED,
};

pub(super) static HOME_ITEMS: [HomeItem; 7] = [
    HomeItem {
        label: Phrase::new("Settings", "设置"),
        icon: HomeIcon::Static(ICON_SETTINGS),
        target: &ROUTE_SETTINGS,
    },
    HomeItem {
        label: Phrase::new("Monitor", "数据监测"),
        icon: HomeIcon::Static(ICON_MONITOR),
        target: &ROUTE_MONITOR,
    },
    HomeItem {
        label: Phrase::new("Wave", "波形"),
        icon: HomeIcon::Static(ICON_WAVE),
        target: &ROUTE_WAVE,
    },
    HomeItem {
        label: Phrase::new("Math", "数学"),
        icon: HomeIcon::Static(ICON_MATH),
        target: &ROUTE_MATH,
    },
    HomeItem {
        label: Phrase::new("About", "关于设备"),
        icon: HomeIcon::Static(ICON_ABOUT),
        target: &ROUTE_ABOUT,
    },
    HomeItem {
        label: Phrase::new("Animations", "动图"),
        icon: HomeIcon::Anim(&ACTIVITY_32),
        target: &ROUTE_ANIMS,
    },
    HomeItem {
        label: Phrase::new("Demo", "演示"),
        icon: HomeIcon::Anim(&PLAY_BUTTON_CIRCLED_SCALE_32),
        target: &ROUTE_COMPONENTS,
    },
];

pub(super) static SETTINGS_ITEMS: [MenuItem; 6] = [
    MenuItem {
        label: Phrase::new("Brightness", "屏幕亮度"),
        action: MenuAction::Int(&INT_BRIGHTNESS),
    },
    MenuItem {
        label: Phrase::new("Switch", "开关"),
        action: MenuAction::Bool(&BOOL_SWITCH),
    },
    MenuItem {
        label: Phrase::new("Device name", "设备名称"),
        action: MenuAction::LineInput(&LINE_INPUT_DEVICE),
    },
    MenuItem {
        label: Phrase::new("Fade", "淡入淡出"),
        action: MenuAction::Bool(&BOOL_FADE),
    },
    MenuItem {
        label: Phrase::new("Language", "界面语言"),
        action: MenuAction::Bool(&BOOL_CHINESE),
    },
    MenuItem {
        label: Phrase::new("Save settings", "保存设置"),
        action: MenuAction::Event(EVENT_SAVE_SETTINGS),
    },
];

pub(super) static COMPONENT_ITEMS: [MenuItem; 12] = [
    MenuItem {
        label: Phrase::new("Icons", "图标"),
        action: MenuAction::Page(&ROUTE_ICONS),
    },
    MenuItem {
        label: Phrase::new("Gadgets", "控件"),
        action: MenuAction::Page(&ROUTE_GADGETS),
    },
    MenuItem {
        label: Phrase::new("Runtime", "运行时"),
        action: MenuAction::Page(&ROUTE_RUNTIME),
    },
    MenuItem {
        label: Phrase::new("Controls", "取值控件"),
        action: MenuAction::Page(&ROUTE_CONTROLS),
    },
    MenuItem {
        label: Phrase::new("Interval", "动画间隔"),
        action: MenuAction::Int(&INT_INTERVAL),
    },
    MenuItem {
        label: Phrase::new("Show item", "显示条目"),
        action: MenuAction::Bool(&BOOL_SHOW_ITEM),
    },
    MenuItem {
        label: Phrase::new("Disable item", "禁用条目"),
        action: MenuAction::Bool(&BOOL_DISABLE_ITEM),
    },
    MenuItem {
        label: Phrase::new("Confirm", "确认框"),
        action: MenuAction::Confirm(&CONFIRM_RESET),
    },
    MenuItem {
        label: Phrase::new("Message box", "消息框"),
        action: MenuAction::Event(EVENT_SHOW_MESSAGE),
    },
    MenuItem {
        label: Phrase::new("Loading", "加载弹窗"),
        action: MenuAction::Event(EVENT_SHOW_LOADING),
    },
    MenuItem {
        label: Phrase::new("Actions", "操作示例"),
        action: MenuAction::Event(EVENT_ADVANCED_ACTION),
    },
    MenuItem {
        label: Phrase::new("Toast", "Toast"),
        action: MenuAction::Event(EVENT_SHOW_TOAST),
    },
];

/// 取值控件演示页的条目：三种取值控件加一条放不下的长标签。
pub(super) static CONTROL_ITEMS: [MenuItem; 4] = [
    MenuItem {
        label: Phrase::new("Level", "音频档位"),
        action: MenuAction::Chip(&CHIP_LEVEL),
    },
    MenuItem {
        label: Phrase::new("Channels", "通道"),
        action: MenuAction::Bits(&BITS_CHANNELS),
    },
    MenuItem {
        label: Phrase::new("Refresh rate", "刷新率"),
        action: MenuAction::Choice(&CHOICE_REFRESH),
    },
    MenuItem {
        label: Phrase::new(
            "A long label scrolls on its own! A long label scrolls on its own!",
            "长标签会自己滚动起来！长标签会自己滚动起来！",
        ),
        action: MenuAction::Event(EVENT_ADVANCED_ACTION),
    },
];

pub(super) static MONITOR_ROWS: [InfoRow; 8] = [
    InfoRow {
        name: Phrase::new("Uptime", "运行时间"),
        value: &UPTIME,
    },
    InfoRow {
        name: Phrase::new("Brightness", "屏幕亮度"),
        value: &BRIGHTNESS_TEXT,
    },
    InfoRow {
        name: Phrase::new("Switch", "开关状态"),
        value: &SWITCH_TEXT,
    },
    InfoRow {
        name: Phrase::new("Interval", "动画间隔"),
        value: &INTERVAL_TEXT,
    },
    InfoRow {
        name: Phrase::new("Brightness", "亮度控制"),
        value: &BRIGHTNESS_STATE,
    },
    InfoRow {
        name: Phrase::new("Idle", "空闲"),
        value: &IDLE_TEXT,
    },
    InfoRow {
        name: Phrase::new("Power", "电源阶段"),
        value: &PHASE_TEXT,
    },
    InfoRow {
        name: Phrase::new("Dirty pages", "脏页"),
        value: &DIRTY_TEXT,
    },
];

pub(super) static ABOUT_ROWS: [InfoRow; 6] = [
    InfoRow {
        name: Phrase::new("Device name", "设备名称"),
        value: &DEVICE_INFO,
    },
    InfoRow {
        name: Phrase::new("UI version", "UI版本"),
        value: &VERSION_INFO,
    },
    InfoRow {
        name: Phrase::new("Driver", "显示驱动"),
        value: &DRIVER_INFO,
    },
    InfoRow {
        name: Phrase::new("Screen", "屏幕尺寸"),
        value: &SCREEN_INFO,
    },
    InfoRow {
        name: Phrase::new("Refresh", "刷新方式"),
        value: &REFRESH_INFO,
    },
    InfoRow {
        name: Phrase::new("Persisted", "断电保留"),
        value: &YES_INFO,
    },
];

pub(super) static INT_BINDINGS: [&IntBinding; 2] = [&INT_BRIGHTNESS, &INT_INTERVAL];
pub(super) static BOOL_BINDINGS: [&BoolBinding; 5] = [
    &BOOL_SWITCH,
    &BOOL_SHOW_ITEM,
    &BOOL_DISABLE_ITEM,
    &BOOL_FADE,
    &BOOL_CHINESE,
];
pub(super) static CONFIRM_DESCS: [&ConfirmDesc; 1] = [&CONFIRM_RESET];
pub(super) static LINE_INPUTS: [&LineInputBinding; 1] = [&LINE_INPUT_DEVICE];

pub(super) static WAVE: Wave = Wave::new();
pub(super) static MATH: MathPage = MathPage::new();
pub(super) static ICONS: Icons = Icons::new();
pub(super) static GADGETS: Gadgets = Gadgets::new();
pub(super) static ANIMS: Anims = Anims::new();
pub(super) static RUNTIME_PAGE: RuntimePage = RuntimePage::new();

pub(super) static ROUTES: [&PageRoute; 12] = [
    &ROUTE_HOME,
    &ROUTE_SETTINGS,
    &ROUTE_MONITOR,
    &ROUTE_WAVE,
    &ROUTE_ABOUT,
    &ROUTE_COMPONENTS,
    &ROUTE_CONTROLS,
    &ROUTE_MATH,
    &ROUTE_ICONS,
    &ROUTE_GADGETS,
    &ROUTE_ANIMS,
    &ROUTE_RUNTIME,
];

/// 整个应用描述表。
pub static APP: App = App {
    root_page: &ROUTE_HOME,
    routes: &ROUTES,
    int_bindings: &INT_BINDINGS,
    bool_bindings: &BOOL_BINDINGS,
    confirm_descs: &CONFIRM_DESCS,
    line_inputs: &LINE_INPUTS,
    texts: Texts {
        return_text: Phrase::new("Back", "返回"),
        cancel_text: Phrase::new("Cancel", "取消"),
        confirm_text: Phrase::new("OK", "确定"),
        on_text: Phrase::new("On", "开"),
        off_text: Phrase::new("Off", "关"),
        message_title: Phrase::new("This is a message box", "这是消息框"),
    },
};
