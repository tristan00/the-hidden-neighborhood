import bevy_render::globals::Globals;
import bevy_pbr::render::{mesh_functions, mesh_view_bindings::view, view_transformations::position_world_to_clip};

@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS)
import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{Vertex, VertexOutput, FragmentOutput, decompress_vertex},
};

@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> clock: Globals;
@if(!PREPASS_PIPELINE)
@group(0) @binding(11) var<uniform> clock: Globals;

@group(3) @binding(100) var<uniform> place: vec4<f32>;
@group(3) @binding(101) var<uniform> ground: vec4<f32>;
@group(3) @binding(102) var<uniform> player: vec4<f32>;
@group(3) @binding(103) var<uniform> hues: array<vec4<f32>, 64>;
@group(3) @binding(104) var lawn: texture_2d<f32>;
@group(3) @binding(105) var height: texture_2d<f32>;
@group(3) @binding(106) var<uniform> drain_cut: vec4<f32>;

fn hash2(p: vec2<f32>) -> f32 {
    let q = vec2<u32>(vec2<i32>(floor(p)) + vec2<i32>(65536));
    var h = (q.x * 1597334677u) ^ (q.y * 3812015801u);
    h = (h ^ (h >> 15u)) * 2246822519u;
    h = h ^ (h >> 13u);
    return f32(h) / 4294967295.0;
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash2(i), hash2(i + vec2<f32>(1.0, 0.0)), u.x), mix(hash2(i + vec2<f32>(0.0, 1.0)), hash2(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

fn level(x: i32, y: i32, hi: vec2<i32>) -> f32 {
    return textureLoad(height, clamp(vec2<i32>(x, y), vec2<i32>(0), hi), 0).r;
}

fn terrain(m: vec2<f32>) -> vec3<f32> {
    let hi = vec2<i32>(textureDimensions(height)) - 1;
    let g = (m - ground.xy) / ground.z;
    let c = clamp(floor(g), vec2<f32>(0.0), vec2<f32>(hi - 1));
    let f = clamp(g - c, vec2<f32>(0.0), vec2<f32>(1.0));
    let i = vec2<i32>(c);
    let a = level(i.x, i.y, hi);
    let b = level(i.x + 1, i.y, hi);
    let d = level(i.x, i.y + 1, hi);
    let e = level(i.x + 1, i.y + 1, hi);
    if (f.x + f.y < 1.0) {
        return vec3<f32>(a + (b - a) * f.x + (d - a) * f.y, (b - a) / ground.z, (d - a) / ground.z);
    }
    return vec3<f32>(e + (d - e) * (1.0 - f.x) + (b - e) * (1.0 - f.y), (e - d) / ground.z, (e - b) / ground.z);
}

fn breeze(at: vec3<f32>, t: f32) -> vec2<f32> {
    let gust = 0.5 + 0.5 * sin(t * 0.7 + dot(at.xz, vec2<f32>(0.23, 0.19)));
    return vec2<f32>(0.8, 0.6) * (0.1 + 0.16 * gust * sin(t * 2.3 + at.x * 1.9 + at.z * 1.3)) + vec2<f32>(sin(t * 4.1 + at.x * 9.0), sin(t * 3.7 + at.z * 8.0)) * 0.05;
}

struct Blade {
    at: vec3<f32>,
    was: vec3<f32>,
    n: vec3<f32>,
    colour: vec4<f32>,
}

fn mown(m: vec2<f32>) -> vec4<f32> {
    let texel = vec2<i32>(m * place.x);
    return textureLoad(lawn, clamp(texel, vec2<i32>(0), vec2<i32>(textureDimensions(lawn)) - 1), 0) * 255.0;
}

fn nothing() -> Blade {
    var o: Blade;
    o.at = vec3<f32>(0.0, -1e5, 0.0);
    o.was = o.at;
    o.n = vec3<f32>(0.0, 1.0, 0.0);
    o.colour = vec4<f32>(0.0);
    return o;
}

fn bloom(root: vec2<f32>, base: vec3<f32>, shape: vec2<f32>, tag: vec2<f32>, hue: vec3<f32>, len: f32, away: f32) -> Blade {
    var o = nothing();
    let kind = u32(tag.x) - 2u;
    let wild = fract(tag.x);
    let patch_of = vec3<f32>(vnoise(root * 0.21 + 3.0) * 0.7 + vnoise(root * 0.9 + 8.0) * 0.3, vnoise(root * 0.14 + 40.0), vnoise(root * 0.3 + 90.0) * 0.6 + vnoise(root * 1.1 + 20.0) * 0.4);
    if (patch_of[kind] < array<f32, 3>(0.6, 0.6, 0.56)[kind] || place.w < 0.4 || away > 24.0) {
        return o;
    }
    let size = array<f32, 3>(0.008, 0.0095, 0.013)[kind] * (0.8 + 0.4 * wild) * (1.0 + away * 0.03) * (1.0 - smoothstep(16.0, 24.0, away));
    let rise = len * array<f32, 3>(0.62, 0.8, 0.55)[kind] * (0.7 + 0.4 * wild) + 0.006;
    let d = length(shape);
    let a = tag.y * 6.2832;
    let q = vec2<f32>(shape.x * cos(a) - shape.y * sin(a), shape.x * sin(a) + shape.y * cos(a));
    let sway = breeze(base, clock.time) * rise * 0.4;
    let tilt = vec2<f32>(wild - 0.5, tag.y - 0.5) * 0.7;
    o.at = base + vec3<f32>(q.x * size + sway.x, rise + (dot(q, tilt) + select(0.1, -0.25, kind == 0u) * d) * size, q.y * size + sway.y);
    o.was = o.at;
    o.n = normalize(vec3<f32>(-tilt.x, 1.4, -tilt.y));
    let rim = smoothstep(0.1, 0.6, d);
    let tints = array<vec3<f32>, 3>(mix(vec3<f32>(0.7, 0.42, 0.04), vec3<f32>(0.75, 0.74, 0.7), rim), mix(vec3<f32>(0.72, 0.36, 0.01), vec3<f32>(0.8, 0.55, 0.03), rim), hue * mix(vec3<f32>(0.9, 1.15, 0.8), vec3<f32>(0.55, 0.85, 0.55), rim));
    o.colour = vec4<f32>(tints[kind], 0.9);
    return o;
}

fn blade(origin: vec3<f32>, seed: vec3<f32>, shape: vec2<f32>, tag: vec2<f32>) -> Blade {
    var o = nothing();
    let root = origin.xz + seed.xz;
    let grain = seed.y / 5.0 + 0.5;
    let spill = vec2<f32>(hash2(root * 331.0) - 0.5, hash2(root * 173.0 + 7.0) - 0.5) * 0.16;
    let m = vec2<f32>(root.x, -root.y);
    let cover = mown(m + spill * 0.6);
    let inside = m.x > 0.0 && m.y > 0.0 && m.x < place.y && m.y < place.z;
    let hill = terrain(m);
    let base = vec3<f32>(root.x, hill.x + cover.b / 510.0 - 0.004, root.y);
    if (drain_cut.w > 0.0 && base.y > drain_cut.z && distance(root, drain_cut.xy) < drain_cut.w) {
        return o;
    }
    let away = distance(base, view.world_position);
    let ring = u32(shape.y * 0.5);
    let flower = tag.x >= 2.0;
    let fade = 1.0 - smoothstep(56.0, 79.0, away);
    let near = smoothstep(5.5, 10.5, away);
    let middle = smoothstep(16.0, 25.5, away);
    let share = array<f32, 3>(1.0 - near, near * (1.0 - middle), middle)[ring];
    let rank = hash2(root * 977.0 + 3.0);
    if (!inside || cover.g < 4.0 || (!flower && rank > share)) {
        return o;
    }
    if (away < 30.0) {
        let g = m * place.x - 0.5;
        let f = fract(g);
        let c = floor(g) + 0.5;
        let grown = vec4<f32>(f32(mown(c / place.x).g >= 4.0), f32(mown((c + vec2<f32>(1.0, 0.0)) / place.x).g >= 4.0), f32(mown((c + vec2<f32>(0.0, 1.0)) / place.x).g >= 4.0), f32(mown((c + vec2<f32>(1.0, 1.0)) / place.x).g >= 4.0));
        if (mix(mix(grown.x, grown.y, f.x), mix(grown.z, grown.w, f.x), f.y) < 0.3 + 0.4 * hash2(root * 613.0 + 1.0)) {
            return o;
        }
    }
    let clump = vnoise(root * 3.1);
    let thin = 1.0 - 0.75 * smoothstep(0.7, 0.86, vnoise(root * 0.37 + 11.0) * 0.6 + vnoise(root * 1.7 + 2.0) * 0.4);
    let rough = smoothstep(0.62, 0.8, vnoise(root * 0.7 + 19.0)) * smoothstep(0.5, 0.75, vnoise(root * 6.0 + 4.0));
    var len = cover.g / 1000.0 * (0.4 + 0.45 * tag.x + 0.4 * clump) * (0.6 + 0.8 * vnoise(root * 0.33 + 60.0)) * (1.0 + 0.5 * rough) * fade;
    let hue = hues[u32(cover.r)].rgb;
    if (flower) {
        return bloom(root, base, shape, tag, hue, cover.g / 1000.0, away);
    }
    let step = 1.6 / place.x;
    var edge = vec2<f32>(0.0);
    if (away < 22.0) {
        edge = vec2<f32>(f32(mown(m + vec2<f32>(step, 0.0)).g < 4.0) - f32(mown(m - vec2<f32>(step, 0.0)).g < 4.0), f32(mown(m - vec2<f32>(0.0, step)).g < 4.0) - f32(mown(m + vec2<f32>(0.0, step)).g < 4.0));
    }
    let border = min(length(edge), 1.0);
    len = len * (1.0 + border * (0.2 + 1.5 * clump * tag.x * smoothstep(0.35, 0.7, vnoise(root * 1.3 + 71.0)))) * smoothstep(0.0, 0.15, share * mix(thin, 1.0, border) - rank);
    if (len < 0.004) {
        return o;
    }
    let a = tag.y * 6.2832 + clump * 2.0;
    var dir = vec2<f32>(cos(a), sin(a));
    dir = normalize(dir + edge * 1.3 + vec2<f32>(0.001));
    let across = vec3<f32>(-dir.y, 0.0, dir.x);
    let t = fract(shape.y * 0.5) * 2.0;
    let wide = (0.0019 + 0.0016 * grain + 0.0012 * rough) * (1.0 + min(away * 0.11, 7.5)) * (0.8 + len * 4.0);
    let w = wide * (1.0 - t * t * 0.85) * shape.x;
    let lean = 0.25 + 0.55 * grain + 0.45 * border;
    let reach = len * t * t * lean;
    var press = vec2<f32>(0.0);
    let off = root - player.xz;
    let d = length(off);
    if (d < player.w && abs(base.y - player.y) < 0.3) {
        press = off / max(d, 0.02) * (1.0 - d / player.w) * 1.5;
    }
    let rise = len * t * (1.0 - 0.3 * lean * t) * (1.0 - 0.6 * min(length(press), 1.0));
    let spine = base + vec3<f32>(dir.x * reach, rise, dir.y * reach) + vec3<f32>(press.x, 0.0, press.y) * len * t;
    let now = breeze(base, clock.time) * len * t * t;
    let before = breeze(base, clock.time - clock.delta_time) * len * t * t;
    o.at = spine + across * w + vec3<f32>(now.x, 0.0, now.y);
    o.was = spine + across * w + vec3<f32>(before.x, 0.0, before.y);
    let up = normalize(vec3<f32>(-hill.y, 1.0, hill.z));
    let leafy = normalize(vec3<f32>(-dir.x * (0.3 + t), 0.7, -dir.y * (0.3 + t)) + across * shape.x * 0.5);
    o.n = normalize(mix(up, leafy, 0.8 * fade));
    let broad = vnoise(root * 0.11) * 0.6 + vnoise(root * 0.43 + 5.0) * 0.4;
    var tint = hue * (0.8 + 0.4 * broad) * mix(vec3<f32>(0.84, 0.98, 0.9), vec3<f32>(1.18, 1.03, 0.8), smoothstep(0.25, 0.75, vnoise(root * 0.23 + 31.0) * 0.6 + vnoise(root * 1.1 + 47.0) * 0.4));
    tint = tint * mix(vec3<f32>(0.6, 0.72, 0.54), vec3<f32>(1.3, 1.22, 1.06), tag.x);
    tint = tint * mix(vec3<f32>(1.0), vec3<f32>(0.8, 0.95, 0.85), rough);
    tint = mix(tint, tint * vec3<f32>(1.34, 1.02, 0.66), 0.55 * smoothstep(0.58, 0.82, vnoise(root * 0.17 + 77.0) * 0.7 + vnoise(root * 0.9 + 13.0) * 0.3));
    tint = mix(tint, vec3<f32>(0.36, 0.28, 0.12), 0.45 * (1.0 - thin));
    if (tag.y > 0.93) {
        tint = mix(tint, vec3<f32>(0.4, 0.3, 0.12), 0.6);
    }
    tint = mix(vec3<f32>(dot(tint, vec3<f32>(0.3, 0.6, 0.1))), tint, 0.84);
    let shade = mix(0.42, 1.22, t);
    o.colour = vec4<f32>(tint * mix(1.0, shade, fade), mix(1.0, mix(0.45, 1.0, t), fade));
    return o;
}

@vertex
fn vertex(raw: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let v = decompress_vertex(raw, raw.instance_index);
    let model = mesh_functions::get_world_from_local(raw.instance_index);
    let b = blade(model[3].xyz, v.position, v.uv, v.uv_b);
    out.world_position = vec4<f32>(b.at, 1.0);
    out.position = position_world_to_clip(b.at);
    out.uv = b.colour.rg;
    out.uv_b = b.colour.ba;
@if(!PREPASS_PIPELINE)
    out.world_normal = b.n;
@if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS)
    out.world_normal = b.n;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS)
    out.previous_world_position = vec4<f32>(b.was, 1.0);
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = raw.instance_index;
    return out;
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    var out: FragmentOutput;
@if(NORMAL_PREPASS)
    out.normal = vec4<f32>(normalize(in.world_normal) * 0.5 + 0.5, 1.0);
@if(MOTION_VECTOR_PREPASS) {
    let now = view.unjittered_clip_from_world * in.world_position;
    let was = previous_view_uniforms.unjittered_clip_from_world * in.previous_world_position;
    out.motion_vector = (now.xy / now.w - was.xy / was.w) * vec2<f32>(0.5, -0.5);
}
    return out;
}

@if(!PREPASS_PIPELINE)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, true);
    pbr_input.N = normalize(in.world_normal);
    pbr_input.world_normal = pbr_input.N;
    pbr_input.material.base_color = vec4<f32>(in.uv, in.uv_b.x, 1.0);
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * in.uv_b.y;
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * in.uv_b.y * 0.5;
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
