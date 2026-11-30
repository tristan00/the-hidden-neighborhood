import bevy_pbr::render::mesh_view_bindings::view;
@if(PREPASS_PIPELINE)
import bevy_render::globals::Globals;
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::mesh_view_bindings::globals as clock;
@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::VertexOutput;
@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS)
import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions;
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
};

@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> clock: Globals;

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

fn bald(tag: vec2<f32>, p: vec2<f32>, at: vec2<f32>, px: f32) -> bool {
    if (tag.x < 6.5 || tag.x > 7.5 || tag.y > 0.97) {
        return false;
    }
    let grain = fract(52.9829189 * fract(dot(at + 5.588238 * f32(clock.frame_count % 64u), vec2<f32>(0.06711056, 0.00583715))));
    let strand = vnoise(vec2<f32>(p.x * 900.0 + 0.4 * vnoise(p * 90.0), p.y * 16.0)) * 0.7 + vnoise(vec2<f32>(p.x * 2300.0, p.y * 30.0)) * 0.3;
    return mix(strand, grain, 0.25 + 0.6 * smoothstep(0.0004, 0.0016, px)) > tag.y;
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if (bald(in.uv_b, in.uv, in.position.xy, max(length(dpdx(in.uv)), length(dpdy(in.uv))))) {
        discard;
    }
    var out: FragmentOutput;
@if(NORMAL_PREPASS)
    out.normal = vec4<f32>(normalize(in.world_normal) * 0.5 + 0.5, 1.0);
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
@if(MOTION_VECTOR_PREPASS) {
    let now = view.unjittered_clip_from_world * in.world_position;
    let was = previous_view_uniforms.unjittered_clip_from_world * in.previous_world_position;
    out.motion_vector = (now.xy / now.w - was.xy / was.w) * vec2<f32>(0.5, -0.5);
}
    return out;
}

@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    if (bald(in.uv_b, in.uv, in.position.xy, 1.0)) {
        discard;
    }
}

fn ridge(p: vec2<f32>) -> f32 {
    let r = vnoise(p) * 2.0 - 1.0;
    return 1.0 - pow(abs(r), 1.4) * 1.25;
}

fn creases(p: vec2<f32>) -> f32 {
    let warp = vec2<f32>(vnoise(p * 9.0), vnoise(p * 9.0 + 31.0)) - 0.5;
    let q = p + warp * 0.05;
    return 0.6 * ridge(vec2<f32>(q.x * 9.0 + q.y * 6.0, q.y * 24.0 - q.x * 5.0)) + 0.4 * ridge(vec2<f32>(q.x * 30.0 - q.y * 14.0, q.y * 42.0 + q.x * 17.0 + 7.0));
}

struct Weave {
    height: f32,
    tone: f32,
}

fn weave(kind: u32, p: vec2<f32>) -> Weave {
    var w: Weave;
    w.tone = 1.0;
    switch kind {
        case 0u: {
            w.height = 0.0001 * vnoise(p * 900.0) + 0.00005 * vnoise(p * 220.0);
            w.tone = 0.94 + 0.12 * vnoise(p * 110.0);
        }
        case 2u: {
            let d = sin((p.x + p.y) * 4200.0);
            let slub = vnoise(vec2<f32>(p.x * 1400.0, p.y * 90.0));
            w.height = 0.00012 * d;
            w.tone = 0.78 + 0.16 * d + 0.34 * slub;
        }
        case 3u: {
            let rib = abs(sin(p.x * 900.0 + 0.5 * sin(p.y * 1400.0)));
            w.height = 0.0007 * rib + 0.0002 * sin(p.y * 1400.0);
            w.tone = 0.72 + 0.36 * rib + 0.14 * (vnoise(p * 260.0) - 0.5);
        }
        case 4u: {
            w.height = 0.00008 * sin(p.x * 3000.0) * sin(p.y * 3000.0);
        }
        case 5u: {
            let g = vnoise(p * 420.0) * 0.6 + vnoise(p * 1100.0) * 0.4;
            w.height = 0.00035 * g;
            w.tone = 0.86 + 0.28 * vnoise(p * 45.0);
        }
        case 7u: {
            let q = vec2<f32>(p.x + 0.003 * vnoise(p * 60.0), p.y);
            let s = vnoise(vec2<f32>(q.x * 420.0, q.y * 11.0)) * 0.5 + vnoise(vec2<f32>(q.x * 1150.0 + 9.0, q.y * 23.0)) * 0.5;
            w.height = 0.0007 * s;
            w.tone = 0.66 + 0.68 * s;
        }
        default: {
            let t = sin(p.x * 3600.0 + p.y * 2100.0);
            w.height = 0.00007 * t;
            w.tone = 0.96 + 0.05 * t + 0.1 * (vnoise(vec2<f32>(p.x * 500.0, p.y * 160.0)) - 0.5);
        }
    }
    return w;
}

fn band(x: f32, lo: f32, hi: f32, soft: f32) -> f32 {
    return smoothstep(lo - soft, lo + soft, x) * (1.0 - smoothstep(hi - soft, hi + soft, x));
}

fn printed(pattern: u32, p: vec2<f32>, c: vec3<f32>, px: f32) -> vec3<f32> {
    let other = select(vec3<f32>(0.66, 0.64, 0.6), c * 0.28 + vec3<f32>(0.006, 0.008, 0.014), pattern >= 10u);
    switch pattern % 10u {
        case 1u: {
            let x = fract(p.y / 0.042);
            return mix(c, other, band(x, 0.3, 0.62, px / 0.042));
        }
        case 2u: {
            let a = fract(p.x / 0.06);
            let b = fract(p.y / 0.06);
            let s = px / 0.06;
            let k = c * mix(1.0, 0.5, 0.5 * band(a, 0.1, 0.55, s) + 0.5 * band(b, 0.1, 0.55, s));
            return mix(k, other, 0.6 * max(band(a, 0.72, 0.79, s), band(b, 0.72, 0.79, s)));
        }
        case 3u: {
            return mix(c, other, 0.4 * band(fract(p.x / 0.019), 0.42, 0.56, px / 0.019));
        }
        case 4u: {
            let s = px / 0.014;
            return mix(c, other, 0.4 * band(fract(p.x / 0.014), 0.25, 0.75, s) + 0.4 * band(fract(p.y / 0.014), 0.25, 0.75, s));
        }
        case 5u: {
            let i = floor(p / 0.034);
            let o = vec2<f32>(hash2(i), hash2(i + 17.0)) * 0.5 + 0.25;
            let d = fract(p / 0.034) - o;
            let a = atan2(d.y, d.x);
            let r = length(d) / (0.2 + 0.06 * cos(a * 5.0 + hash2(i) * 6.0));
            let leaf = length((d + vec2<f32>(0.16, 0.2)) * vec2<f32>(1.6, 3.4));
            var k = mix(c, c * vec3<f32>(0.4, 0.75, 0.45) + vec3<f32>(0.0, 0.03, 0.0), 1.0 - smoothstep(0.22, 0.28, leaf));
            k = mix(k, mix(other, vec3<f32>(0.7, 0.28, 0.22), step(0.5, hash2(i + 5.0))), 1.0 - smoothstep(0.9, 1.05, r));
            return mix(k, vec3<f32>(0.75, 0.55, 0.12), 1.0 - smoothstep(0.2, 0.35, r));
        }
        default: {
            return c;
        }
    }
}

@if(!PREPASS_PIPELINE)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let kind = u32(round(in.uv_b.x));
    let extra = in.uv_b.y;
    let p = in.uv;
    let n = normalize(in.world_normal) * select(-1.0, 1.0, is_front);
    let dx = dpdx(in.world_position.xyz);
    let dy = dpdy(in.world_position.xyz);
    let ux = dpdx(p);
    let uy = dpdy(p);
    let px = max(length(ux), length(uy)) + 1e-6;
    if (bald(in.uv_b, p, in.position.xy, px)) {
        discard;
    }
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    var col = pbr_input.material.base_color.rgb;
    let v = normalize(view.world_position - in.world_position.xyz);
    let facing = saturate(dot(n, v));
    var rough = 0.92;
    var shine = 0.3;
    var through = 0.0;
    var bend = vec2<f32>(0.0);
    let cloth = (kind >= 1u && kind <= 4u) || kind == 10u;
    if (kind == 8u) {
        let r = length(p);
        let a = atan2(p.y, p.x);
        let fibre = vnoise(vec2<f32>(a * 9.0, r * 8.0));
        let brown = vec3<f32>(0.07, 0.03, 0.014);
        let light = mix(vec3<f32>(0.06, 0.09, 0.12), vec3<f32>(0.06, 0.08, 0.04), step(0.75, extra));
        var iris = mix(brown, light, step(0.45, extra)) * (0.6 + 0.9 * fibre) * mix(1.5, 0.5, smoothstep(0.25, 0.5, r));
        iris = mix(vec3<f32>(0.004), iris, smoothstep(0.18, 0.23, r));
        col = mix(iris, col, smoothstep(0.5, 0.57, r));
        rough = 0.08;
        shine = 0.5;
    } else {
        var dense = 700.0;
        if (kind == 7u) {
            dense = 160.0;
        } else if (kind == 0u || kind == 5u || kind == 3u) {
            dense = 300.0;
        }
        let fine = 1.0 - smoothstep(0.15, 0.6, px * dense);
        if (fine > 0.0 && kind != 6u && kind != 9u) {
            let e = max(px * 0.7, select(0.00012, 0.0004, kind == 7u));
            let h = weave(kind, p);
            let g = vec2<f32>(weave(kind, p + vec2<f32>(e, 0.0)).height - h.height, weave(kind, p + vec2<f32>(0.0, e)).height - h.height) / e;
            bend += g * fine;
            col = col * mix(1.0, h.tone, fine);
        }
        if (cloth) {
            let slack = fract(extra);
            let e = max(px, 0.0015);
            let c0 = creases(p);
            let g = vec2<f32>(creases(p + vec2<f32>(e, 0.0)) - c0, creases(p + vec2<f32>(0.0, e)) - c0) / e;
            let near = 1.0 - smoothstep(0.006, 0.03, px);
            bend += g * 0.0036 * slack * near;
            col = printed(u32(floor(extra)), p, col, px);
            col = col * mix(1.0, 0.86 + 0.24 * c0, slack * near);
            col = col * (0.95 + 0.1 * vnoise(p * 5.0));
            rough = select(0.92, 0.5, kind == 4u);
            shine = select(0.2, 0.4, kind == 4u);
            col += col * 0.5 * pow(1.0 - facing, 3.0) * select(1.0, 0.2, kind == 4u);
        }
        if (kind == 0u) {
            rough = mix(0.58, 0.42, fract(extra));
            let aged = floor(extra) * (1.0 - smoothstep(0.0006, 0.003, px));
            if (aged > 0.0) {
                let q = vec2<f32>(p.x * 26.0, p.y * 210.0 + 2.0 * vnoise(p * 60.0));
                let line = vnoise(q);
                bend.y += (vnoise(q + vec2<f32>(0.0, 0.15)) - line) * 1400.0 * 0.0001 * aged;
                col = col * (1.0 - 0.04 * aged * (1.0 - smoothstep(0.15, 0.55, line)));
                col = col * (1.0 - 0.03 * aged * smoothstep(0.72, 0.85, vnoise(p * 240.0)));
            }
            shine = 0.36;
            through = 0.1;
            let blotch = vnoise(p * 34.0) * 0.6 + vnoise(p * 90.0 + 11.0) * 0.4;
            col = col * mix(vec3<f32>(0.97, 1.02, 1.02), vec3<f32>(1.04, 0.95, 0.94), blotch);
            col += col * vec3<f32>(0.2, 0.09, 0.06) * pow(1.0 - facing, 2.0);
        } else if (kind == 5u) {
            rough = 0.46;
            shine = 0.45;
        } else if (kind == 6u) {
            rough = mix(0.35, 0.85, extra);
            shine = 0.4;
        } else if (kind == 7u) {
            let clump = vnoise(vec2<f32>(p.x * 150.0, p.y * 6.0));
            let e = 0.0006;
            bend.x += (vnoise(vec2<f32>((p.x + e) * 150.0, p.y * 6.0)) - clump) / e * 0.0016 * (1.0 - smoothstep(0.002, 0.012, px));
            col = col * mix(1.0, 0.62 + 0.76 * clump, 1.0 - smoothstep(0.003, 0.015, px));
            rough = 0.6;
            shine = 0.26;
            col += col * 0.4 * pow(1.0 - facing, 3.0);
            through = 0.1;
        } else if (kind == 9u) {
            rough = 0.35;
            col = col * (1.0 + 0.25 * step(0.5, fract(p.x * 120.0 + p.y * 120.0)) * (1.0 - smoothstep(0.002, 0.006, px)));
        }
    }
    let cx = cross(dy, n);
    let cy = cross(n, dx);
    let det = dot(dx, cx);
    if (abs(det) > 1e-12) {
        let slope = ((cx * ux.x + cy * uy.x) * bend.x + (cx * ux.y + cy * uy.y) * bend.y) / det;
        pbr_input.N = normalize(n - slope * min(1.0, 0.9 / max(length(slope), 1e-4)));
    }
    pbr_input.material.base_color = vec4<f32>(max(col, vec3<f32>(0.0)), 1.0);
    pbr_input.material.perceptual_roughness = rough;
    pbr_input.material.reflectance = vec3<f32>(shine);
    pbr_input.material.diffuse_transmission = through;
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
