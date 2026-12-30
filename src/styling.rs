#![cfg_attr(not(test), allow(dead_code))]
//! Внешность конкретных моделей: фары, фонари, решётки, воздухозаборники, крылья.
//!
//! Все накладные детали проецируются на поверхность кузова (`Skin`), поэтому
//! они повторяют её изгиб: не тонут в бампере и не висят в воздухе.
//! Эмблемы намеренно условные (без настоящих логотипов).
use crate::carmodels::{interp, Builder, CarSpec, Model, Poly, PV, DARK, GLASS};
use crate::light::Mat;
use crate::math::*;
use std::f32::consts::PI;

const BLACK: Rgb = [0.015, 0.017, 0.022];
const HOUSING: Rgb = [0.09, 0.10, 0.12];
const CHROME: Rgb = [0.52, 0.54, 0.57];
const LENS: Rgb = [0.62, 0.72, 0.84];
const WHITE: Rgb = [1.0, 0.97, 0.84];
const AMBER: Rgb = [0.95, 0.48, 0.06];
const RED: Rgb = [0.80, 0.025, 0.045];
const RED_HOT: Rgb = [1.0, 0.14, 0.08];
const RED_DIM: Rgb = [0.30, 0.02, 0.035];
const PLATE: Rgb = [0.86, 0.88, 0.84];

/// Шаг разбиения накладок: меньше - точнее повторяют кузов, но больше вершин.
const CELL: f32 = 0.05;

/// Проекция: (a, b) = (x, y) спереди и сзади, (x, z) сверху, (z, y) сбоку.
#[derive(Clone, Copy)]
enum Face {
    Front,
    Rear,
    Top,
    Side(f32),
}

struct Skin<'a> {
    st: &'a [[f32; 6]],
}

impl Skin<'_> {
    /// Станция кузова в точке z: [z, yb, ym, yt, w, wt].
    fn at(&self, z: f32) -> [f32; 6] {
        let mut r = [z, 0.0, 0.0, 0.0, 0.0, 0.0];
        for (k, v) in r.iter_mut().enumerate().skip(1) {
            *v = interp(self.st, z, k);
        }
        r
    }

    fn zf(&self) -> f32 {
        self.st[0][0]
    }
    fn zr(&self) -> f32 {
        self.st[self.st.len() - 1][0]
    }

    /// Ломаная правой половины сечения от борта к крыше (как в `body_ring`).
    fn profile(r: &[f32; 6]) -> [(f32, f32); 5] {
        let (ym, yt, w, wt) = (r[2], r[3], r[4], r[5]);
        let mut p = [(w, ym); 5];
        for (k, q) in p.iter_mut().enumerate() {
            let a = (22.5 * k as f32).to_radians();
            *q = (wt + (w - wt) * a.cos(), ym + (yt - ym) * a.sin());
        }
        p
    }

    /// Полуширина кузова на высоте y.
    fn half_width(r: &[f32; 6], y: f32) -> f32 {
        let p = Self::profile(r);
        if y <= p[0].1 {
            return p[0].0;
        }
        for s in p.windows(2) {
            if y <= s[1].1 {
                let t = (y - s[0].1) / (s[1].1 - s[0].1).max(1e-5);
                return lerpf(s[0].0, s[1].0, t);
            }
        }
        p[4].0
    }

    /// Высота верхней поверхности при боковом смещении x.
    fn top(r: &[f32; 6], x: f32) -> f32 {
        let p = Self::profile(r);
        let x = x.abs();
        if x <= p[4].0 {
            return p[4].1;
        }
        for s in p.windows(2) {
            if x >= s[1].0 {
                let t = (s[0].0 - x) / (s[0].0 - s[1].0).max(1e-5);
                return lerpf(s[0].1, s[1].1, t.clamp(0.0, 1.0));
            }
        }
        p[0].1
    }

    /// z, где луч спереди (dir = 1) или сзади (dir = -1) встречает кузов.
    fn end_z(&self, x: f32, y: f32, dir: f32) -> f32 {
        let inside = |z: f32| {
            let r = self.at(z);
            y >= r[1] && y <= r[3] && x.abs() <= Self::half_width(&r, y)
        };
        let n = self.st.len();
        let mut prev = if dir > 0.0 { self.zf() } else { self.zr() };
        for k in 0..n {
            let z = self.st[if dir > 0.0 { k } else { n - 1 - k }][0];
            if inside(z) {
                let (mut out, mut inn) = (prev, z);
                for _ in 0..12 {
                    let m = (out + inn) * 0.5;
                    if inside(m) {
                        inn = m;
                    } else {
                        out = m;
                    }
                }
                return inn;
            }
            prev = z;
        }
        // мимо кузова (край накладки): берём ближайшую крайнюю станцию по ширине
        self.st
            .iter()
            .max_by(|a, b| {
                let score = |r: &[f32; 6]| {
                    let yy = y.clamp(r[1], r[3]);
                    Self::half_width(r, yy).min(x.abs()) - (yy - y).abs() + dir * r[0] * 0.001
                };
                score(a).partial_cmp(&score(b)).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|r| r[0])
            .unwrap_or(0.0)
    }

    fn surface(&self, f: Face, a: f32, b: f32) -> V3 {
        match f {
            Face::Front => v3(a, b, self.end_z(a, b, 1.0)),
            Face::Rear => v3(a, b, self.end_z(a, b, -1.0)),
            Face::Top => v3(a, Self::top(&self.at(b), a), b),
            Face::Side(s) => {
                let r = self.at(a);
                let y = b.clamp(r[1], r[3] - 0.004);
                v3(s * Self::half_width(&r, y), y, a)
            }
        }
    }

    /// Точка накладки и нормаль. `lift` - высота над кузовом.
    fn point(&self, f: Face, a: f32, b: f32, lift: f32) -> (V3, V3) {
        let p = self.surface(f, a, b);
        let e = 0.03;
        let da = self.surface(f, a + e, b) - self.surface(f, a - e, b);
        let db = self.surface(f, a, b + e) - self.surface(f, a, b - e);
        let out = match f {
            Face::Front => v3(0.0, 0.0, 1.0),
            Face::Rear => v3(0.0, 0.0, -1.0),
            Face::Top => v3(0.0, 1.0, 0.0),
            Face::Side(s) => v3(s, 0.0, 0.0),
        };
        let mut n = da.cross(db).norm();
        if n.dot(out) < 0.0 {
            n = -n;
        }
        if n.dot(out) < 0.2 {
            n = (n + out).norm();
        }
        (p + out * lift, n)
    }
}

struct Kit<'a> {
    b: &'a mut Builder,
    skin: Skin<'a>,
    s: &'a CarSpec,
    rgb: Rgb,
}

type P2 = (f32, f32);

impl Kit<'_> {
    /// Четырёхугольная накладка (углы по кругу), повторяющая кузов.
    fn patch(&mut self, f: Face, q: [P2; 4], layer: u8, c: Rgb, m: Mat) {
        let len = |a: P2, b: P2| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
        let nu = ((len(q[0], q[1]).max(len(q[3], q[2])) / CELL).ceil() as usize).clamp(1, 12);
        let nv = ((len(q[0], q[3]).max(len(q[1], q[2])) / CELL).ceil() as usize).clamp(1, 6);
        let lift = 0.006 + 0.004 * layer as f32;
        let mut grid: Vec<PV> = Vec::with_capacity((nu + 1) * (nv + 1));
        for j in 0..=nv {
            let v = j as f32 / nv as f32;
            for i in 0..=nu {
                let u = i as f32 / nu as f32;
                let a = lerpf(lerpf(q[0].0, q[1].0, u), lerpf(q[3].0, q[2].0, u), v);
                let b = lerpf(lerpf(q[0].1, q[1].1, u), lerpf(q[3].1, q[2].1, u), v);
                let (p, n) = self.skin.point(f, a, b, lift);
                grid.push(PV { p, n, c, m });
            }
        }
        for j in 0..nv {
            for i in 0..nu {
                let k = j * (nu + 1) + i;
                self.b.polys.push(Poly { v: vec![grid[k], grid[k + 1], grid[k + nu + 2], grid[k + nu + 1]] });
            }
        }
    }

    fn rect(&mut self, f: Face, (a, b): P2, (w, h): P2, layer: u8, c: Rgb, m: Mat) {
        let (x, y) = (w * 0.5, h * 0.5);
        self.patch(f, [(a - x, b - y), (a + x, b - y), (a + x, b + y), (a - x, b + y)], layer, c, m);
    }

    /// Накладка и её зеркальная копия (только для Front/Rear/Top: a = x).
    fn pair(&mut self, f: Face, q: [P2; 4], layer: u8, c: Rgb, m: Mat) {
        self.patch(f, q, layer, c, m);
        self.patch(f, q.map(|(a, b)| (-a, b)), layer, c, m);
    }

    /// Эллипс из двух колец (центр и край).
    fn oval(&mut self, f: Face, (a, b): P2, (ra, rb): P2, layer: u8, c: Rgb, m: Mat) {
        let seg = if ra.max(rb) > 0.12 { 20 } else { 12 };
        let lift = 0.006 + 0.004 * layer as f32;
        let at = |skin: &Skin, k: usize, s: f32| {
            let t = 2.0 * PI * k as f32 / seg as f32;
            let (p, n) = skin.point(f, a + t.cos() * ra * s, b + t.sin() * rb * s, lift);
            PV { p, n, c, m }
        };
        let (mid, nm) = self.skin.point(f, a, b, lift);
        let centre = PV { p: mid, n: nm, c, m };
        for k in 0..seg {
            let (i0, i1) = (at(&self.skin, k, 0.55), at(&self.skin, k + 1, 0.55));
            let (o0, o1) = (at(&self.skin, k, 1.0), at(&self.skin, k + 1, 1.0));
            self.b.polys.push(Poly { v: vec![centre, i0, i1] });
            self.b.polys.push(Poly { v: vec![i0, o0, o1, i1] });
        }
    }

    /// Линия постоянной толщины (швы, рёбра решётки, молдинги).
    fn line(&mut self, f: Face, pts: &[P2], width: f32, layer: u8, c: Rgb, m: Mat) {
        for s in pts.windows(2) {
            let (dx, dy) = (s[1].0 - s[0].0, s[1].1 - s[0].1);
            let l = (dx * dx + dy * dy).sqrt().max(1e-5);
            let (nx, ny) = (-dy / l * width * 0.5, dx / l * width * 0.5);
            self.patch(
                f,
                [(s[0].0 + nx, s[0].1 + ny), (s[1].0 + nx, s[1].1 + ny), (s[1].0 - nx, s[1].1 - ny), (s[0].0 - nx, s[0].1 - ny)],
                layer,
                c,
                m,
            );
        }
    }

    // ---------------- типовые узлы ----------------

    /// Линза-проектор: хромовое кольцо, стекло и светящаяся точка.
    fn projector(&mut self, f: Face, c: P2, r: f32) {
        self.oval(f, c, (r, r), 2, CHROME, Mat::Rim);
        self.oval(f, c, (r * 0.74, r * 0.74), 3, LENS, Mat::Glass);
        self.oval(f, c, (r * 0.45, r * 0.45), 4, WHITE, Mat::Emissive);
    }

    /// Круглый задний фонарь.
    fn round_lamp(&mut self, c: P2, r: f32) {
        self.oval(Face::Rear, c, (r, r), 2, CHROME, Mat::Rim);
        self.oval(Face::Rear, c, (r * 0.86, r * 0.86), 3, RED, Mat::Emissive);
        self.oval(Face::Rear, c, (r * 0.42, r * 0.42), 4, RED_HOT, Mat::Emissive);
    }

    /// Ячеистая решётка внутри прямоугольника/трапеции.
    fn mesh_grille(&mut self, f: Face, y0: f32, y1: f32, w0: f32, w1: f32, rows: usize, cols: usize) {
        self.patch(f, [(-w0, y0), (w0, y0), (w1, y1), (-w1, y1)], 0, BLACK, Mat::Plastic);
        for k in 1..=rows {
            let t = k as f32 / (rows + 1) as f32;
            let (y, w) = (lerpf(y0, y1, t), lerpf(w0, w1, t) * 0.95);
            self.line(f, &[(-w, y), (w, y)], 0.008, 1, HOUSING, Mat::Plastic);
        }
        for k in 0..cols {
            let t = (k as f32 + 0.5) / cols as f32 * 2.0 - 1.0;
            self.line(f, &[(t * w0 * 0.95, y0 + 0.01), (t * w1 * 0.95, y1 - 0.01)], 0.008, 1, HOUSING, Mat::Plastic);
        }
    }

    fn plate(&mut self, f: Face, y: f32) {
        self.rect(f, (0.0, y), (0.50, 0.13), 3, BLACK, Mat::Plastic);
        self.rect(f, (0.0, y), (0.46, 0.095), 4, PLATE, Mat::Plastic);
        for k in 0..6 {
            let x = -0.16 + 0.064 * k as f32;
            self.rect(f, (x, y), (0.032, 0.055), 5, BLACK, Mat::Plastic);
        }
    }

    fn badge(&mut self, f: Face, c: P2) {
        self.oval(f, c, (0.045, 0.038), 4, CHROME, Mat::Rim);
        self.oval(f, c, (0.028, 0.022), 5, HOUSING, Mat::Plastic);
    }

    /// Выхлоп: труба-цилиндр с тёмным отверстием.
    fn exhaust(&mut self, x: f32, y: f32, r: f32) {
        let z0 = self.skin.end_z(x, y.max(self.skin.at(self.skin.zr())[1] + 0.02), -1.0) + 0.06;
        let z1 = z0 - 0.16;
        let ring = |z: f32, rr: f32| -> Vec<V3> {
            (0..12)
                .map(|k| {
                    let a = 2.0 * PI * k as f32 / 12.0;
                    v3(x + a.cos() * rr, y + a.sin() * rr, z)
                })
                .collect()
        };
        let (a, b) = (ring(z0, r), ring(z1, r));
        for k in 0..12 {
            let j = (k + 1) % 12;
            self.b.flat(&[a[k], a[j], b[j], b[k]], CHROME, Mat::Rim, Some(v3(x, y, (z0 + z1) * 0.5)));
        }
        self.b.flat(&b, CHROME, Mat::Rim, Some(v3(x, y, z0)));
        self.b.flat(&ring(z1 - 0.003, r * 0.72), BLACK, Mat::Plastic, Some(v3(x, y, z0)));
    }

    /// Крыло: профиль (z, y) по размаху, вогнутый или прямой.
    fn blade(&mut self, span: f32, z: f32, y: f32, chord: f32, thick: f32, tip_drop: f32, sweep: f32, c: Rgb, m: Mat) {
        let n = 10;
        let sect = |k: usize| -> [V3; 4] {
            let u = k as f32 / n as f32 * 2.0 - 1.0;
            let x = u * span * 0.5;
            let d = tip_drop * u.powi(6);
            let zz = z + sweep * u * u;
            [
                v3(x, y - d, zz + chord * 0.5),
                v3(x, y - d + thick, zz + chord * 0.1),
                v3(x, y - d + thick * 0.8, zz - chord * 0.5),
                v3(x, y - d - thick * 0.2, zz - chord * 0.3),
            ]
        };
        for k in 0..n {
            let (a, b) = (sect(k), sect(k + 1));
            let h = (a[0] + a[2] + b[0] + b[2]) * 0.25;
            for i in 0..4 {
                let j = (i + 1) % 4;
                self.b.flat(&[a[i], a[j], b[j], b[i]], c, m, Some(h));
            }
        }
        let (a, b) = (sect(0), sect(n));
        self.b.flat(&a, c, m, Some(v3(0.0, a[0].y, z)));
        self.b.flat(&b, c, m, Some(v3(0.0, b[0].y, z)));
    }

    /// Стойка крыла от багажника до плоскости.
    fn leg(&mut self, x: f32, z: f32, y1: f32, chord: f32, c: Rgb) {
        let y0 = Skin::top(&self.skin.at(z), x) - 0.01;
        let t = 0.02;
        let q = |dx: f32| [v3(x + dx, y0, z + chord * 0.5), v3(x + dx, y1, z + chord * 0.1), v3(x + dx, y1, z - chord * 0.35), v3(x + dx, y0, z - chord * 0.5)];
        let (a, b) = (q(-t), q(t));
        let h = v3(x, (y0 + y1) * 0.5, z);
        self.b.flat(&a, c, Mat::Paint, Some(h));
        self.b.flat(&b, c, Mat::Paint, Some(h));
        for i in 0..4 {
            let j = (i + 1) % 4;
            self.b.flat(&[a[i], a[j], b[j], b[i]], c, Mat::Paint, Some(h));
        }
    }

    /// Зеркало: обтекаемый корпус на ножке.
    fn mirror(&mut self, sx: f32) {
        let (mz, my) = (self.s.mirror[0], self.s.mirror[1]);
        let x0 = interp(self.skin.st, mz, 5) - 0.02;
        let y = my.max(interp(self.skin.st, mz, 3) + 0.07);
        let ring = |x: f32, hz: f32, hy: f32, z: f32| -> Vec<V3> {
            (0..10)
                .map(|k| {
                    let a = 2.0 * PI * k as f32 / 10.0;
                    let sq = |v: f32| v.signum() * v.abs().powf(0.7);
                    v3(sx * x, y + sq(a.sin()) * hy, z + sq(a.cos()) * hz)
                })
                .collect()
        };
        let rings = [ring(x0 + 0.08, 0.055, 0.045, mz), ring(x0 + 0.17, 0.085, 0.066, mz - 0.01), ring(x0 + 0.24, 0.05, 0.048, mz - 0.03)];
        for w in rings.windows(2) {
            let hint = v3(sx * (x0 + 0.16), y, mz);
            for k in 0..10 {
                let j = (k + 1) % 10;
                self.b.flat(&[w[0][k], w[0][j], w[1][j], w[1][k]], self.rgb, Mat::Paint, Some(hint));
            }
        }
        self.b.flat(&rings[0], self.rgb, Mat::Paint, Some(v3(sx * (x0 + 0.2), y, mz)));
        self.b.flat(&rings[2], self.rgb, Mat::Paint, Some(v3(sx * x0, y, mz)));
        self.b.boxed(v3(sx * (x0 + 0.165), y, mz - 0.095), v3(0.11, 0.08, 0.008), LENS, Mat::Glass);
        self.b.boxed(v3(sx * (x0 + 0.045), y - 0.035, mz), v3(0.10, 0.028, 0.055), BLACK, Mat::Plastic);
    }

    /// Общие боковые детали: арки, двери, ручки, пороги, зеркала.
    fn sides(&mut self, doors: &[f32], handles: &[f32]) {
        let (r, wb) = (self.s.r, self.s.wb);
        for &sx in &[-1.0_f32, 1.0] {
            let f = Face::Side(sx);
            for &zc in &[wb * 0.5, -wb * 0.5] {
                // расширитель арки повторяет колесо
                let arc: Vec<P2> = (0..=10)
                    .map(|k| {
                        let a = PI * (-0.08 + 1.16 * k as f32 / 10.0);
                        (zc + (r + 0.10) * a.cos(), r + (r + 0.09) * a.sin())
                    })
                    .collect();
                self.line(f, &arc, 0.05, 2, [self.rgb[0] * 0.8, self.rgb[1] * 0.8, self.rgb[2] * 0.8], Mat::Paint);
            }
            for &z in doors {
                let r0 = self.skin.at(z);
                self.line(f, &[(z, r0[1] + 0.13), (z, r0[3] - 0.03)], 0.012, 1, BLACK, Mat::Plastic);
            }
            for &z in handles {
                let y = self.skin.at(z)[2] + 0.05;
                self.rect(f, (z, y), (0.16, 0.042), 2, CHROME, Mat::Rim);
                self.rect(f, (z, y), (0.11, 0.018), 3, BLACK, Mat::Plastic);
            }
            let (z0, z1) = (wb * 0.5 - r - 0.12, -wb * 0.5 + r + 0.12);
            let yb = self.skin.at(0.0)[1];
            self.patch(f, [(z1, yb + 0.02), (z0, yb + 0.02), (z0, yb + 0.13), (z1, yb + 0.13)], 1, BLACK, Mat::Plastic);
            self.mirror(sx);
        }
    }

    fn wipers(&mut self) {
        let z = self.s.cabin[0][0] + 0.06;
        for &x in &[-0.30_f32, 0.22] {
            self.line(Face::Top, &[(x - 0.18, z - 0.02), (x + 0.24, z + 0.05)], 0.022, 3, BLACK, Mat::Plastic);
        }
    }

    /// Капотные швы.
    fn hood_seams(&mut self, x: f32, z0: f32) {
        let z1 = self.s.cabin[0][0] + 0.12;
        for &sx in &[-1.0_f32, 1.0] {
            self.line(Face::Top, &[(sx * x * 0.86, z0), (sx * x, (z0 + z1) * 0.5), (sx * x, z1)], 0.010, 1, BLACK, Mat::Plastic);
        }
    }

    /// Вентиляционная щель на капоте: тёмная трапеция с рёбрами.
    fn hood_vent(&mut self, x: f32, z: f32, w: f32, l: f32, slats: usize) {
        self.patch(Face::Top, [(x - w * 0.5, z - l * 0.5), (x + w * 0.5, z - l * 0.5), (x + w * 0.4, z + l * 0.5), (x - w * 0.4, z + l * 0.5)], 1, BLACK, Mat::Plastic);
        for k in 0..slats {
            let zz = z - l * 0.5 + l * (k as f32 + 0.5) / slats as f32;
            self.line(Face::Top, &[(x - w * 0.36, zz), (x + w * 0.36, zz)], 0.016, 2, HOUSING, Mat::Plastic);
        }
    }

    fn splitter(&mut self, w: f32, c: Rgb) {
        let r = self.skin.at(self.skin.zf() - 0.12);
        self.blade(w * 2.0, self.skin.zf() - 0.09, r[1] + 0.005, 0.26, 0.025, 0.0, -0.14, c, Mat::Plastic);
    }

    fn diffuser(&mut self, w: f32, fins: usize) {
        let y = self.skin.at(self.skin.zr())[1];
        self.patch(Face::Rear, [(-w * 0.8, y - 0.03), (w * 0.8, y - 0.03), (w, y + 0.07), (-w, y + 0.07)], 1, BLACK, Mat::Plastic);
        for k in 0..fins {
            let x = (k as f32 / (fins - 1) as f32 * 2.0 - 1.0) * w * 0.55;
            self.line(Face::Rear, &[(x, y - 0.03), (x, y + 0.06)], 0.022, 2, HOUSING, Mat::Plastic);
        }
    }
}

// ----------------------------- модели -----------------------------

fn focus(k: &mut Kit) {
    use Face::*;
    let zf = k.skin.zf();
    // свептые назад фары-"миндалины"
    k.pair(Front, [(0.34, 0.56), (0.76, 0.58), (0.80, 0.76), (0.54, 0.68)], 1, LENS, Mat::Glass);
    for &sx in &[-1.0_f32, 1.0] {
        k.projector(Front, (sx * 0.52, 0.615), 0.045);
        k.projector(Front, (sx * 0.67, 0.64), 0.040);
    }
    k.pair(Front, [(0.70, 0.66), (0.76, 0.67), (0.78, 0.73), (0.73, 0.71)], 3, AMBER, Mat::Emissive);
    // узкая верхняя и большая трапециевидная нижняя решётки
    k.mesh_grille(Front, 0.53, 0.61, 0.24, 0.30, 2, 5);
    k.badge(Front, (0.0, 0.655));
    k.mesh_grille(Front, 0.30, 0.46, 0.50, 0.34, 3, 7);
    k.pair(Front, [(0.58, 0.32), (0.76, 0.34), (0.72, 0.44), (0.60, 0.43)], 1, BLACK, Mat::Plastic);
    k.plate(Front, 0.485);
    k.hood_seams(0.56, zf - 0.25);
    // высокие вертикальные фонари по краям пятой двери
    k.pair(Rear, [(0.54, 0.62), (0.74, 0.62), (0.72, 0.90), (0.60, 0.90)], 1, RED, Mat::Emissive);
    k.pair(Rear, [(0.57, 0.70), (0.72, 0.70), (0.71, 0.75), (0.58, 0.75)], 3, PLATE, Mat::Emissive);
    k.line(Rear, &[(-0.50, 0.55), (-0.52, 0.88)], 0.012, 2, BLACK, Mat::Plastic);
    k.line(Rear, &[(0.50, 0.55), (0.52, 0.88)], 0.012, 2, BLACK, Mat::Plastic);
    k.line(Rear, &[(-0.50, 0.55), (0.50, 0.55)], 0.012, 2, BLACK, Mat::Plastic);
    k.rect(Rear, (0.0, 0.82), (0.36, 0.028), 2, CHROME, Mat::Rim);
    k.badge(Rear, (0.0, 0.75));
    k.plate(Rear, 0.65);
    k.rect(Rear, (0.0, 0.40), (1.30, 0.15), 1, HOUSING, Mat::Plastic);
    k.exhaust(0.50, 0.28, 0.045);
    // стоп-сигнал и козырёк на кромке крыши
    k.blade(1.20, -1.68, 1.475, 0.22, 0.03, 0.03, 0.0, k.rgb, Mat::Paint);
    k.b.boxed(v3(0.0, 1.475, -1.80), v3(0.24, 0.022, 0.02), RED_HOT, Mat::Emissive);
    k.sides(&[0.82, -0.30, -1.22], &[0.02, -0.98]);
}

fn cobalt(k: &mut Kit) {
    use Face::*;
    let zf = k.skin.zf();
    k.pair(Front, [(0.36, 0.56), (0.72, 0.58), (0.76, 0.72), (0.40, 0.66)], 1, LENS, Mat::Glass);
    for &sx in &[-1.0_f32, 1.0] {
        k.projector(Front, (sx * 0.50, 0.625), 0.048);
        k.projector(Front, (sx * 0.64, 0.645), 0.036);
    }
    // двухъярусная решётка с перемычкой в цвет кузова
    k.mesh_grille(Front, 0.54, 0.61, 0.28, 0.30, 2, 6);
    k.rect(Front, (0.0, 0.515), (0.66, 0.045), 2, k.rgb, Mat::Paint);
    k.badge(Front, (0.0, 0.515));
    k.mesh_grille(Front, 0.30, 0.48, 0.44, 0.32, 3, 6);
    // круглые противотуманки
    for &sx in &[-1.0_f32, 1.0] {
        k.oval(Front, (sx * 0.60, 0.38), (0.085, 0.06), 1, BLACK, Mat::Plastic);
        k.projector(Front, (sx * 0.60, 0.38), 0.038);
    }
    k.plate(Front, 0.40);
    k.splitter(0.66, BLACK);
    k.hood_seams(0.50, zf - 0.28);
    k.hood_vent(0.0, 1.35, 0.20, 0.30, 3);
    // пара круглых фонарей с каждой стороны
    for &sx in &[-1.0_f32, 1.0] {
        k.round_lamp((sx * 0.62, 0.80), 0.095);
        k.round_lamp((sx * 0.43, 0.78), 0.068);
    }
    k.line(Rear, &[(-0.70, 0.92), (0.70, 0.92)], 0.012, 2, BLACK, Mat::Plastic);
    k.badge(Rear, (0.0, 0.80));
    k.plate(Rear, 0.63);
    k.diffuser(0.60, 4);
    k.exhaust(0.48, 0.30, 0.065);
    k.sides(&[0.78, -0.62], &[-0.46]);
}

fn gt3000(k: &mut Kit) {
    use Face::*;
    let zf = k.skin.zf();
    // два проектора под плоской крышкой
    k.pair(Front, [(0.38, 0.51), (0.76, 0.52), (0.80, 0.64), (0.46, 0.62)], 1, LENS, Mat::Glass);
    for &sx in &[-1.0_f32, 1.0] {
        k.projector(Front, (sx * 0.53, 0.56), 0.042);
        k.projector(Front, (sx * 0.67, 0.57), 0.042);
    }
    k.badge(Front, (0.0, 0.57));
    k.mesh_grille(Front, 0.29, 0.44, 0.50, 0.40, 2, 4);
    k.pair(Front, [(0.58, 0.32), (0.80, 0.33), (0.78, 0.43), (0.56, 0.42)], 1, BLACK, Mat::Plastic);
    k.pair(Front, [(0.60, 0.455), (0.80, 0.465), (0.80, 0.49), (0.60, 0.48)], 1, AMBER, Mat::Emissive);
    k.splitter(0.72, k.rgb);
    k.hood_seams(0.58, zf - 0.22);
    // характерные "пузыри" над стойками и продольный воздухозаборник
    for &sx in &[-1.0_f32, 1.0] {
        k.oval(Top, (sx * 0.50, 0.95), (0.09, 0.22), 1, [k.rgb[0] * 0.75, k.rgb[1] * 0.75, k.rgb[2] * 0.75], Mat::Paint);
        let f = Side(sx);
        // рёбра-"жабры" в двери и заборник перед задним колесом
        for i in 0..3 {
            let y = 0.46 + 0.085 * i as f32;
            k.line(f, &[(-0.20, y), (-0.66, y + 0.02)], 0.035, 1, BLACK, Mat::Plastic);
        }
        k.patch(f, [(-0.66, 0.68), (-0.90, 0.72), (-0.92, 0.84), (-0.72, 0.82)], 1, BLACK, Mat::Plastic);
        k.patch(f, [(0.56, 0.44), (0.76, 0.46), (0.70, 0.60), (0.58, 0.60)], 1, BLACK, Mat::Plastic);
    }
    // сплошная полоса фонарей во всю корму
    k.rect(Rear, (0.0, 0.79), (1.56, 0.17), 1, RED_DIM, Mat::Plastic);
    k.pair(Rear, [(0.40, 0.73), (0.74, 0.73), (0.74, 0.85), (0.40, 0.85)], 2, RED, Mat::Emissive);
    for i in 0..3 {
        let x = 0.47 + 0.10 * i as f32;
        k.line(Rear, &[(x, 0.73), (x, 0.85)], 0.010, 3, RED_DIM, Mat::Plastic);
        k.line(Rear, &[(-x, 0.73), (-x, 0.85)], 0.010, 3, RED_DIM, Mat::Plastic);
    }
    k.rect(Rear, (0.0, 0.79), (0.36, 0.05), 3, CHROME, Mat::Rim);
    k.plate(Rear, 0.57);
    k.diffuser(0.66, 3);
    for &x in &[-0.60_f32, -0.44, 0.44, 0.60] {
        k.exhaust(x, 0.28, 0.055);
    }
    k.sides(&[0.72, -0.70], &[-0.52]);
}

fn evo9(k: &mut Kit) {
    use Face::*;
    let zf = k.skin.zf();
    k.pair(Front, [(0.40, 0.58), (0.74, 0.59), (0.76, 0.76), (0.44, 0.70)], 1, LENS, Mat::Glass);
    for &sx in &[-1.0_f32, 1.0] {
        k.projector(Front, (sx * 0.52, 0.645), 0.050);
        k.projector(Front, (sx * 0.66, 0.665), 0.042);
    }
    // большая "пасть": верхняя щель, крупный интеркулер и боковые воздуховоды
    k.mesh_grille(Front, 0.57, 0.63, 0.28, 0.34, 1, 6);
    k.mesh_grille(Front, 0.27, 0.52, 0.46, 0.34, 4, 9);
    k.rect(Front, (0.0, 0.37), (0.66, 0.13), 2, [0.30, 0.31, 0.34], Mat::Rim);
    for i in 0..9 {
        let x = -0.28 + 0.07 * i as f32;
        k.line(Front, &[(x, 0.31), (x, 0.43)], 0.012, 3, HOUSING, Mat::Plastic);
    }
    k.pair(Front, [(0.54, 0.30), (0.76, 0.32), (0.74, 0.50), (0.48, 0.48)], 1, BLACK, Mat::Plastic);
    k.badge(Front, (0.0, 0.665));
    k.plate(Front, 0.515);
    k.splitter(0.74, BLACK);
    k.hood_seams(0.54, zf - 0.26);
    // центральный вытяжной вент капота и боковые жабры
    k.hood_vent(0.0, 1.42, 0.52, 0.30, 4);
    k.hood_vent(-0.48, 1.30, 0.14, 0.22, 2);
    k.hood_vent(0.48, 1.30, 0.14, 0.22, 2);
    // прозрачные блоки с красными "таблетками"
    k.pair(Rear, [(0.44, 0.72), (0.76, 0.72), (0.76, 0.91), (0.46, 0.91)], 1, CHROME, Mat::Rim);
    for &sx in &[-1.0_f32, 1.0] {
        k.round_lamp((sx * 0.68, 0.815), 0.075);
        k.round_lamp((sx * 0.53, 0.815), 0.062);
    }
    k.badge(Rear, (0.0, 0.82));
    k.plate(Rear, 0.66);
    k.diffuser(0.66, 5);
    k.exhaust(0.52, 0.31, 0.075);
    // вортекс-генераторы на крыше и брызговики
    for i in 0..9 {
        let x = -0.48 + 0.12 * i as f32;
        k.b.boxed(v3(x, 1.462, -1.02), v3(0.025, 0.05, 0.09), DARK, Mat::Plastic);
    }
    for &sx in &[-1.0_f32, 1.0] {
        k.b.boxed(v3(sx * 0.80, 0.24, -1.74), v3(0.16, 0.20, 0.025), RED_DIM, Mat::Plastic);
    }
    k.sides(&[0.86, -0.18, -1.14], &[0.04, -0.88]);
}

fn z350(k: &mut Kit) {
    use Face::*;
    let zf = k.skin.zf();
    // вытянутые назад треугольные фары
    k.pair(Front, [(0.46, 0.54), (0.66, 0.52), (0.82, 0.80), (0.64, 0.74)], 1, LENS, Mat::Glass);
    for &sx in &[-1.0_f32, 1.0] {
        k.projector(Front, (sx * 0.62, 0.595), 0.052);
        k.projector(Front, (sx * 0.70, 0.69), 0.040);
    }
    k.pair(Front, [(0.50, 0.545), (0.55, 0.545), (0.73, 0.75), (0.69, 0.745)], 5, WHITE, Mat::Emissive);
    // небольшой овальный воздухозаборник
    k.oval(Front, (0.0, 0.40), (0.42, 0.115), 1, BLACK, Mat::Plastic);
    for &y in &[0.36_f32, 0.40, 0.44] {
        k.line(Front, &[(-0.34, y), (0.34, y)], 0.010, 2, HOUSING, Mat::Plastic);
    }
    k.pair(Front, [(0.54, 0.31), (0.74, 0.34), (0.76, 0.46), (0.62, 0.43)], 1, BLACK, Mat::Plastic);
    k.badge(Front, (0.0, 0.575));
    k.plate(Front, 0.36);
    k.splitter(0.70, k.rgb);
    k.hood_seams(0.52, zf - 0.28);
    k.line(Top, &[(-0.20, 0.90), (-0.12, zf - 0.40), (0.12, zf - 0.40), (0.20, 0.90)], 0.010, 1, BLACK, Mat::Plastic);
    // фонари-"бумеранги"
    k.pair(Rear, [(0.42, 0.74), (0.66, 0.78), (0.68, 0.90), (0.48, 0.84)], 1, RED, Mat::Emissive);
    k.pair(Rear, [(0.66, 0.78), (0.78, 0.72), (0.76, 0.94), (0.68, 0.90)], 1, RED, Mat::Emissive);
    for &sx in &[-1.0_f32, 1.0] {
        k.line(Rear, &[(sx * 0.48, 0.80), (sx * 0.66, 0.85), (sx * 0.73, 0.79)], 0.022, 3, RED_HOT, Mat::Emissive);
        // вертикальные "мечи"-ручки и боковые жабры крыла
        let f = Side(sx);
        k.line(f, &[(-0.66, 0.70), (-0.62, 0.93)], 0.042, 2, CHROME, Mat::Rim);
        k.patch(f, [(0.80, 0.66), (0.96, 0.67), (0.95, 0.73), (0.80, 0.74)], 2, CHROME, Mat::Rim);
        k.line(f, &[(0.82, 0.70), (0.93, 0.70)], 0.016, 3, BLACK, Mat::Plastic);
    }
    k.badge(Rear, (0.0, 0.84));
    k.plate(Rear, 0.64);
    k.diffuser(0.68, 4);
    k.exhaust(-0.56, 0.30, 0.072);
    k.exhaust(0.56, 0.30, 0.072);
    k.sides(&[0.76, -0.60], &[]);
}

fn rx7(k: &mut Kit) {
    use Face::*;
    let zf = k.skin.zf();
    // крышки подъёмных фар заподлицо с капотом
    for &sx in &[-1.0_f32, 1.0] {
        let (x0, x1) = (sx * 0.36, sx * 0.68);
        k.line(Top, &[(x0, zf - 0.62), (x1, zf - 0.62), (x1, zf - 0.30), (x0, zf - 0.30), (x0, zf - 0.62)], 0.014, 2, BLACK, Mat::Plastic);
    }
    // узкие габаритные блоки в бампере
    k.pair(Front, [(0.40, 0.45), (0.74, 0.49), (0.76, 0.56), (0.48, 0.53)], 1, LENS, Mat::Glass);
    for &sx in &[-1.0_f32, 1.0] {
        k.projector(Front, (sx * 0.56, 0.505), 0.030);
        k.oval(Front, (sx * 0.66, 0.515), (0.055, 0.020), 3, AMBER, Mat::Emissive);
        k.oval(Front, (sx * 0.64, 0.355), (0.10, 0.055), 1, BLACK, Mat::Plastic);
    }
    // большой овальный "рот"
    k.oval(Front, (0.0, 0.355), (0.40, 0.100), 1, BLACK, Mat::Plastic);
    k.line(Front, &[(-0.32, 0.355), (0.32, 0.355)], 0.014, 2, HOUSING, Mat::Plastic);
    k.badge(Front, (0.0, 0.52));
    k.splitter(0.66, k.rgb);
    // выпуклости "двойного пузыря" на крыше
    for &sx in &[-1.0_f32, 1.0] {
        let first = k.b.polys.len();
        k.blade(0.34, -0.55, 1.236, 0.70, 0.022, 0.015, 0.0, k.rgb, Mat::Paint);
        for v in k.b.polys[first..].iter_mut().flat_map(|p| p.v.iter_mut()) {
            v.p.x += sx * 0.30;
        }
        let f = Side(sx);
        k.patch(f, [(0.66, 0.52), (0.86, 0.54), (0.82, 0.66), (0.70, 0.66)], 2, BLACK, Mat::Plastic);
    }
    // овальная тёмная панель с тремя круглыми секциями
    k.oval(Rear, (0.0, 0.74), (0.76, 0.135), 1, BLACK, Mat::Plastic);
    for &sx in &[-1.0_f32, 1.0] {
        k.round_lamp((sx * 0.60, 0.74), 0.082);
        k.round_lamp((sx * 0.42, 0.74), 0.074);
        k.oval(Rear, (sx * 0.26, 0.74), (0.055, 0.055), 3, AMBER, Mat::Emissive);
    }
    k.badge(Rear, (0.0, 0.74));
    k.plate(Rear, 0.52);
    k.diffuser(0.62, 3);
    k.exhaust(-0.52, 0.30, 0.085);
    k.sides(&[0.62, -0.68], &[-0.52]);
}

fn supra(k: &mut Kit) {
    use Face::*;
    let zf = k.skin.zf();
    // крупные овальные фары с тремя линзами
    for &sx in &[-1.0_f32, 1.0] {
        k.oval(Front, (sx * 0.59, 0.645), (0.20, 0.095), 1, LENS, Mat::Glass);
        k.projector(Front, (sx * 0.50, 0.63), 0.050);
        k.projector(Front, (sx * 0.62, 0.66), 0.056);
        k.projector(Front, (sx * 0.73, 0.665), 0.034);
    }
    // широкий овальный заборник с интеркулером и боковые воздуховоды
    k.oval(Front, (0.0, 0.385), (0.46, 0.125), 1, BLACK, Mat::Plastic);
    k.rect(Front, (0.0, 0.37), (0.56, 0.11), 2, [0.28, 0.29, 0.32], Mat::Rim);
    for i in 0..8 {
        let x = -0.245 + 0.07 * i as f32;
        k.line(Front, &[(x, 0.32), (x, 0.42)], 0.012, 3, HOUSING, Mat::Plastic);
    }
    for &sx in &[-1.0_f32, 1.0] {
        k.oval(Front, (sx * 0.65, 0.38), (0.12, 0.085), 1, BLACK, Mat::Plastic);
        k.oval(Front, (sx * 0.65, 0.49), (0.10, 0.028), 1, AMBER, Mat::Emissive);
    }
    k.badge(Front, (0.0, 0.56));
    k.splitter(0.70, k.rgb);
    k.hood_seams(0.58, zf - 0.30);
    k.hood_vent(0.0, 1.55, 0.34, 0.20, 2);
    // по три круглых фонаря в тёмной капсуле
    for &sx in &[-1.0_f32, 1.0] {
        k.oval(Rear, (sx * 0.52, 0.80), (0.29, 0.105), 1, RED_DIM, Mat::Plastic);
        k.round_lamp((sx * 0.68, 0.80), 0.072);
        k.round_lamp((sx * 0.52, 0.80), 0.078);
        k.round_lamp((sx * 0.36, 0.80), 0.066);
        // большие боковые воздухозаборники перед задними колёсами
        let f = Side(sx);
        k.patch(f, [(-0.68, 0.50), (-0.82, 0.54), (-0.86, 0.80), (-0.74, 0.76)], 1, BLACK, Mat::Plastic);
    }
    k.badge(Rear, (0.0, 0.84));
    k.plate(Rear, 0.60);
    k.diffuser(0.66, 3);
    k.exhaust(-0.54, 0.30, 0.085);
    k.sides(&[0.74, -0.64], &[-0.50]);
}

fn r34(k: &mut Kit) {
    use Face::*;
    let zf = k.skin.zf();
    // узкие прямоугольные фары со скошенной кромкой
    k.pair(Front, [(0.38, 0.58), (0.76, 0.61), (0.78, 0.74), (0.38, 0.68)], 1, LENS, Mat::Glass);
    for &sx in &[-1.0_f32, 1.0] {
        k.projector(Front, (sx * 0.50, 0.635), 0.046);
        k.projector(Front, (sx * 0.65, 0.655), 0.046);
    }
    // решётка с хромированной перекладиной и эмблемой GT-R
    k.mesh_grille(Front, 0.55, 0.66, 0.30, 0.34, 2, 6);
    k.line(Front, &[(-0.30, 0.605), (0.30, 0.605)], 0.022, 2, CHROME, Mat::Rim);
    k.rect(Front, (0.0, 0.605), (0.13, 0.055), 4, CHROME, Mat::Rim);
    k.rect(Front, (0.022, 0.605), (0.05, 0.026), 5, RED, Mat::Paint);
    // огромный прямоугольный заборник бампера и боковые каналы
    k.mesh_grille(Front, 0.28, 0.48, 0.48, 0.44, 3, 8);
    k.pair(Front, [(0.58, 0.30), (0.80, 0.33), (0.78, 0.47), (0.56, 0.46)], 1, BLACK, Mat::Plastic);
    k.pair(Front, [(0.62, 0.52), (0.78, 0.53), (0.78, 0.56), (0.62, 0.55)], 1, AMBER, Mat::Emissive);
    k.plate(Front, 0.43);
    k.splitter(0.76, DARK);
    k.hood_seams(0.56, zf - 0.28);
    for &sx in &[-1.0_f32, 1.0] {
        k.hood_vent(sx * 0.38, 1.50, 0.18, 0.34, 3);
    }
    // по два круглых фонаря: большой снаружи
    for &sx in &[-1.0_f32, 1.0] {
        k.round_lamp((sx * 0.64, 0.82), 0.112);
        k.round_lamp((sx * 0.39, 0.81), 0.084);
    }
    k.line(Rear, &[(-0.74, 0.95), (0.74, 0.95)], 0.012, 2, BLACK, Mat::Plastic);
    k.rect(Rear, (0.0, 0.84), (0.13, 0.05), 4, CHROME, Mat::Rim);
    k.rect(Rear, (-0.022, 0.84), (0.05, 0.024), 5, RED, Mat::Paint);
    k.plate(Rear, 0.63);
    k.diffuser(0.72, 6);
    k.exhaust(-0.54, 0.31, 0.090);
    k.sides(&[0.80, -0.62], &[-0.46]);
}

fn sedan(k: &mut Kit) {
    use Face::*;
    k.pair(Front, [(0.40, 0.56), (0.74, 0.57), (0.76, 0.70), (0.42, 0.67)], 1, LENS, Mat::Glass);
    for &sx in &[-1.0_f32, 1.0] {
        k.projector(Front, (sx * 0.58, 0.62), 0.048);
    }
    k.mesh_grille(Front, 0.52, 0.66, 0.28, 0.34, 3, 0);
    k.badge(Front, (0.0, 0.59));
    k.mesh_grille(Front, 0.30, 0.42, 0.50, 0.44, 1, 3);
    k.plate(Front, 0.46);
    k.pair(Rear, [(0.42, 0.74), (0.76, 0.74), (0.76, 0.90), (0.42, 0.90)], 1, RED, Mat::Emissive);
    k.pair(Rear, [(0.44, 0.75), (0.54, 0.75), (0.54, 0.89), (0.44, 0.89)], 2, PLATE, Mat::Plastic);
    k.line(Rear, &[(-0.38, 0.91), (0.38, 0.91)], 0.022, 2, CHROME, Mat::Rim);
    k.plate(Rear, 0.70);
    k.rect(Rear, (0.0, 0.42), (1.36, 0.14), 1, HOUSING, Mat::Plastic);
    k.exhaust(0.50, 0.29, 0.045);
    k.sides(&[0.86, -0.18, -1.16], &[0.02, -0.90]);
}

fn hatchback(k: &mut Kit) {
    use Face::*;
    for &sx in &[-1.0_f32, 1.0] {
        k.oval(Front, (sx * 0.57, 0.62), (0.15, 0.075), 1, LENS, Mat::Glass);
        k.projector(Front, (sx * 0.57, 0.62), 0.052);
    }
    k.mesh_grille(Front, 0.55, 0.62, 0.24, 0.28, 1, 0);
    k.badge(Front, (0.0, 0.64));
    k.oval(Front, (0.0, 0.39), (0.46, 0.09), 1, BLACK, Mat::Plastic);
    k.plate(Front, 0.485);
    k.pair(Rear, [(0.52, 0.64), (0.74, 0.64), (0.72, 0.84), (0.56, 0.84)], 1, RED, Mat::Emissive);
    k.line(Rear, &[(-0.46, 0.57), (0.46, 0.57)], 0.012, 2, BLACK, Mat::Plastic);
    k.badge(Rear, (0.0, 0.76));
    k.plate(Rear, 0.66);
    k.rect(Rear, (0.0, 0.41), (1.32, 0.16), 1, HOUSING, Mat::Plastic);
    k.exhaust(0.46, 0.29, 0.040);
    k.sides(&[0.80, -0.30, -1.25], &[0.0, -1.0]);
}

/// Навесить все детали модели на кузов со станциями `st` (по убыванию z).
pub fn dress(b: &mut Builder, s: &CarSpec, st: &[[f32; 6]], rgb: Rgb) {
    let mut k = Kit { b, skin: Skin { st }, s, rgb };
    match s.model {
        Model::Focus => focus(&mut k),
        Model::Cobalt => cobalt(&mut k),
        Model::Gt3000 => gt3000(&mut k),
        Model::Evo9 => evo9(&mut k),
        Model::Z350 => z350(&mut k),
        Model::Rx7 => rx7(&mut k),
        Model::Supra => supra(&mut k),
        Model::R34 => r34(&mut k),
        Model::Sedan => sedan(&mut k),
        Model::Hatch => hatchback(&mut k),
        Model::Van | Model::Truck => return,
    }
    k.wipers();
}

/// Тюнинговый спойлер: форма своя у каждой модели. 1 - лёгкий, 2 - большое крыло.
pub fn spoiler(b: &mut Builder, s: &CarSpec, st: &[[f32; 6]], rgb: Rgb, kind: u8) {
    let mut k = Kit { b, skin: Skin { st }, s, rgb };
    let z = k.skin.zr() + 0.27;
    let deck = k.skin.at(z)[3];
    if kind == 1 {
        if s.model == Model::Focus {
            k.blade(1.34, -1.74, 1.50, 0.34, 0.045, 0.05, 0.0, rgb, Mat::Paint);
        } else {
            k.blade(s.w * 0.80, z - 0.08, deck + 0.015, 0.22, 0.05, 0.03, 0.05, rgb, Mat::Paint);
        }
        return;
    }
    // (размах, высота над багажником, хорда, опускание концов)
    let (span, h, chord, drop) = match s.model {
        Model::Supra => (1.62, 0.32, 0.30, 0.30),
        Model::R34 => (1.58, 0.30, 0.30, 0.04),
        Model::Evo9 => (1.62, 0.33, 0.32, 0.02),
        Model::Gt3000 => (1.64, 0.20, 0.34, 0.18),
        Model::Rx7 => (1.46, 0.19, 0.24, 0.16),
        Model::Focus => (1.30, 0.0, 0.34, 0.04),
        _ => (1.46, 0.24, 0.28, 0.06),
    };
    if s.model == Model::Focus {
        k.blade(span, -1.78, 1.54, chord, 0.05, drop, 0.0, DARK, Mat::Plastic);
        for &x in &[-0.45_f32, 0.45] {
            k.b.boxed(v3(x, 1.50, -1.72), v3(0.04, 0.09, 0.14), DARK, Mat::Plastic);
        }
        return;
    }
    k.blade(span, z - 0.04, deck + h, chord, 0.05, drop, 0.03, rgb, Mat::Paint);
    let legx = if drop > 0.1 { span * 0.45 } else { span * 0.34 };
    let top = deck + h - drop * (2.0 * legx / span).powi(6);
    for &sx in &[-1.0_f32, 1.0] {
        k.leg(sx * legx, z - 0.04, top, chord * 0.7, rgb);
        if s.model == Model::Evo9 || s.model == Model::R34 {
            k.b.boxed(v3(sx * span * 0.5, deck + h - 0.02, z - 0.04), v3(0.025, 0.15, chord * 1.15), rgb, Mat::Paint);
        }
    }
    if s.model == Model::R34 {
        k.blade(span * 0.72, z + 0.06, deck + 0.09, 0.18, 0.035, 0.0, 0.0, rgb, Mat::Paint);
    }
}

/// Боковое окно фургона/кабины: рамка и стекло на плоском борту.
pub fn flat_window(b: &mut Builder, x: f32, pts: [(f32, f32); 4]) {
    let c = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 * 0.25, a.1 + p.1 * 0.25));
    let out = x.signum();
    let frame = pts.map(|(z, y)| v3(x + out * 0.006, c.1 + (y - c.1) * 1.10, c.0 + (z - c.0) * 1.06));
    let glass = pts.map(|(z, y)| v3(x + out * 0.012, y, z));
    let hint = v3(0.0, c.1, c.0);
    b.flat(&frame, BLACK, Mat::Plastic, Some(hint));
    b.flat(&glass, GLASS, Mat::Glass, Some(hint));
}

// ----------------------------- фургон и грузовик -----------------------------

/// Тело по боковому профилю: станции (z, y_низ, y_верх), между ними выпуклые дольки.
fn extrude(b: &mut Builder, prof: &[(f32, f32, f32)], w: f32, c: Rgb, m: Mat) {
    let h = w * 0.5;
    for s in prof.windows(2) {
        let ((z0, a0, t0), (z1, a1, t1)) = (s[0], s[1]);
        let hint = v3(0.0, (a0 + t0 + a1 + t1) * 0.25, (z0 + z1) * 0.5);
        for &x in &[-h, h] {
            b.flat(&[v3(x, a0, z0), v3(x, t0, z0), v3(x, t1, z1), v3(x, a1, z1)], c, m, Some(hint));
        }
        b.flat(&[v3(-h, t0, z0), v3(h, t0, z0), v3(h, t1, z1), v3(-h, t1, z1)], c, m, Some(hint));
        b.flat(&[v3(-h, a0, z0), v3(h, a0, z0), v3(h, a1, z1), v3(-h, a1, z1)], DARK, Mat::Plastic, Some(hint));
    }
    for (k, next) in [(0, 1), (prof.len() - 1, prof.len() - 2)] {
        let (z, a, t) = prof[k];
        let hint = v3(0.0, (a + t) * 0.5, prof[next].0);
        b.flat(&[v3(-h, a, z), v3(h, a, z), v3(h, t, z), v3(-h, t, z)], c, m, Some(hint));
    }
}

/// Тёмная колёсная арка на плоском борту.
fn flat_arch(b: &mut Builder, x: f32, z: f32, r: f32, y_min: f32) {
    let pts: Vec<V3> = (0..=12)
        .map(|k| {
            let a = PI * k as f32 / 12.0;
            v3(x, (r + (r + 0.09) * a.sin()).max(y_min), z + (r + 0.09) * a.cos())
        })
        .collect();
    b.flat(&pts, BLACK, Mat::Plastic, Some(v3(0.0, r, z)));
}

/// Лицо фургона/кабины: решётка, фары, поворотники, бампер, номер.
fn box_front(b: &mut Builder, s: &CarSpec, z: f32) {
    b.boxed(v3(0.0, 0.52, z), v3(s.w + 0.04, 0.24, 0.16), HOUSING, Mat::Plastic);
    b.boxed(v3(0.0, 0.82, z), v3(s.w * 0.40, 0.26, 0.03), BLACK, Mat::Plastic);
    for k in 0..4 {
        b.boxed(v3(0.0, 0.73 + 0.06 * k as f32, z + 0.02), v3(s.w * 0.37, 0.014, 0.012), CHROME, Mat::Rim);
    }
    for &sx in &[-1.0_f32, 1.0] {
        let x = sx * s.head[0];
        b.boxed(v3(x, s.head[1], z + 0.01), v3(0.34, 0.18, 0.03), LENS, Mat::Glass);
        b.boxed(v3(x - sx * 0.04, s.head[1], z + 0.03), v3(0.16, 0.10, 0.012), WHITE, Mat::Emissive);
        b.boxed(v3(x + sx * 0.12, s.head[1], z + 0.03), v3(0.07, 0.14, 0.012), AMBER, Mat::Emissive);
    }
    b.boxed(v3(0.0, 0.52, z + 0.085), v3(0.46, 0.10, 0.012), PLATE, Mat::Plastic);
}

/// Большое боковое зеркало на кронштейне.
fn box_mirror(b: &mut Builder, sx: f32, half: f32, y: f32, z: f32, rgb: Rgb) {
    b.boxed(v3(sx * (half + 0.09), y - 0.08, z), v3(0.20, 0.04, 0.05), BLACK, Mat::Plastic);
    b.boxed(v3(sx * (half + 0.20), y, z), v3(0.10, 0.32, 0.18), rgb, Mat::Paint);
    b.boxed(v3(sx * (half + 0.20), y, z - 0.095), v3(0.08, 0.27, 0.01), LENS, Mat::Glass);
}

/// Наклонное лобовое стекло с рамкой и дворниками.
fn windscreen(b: &mut Builder, w: f32, (z0, y0): (f32, f32), (z1, y1): (f32, f32)) {
    let hint = v3(0.0, y0, z1 - 1.0);
    let at = |x: f32, t: f32, lift: f32| v3(x, lerpf(y0, y1, t) + lift * 0.5, lerpf(z0, z1, t) + lift);
    let h = w * 0.5;
    b.flat(&[at(-h + 0.06, 0.04, 0.008), at(h - 0.06, 0.04, 0.008), at(h - 0.08, 0.96, 0.008), at(-h + 0.08, 0.96, 0.008)], BLACK, Mat::Plastic, Some(hint));
    b.flat(&[at(-h + 0.11, 0.10, 0.016), at(h - 0.11, 0.10, 0.016), at(h - 0.13, 0.90, 0.016), at(-h + 0.13, 0.90, 0.016)], GLASS, Mat::Glass, Some(hint));
    for &x in &[-0.45_f32, 0.20] {
        b.flat(&[at(x, 0.10, 0.028), at(x + 0.04, 0.10, 0.028), at(x + 0.42, 0.34, 0.028), at(x + 0.40, 0.36, 0.028)], BLACK, Mat::Plastic, Some(hint));
    }
}

pub fn van(b: &mut Builder, s: &CarSpec, rgb: Rgb) {
    let (w, hl) = (s.w, s.l * 0.5);
    let h = w * 0.5;
    extrude(b, &[(hl, 0.45, 0.98), (hl - 0.55, 0.42, 1.15), (hl - 1.30, 0.42, 1.98), (hl - 1.70, 0.42, 2.08), (-hl + 0.15, 0.42, 2.08), (-hl, 0.48, 1.98)], w, rgb, Mat::Paint);
    windscreen(b, w, (hl - 0.55, 1.15), (hl - 1.30, 1.98));
    box_front(b, s, hl);
    for &sx in &[-1.0_f32, 1.0] {
        let x = sx * h;
        flat_window(b, x, [(hl - 0.80, 1.30), (hl - 1.27, 1.84), (hl - 1.72, 1.84), (hl - 1.72, 1.28)]);
        flat_window(b, x, [(hl - 1.90, 1.34), (hl - 1.90, 1.84), (-0.20, 1.84), (-0.20, 1.34)]);
        flat_window(b, x, [(-0.45, 1.34), (-0.45, 1.84), (-hl + 0.45, 1.84), (-hl + 0.45, 1.34)]);
        for &z in &[hl - 0.72, hl - 1.82, -0.32] {
            b.boxed(v3(x, 1.08, z), v3(0.012, 1.05, 0.015), BLACK, Mat::Plastic);
        }
        for &z in &[hl - 1.68, hl - 2.05] {
            b.boxed(v3(x + sx * 0.01, 1.14, z), v3(0.025, 0.04, 0.16), BLACK, Mat::Plastic);
        }
        b.boxed(v3(x + sx * 0.008, 0.80, 0.0), v3(0.02, 0.11, s.l - 1.9), HOUSING, Mat::Plastic);
        b.boxed(v3(x + sx * 0.01, 1.22, -1.30), v3(0.02, 0.03, 1.9), BLACK, Mat::Plastic);
        for &z in &[1.6_f32, -1.6] {
            flat_arch(b, x + sx * 0.012, z, s.r, 0.42);
        }
        box_mirror(b, sx, h, 1.42, hl - 0.72, BLACK);
        // задние фонари, окна дверей и брызговики
        b.boxed(v3(sx * s.tail[0], s.tail[1], -hl - 0.015), v3(0.15, 0.46, 0.03), RED, Mat::Emissive);
        b.boxed(v3(sx * s.tail[0], s.tail[1] - 0.14, -hl - 0.035), v3(0.12, 0.09, 0.012), AMBER, Mat::Emissive);
        b.boxed(v3(sx * 0.42, 1.60, -hl - 0.008), v3(0.66, 0.46, 0.02), GLASS, Mat::Glass);
        b.boxed(v3(sx * 0.10, 1.12, -hl - 0.02), v3(0.14, 0.035, 0.025), BLACK, Mat::Plastic);
        // багажник на крыше
        b.boxed(v3(sx * w * 0.38, 2.15, -0.65), v3(0.05, 0.05, 2.9), HOUSING, Mat::Plastic);
        for &z in &[0.7_f32, -0.65, -2.0] {
            b.boxed(v3(sx * w * 0.38, 2.11, z), v3(0.06, 0.06, 0.08), BLACK, Mat::Plastic);
        }
    }
    b.boxed(v3(0.0, 1.22, -hl - 0.006), v3(0.016, 1.48, 0.012), BLACK, Mat::Plastic);
    b.boxed(v3(0.0, 0.48, -hl - 0.03), v3(w, 0.18, 0.14), HOUSING, Mat::Plastic);
    b.boxed(v3(0.0, 0.92, -hl - 0.02), v3(0.50, 0.12, 0.016), PLATE, Mat::Plastic);
    b.boxed(v3(0.0, 2.02, -hl + 0.02), v3(0.30, 0.04, 0.05), RED, Mat::Emissive);
}

pub fn truck(b: &mut Builder, s: &CarSpec, rgb: Rgb) {
    let (w, hl) = (s.w, s.l * 0.5);
    let h = w * 0.5;
    let white: Rgb = [0.84, 0.84, 0.86];
    // кабина
    let cab_back = hl - 2.30;
    extrude(b, &[(hl, 0.55, 1.45), (hl - 0.22, 0.55, 2.30), (hl - 0.55, 0.55, 2.50), (cab_back, 0.55, 2.50)], w, rgb, Mat::Paint);
    windscreen(b, w, (hl, 1.45), (hl - 0.22, 2.30));
    box_front(b, s, hl);
    b.boxed(v3(0.0, 1.20, hl + 0.01), v3(w * 0.72, 0.22, 0.02), [rgb[0] * 0.6, rgb[1] * 0.6, rgb[2] * 0.6], Mat::Paint);
    // спойлер-обтекатель и габаритные огни
    extrude(b, &[(hl - 0.60, 2.50, 2.52), (cab_back + 0.05, 2.50, 2.98)], w - 0.30, rgb, Mat::Paint);
    for k in 0..5 {
        b.boxed(v3(-0.60 + 0.30 * k as f32, 2.50, hl - 0.45), v3(0.09, 0.05, 0.06), AMBER, Mat::Emissive);
    }
    // рама и кузов-фургон с рёбрами
    let (front, back) = (cab_back - 0.18, -hl);
    let (mid, len) = ((front + back) * 0.5, front - back);
    b.boxed(v3(0.0, 0.66, -0.35), v3(1.10, 0.26, s.l - 0.9), DARK, Mat::Plastic);
    b.boxed(v3(0.0, 1.98, mid), v3(w, 2.04, len), white, Mat::Paint);
    for &sx in &[-1.0_f32, 1.0] {
        let x = sx * h;
        flat_window(b, x, [(hl - 0.30, 1.55), (hl - 0.45, 2.20), (hl - 1.30, 2.20), (hl - 1.30, 1.55)]);
        for &z in &[hl - 0.22, hl - 1.42] {
            b.boxed(v3(x, 1.40, z), v3(0.012, 1.50, 0.018), BLACK, Mat::Plastic);
        }
        b.boxed(v3(x + sx * 0.012, 1.32, hl - 1.25), v3(0.03, 0.05, 0.18), BLACK, Mat::Plastic);
        b.boxed(v3(x, 0.60, hl - 1.20), v3(0.12, 0.08, 0.60), HOUSING, Mat::Plastic);
        box_mirror(b, sx, h, 1.90, hl - 0.25, BLACK);
        let ribs = 8;
        for k in 0..=ribs {
            let z = front - len * k as f32 / ribs as f32;
            b.boxed(v3(x + sx * 0.008, 1.98, z), v3(0.018, 2.04, 0.05), CHROME, Mat::Rim);
        }
        for &y in &[0.98_f32, 2.98] {
            b.boxed(v3(x + sx * 0.012, y, mid), v3(0.03, 0.08, len), HOUSING, Mat::Plastic);
        }
        // боковая защита, топливный бак, брызговики, габариты
        for &y in &[0.52_f32, 0.72] {
            b.boxed(v3(sx * (h - 0.06), y, 0.30), v3(0.05, 0.08, 1.90), CHROME, Mat::Rim);
        }
        for &z in &[1.9_f32, -1.0, -2.0, -3.0] {
            b.boxed(v3(sx * (h + 0.02), 0.98, z), v3(0.02, 0.06, 0.09), AMBER, Mat::Emissive);
        }
        b.boxed(v3(sx * (h - 0.27), 0.45, -3.22), v3(0.45, 0.55, 0.03), BLACK, Mat::Plastic);
        for &z in &[2.4_f32, -1.6, -2.6] {
            flat_arch(b, sx * (h + 0.006), z, s.r, 0.55);
        }
        // задние двери, штанги запоров, фонари
        b.boxed(v3(sx * w * 0.24, 1.98, back - 0.01), v3(w * 0.45, 1.90, 0.02), white, Mat::Paint);
        for &dx in &[0.18_f32, 0.62] {
            b.boxed(v3(sx * dx, 1.98, back - 0.03), v3(0.035, 1.90, 0.02), CHROME, Mat::Rim);
        }
        b.boxed(v3(sx * s.tail[0], s.tail[1], back - 0.06), v3(0.34, 0.14, 0.04), RED, Mat::Emissive);
        b.boxed(v3(sx * (s.tail[0] - 0.24), s.tail[1], back - 0.06), v3(0.10, 0.12, 0.04), AMBER, Mat::Emissive);
        b.boxed(v3(sx * (h - 0.05), 2.96, back - 0.02), v3(0.07, 0.07, 0.03), RED, Mat::Emissive);
    }
    b.boxed(v3(0.62, 0.62, 0.55), v3(0.55, 0.42, 0.95), CHROME, Mat::Rim);
    b.boxed(v3(0.0, 1.98, back - 0.022), v3(0.025, 1.94, 0.014), BLACK, Mat::Plastic);
    b.boxed(v3(0.0, s.tail[1], back - 0.02), v3(w, 0.20, 0.08), HOUSING, Mat::Plastic);
    b.boxed(v3(0.0, s.tail[1], back - 0.07), v3(0.52, 0.12, 0.016), PLATE, Mat::Plastic);
}
