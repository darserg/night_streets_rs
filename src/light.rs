//! Освещение статичной геометрии: сколько света фонарей попадает в вершину.
//! Всё остальное (PBR, луна, небо, отражения) считает шейдер (`shaders.rs`).
use crate::math::*;

/// Цвет фонарей в линейном пространстве (как `LAMP` в шейдере).
const LAMP_COL: Rgb = [1.0, 0.62, 0.30];
pub const LAMP_I: f32 = 2.6;
pub const LAMP_R: f32 = 36.0;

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

/// Освещённость от фонарей (с "обёрнутым" ламбертом) и направление на главный из них.
pub fn bake(p: V3, n: V3, lamps: &[V3]) -> (Rgb, V3) {
    let mut r = [0.0f32; 3];
    let mut dir = V3::default();
    let mut total = 0.0f32;
    for lp in lamps.iter() {
        let d = *lp - p;
        let dist = d.len();
        if dist >= LAMP_R || dist < 1e-6 {
            continue;
        }
        let a = 1.0 - dist / LAMP_R;
        let l = d * (1.0 / dist);
        let w = n.dot(l) * 0.5 + 0.5;
        let k = LAMP_I * a * a * w * w;
        for i in 0..3 {
            r[i] += LAMP_COL[i] * k;
        }
        // сильный квадрат веса: направление держится ближайшего фонаря
        dir += l * (k * k);
        total += k * k;
    }
    if total > 0.0 {
        dir = dir * (1.0 / total);
    }
    (r, dir)
}
