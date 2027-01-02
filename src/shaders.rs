//! PBR-шейдер (GLSL 100).
//!
//! Модель Кука-Торренса: распределение GGX, затенение Смита-Шлика, Френель Шлика,
//! металличность/шероховатость, лаковый слой для краски, отражение процедурного
//! ночного неба и тонмаппинг ACES. У машин есть атлас текстур (альфа: 0 - вырез,
//! 0.5 - перекрашиваемая краска, 1 - обычный цвет); мелкая фактура (чешуйки краски,
//! зерно бетона и асфальта, лужи) считается шумом прямо в шейдере.

pub const VERTEX: &str = r#"#version 100
attribute vec3 pos;
attribute vec4 nm;    // нормаль (0..255) и материал
attribute vec4 col;   // цвет (0..255, половинный масштаб) и режим окраски
attribute vec4 lit;   // запечённая освещённость от фонарей, у машин - UV (2 x u16)
attribute vec4 ldir;  // направление на главный фонарь
uniform mat4 view_proj;
uniform vec4 r0, r1, r2, paint, rim, glow, cam;
uniform mat4 light_vp;
varying vec4 tg;
varying vec3 wp;
varying vec3 wn;
varying vec3 lp;
varying vec3 albedo;
varying vec3 baked;
varying vec3 bdir;
varying float mat;
varying vec2 uv;
void main() {
    uv = vec2(lit.r + lit.g * 256.0, lit.b + lit.a * 256.0) / 65535.0;
    vec4 p = vec4(pos, 1.0);
    vec3 w = vec3(dot(r0, p), dot(r1, p), dot(r2, p));
    vec3 local = (nm.xyz - 128.0) / 127.0;
    // учитываем неравномерный масштаб (колёса): нормаль делим на квадрат масштаба
    vec3 nl = local / (r0.xyz * r0.xyz + r1.xyz * r1.xyz + r2.xyz * r2.xyz);
    vec3 n = vec3(dot(r0.xyz, nl), dot(r1.xyz, nl), dot(r2.xyz, nl));
    // касательная к развёртке (только у машин: у статичного мира в ldir направление света)
    vec3 tl = (ldir.xyz - 128.0) / 127.0;
    vec3 tw = vec3(dot(r0.xyz, tl), dot(r1.xyz, tl), dot(r2.xyz, tl));
    float hand = ldir.w > 200.0 ? 1.0 : (ldir.w < 50.0 ? -1.0 : 0.0);
    if (paint.w > 0.5 && paint.w < 1.5) { w.y = -w.y; n.y = -n.y; tw.y = -tw.y; hand = -hand; }
    tg = vec4(tw, cam.w > 0.5 ? 0.0 : hand);
    int t = int(col.a + 0.5);
    vec3 c = col.rgb / 127.5;
    albedo = c;
    if (t == 1) albedo = paint.rgb * c;
    else if (t == 2) albedo = rim.rgb * c;
    else if (t == 3) albedo = glow.rgb;
    baked = lit.rgb / 255.0 * 4.0;
    bdir = (ldir.xyz - 128.0) / 127.0;
    wp = w;
    wn = n;
    lp = pos;
    mat = nm.w;
    gl_Position = view_proj * vec4(-w.x, w.y, w.z, 1.0);
}
"#;

/// Проход теней: глубина, упакованная в RGB; вырезы текстур прозрачны.
pub const DEPTH_FRAGMENT: &str = r#"#version 100
precision highp float;
uniform sampler2D tex;
varying vec2 uv;
void main() {
    if (texture2D(tex, uv).a < 0.25) discard;
    vec3 c = fract(gl_FragCoord.z * vec3(1.0, 255.0, 65025.0));
    c -= c.yzz * vec3(1.0 / 255.0, 1.0 / 255.0, 0.0);
    gl_FragColor = vec4(c, 1.0);
}
"#;

/// `LAMP_R` подставляется из `light.rs`.
pub const FRAGMENT: &str = r#"#version 100
precision highp float;
uniform vec4 paint, rim, glow, cam, screen;
uniform sampler2D refl;
uniform sampler2D probe;
uniform vec4 lamps[6];
uniform sampler2D tex;
uniform sampler2D ntex;
uniform sampler2D smap;
uniform mat4 light_vp;
varying vec4 tg;
varying vec2 uv;
varying vec3 wp;
varying vec3 wn;
varying vec3 lp;
varying vec3 albedo;
varying vec3 baked;
varying vec3 bdir;
varying float mat;

const vec3 MOON_DIR = vec3(-0.3436, 0.7362, -0.5400);
const vec3 MOON = vec3(0.16, 0.22, 0.42);
const vec3 SKY = vec3(0.050, 0.070, 0.150);
const vec3 GROUND = vec3(0.030, 0.022, 0.022);
const vec3 LAMP = vec3(1.0, 0.62, 0.30);
const float PI = 3.14159265;
const vec3 SUN = vec3(-0.341, 0.802, -0.491);

float hash(vec3 p) {
    p = fract(p * 0.3183099 + vec3(0.1, 0.2, 0.3));
    p *= 17.0;
    return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}
float noise(vec3 x) {
    vec3 i = floor(x), f = fract(x);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(mix(hash(i), hash(i + vec3(1, 0, 0)), f.x), mix(hash(i + vec3(0, 1, 0)), hash(i + vec3(1, 1, 0)), f.x), f.y),
               mix(mix(hash(i + vec3(0, 0, 1)), hash(i + vec3(1, 0, 1)), f.x), mix(hash(i + vec3(0, 1, 1)), hash(i + vec3(1, 1, 1)), f.x), f.y), f.z);
}

// окружение: ночное небо, зарево, огни домов у горизонта и луна; rough размывает их
vec3 env(vec3 r, float rough) {
    float y = r.y;
    vec3 sky = mix(vec3(0.13, 0.075, 0.085), vec3(0.008, 0.014, 0.040), sqrt(clamp(y, 0.0, 1.0)));
    vec3 c = mix(vec3(0.018, 0.016, 0.022), sky, smoothstep(-0.12, 0.02, y));
    float a = atan(r.x, r.z) * 9.0;
    float k = floor(a);
    float h = hash(vec3(k, 3.0, 7.0));
    float band = smoothstep(0.30, 0.08, abs(y - 0.10 - h * 0.12)) * smoothstep(0.5, 0.15, abs(fract(a) - 0.5));
    vec3 tone = h > 0.66 ? vec3(0.35, 0.65, 1.0) : h > 0.33 ? vec3(1.0, 0.62, 0.28) : vec3(1.0, 0.22, 0.55);
    c += tone * band * h * 0.75;
    // мягкий "софтбокс" фонарей над дорогой
    c += LAMP * pow(clamp(1.0 - abs(y - 0.55) * 3.0, 0.0, 1.0), 2.0) * 0.10;
    c = mix(c, mix(GROUND, SKY, y * 0.5 + 0.5) * 1.3, rough);
    c += MOON * pow(max(dot(r, MOON_DIR), 0.0), mix(600.0, 8.0, rough)) * mix(5.0, 0.3, rough);
    return c;
}

// что видно из машины в направлении r: снятые грани (FACES в gpu.rs), в небе - env()
vec3 surround(vec3 r, float rough) {
    vec3 sky = env(r, rough);
    if (screen.z < 0.5) return sky;
    vec3 a = abs(r);
    vec2 uv;
    float face;
    if (a.x >= a.y && a.x >= a.z) {
        face = r.x > 0.0 ? 0.0 : 1.0;
        uv = vec2(r.x > 0.0 ? -r.z : r.z, r.y) / a.x;
    } else if (a.y >= a.z) {
        face = r.y > 0.0 ? 2.0 : 3.0;
        uv = vec2(r.x, r.y > 0.0 ? -r.z : r.z) / a.y;
    } else {
        face = r.z > 0.0 ? 4.0 : 5.0;
        uv = vec2(r.z > 0.0 ? r.x : -r.x, r.y) / a.z;
    }
    vec2 cell = vec2(mod(face, 3.0), floor(face / 3.0));
    vec2 p = clamp(uv * 0.5 + 0.5, 0.004, 0.996);
    // чем шероховатее, тем шире размытие
    float spread = 0.004 + rough * 0.09;
    vec4 c = texture2D(probe, (cell + p) / vec2(3.0, 2.0));
    for (int i = 0; i < 4; i++) {
        float t = float(i) * 1.5708 + 0.7854;
        vec2 q = clamp(p + vec2(cos(t), sin(t)) * spread, 0.004, 0.996);
        c += texture2D(probe, (cell + q) / vec2(3.0, 2.0));
    }
    c /= 5.0;
    vec3 seen = pow(c.rgb / max(c.a, 0.001), vec3(2.2)) * 1.5;
    return mix(sky, seen, c.a * (1.0 - smoothstep(0.3, 0.7, rough)));
}

// отражение в мокрой дороге: зеркальная картинка, вытянутая по вертикали и подёрнутая рябью
vec3 wet(float puddle, float dist, vec2 ripple) {
    vec2 uv = gl_FragCoord.xy * screen.xy;
    uv += ripple * mix(0.3, 0.07, puddle) / (6.0 + dist);
    float blur = mix(0.038, 0.004, puddle) * clamp(14.0 / (dist + 6.0), 0.25, 1.0);
    float jitter = (hash(vec3(gl_FragCoord.xy, 3.0)) - 0.5) * 0.45;
    vec3 sum = vec3(0.0);
    float total = 0.0;
    for (int i = 0; i < 12; i++) {
        float t = (float(i) + 0.5 + jitter) / 12.0 * 2.0 - 1.0;
        float k = 1.0 - abs(t) * 0.7;
        sum += texture2D(refl, uv + vec2(t * blur * 0.12, t * blur)).rgb * k;
        total += k;
    }
    return pow(sum / total, vec3(2.2)) * 0.72;
}

vec3 fresnel(float vh, vec3 f0) {
    return f0 + (1.0 - f0) * pow(1.0 - vh, 5.0);
}

// прямой свет от одного источника: диффузная часть + GGX
vec3 brdf(vec3 n, vec3 v, vec3 l, vec3 diff, vec3 f0, float rough) {
    float nl = max(dot(n, l), 0.0);
    if (nl <= 0.0) return vec3(0.0);
    vec3 h = normalize(l + v);
    float nv = max(dot(n, v), 0.05);
    float nh = max(dot(n, h), 0.0);
    float a = rough * rough;
    float a2 = a * a;
    float d = nh * nh * (a2 - 1.0) + 1.0;
    float D = a2 / (PI * d * d);
    float k = (rough + 1.0) * (rough + 1.0) / 8.0;
    float G = nv / (nv * (1.0 - k) + k) * nl / (nl * (1.0 - k) + k);
    vec3 F = fresnel(max(dot(v, h), 0.0), f0);
    vec3 spec = F * min(D * G / (4.0 * nv * nl + 0.001), 40.0);
    return (diff * (1.0 - F) + spec * PI) * nl;
}

// сколько окружения отражает поверхность (приближение Карриса)
vec3 envBrdf(vec3 f0, float rough, float nv) {
    vec4 r = rough * vec4(-1.0, -0.0275, -0.572, 0.022) + vec4(1.0, 0.0425, 1.04, -0.04);
    float a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    vec2 ab = vec2(-1.04, 1.04) * a + r.zw;
    return f0 * ab.x + ab.y;
}

float depthAt(vec2 p) {
    return dot(texture2D(smap, p).rgb, vec3(1.0, 1.0 / 255.0, 1.0 / 65025.0));
}

// мягкие тени (PCSS): чем дальше предмет от поверхности, тем шире полутень
float shadow(vec3 n) {
    // к скользящему свету - больший отступ, иначе поверхность затеняет сама себя
    float graze = 1.0 - clamp(dot(n, SUN), 0.0, 1.0);
    vec3 p = wp + n * (0.05 + 0.14 * graze);
    vec3 s = (light_vp * vec4(-p.x, p.y, p.z, 1.0)).xyz * 0.5 + 0.5;
    vec2 edge = min(s.xy, 1.0 - s.xy);
    float inside = smoothstep(0.0, 0.08, min(edge.x, edge.y));
    if (inside <= 0.0 || s.z >= 1.0) return 1.0;
    float texel = 1.0 / 2048.0;
    float turn = hash(vec3(gl_FragCoord.xy, 1.0)) * 6.2832;
    float z = s.z - 0.0008 - 0.0016 * graze;
    float sum = 0.0, count = 0.0;
    for (int i = 0; i < 8; i++) {
        float a = float(i) * 2.39996 + turn;
        float d = depthAt(s.xy + vec2(cos(a), sin(a)) * sqrt((float(i) + 0.5) / 8.0) * texel * 18.0);
        if (d < z) { sum += d; count += 1.0; }
    }
    if (count < 0.5) return 1.0;
    // расстояние до заслоняющего предмета в метрах (глубина 0..1 = 240 м)
    float gap = (z - sum / count) * 240.0;
    float radius = clamp(2.0 + gap * 2.6, 2.0, 22.0) * texel;
    // чем шире выборка, тем больший запас нужен, чтобы кривая поверхность не затеняла себя
    float slack = 0.0008 + 0.0016 * graze + radius * 68.0 * 0.9 / 240.0;
    float lit = 0.0;
    for (int i = 0; i < 16; i++) {
        float a = float(i) * 2.39996 + turn;
        lit += step(s.z - slack, depthAt(s.xy + vec2(cos(a), sin(a)) * sqrt((float(i) + 0.5) / 16.0) * radius));
    }
    // бока, повёрнутые от источника или почти вдоль луча, не затеняются картой:
    // иначе граница самозатенения идёт "пилой" по рёбрам треугольников
    float facing = smoothstep(0.12, 0.55, dot(n, SUN));
    return mix(1.0, lit / 16.0, inside * facing);
}

vec3 aces(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

void main() {
    int m = int(mat + 0.5);
    // 1 - отражение в асфальте, 2 - грань карты окружения: оба считаются упрощённо
    float mirror = paint.w;
    vec4 tx = texture2D(tex, uv);
    vec3 color = albedo * tx.rgb;
    if (tx.a < 0.75) {
        if (tx.a < 0.25) discard;
        color = paint.rgb * dot(tx.rgb, vec3(0.3, 0.6, 0.1)) * 1.1;
    }
    if (m == 5) {
        gl_FragColor = vec4(min(color * 1.15, 1.0), 1.0);
        return;
    }
    vec3 n = normalize(wn);
    vec3 v = normalize(cam.xyz - wp);
    if (dot(n, v) < -0.25) n = -n;
    float sh = mirror > 0.5 ? 1.0 : shadow(n);
    // карта нормалей
    if (abs(tg.w) > 0.5) {
        vec3 t = normalize(tg.xyz - n * dot(n, tg.xyz));
        vec3 b = cross(n, t) * sign(tg.w);
        vec3 k = texture2D(ntex, uv).xyz * 2.0 - 1.0;
        n = normalize(t * k.x + b * k.y + n * max(k.z, 0.1));
    }
    float dist = length(cam.xyz - wp);
    vec3 base = pow(color, vec3(2.2));

    // материал: шероховатость, металличность, лак, F0 диэлектрика
    float rough = 0.55, metal = 0.0, coat = 0.0, f0d = 0.04, pool = 0.0;
    vec2 ripple = vec2(0.0);
    if (m == 0) { rough = 0.38; metal = 0.55; coat = 1.0; }
    else if (m == 1) { rough = 0.06; f0d = 0.08; }
    else if (m == 2) { rough = 0.52; }
    else if (m == 3) { rough = 0.86; f0d = 0.025; }
    else if (m == 4) { rough = 0.26; metal = 1.0; base = min(base * 1.25 + 0.02, vec3(0.95)); }
    else if (m == 6) { rough = 0.42; metal = 0.85; base = min(base * 1.6 + 0.04, vec3(0.9)); }
    else if (m == 7) { rough = 0.82; }
    else if (m == 8) { rough = 0.68; }

    float fade = clamp(1.0 - dist / 30.0, 0.0, 1.0);
    if (m == 0) {
        // металлические чешуйки под лаком
        vec3 q = floor(lp * 240.0);
        vec3 j = vec3(hash(q), hash(q + 11.0), hash(q + 23.0)) - 0.5;
        base *= 1.0 + j.x * 0.45 * clamp(1.0 - dist / 12.0, 0.0, 1.0);
    } else if (m == 7 || m == 3 || m == 6) {
        float g = noise(lp * 14.0) * 0.6 + noise(lp * 3.0) * 0.4;
        base *= 1.0 + (g - 0.5) * 0.55;
        rough = clamp(rough + (g - 0.5) * 0.35, 0.05, 1.0);
        vec3 j = vec3(noise(lp * 30.0), noise(lp * 30.0 + 19.0), noise(lp * 30.0 + 37.0)) - 0.5;
        n = normalize(n + j * 0.45 * fade);
    } else if (m == 9) {
        // мокрый асфальт: зерно, заплатки и лужи
        float puddle = smoothstep(0.52, 0.68, noise(vec3(wp.xz * 0.11, 1.0)) * 0.72 + noise(vec3(wp.xz * 0.45, 5.0)) * 0.28);
        float grain = noise(vec3(wp.xz * 22.0, 2.0));
        float patchy = noise(vec3(wp.xz * 0.7, 9.0));
        base *= (0.75 + 0.5 * grain * fade + 0.25 * (1.0 - fade)) * (0.8 + 0.4 * patchy);
        base *= 1.0 - 0.45 * puddle;
        rough = mix(0.46 + 0.2 * (patchy - 0.5), 0.07, puddle);
        f0d = mix(0.035, 0.05, puddle);
        vec2 j = vec2(noise(vec3(wp.xz * 26.0, 3.0)), noise(vec3(wp.xz * 26.0, 4.0))) - 0.5;
        n = normalize(n + vec3(j.x, 0.0, j.y) * 0.55 * fade * (1.0 - puddle));
        pool = puddle;
        ripple = j;
    }

    vec3 diff = base * (1.0 - metal);
    vec3 f0 = mix(vec3(f0d), base, metal);
    float nv = max(dot(n, v), 0.001);
    vec3 hemi = mix(GROUND, SKY, n.y * 0.5 + 0.5);

    vec3 c = diff * hemi * 2.0 * mix(0.7, 1.0, sh) + brdf(n, v, MOON_DIR, diff, f0, rough) * MOON * 2.0 * sh;
    vec3 sharp = vec3(0.0); // блики лака
    if (cam.w > 0.5) {
        // статичный мир и дорога: освещённость запечена, блик - по главному направлению
        float lamp_sh = mix(0.38, 1.0, sh);
        c += diff * baked * lamp_sh;
        if (dot(bdir, bdir) > 0.25) {
            vec3 l = normalize(bdir);
            c += brdf(n, v, l, vec3(0.0), f0, max(rough, 0.12)) * baked * 1.2 * lamp_sh;
        }
    } else {
        int count = int(rim.w + 0.5);
        for (int i = 0; i < 6; i++) {
            if (i >= count) break;
            vec3 d = lamps[i].xyz - wp;
            float far = length(d);
            if (far >= LAMP_R) continue;
            vec3 l = d / far;
            float a = 1.0 - far / LAMP_R;
            vec3 radiance = LAMP * a * a * 3.2 * mix(0.55, 1.0, sh);
            // "обёрнутый" свет, чтобы не было совсем чёрных граней
            float w = dot(n, l) * 0.5 + 0.5;
            c += diff * radiance * w * w * 0.35 + brdf(n, v, l, diff, f0, rough) * radiance;
            if (coat > 0.0) sharp += brdf(n, v, l, vec3(0.0), vec3(0.04), 0.14) * radiance;
        }
    }
    if (mirror > 0.5) {
        gl_FragColor = vec4(pow(aces(c * 1.2), vec3(1.0 / 2.2)), 1.0);
        return;
    }
    bool detail = cam.w > 0.5 || glow.w > 0.5;
    vec3 r = reflect(-v, n);
    if (m == 9) {
        float fr = 0.035 + 0.965 * pow(1.0 - nv, 4.0);
        c += wet(pool, dist, ripple) * clamp(mix(fr * 0.6 + 0.04, fr * 0.8 + 0.22, pool), 0.0, 0.65);
    }
    if (detail) c += (cam.w > 0.5 ? env(r, rough) : surround(r, rough)) * envBrdf(f0, rough, nv) + diff * hemi * 0.4;
    if (coat > 0.0) {
        vec3 cn = normalize(wn);
        float cv = max(dot(cn, v), 0.001);
        float fc = (0.04 + 0.96 * pow(1.0 - cv, 5.0)) * coat;
        c = c * (1.0 - fc) + sharp + brdf(cn, v, MOON_DIR, vec3(0.0), vec3(0.04), 0.10) * MOON * 2.0;
        if (detail) c += surround(reflect(-v, cn), 0.03) * fc * 1.6;
    }
    gl_FragColor = vec4(pow(aces(c * 1.2), vec3(1.0 / 2.2)), 1.0);
}
"#;
