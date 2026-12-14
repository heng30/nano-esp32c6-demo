//! MPU-6050 姿态页：上半屏是跟着板子转的线框立方体 + 红绿蓝三根坐标轴，下半屏是四行读数。
//!
//! 俯仰 / 横滚由加速度反算（不漂），偏航只能靠 Z 轴陀螺积分（会缓慢漂移）。
//! 立方体与三根轴都是每帧重建的 `Path`：屏幕没有抗锯齿描边，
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
/// 立方体线框的颜色，压暗让三根轴跳出来。
const CUBE_EDGE: Color = Color::rgb(74, 86, 104);
/// 标题与图例的青色。
const CUBE: Color = Color::rgb(96, 208, 224);
/// 三根坐标轴的颜色，顺序按 X / Y / Z。
const AXIS_COLORS: [Color; 3] = [
    Color::rgb(240, 88, 72),
    Color::rgb(112, 214, 128),
    Color::rgb(88, 152, 255),
];
/// 图例文字，顺序同上。
const AXIS_LABELS: [&str; 3] = ["X", "Y", "Z"];
const TEXT: Color = Color::rgb(232, 235, 242);

// ------------------------------------------------------------------ 立方体几何

/// 立方体视图边长，路径坐标就在这个正方形里。
const CUBE_VIEW: u16 = 176;
/// 视图相对画布的左上角。
const CUBE_LEFT: i32 = 32;
const CUBE_TOP: i32 = 14;
/// 半棱长（像素），透视只在 ±18% 内缩放，四角仍落在视图内。
const CUBE_HALF: f32 = 44.0;
/// 棱的粗细（像素）。
const EDGE_W: f32 = 2.0;
/// 坐标轴的粗细（像素），比棱粗一档才压得住线框。
const AXIS_W: f32 = 3.4;
/// 坐标轴长度（像素），穿出立方体才看得清。
const AXIS_LEN: f32 = 74.0;
/// 轴尖菱形的半径（像素）。
const AXIS_TIP: f32 = 5.0;
/// 视图中心，也是三根轴的原点。
const CUBE_CENTER: f32 = CUBE_VIEW as f32 / 2.0;
/// 固定基视角：绕屏幕 Y 轴先转这个角，让机体 X / Z 轴在屏幕上都有长度。
const BASE_YAW_DEG: f32 = -30.0;
/// 固定基视角：再绕屏幕 X 轴转这个角，正视会让 Z 轴缩成一个点。
const BASE_PITCH_DEG: f32 = -25.0;

/// 8 个顶点，坐标是 ±1 的组合。
const CUBE_VERTS: [[f32; 3]; 8] = [
    [-1.0, -1.0, -1.0],
    [1.0, -1.0, -1.0],
    [-1.0, 1.0, -1.0],
    [1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [1.0, -1.0, 1.0],
    [-1.0, 1.0, 1.0],
    [1.0, 1.0, 1.0],
];

/// 12 条棱，索引对应 [`CUBE_VERTS`]。
const CUBE_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (1, 3),
    (3, 2),
    (2, 0),
    (4, 5),
    (5, 7),
    (7, 6),
    (6, 4),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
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

/// 先套一层固定基视角，再按横滚、俯仰、偏航（机体 X / Y / Z）依次旋转到屏幕坐标系：
/// x 向右、y 向上、z 朝观察者。顺序必须与 `sample_sensor` 反算角度用的 ZYX 一致，
/// 反了就只在单轴倾斜时看起来对、双轴一起歪时绕错轴。
fn rotate(vertex: [f32; 3], roll: f32, pitch: f32, yaw: f32) -> [f32; 3] {
    let (base_sin, base_cos) = sin_cos_deg(BASE_YAW_DEG);
    let (tilt_sin, tilt_cos) = sin_cos_deg(BASE_PITCH_DEG);
    let (sin_roll, cos_roll) = sin_cos_deg(roll);
    let (sin_pitch, cos_pitch) = sin_cos_deg(pitch);
    let (sin_yaw, cos_yaw) = sin_cos_deg(yaw);

    let (x0, z0) = (
        vertex[0] * base_cos + vertex[2] * base_sin,
        vertex[2] * base_cos - vertex[0] * base_sin,
    );
    let (y1, z1) = (
        vertex[1] * tilt_cos - z0 * tilt_sin,
        vertex[1] * tilt_sin + z0 * tilt_cos,
    );
    let (y2, z2) = (y1 * cos_roll - z1 * sin_roll, y1 * sin_roll + z1 * cos_roll);
    let (x3, z3) = (
        x0 * cos_pitch + z2 * sin_pitch,
        z2 * cos_pitch - x0 * sin_pitch,
    );
    [x3 * cos_yaw - y2 * sin_yaw, x3 * sin_yaw + y2 * cos_yaw, z3]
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

/// 一帧的立方体线框。
fn cube_path(read: Readout) -> Path {
    let (roll, pitch, yaw) = angles(read);
    let corners = CUBE_VERTS.map(|vertex| project(rotate(vertex, roll, pitch, yaw), CUBE_HALF));
    let mut cmds = Vec::with_capacity(CUBE_EDGES.len() * 5);
    for (start, end) in CUBE_EDGES {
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
            text("MPU-6050")
                .position(Position::Absolute)
                .left(14)
                .top(6)
                .font_size(8)
                .text_color(CUBE),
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

        // 立方体：一条矢量路径，绑定到姿态信号，角度一变就重算整条路径。
        let cube = cx.mount(
            image(ImageSource::default())
                .position(Position::Absolute)
                .left(CUBE_LEFT)
                .top(CUBE_TOP)
                .width(CUBE_VIEW)
                .height(CUBE_VIEW),
        );
        cx.attach(
            cube,
            Image::new(ImageSource::default())
                .with_viewbox(CUBE_VIEW)
                .with_color(CUBE_EDGE),
        );
        let cube_read = read.clone();
        cx.bind_property::<prop::ImageSource>(cube, move || {
            ImageSource::Vector(cube_path(cube_read.get()))
        });

        // 三根坐标轴叠在立方体上，各一个图层因为一个 Image 只有一个颜色。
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
