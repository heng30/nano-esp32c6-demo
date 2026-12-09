//! 摄像头镜头光圈演示：上半屏是随 Aperture 滑块开合的虹膜光圈，下半屏是曝光/对焦面板。
//!
//! 界面照 `ecsui/examples/sim/demo.rs` 搬过来，只把 360×258 的画布按 240×280 竖屏重排
//! （左右并排改成上下堆叠，并去掉右侧的直方图）。

use alloc::{format, rc::Rc, string::String, string::ToString, vec::Vec};

use ecsui::app::App;
use ecsui::core::reactive::Signal;
use ecsui::ecs::{DeltaTimeMs, Entity};
use ecsui::render::path::{Path, PathCmd};
use ecsui::types::{Color, Dimension, Fixed, Point};
use ecsui::ui;
use ecsui::ui::layout::{LayoutStyle, Position};
use ecsui::ui::property::prop;
use ecsui::ui::widgets::{Image, Slider, Text, image::ImageSource};

use crate::surface::BoardSurface;

/// 逻辑画布宽度（像素）。
pub const WIDTH: u16 = 240;
/// 逻辑画布高度（像素）。
pub const HEIGHT: u16 = 280;

// ------------------------------------------------------------------ 配色

const BG: Color = Color::rgb(20, 23, 28);
const CARD: Color = Color::rgb(30, 34, 41);
const CARD_EDGE: Color = Color::rgb(44, 49, 58);
const LABEL: Color = Color::rgb(139, 149, 165);
const DIM: Color = Color::rgb(125, 135, 149);
const TEXT: Color = Color::rgb(232, 235, 242);
const ACCENT: Color = Color::rgb(232, 84, 63);
const TRACK: Color = Color::rgb(51, 57, 68);

// ------------------------------------------------------------------ 镜头几何

const LENS_CX: f32 = 120.0;
const LENS_CY: f32 = 90.0;
/// 齿轮外圈半径。
const GEAR_R: f32 = 56.0;
/// 光圈叶片外缘半径。
const BLADE_R: f32 = 40.0;
const BLADES: usize = 7;

/// 由光圈开合比（0 = 全开，1 = 收到最小）算出孔径半径与叶片旋角。
fn aperture_shape(ratio: f32) -> (f32, f32) {
    let iris = 16.0 - 12.0 * ratio;
    let twist = 6.0 + 44.0 * ratio;
    (iris, twist)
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

/// 极坐标转直角坐标（角度制，屏幕 y 向下）。
fn polar(radius: f32, degrees: f32) -> Point {
    let (sin, cos) = sin_cos_deg(degrees);
    Point {
        x: Fixed::from(LENS_CX + radius * cos),
        y: Fixed::from(LENS_CY + radius * sin),
    }
}

fn circle_into(cmds: &mut Vec<PathCmd>, radius: f32, steps: usize) {
    for step in 0..steps {
        let degrees = 360.0 * step as f32 / steps as f32;
        let point = polar(radius, degrees);
        if step == 0 {
            cmds.push(PathCmd::MoveTo(point));
        } else {
            cmds.push(PathCmd::LineTo(point));
        }
    }
    cmds.push(PathCmd::Close);
}

fn circle_path(radius: f32) -> Path {
    let mut cmds = Vec::with_capacity(50);
    circle_into(&mut cmds, radius, 48);
    Path::from_owned(cmds)
}

/// 同心圆环：外圆 + 内圆，靠 even-odd 填充规则挖空。
fn ring_path(outer: f32, inner: f32) -> Path {
    let mut cmds = Vec::with_capacity(2 * 48 + 2);
    circle_into(&mut cmds, outer, 48);
    circle_into(&mut cmds, inner, 48);
    Path::from_owned(cmds)
}

/// 齿轮外圈：每个齿由外圆与内圆交替的折线拼成。
fn gear_path(outer: f32, inner: f32, teeth: usize) -> Path {
    let mut cmds = Vec::with_capacity(teeth * 8 + 2);
    for tooth in 0..teeth {
        let base = 360.0 * tooth as f32 / teeth as f32;
        let step = 360.0 / teeth as f32;
        let points = [
            (outer, base),
            (outer, base + step * 0.45),
            (inner, base + step * 0.55),
            (inner, base + step * 0.95),
        ];
        for (index, (radius, degrees)) in points.into_iter().enumerate() {
            let point = polar(radius, degrees);
            if tooth == 0 && index == 0 {
                cmds.push(PathCmd::MoveTo(point));
            } else {
                cmds.push(PathCmd::LineTo(point));
            }
        }
    }
    cmds.push(PathCmd::Close);
    Path::from_owned(cmds)
}

/// 叶片之间留出的缝宽（角度）。
const BLADE_GAP: f32 = 1.2;

/// 7 片叶片：每片是从外缘切到孔径圆的四边形，外缘相对内缘旋开一点。
fn blade_path(ratio: f32) -> Path {
    let (iris, twist) = aperture_shape(ratio);
    let step = 360.0 / BLADES as f32;
    let mut cmds = Vec::with_capacity(BLADES * 5);
    for blade in 0..BLADES {
        let start = step * blade as f32 + BLADE_GAP;
        let end = start + step - BLADE_GAP * 2.0;
        let corners = [
            polar(BLADE_R, start),
            polar(BLADE_R, end),
            polar(iris, end + twist),
            polar(iris, start + twist),
        ];
        for (index, point) in corners.into_iter().enumerate() {
            if index == 0 {
                cmds.push(PathCmd::MoveTo(point));
            } else {
                cmds.push(PathCmd::LineTo(point));
            }
        }
        cmds.push(PathCmd::Close);
    }
    Path::from_owned(cmds)
}

/// 孔径多边形：叶片内缘围出来的正多边形。
fn iris_opening_path(ratio: f32) -> Path {
    let (iris, twist) = aperture_shape(ratio);
    let step = 360.0 / BLADES as f32;
    let mut cmds = Vec::with_capacity(BLADES + 1);
    for blade in 0..BLADES {
        let point = polar(iris, step * blade as f32 + twist);
        if blade == 0 {
            cmds.push(PathCmd::MoveTo(point));
        } else {
            cmds.push(PathCmd::LineTo(point));
        }
    }
    cmds.push(PathCmd::Close);
    Path::from_owned(cmds)
}

/// 顶部孔径指针：朝下的红色三角。
fn marker_path() -> Path {
    let top = LENS_CY - GEAR_R - 14.0;
    Path::from_owned(alloc::vec![
        PathCmd::MoveTo(Point {
            x: Fixed::from(LENS_CX),
            y: Fixed::from(top),
        }),
        PathCmd::LineTo(Point {
            x: Fixed::from(LENS_CX - 5.0),
            y: Fixed::from(top + 8.0),
        }),
        PathCmd::LineTo(Point {
            x: Fixed::from(LENS_CX + 5.0),
            y: Fixed::from(top + 8.0),
        }),
        PathCmd::Close,
    ])
}

/// 滑块值（f 数）映射到 0..1 的开合比。
fn aperture_ratio(value: Fixed) -> f32 {
    let ratio = (value - Fixed::from(1.4)) / (Fixed::from(16.0) - Fixed::from(1.4));
    ratio.clamp(Fixed::ZERO, Fixed::ONE).to_f32()
}

/// 焦点距离读数：滑块右端表示手动无穷远。
fn focus_label(value: Fixed) -> String {
    let metres = value.to_f32();
    if metres >= 4.5 {
        String::from("mf")
    } else {
        format!("{metres:.1} m")
    }
}

// ------------------------------------------------------------------ 界面

/// 拍照闪光的剩余强度，由系统逐帧衰减。
struct ShutterFlash(Rc<Signal<u8>>);

#[ecsui::system]
fn decay_flash(flash: res!(ShutterFlash), dt: res!(optional DeltaTimeMs)) {
    let level = flash.0.get();
    if level == 0 {
        return;
    }
    let step = (dt.as_ref().map_or(16, |dt| dt.0) * 255 / 180).max(1) as u8;
    flash.0.set(level.saturating_sub(step));
}

/// 组装演示界面，返回根实体。
pub fn build(app: &mut App<BoardSurface>) -> Entity {
    let root = app
        .spawn_root()
        .bg_color(BG)
        .layout(LayoutStyle {
            width: Dimension::px(i32::from(WIDTH)),
            height: Dimension::px(i32::from(HEIGHT)),
            ..Default::default()
        })
        .id();

    let aperture = Rc::new(Signal::new(Fixed::from(4.0)));
    let reads = aperture.clone();
    let writes = aperture.clone();
    let focus = Rc::new(Signal::new(Fixed::from(1.2)));
    let focus_reads = focus.clone();
    let focus_writes = focus.clone();
    let video = Rc::new(Signal::new(false));
    let video_reads = video.clone();
    let video_writes = video.clone();
    let flash = Rc::new(Signal::new(0_u8));
    let flash_reads = flash.clone();
    let flash_writes = flash.clone();
    let shots = Rc::new(Signal::new(1284_i32));
    let shots_reads = shots.clone();
    let shots_writes = shots.clone();

    app.world.insert_resource(ShutterFlash(flash));
    app.add_system(decay_flash::system());

    app.compose(root, move |cx| {
        // 状态行。
        ui! {
            Text ("Iris", position: Position::Absolute, left: 8, top: 6, font_size: 9,
                  text_color: TEXT)
        };
        ui! {
            Text ("3lens", position: Position::Absolute, left: 40, top: 7, font_size: 6,
                  text_color: DIM)
        };
        ui! {
            Text ("1/4", position: Position::Absolute, left: 72, top: 7, font_size: 6,
                  text_color: DIM)
        };
        ui! {
            Text ("Connected", position: Position::Absolute, left: 150, top: 7, font_size: 6,
                  text_color: TEXT)
        };
        let remaining = ui! {
            Text ("1284", position: Position::Absolute, left: 212, top: 7, font_size: 6,
                  text_color: DIM)
        };
        let remaining_bind = shots_reads.clone();
        cx.bind_property::<prop::TextContent>(remaining, move || remaining_bind.get().to_string());

        // 上半屏：镜头卡片。
        ui! {
            View (position: Position::Absolute, left: 8, top: 20, width: 224, height: 130,
                  bg_color: CARD, border_color: CARD_EDGE, border_width: 1, border_radius: 6)
        };

        ui! {
            Image (
                src: ImageSource::Vector(ring_path(GEAR_R, GEAR_R - 4.0)),
                position: Position::Absolute,
                left: 0,
                top: 0,
                width: WIDTH,
                height: WIDTH,
                viewbox: WIDTH,
                color: Color::rgb(38, 42, 50)
            )
        };
        ui! {
            Image (
                src: ImageSource::Vector(gear_path(GEAR_R, GEAR_R - 6.0, 44)),
                position: Position::Absolute,
                left: 0,
                top: 0,
                width: WIDTH,
                height: WIDTH,
                viewbox: WIDTH,
                color: Color::rgb(54, 59, 68)
            )
        };
        ui! {
            Image (
                src: ImageSource::Vector(ring_path(GEAR_R - 6.0, GEAR_R - 10.0)),
                position: Position::Absolute,
                left: 0,
                top: 0,
                width: WIDTH,
                height: WIDTH,
                viewbox: WIDTH,
                color: Color::rgb(25, 28, 34)
            )
        };
        ui! {
            Image (
                src: ImageSource::Vector(ring_path(GEAR_R - 10.0, GEAR_R - 15.0)),
                position: Position::Absolute,
                left: 0,
                top: 0,
                width: WIDTH,
                height: WIDTH,
                viewbox: WIDTH,
                color: Color::rgb(46, 51, 60)
            )
        };
        ui! {
            Image (
                src: ImageSource::Vector(circle_path(GEAR_R - 15.0)),
                position: Position::Absolute,
                left: 0,
                top: 0,
                width: WIDTH,
                height: WIDTH,
                viewbox: WIDTH,
                color: Color::rgb(27, 31, 37)
            )
        };
        ui! {
            Image (
                src: ImageSource::Vector(ring_path(BLADE_R, BLADE_R - 2.0)),
                position: Position::Absolute,
                left: 0,
                top: 0,
                width: WIDTH,
                height: WIDTH,
                viewbox: WIDTH,
                color: Color::rgb(22, 25, 30)
            )
        };
        ui! {
            Image (
                src: ImageSource::Vector(marker_path()),
                position: Position::Absolute,
                left: 0,
                top: 0,
                width: WIDTH,
                height: WIDTH,
                viewbox: WIDTH,
                color: ACCENT
            )
        };

        // 光圈叶片随滑块开合：src 绑定到 Aperture 信号，滑块一动就重算路径。
        let blades = ui! {
            Image (
                position: Position::Absolute,
                left: 0,
                top: 0,
                width: WIDTH,
                height: WIDTH,
                viewbox: WIDTH,
                color: Color::rgb(62, 68, 79)
            )
        };
        let opening = ui! {
            Image (
                position: Position::Absolute,
                left: 0,
                top: 0,
                width: WIDTH,
                height: WIDTH,
                viewbox: WIDTH,
                color: ACCENT
            )
        };
        let blade_signal = reads.clone();
        let opening_signal = reads.clone();
        cx.bind_property::<prop::ImageSource>(blades, move || {
            ImageSource::Vector(blade_path(aperture_ratio(blade_signal.get())))
        });
        cx.bind_property::<prop::ImageSource>(opening, move || {
            ImageSource::Vector(iris_opening_path(aperture_ratio(opening_signal.get())))
        });

        // 下半屏：曝光面板。
        ui! {
            View (position: Position::Absolute, left: 8, top: 154, width: 224, height: 118,
                  bg_color: CARD, border_color: CARD_EDGE, border_width: 1, border_radius: 6)
        };

        ui! {
            Text ("Exposure", position: Position::Absolute, left: 16, top: 160, font_size: 7,
                  text_color: LABEL)
        };
        for (index, (label, value)) in [("Aperture", "f/4"), ("Shutter", "1/250"), ("ISO", "100")]
            .into_iter()
            .enumerate()
        {
            let column = 16 + 74 * index as i32;
            ui! {
                Text (label, position: Position::Absolute, left: column, top: 172, font_size: 5,
                      text_color: DIM)
            };
            ui! {
                Text (value, position: Position::Absolute, left: column, top: 178, font_size: 8,
                      text_color: TEXT)
            };
        }

        ui! {
            Text ("Aperture", position: Position::Absolute, left: 16, top: 194, font_size: 8,
                  text_color: LABEL)
        };
        ui! {
            Slider (
                id: "aperture",
                min: Fixed::from(1.4),
                max: Fixed::from(16.0),
                value: Fixed::from(4.0),
                position: Position::Absolute,
                left: 16,
                top: 204,
                width: 150,
                height: 10,
                track_color: TRACK,
                fill_color: ACCENT,
                thumb_color: TEXT
            ) on ValueChanged {
                writes.set(event.new);
            }
        };
        for (index, label) in ["1.4", "2.8", "5.6", "8", "16"].into_iter().enumerate() {
            ui! {
                Text (label, position: Position::Absolute, left: 16 + 32 * index as i32, top: 216,
                      font_size: 5, text_color: DIM)
            };
        }

        ui! {
            Text ("Focus", position: Position::Absolute, left: 16, top: 228, font_size: 7,
                  text_color: LABEL)
        };
        let focus_readout = ui! {
            Text ("0.6 m", position: Position::Absolute, left: 108, top: 228, font_size: 6,
                  text_color: LABEL)
        };
        let focus_text = focus_reads.clone();
        cx.bind_property::<prop::TextContent>(focus_readout, move || focus_label(focus_text.get()));
        ui! {
            Slider (
                id: "focus",
                min: Fixed::from(0.5),
                max: Fixed::from(5.0),
                value: Fixed::from(1.2),
                position: Position::Absolute,
                left: 16,
                top: 238,
                width: 150,
                height: 8,
                track_color: TRACK,
                fill_color: TEXT,
                thumb_color: TEXT
            ) on ValueChanged {
                focus_writes.set(event.new);
            }
        };
        for (index, label) in ["0.5", "1", "2", "5", "mf"].into_iter().enumerate() {
            ui! {
                Text (label, position: Position::Absolute, left: 16 + 32 * index as i32, top: 248,
                      font_size: 5, text_color: DIM)
            };
        }

        // 右下：模式标签 + 快门键 + 余量。
        let photo_label = ui! {
            Text ("Photo", position: Position::Absolute, left: 176, top: 194, font_size: 7,
                  text_color: TEXT)
        };
        let video_label = ui! {
            Text ("Video", position: Position::Absolute, left: 176, top: 206, font_size: 7,
                  text_color: DIM)
        };
        let photo_bind = video_writes.clone();
        let video_bind = video_writes.clone();
        let photo_color = video_reads.clone();
        let video_color = video_reads.clone();
        cx.bind_property::<prop::TextColor>(photo_label, move || {
            (if photo_color.get() { DIM } else { TEXT }).into()
        });
        cx.bind_property::<prop::TextColor>(video_label, move || {
            (if video_color.get() { TEXT } else { DIM }).into()
        });
        ui! {
            View (position: Position::Absolute, left: 176, top: 192, width: 44, height: 12)
            on Tap {
                photo_bind.set(false);
            }
        };
        ui! {
            View (position: Position::Absolute, left: 176, top: 204, width: 44, height: 12)
            on Tap {
                video_bind.set(true);
            }
        };
        ui! {
            View (position: Position::Absolute, left: 176, top: 218, width: 32, height: 32,
                  bg_color: ACCENT, border_color: Color::rgb(240, 240, 244), border_width: 2,
                  border_radius: 16)
            on Tap {
                flash_writes.set(255);
                shots_writes.set(shots_writes.get() - 1);
            }
        };
        ui! {
            Text ("photos", position: Position::Absolute, left: 176, top: 256, font_size: 5,
                  text_color: DIM)
        };
        ui! {
            Text ("left", position: Position::Absolute, left: 176, top: 264, font_size: 5,
                  text_color: DIM)
        };

        // 闪光层：拍照后整屏马白一下，由 decay_flash 逐帧淡出。
        let flash_layer = ui! {
            View (position: Position::Absolute, left: 0, top: 0, width: WIDTH, height: HEIGHT,
                  bg_color: Color::rgba(255, 255, 255, 0))
        };
        let flash_bind = flash_reads.clone();
        cx.bind_property::<prop::BackgroundColor>(flash_layer, move || {
            Color::rgba(255, 255, 255, flash_bind.get()).into()
        });
    });

    root
}
