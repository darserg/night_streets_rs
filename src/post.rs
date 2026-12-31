//! Bloom: сцена рисуется в текстуру, яркие места размываются по цепочке
//! уменьшенных копий и добавляются обратно.
use macroquad::miniquad::*;
use macroquad::prelude::{screen_height, screen_width};
use macroquad::texture::{render_target_ex, RenderTarget, RenderTargetParams};
use macroquad::window::get_internal_gl;

const LEVELS: usize = 5;
/// яркость, с которой начинается свечение
const THRESHOLD: f32 = 0.74;
const STRENGTH: f32 = 0.85;

const VERTEX: &str = r#"#version 100
attribute vec2 pos;
varying vec2 uv;
void main() {
    uv = pos * 0.5 + 0.5;
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

// уменьшение вдвое с мягким порогом (params.z - порог, 0 - без порога)
const DOWN: &str = r#"#version 100
precision highp float;
uniform sampler2D src;
uniform vec4 params;
varying vec2 uv;
vec3 pick(vec2 o) {
    vec3 c = texture2D(src, uv + o * params.xy).rgb;
    if (params.z > 0.0) {
        float l = max(c.r, max(c.g, c.b));
        float soft = clamp(l - params.z + 0.12, 0.0, 0.24);
        float k = max(l - params.z, soft * soft / 0.48) / max(l, 0.001);
        c *= k / (1.0 - params.z);
    }
    return c;
}
void main() {
    vec3 c = pick(vec2(0.0)) * 4.0;
    c += pick(vec2(-1.0, -1.0)) + pick(vec2(1.0, -1.0)) + pick(vec2(-1.0, 1.0)) + pick(vec2(1.0, 1.0));
    gl_FragColor = vec4(c / 8.0, 1.0);
}
"#;

// увеличение "палаткой" 3x3; складывается с более крупным уровнем
const UP: &str = r#"#version 100
precision highp float;
uniform sampler2D src;
uniform vec4 params;
varying vec2 uv;
void main() {
    vec3 c = texture2D(src, uv).rgb * 4.0;
    c += (texture2D(src, uv + vec2(params.x, 0.0)).rgb + texture2D(src, uv - vec2(params.x, 0.0)).rgb) * 2.0;
    c += (texture2D(src, uv + vec2(0.0, params.y)).rgb + texture2D(src, uv - vec2(0.0, params.y)).rgb) * 2.0;
    c += texture2D(src, uv + params.xy).rgb + texture2D(src, uv - params.xy).rgb;
    c += texture2D(src, uv + vec2(params.x, -params.y)).rgb + texture2D(src, uv + vec2(-params.x, params.y)).rgb;
    gl_FragColor = vec4(c / 16.0 * params.w, 1.0);
}
"#;

const COMPOSE: &str = r#"#version 100
precision highp float;
uniform sampler2D src;
uniform sampler2D glow;
uniform vec4 params;
varying vec2 uv;
void main() {
    vec3 c = texture2D(src, uv).rgb;
    vec3 b = texture2D(glow, uv).rgb * params.w;
    // "экран": светлое не выбивается в плоский белый
    gl_FragColor = vec4(1.0 - (1.0 - c) * (1.0 - clamp(b, 0.0, 1.0)), 1.0);
}
"#;

#[repr(C)]
struct Params {
    params: [f32; 4],
}

struct Level {
    pass: RenderPass,
    tex: TextureId,
    w: u32,
    h: u32,
}

pub struct Post {
    scene: RenderTarget,
    size: (u32, u32),
    levels: Vec<Level>,
    quad: VertexBuffers,
    down: Pipeline,
    up: Pipeline,
    compose: Pipeline,
}

struct VertexBuffers {
    vb: BufferId,
    ib: BufferId,
}

fn screen() -> (u32, u32) {
    ((screen_width() as u32).max(64), (screen_height() as u32).max(64))
}

fn targets(w: u32, h: u32) -> (RenderTarget, Vec<Level>) {
    let scene = render_target_ex(w, h, RenderTargetParams { sample_count: 4, depth: true });
    let gl = unsafe { get_internal_gl() };
    let levels = (1..=LEVELS)
        .map(|i| {
            let (w, h) = ((w >> i).max(2), (h >> i).max(2));
            let tex = gl.quad_context.new_render_texture(TextureParams { width: w, height: h, ..Default::default() });
            gl.quad_context.texture_set_filter(tex, FilterMode::Linear, MipmapFilterMode::None);
            gl.quad_context.texture_set_wrap(tex, TextureWrap::Clamp, TextureWrap::Clamp);
            Level { pass: gl.quad_context.new_render_pass(tex, None), tex, w, h }
        })
        .collect();
    (scene, levels)
}

impl Post {
    pub fn new() -> Post {
        let (w, h) = screen();
        let (scene, levels) = targets(w, h);
        let gl = unsafe { get_internal_gl() };
        let pos: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0];
        let idx: [u16; 6] = [0, 1, 2, 0, 2, 3];
        let vb = gl.quad_context.new_buffer(BufferType::VertexBuffer, BufferUsage::Immutable, BufferSource::slice(&pos));
        let ib = gl.quad_context.new_buffer(BufferType::IndexBuffer, BufferUsage::Immutable, BufferSource::slice(&idx));
        let mut pipeline = |fragment: &str, images: &[&str], blend: Option<BlendState>| {
            let meta = ShaderMeta {
                images: images.iter().map(|s| s.to_string()).collect(),
                uniforms: UniformBlockLayout { uniforms: vec![UniformDesc::new("params", UniformType::Float4)] },
            };
            let shader = gl.quad_context.new_shader(ShaderSource::Glsl { vertex: VERTEX, fragment }, meta).expect("шейдер bloom не собрался");
            gl.quad_context.new_pipeline(
                &[BufferLayout::default()],
                &[VertexAttribute::new("pos", VertexFormat::Float2)],
                shader,
                PipelineParams { color_blend: blend, ..Default::default() },
            )
        };
        let add = BlendState::new(Equation::Add, BlendFactor::One, BlendFactor::One);
        let down = pipeline(DOWN, &["src"], None);
        let up = pipeline(UP, &["src"], Some(add));
        let compose = pipeline(COMPOSE, &["src", "glow"], None);
        Post { scene, size: (w, h), levels, quad: VertexBuffers { vb, ib }, down, up, compose }
    }

    /// Пересоздать текстуры, если изменился размер окна.
    pub fn resize(&mut self) {
        let size = screen();
        if size == self.size {
            return;
        }
        let gl = unsafe { get_internal_gl() };
        for l in self.levels.drain(..) {
            gl.quad_context.delete_render_pass(l.pass);
        }
        let (scene, levels) = targets(size.0, size.1);
        self.scene = scene;
        self.levels = levels;
        self.size = size;
    }

    /// Куда рисовать сцену (камерой macroquad и своими проходами).
    pub fn scene(&self) -> &RenderTarget {
        &self.scene
    }

    pub fn pass(&self) -> RenderPass {
        self.scene.render_pass.raw_miniquad_id()
    }

    fn quad(&self, pass: Option<RenderPass>, action: PassAction, pipeline: &Pipeline, images: &[TextureId], params: [f32; 4]) {
        let gl = unsafe { get_internal_gl() };
        gl.quad_context.begin_pass(pass, action);
        gl.quad_context.apply_pipeline(pipeline);
        gl.quad_context.apply_bindings_from_slice(&[self.quad.vb], self.quad.ib, images);
        gl.quad_context.apply_uniforms(UniformsSource::table(&Params { params }));
        gl.quad_context.draw(0, 6, 1);
        gl.quad_context.end_render_pass();
    }

    /// Свести сцену со свечением на экран. Интерфейс рисуется после.
    pub fn present(&self) {
        {
            let mut gl = unsafe { get_internal_gl() };
            gl.flush();
        }
        let scene = self.scene.texture.raw_miniquad_id();
        let (mut src, mut sw, mut sh) = (scene, self.size.0, self.size.1);
        for (i, l) in self.levels.iter().enumerate() {
            let threshold = if i == 0 { THRESHOLD } else { 0.0 };
            self.quad(Some(l.pass), PassAction::Nothing, &self.down, &[src], [1.0 / sw as f32, 1.0 / sh as f32, threshold, 0.0]);
            (src, sw, sh) = (l.tex, l.w, l.h);
        }
        for i in (1..self.levels.len()).rev() {
            let (small, big) = (&self.levels[i], &self.levels[i - 1]);
            self.quad(Some(big.pass), PassAction::Nothing, &self.up, &[small.tex], [1.0 / small.w as f32, 1.0 / small.h as f32, 0.0, 0.8]);
        }
        let black = PassAction::clear_color(0.0, 0.0, 0.0, 1.0);
        self.quad(None, black, &self.compose, &[scene, self.levels[0].tex], [0.0, 0.0, 0.0, STRENGTH]);
    }
}
