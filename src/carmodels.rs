#![cfg_attr(not(test), allow(dead_code))]
//! Процедурные модели реальных автомобилей: плавные кузова с нормалями.
//!
//! Модуль не зависит от движка. Возвращает полигоны с позицией, нормалью,
//! цветом и материалом в каждой вершине (метры; x - вправо, y - вверх, z - вперёд).
//! Освещение считается позже (`light.rs`). Профиль кузова задаётся станциями,
//! между ними форма сглаживается кубической интерполяцией (PCHIP), поэтому
//! капот, крыша и нос идут плавно, а не ломаной линией.
use crate::light::Mat;
use crate::math::*;
use crate::styling;
#[cfg(test)]
use std::f32::consts::PI;

pub use crate::math::Rgb;

pub const DARK: Rgb = [0.05, 0.05, 0.07];
pub const GLASS: Rgb = [0.025, 0.035, 0.07];
pub const TIRE: Rgb = [0.05, 0.05, 0.06];
/// "нет значения" для высоты крыши: берётся линия капота/багажника
const NA: f32 = f32::NAN;

/// Вершина: позиция, нормаль, цвет (альбедо), материал.
#[derive(Clone, Copy)]
pub struct PV {
    pub p: V3,
    pub n: V3,
    pub c: Rgb,
    pub m: Mat,
}

/// Выпуклый полигон (рисуется веером от первой вершины).
#[derive(Clone)]
pub struct Poly {
    pub v: Vec<PV>,
}

fn newell(pts: &[V3]) -> V3 {
    let (mut nx, mut ny, mut nz) = (0.0f32, 0.0f32, 0.0f32);
    let n = pts.len();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        nx += (a.y - b.y) * (a.z + b.z);
        ny += (a.z - b.z) * (a.x + b.x);
        nz += (a.x - b.x) * (a.y + b.y);
    }
    let l = (nx * nx + ny * ny + nz * nz).sqrt();
    if l < 1e-12 {
        v3(0.0, 1.0, 0.0)
    } else {
        v3(nx / l, ny / l, nz / l)
    }
}

fn centroid(pts: &[V3]) -> V3 {
    let mut c = V3::default();
    for p in pts.iter() {
        c += *p;
    }
    c * (1.0 / pts.len() as f32)
}

pub struct Builder {
    pub polys: Vec<Poly>,
}

impl Builder {
    pub fn new() -> Builder {
        Builder { polys: Vec::new() }
    }

    /// Плоский полигон. `hint` - точка внутри тела, чтобы нормаль смотрела наружу.
    pub fn flat(&mut self, pts: &[V3], rgb: Rgb, mat: Mat, hint: Option<V3>) {
        let mut n = newell(pts);
        if let Some(h) = hint {
            if n.dot(centroid(pts) - h) < 0.0 {
                n = -n;
            }
        }
        self.polys.push(Poly {
            v: pts
                .iter()
                .map(|p| PV {
                    p: *p,
                    n,
                    c: rgb,
                    m: mat,
                })
                .collect(),
        });
    }

    pub fn boxed(&mut self, c: V3, s: V3, rgb: Rgb, mat: Mat) {
        let (hx, hy, hz) = (s.x / 2.0, s.y / 2.0, s.z / 2.0);
        let p = |x: f32, y: f32, z: f32| v3(c.x + x, c.y + y, c.z + z);
        let faces: [[V3; 4]; 6] = [
            [
                p(hx, -hy, -hz),
                p(hx, hy, -hz),
                p(hx, hy, hz),
                p(hx, -hy, hz),
            ],
            [
                p(-hx, -hy, hz),
                p(-hx, hy, hz),
                p(-hx, hy, -hz),
                p(-hx, -hy, -hz),
            ],
            [
                p(-hx, hy, -hz),
                p(-hx, hy, hz),
                p(hx, hy, hz),
                p(hx, hy, -hz),
            ],
            [
                p(-hx, -hy, hz),
                p(-hx, -hy, -hz),
                p(hx, -hy, -hz),
                p(hx, -hy, hz),
            ],
            [
                p(hx, -hy, hz),
                p(hx, hy, hz),
                p(-hx, hy, hz),
                p(-hx, -hy, hz),
            ],
            [
                p(-hx, -hy, -hz),
                p(-hx, hy, -hz),
                p(hx, hy, -hz),
                p(hx, -hy, -hz),
            ],
        ];
        for f in faces.iter() {
            self.flat(f, rgb, mat, Some(c));
        }
    }

    /// Гладкая поверхность: `rings[i][j]` - точка j кольца на станции i.
    /// Нормали считаются по сетке (поэтому освещение плавное), а цвет и материал
    /// берутся у функции `f(сегмент, ребро)`.
    fn grid(&mut self, rings: &[Vec<V3>], hints: &[V3], f: &dyn Fn(usize, usize) -> (Rgb, Mat)) {
        let ns = rings.len();
        let nr = rings[0].len();
        let mut nrm: Vec<Vec<V3>> = Vec::with_capacity(ns);
        for i in 0..ns {
            let mut row: Vec<V3> = Vec::with_capacity(nr);
            for j in 0..nr {
                let tz = rings[(i + 1).min(ns - 1)][j] - rings[if i > 0 { i - 1 } else { 0 }][j];
                let tr = rings[i][(j + 1).min(nr - 1)] - rings[i][if j > 0 { j - 1 } else { 0 }];
                let mut n = tr.cross(tz).norm();
                if n.dot(rings[i][j] - hints[i]) < 0.0 {
                    n = -n;
                }
                row.push(n);
            }
            nrm.push(row);
        }
        for i in 0..(ns - 1) {
            for j in 0..(nr - 1) {
                let (c, m) = f(i, j);
                let idx = [(i, j), (i, j + 1), (i + 1, j + 1), (i + 1, j)];
                let v: Vec<PV> = idx
                    .iter()
                    .map(|&(a, b)| PV {
                        p: rings[a][b],
                        n: nrm[a][b],
                        c,
                        m,
                    })
                    .collect();
                self.polys.push(Poly { v });
            }
        }
    }
}

pub fn translate(polys: &[Poly], d: V3) -> Vec<Poly> {
    polys
        .iter()
        .map(|q| Poly {
            v: q.v.iter().map(|x| PV { p: x.p + d, ..*x }).collect(),
        })
        .collect()
}

// ----------------------------- спецификации -----------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    /// верх = стекло (лобовое / заднее), стойки кузова
    GlassTop,
    /// верх = крыша, борта = боковые стёкла
    GlassSide,
    /// сплошной кузов (центральная стойка)
    Pillar,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Model {
    Focus,
    Cobalt,
    Gt3000,
    Evo9,
    Z350,
    Rx7,
    Supra,
    R34,
    Sedan,
    Hatch,
    Van,
    Truck,
}

#[derive(Clone)]
pub struct CarSpec {
    pub model: Model,
    pub name: &'static str,
    pub l: f32,
    pub w: f32,
    pub h: f32,
    pub wb: f32,
    pub track: f32,
    pub r: f32,
    /// станции кузова спереди назад: [z, y_низ, y_плечо, y_верх, полуширина_низ, полуширина_верх]
    pub body: Vec<[f32; 6]>,
    /// станции салона: [z, y_крыши (NaN = по линии кузова), полуширина_крыши]
    pub cabin: Vec<[f32; 3]>,
    pub roles: Vec<Role>,
    /// [x, y, ширина, высота] фар и фонарей (для ореолов света)
    pub head: [f32; 4],
    pub tail: [f32; 4],
    /// [z, y] зеркал
    pub mirror: [f32; 2],
}

#[allow(clippy::too_many_arguments)]
fn spec(
    model: Model,
    name: &'static str,
    l: f32,
    w: f32,
    h: f32,
    wb: f32,
    track: f32,
    r: f32,
    body: &[[f32; 6]],
    cabin: &[[f32; 3]],
    head: [f32; 4],
    tail: [f32; 4],
    mirror: [f32; 2],
) -> CarSpec {
    CarSpec {
        model,
        name,
        l,
        w,
        h,
        wb,
        track,
        r,
        body: body.to_vec(),
        cabin: cabin.to_vec(),
        roles: vec![
            Role::GlassTop,
            Role::GlassSide,
            Role::Pillar,
            Role::GlassSide,
            Role::GlassTop,
        ],
        head,
        tail,
        mirror,
    }
}

/// Фургон/грузовик: без профиля, собираются отдельно.
fn box_spec(model: Model, name: &'static str, l: f32, w: f32, h: f32, wb: f32, track: f32, r: f32) -> CarSpec {
    CarSpec {
        model,
        name,
        l,
        w,
        h,
        wb,
        track,
        r,
        body: Vec::new(),
        cabin: Vec::new(),
        roles: Vec::new(),
        head: [w * 0.34, 0.80, 0.32, 0.16],
        tail: [w * 0.40, if model == Model::Van { 0.95 } else { 0.70 }, 0.14, 0.24],
        mirror: [0.0; 2],
    }
}

/// Порядок совпадает с `car::STATS`:
/// focus, cobalt, gt3000, evo9, z350, rx7, supra, r34
pub fn all_car_specs() -> Vec<CarSpec> {
    vec![
        // Ford Focus II hatchback (2005-2011)
        spec(
            Model::Focus,
            "Ford Focus II Hatchback",
            4.34,
            1.84,
            1.50,
            2.64,
            1.58,
            0.32,
            &[
                [2.17, 0.32, 0.52, 0.60, 0.86, 0.80],
                [2.08, 0.24, 0.58, 0.72, 0.91, 0.85],
                [1.75, 0.22, 0.62, 0.86, 0.92, 0.86],
                [1.00, 0.22, 0.66, 0.97, 0.92, 0.85],
                [-1.35, 0.22, 0.68, 0.99, 0.92, 0.85],
                [-2.00, 0.22, 0.68, 0.97, 0.92, 0.85],
                [-2.17, 0.28, 0.60, 0.90, 0.88, 0.83],
            ],
            &[
                [1.00, NA, 0.85],
                [0.15, 1.48, 0.71],
                [-0.28, 1.49, 0.71],
                [-0.50, 1.49, 0.71],
                [-1.62, 1.47, 0.70],
                [-2.04, NA, 0.80],
            ],
            [0.58, 0.64, 0.28, 0.12],
            [0.66, 0.76, 0.24, 0.14],
            [0.85, 1.06],
        ),
        // Chevrolet Cobalt SS Coupe (2008)
        spec(
            Model::Cobalt,
            "Chevrolet Cobalt SS Coupe 2008",
            4.51,
            1.72,
            1.42,
            2.63,
            1.50,
            0.33,
            &[
                [2.25, 0.30, 0.52, 0.62, 0.80, 0.75],
                [2.15, 0.22, 0.58, 0.76, 0.85, 0.79],
                [1.70, 0.20, 0.62, 0.90, 0.86, 0.80],
                [0.95, 0.20, 0.66, 0.96, 0.86, 0.79],
                [-1.00, 0.20, 0.68, 0.98, 0.86, 0.79],
                [-1.80, 0.20, 0.70, 1.02, 0.86, 0.79],
                [-2.25, 0.26, 0.64, 0.96, 0.82, 0.76],
            ],
            &[
                [0.95, NA, 0.78],
                [-0.05, 1.38, 0.66],
                [-0.80, 1.40, 0.66],
                [-0.88, 1.40, 0.66],
                [-1.20, 1.37, 0.65],
                [-1.72, NA, 0.74],
            ],
            [0.55, 0.64, 0.28, 0.12],
            [0.55, 0.80, 0.24, 0.14],
            [0.50, 1.06],
        ),
        // Mitsubishi 3000GT VR-4 (1991-1999)
        spec(
            Model::Gt3000,
            "Mitsubishi 3000GT VR-4",
            4.59,
            1.84,
            1.28,
            2.47,
            1.58,
            0.33,
            &[
                [2.30, 0.28, 0.46, 0.54, 0.86, 0.80],
                [2.20, 0.20, 0.52, 0.64, 0.90, 0.84],
                [1.60, 0.20, 0.56, 0.76, 0.92, 0.84],
                [0.70, 0.20, 0.62, 0.92, 0.92, 0.84],
                [-0.80, 0.20, 0.68, 0.98, 0.92, 0.85],
                [-1.90, 0.20, 0.70, 1.00, 0.92, 0.85],
                [-2.30, 0.26, 0.62, 0.94, 0.88, 0.82],
            ],
            &[
                [0.70, NA, 0.82],
                [-0.15, 1.27, 0.68],
                [-0.90, 1.26, 0.67],
                [-0.98, 1.25, 0.67],
                [-1.35, 1.18, 0.68],
                [-2.00, NA, 0.78],
            ],
            [0.60, 0.56, 0.28, 0.12],
            [0.57, 0.79, 0.24, 0.14],
            [0.45, 1.00],
        ),
        // Mitsubishi Lancer Evolution IX
        spec(
            Model::Evo9,
            "Mitsubishi Lancer Evolution IX",
            4.49,
            1.77,
            1.45,
            2.62,
            1.54,
            0.34,
            &[
                [2.245, 0.30, 0.54, 0.64, 0.83, 0.78],
                [2.15, 0.22, 0.60, 0.80, 0.87, 0.81],
                [1.70, 0.22, 0.64, 0.92, 0.885, 0.82],
                [1.00, 0.22, 0.68, 0.98, 0.885, 0.82],
                [-1.10, 0.22, 0.70, 1.00, 0.885, 0.82],
                [-1.90, 0.22, 0.72, 1.04, 0.885, 0.82],
                [-2.245, 0.28, 0.66, 0.98, 0.85, 0.80],
            ],
            &[
                [1.00, NA, 0.80],
                [0.20, 1.43, 0.68],
                [-0.30, 1.45, 0.68],
                [-0.45, 1.45, 0.68],
                [-1.05, 1.43, 0.67],
                [-1.50, NA, 0.76],
            ],
            [0.58, 0.65, 0.28, 0.12],
            [0.62, 0.81, 0.24, 0.14],
            [0.85, 1.08],
        ),
        // Nissan 350Z
        spec(
            Model::Z350,
            "Nissan 350Z",
            4.31,
            1.82,
            1.32,
            2.65,
            1.56,
            0.34,
            &[
                [2.155, 0.30, 0.52, 0.60, 0.88, 0.82],
                [2.05, 0.22, 0.58, 0.76, 0.91, 0.85],
                [1.60, 0.20, 0.62, 0.88, 0.91, 0.85],
                [0.80, 0.20, 0.66, 0.96, 0.91, 0.85],
                [-0.90, 0.20, 0.70, 1.00, 0.91, 0.85],
                [-1.80, 0.20, 0.72, 1.03, 0.91, 0.85],
                [-2.155, 0.26, 0.66, 0.96, 0.87, 0.82],
            ],
            &[
                [0.80, NA, 0.82],
                [-0.05, 1.30, 0.68],
                [-0.82, 1.31, 0.68],
                [-0.95, 1.30, 0.68],
                [-1.20, 1.24, 0.68],
                [-1.78, NA, 0.78],
            ],
            [0.64, 0.62, 0.28, 0.12],
            [0.64, 0.81, 0.24, 0.14],
            [0.45, 1.02],
        ),
        // Mazda RX-7 FD3S
        spec(
            Model::Rx7,
            "Mazda RX-7 (FD)",
            4.30,
            1.75,
            1.23,
            2.43,
            1.50,
            0.33,
            &[
                [2.15, 0.28, 0.46, 0.54, 0.84, 0.78],
                [2.05, 0.20, 0.52, 0.64, 0.875, 0.80],
                [1.55, 0.20, 0.56, 0.76, 0.875, 0.80],
                [0.65, 0.20, 0.60, 0.90, 0.875, 0.80],
                [-0.85, 0.20, 0.66, 0.96, 0.875, 0.81],
                [-1.80, 0.20, 0.68, 0.96, 0.875, 0.81],
                [-2.15, 0.26, 0.60, 0.88, 0.83, 0.78],
            ],
            &[
                [0.65, NA, 0.78],
                [-0.05, 1.22, 0.66],
                [-0.85, 1.22, 0.66],
                [-0.94, 1.21, 0.66],
                [-1.22, 1.14, 0.66],
                [-1.85, NA, 0.74],
            ],
            [0.56, 0.51, 0.28, 0.12],
            [0.51, 0.74, 0.24, 0.14],
            [0.40, 0.98],
        ),
        // Toyota Supra (A80)
        spec(
            Model::Supra,
            "Toyota Supra (A80)",
            4.51,
            1.81,
            1.27,
            2.55,
            1.55,
            0.34,
            &[
                [2.255, 0.30, 0.50, 0.58, 0.86, 0.80],
                [2.15, 0.22, 0.56, 0.72, 0.90, 0.84],
                [1.70, 0.20, 0.60, 0.84, 0.905, 0.84],
                [0.80, 0.20, 0.64, 0.92, 0.905, 0.84],
                [-0.90, 0.20, 0.70, 0.98, 0.905, 0.84],
                [-1.95, 0.20, 0.72, 1.02, 0.905, 0.84],
                [-2.255, 0.26, 0.66, 0.96, 0.87, 0.82],
            ],
            &[
                [0.80, NA, 0.80],
                [0.00, 1.26, 0.67],
                [-0.85, 1.27, 0.67],
                [-0.94, 1.26, 0.67],
                [-1.22, 1.20, 0.67],
                [-1.85, NA, 0.78],
            ],
            [0.60, 0.65, 0.28, 0.12],
            [0.52, 0.80, 0.24, 0.14],
            [0.40, 1.00],
        ),
        // Nissan Skyline GT-R (R34)
        spec(
            Model::R34,
            "Nissan Skyline GT-R (R34)",
            4.60,
            1.79,
            1.36,
            2.67,
            1.53,
            0.34,
            &[
                [2.30, 0.30, 0.54, 0.62, 0.85, 0.80],
                [2.20, 0.22, 0.60, 0.78, 0.89, 0.83],
                [1.65, 0.22, 0.64, 0.90, 0.895, 0.835],
                [0.95, 0.22, 0.68, 0.98, 0.895, 0.835],
                [-1.00, 0.22, 0.72, 1.00, 0.895, 0.835],
                [-1.95, 0.22, 0.74, 1.04, 0.895, 0.835],
                [-2.30, 0.28, 0.68, 0.98, 0.86, 0.81],
            ],
            &[
                [0.95, NA, 0.81],
                [0.10, 1.34, 0.68],
                [-0.76, 1.36, 0.68],
                [-0.85, 1.36, 0.68],
                [-1.20, 1.34, 0.68],
                [-1.68, NA, 0.77],
            ],
            [0.57, 0.65, 0.28, 0.12],
            [0.55, 0.82, 0.24, 0.14],
            [0.50, 1.08],
        ),
    ]
}

/// Гражданский трафик: 0 седан, 1 хэтчбек, 2 фургон, 3 грузовик.
pub fn all_traffic_specs() -> Vec<CarSpec> {
    vec![
        spec(
            Model::Sedan,
            "Sedan",
            4.60,
            1.78,
            1.45,
            2.70,
            1.52,
            0.31,
            &[
                [2.30, 0.32, 0.52, 0.62, 0.84, 0.79],
                [2.20, 0.24, 0.58, 0.76, 0.88, 0.82],
                [1.75, 0.22, 0.62, 0.88, 0.89, 0.83],
                [1.00, 0.22, 0.66, 0.94, 0.89, 0.83],
                [-1.10, 0.22, 0.68, 0.96, 0.89, 0.83],
                [-1.85, 0.22, 0.70, 1.00, 0.89, 0.83],
                [-2.30, 0.28, 0.64, 0.94, 0.85, 0.80],
            ],
            &[
                [1.00, NA, 0.80],
                [0.25, 1.40, 0.68],
                [-0.35, 1.42, 0.68],
                [-0.50, 1.42, 0.68],
                [-1.00, 1.40, 0.67],
                [-1.55, NA, 0.76],
            ],
            [0.58, 0.62, 0.28, 0.12],
            [0.59, 0.82, 0.24, 0.14],
            [0.60, 1.04],
        ),
        spec(
            Model::Hatch,
            "Hatchback",
            4.20,
            1.76,
            1.46,
            2.58,
            1.52,
            0.31,
            &[
                [2.10, 0.30, 0.50, 0.60, 0.84, 0.79],
                [2.00, 0.24, 0.56, 0.74, 0.87, 0.82],
                [1.60, 0.22, 0.60, 0.86, 0.88, 0.82],
                [0.95, 0.22, 0.64, 0.92, 0.88, 0.82],
                [-1.20, 0.22, 0.66, 0.94, 0.88, 0.82],
                [-1.95, 0.22, 0.66, 0.92, 0.88, 0.82],
                [-2.10, 0.28, 0.60, 0.86, 0.85, 0.80],
            ],
            &[
                [0.95, NA, 0.80],
                [0.15, 1.42, 0.69],
                [-0.30, 1.44, 0.69],
                [-0.45, 1.44, 0.69],
                [-1.55, 1.42, 0.68],
                [-1.98, NA, 0.78],
            ],
            [0.57, 0.62, 0.28, 0.12],
            [0.63, 0.74, 0.24, 0.14],
            [0.55, 1.04],
        ),
        box_spec(Model::Van, "Van", 5.00, 1.95, 2.00, 3.20, 1.66, 0.34),
        box_spec(Model::Truck, "Truck", 7.20, 2.40, 3.00, 4.50, 2.00, 0.45),
    ]
}

// ----------------------------- сглаживание станций -----------------------------

/// Монотонная кубическая интерполяция (PCHIP): гладкая и без "перелётов".
struct Pchip {
    xs: Vec<f32>,
    ys: Vec<f32>,
    m: Vec<f32>,
}

impl Pchip {
    fn new(xs: Vec<f32>, ys: Vec<f32>) -> Pchip {
        let n = xs.len();
        let mut h = vec![0.0f32; n - 1];
        let mut d = vec![0.0f32; n - 1];
        for i in 0..(n - 1) {
            h[i] = xs[i + 1] - xs[i];
            d[i] = (ys[i + 1] - ys[i]) / h[i];
        }
        let mut m = vec![0.0f32; n];
        if n == 2 {
            m[0] = d[0];
            m[1] = d[0];
        } else {
            for i in 1..(n - 1) {
                if d[i - 1] * d[i] > 0.0 {
                    let w1 = 2.0 * h[i] + h[i - 1];
                    let w2 = h[i] + 2.0 * h[i - 1];
                    m[i] = (w1 + w2) / (w1 / d[i - 1] + w2 / d[i]);
                }
            }
            m[0] = d[0];
            m[n - 1] = d[n - 2];
        }
        Pchip { xs, ys, m }
    }

    fn eval(&self, x: f32) -> f32 {
        let n = self.xs.len();
        let mut i = n - 2;
        for k in 0..(n - 1) {
            if self.xs[k] <= x && x <= self.xs[k + 1] {
                i = k;
                break;
            }
        }
        let h = self.xs[i + 1] - self.xs[i];
        let t = (x - self.xs[i]) / h;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * self.ys[i]
            + (t3 - 2.0 * t2 + t) * h * self.m[i]
            + (-2.0 * t3 + 3.0 * t2) * self.ys[i + 1]
            + (t3 - t2) * h * self.m[i + 1]
    }
}

/// Станции (по убыванию z) -> плотные станции с шагом ~`spacing` метров.
fn densify(st: &[[f32; 6]], spacing: f32) -> Vec<[f32; 6]> {
    let mut rows: Vec<[f32; 6]> = st.to_vec();
    rows.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    let zs: Vec<f32> = rows.iter().map(|r| r[0]).collect();
    let funcs: Vec<Pchip> = (1..6)
        .map(|k| Pchip::new(zs.clone(), rows.iter().map(|r| r[k]).collect()))
        .collect();
    let mut out: Vec<[f32; 6]> = Vec::new();
    for i in 0..(zs.len() - 1) {
        let k = (((zs[i + 1] - zs[i]) / spacing).ceil() as usize).max(1);
        for s in 0..k {
            let z = zs[i] + (zs[i + 1] - zs[i]) * (s as f32) / (k as f32);
            let mut r = [z, 0.0, 0.0, 0.0, 0.0, 0.0];
            for q in 0..5 {
                r[q + 1] = funcs[q].eval(z);
            }
            out.push(r);
        }
    }
    let zl = zs[zs.len() - 1];
    let mut r = [zl, 0.0, 0.0, 0.0, 0.0, 0.0];
    for q in 0..5 {
        r[q + 1] = funcs[q].eval(zl);
    }
    out.push(r);
    out.reverse();
    out
}

/// Значение поля `idx` станции в точке z (станции идут по убыванию z).
pub fn interp(st: &[[f32; 6]], z: f32, idx: usize) -> f32 {
    if z >= st[0][0] {
        return st[0][idx];
    }
    for i in 0..(st.len() - 1) {
        let z0 = st[i][0];
        let z1 = st[i + 1][0];
        if z0 >= z && z >= z1 {
            let t = if z0 != z1 { (z0 - z) / (z0 - z1) } else { 0.0 };
            return st[i][idx] + (st[i + 1][idx] - st[i][idx]) * t;
        }
    }
    st[st.len() - 1][idx]
}

/// Плечо не ниже верха колеса; спереди и сзади добавлены сужающиеся станции
/// (закруглённые бампера).
fn body_stations(s: &CarSpec) -> Vec<[f32; 6]> {
    let st: Vec<[f32; 6]> = s
        .body
        .iter()
        .map(|r| {
            let ym = r[2].max(2.0 * s.r + 0.04).min(r[3] - 0.05);
            [r[0], r[1], ym, r[3], r[4], r[5]]
        })
        .collect();
    let tip = |r: [f32; 6], dz: f32| -> [f32; 6] {
        let yb2 = r[1] + (r[3] - r[1]) * 0.14;
        let yt2 = r[3] - 0.035;
        let ym2 = yb2 + (yt2 - yb2) * 0.55;
        [r[0] + dz, yb2, ym2, yt2, r[4] * 0.86, r[5] * 0.82]
    };
    let first = st[0];
    let last = st[st.len() - 1];
    let mut out: Vec<[f32; 6]> = vec![tip(first, 0.07)];
    out.extend(st.iter().cloned());
    out.push(tip(last, -0.07));
    out
}

/// Сечение кузова (14 точек): низ, порог, борт, скруглённое плечо, верх.
fn body_ring(r: &[f32; 6]) -> Vec<V3> {
    let (z, yb, ym, yt, w, wt) = (r[0], r[1], r[2], r[3], r[4], r[5]);
    let mut right: Vec<(f32, f32)> = vec![(w, yb), (w, yb + 0.10), (w, ym)];
    for th in [22.5f32, 45.0, 67.5].iter() {
        let a = th.to_radians();
        right.push((wt + (w - wt) * a.cos(), ym + (yt - ym) * a.sin()));
    }
    right.push((wt, yt));
    let mut ring: Vec<V3> = right.iter().map(|&(x, y)| v3(x, y, z)).collect();
    for &(x, y) in right.iter().rev() {
        ring.push(v3(-x, y, z));
    }
    ring
}

/// Станции салона: если высота крыши не задана, берётся линия кузова; плотность x3 (линейно,
/// чтобы лобовое и заднее стекло оставались плоскими).
fn cabin_stations(s: &CarSpec, st: &[[f32; 6]]) -> Vec<[f32; 3]> {
    let mut cab: Vec<[f32; 3]> = Vec::new();
    for c in s.cabin.iter() {
        let yb = interp(st, c[0], 3) + 0.002;
        cab.push([c[0], if c[1].is_nan() { yb } else { c[1] }, c[2]]);
    }
    let mut out: Vec<[f32; 3]> = Vec::new();
    for i in 0..(cab.len() - 1) {
        for k in 0..3 {
            let t = k as f32 / 3.0;
            out.push([
                lerpf(cab[i][0], cab[i + 1][0], t),
                lerpf(cab[i][1], cab[i + 1][1], t),
                lerpf(cab[i][2], cab[i + 1][2], t),
            ]);
        }
    }
    out.push(cab[cab.len() - 1]);
    out
}

/// Исходная геометрия модели группами: из неё Blender (`tools/blender`) делает high-poly меши.
pub fn build_source(s: &CarSpec, rgb: Rgb) -> Vec<(&'static str, Vec<Poly>)> {
    let mut b = Builder::new();
    let st = densify(&body_stations(s), 0.07);
    let rings: Vec<Vec<V3>> = st.iter().map(|r| body_ring(r)).collect();
    let hints: Vec<V3> = st
        .iter()
        .map(|r| v3(0.0, (r[1] + r[3]) / 2.0, r[0]))
        .collect();
    let body_f = |_i: usize, j: usize| -> (Rgb, Mat) {
        if j == 0 || j == 12 {
            (DARK, Mat::Plastic) // пороги
        } else {
            (rgb, Mat::Paint)
        }
    };
    b.grid(&rings, &hints, &body_f);
    // днище
    for i in 0..(rings.len() - 1) {
        let a = &rings[i];
        let c = &rings[i + 1];
        b.flat(
            &[a[13], a[0], c[0], c[13]],
            DARK,
            Mat::Plastic,
            Some(hints[i]),
        );
    }
    // нос и корма
    let last = rings.len() - 1;
    b.flat(
        &rings[0],
        rgb,
        Mat::Paint,
        Some(v3(hints[0].x, hints[0].y, hints[0].z - 1.0)),
    );
    b.flat(
        &rings[last],
        rgb,
        Mat::Paint,
        Some(v3(hints[last].x, hints[last].y, hints[last].z + 1.0)),
    );

    let shell = std::mem::take(&mut b.polys);

    // салон: борта (стекло/рейка), крыша, лобовое и заднее стекло
    let cab = cabin_stations(s, &st);
    let mut crings: Vec<Vec<V3>> = Vec::new();
    let mut chints: Vec<V3> = Vec::new();
    for c in cab.iter() {
        let (z, yr, wr) = (c[0], c[1], c[2]);
        let yb = interp(&st, z, 3) + 0.002;
        let wb = interp(&st, z, 5) - 0.02;
        let (slx, sly) = (lerpf(-wb, -wr, 0.86), lerpf(yb, yr, 0.86));
        let (srx, sry) = (lerpf(wb, wr, 0.86), lerpf(yb, yr, 0.86));
        let crown = if yr > yb + 0.05 { 0.02 } else { 0.0 };
        crings.push(vec![
            v3(-wb, yb, z),
            v3(slx, sly, z),
            v3(-wr, yr, z),
            v3(0.0, yr + crown, z),
            v3(wr, yr, z),
            v3(srx, sry, z),
            v3(wb, yb, z),
        ]);
        chints.push(v3(0.0, (yb + yr) / 2.0 - 0.08, z));
    }
    let roles = &s.roles;
    let cab_f = |i: usize, e: usize| -> (Rgb, Mat) {
        let role = roles[(i / 3).min(roles.len() - 1)];
        let glass = (role == Role::GlassSide && (e == 0 || e == 5))
            || (role == Role::GlassTop && (e == 2 || e == 3));
        if glass {
            (GLASS, Mat::Glass)
        } else {
            (rgb, Mat::Paint)
        }
    };
    b.grid(&crings, &chints, &cab_f);

    let cabin = std::mem::take(&mut b.polys);

    // Slim window surrounds and pillars sit on the side glazing and make the
    // windscreen/cabin read as separate glass panels rather than one dark blob.
    for &sx in &[-1.0_f32, 1.0] {
        for c in s.cabin.iter().skip(1).take(s.cabin.len().saturating_sub(2)) {
            let z = c[0];
            let roof_y = if c[1].is_nan() {
                interp(&st, z, 3)
            } else {
                c[1]
            };
            let shoulder_y = interp(&st, z, 3) + 0.012;
            let x = sx * (c[2] - 0.006);
            let pillar_h = (roof_y - shoulder_y).max(0.10);
            b.boxed(
                v3(x, shoulder_y + pillar_h * 0.5, z),
                v3(0.025, pillar_h, 0.035),
                rgb,
                Mat::Paint,
            );
        }
    }

    styling::dress(&mut b, s, &st, rgb);
    let detail = std::mem::take(&mut b.polys);
    styling::spoiler(&mut b, s, &st, rgb, 1);
    let sp1 = std::mem::take(&mut b.polys);
    styling::spoiler(&mut b, s, &st, rgb, 2);
    let sp2 = std::mem::take(&mut b.polys);
    // неоновая подсветка порогов
    for &sx in &[-1.0_f32, 1.0] {
        b.boxed(v3(sx * (interp(&st, 0.0, 4) + 0.015), st[0][1] + 0.12, 0.0), v3(0.045, 0.045, s.wb * 0.60), rgb, Mat::Emissive);
    }
    vec![("shell", shell), ("cabin", cabin), ("detail", detail), ("sp1", sp1), ("sp2", sp2), ("glow", b.polys)]
}

/// Центры колёс. Внешняя грань диска выступает за кузов на ~2 см,
/// чтобы колесо было видно в арке.
pub fn wheel_positions(s: &CarSpec) -> Vec<V3> {
    let dense: Option<Vec<[f32; 6]>> = if !s.body.is_empty() {
        Some(densify(&body_stations(s), 0.07))
    } else {
        None
    };
    let mut out = Vec::new();
    for &sz in [1.0f32, -1.0].iter() {
        let z = sz * s.wb / 2.0;
        let half = match &dense {
            Some(d) => interp(d, z, 4) - 0.103,
            None => s.w / 2.0 - 0.103,
        };
        for &sx in [-1.0f32, 1.0].iter() {
            out.push(v3(sx * half, s.r, z));
        }
    }
    out
}
