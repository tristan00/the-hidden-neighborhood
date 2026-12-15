@if(PREPASS_PIPELINE)
import bevy_pbr::{prepass::{io::VertexOutput, bindings::previous_view_uniforms}, render::mesh_view_bindings::view};
@else
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing, alpha_discard},
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{view, globals},
    pbr_bindings,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::render::pbr_prepass_functions::prepass_sample_color_and_alpha_discard;

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;

const PI: f32 = 3.14159265;
const TAU: f32 = 6.2831853;

struct Surface {
    weather: vec4<f32>,
    answer: vec4<f32>,
    snow: vec4<f32>,
    cut: vec4<f32>,
    cut_from: vec4<f32>,
    bounce: vec4<f32>,
    look: vec4<f32>,
    tex: vec4<f32>,
    rooms: vec4<f32>,
    rooms_light: vec4<f32>,
    lamp: vec4<f32>,
    water: vec4<f32>,
    waves: array<vec4<f32>, 3>,
    ripples: vec4<f32>,
    wind: vec4<f32>,
    shiver: vec4<f32>,
    wear: vec4<f32>,
    damp: vec4<f32>,
    grime: vec4<f32>,
    place: vec4<f32>,
}

@group(3) @binding(100) var<uniform> surface: Surface;
@group(3) @binding(101) var lit_windows: texture_2d<f32>;

fn cut_away(p: vec3<f32>) -> bool {
    if (surface.cut.w <= 0.0 || surface.cut_from.w <= 0.0) {
        return false;
    }
    let a = surface.cut_from.xyz;
    let ab = surface.cut.xyz - a;
    let t = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
    return t < 1.0 && length(p - (a + ab * t)) < surface.cut.w;
}

fn card_faded(p: vec3<f32>, screen: vec2<f32>) -> bool {
    if (surface.look.x != 4.0 || surface.shiver.z <= 0.0) {
        return false;
    }
    let near = clamp(distance(view.world_position, p) / surface.shiver.z, 0.0, 1.0);
    return near < fract(sin(dot(floor(screen), vec2<f32>(12.9898, 78.233))) * 43758.5453);
}

@if(!PREPASS_PIPELINE)
fn card_edge_faded(p: vec3<f32>, n: vec3<f32>, screen: vec2<f32>) -> bool {
    if (surface.look.x != 4.0 || surface.shiver.w <= 0.0) {
        return false;
    }
    let g = cross(dpdx(p), dpdy(p));
    let gl = length(g);
    let gn = select(normalize(n), g / gl, gl > 1e-8);
    let facing = abs(dot(gn, normalize(view.world_position - p)));
    return clamp(facing / surface.shiver.w, 0.0, 1.0) < fract(sin(dot(floor(screen), vec2<f32>(39.3468, 11.1353))) * 24634.6345);
}

@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    if (cut_away(in.world_position.xyz) || card_faded(in.world_position.xyz, in.position.xy)) {
        discard;
    }
    prepass_sample_color_and_alpha_discard(in);
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    if (cut_away(in.world_position.xyz) || card_faded(in.world_position.xyz, in.position.xy)) {
        discard;
    }
    prepass_sample_color_and_alpha_discard(in);
    var out: FragmentOutput;
@if(NORMAL_PREPASS) {
    var n = normalize(in.world_normal);
    if (!is_front) {
        n = -n;
    }
    out.normal = vec4<f32>(n * 0.5 + 0.5, 1.0);
}
@if(MOTION_VECTOR_PREPASS) {
    let now = view.unjittered_clip_from_world * in.world_position;
    let was = previous_view_uniforms.unjittered_clip_from_world * in.previous_world_position;
    out.motion_vector = (now.xy / now.w - was.xy / was.w) * vec2<f32>(0.5, -0.5);
}
    return out;
}

@if(!PREPASS_PIPELINE)
fn hash2i(p: vec2<i32>) -> f32 {
    var h = bitcast<u32>(p.x) * 374761393u + bitcast<u32>(p.y) * 668265263u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    h = h ^ (h >> 16u);
    return f32(h & 0x00ffffffu) * (1.0 / 16777216.0);
}

@if(!PREPASS_PIPELINE)
fn hash2(p: vec2<f32>) -> f32 {
    return hash2i(vec2<i32>(floor(p)));
}

@if(!PREPASS_PIPELINE)
fn vnoise(p: vec2<f32>) -> f32 {
    let fi = floor(p);
    let i = vec2<i32>(fi);
    let f = p - fi;
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash2i(i), hash2i(i + vec2<i32>(1, 0)), u.x);
    let b = mix(hash2i(i + vec2<i32>(0, 1)), hash2i(i + vec2<i32>(1, 1)), u.x);
    return mix(a, b, u.y);
}

@if(!PREPASS_PIPELINE)
fn tex_at(uv: vec2<f32>) -> vec3<f32> {
    let t = pbr_bindings::material.uv_transform * vec3<f32>(uv, 1.0);
    return textureSample(pbr_bindings::base_color_texture, pbr_bindings::base_color_sampler, t.xy).rgb;
}

@if(!PREPASS_PIPELINE)
fn regrain(uv: vec2<f32>, p: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let plain = tex_at(uv);
    let n = abs(normal);
    let w = n / max(n.x + n.y + n.z, 1e-4);
    let three = plain * w.y + tex_at(vec2<f32>(-p.z, p.y)) * w.x + tex_at(vec2<f32>(p.x, p.y)) * w.z;
    let tile_scale = vec2<f32>(pbr_bindings::material.uv_transform[0].x, pbr_bindings::material.uv_transform[1].y);
    let rot_uv = vec2<f32>(uv.x * 0.796 - uv.y * 0.605, uv.x * 0.605 + uv.y * 0.796);
    let shifted = tex_at(rot_uv + vec2<f32>(0.5, 0.37) / max(abs(tile_scale), vec2<f32>(1e-4)));
    let k = smoothstep(0.3, 0.7, vnoise(vec2<f32>(p.x, p.z) / surface.tex.x));
    let mixed = mix(three, shifted * w.y + three * (1.0 - w.y), k);
    return mixed / max(plain, vec3<f32>(1e-3));
}

@if(!PREPASS_PIPELINE)
fn sim_lit(p: vec3<f32>) -> vec2<f32> {
    let n = textureDimensions(lit_windows).x;
    var any_active = 0.0;
    for (var i = 0u; i < n; i++) {
        let w = textureLoad(lit_windows, vec2<u32>(i, 0u), 0);
        if (w.w > 0.0) {
            any_active = 1.0;
            if (distance(w.xyz, p) < surface.rooms_light.w) {
                return vec2<f32>(1.0, 1.0);
            }
        }
    }
    return vec2<f32>(0.0, any_active);
}

@if(!PREPASS_PIPELINE)
fn room(p: vec3<f32>, n: vec3<f32>, colour: vec3<f32>) -> vec3<f32> {
    let side = cross(vec3<f32>(0.0, 1.0, 0.0), n);
    if (length(side) < 1e-3) {
        return colour * surface.place.x * surface.rooms.w * 0.5 / PI;
    }
    let right = normalize(side);
    let size = surface.rooms.xyz;
    let v = normalize(p - view.world_position);
    let d = vec3<f32>(dot(v, right) / size.x, v.y / size.z, dot(v, -n) / size.y);
    if (d.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let u_coord = dot(p, right) / size.x;
    let v_coord = p.y / size.z;
    let cell = floor(vec2<f32>(u_coord, v_coord));
    let rh = hash2(cell + vec2<f32>(floor(dot(p, n) * 0.25) * 13.7, 7.1));
    let f = fract(vec2<f32>(u_coord, v_coord));
    let dx = select(d.x, 1e-5, abs(d.x) < 1e-5);
    let dy = select(d.y, 1e-5, abs(d.y) < 1e-5);
    let tx = (select(0.0, 1.0, dx > 0.0) - f.x) / dx;
    let ty = (select(0.0, 1.0, dy > 0.0) - f.y) / dy;
    let tz = 1.0 / d.z;
    let t = min(tx, min(ty, tz));
    let sl = sim_lit(p);
    let dark = surface.place.x < surface.place.w;
    let lit = sl.x > 0.5 || (sl.y < 0.5 && dark && rh < surface.lamp.w);
    let lux = select(surface.place.x * surface.rooms.w, surface.rooms_light.z * (0.7 + 0.5 * fract(rh * 17.3)), lit);
    let depth_fade = 1.0 / (1.0 + 0.42 * d.z * t);
    let hit = vec3<f32>(f.x + d.x * t, f.y + d.y * t, d.z * t);
    let edge_x = min(hit.x, 1.0 - hit.x);
    let edge_y = min(hit.y, 1.0 - hit.y);
    let edge_z = 1.0 - clamp(hit.z, 0.0, 1.0);
    let corner_ao = (0.72 + 0.28 * smoothstep(0.0, 0.24, edge_x))
        * (0.74 + 0.26 * smoothstep(0.0, 0.24, edge_y))
        * (0.78 + 0.22 * smoothstep(0.0, 0.22, edge_z));
    let side_shade = surface.wear.w;
    var shade = side_shade * 0.86;
    var lamp = 0.0;
    if (t == tx) {
        shade = side_shade;
    } else if (t == ty) {
        shade = select(surface.rooms_light.x, surface.rooms_light.y, dy > 0.0);
        let to_lamp = vec3<f32>(hit.x - 0.5, 0.0, hit.z - 0.5);
        let r = length(to_lamp * vec3<f32>(size.x, 0.0, size.y));
        lamp = select(0.0, surface.lamp.y, lit && dy > 0.0 && r < surface.lamp.x);
    }
    let room_var = 0.78 + 0.40 * fract(rh * 7.31);
    let temp = fract(rh * 29.7);
    let warm_tint = mix(surface.bounce.yzw * vec3<f32>(1.10, 0.90, 0.74), mix(surface.bounce.yzw, vec3<f32>(1.0, 0.96, 0.90), 0.52), temp);
    let light_tint = select(vec3<f32>(0.78, 0.85, 0.96), warm_tint, lit);
    let blind = 1.0 - 0.24 * smoothstep(0.64, 0.96, f.y) * step(0.42, fract(rh * 13.1));
    let side_drape = 1.0 - 0.22 * smoothstep(0.20, 0.04, min(f.x, 1.0 - f.x)) * step(0.55, fract(rh * 23.7));
    return (colour * room_var * shade * corner_ao * depth_fade * blind * side_drape * light_tint * lux / PI + light_tint * lamp) * surface.lamp.z;
}

@if(!PREPASS_PIPELINE)
fn rain_ripple(xz: vec2<f32>, cell_size: f32, t: f32, footprint: f32) -> vec2<f32> {
    let keep = 1.0 - smoothstep(cell_size * 0.3, cell_size * 1.2, footprint);
    if (keep <= 0.01) {
        return vec2<f32>(0.0);
    }
    let r = surface.ripples;
    let cell = xz / cell_size;
    let id = floor(cell);
    let local = fract(cell) - 0.5;
    let radius = fract(t * r.y + hash2(id)) * 0.44;
    let d = length(local);
    let edge = 1.0 - smoothstep(0.36, 0.49, d);
    let ring = exp(-pow((d - radius) / r.w, 2.0)) * (1.0 - 2.0 * radius) * edge;
    return normalize(local + vec2<f32>(1e-5)) * ring * r.z * keep;
}

@if(!PREPASS_PIPELINE)
fn vnoise_grad(p: vec2<f32>) -> vec2<f32> {
    let fi = floor(p);
    let i = vec2<i32>(fi);
    let f = p - fi;
    let u = f * f * (3.0 - 2.0 * f);
    let du = 6.0 * f * (1.0 - f);
    let h00 = hash2i(i);
    let h10 = hash2i(i + vec2<i32>(1, 0));
    let h01 = hash2i(i + vec2<i32>(0, 1));
    let h11 = hash2i(i + vec2<i32>(1, 1));
    let dx = du.x * ((h10 - h00) + (h00 - h10 - h01 + h11) * u.y);
    let dy = du.y * ((h01 - h00) + (h00 - h10 - h01 + h11) * u.x);
    return vec2<f32>(dx, dy);
}

@if(!PREPASS_PIPELINE)
fn swell(p: vec3<f32>, t: f32, footprint: f32) -> vec3<f32> {
    let rms = surface.water.x;
    var slope = vec2<f32>(0.0);
    let scales = array<f32, 4>(5.4, 2.2, 0.88, 0.34);
    let weights = array<f32, 4>(0.16, 0.28, 0.34, 0.22);
    let angles = array<f32, 4>(0.28, -0.58, 1.12, -1.35);
    let speeds = array<f32, 4>(0.42, 0.58, 0.78, 0.96);
    for (var k = 0u; k < 4u; k++) {
        let sc = scales[k];
        let keep = 1.0 - smoothstep(sc * 0.16, sc * 0.85, footprint);
        if (keep <= 0.005) {
            continue;
        }
        let a = angles[k];
        let ca = cos(a);
        let sa = sin(a);
        let rot = vec2<f32>(p.x * ca - p.z * sa, p.x * sa + p.z * ca);
        let q = vec2<f32>(rot.x * 0.78, rot.y * 1.28) / sc + vec2<f32>(t * speeds[k] / sc, -t * speeds[k] * 0.35 / sc);
        let g = vnoise_grad(q);
        let g_world = vec2<f32>(g.x * 0.78 * ca + g.y * 1.28 * sa, -g.x * 0.78 * sa + g.y * 1.28 * ca);
        slope += g_world * (rms * weights[k] * 0.72) * keep;
    }
    let warp = (vnoise(p.xz * 0.22 + vec2<f32>(t * 0.08, -t * 0.05)) - 0.5) * 3.2;
    let train_share = rms * 0.10;
    for (var k = 0u; k < 3u; k++) {
        let w = surface.waves[k];
        let kk = TAU / w.x;
        let c = sqrt(surface.water.y / kk);
        let dir = vec2<f32>(cos(w.y), sin(w.y));
        let keep = 1.0 - smoothstep(w.x * 0.22, w.x * 0.95, footprint);
        slope += dir * train_share * cos(kk * (dot(dir, p.xz) - c * t) + warp) * keep;
    }
    if (surface.weather.x > 0.0) {
        slope += rain_ripple(p.xz, surface.ripples.x, t, footprint) * surface.weather.x;
    }
    return normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
}

@if(!PREPASS_PIPELINE)
fn worn(colour: vec3<f32>, along: f32, h: f32, wear: f32, sky: f32) -> vec3<f32> {
    let s = vnoise(vec2<f32>(along / surface.wear.y, h / surface.wear.z));
    var c = colour * (1.0 - surface.wear.x * wear * s * (2.0 - sky) * 0.5);
    let tide = surface.damp.x * (1.0 + surface.damp.z * (vnoise(vec2<f32>(along / surface.damp.x, 0.0)) - 0.5) * 2.0);
    let damp = wear * (1.0 - smoothstep(tide * (1.0 - surface.damp.z), tide, h));
    c = c * (1.0 - surface.damp.y * damp);
    c = mix(c, vec3<f32>(1.0), surface.damp.w * surface.place.y * damp);
    let grime = wear * (1.0 - smoothstep(0.0, surface.place.z, h));
    return mix(c, surface.grime.rgb, surface.grime.w * grime);
}

@if(!PREPASS_PIPELINE)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    if (cut_away(in.world_position.xyz) || card_faded(in.world_position.xyz, in.position.xy) || card_edge_faded(in.world_position.xyz, in.world_normal, in.position.xy)) {
        discard;
    }
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    var sky = 1.0;
@if(VERTEX_COLORS) {
    sky = in.color.a;
}
    pbr_input.material.base_color.a = pbr_input.material.base_color.a / max(sky, 1e-3);
    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color);
    let alpha = pbr_input.material.base_color.a;
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * sky;
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * sky;

    let p = in.world_position.xyz;
    let cam_dist = distance(view.world_position, p);
    let kind = surface.look.x;
    if (kind > 3.5 && kind < 4.5 && !is_front && dot(in.world_normal, pbr_input.V) > 0.0) {
        pbr_input.world_normal = -pbr_input.world_normal;
        pbr_input.N = -pbr_input.N;
    }
    let up = normalize(pbr_input.world_normal).y;
    var colour = pbr_input.material.base_color.rgb;
    var rough = pbr_input.material.perceptual_roughness;
    let clear_glass = kind < 0.5 && alpha < 0.99;
    var macro01 = 0.5;
    if (kind < 0.5 && !clear_glass && surface.look.z > 0.5 && surface.tex.y > 0.0) {
        let mp = p.xz + vec2<f32>(p.y * 0.7, -p.y * 0.5);
        let mp_rot = vec2<f32>(mp.x * 0.799 - mp.y * 0.602, mp.x * 0.602 + mp.y * 0.799);
        macro01 = vnoise(mp / surface.tex.y) * 0.50
            + vnoise((mp_rot * 2.3 + vec2<f32>(17.3, 31.7)) / surface.tex.y) * 0.32
            + vnoise((mp * 5.1 + vec2<f32>(43.1, 11.9)) / surface.tex.y) * 0.18;
        let m = (macro01 - 0.5) * 2.0;
        colour = colour * (1.0 + m * surface.tex.z);
        rough = clamp(rough + m * surface.tex.w, 0.04, 1.0);
    }
@if(VERTEX_UVS_A) {
    if (surface.look.z > 0.5 && surface.look.w > 0.5) {
        colour = colour * regrain(in.uv, p, normalize(in.world_normal));
    }
}
@if(VERTEX_UVS_B && VERTEX_UVS_A) {
    if (in.uv_b.x > 0.0) {
        colour = worn(colour, in.uv.x, p.y - in.uv_b.y, in.uv_b.x, sky);
    }
}
    var emit = vec3<f32>(0.0);
    var far_glass = 0.0;
    if (clear_glass && abs(up) < 0.5) {
        let is_night = surface.place.x < surface.place.w;
        far_glass = select(smoothstep(38.0, 52.0, cam_dist), smoothstep(24.0, 44.0, cam_dist), is_night);
        if (far_glass > 0.01) {
            emit = room(p, normalize(in.world_normal), vec3<f32>(0.76, 0.72, 0.66)) * far_glass;
        }
    }
    if (kind > 0.5 && kind < 1.5) {
        emit = room(p, normalize(in.world_normal), colour);
        colour = vec3<f32>(0.0);
    } else if (kind > 1.5 && kind < 3.5) {
        let footprint = length(fwidth(p.xz));
        let blend = smoothstep(0.15, 2.2, footprint);
        let view_dir = normalize(view.world_position - p);
        var wn = swell(p, globals.time, footprint);
        let refl_y = reflect(-view_dir, wn).y;
        if (refl_y < 0.04) {
            wn = normalize(mix(wn, vec3<f32>(0.0, 1.0, 0.0), clamp((0.04 - refl_y) * 5.0, 0.0, 0.72)));
        }
        pbr_input.N = wn;
        let slick = (vnoise(p.xz * 0.055) * 0.65 + vnoise(p.xz * 0.16 + vec2<f32>(7.1, 13.4)) * 0.35 - 0.5) * 0.045;
        rough = clamp(mix(rough, min(sqrt(surface.water.x * 0.28), 0.16), blend) + slick, 0.025, 0.24);
        let facing = clamp(dot(pbr_input.N, view_dir), 0.0, 1.0);
        let night_k = 1.0 - smoothstep(0.0, max(surface.place.w, 1.0), surface.place.x);
        let horizon_damp = mix(0.32, 0.92, smoothstep(0.03, 0.38, facing));
        let water_occ = mix(horizon_damp, horizon_damp * 0.44, night_k);
        pbr_input.specular_occlusion = pbr_input.specular_occlusion * water_occ;
        pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * water_occ;
        colour = colour * (0.18 + 0.82 * pow(facing, 0.80)) * select(1.0, surface.water.z, kind > 2.5);
    } else if (kind > 3.5 && kind < 4.5) {
        let hemi = 0.45 + 0.55 * clamp(up * 0.5 + 0.5, 0.0, 1.0);
        emit = colour * vec3<f32>(1.15, 1.12, 0.65) * (surface.place.x / PI) * 0.08 * hemi * sky;
    }

    let fp_xz = length(fwidth(p.xz));
    let wet = surface.weather.x * surface.answer.x * clamp(0.76 + 0.40 * macro01, 0.0, 1.0);
    var puddle = 0.0;
    let puddle_dist = 1.0 - smoothstep(26.0, 85.0, cam_dist);
    if (wet > 0.01 && surface.water.w > 0.5 && puddle_dist > 0.01 && kind < 0.5 && !clear_glass && up > 0.82) {
        let pq = p.xz / 5.5;
        let pw = vec2<f32>(vnoise(pq + vec2<f32>(3.1, 7.4)), vnoise(pq + vec2<f32>(19.3, 11.2))) - 0.5;
        let p1 = pq + pw * 0.30;
        let p2 = vec2<f32>(p1.x * 0.799 - p1.y * 0.602, p1.x * 0.602 + p1.y * 0.799) * 2.05 + vec2<f32>(11.7, 23.1);
        let p3 = vec2<f32>(p1.x * 0.326 + p1.y * 0.946, -p1.x * 0.946 + p1.y * 0.326) * 4.1 + vec2<f32>(5.3, 17.9);
        let puddle_n = vnoise(p1) * 0.54 + vnoise(p2) * 0.32 + vnoise(p3) * 0.14;
        puddle = smoothstep(0.46, 0.78, puddle_n) * smoothstep(0.82, 0.92, up) * puddle_dist;
    }
    let wet_albedo = mix(surface.weather.w, surface.weather.w * 0.72, puddle);
    let damp_rough = clamp(rough * 0.48, 0.24, 0.52);
    let wet_rough = mix(damp_rough, 0.055, puddle);
    colour = mix(colour, colour * wet_albedo, wet);
    rough = mix(rough, min(rough, wet_rough), wet);
    let puddle_film = wet * puddle;
    if (puddle_film > 0.01) {
        pbr_input.material.reflectance = mix(pbr_input.material.reflectance, vec3<f32>(0.36), puddle_film);
        var pn = normalize(mix(pbr_input.N, vec3<f32>(0.0, 1.0, 0.0), puddle_film * 0.94));
        let rp = rain_ripple(p.xz, surface.ripples.x * 1.35, globals.time, fp_xz) * 0.42 * puddle_film;
        pn = normalize(pn + vec3<f32>(-rp.x, 0.0, -rp.y));
        pbr_input.N = pn;
    }
    let snow = surface.weather.y * surface.answer.y * smoothstep(surface.weather.z - 0.08, surface.weather.z + 0.08, up);
    colour = mix(colour, surface.snow.rgb, snow);
    rough = mix(rough, surface.answer.w, snow);
    pbr_input.N = normalize(mix(pbr_input.N, normalize(pbr_input.world_normal), snow * 0.85));
    let diffuse_rgb = select(colour, colour * alpha, clear_glass);
    pbr_input.material.base_color = vec4<f32>(diffuse_rgb, alpha);
    let bounce = diffuse_rgb * (1.0 - pbr_input.material.metallic) * (1.0 - sky) * surface.bounce.x;
    let glow = pbr_input.material.emissive.rgb * select(colour, vec3<f32>(1.0), kind > 0.5 && kind < 1.5);
    pbr_input.material.emissive = vec4<f32>(glow + bounce + emit, 1.0);
    pbr_input.material.perceptual_roughness = rough;

    var out: FragmentOutput;
    if (kind > 4.5) {
        out.color = vec4<f32>(colour + pbr_input.material.emissive.rgb, alpha);
    } else {
        out.color = apply_pbr_lighting(pbr_input);
        if (clear_glass) {
            let ndotv = clamp(dot(pbr_input.N, pbr_input.V), 0.0, 1.0);
            let r0 = pbr_input.material.reflectance.r;
            let f0 = 0.16 * r0 * r0;
            let fresnel = f0 + (1.0 - f0) * pow(1.0 - ndotv, 5.0);
            out.color.a = clamp(max(alpha + fresnel * (1.0 - alpha), far_glass * 0.96), alpha, 0.96);
        }
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
