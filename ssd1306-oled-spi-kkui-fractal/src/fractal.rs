//! 曼德博集合自绘页：整屏逐像素算分形，按 8×8 有序抖动压成 1 bit。
//!
//! C6 没有 FPU，复数坐标与迭代全走 Q16.16 定点。镜头是「推进」而不是「原地缩放」：
//! 视野以海马谷的边界点为轴缩小，同时中心朝集合外侧越让越开，于是画面里始终留着
//! 一块集合内部（黑）、一条边界和一圈背景，不会整屏扎进内部。一轮 `CYCLE_MS` 往返，
//! 上电即自动播，没有按键。

use kk_ui::{App, CustomPageHandler, DrawMode, Frame, PageRoute, Phrase, Runtime, Shared, Texts};

/// Q16.16 定点数：低 16 位是小数。
type Q = i32;

/// 把十进制值换成 Q16.16。
const fn q(value: f32) -> Q {
    (value * 65536.0) as Q
}

/// 镜头的轴：海马谷的边界点，全集视野下的中心就落在它上面。
const LIMIT_C: (Q, Q) = (q(-0.775_683_77), q(0.136_467_37));
/// 中心相对镜头的轴往外让开的方向：这附近的集合内部在右下方，所以朝左上让。
/// 分量是 `±1/√2` 的 Q16.16 值。
const AWAY: (Q, Q) = (-46341, 46341);
/// 外移量上限，按视野宽度的百分比算，实际值是它乘以 `1 - 1/zoom`。
const AWAY_PERCENT: i64 = 45;
/// 全景的视野宽度：整个集合横跨约 2.5，两边各留一圈背景。
const START_SPAN: Q = q(3.5);
/// 最深放大 2^4 = 16 倍。再深 Q16.16 的迭代误差会和像素尺寸同量级，画面出格纹。
const MAX_LEVEL: u8 = 4;
/// 逃逸半径的平方（Q16.16，半径 2）。
const ESCAPE_R2: i64 = 4 << 16;
/// 一轮「推进到底再退回」的时长，毫秒。
const CYCLE_MS: u32 = 120_000;

/// 逃逸判定的迭代上限，随放大深度增加：深层边界外的点逃逸得慢得多。
const fn max_iter(level: u8) -> u32 {
    64 + level as u32 * 40
}

/// 8×8 有序抖动矩阵，值是覆盖率要越过的阈值（0..=63）。
const BAYER: [u8; 64] = [
    0, 32, 8, 40, 2, 34, 10, 42, //
    48, 16, 56, 24, 50, 18, 58, 26, //
    12, 44, 4, 36, 14, 46, 6, 38, //
    60, 28, 52, 20, 62, 30, 54, 22, //
    3, 35, 11, 43, 1, 33, 9, 41, //
    51, 19, 59, 27, 49, 17, 57, 25, //
    15, 47, 7, 39, 13, 45, 5, 37, //
    63, 31, 55, 23, 61, 29, 53, 21, //
];

/// 放大倍数的标签，下标是 2 的指数。
const ZOOM_LABELS: [&str; MAX_LEVEL as usize + 1] = ["x1", "x2", "x4", "x8", "x16"];

/// Q16.16 乘法。
fn mul(a: Q, b: Q) -> Q {
    ((a as i64 * b as i64) >> 16) as Q
}

/// 一帧的取景。
#[derive(Clone, Copy, PartialEq)]
struct View {
    /// 视野中心 x。
    cx: Q,
    /// 视野中心 y。
    cy: Q,
    /// 视野宽度，纵向按像素比例取一半。
    span: Q,
    /// 当前放大档位（2 的指数），用于标签。
    level: u8,
}

impl View {
    /// 全景起点，也就是共享单元的初值。
    const START: Self = Self {
        cx: LIMIT_C.0,
        cy: LIMIT_C.1,
        span: START_SPAN,
        level: 0,
    };
}

/// `t_ms` 时刻的取景：三角波往返，档内线性插值让放大连续不跳。
fn view_at(t_ms: u32) -> View {
    let half = (CYCLE_MS / 2) as i64;
    let phase = (t_ms % CYCLE_MS) as i64;
    let tri = if phase < half {
        phase
    } else {
        CYCLE_MS as i64 - phase
    };
    // 0..=MAX_LEVEL 的指数进度，Q16.16。
    let grow = tri * (MAX_LEVEL as i64 * 65536) / half;
    let level = (grow >> 16) as u8;
    let frac = grow & 0xFFFF;

    // 档位两端的视野宽度，中间按 frac 插值；最后一档的 frac 恒为 0。
    let from = (START_SPAN >> level) as i64;
    let next = if level < MAX_LEVEL {
        (START_SPAN >> (level + 1)) as i64
    } else {
        from
    };
    let span = (from + (next - from) * frac / 65536) as Q;

    // 镜头推进：视野缩小的同时中心朝外让开，且越深让得越多。让开的量按 (1 - 1/zoom)
    // 走，正好抵消「视野缩到集合内部」的趋势，画面里始终留着黑块、边界和背景。
    let inv = (span as i64 * 65536 / START_SPAN as i64) as Q;
    let off = mul((span as i64 * AWAY_PERCENT / 100) as Q, 65536 - inv);
    View {
        cx: LIMIT_C.0 + mul(off, AWAY.0),
        cy: LIMIT_C.1 + mul(off, AWAY.1),
        span,
        level,
    }
}

/// 逃逸迭代次数，返回 `max_iter` 表示落在集合内部。
fn escape(cx: Q, cy: Q, max_iter: u32) -> u32 {
    let mut zr: Q = 0;
    let mut zi: Q = 0;
    for iter in 0..max_iter {
        let zr2 = mul(zr, zr);
        let zi2 = mul(zi, zi);
        if zr2 as i64 + zi2 as i64 > ESCAPE_R2 {
            return iter;
        }
        zi = 2 * mul(zr, zi) + cy;
        zr = zr2 - zi2 + cx;
    }
    max_iter
}

/// 迭代次数 → 抖动覆盖率（0..=63）：内部点不画，越早逃逸画得越稀。
fn coverage(iter: u32, max_iter: u32) -> u8 {
    if iter >= max_iter {
        return 0;
    }
    (iter * 63 / max_iter) as u8
}

/// 把取景下的分形画满整块画布，`x_offset` 是页面切换动画的横向位移。
fn paint(frame: &mut Frame<'_>, view: &View, x_offset: i16) {
    let width = frame.width() as i32;
    let height = frame.height() as i32;
    let step = (view.span as i64 / width as i64) as Q;
    let left = view.cx - (view.span as i64 / 2) as Q;
    let top = view.cy - (step as i64 * height as i64 / 2) as Q;
    let limit = max_iter(view.level);

    for py in 0..height {
        let cy = top + step * py;
        let row = (py as usize & 7) << 3;
        for px in 0..width {
            let iter = escape(left + step * px, cy, limit);
            if BAYER[row | (px as usize & 7)] < coverage(iter, limit) {
                frame.draw_pixel(px as i16 + x_offset, py as i16);
            }
        }
    }
}

/// 分形自绘页。
pub struct Fractal {
    /// 帧间取景；回调只拿 `&self`，所以放在共享单元里。
    state: Shared<View>,
}

impl Fractal {
    /// 初始状态：全景第一档。
    pub const fn new() -> Self {
        Self {
            state: Shared::new(View::START),
        }
    }

    /// 当前放大倍数标签，供日志用。
    pub fn zoom_label(&self) -> &'static str {
        ZOOM_LABELS[self.state.get().level as usize]
    }
}

impl CustomPageHandler for Fractal {
    /// 取景每毫秒都在变，所以几乎每拍都要重画。
    fn on_tick(&self, _ui: &mut Runtime<'_>, _page: &'static PageRoute, now: u32) -> bool {
        let view = view_at(now);
        if view == self.state.get() {
            return false;
        }
        self.state.set(view);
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
        let view = self.state.get();
        let label = ZOOM_LABELS[view.level as usize];
        let frame: &mut Frame<'_> = ui.frame_mut();
        let height = frame.height() as u16;
        frame.set_clip(clip_x, 0, clip_width, height);

        frame.clear();
        paint(frame, &view, x_offset);

        // 左上角叠一行放大倍数：先挖一块黑底，再把字画白，否则糊在分形上看不清。
        let x = 1 + x_offset;
        frame.set_draw_mode(DrawMode::Clear);
        frame.draw_box(x, 1, label.len() as u16 * 8 + 2, 16);
        frame.set_draw_mode(DrawMode::Set);
        frame.draw_text(x + 1, 1, label);

        frame.reset_clip();
    }
}

/// 整页只有这一个自绘页。
static HANDLER: Fractal = Fractal::new();
static ROUTE: PageRoute = PageRoute::Custom(&HANDLER);
static ROUTES: [&PageRoute; 1] = [&ROUTE];

/// 应用描述表：根页面就是分形，没有菜单与绑定。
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

/// 供主循环打日志用的句柄。
pub fn zoom_label() -> &'static str {
    HANDLER.zoom_label()
}
