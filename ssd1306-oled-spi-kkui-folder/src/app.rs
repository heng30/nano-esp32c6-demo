//! 文件管理器的应用层：路由、全局状态、事件处理与自绘页。
//!
//! UI 回调只改 [`STATE`] 里的状态并登记请求，真正的卡操作在主循环的 [`update`]
//! 里做——那里拿得到 `&mut KkUi`，可以跳页、弹窗，也不会与渲染重入。

pub mod bmp;
mod browse;
mod fileinfo;
mod viewer;

use embedded_sdmmc::ShortFileName;
use kk_ui::{
    App, ConfirmDesc, Frame, HomeIcon, HomeItem, HomePage, InfoPage, InfoRow, KkUi, LineInput,
    LineInputBinding, MenuAction, MenuItem, MenuPage, PageRoute, Phrase, Text, Texts,
};

use crate::{
    card::{self, Entry, MAX_ENTRIES},
    shared::Shared,
};

/// 目录路径最多几层（embedded-sdmmc 同时只能开 4 个目录）。
pub const MAX_DEPTH: usize = 3;
/// 文本与 BMP 原文件共用的缓冲。
pub const FILE_BUF_LEN: usize = 26_000;
/// 列表一屏几行。
pub const VISIBLE_ROWS: usize = 4;
/// 一次性提示的停留时间。
const NOTICE_MS: u32 = 2000;

/// 待办请求：由 UI 回调登记，主循环执行。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// 打开列表光标所在的条目。
    Open,
    /// 打开条目动作菜单。
    Actions,
    /// 用编辑器里的名字建空文件。
    CreateFile,
    /// 弹删除确认。
    Delete,
    /// 执行删除。
    DeleteConfirmed,
    /// 返回上一页。
    Back,
}

/// 文件信息页的数据。
#[derive(Clone, Copy, Default)]
pub struct InfoData {
    /// 名字，定长 UTF-8。
    pub name: [u8; 13],
    /// 名字有效字节数。
    pub name_len: usize,
    /// 文件大小（字节）。
    pub size: u32,
    /// 是不是目录。
    pub dir: bool,
}

/// 全局状态。
pub struct State {
    /// 当前目录路径的每一层名字。
    pub path: [Option<ShortFileName>; MAX_DEPTH],
    /// 进入每层子目录时光标停在父目录的哪一行，退出时原样恢复。
    pub ancestors: [u16; MAX_DEPTH],
    /// 当前目录深度。
    pub depth: usize,
    /// 当前目录的条目缓存。
    pub entries: [Entry; MAX_ENTRIES],
    /// 有效条目数。
    pub count: usize,
    /// 列表光标；`0` 是 `..`、`1` 是 `+ NEW`，之后才是条目。
    pub cursor: usize,
    /// 动作菜单作用在哪个条目上。
    pub target: usize,
    /// 待办请求。
    pub request: Option<Request>,
    /// 文本页的内容长度（字节）。
    pub text_len: usize,
    /// 文本页一共多少行。
    pub text_total: usize,
    /// 文本页滚到第几行。
    pub scroll: usize,
    /// 文件信息页显示的数据。
    pub info: InfoData,
    /// 卡容量（字节）。
    pub capacity: u64,
    /// 已确认格式化、等主循环先把 loading 递交给屏。
    pub restore: bool,
    /// 删除完了要退回列表页（关掉动作菜单）。
    pub back: bool,
    /// 待弹的一次性提示。
    pub notice: Option<&'static str>,
}

/// 全局状态。
pub static STATE: Shared<State> = Shared::new(State {
    path: [None; MAX_DEPTH],
    ancestors: [0; MAX_DEPTH],
    depth: 0,
    entries: [Entry::EMPTY; MAX_ENTRIES],
    count: 0,
    cursor: 0,
    target: 0,
    request: None,
    text_len: 0,
    text_total: 0,
    scroll: 0,
    info: InfoData {
        name: [0; 13],
        name_len: 0,
        size: 0,
        dir: false,
    },
    capacity: 0,
    restore: false,
    back: false,
    notice: None,
});

/// 文本与 BMP 原文件共用的缓冲。
pub static FILE_BUF: Shared<[u8; FILE_BUF_LEN]> = Shared::new([0; FILE_BUF_LEN]);
/// 解码后的 1 bit 图像。
pub static IMAGE: Shared<[u8; bmp::BUFFER_LEN]> = Shared::new([0; bmp::BUFFER_LEN]);
/// 新建文件名编辑器。
pub static NEW_NAME: LineInput = LineInput::new();

kk_ui::event_ids! {
    /// 事件：打开条目。
    EVENT_OPEN,
    /// 事件：查看文件信息。
    /// 事件：删除条目。
    EVENT_DELETE,
    /// 事件：确认删除。
    EVENT_DELETE_CONFIRMED,
    /// 事件：取消删除。
    EVENT_DELETE_CANCELLED,
    /// 事件：命名编辑器提交。
    EVENT_NEW_NAME,
    /// 事件：确认格式化。
    EVENT_RESTORE_CONFIRMED,
    /// 事件：取消格式化。
    EVENT_RESTORE_CANCELLED,
}

/// 当前路径与深度。
fn current_path() -> ([ShortFileName; MAX_DEPTH], usize) {
    let mut names = [ShortFileName::this_dir(); MAX_DEPTH];
    let depth = STATE.with(|state| {
        for (slot, name) in names.iter_mut().zip(state.path.iter()) {
            if let Some(name) = name {
                *slot = *name;
            }
        }
        state.depth
    });
    (names, depth)
}

/// 把 `format_args!` 写进定长缓冲，返回可用的 `&str`（超长截断）。
pub fn fmt_str<'a>(buf: &'a mut [u8], args: core::fmt::Arguments<'_>) -> &'a str {
    struct Writer<'a> {
        bytes: &'a mut [u8],
        len: usize,
    }
    impl core::fmt::Write for Writer<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let room = self.bytes.len().saturating_sub(self.len);
            let n = s.len().min(room);
            self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
            self.len += n;
            Ok(())
        }
    }
    let mut writer = Writer { bytes: buf, len: 0 };
    let _ = core::fmt::write(&mut writer, args);
    let len = writer.len;
    core::str::from_utf8(&writer.bytes[..len]).unwrap_or("")
}

/// 把 8.3 短名写成可读文本（`NAME.TXT`），返回写入的字节数。
pub fn copy_name(name: &ShortFileName, out: &mut [u8]) -> usize {
    struct Writer<'a> {
        bytes: &'a mut [u8],
        len: usize,
    }
    impl core::fmt::Write for Writer<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let room = self.bytes.len().saturating_sub(self.len);
            let n = s.len().min(room);
            self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
            self.len += n;
            Ok(())
        }
    }
    let mut writer = Writer { bytes: out, len: 0 };
    let _ = core::fmt::write(&mut writer, format_args!("{}", name));
    writer.len
}

/// 判断短名的扩展名（大小写不敏感）。
fn has_extension(name: &ShortFileName, extension: &str) -> bool {
    let mut bytes = [0u8; 13];
    let len = copy_name(name, &mut bytes);
    let text = core::str::from_utf8(&bytes[..len]).unwrap_or("");
    text.len() > extension.len()
        && text[text.len() - extension.len()..].eq_ignore_ascii_case(extension)
}

/// 重扫当前目录。
pub fn rescan() {
    let (names, depth) = current_path();
    let mut fresh = [Entry::EMPTY; MAX_ENTRIES];
    let count = card::scan(&names[..depth], &mut fresh).unwrap_or(0);
    STATE.with(|state| {
        state.entries = fresh;
        state.count = count;
        if state.cursor > count + 1 {
            state.cursor = count + 1;
        }
    });
}

/// 列表一共多少行（`..` + `+ NEW` + 条目）。
pub fn row_count() -> usize {
    STATE.with(|state| state.count + 2)
}

/// 第 `row` 行的条目下标；`None` 表示是固定行。
fn entry_of(row: usize) -> Option<usize> {
    STATE.with(|state| {
        if row >= 2 && row - 2 < state.count {
            Some(row - 2)
        } else {
            None
        }
    })
}

/// 启动时的状态准备：容量与根目录内容。
pub fn reset(ui: &mut KkUi<'_>, capacity: u64) {
    STATE.with(|state| state.capacity = capacity);
    rescan();
    refresh_fs_info();
    ui.invalidate();
}

/// 把容量信息写进文件系统信息页。
fn refresh_fs_info() {
    let (capacity, count) = STATE.with(|state| (state.capacity, state.count));
    let mut buf = [0u8; 24];
    FS_CAPACITY.set(fmt_str(&mut buf, format_args!("{} MB", capacity >> 20)));
    let mut buf = [0u8; 24];
    FS_ENTRIES.set(fmt_str(&mut buf, format_args!("{}", count)));
}

/// 主循环每帧调用：执行 UI 登记的请求。
pub fn update(ui: &mut KkUi<'_>, now: u32) {
    if let Some(notice) = STATE.with(|state| state.notice) {
        if !ui.dialog_open() && matches!(ui.show_toast(notice, NOTICE_MS), kk_ui::Status::Ok) {
            STATE.with(|state| state.notice = None);
        }
    }
    let Some(request) = STATE.with(|state| state.request.take()) else {
        return;
    };
    match request {
        Request::Back => {
            let _ = ui.navigate_back(now);
        }
        Request::Open => open_current(ui, now),
        Request::Actions => open_actions(ui, now),
        Request::CreateFile => create_file(ui, now),
        Request::Delete => {
            let _ = ui.open_confirm(&CONFIRM_DELETE);
        }
        Request::DeleteConfirmed => delete_current(ui),
    }
}

/// 排空 UI 事件队列。
pub fn process_events(ui: &mut KkUi<'_>) {
    while let Some(event) = ui.poll_event() {
        match event {
            EVENT_OPEN => STATE.with(|state| state.request = Some(Request::Open)),
            EVENT_DELETE => STATE.with(|state| state.request = Some(Request::Delete)),
            EVENT_DELETE_CONFIRMED => {
                STATE.with(|state| state.request = Some(Request::DeleteConfirmed))
            }
            EVENT_NEW_NAME => STATE.with(|state| state.request = Some(Request::CreateFile)),
            EVENT_RESTORE_CONFIRMED => STATE.with(|state| state.restore = true),
            _ => {}
        }
    }
}

/// 返回上一级；已经在根目录时退回首页。
fn go_up(ui: &mut KkUi<'_>, now: u32) {
    let at_root = STATE.with(|state| state.depth == 0);
    if at_root {
        let _ = ui.navigate_back(now);
        return;
    }
    STATE.with(|state| {
        state.depth -= 1;
        state.path[state.depth] = None;
    });
    rescan();
    // 回到进这层子目录时停的那一行
    STATE.with(|state| {
        state.cursor = (state.ancestors[state.depth] as usize).min(state.count + 1);
    });
    refresh_fs_info();
    let _ = ui.navigate_to(&ROUTE_BROWSE, now);
    ui.invalidate();
}

/// 打开光标所在条目。
fn open_current(ui: &mut KkUi<'_>, now: u32) {
    let row = STATE.with(|state| state.cursor);
    match row {
        0 => go_up(ui, now),
        1 => {
            NEW_NAME.set("");
            let _ = ui.open_line_input(&NEW_NAME_BINDING);
        }
        _ => {
            let Some(index) = entry_of(row) else {
                return;
            };
            STATE.with(|state| state.target = index);
            let (name, dir) =
                STATE.with(|state| (state.entries[index].name, state.entries[index].dir));
            if dir {
                enter_dir(ui, now, name);
            } else if has_extension(&name, "TXT") {
                open_text(ui, now, name);
            } else if has_extension(&name, "BMP") {
                open_image(ui, now, name);
            } else {
                fill_info();
                let _ = ui.navigate_to(&ROUTE_FILE_INFO, now);
            }
        }
    }
}

/// 进入子目录。
fn enter_dir(ui: &mut KkUi<'_>, now: u32, name: ShortFileName) {
    let has_room = STATE.with(|state| state.depth < MAX_DEPTH);
    if !has_room {
        return;
    }
    STATE.with(|state| {
        state.ancestors[state.depth] = state.cursor as u16;
        state.path[state.depth] = Some(name);
        state.depth += 1;
    });
    rescan();
    // 新目录从第一行开始
    STATE.with(|state| state.cursor = 0);
    refresh_fs_info();
    let _ = ui.navigate_to(&ROUTE_BROWSE, now);
    ui.invalidate();
}

/// 把选中条目的信息抄进信息页状态。
fn fill_info() {
    let index = STATE.with(|state| state.target);
    STATE.with(|state| {
        let Some(entry) = state.entries.get(index).copied() else {
            return;
        };
        let mut info = InfoData {
            size: entry.size,
            dir: entry.dir,
            ..InfoData::default()
        };
        info.name_len = copy_name(&entry.name, &mut info.name);
        state.info = info;
    });
}

/// 打开文本查看页。
fn open_text(ui: &mut KkUi<'_>, now: u32, name: ShortFileName) {
    let (names, depth) = current_path();
    let len = FILE_BUF.with(|buf| card::read_file(&names[..depth], &name, buf).unwrap_or(0));
    let total = FILE_BUF.with(|buf| {
        let text = core::str::from_utf8(&buf[..len]).unwrap_or("");
        viewer::total_lines(text)
    });
    STATE.with(|state| {
        state.text_len = len;
        state.text_total = total;
        state.scroll = 0;
    });
    let _ = ui.navigate_to(&ROUTE_TEXT, now);
    ui.invalidate();
}

/// 打开图片页。
fn open_image(ui: &mut KkUi<'_>, now: u32, name: ShortFileName) {
    let (names, depth) = current_path();
    let len = FILE_BUF.with(|buf| card::read_file(&names[..depth], &name, buf).unwrap_or(0));
    let result = FILE_BUF.with(|buf| IMAGE.with(|image| bmp::decode(&buf[..len], image)));
    if let Err(reason) = result {
        defmt::warn!("bmp decode failed: {}", reason);
    }
    let _ = ui.navigate_to(&ROUTE_IMAGE, now);
    ui.invalidate();
}

/// 打开条目动作菜单。
fn open_actions(ui: &mut KkUi<'_>, now: u32) {
    let row = STATE.with(|state| state.cursor);
    let Some(index) = entry_of(row) else {
        return;
    };
    STATE.with(|state| state.target = index);
    let _ = ui.navigate_to(&ROUTE_ACTIONS, now);
}

/// 用编辑器里的名字建空文件。
fn create_file(ui: &mut KkUi<'_>, now: u32) {
    let mut name = [0u8; 13];
    let len = NEW_NAME.with(|text| {
        let len = name.len().min(text.len());
        name[..len].copy_from_slice(&text.as_bytes()[..len]);
        len
    });
    if len == 0 {
        return;
    }
    let text = core::str::from_utf8(&name[..len]).unwrap_or("");
    let (names, depth) = current_path();
    if card::write_file(&names[..depth], text, b"").is_ok() {
        rescan();
        refresh_fs_info();
    }
    let _ = ui.navigate_to(&ROUTE_BROWSE, now);
    ui.invalidate();
}

/// 删除动作菜单选中的条目。
fn delete_current(ui: &mut KkUi<'_>) {
    let index = STATE.with(|state| state.target);
    let name = STATE.with(|state| state.entries.get(index).map(|entry| entry.name));
    let Some(name) = name else {
        return;
    };
    let (names, depth) = current_path();
    match card::delete_entry(&names[..depth], &name) {
        Ok(()) => {
            rescan();
            refresh_fs_info();
        }
        Err(reason) => STATE.with(|state| state.notice = Some(reason)),
    }
    // 删完关掉动作菜单，回到刚才那个目录的列表
    STATE.with(|state| state.back = true);
    ui.invalidate();
}

/// 有没有待办的「退回上一页」。
pub fn back_pending() -> bool {
    STATE.with(|state| state.back)
}

/// 返回成功，清掉标记。
pub fn clear_back() {
    STATE.with(|state| state.back = false);
}

/// 有没有待办的格式化。主循环看到它就先画 loading 再动手。
pub fn restore_pending() -> bool {
    STATE.with(|state| state.restore)
}

/// 执行格式化并写字库里的示例内容，返回给用户看的一句话。
///
/// 调用方负责在此之前把 loading 递交给屏：格式化是同步阻塞的，
/// 只有先 flush 一帧用户才看得到「正在格式化」。
pub fn run_restore(progress: &mut dyn FnMut(u32, u32)) -> &'static str {
    STATE.with(|state| state.restore = false);
    match card::restore(progress) {
        Ok(()) => {
            STATE.with(|state| {
                state.depth = 0;
                state.path = [None; MAX_DEPTH];
                state.ancestors = [0; MAX_DEPTH];
            });
            rescan();
            refresh_fs_info();
            "Card formatted"
        }
        Err(reason) => {
            defmt::warn!("format failed: {}", reason);
            "Format failed"
        }
    }
}

/// 当前页面在路由表里的下标 + 1，`0` 表示不在表里。
pub fn page_slot(page: Option<&'static PageRoute>) -> u8 {
    let Some(page) = page else {
        return 0;
    };
    match ROUTES.iter().position(|route| core::ptr::eq(*route, page)) {
        Some(index) => index as u8 + 1,
        None => 0,
    }
}

/// 把一行字画出来，选中行反白。
pub fn draw_row(frame: &mut Frame<'_>, x_offset: i16, y: i16, text: &str, selected: bool) {
    use kk_ui::DrawMode;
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

/// 文件系统信息页的容量取值。
static FS_CAPACITY: Text = Text::literal("-");
/// 文件系统信息页的条目数。
static FS_ENTRIES: Text = Text::literal("-");

/// 新建文件名的编辑器绑定。
static NEW_NAME_BINDING: LineInputBinding = LineInputBinding {
    title: Phrase::new("New file", "新建文件"),
    value: &NEW_NAME,
    changed_event: EVENT_NEW_NAME,
};

/// 删除确认框。
static CONFIRM_DELETE: ConfirmDesc = ConfirmDesc {
    text: Phrase::new("Delete this entry?", "删除这个条目？"),
    confirmed_event: EVENT_DELETE_CONFIRMED,
    cancelled_event: EVENT_DELETE_CANCELLED,
};

/// 格式化确认框。
static CONFIRM_RESTORE: ConfirmDesc = ConfirmDesc {
    text: Phrase::new("Erase the whole card?", "清空整张卡？"),
    confirmed_event: EVENT_RESTORE_CONFIRMED,
    cancelled_event: EVENT_RESTORE_CANCELLED,
};

/// 页面：文件夹。
static ROUTE_BROWSE: PageRoute = PageRoute::Custom(&browse::BROWSE);
/// 页面：文本。
static ROUTE_TEXT: PageRoute = PageRoute::Custom(&viewer::TEXT);
/// 页面：图片。
static ROUTE_IMAGE: PageRoute = PageRoute::Custom(&viewer::IMAGE_VIEW);
/// 页面：文件信息。
static ROUTE_FILE_INFO: PageRoute = PageRoute::Custom(&fileinfo::FILE_INFO);
/// 页面：条目动作菜单。
static ROUTE_ACTIONS: PageRoute = PageRoute::Menu(&MenuPage {
    title: Phrase::new("Entry", "条目"),
    items: &[
        MenuItem {
            label: Phrase::new("Open", "打开"),
            action: MenuAction::Event(EVENT_OPEN),
        },
        MenuItem {
            label: Phrase::new("Delete", "删除"),
            action: MenuAction::Event(EVENT_DELETE),
        },
    ],
    states: None,
});
/// 页面：文件系统信息。
static ROUTE_FS_INFO: PageRoute = PageRoute::Info(&InfoPage {
    title: Phrase::new("Card", "卡信息"),
    rows: &[
        InfoRow {
            name: Phrase::new("Capacity", "容量"),
            value: &FS_CAPACITY,
        },
        InfoRow {
            name: Phrase::new("Entries", "条目"),
            value: &FS_ENTRIES,
        },
    ],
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
/// 32×32 XBM：文件夹（`icons/folder.png` 的位图版）。
const ICON_FOLDER: &[u8] = include_bytes!("../icons/folder.bin");
/// 32×32 XBM：SD 卡。
const ICON_SD_CARD: &[u8] = include_bytes!("../icons/sd-card.bin");
/// 32×32 XBM：恢复（循环箭头）。
const ICON_RESTORE: &[u8] = include_bytes!("../icons/restore.bin");

/// 页面：首页。
static ROUTE_HOME: PageRoute = PageRoute::Home(&HomePage {
    items: &[
        HomeItem {
            label: Phrase::new("Files", "文件夹"),
            icon: HomeIcon::Static(ICON_FOLDER),
            target: &ROUTE_BROWSE,
        },
        HomeItem {
            label: Phrase::new("Card", "卡信息"),
            icon: HomeIcon::Static(ICON_SD_CARD),
            target: &ROUTE_FS_INFO,
        },
        HomeItem {
            label: Phrase::new("Restore", "恢复系统"),
            icon: HomeIcon::Static(ICON_RESTORE),
            target: &ROUTE_RESTORE,
        },
    ],
});

/// 页面清单。
static ROUTES: [&PageRoute; 8] = [
    &ROUTE_HOME,
    &ROUTE_BROWSE,
    &ROUTE_TEXT,
    &ROUTE_IMAGE,
    &ROUTE_FILE_INFO,
    &ROUTE_ACTIONS,
    &ROUTE_FS_INFO,
    &ROUTE_RESTORE,
];
/// 编辑器清单。
static LINE_INPUTS: [&LineInputBinding; 1] = [&NEW_NAME_BINDING];
/// 确认框清单。
static CONFIRM_DESCS: [&ConfirmDesc; 2] = [&CONFIRM_DELETE, &CONFIRM_RESTORE];

/// 整个应用描述。
pub static APP: App = App {
    root_page: &ROUTE_HOME,
    routes: &ROUTES,
    int_bindings: &[],
    bool_bindings: &[],
    line_inputs: &LINE_INPUTS,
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
