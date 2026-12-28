//! MPU-6050 飞行姿态页：上半屏是跟着板子转的线框飞机 + 红绿蓝三根机体轴，下半屏是四行读数。
//!
//! 俯仰 / 横滚由加速度反算（不漂），偏航只能靠 Z 轴陀螺积分（会缓慢漂移）。
//! 飞机与三根轴都是每帧重建的 `Path`：屏幕没有抗锯齿描边，
//! 每条棱 / 每根轴用一片细长四边形代替，轴尖再加一个小菱形当箭头。

use alloc::{format, rc::Rc, string::String, vec::Vec};

use ecsui::app::App;
use ecsui::core::reactive::Signal;
use ecsui::ecs::{DeltaTimeMs, Entity};
use ecsui::render::path::{Path, PathCmd};
use ecsui::types::{Color, Dimension, Fixed, Point};
use ecsui::ui::UiScope;
use ecsui::ui::element::{image, text, view};
use ecsui::ui::layout::{LayoutStyle, Position};
use ecsui::ui::property::prop;
use ecsui::ui::widgets::{Image, image::ImageSource};

use crate::mpu6050::Mpu6050;
use crate::surface::BoardSurface;

/// 逻辑画布宽度（像素）。
pub const WIDTH: u16 = 240;
/// 逻辑画布高度（像素）。
pub const HEIGHT: u16 = 280;

// ------------------------------------------------------------------ 配色

const BG: Color = Color::rgb(14, 17, 22);
/// 飞机线框的颜色，压暗让三根轴跳出来。
const PLANE_EDGE: Color = Color::rgb(96, 112, 136);
/// 标题的青色。
const ACCENT: Color = Color::rgb(96, 208, 224);
/// 三根坐标轴的颜色，顺序按 X / Y / Z。
const AXIS_COLORS: [Color; 3] = [
    Color::rgb(240, 88, 72),
    Color::rgb(112, 214, 128),
    Color::rgb(88, 152, 255),
];
/// 图例文字，顺序同上。
const AXIS_LABELS: [&str; 3] = ["X", "Y", "Z"];
const TEXT: Color = Color::rgb(232, 235, 242);

// ------------------------------------------------------------------ 飞机几何

/// 飞机视图边长，路径坐标就在这个正方形里。
const CUBE_VIEW: u16 = 176;
/// 视图相对画布的左上角。
const CUBE_LEFT: i32 = 32;
const CUBE_TOP: i32 = 14;
/// 模型半翼展（像素），透视只在 ±18% 内缩放，翼尖仍落在视图内。
const PLANE_HALF: f32 = 56.0;
/// 棱的粗细（像素）。
const EDGE_W: f32 = 2.0;
/// 坐标轴的粗细（像素），比棱粗一档才压得住线框。
const AXIS_W: f32 = 3.4;
/// 坐标轴长度（像素），从原点伸到机身内，不穿出机体。
const AXIS_LEN: f32 = 28.0;
/// 轴尖菱形的半径（像素）。
const AXIS_TIP: f32 = 4.0;
/// 视图中心，也是三根轴的原点。
const CUBE_CENTER: f32 = CUBE_VIEW as f32 / 2.0;
/// 固定相机俯视角：绕屏幕 X 轴转这个角，让左右机翼在屏幕上分开看得见；
/// 机头沿屏幕 x 轴，这个旋转不改变机头高度。
const CAMERA_TILT_DEG: f32 = 20.0;

/// 线框飞机顶点，机头沿 +X（对应红色 X 轴）、Y 朝一侧机翼、Z 向上，归一化到 ±1。
const PLANE_VERTS: [[f32; 3]; 17] = [
    [1.0, 0.0, 0.0],     // 0 机头
    [0.35, 0.0, 0.12],   // 1 机身前上
    [0.35, 0.0, -0.12],  // 2 机身前下
    [-0.85, 0.0, 0.10],  // 3 机身后上
    [-0.85, 0.0, -0.10], // 4 机身后下
    [-1.0, 0.0, 0.0],    // 5 尾尖
    [0.30, 0.10, 0.0],   // 6 左翼根前
    [0.30, -0.10, 0.0],  // 7 右翼根前
    [0.05, 1.0, 0.0],    // 8 左翼尖前
    [0.05, -1.0, 0.0],   // 9 右翼尖前
    [-0.08, 1.0, 0.0],   // 10 左翼尖后
    [-0.08, -1.0, 0.0],  // 11 右翼尖后
    [0.12, 0.10, 0.0],   // 12 左翼根后
    [0.12, -0.10, 0.0],  // 13 右翼根后
    [-0.85, 0.32, 0.0],  // 14 左平尾尖
    [-0.85, -0.32, 0.0], // 15 右平尾尖
    [-0.95, 0.0, 0.34],  // 16 垂尾尖
];

/// 20 条棱，索引对应 [`PLANE_VERTS`]：机身、左右机翼、左右平尾、垂尾。
const PLANE_EDGES: [(usize, usize); 20] = [
    (0, 1),
    (0, 2),
    (1, 3),
    (2, 4),
    (3, 5),
    (4, 5),
    (6, 8),
    (8, 10),
    (10, 12),
    (12, 6),
    (7, 9),
    (9, 11),
    (11, 13),
    (13, 7),
    (3, 14),
    (14, 5),
    (3, 15),
    (15, 5),
    (3, 16),
    (16, 5),
];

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

/// 牛顿迭代开方，core 里没有 `f32::sqrt`。
fn sqrt(value: f32) -> f32 {
    if value <= 0.0 {
        return 0.0;
    }
    let mut guess = value.max(1.0);
    for _ in 0..20 {
        guess = 0.5 * (guess + value / guess);
    }
    guess
}

/// `atan2(y, x)`，返回度。一阶 minimax 多项式在 `[-1, 1]` 上误差 < 1e-4 rad。
fn atan2_deg(y: f32, x: f32) -> f32 {
    if x == 0.0 && y == 0.0 {
        return 0.0;
    }
    let (ax, ay) = (x.abs(), y.abs());
    let tan = if ay <= ax { ay / ax } else { ax / ay };
    let tan2 = tan * tan;
    // 多项式给的是弧度，后面的象限修正都在角度制里做，先换算，否则整段差 57.3 倍。
    let mut angle = (tan
        * (0.9998660
            + tan2 * (-0.3302995 + tan2 * (0.1801410 + tan2 * (-0.0851330 + tan2 * 0.0208351)))))
        .to_degrees();
    if ay > ax {
        angle = 90.0 - angle;
    }
    if x < 0.0 {
        angle = 180.0 - angle;
    }
    if y < 0.0 {
        angle = -angle;
    }
    angle
}

/// 先按横滚、俯仰、偏航（机体 X / Y / Z）依次旋转姿态，再套固定相机视角投影到屏幕坐标系：
/// x 向右、y 向上、z 朝观察者。姿态必须绕机体轴施加，相机放到最后，
/// 否则视角会随姿态变化。机头沿机体 X 轴，相机把 X 投到屏幕 x（水平朝右），
/// `CAMERA_TILT_DEG` 再绕屏幕 X 轴转一点，让 Y 向的两翼在屏幕上上下分开。
fn rotate(vertex: [f32; 3], roll: f32, pitch: f32, yaw: f32) -> [f32; 3] {
    let (sin_roll, cos_roll) = sin_cos_deg(roll);
    let (sin_pitch, cos_pitch) = sin_cos_deg(pitch);
    let (sin_yaw, cos_yaw) = sin_cos_deg(yaw);
    let (tilt_sin, tilt_cos) = sin_cos_deg(CAMERA_TILT_DEG);

    let (y2, z2) = (
        vertex[1] * cos_roll - vertex[2] * sin_roll,
        vertex[1] * sin_roll + vertex[2] * cos_roll,
    );
    let (x3, z3) = (
        vertex[0] * cos_pitch + z2 * sin_pitch,
        z2 * cos_pitch - vertex[0] * sin_pitch,
    );
    let (xp, yp) = (
        x3 * cos_yaw - y2 * sin_yaw,
        x3 * sin_yaw + y2 * cos_yaw,
    );

    [xp, z3 * tilt_cos + yp * tilt_sin, z3 * tilt_sin - yp * tilt_cos]
}

/// 弱透视投影：`length` 是该方向在 z≈0 时的像素长度，远小近大。屏幕 y 向下。
fn project(rotated: [f32; 3], length: f32) -> Point {
    let scale = length / (1.0 - rotated[2] * 0.18);
    Point {
        x: Fixed::from(CUBE_CENTER + rotated[0] * scale),
        y: Fixed::from(CUBE_CENTER - rotated[1] * scale),
    }
}

/// 追加一个闭合多边形（填充规则下多块分开填，重叠也不影响）。
fn polygon_into(cmds: &mut Vec<PathCmd>, corners: &[(f32, f32)]) {
    for (index, (x, y)) in corners.iter().enumerate() {
        let point = Point {
            x: Fixed::from(*x),
            y: Fixed::from(*y),
        };
        cmds.push(if index == 0 {
            PathCmd::MoveTo(point)
        } else {
            PathCmd::LineTo(point)
        });
    }
    cmds.push(PathCmd::Close);
}

/// 把一条线段变成一片细长四边形追加进 `cmds`（没有描边，只能靠填充凑出线）。
fn segment_into(cmds: &mut Vec<PathCmd>, a: Point, b: Point, width: f32) {
    let (ax, ay) = (a.x.to_f32(), a.y.to_f32());
    let (bx, by) = (b.x.to_f32(), b.y.to_f32());
    let (dx, dy) = (bx - ax, by - ay);
    let length = sqrt(dx * dx + dy * dy);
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

/// 读数里的三个角度（度）。
fn angles(read: Readout) -> (f32, f32, f32) {
    (
        read.roll_d10 as f32 / 10.0,
        read.pitch_d10 as f32 / 10.0,
        read.yaw_d10 as f32 / 10.0,
    )
}

/// 一帧的飞机线框。
fn plane_path(read: Readout) -> Path {
    let (roll, pitch, yaw) = angles(read);
    let corners = PLANE_VERTS.map(|vertex| project(rotate(vertex, roll, pitch, yaw), PLANE_HALF));
    let mut cmds = Vec::with_capacity(PLANE_EDGES.len() * 5);
    for (start, end) in PLANE_EDGES {
        segment_into(&mut cmds, corners[start], corners[end], EDGE_W);
    }
    Path::from_owned(cmds)
}

/// 一根从原点指向 `axis` 正方向的坐标轴，末端带一个小菱形箭头。
fn axis_path(read: Readout, axis: usize) -> Path {
    let (roll, pitch, yaw) = angles(read);
    let mut unit = [0.0_f32; 3];
    unit[axis] = 1.0;
    let origin = Point {
        x: Fixed::from(CUBE_CENTER),
        y: Fixed::from(CUBE_CENTER),
    };
    let tip = project(rotate(unit, roll, pitch, yaw), AXIS_LEN);
    let mut cmds = Vec::with_capacity(10);
    segment_into(&mut cmds, origin, tip, AXIS_W);
    let (tx, ty) = (tip.x.to_f32(), tip.y.to_f32());
    polygon_into(
        &mut cmds,
        &[
            (tx, ty - AXIS_TIP),
            (tx + AXIS_TIP, ty),
            (tx, ty + AXIS_TIP),
            (tx - AXIS_TIP, ty),
        ],
    );
    Path::from_owned(cmds)
}

// ------------------------------------------------------------------ 姿态信号

/// 一帧的读数，由采样系统写进信号，界面按它重算立方体与文字。
///
/// 整数定点而不是浮点：`Signal` 的变更检测靠 `PartialEq`，整数比较干脆。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Readout {
    pub accel_mg: [i32; 3],
    pub gyro_dps10: [i32; 3],
    /// 横滚（绕 X 轴），单位 0.1°。
    pub roll_d10: i32,
    /// 俯仰（绕 Y 轴），单位 0.1°。
    pub pitch_d10: i32,
    /// 偏航（绕 Z 轴），单位 0.1°。
    pub yaw_d10: i32,
    /// 片上温度，单位 0.1 °C。
    pub temp_cd10: i32,
}

/// 传感器本体，插进 World 当资源，由采样系统独占借用。
pub struct Sensor {
    pub mpu: Mpu6050<'static>,
}

/// 界面绑定的姿态信号。
pub struct Attitude(pub Rc<Signal<Readout>>);

/// 偏航角的积分状态：陀螺是角速度，跨帧累加，所以得单独存。
struct GyroYaw(f32);

#[ecsui::system]
fn sample_sensor(
    sensor: res!(mut Sensor),
    yaw: res!(mut GyroYaw),
    read: res!(Attitude),
    dt: res!(optional DeltaTimeMs),
) {
    let Some(sample) = sensor.mpu.read() else {
        return;
    };
    let dt_ms = dt.as_ref().map_or(8, |dt| dt.0) as f32;
    let accel = sample.accel_mg.map(|mg| mg as f32 / 1000.0);

    // 静止时加速度只测到重力，反算的倾角不会漂；偏航没有参考量，只能积分。
    let roll = atan2_deg(accel[1], accel[2]);
    let pitch = atan2_deg(-accel[0], sqrt(accel[1] * accel[1] + accel[2] * accel[2]));
    yaw.0 += sample.gyro_dps10[2] as f32 / 10.0 * dt_ms / 1000.0;
    if yaw.0 > 180.0 {
        yaw.0 -= 360.0;
    } else if yaw.0 < -180.0 {
        yaw.0 += 360.0;
    }

    read.0.set(Readout {
        accel_mg: sample.accel_mg,
        gyro_dps10: sample.gyro_dps10,
        roll_d10: (roll * 10.0) as i32,
        pitch_d10: (pitch * 10.0) as i32,
        yaw_d10: (yaw.0 * 10.0) as i32,
        temp_cd10: sample.temp_cd10,
    });
}

// ------------------------------------------------------------------ 文字格式

/// 带符号的一位小数，如 `+1.02` / `-0.31`（`value` 的 1/100 为整数部分）。
fn fixed2(value: i32) -> String {
    let sign = if value < 0 { '-' } else { '+' };
    let magnitude = value.abs();
    format!("{sign}{}.{:02}", magnitude / 100, magnitude % 100)
}

/// 带符号的一位小数，如 `+12.3`（`value` 的 1/10 为整数部分）。
fn fixed1(value: i32) -> String {
    let sign = if value < 0 { '-' } else { '+' };
    let magnitude = value.abs();
    format!("{sign}{}.{}", magnitude / 10, magnitude % 10)
}

fn accel_line(read: Readout) -> String {
    format!(
        "AX {} AY {} AZ {}",
        fixed2(read.accel_mg[0] / 10),
        fixed2(read.accel_mg[1] / 10),
        fixed2(read.accel_mg[2] / 10)
    )
}

fn gyro_line(read: Readout) -> String {
    format!(
        "GX {} GY {} GZ {}",
        fixed1(read.gyro_dps10[0]),
        fixed1(read.gyro_dps10[1]),
        fixed1(read.gyro_dps10[2])
    )
}

fn angle_line(read: Readout) -> String {
    format!(
        "R {} P {} Y {}",
        fixed1(read.roll_d10),
        fixed1(read.pitch_d10),
        fixed1(read.yaw_d10)
    )
}

fn temp_line(read: Readout) -> String {
    format!(
        "TEMP {} C",
        format!("{}.{}", read.temp_cd10 / 10, (read.temp_cd10 % 10).abs())
    )
}

// ------------------------------------------------------------------ 界面

/// 一行绑定了姿态信号的文字。
fn readout_line(
    cx: &mut UiScope<'_>,
    top: i32,
    read: &Rc<Signal<Readout>>,
    format: fn(Readout) -> String,
) -> Entity {
    let node = cx.mount(
        text("")
            .position(Position::Absolute)
            .left(14)
            .top(top)
            .font_size(8)
            .text_color(TEXT),
    );
    let signal = read.clone();
    cx.bind_property::<prop::TextContent>(node, move || format(signal.get()));
    node
}

/// 组装姿态页，返回根实体。
pub fn build(app: &mut App<BoardSurface>) -> Entity {
    let read = Rc::new(Signal::new(Readout::default()));
    app.world.insert_resource(Attitude(read.clone()));
    app.world.insert_resource(GyroYaw(0.0));
    app.add_system(sample_sensor::system());

    let root = app
        .spawn_root()
        .bg_color(BG)
        .layout(LayoutStyle {
            width: Dimension::px(i32::from(WIDTH)),
            height: Dimension::px(i32::from(HEIGHT)),
            ..Default::default()
        })
        .id();

    app.compose(root, move |cx| {
        cx.mount(
            text("MPU-6050 FLIGHT")
                .position(Position::Absolute)
                .left(14)
                .top(6)
                .font_size(8)
                .text_color(ACCENT),
        );
        // 右上角图例：颜色与三根轴一一对应。
        for (axis, color) in AXIS_COLORS.into_iter().enumerate() {
            cx.mount(
                text(AXIS_LABELS[axis])
                    .position(Position::Absolute)
                    .left(178 + 20 * axis as i32)
                    .top(6)
                    .font_size(8)
                    .text_color(color),
            );
        }

        // 飞机：一条矢量路径，绑定到姿态信号，角度一变就重算整条路径。
        let plane = cx.mount(
            image(ImageSource::default())
                .position(Position::Absolute)
                .left(CUBE_LEFT)
                .top(CUBE_TOP)
                .width(CUBE_VIEW)
                .height(CUBE_VIEW),
        );
        cx.attach(
            plane,
            Image::new(ImageSource::default())
                .with_viewbox(CUBE_VIEW)
                .with_color(PLANE_EDGE),
        );
        let plane_read = read.clone();
        cx.bind_property::<prop::ImageSource>(plane, move || {
            ImageSource::Vector(plane_path(plane_read.get()))
        });

        // 三根机体轴叠在飞机上，各一个图层因为一个 Image 只有一个颜色。
        for (axis, color) in AXIS_COLORS.into_iter().enumerate() {
            let node = cx.mount(
                image(ImageSource::default())
                    .position(Position::Absolute)
                    .left(CUBE_LEFT)
                    .top(CUBE_TOP)
                    .width(CUBE_VIEW)
                    .height(CUBE_VIEW),
            );
            cx.attach(
                node,
                Image::new(ImageSource::default())
                    .with_viewbox(CUBE_VIEW)
                    .with_color(color),
            );
            let axis_read = read.clone();
            cx.bind_property::<prop::ImageSource>(node, move || {
                ImageSource::Vector(axis_path(axis_read.get(), axis))
            });
        }

        // 下半屏：四条读数。
        cx.mount(
            view()
                .position(Position::Absolute)
                .left(8)
                .top(194)
                .width(224)
                .height(82)
                .bg_color(Color::rgb(24, 28, 35))
                .border_color(Color::rgb(40, 46, 55))
                .border_width(1)
                .border_radius(6),
        );
        readout_line(cx, 200, &read, accel_line);
        readout_line(cx, 218, &read, gyro_line);
        readout_line(cx, 236, &read, angle_line);
        readout_line(cx, 254, &read, temp_line);
    });

    root
}
