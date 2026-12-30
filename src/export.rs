//! Выгрузка исходной геометрии машин для Blender:
//! `cargo test --release export_sources -- --ignored`
use crate::carmodels::*;
use crate::light::Mat;
use crate::styling;
use std::fmt::Write;

/// Цвет-метка "краска кузова": в игре заменяется выбранным цветом.
const PAINT: Rgb = [0.5, 0.25, 0.75];

fn polys(out: &mut String, list: &[Poly]) {
    out.push('[');
    for (i, q) in list.iter().enumerate() {
        out.push_str(if i > 0 { ",[" } else { "[" });
        for (k, v) in q.v.iter().enumerate() {
            let m = match v.m {
                Mat::Paint => 0,
                Mat::Glass => 1,
                Mat::Plastic => 2,
                Mat::Tire => 3,
                Mat::Rim => 4,
                Mat::Emissive => 5,
            };
            let c = v.c;
            write!(out, "{}[{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{}]", if k > 0 { "," } else { "" }, v.p.x, v.p.y, v.p.z, c[0], c[1], c[2], m).unwrap();
        }
        out.push(']');
    }
    out.push(']');
}

#[test]
#[ignore]
fn export_sources() {
    let mut out = String::from("{");
    let cars = all_car_specs();
    let traffic = all_traffic_specs();
    let ids = ["focus", "cobalt", "gt3000", "evo9", "z350", "rx7", "supra", "r34", "sedan", "hatch", "van", "truck"];
    for (i, s) in cars.iter().chain(traffic.iter()).enumerate() {
        let groups = if s.body.is_empty() {
            let mut b = Builder::new();
            if s.model == Model::Van {
                styling::van(&mut b, s, PAINT);
            } else {
                styling::truck(&mut b, s, PAINT);
            }
            vec![("detail", b.polys)]
        } else {
            build_source(s, PAINT)
        };
        write!(out, "{}\"{}\":{{\"r\":{},\"wb\":{},\"box\":{},\"groups\":{{", if i > 0 { "," } else { "" }, ids[i], s.r, s.wb, s.body.is_empty()).unwrap();
        for (k, (name, list)) in groups.iter().enumerate() {
            write!(out, "{}\"{}\":", if k > 0 { "," } else { "" }, name).unwrap();
            polys(&mut out, list);
        }
        out.push_str("}}");
    }
    out.push('}');
    std::fs::create_dir_all("target/blender").unwrap();
    std::fs::write("target/blender/cars.json", out).unwrap();
}
