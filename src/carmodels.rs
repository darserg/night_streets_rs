//! Машины игры: размеры (названия - в `car.rs`). Геометрия - готовые модели из `assets/`
//! (см. `tools/blender/import_models.py`), размеры и фары берутся из `cardata.rs`.
use crate::cardata;

pub use crate::math::Rgb;

/// Порядок совпадает с `car::STATS`.
pub const CAR_IDS: [&str; 8] = ["focus", "cobalt", "gt3000", "evo5", "z350", "rx7", "supra", "r34"];
pub const TRAFFIC_IDS: [&str; 4] = ["sedan", "hatch", "van", "truck"];

pub struct CarSpec {
    /// длина и ширина, м
    pub l: f32,
    pub w: f32,
    /// [x, y] фары и стоп-сигнала (для ореолов)
    pub head: [f32; 2],
    pub tail: [f32; 2],
}

fn spec(id: &str) -> CarSpec {
    let d = cardata::get(id);
    CarSpec { l: d.l, w: d.w, head: d.head, tail: d.tail }
}

pub fn all_car_specs() -> Vec<CarSpec> {
    CAR_IDS.iter().map(|id| spec(id)).collect()
}

pub fn all_traffic_specs() -> Vec<CarSpec> {
    TRAFFIC_IDS.iter().map(|id| spec(id)).collect()
}
