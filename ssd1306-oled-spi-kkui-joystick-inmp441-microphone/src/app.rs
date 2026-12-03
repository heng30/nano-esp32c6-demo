//! 应用层：首页（Musics / Card / Restore）、MP3 列表、播放页与传输进度页。
//!
//! UI 回调只改 [`STATE`] 里的状态并登记请求，真正的卡操作在主循环的 [`update`]
//! 里做——那里拿得到 `&mut KkUi`，可以跳页、弹窗，也不会与渲染重入。

mod browse;
mod player;
mod record;
mod transfer;

use kk_ui::{
    App, ChoiceBinding, ConfirmDesc, DrawMode, Frame, HomeIcon, HomeItem, HomePage, InfoPage,
    InfoRow, KkUi, MenuAction, MenuItem, MenuPage, PageRoute, Phrase, Text, Texts,
};

use crate::{
    card::{self, Entry, MAX_ENTRIES, Name},
    shared::Shared,
};

/// 列表一屏几行。
pub const VISIBLE_ROWS: usize = 4;
/// 一次性提示的停留时间。
const NOTICE_MS: u32 = 2000;

/// 待办请求：由 UI 回调登记，主循环执行。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// 打开列表光标所在的条目。
    Open,
    /// 返回上一页。
    Back,
    /// 上一曲。
    Prev,
    /// 下一曲。
    Next,
    /// 暂停 / 继续。
    Toggle,
}

/// 全局状态。
pub struct State {
    /// 当前目录的条目缓存。
    pub entries: [Entry; MAX_ENTRIES],
    /// 有效条目数。
    pub count: usize,
    /// 列表光标；`0` 是 `..`，之后才是条目。
    pub cursor: usize,
    /// 待办请求。
    pub request: Option<Request>,
    /// 待弹的一次性提示。
    pub notice: Option<&'static str>,
    /// 已确认格式化、等主循环先把 loading 递交给屏。
    pub restore: bool,
}

/// 全局状态。
pub static STATE: Shared<State> = Shared::new(State {
    entries: [Entry::EMPTY; MAX_ENTRIES],
    count: 0,
    cursor: 0,
    request: None,
    notice: None,
    restore: false,
});

kk_ui::event_ids! {
    /// 事件：打开条目。
    EVENT_OPEN,
    /// 事件：确认格式化。
    EVENT_RESTORE_CONFIRMED,
    /// 事件：取消格式化。
    EVENT_RESTORE_CANCELLED,
    /// 事件：播放模式换档。
    EVENT_REPEAT_CHANGED,
}

/// 重扫当前目录。
pub fn rescan() {
    let mut fresh = [Entry::EMPTY; MAX_ENTRIES];
    let count = card::scan(&mut fresh);
    STATE.with(|state| {
        state.entries = fresh;
        state.count = count;
        if state.cursor > count {
            state.cursor = count;
        }
    });
}

/// 列表一共多少行（`..` + 条目）。
pub fn row_count() -> usize {
    STATE.with(|state| state.count + 1)
}

/// 第 `row` 行的条目下标；`0` 是固定的 `..` 行。
pub fn entry_of(row: usize) -> Option<usize> {
    STATE.with(|state| {
        if row >= 1 && row - 1 < state.count {
            Some(row - 1)
        } else {
            None
        }
    })
}

/// 启动时的状态准备。
pub fn reset(ui: &mut KkUi<'_>) {
    rescan();
    refresh_fs_info();
    ui.invalidate();
}

/// 把容量与条目数写进卡信息页。
fn refresh_fs_info() {
    let capacity = card::capacity();
    let count = STATE.with(|state| state.count);
    let mut buf = [0u8; 24];
    FS_CAPACITY.set(card::fmt_str(
        &mut buf,
        format_args!("{} MB", capacity >> 20),
    ));
    let mut buf = [0u8; 24];
    FS_ENTRIES.set(card::fmt_str(&mut buf, format_args!("{}", count)));
}

/// 主循环每帧调用：执行 UI 登记的请求。
pub fn update(ui: &mut KkUi<'_>, now: u32) {
    if card::take_dirty() {
        rescan();
        refresh_fs_info();
        ui.invalidate();
    }
    if let Some(notice) = STATE.with(|state| state.notice) {
        if !ui.dialog_open() && matches!(ui.show_toast(notice, NOTICE_MS), kk_ui::Status::Ok) {
            STATE.with(|state| state.notice = None);
        }
    }
    let Some(request) = STATE.with(|state| state.request.take()) else {
        return;
    };
    match request {
        Request::Back => back(ui, now),
        Request::Open => open_current(ui, now),
        Request::Prev => crate::player::skip(-1),
        Request::Next => crate::player::skip(1),
        Request::Toggle => crate::player::toggle_pause(),
    }
}

/// 每帧的页面仲裁：播完自动回列表、传输中切到进度页、传完再退回来。
pub fn tick(ui: &mut KkUi<'_>, now: u32) {
    let slot = page_slot(ui.current_page());
    if slot == SLOT_PLAYER && !crate::player::now().active {
        let _ = ui.navigate_back(now);
    }
    if crate::link::busy() {
        if slot != SLOT_TRANSFER {
            let _ = ui.navigate_to(&ROUTE_TRANSFER, now);
        }
    } else if slot == SLOT_TRANSFER {
        let _ = ui.navigate_back(now);
    }
}

/// 排空 UI 事件队列。
pub fn process_events(ui: &mut KkUi<'_>) {
    while let Some(event) = ui.poll_event() {
        match event {
            EVENT_OPEN => STATE.with(|state| state.request = Some(Request::Open)),
            EVENT_RESTORE_CONFIRMED => STATE.with(|state| state.restore = true),
            EVENT_REPEAT_CHANGED => {
                crate::settings::save_repeat(crate::player::REPEAT.get());
            }
            _ => {}
        }
    }
}

/// 返回上一页：播放页只离开界面、歌继续放，列表里退一级目录。
fn back(ui: &mut KkUi<'_>, now: u32) {
    match page_slot(ui.current_page()) {
        SLOT_PLAYER => {
            let _ = ui.navigate_back(now);
        }
        SLOT_BROWSE if card::leave() => {
            STATE.with(|state| state.cursor = 0);
            rescan();
            refresh_fs_info();
            ui.invalidate();
        }
        _ => {
            let _ = ui.navigate_back(now);
        }
    }
}

/// 打开光标所在条目：目录进入，MP3 开播。
fn open_current(ui: &mut KkUi<'_>, now: u32) {
    let row = STATE.with(|state| state.cursor);
    if row == 0 {
        back(ui, now);
        return;
    }
    let Some(index) = entry_of(row) else {
        return;
    };
    let (name, dir) = STATE.with(|state| (state.entries[index].name, state.entries[index].dir));
    if dir {
        if card::enter(Name::from_short(&name).as_str()).is_err() {
            STATE.with(|state| state.notice = Some("Cannot open folder"));
            return;
        }
        STATE.with(|state| state.cursor = 0);
        rescan();
        refresh_fs_info();
        ui.invalidate();
        return;
    }
    // 已经在放这首就别从头再来，直接回播放页接着放
    let playing = crate::player::now();
    if !(playing.active && playing.file == name) {
        crate::player::request(name);
    }
    let _ = ui.navigate_to(&ROUTE_PLAYER, now);
}

/// 有没有待办的格式化。主循环看到它就先画 loading 再动手。
pub fn restore_pending() -> bool {
    STATE.with(|state| state.restore)
}

/// 执行格式化，返回给用户看的一句话。
///
/// 调用方负责在此之前把 loading 递交给屏：格式化是同步阻塞的。
pub fn run_restore() -> &'static str {
    STATE.with(|state| state.restore = false);
    if card::reformat().is_err() {
        return "Format failed";
    }
    STATE.with(|state| state.cursor = 0);
    rescan();
    refresh_fs_info();
    "Card formatted"
}

/// 当前页面在路由表里的下标，不在表里返回 `0`。
pub fn page_slot(page: Option<&'static PageRoute>) -> u8 {
    let Some(page) = page else {
        return 0;
    };
    match ROUTES.iter().position(|route| core::ptr::eq(*route, page)) {
        Some(index) => index as u8 + 1,
        None => 0,
    }
}

/// 播放页在 [`ROUTES`] 里的下标 + 1。
pub const SLOT_PLAYER: u8 = 3;
/// 传输进度页在 [`ROUTES`] 里的下标 + 1。
pub const SLOT_TRANSFER: u8 = 4;
/// 列表页在 [`ROUTES`] 里的下标 + 1。
pub const SLOT_BROWSE: u8 = 2;

/// 把一行字画出来，选中行反白。
pub fn draw_row(frame: &mut Frame<'_>, x_offset: i16, y: i16, text: &str, selected: bool) {
    if selected {
        frame.draw_rbox(x_offset, y, frame.width().max(0) as u16, 16, 3);
        frame.set_draw_mode(DrawMode::Clear);
    }
    frame.draw_text(2 + x_offset, y, text);
    frame.set_draw_mode(DrawMode::Set);
}

/// 列表页的滚动偏移（按整页跳）。
pub fn scroll_of(cursor: usize) -> usize {
    (cursor / VISIBLE_ROWS) * VISIBLE_ROWS
}

/// 列表页第 `index` 行的文字（`..` 或条目名）；`out` 是它借用的缓冲。
pub fn row_text<'a>(index: usize, out: &'a mut [u8; card::NAME_LEN]) -> &'a str {
    if index == 0 {
        return "..";
    }
    let (name, len) = STATE.with(|state| {
        let name = Name::from_short(&state.entries[index - 1].name);
        let len = name.as_str().len();
        (name, len)
    });
    let text = name.as_str();
    out[..len].copy_from_slice(text.as_bytes());
    core::str::from_utf8(&out[..len]).unwrap_or("?")
}

/// 卡信息页的容量取值。
static FS_CAPACITY: Text = Text::literal("-");
/// 卡信息页的条目数取值。
static FS_ENTRIES: Text = Text::literal("-");

/// 格式化确认框。
static CONFIRM_RESTORE: ConfirmDesc = ConfirmDesc {
    text: Phrase::new("Erase the whole card?", "清空整张卡？"),
    confirmed_event: EVENT_RESTORE_CONFIRMED,
    cancelled_event: EVENT_RESTORE_CANCELLED,
};

/// 页面：MP3 列表。
static ROUTE_BROWSE: PageRoute = PageRoute::Custom(&browse::BROWSE);
/// 页面：播放。
static ROUTE_PLAYER: PageRoute = PageRoute::Custom(&player::PAGE);
/// 页面：传输进度。
static ROUTE_TRANSFER: PageRoute = PageRoute::Custom(&transfer::PAGE);
/// 页面：录音。
static ROUTE_RECORD: PageRoute = PageRoute::Custom(&record::PAGE);
/// 页面：卡信息。
static ROUTE_FS_INFO: PageRoute = PageRoute::Info(&InfoPage {
    title: Phrase::new("Card", "卡信息"),
    rows: &[
        InfoRow {
            name: Phrase::new("Capacity", "容量"),
            value: &FS_CAPACITY,
        },
        InfoRow {
            name: Phrase::new("Items", "条目"),
            value: &FS_ENTRIES,
        },
    ],
});
/// 播放模式：确定键弹出选项框，选完即生效。
static CHOICE_REPEAT: ChoiceBinding = ChoiceBinding {
    title: Phrase::new("Play mode", "播放模式"),
    labels: &[
        Phrase::new("single", "单曲"),
        Phrase::new("loop", "循环"),
        Phrase::new("random", "随机"),
    ],
    value: &crate::player::REPEAT,
    changed_event: EVENT_REPEAT_CHANGED,
};

/// 页面：设置。
static ROUTE_SETTINGS: PageRoute = PageRoute::Menu(&MenuPage {
    title: Phrase::new("Settings", "设置"),
    items: &[
        MenuItem {
            label: Phrase::new("Play mode", "播放模式"),
            action: MenuAction::Choice(&CHOICE_REPEAT),
        },
        MenuItem {
            label: Phrase::new("Restore", "恢复系统"),
            action: MenuAction::Page(&ROUTE_RESTORE),
        },
    ],
    states: None,
});

/// 页面：恢复系统。
static ROUTE_RESTORE: PageRoute = PageRoute::Menu(&MenuPage {
    title: Phrase::new("Restore", "恢复系统"),
    items: &[MenuItem {
        label: Phrase::new("Format card", "格式化卡"),
        action: MenuAction::Confirm(&CONFIRM_RESTORE),
    }],
    states: None,
});

/// 32×32 XBM：文件夹（首页「文件夹」入口，列出卡上的目录与曲目）。
const ICON_FOLDER: &[u8] = include_bytes!("../icons/folder.bin");
/// 32×32 XBM：SD 卡。
const ICON_SD_CARD: &[u8] = include_bytes!("../icons/sd-card.bin");
/// 32×32 XBM：麦克风（首页「录音」入口，录音页也用它）。
pub const ICON_MIC: &[u8] = include_bytes!("../icons/mic.bin");
/// 32×32 XBM：设置（库内置图标）。
const ICON_SETTINGS: &[u8] = kk_ui::icons::ICON_SETTINGS;

/// 页面：首页。
static ROUTE_HOME: PageRoute = PageRoute::Home(&HomePage {
    items: &[
        // 首页默认选中第 0 项，所以录音放最前面
        HomeItem {
            label: Phrase::new("Record", "录音"),
            icon: HomeIcon::Static(ICON_MIC),
            target: &ROUTE_RECORD,
        },
        HomeItem {
            label: Phrase::new("Folder", "文件夹"),
            icon: HomeIcon::Static(ICON_FOLDER),
            target: &ROUTE_BROWSE,
        },
        HomeItem {
            label: Phrase::new("Card", "卡信息"),
            icon: HomeIcon::Static(ICON_SD_CARD),
            target: &ROUTE_FS_INFO,
        },
        HomeItem {
            label: Phrase::new("Settings", "设置"),
            icon: HomeIcon::Static(ICON_SETTINGS),
            target: &ROUTE_SETTINGS,
        },
    ],
});

/// 页面清单；传输页与播放页的下标被 [`SLOT_TRANSFER`] / [`SLOT_PLAYER`] 用到，
/// 新页面一律往后追加。
static ROUTES: [&PageRoute; 8] = [
    &ROUTE_HOME,
    &ROUTE_BROWSE,
    &ROUTE_PLAYER,
    &ROUTE_TRANSFER,
    &ROUTE_FS_INFO,
    &ROUTE_RESTORE,
    &ROUTE_SETTINGS,
    &ROUTE_RECORD,
];
/// 确认框清单。
static CONFIRM_DESCS: [&ConfirmDesc; 1] = [&CONFIRM_RESTORE];

/// 整个应用描述。
pub static APP: App = App {
    root_page: &ROUTE_HOME,
    routes: &ROUTES,
    int_bindings: &[],
    bool_bindings: &[],
    line_inputs: &[],
    confirm_descs: &CONFIRM_DESCS,
    texts: Texts {
        return_text: Phrase::new("Back", "返回"),
        cancel_text: Phrase::new("Cancel", "取消"),
        confirm_text: Phrase::new("OK", "确定"),
        on_text: Phrase::new("On", "开"),
        off_text: Phrase::new("Off", "关"),
        message_title: Phrase::new("Notice", "提示"),
    },
};
