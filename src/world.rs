//! Геометрия мира с запечённым светом: дорога (мокрая, чуть прозрачная),
//! отбойники, срезки, арка, фонари, город.
use crate::light::*;
use crate::math::*;
use crate::mesh::{Chunk, ChunkBuilder, Vert};
use crate::track::*;

/// true - неоновые отбойники, false - бетонные с оранжево-белыми полосами
pub const NEON_WALLS: bool = false;
/// Прозрачность асфальта: сквозь него видно отражение машин (эффект мокрой дороги).
pub const ROAD_ALPHA: f32 = 0.74;

pub struct Lamp {
    pub pos: V3,
    /// индекс точки трассы, у которой стоит фонарь
    pub idx: usize,
}

/// Расстановка объекта из `assets/scenery.nsm`.
pub struct Prop {
    pub name: &'static str,
    pub pos: V3,
    /// поворот в радианах: ось +z модели смотрит в (sin, cos)
    pub yaw: f32,
    pub scale: V3,
    /// цвет для окрашиваемых частей (окна, полосы отбойника)
    pub tint: Rgb,
}

fn prop(name: &'static str, pos: V3, dir: V3, scale: V3, tint: Rgb) -> Prop {
    Prop { name, pos, yaw: dir.x.atan2(dir.z), scale, tint }
}

/// Отрезок отбойника между двумя точками.
fn barrier(a: V3, b: V3, height: f32, stripe: Rgb) -> Prop {
    let d = b - a;
    prop("barrier", (a + b) * 0.5, d, v3(1.0, height, d.len() / 2.0), stripe)
}

pub struct WorldMesh {
    /// асфальт (прозрачный, рисуется после отражений)
    pub road: Vec<Chunk>,
    pub props: Vec<Prop>,
    pub lamps: Vec<Lamp>,
}

fn c8(r: u8, g: u8, b: u8) -> Rgb {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

fn vert(p: V3, c: [f32; 4]) -> Vert {
    Vert { p: [p.x, p.y, p.z], uv: [0.0, 0.0], c }
}

/// Вершина прозрачной дороги: цвет подобран так, чтобы вместе с фоном дать нужный.
fn rv(p: V3, albedo: Rgb, lamps: &[V3], bg: Rgb) -> Vert {
    let up = v3(0.0, 1.0, 0.0);
    let b = bake(p, up, albedo, lamps);
    let mut c = [0.0f32; 4];
    for i in 0..3 {
        c[i] = ((b[i] - bg[i] * (1.0 - ROAD_ALPHA)) / ROAD_ALPHA).max(0.0).min(1.0);
    }
    c[3] = ROAD_ALPHA;
    vert(p, c)
}

fn quad_road(cb: &mut ChunkBuilder, pts: [V3; 4], albedo: Rgb, lamps: &[V3], bg: Rgb) {
    let v: Vec<Vert> = pts.iter().map(|p| rv(*p, albedo, lamps, bg)).collect();
    cb.push(&v);
}

pub fn build_world(tr: &Track) -> WorldMesh {
    let spec = &tr.spec;
    let h = ROAD_HALF;
    let m = tr.m;
    let bg = spec.sky;

    // фонари: каждые 14 точек трассы с обеих сторон
    let mut lamps: Vec<Lamp> = Vec::new();
    let mut i = 0usize;
    while i < m {
        for &sd in [-1.0f32, 1.0].iter() {
            let base = tr.road.pts[i] + tr.road.right[i] * (sd * (h + 2.2));
            let head = base - tr.road.right[i] * sd;
            lamps.push(Lamp { pos: v3(head.x, 7.0, head.z), idx: i });
        }
        i += 14;
    }
    let lamp_pos: Vec<V3> = lamps.iter().map(|l| l.pos).collect();
    let lp = &lamp_pos[..];

    let mut road_cb = ChunkBuilder::new();
    let mut props: Vec<Prop> = Vec::new();
    let (ar, ag, ab) = (spec.asphalt[0] as f32 / 255.0, spec.asphalt[1] as f32 / 255.0, spec.asphalt[2] as f32 / 255.0);
    let white = [0.75, 0.75, 0.80];
    let yellow = [0.70, 0.65, 0.30];

    // поперечные границы полос дороги (асфальт нарезан мельче, чтобы свет фонарей давал плавные пятна)
    let mut lat: Vec<f32> = vec![-h, -(h - 0.9), -(h - 1.4)];
    for t in 1..=3 {
        lat.push(-(h - 1.4) + ((h - 1.4) - 0.25) * t as f32 / 3.0);
    }
    lat.push(0.25);
    for t in 1..=3 {
        lat.push(0.25 + ((h - 1.4) - 0.25) * t as f32 / 3.0);
    }
    lat.push(h - 0.9);
    lat.push(h);

    for i in 0..m {
        let j = (i + 1) % m;
        let p = tr.road.pts[i];
        let q = tr.road.pts[j];
        let r = tr.road.right[i];
        let s = tr.road.right[j];
        let tint = if (i / 10) % 2 == 1 { 0.012 } else { 0.0 };
        let asph = [ar + tint, ag + tint, ab + tint];
        for k in 0..(lat.len() - 1) {
            let (o0, o1) = (lat[k], lat[k + 1]);
            let mut alb = asph;
            if k == 1 && tr.gap[i] != -1 {
                alb = white;
            }
            if k == 9 && tr.gap[i] != 1 {
                alb = white;
            }
            if k == 5 && i % 8 < 4 {
                alb = yellow;
            }
            quad_road(&mut road_cb, [p + r * o0, p + r * o1, q + s * o1, q + s * o0], alb, lp, bg);
        }
        for &sd in [-1.0f32, 1.0].iter() {
            if tr.gap[i] as f32 == sd {
                continue; // здесь стены нет: вход/выход срезки
            }
            let off = h + 0.6;
            let lo0 = p + r * (sd * off);
            let lo1 = q + s * (sd * off);
            let stripe = if NEON_WALLS {
                if (i / 6) % 2 == 1 { c8(255, 40, 160) } else { c8(30, 220, 255) }
            } else if (i / 6) % 2 == 1 {
                c8(255, 150, 30)
            } else {
                c8(225, 225, 230)
            };
            props.push(barrier(lo0, lo1, 1.0, stripe));
        }
    }

    // срезки: грунтовка (тоже чуть прозрачная), бетонные блоки, жёлто-чёрные столбы
    for sc in tr.shortcuts.iter() {
        let hs = SC_HALF;
        let n = sc.road.n();
        for k in 0..(n - 1) {
            let p = sc.road.pts[k];
            let q = sc.road.pts[k + 1];
            let r = sc.road.right[k];
            let s = sc.road.right[k + 1];
            let up = v3(0.0, 0.06, 0.0);
            let tint = if (k / 6) % 2 == 1 { 0.015 } else { 0.0 };
            quad_road(
                &mut road_cb,
                [p - r * hs + up, p + r * hs + up, q + s * hs + up, q - s * hs + up],
                [0.21 + tint, 0.19 + tint, 0.17 + tint],
                lp,
                bg,
            );
            if k >= 9 && k + 11 <= n {
                for &sd in [-1.0f32, 1.0].iter() {
                    let off = hs + 0.5;
                    let lo0 = p + r * (sd * off);
                    let lo1 = q + s * (sd * off);
                    let col = if (k / 4) % 2 == 1 { c8(240, 200, 40) } else { c8(60, 60, 64) };
                    props.push(barrier(lo0, lo1, 0.85, col));
                }
            }
        }
        let marks: [(usize, i32); 2] = [(sc.a - 4, sc.entry_side), (sc.b - 2, sc.exit_side)];
        for &(idx, side) in marks.iter() {
            let bp = tr.road.pts[idx] + tr.road.right[idx] * (side as f32 * (h + 3.0));
            props.push(prop("pillar", v3(bp.x, 0.0, bp.z), tr.road.tan[idx], v3(1.0, 1.0, 1.0), [1.0; 3]));
        }
    }

    // стартовая арка
    let tan0 = tr.road.tan[0];
    props.push(prop("arch", tr.road.pts[0], tan0, v3((h + 1.5) / 14.0, 1.0, 1.0), [1.0; 3]));

    // фонари
    for l in lamps.iter() {
        let r = tr.road.right[l.idx];
        let sd = if (l.pos - tr.road.pts[l.idx]).dot(r) > 0.0 { 1.0 } else { -1.0 };
        // столб стоит чуть дальше от дороги, чем головка
        props.push(prop("lamp", v3(l.pos.x + r.x * sd, 0.0, l.pos.z + r.z * sd), r * -sd, v3(1.0, 1.0, 1.0), [1.0; 3]));
    }

    let mut obstacles: Vec<(f32, f32)> = tr.road.xz.clone();
    for sc in tr.shortcuts.iter() {
        obstacles.extend(sc.road.xz.iter().cloned());
    }
    let clear = |p: V3, need: f32| obstacles.iter().all(|&(x, z)| (x - p.x) * (x - p.x) + (z - p.z) * (z - p.z) >= need * need);

    // деревья вдоль дороги
    let mut rng = Rng::new(31 + spec.seed);
    for i in (3..m).step_by(5) {
        for &sd in [-1.0f32, 1.0].iter() {
            let pos = tr.road.pts[i] + tr.road.right[i] * (sd * (h + rng.range(4.5, 13.0)));
            if rng.chance(0.55) && clear(pos, h + 3.5) {
                let k = rng.range(0.8, 1.25);
                let name = if rng.chance(0.5) { "tree0" } else { "tree1" };
                let dir = v3(rng.range(-1.0, 1.0), 0.0, rng.range(-1.0, 1.0));
                props.push(prop(name, pos, dir, v3(k, k, k), [1.0; 3]));
            }
        }
    }

    // город: шесть типов башен разной высоты, слегка растянутых под участок
    const TOWERS: [(&str, f32); 6] = [("tower0", 30.0), ("tower1", 45.0), ("tower2", 60.0), ("tower3", 75.0), ("tower4", 95.0), ("tower5", 115.0)];
    let mut rng = Rng::new(7 + spec.seed);
    let mut placed = 0usize;
    for _ in 0..800 {
        if placed >= spec.buildings {
            break;
        }
        let i = rng.int(0, m as i32) as usize;
        let sd = if rng.chance(0.5) { 1.0f32 } else { -1.0f32 };
        let dist = h + rng.range(22.0, 100.0);
        let pos = tr.road.pts[i] + tr.road.right[i] * (sd * dist);
        let w = rng.range(14.0, 34.0);
        let d = rng.range(14.0, 34.0);
        let bh: f32 = rng.range(25.0, 120.0);
        if !clear(pos, h + 14.0 + w.max(d) * 0.6) {
            continue;
        }
        let tint = spec.tints[rng.int(0, spec.tints.len() as i32) as usize];
        let (name, th) = TOWERS.iter().cloned().min_by(|a, b| (a.1 - bh).abs().total_cmp(&(b.1 - bh).abs())).unwrap_or(TOWERS[0]);
        let dir = if rng.chance(0.5) { v3(0.0, 0.0, 1.0) } else { v3(0.0, 0.0, -1.0) };
        props.push(prop(name, v3(pos.x, 0.0, pos.z), dir, v3(w / 20.0, bh / th, d / 20.0), tint));
        placed += 1;
    }

    WorldMesh { road: road_cb.finish(), props, lamps }
}
