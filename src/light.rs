//! Освещение. Те же формулы, что и в прототипе (gfx_proto/light.py).
//!
//! * `bake` - диффузный свет для статичных поверхностей (запекается при загрузке);
//! * машины освещаются в шейдере (`gpu.rs`): диффуз, блики, отражение неба.
use crate::math::*;

/// Материал исходной геометрии (номера совпадают с `tools/blender/common.py`).
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum Mat {
    Paint,
    Glass,
    Plastic,
    Tire,
    Rim,
    /// светится сам (фары, стоп-сигналы): освещением не меняется
    Emissive,
}

pub const MOON_COL: Rgb = [0.38, 0.45, 0.70];
const SKY_AMB: Rgb = [0.10, 0.13, 0.24];
const GND_AMB: Rgb = [0.05, 0.04, 0.05];
const LAMP_COL: Rgb = [1.0, 0.78, 0.52];
pub const LAMP_I: f32 = 3.0;
pub const LAMP_R: f32 = 36.0;

fn moon() -> V3 {
    v3(-0.35, 0.75, -0.55).norm()
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [lerpf(a[0], b[0], t), lerpf(a[1], b[1], t), lerpf(a[2], b[2], t)]
}

/// Мягкий свет неба/земли: поверхности, смотрящие вверх, светлее.
pub fn hemi(n: V3) -> Rgb {
    mix(GND_AMB, SKY_AMB, n.y * 0.5 + 0.5)
}

/// Свет фонарей (с "обёрнутым" ламбертом, чтобы не было совсем чёрных граней).
pub fn lamp_light(p: V3, n: V3, lamps: &[V3]) -> Rgb {
    let mut r = [0.0f32; 3];
    for lp in lamps.iter() {
        let d = *lp - p;
        let dist = d.len();
        if dist >= LAMP_R || dist < 1e-6 {
            continue;
        }
        let a = 1.0 - dist / LAMP_R;
        let att = a * a;
        let l = d * (1.0 / dist);
        let w = n.dot(l) * 0.5 + 0.5;
        let k = LAMP_I * att * w * w;
        r[0] += LAMP_COL[0] * k;
        r[1] += LAMP_COL[1] * k;
        r[2] += LAMP_COL[2] * k;
    }
    r
}

/// Освещение статичных поверхностей: небо + луна + фонари.
pub fn bake(p: V3, n: V3, albedo: Rgb, lamps: &[V3]) -> Rgb {
    let h = hemi(n);
    let m = n.dot(moon()).max(0.0);
    let ll = lamp_light(p, n, lamps);
    let mut out = [0.0f32; 3];
    for i in 0..3 {
        out[i] = (albedo[i] * (h[i] + MOON_COL[i] * m + ll[i])).min(1.0);
    }
    out
}
