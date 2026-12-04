
@if(PREPASS_PIPELINE)
import bevy_pbr::{prepass::{io::VertexOutput, bindings::previous_view_uniforms}, render::mesh_view_bindings::view};
@else
import bevy_pbr::render::{
    mesh_view_bindings::{view, lights, fog},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;

const PI: f32 = 3.14159265;

struct Lamp {
    at: vec4<f32>,
    colour: vec4<f32>,
    room: vec4<f32>,
    doors: array<vec4<f32>, 3>,
    beyond: vec4<f32>,
}

@group(3) @binding(100) var<uniform> weather: vec4<f32>;
@group(3) @binding(101) var<uniform> lamps: array<Lamp, 32>;
@group(3) @binding(102) var<uniform> well: array<vec4<f32>, 2>;
@group(3) @binding(103) var<uniform> cut: vec4<f32>;
@group(3) @binding(104) var<uniform> kinds: array<array<vec4<f32>, 2>, 44>;
@group(3) @binding(105) var tones: texture_2d_array<f32>;
@group(3) @binding(106) var taps: sampler;
@group(3) @binding(107) var details: texture_2d_array<f32>;
@group(3) @binding(108) var<uniform> drain_cut: vec4<f32>;
@group(3) @binding(109) var<uniform> drain_wells: array<array<vec4<f32>, 2>, 16>;

fn side(a: vec2<f32>, b: vec2<f32>, p: vec2<f32>) -> f32 {
    return (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
}

fn within(rooms: vec2<f32>, room: f32) -> bool {
    return room > 0.5 && (abs(rooms.x - room) < 0.5 || abs(rooms.y - room) < 0.5);
}

fn in_well_obb(xz: vec2<f32>, b: array<vec4<f32>, 2>) -> bool {
    let d = xz - b[0].xy;
    return abs(dot(d, b[0].zw)) < b[1].x && abs(d.x * b[0].w - d.y * b[0].z) < b[1].y;
}

fn dug(w: vec3<f32>) -> bool {
    return well[1].z > w.y && in_well_obb(w.xz, well);
}

fn drain_clipped(w: vec3<f32>) -> bool {
    return drain_cut.w > 0.0 && w.y > drain_cut.z && length(w.xz - drain_cut.xy) < drain_cut.w;
}

fn drain_dug(w: vec3<f32>) -> bool {
    for (var i = 0; i < 16; i++) {
        let b = drain_wells[i];
        if (b[1].x <= 0.0) {
            break;
        }
        if (w.y > b[1].z && in_well_obb(w.xz, b)) {
            return true;
        }
    }
    return false;
}

fn veiled(w: vec3<f32>, at: vec2<f32>) -> bool {
    let n = normalize(cross(dpdx(w), dpdy(w)));
    let v = (view.view_from_world * vec4<f32>(w, 1.0)).xyz;
    let near = smoothstep(cut.x - cut.z, cut.x - 1.6 * cut.z, -v.z) * smoothstep(cut.y, 0.55 * cut.y, length(v.xy));
    let grain = fract(52.9829189 * fract(dot(at, vec2<f32>(0.06711056, 0.00583715))));
    return cut.x > 0.0 && abs(n.y) < 0.8 && 0.96 * near > grain;
}

@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    if (dug(in.world_position.xyz) || drain_clipped(in.world_position.xyz) || drain_dug(in.world_position.xyz)) {
        discard;
    }
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    if (dug(in.world_position.xyz) || drain_clipped(in.world_position.xyz) || drain_dug(in.world_position.xyz)) {
        discard;
    }
@if(NORMAL_PREPASS) {
    if (veiled(in.world_position.xyz, in.position.xy)) {
        discard;
    }
}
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
fn mirrored(r: vec3<f32>, w: vec3<f32>, rough: f32) -> vec3<f32> {
    let h = fog.base_color.rgb * 1.7;
    let a = atan2(r.z, r.x);
    let place = floor(w.x / 40.0) * 3.1 + floor(w.z / 40.0) * 7.7;
    let top = 0.05 + 0.2 * vnoise(vec2<f32>(a * 4.0 + place, place)) + 0.06 * vnoise(vec2<f32>(a * 22.0, place)) ;
    let sky = mix(h, h * vec3<f32>(0.34, 0.5, 0.86), smoothstep(0.0, 0.7, r.y));
    let block = h * vec3<f32>(0.15, 0.17, 0.12) * (0.55 + 0.9 * vnoise(vec2<f32>(a * 34.0, r.y * 46.0)));
    let soft = 0.06 + rough * 0.5;
    let up = mix(block, sky, smoothstep(top - soft, top + soft, r.y));
    return mix(h * vec3<f32>(0.2, 0.2, 0.19) * smoothstep(-1.0, 0.1, r.y), up, smoothstep(-soft, soft * 0.5, r.y));
}

@if(!PREPASS_PIPELINE)
fn skyline(r: vec3<f32>, w: vec3<f32>) -> vec3<f32> {
    let h = fog.base_color.rgb * 1.7;
    let reach = max(length(r.xz), 0.05);
    let p = w.xz + r.xz / reach * 13.0;
    let high = 0.7 + r.y / reach * 13.0;
    let drift = vnoise(r.xz / max(r.y + 0.25, 0.1) * 1.4 + 40.0);
    let sky = mix(h * 1.15, h * vec3<f32>(0.36, 0.52, 0.86), smoothstep(0.0, 0.7, r.y)) * (0.85 + 0.45 * drift * drift);
    let wall = h * mix(vec3<f32>(0.17, 0.16, 0.14), vec3<f32>(0.5, 0.46, 0.42), smoothstep(0.42, 0.6, vnoise(p * 0.3))) * (0.75 + 0.5 * vnoise(vec2<f32>(p.x + p.y, high) * 0.8));
    let street = mix(h * vec3<f32>(0.11, 0.14, 0.09), wall, smoothstep(0.9, 1.7, high));
    let top = 2.5 + 5.5 * vnoise(p * 0.1);
    let under = smoothstep(0.1, 1.8, 0.7 / max(-r.y, 0.02) * reach);
    let ground = h * vec3<f32>(0.27, 0.27, 0.26) * mix(0.3, 1.0, under);
    return mix(ground, mix(street, sky, smoothstep(top - 0.5, top + 0.5, high)), smoothstep(-0.06, 0.0, r.y));
}

@if(!PREPASS_PIPELINE)
fn indoors(base: vec3<f32>, rough: f32, n: vec3<f32>, w: vec3<f32>, rooms: vec2<f32>, glow: f32) -> vec3<f32> {
    let v = normalize(view.world_position - w);
    let sky = lights.ambient_color.rgb * (1.0 - weather.y) * mix(1.3, 10.0, weather.w);
    let grey = dot(sky, vec3<f32>(0.3, 0.6, 0.1));
    var diffuse = mix(sky, vec3<f32>(grey * 1.04, grey, grey * 0.94), 0.7) * (0.82 + 0.18 * n.y);
    var shine = vec3<f32>(0.0);
    var on = 0.0;
    let gloss = 2.0 / max(pow(rough, 4.0), 0.002) - 2.0;
    for (var i = 0; i < i32(weather.z); i++) {
        let mine = within(rooms, lamps[i].room.x);
        if (mine) {
            on = max(on, lamps[i].room.y);
        }
        let to = lamps[i].at.xyz - w;
        let d2 = dot(to, to);
        let r2 = lamps[i].at.w * lamps[i].at.w;
        if (d2 >= r2) {
            continue;
        }
        var seen = mine;
        for (var k = 0; k < 3; k++) {
            if (!seen && within(rooms, lamps[i].beyond[k])) {
                let a = lamps[i].doors[k].xy;
                let b = lamps[i].doors[k].zw;
                let dp = side(a, b, w.xz);
                let dq = side(a, b, lamps[i].at.xz);
                seen = dp * dq < 0.0 && side(w.xz, lamps[i].at.xz, a) * side(w.xz, lamps[i].at.xz, b) < 0.0 && mix(w.y, lamps[i].at.y, dp / (dp - dq)) < lamps[i].room.z;
            }
        }
        if (!seen) {
            continue;
        }
        let l = to * inverseSqrt(d2);
        let reach = saturate(1.0 - d2 * d2 / (r2 * r2));
        let c = lamps[i].colour.rgb * (max(dot(n, l), 0.0) * reach * reach / max(d2, 0.04));
        diffuse += c / PI;
        shine += c * pow(max(dot(n, normalize(l + v)), 0.0), gloss) * (gloss + 2.0) * 0.005;
    }
    return (base * diffuse + shine) * view.exposure + base * glow * on;
}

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

struct Tap {
    tone: vec3<f32>,
    joint: f32,
    bend: vec3<f32>,
    rough: f32,
    ao: f32,
}

struct Slope {
    x: vec3<f32>,
    y: vec3<f32>,
}

const X = vec3<f32>(1.0, 0.0, 0.0);
const Y = vec3<f32>(0.0, 1.0, 0.0);
const Z = vec3<f32>(0.0, 0.0, 1.0);

fn blend(a: Tap, b: Tap, k: f32) -> Tap {
    var o: Tap;
    o.tone = mix(a.tone, b.tone, k);
    o.joint = mix(a.joint, b.joint, k);
    o.bend = mix(a.bend, b.bend, k);
    o.rough = mix(a.rough, b.rough, k);
    o.ao = mix(a.ao, b.ao, k);
    return o;
}

fn smooth_kind(kind: u32) -> bool {
    return kind == 31u || kind == 32u || kind == 35u || kind == 41u || kind == 42u || kind == 43u;
}

fn take(layer: u32, p: vec2<f32>, size: vec2<f32>, t: vec3<f32>, b: vec3<f32>, s: Slope) -> Tap {
    let gx = vec2<f32>(dot(s.x, t), dot(s.x, b)) / size;
    let gy = vec2<f32>(dot(s.y, t), dot(s.y, b)) / size;
    let tone = textureSampleGrad(tones, taps, p / size, layer, gx, gy);
    let d = textureSampleGrad(details, taps, p / size, layer, gx, gy);
    let n = d.xy * 2.0 - 1.0;
    var o: Tap;
    o.tone = tone.rgb * 2.0;
    o.joint = tone.a;
    o.bend = t * n.x + b * n.y;
    o.rough = d.z;
    o.ao = d.w;
    return o;
}

fn mottled(layer: u32, p: vec2<f32>, size: vec2<f32>, t: vec3<f32>, b: vec3<f32>, s: Slope) -> Tap {
    let a = take(layer, p, size, t, b, s);
    let c = 0.79863551;
    let z = 0.60181502;
    let q = vec2<f32>(p.x * c + p.y * z, p.y * c - p.x * z) + vec2<f32>(0.37, 0.71);
    let e = take(layer, q, size * 1.37, t * c + b * z, b * c - t * z, s);
    return blend(a, e, smoothstep(0.3, 0.7, vnoise(p * 0.45) * 0.6 + vnoise(p * 1.7 + 9.0) * 0.4));
}

fn around(layer: u32, w: vec3<f32>, n: vec3<f32>, size: vec2<f32>, s: Slope) -> Tap {
    var k = pow(abs(n), vec3<f32>(5.0));
    k = k / (k.x + k.y + k.z);
    var o = take(layer, w.zy, size, Z, Y, s);
    if (k.x < 0.98) {
        o = blend(o, take(layer, w.xy, size, X, Y, s), k.z / max(k.x + k.z, 0.001));
        if (k.y > 0.03) {
            o = blend(o, take(layer, w.xz, size, X, Z, s), k.y);
        }
    }
    return o;
}

fn surface(kind: u32, variant: f32, w: vec3<f32>, n: vec3<f32>, s: Slope) -> Tap {
    let row = kinds[kind];
    let layer = u32(row[0].x + min(floor(variant * row[0].y), row[0].y - 1.0));
    var size = row[0].zw;
    let wrap = u32(row[1].x);
    if (kind == 3u || kind == 20u) {
        size = size * (1.0 + variant * 0.4);
    }
    if (wrap == 2u) {
        return around(layer, w, n, size, s);
    }
    var t: vec3<f32>;
    var b: vec3<f32>;
    if (abs(n.y) > 0.7 && wrap == 1u) {
        let a = variant * PI;
        t = vec3<f32>(cos(a), 0.0, -sin(a));
        b = vec3<f32>(sin(a), 0.0, cos(a));
    } else if (abs(n.y) > 0.97 || (wrap == 3u && n.y > 0.5)) {
        t = X;
        b = Z;
    } else {
        t = normalize(vec3<f32>(-n.z, 0.0, n.x));
        b = normalize(cross(n, t));
        if (b.y < 0.0) {
            b = -b;
        }
    }
    if (kind == 30u && variant > 0.5) {
        let k = t;
        t = b;
        b = k;
    }
    var p = vec2<f32>(dot(w, t), dot(w, b));
    if (abs(n.y) < 0.3 && kind != 30u) {
        p.y = w.y;
    }
    if (wrap == 3u) {
        return mottled(layer, p, size, t, b, s);
    }
    return take(layer, p, size, t, b, s);
}

@if(!PREPASS_PIPELINE)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    var s: Slope;
    let sharp = exp2(view.mip_bias);
    s.x = dpdx(in.world_position.xyz) * sharp;
    s.y = dpdy(in.world_position.xyz) * sharp;
    if (veiled(in.world_position.xyz, in.position.xy) || dug(in.world_position.xyz) || drain_clipped(in.world_position.xyz) || drain_dug(in.world_position.xyz)) {
        discard;
    }
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    var gloss = vec2<f32>(0.0);
    var glow = 0.0;
    var rooms = vec2<f32>(0.0);
    var coat = 0.0;
    var alpha = 1.0;

@if(VERTEX_UVS_B) {
    rooms = in.uv_b;
}

@if(VERTEX_UVS_A) {
    let kind = u32(round(in.uv.x));
    let variant = in.uv.y;
    let w = in.world_position.xyz;
    let n = normalize(in.world_normal);
    let base = pbr_input.material.base_color.rgb;
    var col = base;
    pbr_input.N = n;
    if (smooth_kind(kind)) {
        pbr_input.material.perceptual_roughness = variant;
        pbr_input.material.metallic = kinds[kind][1].y;
        if (kind == 43u) {
            let dust = saturate((1.0 - pbr_input.material.base_color.a) * (0.5 + 1.2 * vnoise(w.xy * 9.0 + w.z * 7.0) * vnoise(w.zy * 37.0 + w.x * 29.0) + 0.5 * vnoise(vec2<f32>(dot(w.xz, vec2<f32>(n.z, -n.x)) * 60.0, w.y * 4.0))));
            let facing = saturate(dot(n, normalize(view.world_position - w)));
            let flop = mix(1.0, 0.55 + 0.75 * facing, variant);
            col = mix(base * flop, vec3<f32>(0.2, 0.17, 0.13), dust);
            pbr_input.material.perceptual_roughness = mix(mix(0.5, 0.36, variant), 0.85, dust);
            pbr_input.material.metallic = 0.5 * variant * (1.0 - dust);
            pbr_input.material.clearcoat = pbr_input.material.clearcoat * (1.0 - dust);
            gloss = vec2<f32>(0.09, 1.0 - 0.9 * dust);
            coat = 1.0;
        } else if (kind == 41u) {
            pbr_input.material.reflectance = vec3<f32>(0.75);
            alpha = pbr_input.material.base_color.a;
            coat = f32(alpha < 0.99);
            gloss = vec2<f32>(0.14, 1.0 - variant);
        } else if (variant <= 0.35) {
            gloss = vec2<f32>(select(0.075, 0.6, kind == 32u), 1.0 - variant);
        }
    } else if (kind == 28u) {
        glow = variant * 4.0;
    } else if (kind == 29u) {
        col = base * (0.08 + 0.92 * weather.w);
        pbr_input.material.emissive = vec4<f32>(base * weather.w * 1.4, 0.0);
    } else {
        let tap = surface(kind, variant, w, n, s);
        var tone = tap.tone;
        if (kinds[kind][1].x > 2.5) {
            let g = w.xz + w.y;
            let broad = vnoise(g * 0.11) * 0.6 + vnoise(g * 0.43 + 5.0) * 0.4;
            tone = tone * (0.86 + 0.28 * broad);
            if (kind == 18u) {
                tone = tone * mix(0.72, 1.0, smoothstep(18.0, 52.0, distance(w, view.world_position)));
                let mottle = vnoise(g * 0.08 + 19.0) * 0.65 + vnoise(g * 0.27 + 31.0) * 0.35;
                tone = tone * mix(vec3<f32>(0.82, 0.90, 0.76), vec3<f32>(1.06, 0.98, 0.80), mottle);
                let dry = smoothstep(0.52, 0.82, vnoise(g * 0.14 + 77.0) * 0.65 + vnoise(g * 0.75 + 13.0) * 0.35);
                tone = tone * mix(vec3<f32>(1.0), vec3<f32>(1.18, 0.96, 0.68), 0.65 * dry);
            }
        } else if (abs(n.y) < 0.3) {
            let streak = vnoise(vec2<f32>(dot(w.xz, vec2<f32>(-n.z, n.x)) * 1.3, w.y * 0.14));
            tone = tone * (0.93 + 0.1 * streak + 0.05 * vnoise(w.xz * 0.31 + w.y * 0.4));
            if (kind == 5u) {
                let u_ax = dot(w.xz, vec2<f32>(-n.z, n.x));
                let px = fract(u_ax / 2.4);
                let py = fract(w.y / 3.0);
                let seam = max(1.0 - smoothstep(0.004, 0.014, min(px, 1.0 - px)), 1.0 - smoothstep(0.004, 0.014, min(py, 1.0 - py)));
                let panel_id = hash2(vec2<f32>(floor(u_ax / 2.4), floor(w.y / 3.0)));
                tone = tone * (0.92 + 0.16 * panel_id) * (1.0 - 0.32 * seam);
            }
        }
        col = base * tone;
        let j = kinds[kind][1].z;
        var joint = base * j;
        if (j < 0.0) {
            let lum = dot(base, vec3<f32>(0.33));
            joint = mix(vec3<f32>(0.72, 0.70, 0.66), vec3<f32>(0.30, 0.28, 0.26), smoothstep(0.28, 0.52, lum));
        }
        col = mix(col, joint, tap.joint * 0.92);
        if (kind == 12u || kind == 13u || kind == 14u || kind == 24u || (kind == 5u && n.y > 0.7)) {
            col = col * 0.66;
        }
        if (kind >= 11u && kind <= 17u && n.y > 0.6) {
            let p = w.xz;
            let near = 1.0 - smoothstep(14.0, 45.0, distance(w, view.world_position));
            col = col * (1.0 - 0.22 * smoothstep(0.66, 0.84, vnoise(p * 0.8 + 9.0) * 0.6 + vnoise(p * 2.9) * 0.4));
            if (kind == 11u) {
                let warp = vec2<f32>(vnoise(p * 1.3), vnoise(p * 1.3 + 17.0));
                let ridge = abs(vnoise(p * 0.3 + warp * 0.3) * 0.7 + vnoise(p * 1.1 + warp) * 0.3 - 0.5);
                let worn = smoothstep(0.6, 0.72, vnoise(p * 0.08 + 40.0));
                col = col * (1.0 - 0.4 * smoothstep(0.006, 0.002, ridge) * worn * near);
                let cell = p / vec2<f32>(3.7, 2.6) + vnoise(p * 0.05) * 2.0;
                let rim = min(min(fract(cell.x), 1.0 - fract(cell.x)), min(fract(cell.y), 1.0 - fract(cell.y)));
                let mend = step(0.95, hash2(cell)) * smoothstep(0.1, 0.12, rim);
                col = col * (1.0 - 0.24 * mend) * (1.0 - 0.45 * step(0.95, hash2(cell)) * smoothstep(0.035, 0.015, abs(rim - 0.11)) * near);
            }
        }
        pbr_input.material.perceptual_roughness = tap.rough;
        pbr_input.material.metallic = kinds[kind][1].y;
        pbr_input.N = normalize(n + tap.bend);
        pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * tap.ao;
        pbr_input.specular_occlusion = pbr_input.specular_occlusion * tap.ao;
    }
    if (weather.y == 0.0 && weather.w > 0.0) {
        let open = smoothstep(0.2, 0.9, n.y) * weather.w;
        let soak = weather.w * mix(0.25, 1.0, smoothstep(0.0, 0.6, n.y));
        let pool = open * smoothstep(0.56, 0.7, vnoise(w.xz * 0.5) * 0.7 + vnoise(w.xz * 1.9 + 4.0) * 0.3) * f32(kind >= 11u && kind <= 17u);
        col = col * mix(1.0, 0.6, soak * step(0.5, pbr_input.material.perceptual_roughness)) * mix(1.0, 0.75, pool);
        pbr_input.material.perceptual_roughness = mix(mix(pbr_input.material.perceptual_roughness, min(pbr_input.material.perceptual_roughness, 0.42), soak), 0.06, pool);
        pbr_input.N = normalize(mix(pbr_input.N, n, pool));
    }
    if (weather.x > 0.0) {
        let g = w.xz;
        let lie = vnoise(g * 0.3) * 0.55 + vnoise(g * 2.7) * 0.3 + vnoise(g * 11.0) * 0.15;
        var cover = smoothstep(0.45, 0.85, n.y) * smoothstep(0.95 - weather.x, 1.05 - weather.x * 0.9, lie);
        if (kind == 11u) {
            cover = cover * 0.3;
        }
        col = mix(col, vec3<f32>(0.86, 0.88, 0.92), cover);
        pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, 0.6, cover);
    }
    pbr_input.material.base_color = vec4<f32>(col, alpha);
    pbr_input.material.clearcoat = pbr_input.material.clearcoat * coat;
@if(STANDARD_MATERIAL_CLEARCOAT) {
    pbr_input.clearcoat_N = n;
}
}

    var out: FragmentOutput;
    if (weather.y > 0.0) {
        let lit = indoors(pbr_input.material.base_color.rgb, pbr_input.material.perceptual_roughness, pbr_input.N, in.world_position.xyz, rooms, glow);
        out.color = vec4<f32>(lit + pbr_input.material.emissive.rgb, 1.0);
    } else {
        pbr_input.specular_occlusion = pbr_input.specular_occlusion * (1.0 - gloss.y);
        out.color = apply_pbr_lighting(pbr_input);
        if (gloss.y > 0.0) {
            let ripple = vec3<f32>(vnoise(in.world_position.xy * 1.7 + in.world_position.z), vnoise(in.world_position.yz * 1.7 + 5.0 + in.world_position.x), 0.5) - 0.5;
            let n = normalize(pbr_input.N + ripple * mix(0.02, 0.003, coat));
            let r = reflect(-pbr_input.V, n);
            let grazing = pow(1.0 - saturate(dot(n, pbr_input.V)), 5.0);
            let shine = (gloss.x + (1.0 - gloss.x) * grazing) * gloss.y * gloss.y;
            let hue = select(vec3<f32>(1.0), pbr_input.material.base_color.rgb, gloss.x > 0.4);
            let rough = pbr_input.material.perceptual_roughness;
            let flake = mirrored(r, in.world_position.xyz, 0.5) * pbr_input.material.base_color.rgb * pbr_input.material.metallic * coat;
            let around = select(mirrored(r, in.world_position.xyz, rough), skyline(r, in.world_position.xyz) * 2.1, coat > 0.5);
            out.color = vec4<f32>(out.color.rgb * (1.0 - shine * 0.7) + flake + around * hue * shine, mix(out.color.a, 1.0, shine));
        }
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
