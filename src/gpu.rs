//! High-poly меши из Blender (`assets/*.nsm`) и их отрисовка на GPU.
//!
//! Геометрия загружается в видеопамять один раз, свет считается в шейдере
//! (те же формулы, что в `light::shade_car`).
use crate::light::{LAMP_I, LAMP_R};
use crate::math::*;
use macroquad::miniquad::*;
use macroquad::window::get_internal_gl;
use std::collections::HashMap;

/// Материалы (совпадают с `tools/blender/common.py`).
pub const M_EMISSIVE: f32 = 5.0;
/// Откуда берётся цвет вершины: свой, кузов, диски, неон, окна зданий.
pub const T_WINDOW: u8 = 4;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Vtx {
    pub pos: [f32; 3],
    /// нормаль + материал
    pub nm: [f32; 4],
    /// цвет + режим окраски
    pub col: [f32; 4],
}

/// Меш в оперативной памяти (для склейки статичного мира).
#[derive(Default, Clone)]
pub struct Geo {
    pub v: Vec<Vtx>,
    pub i: Vec<u32>,
}

/// Прочитать `.nsm`: zlib( u32 nv, u32 ni, nv * (3f32, 4i8 normal+mat, 4u8 rgb+tint), ni * u32 ).
pub fn parse(data: &[u8]) -> HashMap<String, Geo> {
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(data).expect("повреждён файл меша");
    let mut at = 0usize;
    let mut take = |n: usize| {
        let s = &raw[at..at + n];
        at += n;
        s
    };
    let u = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let mut out = HashMap::new();
    let groups = u(take(4));
    for _ in 0..groups {
        let len = u(take(4));
        let name = String::from_utf8_lossy(take(len)).into_owned();
        let (nv, ni) = (u(take(4)), u(take(4)));
        let v = take(nv * 20)
            .chunks_exact(20)
            .map(|c| {
                let f = |k: usize| f32::from_le_bytes([c[k], c[k + 1], c[k + 2], c[k + 3]]);
                let n = |k: usize| c[k] as i8 as f32 / 127.0;
                Vtx {
                    pos: [f(0), f(4), f(8)],
                    nm: [n(12), n(13), n(14), c[15] as f32],
                    // цвет хранится с половинным масштабом, чтобы множители краски могли быть > 1
                    col: [c[16] as f32 / 127.5, c[17] as f32 / 127.5, c[18] as f32 / 127.5, c[19] as f32],
                }
            })
            .collect();
        let i = take(ni * 4).chunks_exact(4).map(|c| u(c) as u32).collect();
        out.insert(name, Geo { v, i });
    }
    out
}

pub fn load(name: &str) -> HashMap<String, Geo> {
    let mut paths = vec![std::path::PathBuf::from("assets")];
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        paths.push(dir.join("assets"));
    }
    paths.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"));
    for p in paths.iter() {
        if let Ok(data) = std::fs::read(p.join(name)) {
            return parse(&data);
        }
    }
    panic!("не найден файл assets/{name}");
}

/// Меш в видеопамяти.
pub struct Model {
    bindings: Bindings,
    count: i32,
    pub center: V3,
    pub radius: f32,
}

impl Model {
    pub fn new(g: &Geo) -> Option<Model> {
        if g.i.is_empty() {
            return None;
        }
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in g.v.iter() {
            for k in 0..3 {
                lo[k] = lo[k].min(v.pos[k]);
                hi[k] = hi[k].max(v.pos[k]);
            }
        }
        let center = v3(lo[0] + hi[0], lo[1] + hi[1], lo[2] + hi[2]) * 0.5;
        let radius = v3(hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]).len() * 0.5;
        let gl = unsafe { get_internal_gl() };
        let vb = gl.quad_context.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&g.v));
        let ib = gl.quad_context.new_buffer(BufferType::IndexBuffer, BufferUsage::Immutable, BufferSource::slice(&g.i));
        let bindings = Bindings { vertex_buffers: vec![vb], index_buffer: ib, images: vec![] };
        Some(Model { bindings, count: g.i.len() as i32, center, radius })
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        let gl = unsafe { get_internal_gl() };
        gl.quad_context.delete_buffer(self.bindings.vertex_buffers[0]);
        gl.quad_context.delete_buffer(self.bindings.index_buffer);
    }
}

/// Параметры одной отрисовки (порядок полей = порядок uniform в шейдере).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Uniforms {
    pub view_proj: [f32; 16],
    /// строки матрицы "модель -> мир игры"
    pub r0: [f32; 4],
    pub r1: [f32; 4],
    pub r2: [f32; 4],
    /// краска кузова, w = 1 для отражения в асфальте
    pub paint: [f32; 4],
    /// диски, w = число фонарей
    pub rim: [f32; 4],
    /// неон, w = блики и отражения (0/1)
    pub glow: [f32; 4],
    pub cam: [f32; 4],
    pub lamps: [[f32; 4]; 6],
}

const VERTEX: &str = r#"#version 100
attribute vec3 pos;
attribute vec4 nm;
attribute vec4 col;
uniform mat4 view_proj;
uniform vec4 r0, r1, r2, paint, rim, glow;
varying vec3 wp;
varying vec3 wn;
varying vec3 albedo;
varying float mat;
void main() {
    vec4 p = vec4(pos, 1.0);
    vec3 w = vec3(dot(r0, p), dot(r1, p), dot(r2, p));
    // учитываем неравномерный масштаб (колёса): нормаль делим на квадрат масштаба
    vec3 nl = nm.xyz / (r0.xyz * r0.xyz + r1.xyz * r1.xyz + r2.xyz * r2.xyz);
    vec3 n = vec3(dot(r0.xyz, nl), dot(r1.xyz, nl), dot(r2.xyz, nl));
    if (paint.w > 0.5) { w.y = -w.y; n.y = -n.y; }
    int t = int(col.a + 0.5);
    albedo = col.rgb;
    if (t == 1) albedo = paint.rgb * col.rgb;
    else if (t == 2) albedo = rim.rgb * col.rgb;
    else if (t == 3) albedo = glow.rgb;
    else if (t == 4) albedo = paint.rgb * col.rgb;
    wp = w;
    wn = n;
    mat = nm.w;
    gl_Position = view_proj * vec4(-w.x, w.y, w.z, 1.0);
}
"#;

const FRAGMENT: &str = r#"#version 100
precision highp float;
uniform vec4 paint, rim, glow, cam;
uniform vec4 lamps[6];
varying vec3 wp;
varying vec3 wn;
varying vec3 albedo;
varying float mat;
const vec3 MOON = vec3(0.38, 0.45, 0.70);
const vec3 LAMP = vec3(1.0, 0.78, 0.52);
vec3 env(vec3 r, vec3 m) {
    vec3 c = r.y > 0.0 ? mix(vec3(0.22, 0.15, 0.16), vec3(0.015, 0.025, 0.07), sqrt(r.y)) : vec3(0.05, 0.045, 0.06);
    // светлая полоса у горизонта - витрины и огни города на лаке
    c += vec3(0.20, 0.14, 0.12) * pow(max(1.0 - abs(r.y - 0.12) * 5.0, 0.0), 2.0);
    return c + MOON * pow(max(dot(r, m), 0.0), 220.0) * 3.0;
}
void main() {
    int m = int(mat + 0.5);
    if (m == 5) {
        float k = paint.w > 0.5 ? 0.5 : 1.0;
        gl_FragColor = vec4(min(albedo, 1.0) * k, 1.0);
        return;
    }
    vec3 moon = normalize(vec3(-0.35, 0.75, -0.55));
    vec3 n = normalize(wn);
    vec3 v = normalize(cam.xyz - wp);
    if (dot(n, v) < -0.25) n = -n;
    vec3 light = mix(vec3(0.05, 0.04, 0.05), vec3(0.10, 0.13, 0.24), n.y * 0.5 + 0.5) + MOON * max(dot(n, moon), 0.0);
    // (сила блика, резкость, отражение, отражение "в лоб")
    vec4 p = m == 0 ? vec4(0.9, 70.0, 0.40, 0.05) : m == 1 ? vec4(1.0, 160.0, 0.95, 0.12) :
             m == 2 ? vec4(0.15, 12.0, 0.06, 0.04) : m == 3 ? vec4(0.05, 8.0, 0.0, 0.0) : vec4(1.0, 90.0, 0.55, 0.45);
    bool detail = glow.w > 0.5;
    vec3 spec = vec3(0.0);
    if (detail) spec += MOON * pow(max(dot(n, normalize(moon + v)), 0.0), p.y) * p.x * 2.0;
    int count = int(rim.w + 0.5);
    for (int i = 0; i < 6; i++) {
        if (i >= count) break;
        vec3 d = lamps[i].xyz - wp;
        float dist = length(d);
        if (dist >= LAMP_R) continue;
        vec3 l = d / dist;
        float a = 1.0 - dist / LAMP_R;
        float w = dot(n, l) * 0.5 + 0.5;
        light += LAMP * LAMP_I * a * a * w * w;
        if (detail) spec += LAMP * pow(max(dot(n, normalize(l + v)), 0.0), p.y) * p.x * LAMP_I * a * a * 1.5;
    }
    vec3 c = albedo * light;
    if (paint.w > 0.5) {
        gl_FragColor = vec4(min(c, 1.0) * 0.5, 1.0);
        return;
    }
    if (detail && p.z > 0.0) {
        vec3 r = reflect(-v, n);
        float f = (p.w + (1.0 - p.w) * pow(1.0 - max(dot(n, v), 0.0), 5.0)) * p.z;
        vec3 e = env(r, moon);
        if (m == 4) e *= albedo * 2.0;
        c = mix(c, e, f);
    }
    gl_FragColor = vec4(min(c + spec, 1.0), 1.0);
}
"#;

pub struct Renderer {
    pipeline: Pipeline,
}

impl Renderer {
    pub fn new() -> Renderer {
        let gl = unsafe { get_internal_gl() };
        let fragment = FRAGMENT.replace("LAMP_R", &format!("{LAMP_R:.1}")).replace("LAMP_I", &format!("{LAMP_I:.1}"));
        let f4 = |n: &str| UniformDesc::new(n, UniformType::Float4);
        let meta = ShaderMeta {
            images: vec![],
            uniforms: UniformBlockLayout {
                uniforms: vec![
                    UniformDesc::new("view_proj", UniformType::Mat4),
                    f4("r0"),
                    f4("r1"),
                    f4("r2"),
                    f4("paint"),
                    f4("rim"),
                    f4("glow"),
                    f4("cam"),
                    f4("lamps").array(6),
                ],
            },
        };
        let shader = gl
            .quad_context
            .new_shader(ShaderSource::Glsl { vertex: VERTEX, fragment: &fragment }, meta)
            .expect("шейдер не собрался");
        let pipeline = gl.quad_context.new_pipeline(
            &[BufferLayout::default()],
            &[
                VertexAttribute::new("pos", VertexFormat::Float3),
                VertexAttribute::new("nm", VertexFormat::Float4),
                VertexAttribute::new("col", VertexFormat::Float4),
            ],
            shader,
            PipelineParams { depth_test: Comparison::LessOrEqual, depth_write: true, ..Default::default() },
        );
        Renderer { pipeline }
    }

    /// Начать пачку отрисовок: всё накопленное macroquad рисуется раньше.
    pub fn begin(&self) {
        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
        gl.quad_context.begin_default_pass(PassAction::Nothing);
        gl.quad_context.apply_pipeline(&self.pipeline);
    }

    pub fn draw(&self, m: &Model, u: &Uniforms) {
        let gl = unsafe { get_internal_gl() };
        gl.quad_context.apply_bindings(&m.bindings);
        gl.quad_context.apply_uniforms(UniformsSource::table(u));
        gl.quad_context.draw(0, m.count, 1);
    }

    pub fn end(&self) {
        let gl = unsafe { get_internal_gl() };
        gl.quad_context.end_render_pass();
    }
}
