//! High-poly меши из Blender (`assets/*.nsm`) и их отрисовка на GPU.
//!
//! Геометрия загружается в видеопамять один раз, свет считается в шейдере
//! (те же формулы, что в `light::shade_car`).
use crate::light::LAMP_R;
use crate::math::*;
use crate::shaders::{FRAGMENT, VERTEX};
use macroquad::miniquad::*;
use macroquad::window::get_internal_gl;
use std::collections::HashMap;

/// Материалы (совпадают с `tools/blender/common.py`).
pub const M_EMISSIVE: u8 = 5;
pub const M_ASPHALT: u8 = 9;
/// Откуда берётся цвет вершины: свой, кузов, диски, неон, окна зданий.
pub const T_WINDOW: u8 = 4;

/// Вершина в том виде, в каком уходит в видеопамять (28 байт).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vtx {
    pub pos: [f32; 3],
    /// нормаль (-1..1 -> 1..255) и материал
    pub nm: [u8; 4],
    /// цвет (половинный масштаб, чтобы множители краски могли быть > 1) и режим окраски
    pub col: [u8; 4],
    /// запечённая освещённость от фонарей, масштаб 1/4
    pub lit: [u8; 4],
    /// направление на главный фонарь
    pub ldir: [u8; 4],
}

pub fn pack_dir(d: V3) -> [u8; 3] {
    let f = |x: f32| (x * 127.0 + 128.0).round().clamp(0.0, 255.0) as u8;
    [f(d.x), f(d.y), f(d.z)]
}

pub fn unpack_dir(b: [u8; 4]) -> V3 {
    let f = |x: u8| (x as f32 - 128.0) / 127.0;
    v3(f(b[0]), f(b[1]), f(b[2]))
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
        // "u:" - вершины машин с UV (24 байта); UV едут в атрибуте `lit`
        let (name, size) = match name.strip_prefix("u:") {
            Some(n) => (n.to_string(), 24),
            None => (name, 20),
        };
        let v = take(nv * size)
            .chunks_exact(size)
            .map(|c| {
                let f = |k: usize| f32::from_le_bytes([c[k], c[k + 1], c[k + 2], c[k + 3]]);
                let n = |k: usize| (c[k] as i8 as i16 + 128) as u8;
                Vtx {
                    pos: [f(0), f(4), f(8)],
                    nm: [n(12), n(13), n(14), c[15]],
                    col: [c[16], c[17], c[18], c[19]],
                    lit: if size == 24 { [c[20], c[21], c[22], c[23]] } else { [0; 4] },
                    ldir: [128; 4],
                }
            })
            .collect();
        let i = take(ni * 4).chunks_exact(4).map(|c| u(c) as u32).collect();
        out.insert(name, Geo { v, i });
    }
    out
}

pub fn load(name: &str) -> HashMap<String, Geo> {
    parse(&read(name))
}

fn read(name: &str) -> Vec<u8> {
    let mut paths = vec![std::path::PathBuf::from("assets")];
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        paths.push(dir.join("assets"));
    }
    paths.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"));
    for p in paths.iter() {
        if let Ok(data) = std::fs::read(p.join(name)) {
            return data;
        }
    }
    panic!("не найден файл assets/{name}");
}

fn texture(width: u32, height: u32, rgba: &[u8]) -> TextureId {
    let gl = unsafe { get_internal_gl() };
    let params = TextureParams {
        width,
        height,
        wrap: TextureWrap::Clamp,
        min_filter: FilterMode::Linear,
        mag_filter: FilterMode::Linear,
        mipmap_filter: MipmapFilterMode::Linear,
        allocate_mipmaps: true,
        ..Default::default()
    };
    let t = gl.quad_context.new_texture_from_data_and_format(rgba, params);
    gl.quad_context.texture_generate_mipmaps(t);
    t
}

/// Атлас текстур машины из `assets/`.
pub fn load_texture(name: &str) -> TextureId {
    let img = macroquad::texture::Image::from_file_with_format(&read(name), Some(macroquad::prelude::ImageFormat::Png)).expect("повреждена текстура");
    texture(img.width as u32, img.height as u32, &img.bytes)
}

/// Меш в видеопамяти.
pub struct Model {
    /// свой атлас; без него рисуется белым
    pub tex: Option<TextureId>,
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
        Some(Model { tex: None, bindings, count: g.i.len() as i32, center, radius })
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
    /// камера, w = 1 для статичного мира (свет запечён)
    pub cam: [f32; 4],
    pub lamps: [[f32; 4]; 6],
}

pub struct Renderer {
    white: TextureId,
    pipeline: Pipeline,
    /// то же с прозрачностью - для мокрой дороги
    road: Pipeline,
}

impl Renderer {
    pub fn new() -> Renderer {
        let gl = unsafe { get_internal_gl() };
        let fragment = FRAGMENT.replace("LAMP_R", &format!("{LAMP_R:.1}"));
        let f4 = |n: &str| UniformDesc::new(n, UniformType::Float4);
        let meta = ShaderMeta {
            images: vec!["tex".to_string()],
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
        let mut pipeline = |blend: Option<BlendState>| {
            gl.quad_context.new_pipeline(
                &[BufferLayout::default()],
                &[
                    VertexAttribute::new("pos", VertexFormat::Float3),
                    VertexAttribute::new("nm", VertexFormat::Byte4),
                    VertexAttribute::new("col", VertexFormat::Byte4),
                    VertexAttribute::new("lit", VertexFormat::Byte4),
                    VertexAttribute::new("ldir", VertexFormat::Byte4),
                ],
                shader,
                PipelineParams { depth_test: Comparison::LessOrEqual, depth_write: true, color_blend: blend, ..Default::default() },
            )
        };
        let blend = BlendState::new(Equation::Add, BlendFactor::Value(BlendValue::SourceAlpha), BlendFactor::OneMinusValue(BlendValue::SourceAlpha));
        Renderer { white: texture(1, 1, &[255; 4]), pipeline: pipeline(None), road: pipeline(Some(blend)) }
    }

    /// Начать пачку отрисовок: всё накопленное macroquad рисуется раньше.
    pub fn begin(&self) {
        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
        gl.quad_context.begin_default_pass(PassAction::Nothing);
        gl.quad_context.apply_pipeline(&self.pipeline);
    }

    /// Переключиться на полупрозрачную дорогу (внутри `begin`/`end`) и обратно.
    pub fn blend(&self, on: bool) {
        let gl = unsafe { get_internal_gl() };
        gl.quad_context.apply_pipeline(if on { &self.road } else { &self.pipeline });
    }

    pub fn draw(&self, m: &Model, u: &Uniforms) {
        let gl = unsafe { get_internal_gl() };
        let b = &m.bindings;
        gl.quad_context.apply_bindings_from_slice(&b.vertex_buffers, b.index_buffer, &[m.tex.unwrap_or(self.white)]);
        gl.quad_context.apply_uniforms(UniformsSource::table(u));
        gl.quad_context.draw(0, m.count, 1);
    }

    pub fn end(&self) {
        let gl = unsafe { get_internal_gl() };
        gl.quad_context.end_render_pass();
    }
}
