//! MPU-6050 飞行姿态页：上半屏是星空与地球夜景背景下跟着板子转的彩色喷气客机 +
//! 红绿蓝三根机体轴，下半屏是四行读数。
//!
//! 俯仰 / 横滚由加速度反算（不漂），偏航只能靠 Z 轴陀螺积分（会缓慢漂移）。
//! 屏幕没有抗锯齿描边，飞机用一组按画家顺序叠放的彩色 `Path` 多边形绘制，
//! 每根轴用一片细长四边形代替，轴尖再加一个小菱形当箭头。

use alloc::{format, rc::Rc, string::String, vec::Vec};
use core::cell::Cell;

use ecsui::app::App;
use ecsui::core::reactive::Signal;
use ecsui::ecs::{DeltaTimeMs, Entity};
use ecsui::input::event::gesture::GestureSelectors;
use ecsui::render::path::{Path, PathCmd};
use ecsui::types::{Color, Dimension, Fixed, Point};
use ecsui::ui::UiScope;
use ecsui::ui::Widget;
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

/// 太空底色。
const SPACE: Color = Color::rgb(3, 5, 12);
/// 暗星颜色。
const STAR_DIM: Color = Color::rgb(170, 186, 214);
/// 亮星颜色。
const STAR_BRIGHT: Color = Color::rgb(238, 246, 255);
/// 地球大气外晕。
const EARTH_HAZE: Color = Color::rgb(22, 16, 14);
/// 地球大气亮晕。
const EARTH_GLOW: Color = Color::rgb(70, 42, 22);
/// 地球表面底色。
const EARTH_BODY: Color = Color::rgb(36, 25, 17);
/// 地球地平线亮边。
const EARTH_RIM: Color = Color::rgb(196, 138, 68);
/// 城市灯光（暖色）。
const CITY_WARM: Color = Color::rgb(255, 196, 96);
/// 城市灯光（亮白）。
const CITY_BRIGHT: Color = Color::rgb(255, 242, 200);
/// 标题的亮白色。
const TITLE: Color = Color::rgb(238, 246, 255);
/// 三根坐标轴的颜色，顺序按 X / Y / Z。
const AXIS_COLORS: [Color; 3] = [
    Color::rgb(255, 110, 96),
    Color::rgb(134, 235, 150),
    Color::rgb(116, 176, 255),
];
/// 图例文字，顺序同上。
const AXIS_LABELS: [&str; 3] = ["X", "Y", "Z"];
/// 读数面板文字。
const TEXT: Color = Color::rgb(228, 238, 248);
/// 读数面板底色。
const PANEL: Color = Color::rgb(12, 24, 40);
/// 读数面板边线。
const PANEL_EDGE: Color = Color::rgb(58, 92, 122);

// ------------------------------------------------------------------ 飞机配色

/// 白机身。
const BODY_WHITE: Color = Color::rgb(246, 249, 253);
/// 机身腹部阴影。
const BELLY_SHADE: Color = Color::rgb(198, 211, 228);
/// 近侧机翼（受光面）。
const COLOR_WING_NEAR: Color = Color::rgb(231, 240, 249);
/// 远侧机翼与平尾（背光阴影）。
const COLOR_WING_FAR: Color = Color::rgb(174, 190, 210);
/// 近侧发动机舱。
const ENGINE_NEAR: Color = Color::rgb(238, 244, 251);
/// 远侧发动机舱。
const ENGINE_FAR: Color = Color::rgb(180, 194, 212);
/// 深蓝腰线。
const STRIPE_BLUE: Color = Color::rgb(24, 76, 168);
/// 客舱舷窗与驾驶舱玻璃。
const WINDOW_DARK: Color = Color::rgb(22, 36, 56);
/// 发动机进气道。
const INTAKE_DARK: Color = Color::rgb(16, 23, 34);
/// 发动机挂架。
const PYLON: Color = Color::rgb(146, 160, 178);

// ------------------------------------------------------------------ 飞机几何

/// 飞机视图边长，路径坐标就在这个正方形里。
const CUBE_VIEW: u16 = 200;
/// 视图相对画布的左上角。
const CUBE_LEFT: i32 = 20;
const CUBE_TOP: i32 = 0;
/// 模型翼展对应的像素长度，透视只在 ±18% 内缩放。
const PLANE_HALF: f32 = 68.0;
/// 右上角机体轴指示器的视图边长。
const AXIS_VIEW: u16 = 52;
/// 机体轴指示器在画布上的左上角。
const AXIS_LEFT: i32 = 180;
const AXIS_TOP: i32 = 16;
/// 坐标轴的粗细（像素）。
const AXIS_W: f32 = 2.6;
/// 坐标轴长度（像素），缩在角标底板内。
const AXIS_LEN: f32 = 18.0;
/// 轴尖菱形的半径（像素）。
const AXIS_TIP: f32 = 3.4;
/// 机体轴指示器的中心，也是三根轴的原点。
const AXIS_CENTER: f32 = AXIS_VIEW as f32 / 2.0;
/// 飞机视图中心。
const CUBE_CENTER: f32 = CUBE_VIEW as f32 / 2.0;
/// 默认相机俯视角（单位 0.1°）：绕屏幕 X 轴转这个角，让左右机翼在屏幕上分开看得见。
const CAMERA_TILT_D10: i32 = 200;
/// 默认相机偏航角（单位 0.1°）：绕屏幕 Y 轴转这个角，露出前 3/4 视角。
const CAMERA_YAW_D10: i32 = -250;
/// 相机俯视角范围（单位 0.1°）：-30° 到 75°。
const CAMERA_TILT_MIN_D10: i32 = -300;
const CAMERA_TILT_MAX_D10: i32 = 750;
/// 相机偏航角范围（单位 0.1°）：-100° 到 60°。
const CAMERA_YAW_MIN_D10: i32 = -1000;
const CAMERA_YAW_MAX_D10: i32 = 600;
/// 横向滑动 1 px 改变的相机偏航角（0.1°）。
const CAMERA_YAW_D10_PER_PX: f32 = 3.5;
/// 纵向滑动 1 px 改变的相机俯仰角（0.1°）。
const CAMERA_TILT_D10_PER_PX: f32 = 3.0;

/// 机身侧面轮廓（x, y, z）：机头 +X、Z 向上，y=-0.085 是靠近相机的一侧。
const FUSELAGE: [[f32; 3]; 13] = [
    [1.06, -0.085, 0.02],
    [0.98, -0.085, 0.075],
    [0.80, -0.085, 0.115],
    [0.35, -0.085, 0.125],
    [-0.30, -0.085, 0.12],
    [-0.82, -0.085, 0.095],
    [-1.06, -0.085, 0.055],
    [-1.08, -0.085, 0.015],
    [-0.85, -0.085, -0.025],
    [-0.30, -0.085, -0.095],
    [0.35, -0.085, -0.10],
    [0.80, -0.085, -0.075],
    [0.98, -0.085, -0.035],
];

/// 机身腹部阴影带。
const BELLY: [[f32; 3]; 8] = [
    [0.80, -0.09, -0.075],
    [0.35, -0.09, -0.10],
    [-0.30, -0.09, -0.095],
    [-0.85, -0.09, -0.025],
    [-0.85, -0.09, 0.012],
    [-0.30, -0.09, -0.052],
    [0.35, -0.09, -0.06],
    [0.82, -0.09, -0.035],
];

/// 机身主蓝色腰线。
const BLUE_STRIPE: [[f32; 3]; 12] = [
    [1.00, -0.094, 0.045],
    [0.70, -0.094, 0.045],
    [0.20, -0.094, 0.04],
    [-0.35, -0.094, 0.035],
    [-0.85, -0.094, 0.03],
    [-1.06, -0.094, 0.015],
    [-1.06, -0.094, -0.015],
    [-0.85, -0.094, 0.0],
    [-0.35, -0.094, 0.005],
    [0.20, -0.094, 0.01],
    [0.70, -0.094, 0.013],
    [1.00, -0.094, 0.013],
];

/// 机腹上方的细蓝色辅助腰线。
const BLUE_STRIPE_LOW: [[f32; 3]; 8] = [
    [0.86, -0.094, -0.032],
    [0.40, -0.094, -0.045],
    [-0.25, -0.094, -0.048],
    [-0.82, -0.094, -0.028],
    [-0.82, -0.094, -0.04],
    [-0.25, -0.094, -0.062],
    [0.40, -0.094, -0.059],
    [0.86, -0.094, -0.046],
];

/// 垂直尾翼。
const FIN: [[f32; 3]; 5] = [
    [-0.46, 0.0, 0.10],
    [-0.82, 0.0, 0.56],
    [-1.02, 0.0, 0.60],
    [-1.07, 0.0, 0.06],
    [-0.72, 0.0, 0.07],
];

/// 远侧机翼（+Y，背光）。
const WING_FAR: [[f32; 3]; 4] = [
    [0.35, 0.08, 0.0],
    [-0.40, 1.0, 0.06],
    [-0.78, 1.0, 0.06],
    [-0.18, 0.08, 0.0],
];
/// 近侧机翼（-Y，受光）。
const WING_NEAR: [[f32; 3]; 4] = [
    [0.35, -0.08, 0.0],
    [-0.18, -0.08, 0.0],
    [-0.78, -1.0, 0.06],
    [-0.40, -1.0, 0.06],
];
/// 远侧平尾。
const STAB_FAR: [[f32; 3]; 4] = [
    [-0.82, 0.06, 0.10],
    [-0.98, 0.46, 0.14],
    [-1.18, 0.46, 0.14],
    [-1.06, 0.06, 0.10],
];
/// 近侧平尾。
const STAB_NEAR: [[f32; 3]; 4] = [
    [-0.82, -0.06, 0.10],
    [-1.06, -0.06, 0.10],
    [-1.18, -0.46, 0.14],
    [-0.98, -0.46, 0.14],
];

/// 发动机舱中心（x, y, z），近侧两发与远侧两发。
const ENGINES_NEAR: [[f32; 3]; 2] = [[0.12, -0.36, -0.13], [-0.06, -0.66, -0.12]];
const ENGINES_FAR: [[f32; 3]; 2] = [[0.12, 0.36, -0.13], [-0.06, 0.66, -0.12]];
/// 发动机舱相对中心的轮廓（x, z）。
const ENGINE_OUTLINE: [(f32, f32); 8] = [
    (0.16, 0.055),
    (0.22, 0.035),
    (0.22, -0.035),
    (0.16, -0.06),
    (-0.14, -0.065),
    (-0.20, -0.035),
    (-0.20, 0.03),
    (-0.14, 0.06),
];
/// 进气道正面椭圆的八边形半径（y, z）。
const INTAKE_RY: f32 = 0.055;
const INTAKE_RZ: f32 = 0.045;
/// 进气道中心相对发动机舱中心的 x 偏移。
const INTAKE_X: f32 = 0.19;
/// 挂架连线的粗细（像素）。
const PYLON_W: f32 = 2.6;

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

/// 一帧的投影器：把姿态角与相机角的三角函数算一次，供该图层所有顶点复用。
struct Projector {
    sin_roll: f32,
    cos_roll: f32,
    sin_pitch: f32,
    cos_pitch: f32,
    sin_yaw: f32,
    cos_yaw: f32,
    tilt_sin: f32,
    tilt_cos: f32,
    cam_yaw_sin: f32,
    cam_yaw_cos: f32,
    length: f32,
}

impl Projector {
    /// 由一帧读数建投影器，`length` 是模型单位 1 对应的像素数。
    fn new(read: Readout, length: f32) -> Self {
        let (sin_roll, cos_roll) = sin_cos_deg(read.roll_d10 as f32 / 10.0);
        let (sin_pitch, cos_pitch) = sin_cos_deg(read.pitch_d10 as f32 / 10.0);
        let (sin_yaw, cos_yaw) = sin_cos_deg(read.yaw_d10 as f32 / 10.0);
        let (tilt_sin, tilt_cos) = sin_cos_deg(read.cam_tilt_d10 as f32 / 10.0);
        let (cam_yaw_sin, cam_yaw_cos) = sin_cos_deg(read.cam_yaw_d10 as f32 / 10.0);
        Self {
            sin_roll,
            cos_roll,
            sin_pitch,
            cos_pitch,
            sin_yaw,
            cos_yaw,
            tilt_sin,
            tilt_cos,
            cam_yaw_sin,
            cam_yaw_cos,
            length,
        }
    }

    /// 先按横滚、俯仰、偏航（机体 X / Y / Z）依次旋转姿态，再套当前相机视角：
    /// 俯视 `cam_tilt_d10` 分开左右翼，再绕屏幕 Y 轴偏 `cam_yaw_d10` 露出前 3/4；
    /// 这两个角由屏幕滑动手势实时调整。
    fn rotate(&self, vertex: [f32; 3]) -> [f32; 3] {
        let (y2, z2) = (
            vertex[1] * self.cos_roll - vertex[2] * self.sin_roll,
            vertex[1] * self.sin_roll + vertex[2] * self.cos_roll,
        );
        let (x3, z3) = (
            vertex[0] * self.cos_pitch + z2 * self.sin_pitch,
            z2 * self.cos_pitch - vertex[0] * self.sin_pitch,
        );
        let (xp, yp) = (
            x3 * self.cos_yaw - y2 * self.sin_yaw,
            x3 * self.sin_yaw + y2 * self.cos_yaw,
        );
        let x0 = xp;
        let y0 = z3 * self.tilt_cos + yp * self.tilt_sin;
        let z0 = z3 * self.tilt_sin - yp * self.tilt_cos;
        [
            x0 * self.cam_yaw_cos + z0 * self.cam_yaw_sin,
            y0,
            z0 * self.cam_yaw_cos - x0 * self.cam_yaw_sin,
        ]
    }

    /// 弱透视投影，屏幕 y 向下；`center` 是投影到所在视图里的中心坐标。
    fn project_about(&self, vertex: [f32; 3], center: f32) -> Point {
        let rotated = self.rotate(vertex);
        let scale = self.length / (1.0 - rotated[2] * 0.18);
        Point {
            x: Fixed::from(center + rotated[0] * scale),
            y: Fixed::from(center - rotated[1] * scale),
        }
    }

    /// 投影到飞机视图里。
    fn project(&self, vertex: [f32; 3]) -> Point {
        self.project_about(vertex, CUBE_CENTER)
    }
}

/// 追加一个闭合多边形。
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

/// 把一条屏幕线段变成一片细长四边形追加进 `cmds`（没有描边，只能靠填充凑出线）。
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

/// 往 `cmds` 里追加一个三维多边形。
fn push_polygon(cmds: &mut Vec<PathCmd>, projector: &Projector, corners: &[[f32; 3]]) {
    for (index, vertex) in corners.iter().enumerate() {
        let point = projector.project(*vertex);
        cmds.push(if index == 0 {
            PathCmd::MoveTo(point)
        } else {
            PathCmd::LineTo(point)
        });
    }
    cmds.push(PathCmd::Close);
}

/// 单个三维多边形图层的路径。
fn one_polygon_path(read: Readout, corners: &[[f32; 3]]) -> Path {
    let projector = Projector::new(read, PLANE_HALF);
    let mut cmds = Vec::with_capacity(corners.len() + 1);
    push_polygon(&mut cmds, &projector, corners);
    Path::from_owned(cmds)
}

/// 追加一个二维矩形（背景城市灯光点用）。
fn push_rect(cmds: &mut Vec<PathCmd>, x: f32, y: f32, width: f32, height: f32) {
    polygon_into(
        cmds,
        &[(x, y), (x + width, y), (x + width, y + height), (x, y + height)],
    );
}

/// 追加一个菱形（星星用）。
fn push_diamond(cmds: &mut Vec<PathCmd>, x: f32, y: f32, radius: f32) {
    polygon_into(
        cmds,
        &[
            (x, y - radius),
            (x + radius, y),
            (x, y + radius),
            (x - radius, y),
        ],
    );
}

/// 追加一个四角星（亮星用）。
fn push_sparkle(cmds: &mut Vec<PathCmd>, x: f32, y: f32, radius: f32) {
    let inner = radius * 0.28;
    polygon_into(
        cmds,
        &[
            (x, y - radius),
            (x + inner, y - inner),
            (x + radius, y),
            (x + inner, y + inner),
            (x, y + radius),
            (x - inner, y + inner),
            (x - radius, y),
            (x - inner, y - inner),
        ],
    );
}

/// 地球地平线在横坐标 `x` 处的屏幕 y（中间略高、两边略低）。
fn horizon_y(x: f32) -> f32 {
    let t = (x - 120.0) / 120.0;
    156.0 + 16.0 * t * t
}

/// 地球 + 大气辉光中的一条弧形带：上边界偏移 `top_offset`，下边界偏移 `bottom_offset`。
fn earth_band_path(top_offset: f32, bottom_offset: f32) -> Path {
    let mut cmds = Vec::with_capacity(70);
    let steps = 30;
    for i in 0..=steps {
        let x = i as f32 * (240.0 / steps as f32);
        let point = Point {
            x: Fixed::from(x),
            y: Fixed::from(horizon_y(x) + top_offset),
        };
        cmds.push(if i == 0 {
            PathCmd::MoveTo(point)
        } else {
            PathCmd::LineTo(point)
        });
    }
    for i in (0..=steps).rev() {
        let x = i as f32 * (240.0 / steps as f32);
        cmds.push(PathCmd::LineTo(Point {
            x: Fixed::from(x),
            y: Fixed::from(horizon_y(x) + bottom_offset),
        }));
    }
    cmds.push(PathCmd::Close);
    Path::from_owned(cmds)
}

/// 地球表面主体：地平线以下直到背景图底边。
fn earth_body_path() -> Path {
    let mut cmds = Vec::with_capacity(70);
    let steps = 30;
    for i in 0..=steps {
        let x = i as f32 * (240.0 / steps as f32);
        let point = Point {
            x: Fixed::from(x),
            y: Fixed::from(horizon_y(x)),
        };
        cmds.push(if i == 0 {
            PathCmd::MoveTo(point)
        } else {
            PathCmd::LineTo(point)
        });
    }
    cmds.push(PathCmd::LineTo(Point {
        x: Fixed::from(240.0),
        y: Fixed::from(240.0),
    }));
    cmds.push(PathCmd::LineTo(Point {
        x: Fixed::from(0.0),
        y: Fixed::from(240.0),
    }));
    cmds.push(PathCmd::Close);
    Path::from_owned(cmds)
}

/// 线性同余噪声，背景星点与城市灯光用确定性布局，固件不用随机数。
struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 >> 8
    }
}

/// 星空图层路径：`count` 颗随机位置的菱形星。
fn star_layer_path(seed: u32, count: usize, min_radius: f32, max_radius: f32) -> Path {
    let mut cmds = Vec::with_capacity(count * 5);
    let mut rng = Lcg(seed);
    for _ in 0..count {
        let x = (rng.next() % 236) as f32 + 2.0;
        let y = (rng.next() % 196) as f32 + 2.0;
        let span = (max_radius - min_radius).max(0.0);
        let radius = min_radius + (rng.next() % 1000) as f32 / 1000.0 * span;
        push_diamond(&mut cmds, x, y, radius);
    }
    Path::from_owned(cmds)
}

/// 地球表面的城市灯光点（暖色/亮白两档分层）。
fn city_lights_path(seed: u32, columns: usize, width: f32, height: f32) -> Path {
    let mut cmds = Vec::with_capacity(columns * 5);
    let mut rng = Lcg(seed);
    for column in 0..columns {
        if rng.next() % 5 == 0 {
            continue;
        }
        let x = (column as f32 + 0.5) * (240.0 / columns as f32);
        let drop = (rng.next() % 26) as f32;
        let y = horizon_y(x) + 3.0 + drop;
        push_rect(&mut cmds, x, y, width, height);
    }
    Path::from_owned(cmds)
}

// ------------------------------------------------------------------ 背景滚动

/// 背景滚动周期（Q8 像素），等于画布宽度 240 px。
const SCROLL_PERIOD_Q8: i32 = 240 * 256;
/// 暗星向左（机尾方向）的滚动速度，单位 Q8 像素/毫秒，约 19.5 px/s。
const STAR_SPEED_Q8_MS: i32 = 5;
/// 亮星滚动速度，约 35 px/s。
const BRIGHT_SPEED_Q8_MS: i32 = 9;
/// 地球城市灯光的滚动速度，约 117 px/s（约一帧 1 px），制造向前飞行的视差。
const CITY_SPEED_Q8_MS: i32 = 30;

/// 三档视差滚动相位，Q8 像素，均绕 `SCROLL_PERIOD_Q8` 回绕。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ScrollState {
    stars_q8: i32,
    bright_q8: i32,
    city_q8: i32,
}

/// 界面绑定的背景滚动信号。
struct Scroll(Rc<Signal<ScrollState>>);

/// 把相位推进 `step` 个 Q8 像素并回绕到 `[0, SCROLL_PERIOD_Q8)`。
fn advance_phase(phase: i32, step: i32) -> i32 {
    let next = phase + step;
    if next >= SCROLL_PERIOD_Q8 {
        next % SCROLL_PERIOD_Q8
    } else {
        next
    }
}

#[ecsui::system]
fn scroll_background(scroll: res!(Scroll), dt: res!(optional DeltaTimeMs)) {
    let dt_ms = dt.as_ref().map_or(8, |dt| dt.0) as i32;
    let current = scroll.0.get();
    let next = ScrollState {
        stars_q8: advance_phase(current.stars_q8, STAR_SPEED_Q8_MS * dt_ms),
        bright_q8: advance_phase(current.bright_q8, BRIGHT_SPEED_Q8_MS * dt_ms),
        city_q8: advance_phase(current.city_q8, CITY_SPEED_Q8_MS * dt_ms),
    };
    if next != current {
        scroll.0.set(next);
    }
}

// ------------------------------------------------------------------ 彩色图层路径

fn far_wing_path(read: Readout) -> Path {
    one_polygon_path(read, &WING_FAR)
}

/// 一侧两个发动机舱的图层路径。
fn engines_path(read: Readout, centers: &[[f32; 3]; 2]) -> Path {
    let projector = Projector::new(read, PLANE_HALF);
    let mut cmds = Vec::with_capacity(40);
    for center in centers {
        let mut corners = [[0.0_f32; 3]; 8];
        for (slot, (dx, dz)) in corners.iter_mut().zip(ENGINE_OUTLINE) {
            *slot = [center[0] + dx, center[1], center[2] + dz];
        }
        push_polygon(&mut cmds, &projector, &corners);
    }
    Path::from_owned(cmds)
}

fn far_engines_path(read: Readout) -> Path {
    engines_path(read, &ENGINES_FAR)
}

fn near_engines_path(read: Readout) -> Path {
    engines_path(read, &ENGINES_NEAR)
}

/// 近侧发动机舱正面的进气道（YZ 平面椭圆）。
fn intakes_path(read: Readout) -> Path {
    let projector = Projector::new(read, PLANE_HALF);
    let mut cmds = Vec::with_capacity(30);
    const OCT: [(f32, f32); 8] = [
        (0.9239, 0.3827),
        (0.3827, 0.9239),
        (-0.3827, 0.9239),
        (-0.9239, 0.3827),
        (-0.9239, -0.3827),
        (-0.3827, -0.9239),
        (0.3827, -0.9239),
        (0.9239, -0.3827),
    ];
    for center in ENGINES_NEAR {
        let mut corners = [[0.0_f32; 3]; 8];
        for (slot, (u, v)) in corners.iter_mut().zip(OCT) {
            *slot = [
                center[0] + INTAKE_X,
                center[1] + u * INTAKE_RY,
                center[2] + v * INTAKE_RZ,
            ];
        }
        push_polygon(&mut cmds, &projector, &corners);
    }
    Path::from_owned(cmds)
}

/// 发动机挂架。
fn pylons_path(read: Readout) -> Path {
    let projector = Projector::new(read, PLANE_HALF);
    let mut cmds = Vec::with_capacity(20);
    for center in ENGINES_NEAR {
        segment_into(
            &mut cmds,
            projector.project([center[0], center[1], -0.02]),
            projector.project([center[0], center[1], center[2] + 0.055]),
            PYLON_W,
        );
    }
    Path::from_owned(cmds)
}

fn far_stab_path(read: Readout) -> Path {
    one_polygon_path(read, &STAB_FAR)
}

fn fin_path(read: Readout) -> Path {
    one_polygon_path(read, &FIN)
}

fn fuselage_path(read: Readout) -> Path {
    one_polygon_path(read, &FUSELAGE)
}

fn belly_path(read: Readout) -> Path {
    one_polygon_path(read, &BELLY)
}

fn blue_stripe_path(read: Readout) -> Path {
    let projector = Projector::new(read, PLANE_HALF);
    let mut cmds = Vec::with_capacity(BLUE_STRIPE.len() + BLUE_STRIPE_LOW.len() + 2);
    push_polygon(&mut cmds, &projector, &BLUE_STRIPE);
    push_polygon(&mut cmds, &projector, &BLUE_STRIPE_LOW);
    Path::from_owned(cmds)
}

/// 驾驶舱侧窗 + 一排客舱舷窗。
fn windows_path(read: Readout) -> Path {
    let projector = Projector::new(read, PLANE_HALF);
    let mut cmds = Vec::with_capacity(70);
    let cockpit: [[f32; 3]; 4] = [
        [0.76, -0.094, 0.062],
        [0.90, -0.094, 0.048],
        [0.91, -0.094, 0.072],
        [0.78, -0.094, 0.098],
    ];
    push_polygon(&mut cmds, &projector, &cockpit);
    for index in 0..13 {
        let x = 0.68 - index as f32 * 0.10;
        let window: [[f32; 3]; 4] = [
            [x - 0.028, -0.094, 0.058],
            [x + 0.028, -0.094, 0.058],
            [x + 0.028, -0.094, 0.078],
            [x - 0.028, -0.094, 0.078],
        ];
        push_polygon(&mut cmds, &projector, &window);
    }
    Path::from_owned(cmds)
}

fn near_stab_path(read: Readout) -> Path {
    one_polygon_path(read, &STAB_NEAR)
}

fn near_wing_path(read: Readout) -> Path {
    one_polygon_path(read, &WING_NEAR)
}

/// 一根从原点指向 `axis` 正方向的坐标轴，末端带一个小菱形箭头。
fn axis_path(read: Readout, axis: usize) -> Path {
    let projector = Projector::new(read, AXIS_LEN);
    let mut unit = [0.0_f32; 3];
    unit[axis] = 1.0;
    let origin = Point {
        x: Fixed::from(AXIS_CENTER),
        y: Fixed::from(AXIS_CENTER),
    };
    let tip = projector.project_about(unit, AXIS_CENTER);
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

/// 一帧的读数，由采样系统写进信号，界面按它重算飞机与文字。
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
    /// 相机俯视角（绕屏幕 X 轴），单位 0.1°。
    pub cam_tilt_d10: i32,
    /// 相机偏航角（绕屏幕 Y 轴），单位 0.1°。
    pub cam_yaw_d10: i32,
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
    let prev = read.0.get();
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
        cam_tilt_d10: prev.cam_tilt_d10,
        cam_yaw_d10: prev.cam_yaw_d10,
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

/// 一块静态矢量背景层（240×240 坐标，1:1 映射到画布左上区域）。
fn static_layer(cx: &mut UiScope<'_>, color: Color, path: Path) {
    let node = cx.mount(
        image(ImageSource::Vector(path.clone()))
            .position(Position::Absolute)
            .left(0)
            .top(0)
            .width(240)
            .height(240),
    );
    cx.attach(
        node,
        Image::new(ImageSource::Vector(path))
            .with_viewbox(240)
            .with_color(color),
    );
}

/// 一整幅可按相位横向平移并无缝回绕的背景层：左右各铺一份 240×240 的同一路径，
/// 两份分别平移 `-offset` 与 `240 - offset`，相位在 `[0, 240)` 回绕时画面连续。
fn scrolling_layer(
    cx: &mut UiScope<'_>,
    color: Color,
    path: Path,
    scroll: &Rc<Signal<ScrollState>>,
    pick: fn(ScrollState) -> i32,
) {
    for tile in 0..2 {
        let node = cx.mount(
            image(ImageSource::Vector(path.clone()))
                .position(Position::Absolute)
                .left(0)
                .top(0)
                .width(240)
                .height(240),
        );
        cx.attach(
            node,
            Image::new(ImageSource::Vector(path.clone()))
                .with_viewbox(240)
                .with_color(color),
        );
        let signal = scroll.clone();
        cx.bind_property::<prop::TranslateX>(node, move || {
            let offset = pick(signal.get());
            let shift = if tile == 0 {
                -offset
            } else {
                SCROLL_PERIOD_Q8 - offset
            };
            Fixed::from_bits(shift)
        });
    }
}

/// 给飞机图层挂一个绑定姿态信号的多边形图层。
fn plane_layer(
    cx: &mut UiScope<'_>,
    read: &Rc<Signal<Readout>>,
    color: Color,
    build_path: fn(Readout) -> Path,
) {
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
    let signal = read.clone();
    cx.bind_property::<prop::ImageSource>(node, move || {
        ImageSource::Vector(build_path(signal.get()))
    });
}

/// 组装姿态页，返回根实体。
pub fn build(app: &mut App<BoardSurface>) -> Entity {
    let read = Rc::new(Signal::new(Readout {
        cam_tilt_d10: CAMERA_TILT_D10,
        cam_yaw_d10: CAMERA_YAW_D10,
        ..Default::default()
    }));
    let scroll = Rc::new(Signal::new(ScrollState::default()));
    app.world.insert_resource(Attitude(read.clone()));
    app.world.insert_resource(Scroll(scroll.clone()));
    app.world.insert_resource(GyroYaw(0.0));
    app.add_system(sample_sensor::system());
    app.add_system(scroll_background::system());

    let root = app
        .spawn_root()
        .bg_color(SPACE)
        .layout(LayoutStyle {
            width: Dimension::px(i32::from(WIDTH)),
            height: Dimension::px(i32::from(HEIGHT)),
            ..Default::default()
        })
        .id();

    app.compose(root, move |cx| {
        // 背景：视差滚动的星空/亮星/城市灯光 + 静态的地球大气辉光、地表与地平线亮边。
        scrolling_layer(
            cx,
            STAR_DIM,
            star_layer_path(0x1234_5678, 110, 0.7, 1.5),
            &scroll,
            |state| state.stars_q8,
        );
        let mut bright = star_layer_path(0x9E37_79B9, 18, 1.0, 2.0);
        {
            let mut cmds = bright.commands().to_vec();
            for (x, y, r) in [(48.0, 42.0, 5.0), (196.0, 66.0, 4.2), (92.0, 118.0, 4.0)] {
                push_sparkle(&mut cmds, x, y, r);
            }
            bright = Path::from_owned(cmds);
        }
        scrolling_layer(cx, STAR_BRIGHT, bright, &scroll, |state| state.bright_q8);
        static_layer(cx, EARTH_HAZE, earth_band_path(-24.0, 2.0));
        static_layer(cx, EARTH_GLOW, earth_band_path(-9.0, 2.0));
        static_layer(cx, EARTH_BODY, earth_body_path());
        static_layer(cx, EARTH_RIM, earth_band_path(-1.4, 0.4));
        scrolling_layer(
            cx,
            CITY_WARM,
            city_lights_path(0x55AA_1234, 118, 1.8, 1.4),
            &scroll,
            |state| state.city_q8,
        );
        scrolling_layer(
            cx,
            CITY_BRIGHT,
            city_lights_path(0x0BAD_F00D, 62, 1.2, 1.0),
            &scroll,
            |state| state.city_q8,
        );

        cx.mount(
            text("FLIGHT SIM 2014")
                .position(Position::Absolute)
                .left(12)
                .top(6)
                .font_size(8)
                .text_color(TITLE),
        );
        // 右上角图例：颜色与三根轴一一对应。
        for (axis, color) in AXIS_COLORS.into_iter().enumerate() {
            cx.mount(
                text(AXIS_LABELS[axis])
                    .position(Position::Absolute)
                    .left(184 + 18 * axis as i32)
                    .top(5)
                    .font_size(8)
                    .text_color(color),
            );
        }

        // 飞机：画家顺序从远到近逐层叠放，每个图层一个颜色。
        plane_layer(cx, &read, COLOR_WING_FAR, far_wing_path);
        plane_layer(cx, &read, ENGINE_FAR, far_engines_path);
        plane_layer(cx, &read, COLOR_WING_FAR, far_stab_path);
        plane_layer(cx, &read, BODY_WHITE, fin_path);
        plane_layer(cx, &read, BODY_WHITE, fuselage_path);
        plane_layer(cx, &read, BELLY_SHADE, belly_path);
        plane_layer(cx, &read, STRIPE_BLUE, blue_stripe_path);
        plane_layer(cx, &read, WINDOW_DARK, windows_path);
        plane_layer(cx, &read, COLOR_WING_NEAR, near_stab_path);
        plane_layer(cx, &read, COLOR_WING_NEAR, near_wing_path);
        plane_layer(cx, &read, PYLON, pylons_path);
        plane_layer(cx, &read, ENGINE_NEAR, near_engines_path);
        plane_layer(cx, &read, INTAKE_DARK, intakes_path);

        // 右上角机体轴指示器：深色底板 + 三根彩色轴，不压在飞机上。
        cx.mount(
            view()
                .position(Position::Absolute)
                .left(AXIS_LEFT)
                .top(AXIS_TOP)
                .width(i32::from(AXIS_VIEW))
                .height(i32::from(AXIS_VIEW))
                .bg_color(Color::rgb(8, 14, 26))
                .border_color(PANEL_EDGE)
                .border_width(1)
                .border_radius(8),
        );
        for (axis, color) in AXIS_COLORS.into_iter().enumerate() {
            let node = cx.mount(
                image(ImageSource::default())
                    .position(Position::Absolute)
                    .left(AXIS_LEFT)
                    .top(AXIS_TOP)
                    .width(AXIS_VIEW)
                    .height(AXIS_VIEW),
            );
            cx.attach(
                node,
                Image::new(ImageSource::default())
                    .with_viewbox(AXIS_VIEW)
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
                .bg_color(PANEL)
                .border_color(PANEL_EDGE)
                .border_width(1)
                .border_radius(6),
        );
        readout_line(cx, 200, &read, accel_line);
        readout_line(cx, 218, &read, gyro_line);
        readout_line(cx, 236, &read, angle_line);
        readout_line(cx, 254, &read, temp_line);

        // 全屏透明手势层：左右滑改变相机偏航角，上下滑改变相机俯仰角。
        let drag_start = Rc::new(Cell::new((0i32, 0i32)));
        let start_down = drag_start.clone();
        let start_move = drag_start.clone();
        let read_down = read.clone();
        let read_move = read.clone();
        cx.mount(
            view()
                .position(Position::Absolute)
                .left(0)
                .top(0)
                .width(i32::from(WIDTH))
                .height(i32::from(HEIGHT))
                .on(Widget::DragStart, "record camera drag start", move |_event| {
                    let current = read_down.get();
                    start_down.set((current.cam_yaw_d10, current.cam_tilt_d10));
                })
                .on(Widget::DragMove, "orbit camera", move |event| {
                    let (yaw0, tilt0) = start_move.get();
                    let yaw = (yaw0 as f32 + event.dx.to_f32() * CAMERA_YAW_D10_PER_PX) as i32;
                    let tilt = (tilt0 as f32 - event.dy.to_f32() * CAMERA_TILT_D10_PER_PX) as i32;
                    let mut next = read_move.get();
                    next.cam_yaw_d10 = yaw.clamp(CAMERA_YAW_MIN_D10, CAMERA_YAW_MAX_D10);
                    next.cam_tilt_d10 = tilt.clamp(CAMERA_TILT_MIN_D10, CAMERA_TILT_MAX_D10);
                    read_move.set(next);
                }),
        );
    });

    root
}
