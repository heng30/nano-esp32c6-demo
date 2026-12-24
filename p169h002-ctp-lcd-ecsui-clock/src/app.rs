//! 三种风格的时钟：科技、山水、动漫。上下左右滑动循环切换。
//!
//! 时间从开机起点的固定时刻开始走时（板子没有 RTC），只显示 `HH:MM`，
//! 用 8 px 原生字体的 4 倍字号（32 px）居中显示，保证一眼可读。

use alloc::{rc::Rc, string::ToString, vec::Vec};
use core::cell::Cell;

use ecsui::app::App;
use ecsui::core::cache::MaxSize;
use ecsui::core::reactive::Signal;
use ecsui::ecs::{Entity};
use ecsui::input::event::gesture::GestureSelectors;
use ecsui::render::font::{Font, FontManager, FontToken};
use ecsui::render::path::{Path, PathCmd};
use ecsui::types::{Color, Dimension, Fixed, Point};
use ecsui::ui::Widget;
use ecsui::ui::element::{El, Element, Layer, image, text, view};
use ecsui::ui::layout::{LayoutStyle, Position};
use ecsui::ui::property::prop;
use ecsui::ui::widgets::image::ImageSource;
use ecsui::ui::widgets::{Image, ParagraphStyle, TextAlign, TextWrap};

use crate::surface::BoardSurface;

/// 逻辑画布宽度（像素）。
pub const WIDTH: u16 = 240;
/// 逻辑画布高度（像素）。
pub const HEIGHT: u16 = 280;

/// 矢量图层的正方形 viewbox 边长：绘制时在 240×280 的画布里纵向居中（y 偏移 20）。
const VIEWBOX: f32 = 240.0;
/// 风格数量。
const STYLES: u8 = 3;
/// 滑动判定阈值（像素），起点到终点的总位移超过它才算一次切换。
const SWIPE_MIN_PX: f32 = 40.0;
/// 小字字号：默认字体原生 8 px，1 倍最清晰。
const SMALL: u16 = 8;
/// 大时间字号：与生成字库的 ppem 一致（48），原生光栅化不放大。
const BIG: u16 = 48;
/// 高分辨率时间字体的注册名。
const CLOCK_FONT_KEY: &str = "clock-hi";
/// 高分辨率时间字体（FiraMono 48 ppem，95 个可打印 ASCII 字形）。
const CLOCK_FONT: FontToken = FontToken::custom(CLOCK_FONT_KEY);
/// 生成的 MIRX 字库字节（编译期嵌入 flash）。
static CLOCK_FONT_BYTES: &[u8] = include_bytes!("clock_font.mirx");

// ------------------------------------------------------------------ 时间

/// 开机起点的当天秒数：10:08:00。
const START_SECS: u32 = 10 * 3600 + 8 * 60;
/// 一天的秒数。
const DAY_SECS: u32 = 24 * 3600;

/// 当前时间（当天已过秒数与时分秒），信号变化检测靠整数比较。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct ClockTime {
    /// 时（0..23）。
    pub h: u8,
    /// 分（0..59）。
    pub m: u8,
    /// 秒（0..59）。
    pub s: u8,
    /// 当天已过秒数（0..86399）。
    pub total: u32,
}

/// 当前时间信号，插进 World 当资源由走时系统更新。
pub struct Clock(pub Rc<Signal<ClockTime>>);

fn by_total(total: u32) -> ClockTime {
    ClockTime {
        h: (total / 3600) as u8,
        m: (total / 60 % 60) as u8,
        s: (total % 60) as u8,
        total,
    }
}

/// 时间文字：只到分钟。
struct Hm(ClockTime);

impl core::fmt::Display for Hm {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:02}:{:02}", self.0.h, self.0.m)
    }
}

/// 每帧读一次单调时钟，整秒变化时才写信号。
#[ecsui::system]
fn tick_clock(clock: res!(Clock)) {
    let elapsed = (ecsui::core::time::clock_now_ns() / 1_000_000_000) as u32;
    let total = (START_SECS + elapsed) % DAY_SECS;
    if clock.0.get().total != total {
        clock.0.set(by_total(total));
    }
}

// ------------------------------------------------------------------ 配色

const TECH_BG: Color = Color::rgb(6, 8, 22);
const TECH_GRID: Color = Color::rgb(22, 40, 66);
const TECH_DIM: Color = Color::rgb(0, 88, 118);
const TECH_GLOW: Color = Color::rgb(0, 116, 150);
const TECH_BRIGHT: Color = Color::rgb(0, 236, 255);
const TECH_MAGENTA: Color = Color::rgb(255, 60, 170);

const INK_BG: Color = Color::rgb(240, 233, 216);
const INK_TEXT: Color = Color::rgb(38, 43, 40);
const INK_DIM: Color = Color::rgb(120, 132, 124);
const INK_FAR: Color = Color::rgb(196, 202, 194);
const INK_MID: Color = Color::rgb(140, 160, 150);
const INK_NEAR: Color = Color::rgb(56, 78, 66);
const INK_SUN: Color = Color::rgb(196, 66, 52);
const INK_SEAL: Color = Color::rgb(180, 52, 42);

const ANIME_BG: Color = Color::rgb(255, 244, 248);
const ANIME_STRIPE: Color = Color::rgb(255, 218, 232);
const ANIME_WAVE: Color = Color::rgb(140, 202, 255);
const ANIME_WAVE_LIGHT: Color = Color::rgb(196, 228, 255);
const ANIME_PINK: Color = Color::rgb(255, 128, 168);
const ANIME_PURPLE: Color = Color::rgb(150, 116, 208);
const ANIME_TEXT: Color = Color::rgb(88, 64, 120);
const ANIME_CARD: Color = Color::rgb(255, 255, 255);
const ANIME_HEART: Color = Color::rgb(255, 120, 160);

/// 底部页面指示点：当前风格的颜色。
const DOT_COLORS: [Color; STYLES as usize] = [TECH_BRIGHT, INK_TEXT, ANIME_PINK];
/// 未选中指示点的颜色。
const DOT_IDLE: Color = Color::rgba(128, 128, 128, 160);

// ------------------------------------------------------------------ 路径工具

fn point_at(x: f32, y: f32) -> Point {
    Point {
        x: Fixed::from(x),
        y: Fixed::from(y),
    }
}

/// `[0, π/2]` 上的 sin 五阶泰勒展开，误差 < 5e-3。
fn sin_taylor(x: f32) -> f32 {
    let x2 = x * x;
    x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0))
}

/// `[0, π/2]` 上的 cos 六阶泰勒展开，误差 < 5e-3。
fn cos_taylor(x: f32) -> f32 {
    let x2 = x * x;
    1.0 - x2 / 2.0 * (1.0 - x2 / 12.0 * (1.0 - x2 / 30.0))
}

/// 角度（度）转 (sin, cos)：象限归约后只剩 `[0, π/2]`，core 里没有三角函数。
fn sin_cos_deg(degrees: f32) -> (f32, f32) {
    let mut deg = degrees % 360.0;
    if deg < 0.0 {
        deg += 360.0;
    }
    let quadrant = (deg / 90.0) as i32;
    let angle = (deg - quadrant as f32 * 90.0).to_radians();
    let (sin, cos) = (sin_taylor(angle), cos_taylor(angle));
    match quadrant.rem_euclid(4) {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    }
}

/// 牛顿迭代开方，`core` 里没有 `f32::sqrt`。
fn sqrt_newton(value: f32) -> f32 {
    if value <= 0.0 {
        return 0.0;
    }
    let mut guess = value.max(1.0);
    for _ in 0..16 {
        guess = 0.5 * (guess + value / guess);
    }
    guess
}

/// 极坐标转直角坐标（角度制，屏幕 y 向下）。
fn polar(cx: f32, cy: f32, radius: f32, degrees: f32) -> (f32, f32) {
    let (sin, cos) = sin_cos_deg(degrees);
    (cx + radius * cos, cy + radius * sin)
}

fn polygon_into(cmds: &mut Vec<PathCmd>, points: &[(f32, f32)]) {
    for (index, &(x, y)) in points.iter().enumerate() {
        let point = point_at(x, y);
        cmds.push(if index == 0 {
            PathCmd::MoveTo(point)
        } else {
            PathCmd::LineTo(point)
        });
    }
    cmds.push(PathCmd::Close);
}

fn push_circle(cmds: &mut Vec<PathCmd>, cx: f32, cy: f32, radius: f32, steps: usize) {
    let points: Vec<(f32, f32)> = (0..steps)
        .map(|step| polar(cx, cy, radius, 360.0 * step as f32 / steps as f32))
        .collect();
    polygon_into(cmds, &points);
}

/// 把一条线段变成一片细长四边形（没有描边，只能靠填充凑出线）。
fn push_segment(cmds: &mut Vec<PathCmd>, ax: f32, ay: f32, bx: f32, by: f32, width: f32) {
    let (dx, dy) = (bx - ax, by - ay);
    let length = sqrt_newton(dx * dx + dy * dy);
    if length < 0.5 {
        return;
    }
    let (nx, ny) = (-dy / length * width * 0.5, dx / length * width * 0.5);
    polygon_into(
        cmds,
        &[
            (ax + nx, ay + ny),
            (bx + nx, by + ny),
            (bx - nx, by - ny),
            (ax - nx, ay - ny),
        ],
    );
}

/// 四角星：8 个顶点交替取外/内半径。
fn push_star(cmds: &mut Vec<PathCmd>, cx: f32, cy: f32, outer: f32, inner: f32, rotation_deg: f32) {
    let points: Vec<(f32, f32)> = (0..8)
        .map(|index| {
            let radius = if index % 2 == 0 { outer } else { inner };
            polar(cx, cy, radius, rotation_deg + 45.0 * index as f32 - 90.0)
        })
        .collect();
    polygon_into(cmds, &points);
}

/// 心形多边形：经典参数曲线，`size` 是半宽（像素）。
fn push_heart(cmds: &mut Vec<PathCmd>, cx: f32, cy: f32, size: f32) {
    let mut points = Vec::with_capacity(48);
    for step in 0..48 {
        let t = 360.0 * step as f32 / 48.0;
        let (s1, c1) = sin_cos_deg(t);
        let (_, c2) = sin_cos_deg(2.0 * t);
        let (_, c3) = sin_cos_deg(3.0 * t);
        let (_, c4) = sin_cos_deg(4.0 * t);
        let hx = 16.0 * s1 * s1 * s1;
        let hy = -(13.0 * c1 - 5.0 * c2 - 2.0 * c3 - c4);
        points.push((cx + hx * size / 16.0, cy + hy * size / 16.0));
    }
    polygon_into(cmds, &points);
}

// ------------------------------------------------------------------ 科技风矢量

/// 圆环中心（矢量坐标，屏上 y 加 20）：屏 (120, 132)。
const TECH_CX: f32 = 120.0;
const TECH_CY: f32 = 112.0;
/// 圆环外半径（矢量像素）。
const TECH_R: f32 = 90.0;

/// 背景点阵十字网格。
fn tech_grid_path() -> Path {
    let mut cmds = Vec::with_capacity(98);
    for ix in 0..7 {
        for iy in 0..7 {
            let x = 18.0 + 34.0 * ix as f32;
            let y = 2.0 + 34.0 * iy as f32;
            push_segment(&mut cmds, x - 2.0, y, x + 2.0, y, 1.0);
            push_segment(&mut cmds, x, y - 2.0, x, y + 2.0, 1.0);
        }
    }
    Path::from_owned(cmds)
}

/// 双同心圆环 + 12 刻度 + 4 个对角准星 + 顶部细线 + 四角角标。
fn tech_frame_path() -> Path {
    let mut cmds = Vec::with_capacity(140);
    push_circle(&mut cmds, TECH_CX, TECH_CY, TECH_R, 64);
    push_circle(&mut cmds, TECH_CX, TECH_CY, TECH_R - 2.0, 64);
    push_circle(&mut cmds, TECH_CX, TECH_CY, 67.0, 48);
    push_circle(&mut cmds, TECH_CX, TECH_CY, 66.0, 48);
    for index in 0..12 {
        let deg = 30.0 * index as f32;
        let long = index % 3 == 0;
        let r0 = if long { 74.0 } else { 78.0 };
        let (ax, ay) = polar(TECH_CX, TECH_CY, r0, deg);
        let (bx, by) = polar(TECH_CX, TECH_CY, 82.0, deg);
        push_segment(&mut cmds, ax, ay, bx, by, if long { 2.5 } else { 1.5 });
    }
    for index in 0..4 {
        let deg = 45.0 + 90.0 * index as f32;
        let (ax, ay) = polar(TECH_CX, TECH_CY, 82.0, deg);
        let (bx, by) = polar(TECH_CX, TECH_CY, 87.0, deg);
        push_segment(&mut cmds, ax, ay, bx, by, 1.5);
    }
    push_segment(&mut cmds, 16.0, 8.0, 224.0, 8.0, 1.5);
    for &(x, y, sx, sy) in &[
        (8.0_f32, 4.0_f32, 1.0_f32, 1.0_f32),
        (232.0, 4.0, -1.0, 1.0),
        (8.0, 236.0, 1.0, -1.0),
        (232.0, 236.0, -1.0, -1.0),
    ] {
        push_segment(&mut cmds, x, y, x + sx * 20.0, y, 2.0);
        push_segment(&mut cmds, x, y, x, y + sy * 20.0, 2.0);
    }
    Path::from_owned(cmds)
}

/// 雷达扫描扇形：从当前角度拖出 50° 的尾迹，随秒旋转一圈。
fn tech_scan_path(sec: u8) -> Path {
    let mut cmds = Vec::with_capacity(14);
    let head = -90.0 + 6.0 * f32::from(sec);
    let tail = head - 50.0;
    let mut points = Vec::with_capacity(13);
    points.push((TECH_CX, TECH_CY));
    for step in 0..=11 {
        let deg = tail + 50.0 * step as f32 / 11.0;
        points.push(polar(TECH_CX, TECH_CY, TECH_R - 3.0, deg));
    }
    polygon_into(&mut cmds, &points);
    Path::from_owned(cmds)
}

/// 亮青层：外圈秒进度弧 + 扫描线 + 弧末端圆点。
fn tech_arc_path(sec: u8) -> Path {
    let mut cmds = Vec::with_capacity(60);
    let head = -90.0 + 6.0 * f32::from(sec);
    let end = -90.0 + 360.0 * f32::from(sec.max(1)) / 60.0;
    // 外圈进度弧（r 92..95）。
    if end > -90.0 {
        let mut outer = Vec::with_capacity(56 * 2 + 2);
        for step in 0..=56 {
            let deg = -90.0 + (end + 90.0) * step as f32 / 56.0;
            outer.push(polar(TECH_CX, TECH_CY, TECH_R + 5.0, deg));
        }
        for step in 0..=56 {
            let deg = end - (end + 90.0) * step as f32 / 56.0;
            outer.push(polar(TECH_CX, TECH_CY, TECH_R + 2.0, deg));
        }
        polygon_into(&mut cmds, &outer);
    }
    // 扫描线（中心到 r 84）。
    let (bx, by) = polar(TECH_CX, TECH_CY, 84.0, head);
    push_segment(&mut cmds, TECH_CX, TECH_CY, bx, by, 2.0);
    // 弧末端圆点（r 97，避开弧带）。
    let (px, py) = polar(TECH_CX, TECH_CY, TECH_R + 7.0, head);
    push_circle(&mut cmds, px, py, 2.5, 12);
    Path::from_owned(cmds)
}

/// 品红均衡器：底部 18 根竖条，高度按秒跳动。
fn tech_eq_path(sec: u8) -> Path {
    let mut cmds = Vec::with_capacity(18 * 5);
    for index in 0..18 {
        let x = 31.5 + 10.3 * index as f32;
        let phase = f32::from(sec) * 37.0 + index as f32 * 53.0;
        let (_, cos) = sin_cos_deg(phase);
        let height = 8.0 + 14.0 * (0.5 + 0.5 * cos);
        push_segment(&mut cmds, x, 228.0, x, 228.0 - height, 5.0);
    }
    Path::from_owned(cmds)
}

// ------------------------------------------------------------------ 山水风矢量

fn ink_sun_path() -> Path {
    let mut cmds = Vec::with_capacity(36);
    push_circle(&mut cmds, 214.0, 36.0, 10.0, 32);
    Path::from_owned(cmds)
}

/// 平滑山脊：`base` 是山脚基线，每座峰是 `(中心 x, 半宽, 峰高)`，余弦钟形叠加。
fn ridge_path(base: f32, peaks: &[(f32, f32, f32)]) -> Path {
    let mut cmds = Vec::with_capacity(40);
    let mut points = Vec::with_capacity(33);
    for step in 0..=30 {
        let x = VIEWBOX * step as f32 / 30.0;
        let mut y = base;
        for &(center, width, height) in peaks {
            let t = ((x - center) / width).clamp(-1.0, 1.0);
            let (_, cos) = sin_cos_deg(180.0 * t);
            y -= height * 0.5 * (1.0 + cos);
        }
        points.push((x, y));
    }
    points.push((240.0, 240.0));
    points.push((0.0, 240.0));
    polygon_into(&mut cmds, &points);
    Path::from_owned(cmds)
}

fn ink_far_path() -> Path {
    ridge_path(150.0, &[(92.0, 84.0, 74.0), (176.0, 58.0, 46.0), (28.0, 46.0, 30.0)])
}

fn ink_mid_path() -> Path {
    ridge_path(182.0, &[(140.0, 76.0, 58.0), (58.0, 56.0, 36.0)])
}

fn ink_near_path() -> Path {
    ridge_path(214.0, &[(196.0, 84.0, 46.0), (74.0, 66.0, 30.0)])
}

/// 水面波纹（浅色叠在深色近山上）与天空飞鸟。
fn ink_ripple_path() -> Path {
    let mut cmds = Vec::with_capacity(30);
    for &(x0, y, x1) in &[(28.0_f32, 224.0_f32, 92.0_f32), (150.0, 230.0, 212.0)] {
        push_segment(&mut cmds, x0, y, x1, y, 1.5);
    }
    for &(bx, by, span) in &[(36.0_f32, 64.0_f32, 7.0_f32), (58.0, 69.0, 6.0)] {
        push_segment(&mut cmds, bx - span, by - span * 0.4, bx, by, 2.0);
        push_segment(&mut cmds, bx, by, bx + span, by - span * 0.4, 2.0);
    }
    Path::from_owned(cmds)
}

// ------------------------------------------------------------------ 动漫风矢量

fn anime_stripes_path() -> Path {
    let mut cmds = Vec::with_capacity(6);
    polygon_into(
        &mut cmds,
        &[(0.0, 0.0), (240.0, 0.0), (240.0, 34.0), (0.0, 52.0)],
    );
    Path::from_owned(cmds)
}

/// 底部波浪：上缘是正弦曲线，下缘铺满到底。
/// 底部波浪：上缘是正弦曲线，下缘铺满到底。
fn anime_wave_path(base: f32, amplitude: f32) -> Path {
    let mut cmds = Vec::with_capacity(30);
    let mut points = Vec::with_capacity(27);
    for step in 0..=24 {
        let x = VIEWBOX * step as f32 / 24.0;
        let y = base + amplitude * sin_cos_deg(x * 2.5).0;
        points.push((x, y));
    }
    points.push((240.0, 240.0));
    points.push((0.0, 240.0));
    polygon_into(&mut cmds, &points);
    Path::from_owned(cmds)
}

/// 卡片顶上的一对猫耳（底边被卡片盖住一点）。
fn anime_ears_path() -> Path {
    let mut cmds = Vec::with_capacity(10);
    polygon_into(&mut cmds, &[(44.0, 58.0), (76.0, 58.0), (52.0, 30.0)]);
    polygon_into(&mut cmds, &[(164.0, 58.0), (196.0, 58.0), (188.0, 30.0)]);
    Path::from_owned(cmds)
}

/// 四颗随秒缓慢旋转的四角星，都放在卡片外。
fn anime_stars_path(sec: u8) -> Path {
    let spin = sec as f32 * 6.0;
    let mut cmds = Vec::with_capacity(4 * 10);
    for &(cx, cy, outer, phase) in &[
        (26.0_f32, 36.0_f32, 10.0_f32, 0.0_f32),
        (212.0, 26.0, 8.0, 30.0),
        (26.0, 204.0, 8.0, 60.0),
        (214.0, 196.0, 9.0, 15.0),
    ] {
        push_star(&mut cmds, cx, cy, outer, outer * 0.36, spin + phase);
    }
    Path::from_owned(cmds)
}

fn anime_hearts_path() -> Path {
    let mut cmds = Vec::with_capacity(2 * 52);
    push_heart(&mut cmds, 54.0, 208.0, 7.0);
    push_heart(&mut cmds, 190.0, 212.0, 6.0);
    Path::from_owned(cmds)
}

// ------------------------------------------------------------------ 界面

/// 铺满画布的矢量图层（坐标在 240×240 的 viewbox 里，屏上纵向居中）。
fn layer(src: ImageSource, color: Color) -> impl Element {
    image(src.clone())
        .position(Position::Absolute)
        .left(0)
        .top(0)
        .width(WIDTH)
        .height(HEIGHT)
        .attach(Image::new(src).with_viewbox(WIDTH).with_color(color))
}

/// 按秒动画的矢量图层：只有当前风格页可见时才重建路径，隐藏时不分配。
fn anim_layer(
    style: Rc<Signal<u8>>,
    page: u8,
    color: Color,
    time: Rc<Signal<ClockTime>>,
    build: fn(u8) -> Path,
) -> impl Element {
    image(ImageSource::default())
        .position(Position::Absolute)
        .left(0)
        .top(0)
        .width(WIDTH)
        .height(HEIGHT)
        .attach(
            Image::new(ImageSource::default())
                .with_viewbox(WIDTH)
                .with_color(color),
        )
        .bind_property::<prop::ImageSource>(move || {
            if style.get() == page {
                ImageSource::Vector(build(time.get().s))
            } else {
                ImageSource::Vector(Path::new())
            }
        })
}

/// `top` 处左对齐的小标签。
fn left_label(
    content: &'static str,
    left: i32,
    top: i32,
    color: Color,
) -> impl Element {
    text(content)
        .position(Position::Absolute)
        .left(left)
        .top(top)
        .font_size(SMALL)
        .text_color(color)
        .paragraph(ParagraphStyle {
            wrap: TextWrap::NoWrap,
            ..Default::default()
        })
}

/// 水平居中的静态文字。
fn centered_text(content: &'static str, top: i32, size: u16, color: Color) -> impl Element {
    text(content)
        .position(Position::Absolute)
        .left(0)
        .top(top)
        .width(WIDTH)
        .font_size(size)
        .text_color(color)
        .paragraph(ParagraphStyle {
            align: TextAlign::Center,
            wrap: TextWrap::NoWrap,
            ..Default::default()
        })
}

/// 绑定到时间信号的居中大时间（只显示 HH:MM）。
fn clock_text(top: i32, color: Color, time: Rc<Signal<ClockTime>>) -> impl Element {
    text("")
        .position(Position::Absolute)
        .left(0)
        .top(top)
        .width(WIDTH)
        .font(CLOCK_FONT)
        .font_size(BIG)
        .text_color(color)
        .paragraph(ParagraphStyle {
            align: TextAlign::Center,
            wrap: TextWrap::NoWrap,
            ..Default::default()
        })
        .bind_property::<prop::TextContent>(move || Hm(time.get()).to_string())
}

/// 满屏的风格页面容器，只在 `style` 等于 `index` 时可见。
fn style_page(style: &Rc<Signal<u8>>, index: u8, bg: Color) -> El<Layer> {
    let style_visible = style.clone();
    view()
        .position(Position::Absolute)
        .left(0)
        .top(0)
        .width(WIDTH)
        .height(HEIGHT)
        .bg_color(bg)
        .bind_visible(move || style_visible.get() == index)
}

/// 滑动方向 → 下一个风格：左/上滑前进，右/下滑后退，循环。
fn swipe_target(dx: f32, dy: f32, current: u8) -> Option<u8> {
    let (ax, ay) = (dx.abs(), dy.abs());
    if ax.max(ay) < SWIPE_MIN_PX {
        return None;
    }
    let forward = if ax > ay { dx < 0.0 } else { dy < 0.0 };
    Some(if forward {
        (current + 1) % STYLES
    } else {
        (current + STYLES - 1) % STYLES
    })
}

/// 组装三种风格的时钟页，返回根实体。
pub fn build(app: &mut App<BoardSurface>) -> Entity {
    let time = Rc::new(Signal::new(by_total(START_SECS)));
    let style = Rc::new(Signal::new(0_u8));

    app.world.insert_resource(Clock(time.clone()));
    app.add_system(tick_clock::system());

    let fonts = FontManager::new(MaxSize::Unbound, Font::default());
    fonts.add_static(
        CLOCK_FONT_KEY,
        Font::from_ecsx(
            CLOCK_FONT_KEY,
            BIG,
            CLOCK_FONT_BYTES,
            &ecsx::reader::PayloadLimits::EMBEDDED,
        )
        .expect("clock font load"),
    );
    app.with_fonts(fonts);

    let root = app
        .spawn_root()
        .bg_color(TECH_BG)
        .layout(LayoutStyle {
            width: Dimension::px(i32::from(WIDTH)),
            height: Dimension::px(i32::from(HEIGHT)),
            ..Default::default()
        })
        .id();

    app.compose(root, move |cx| {
        // 科技风：点阵网格 + 双圆环雷达 + 扫描扇形 + 秒进度弧 + 品红均衡器。
        let time_tech = time.clone();
        cx.mount(
            style_page(&style, 0, TECH_BG)
                .child(layer(ImageSource::Vector(tech_grid_path()), TECH_GRID))
                .child(layer(ImageSource::Vector(tech_frame_path()), TECH_DIM))
                .child(anim_layer(style.clone(), 0, TECH_GLOW, time.clone(), tech_scan_path))
                .child(anim_layer(style.clone(), 0, TECH_BRIGHT, time.clone(), tech_arc_path))
                .child(anim_layer(style.clone(), 0, TECH_MAGENTA, time.clone(), tech_eq_path))
                .child(left_label("TECH 01", 16, 12, TECH_BRIGHT))
                .child(left_label("SYS.CLOCK", 152, 12, TECH_DIM))
                .child(centered_text("SYS.TIME", 90, SMALL, TECH_DIM))
                .child(centered_text("ONLINE", 168, SMALL, TECH_DIM))
                .child(clock_text(116, TECH_BRIGHT, time_tech)),
        );

        // 山水风：宣纸底 + 红日三层墨山 + 水纹飞鸟，上方墨色大字时间。
        let time_ink = time.clone();
        cx.mount(
            style_page(&style, 1, INK_BG)
                .child(layer(ImageSource::Vector(ink_sun_path()), INK_SUN))
                .child(layer(ImageSource::Vector(ink_far_path()), INK_FAR))
                .child(layer(ImageSource::Vector(ink_mid_path()), INK_MID))
                .child(layer(ImageSource::Vector(ink_near_path()), INK_NEAR))
                .child(layer(ImageSource::Vector(ink_ripple_path()), INK_BG))
                .child(left_label("INK 02", 16, 12, INK_DIM))
                .child(clock_text(44, INK_TEXT, time_ink))
                .child(
                    view()
                        .position(Position::Absolute)
                        .left(204)
                        .top(226)
                        .width(18)
                        .height(18)
                        .bg_color(INK_SEAL)
                        .border_radius(3),
                )
                .child(left_label("IN", 205, 231, INK_BG)),
        );

        // 动漫风：粉彩底 + 斜带波浪星星爱心 + 白卡片，卡片内大号时间。
        let time_anime = time.clone();
        cx.mount(
            style_page(&style, 2, ANIME_BG)
                .child(layer(ImageSource::Vector(anime_stripes_path()), ANIME_STRIPE))
                .child(layer(
                    ImageSource::Vector(anime_wave_path(210.0, 6.0)),
                    ANIME_WAVE,
                ))
                .child(layer(
                    ImageSource::Vector(anime_wave_path(200.0, 5.0)),
                    ANIME_WAVE_LIGHT,
                ))
                .child(layer(ImageSource::Vector(anime_hearts_path()), ANIME_HEART))
                .child(anim_layer(style.clone(), 2, ANIME_PINK, time.clone(), anime_stars_path))
                .child(layer(ImageSource::Vector(anime_ears_path()), ANIME_PINK))
                .child(
                    view()
                        .position(Position::Absolute)
                        .left(14)
                        .top(10)
                        .width(80)
                        .height(18)
                        .bg_color(ANIME_CARD)
                        .border_color(ANIME_PINK)
                        .border_width(2)
                        .border_radius(9),
                )
                .child(left_label("ANIME 03", 22, 15, ANIME_PINK))
                .child(
                    view()
                        .position(Position::Absolute)
                        .left(14)
                        .top(76)
                        .width(212)
                        .height(126)
                        .bg_color(ANIME_CARD)
                        .border_color(ANIME_PINK)
                        .border_width(4)
                        .border_radius(26),
                )
                .child(centered_text("GOOD DAY!", 92, SMALL, ANIME_PINK))
                .child(clock_text(108, ANIME_TEXT, time_anime))
                .child(centered_text("HAVE A NICE DAY", 174, SMALL, ANIME_PURPLE)),
        );

        // 手势层：全屏透明，压下记起点、抬起按总位移判方向。
        let start = Rc::new(Cell::new((0.0_f32, 0.0_f32)));
        let start_down = start.clone();
        let style_down = style.clone();
        let style_up = style.clone();
        cx.mount(
            view()
                .position(Position::Absolute)
                .left(0)
                .top(0)
                .width(WIDTH)
                .height(HEIGHT)
                .on(Widget::DragStart, "record swipe start", move |event| {
                    start_down.set((event.x.to_f32(), event.y.to_f32()));
                })
                .on(Widget::DragEnd, "swipe style", move |event| {
                    let (sx, sy) = start.get();
                    let dx = event.x.to_f32() - sx;
                    let dy = event.y.to_f32() - sy;
                    if let Some(next) = swipe_target(dx, dy, style_down.get()) {
                        style_up.set(next);
                    }
                }),
        );

        // 底部页面指示点。
        for index in 0..STYLES {
            let style_dot = style.clone();
            cx.mount(
                view()
                    .position(Position::Absolute)
                    .left(100 + 16 * i32::from(index))
                    .top(262)
                    .width(8)
                    .height(8)
                    .border_radius(4)
                    .bg_color(DOT_IDLE)
                    .bind_property::<prop::BackgroundColor>(move || {
                        if style_dot.get() == index {
                            DOT_COLORS[index as usize].into()
                        } else {
                            DOT_IDLE.into()
                        }
                    }),
            );
        }
    });

    root
}
