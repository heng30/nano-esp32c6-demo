//! 音乐播放器页：左边转盘与唱臂，右边曲名、进度条与两行歌词。
//!
//! kk-ui-rs 只有一套 16×16 点阵字库，128×64 一屏四行，所以比 `ssd1306-oled-spi-mirui`
//! 那版少一行歌词：右列顶行曲名、进度条，剩下两行是当前句（反白）与下一句。
//! 整页是一个 [`CustomPageHandler`] 自绘页，转角与唱针位置由 `on_tick` 从毫秒时间现算；
//! 没有按键，36 秒一轮自动循环。

use kk_ui::{
    App, CustomPageHandler, DrawMode, Frame, PageRoute, Phrase, Runtime, Shared, Texts, cos_q12,
    draw_progress_bar, sin_q12,
};

/// 盘心（像素）。
const DISC_C: (i16, i16) = (28, 36);
/// 唱片半径。
const DISC_R: u16 = 22;
/// 中心标签半径：纹路从这里开始。
const LABEL_R: u16 = 7;
/// 纹路环间隔（像素）。
const GROOVE_STEP: u16 = 5;
/// 唱臂支点，在盘外右上。
const PIVOT: (i16, i16) = (53, 5);
/// 唱针行程：进度 0 在标签外沿，进度 1000 在盘边内侧。
const NEEDLE_R0: i32 = LABEL_R as i32 + 2;
const NEEDLE_R1: i32 = DISC_R as i32 - 3;
/// 唱针所在方位的角度（度），右上。
const NEEDLE_DEG: i32 = 42;
/// 转速 33⅓ rpm ≈ 200°/s。
const DEG_PER_S: u32 = 200;
/// 转一整圈的时间（毫秒）。
const TURN_MS: u32 = 3_600_000 / DEG_PER_S;

/// 右列左边界：让开唱臂支点在盘外右上那一段。
const COL_X: i16 = 56;
/// 右列宽度（到屏右边留 2 px）。
const COL_W: u16 = 126 - COL_X as u16;
/// 曲名行。
const TITLE_Y: i16 = 0;
/// 进度条。
const BAR_Y: i16 = 17;
const BAR_H: u16 = 5;
/// 当前句歌词行；下一句在它下面隔一行。
const LYRIC_Y: i16 = 24;
/// 歌词行高。
const ROW_H: i16 = 16;

/// 一首歌：时长、曲名与歌词（右列只有 8 个 ASCII 字符宽，一行最多 8 个字符）。
struct Song {
    /// 时长，毫秒。
    ms: u32,
    /// 曲名。
    title: &'static str,
    /// 歌词，按播放顺序。
    lines: &'static [&'static str],
}

/// 播放列表，走完 [`CYCLE_MS`] 后回到第一首。
const SONGS: [Song; 3] = [
    Song {
        ms: 12_000,
        title: "NEON",
        lines: &["neon sky", "silicon", "bus ride", "no sleep"],
    },
    Song {
        ms: 9_000,
        title: "STATIC",
        lines: &["static", "on radio", "sings to", "the city"],
    },
    Song {
        ms: 15_000,
        title: "GROOVE",
        lines: &["dance on", "black", "needle", "groove"],
    },
];

/// 播放列表总时长（毫秒）。
const CYCLE_MS: u32 = 12_000 + 9_000 + 15_000;

/// 页面每帧要显示的读数。
#[derive(Clone, Copy, PartialEq)]
struct Readout {
    /// 曲名。
    title: &'static str,
    /// 当前句歌词。
    now: &'static str,
    /// 下一句歌词，末尾为空。
    next: &'static str,
    /// 本首已播比例，0–1000。
    progress: u16,
    /// 盘面转角，0–359 度。
    spin: u16,
}

impl Readout {
    /// 还没播时的空读数。
    const BLANK: Self = Self {
        title: "",
        now: "",
        next: "",
        progress: 0,
        spin: 0,
    };
}

/// 播放器自绘页。
pub struct Player {
    /// 帧间读数；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<Readout>,
}

impl Player {
    /// 初始状态。
    pub const fn new() -> Self {
        Self {
            state: Shared::new(Readout::BLANK),
        }
    }
}

impl CustomPageHandler for Player {
    fn on_tick(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, now: u32) -> bool {
        let readout = readout(now);
        if readout == self.state.get() {
            return false;
        }
        self.state.set(readout);
        true
    }

    fn on_draw(
        &self,
        ui: &mut Runtime<'_>,
        _page: &'static PageRoute,
        x_offset: i16,
        clip_x: i16,
        clip_width: u16,
    ) {
        let state = self.state.get();
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height() as u16;
        frame.set_clip(clip_x, 0, clip_width, height);

        // 盘面只画线、盘体留黑：唱臂也是白的，填白盘面会让它整段消失。
        frame.draw_circle(DISC_C.0, DISC_C.1, DISC_R);
        let mut r = LABEL_R + GROOVE_STEP;
        while r < DISC_R - 1 {
            frame.draw_circle(DISC_C.0, DISC_C.1, r);
            r += GROOVE_STEP;
        }
        frame.draw_disc(DISC_C.0, DISC_C.1, LABEL_R);
        frame.set_draw_mode(DrawMode::Clear);
        frame.draw_disc(DISC_C.0, DISC_C.1, 2);
        frame.set_draw_mode(DrawMode::Set);

        // 转动：从标签外沿甩到盘边的一条白线，绕盘心扫过去。
        let spin = state.spin as i32 * 256;
        let (inner_x, inner_y) = radial(spin, LABEL_R as i32);
        let (outer_x, outer_y) = radial(spin, DISC_R as i32 - 3);
        frame.draw_line(inner_x, inner_y, outer_x, outer_y);

        // 唱臂：支点到唱针，针头比臂粗一格。
        let reach = NEEDLE_R0 + (NEEDLE_R1 - NEEDLE_R0) * state.progress as i32 / 1000;
        let (needle_x, needle_y) = radial(NEEDLE_DEG * 256, reach);
        frame.draw_line(PIVOT.0, PIVOT.1, needle_x, needle_y);
        frame.draw_disc(PIVOT.0, PIVOT.1, 2);
        frame.draw_box(needle_x - 1, needle_y - 1, 3, 3);

        let x = COL_X + x_offset;
        frame.draw_text(x, TITLE_Y, state.title);
        draw_progress_bar(frame, x, BAR_Y, COL_W, BAR_H, state.progress, 1000);
        // 当前句反白：先铺白底，再用 Clear 抠字。
        frame.draw_box(x, LYRIC_Y, COL_W, ROW_H as u16);
        frame.set_draw_mode(DrawMode::Clear);
        frame.draw_text(x, LYRIC_Y, state.now);
        frame.set_draw_mode(DrawMode::Set);
        frame.draw_text(x, LYRIC_Y + ROW_H, state.next);

        frame.reset_clip();
    }
}

/// 把 t 时刻换算成（正在放的那首，本首已播毫秒）。
fn locate(t_ms: u32) -> (&'static Song, u32) {
    let mut pos = t_ms % CYCLE_MS;
    for song in &SONGS {
        if pos < song.ms {
            return (song, pos);
        }
        pos -= song.ms;
    }
    (&SONGS[SONGS.len() - 1], 0)
}

/// t 时刻应该显示的读数。
fn readout(t_ms: u32) -> Readout {
    let (song, pos) = locate(t_ms);
    let count = song.lines.len();
    let line = (pos as usize * count / song.ms as usize).min(count - 1);
    Readout {
        title: song.title,
        now: song.lines[line],
        next: song.lines.get(line + 1).copied().unwrap_or(""),
        progress: (pos * 1000 / song.ms) as u16,
        spin: (t_ms % TURN_MS * DEG_PER_S / 1000) as u16,
    }
}

/// 自 12 点方向顺时针 `angle`（Q8 度）、距盘心 `r` 像素处的点。
fn radial(angle: i32, r: i32) -> (i16, i16) {
    (
        DISC_C.0 + (sin_q12(angle) * r / 4096) as i16,
        DISC_C.1 - (cos_q12(angle) * r / 4096) as i16,
    )
}

/// 整页只有这一个自绘页。
static HANDLER: Player = Player::new();
static ROUTE: PageRoute = PageRoute::Custom(&HANDLER);
static ROUTES: [&PageRoute; 1] = [&ROUTE];

/// 应用描述表：根页面就是播放器，没有菜单与绑定。
pub static APP: App = App {
    root_page: &ROUTE,
    routes: &ROUTES,
    int_bindings: &[],
    bool_bindings: &[],
    line_inputs: &[],
    confirm_descs: &[],
    texts: Texts {
        return_text: Phrase::new("Back", "返回"),
        cancel_text: Phrase::new("Cancel", "取消"),
        confirm_text: Phrase::new("OK", "确定"),
        on_text: Phrase::new("On", "开"),
        off_text: Phrase::new("Off", "关"),
        message_title: Phrase::new("Message", "消息"),
    },
};
