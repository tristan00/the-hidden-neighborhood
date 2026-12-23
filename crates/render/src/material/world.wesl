@if(BINDLESS)
import bevy_render::bindless::{bindless_samplers_filtering, bindless_textures_2d};
import bevy_pbr::render::mesh_bindings::mesh;
@if(PREPASS_PIPELINE)
import bevy_pbr::{prepass::{io::VertexOutput, bindings::previous_view_uniforms}, render::mesh_view_bindings::view};
@else
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing, alpha_discard},
    pbr_types,
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{view, globals},
    pbr_ambient::ambient_light,
    pbr_bindings,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::render::pbr_prepass_functions::prepass_sample_color_and_alpha_discard;

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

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
    sun_dir: vec4<f32>,
    env: vec4<f32>,
    indoor_cut: vec4<f32>,
    indoor_meta: vec4<f32>,
    drain_wells: array<vec4<f32>, 32>,
    road: vec4<f32>,
    terrain: vec4<f32>,
}

@if(BINDLESS) {
struct SurfaceIndices {
    data: u32,
    lit: u32,
    pavement: u32,
    pavement_sampler: u32,
    frame: u32,
}

@group(3) @binding(100) var<storage> surface_indices: array<SurfaceIndices>;
@group(3) @binding(101) var<storage> surfaces: array<Surface>;
}
@else {
@group(3) @binding(50) var<uniform> surfaces: array<Surface, 1>;
@group(3) @binding(51) var lit_windows: texture_2d<f32>;
@group(3) @binding(52) var pavement: texture_2d<f32>;
@group(3) @binding(53) var pavement_sampler: sampler;
@group(3) @binding(54) var frame_data: texture_2d<f32>;
}

var<private> slot: u32;
var<private> sfc: u32;

fn bind_surface(instance: u32) {
@if(BINDLESS) {
    slot = mesh[instance].material_and_lightmap_bind_group_slot & 0xffffu;
    sfc = surface_indices[slot].data;
}
@else {
    slot = 0u;
    sfc = 0u;
}
}

fn frame_at(i: u32) -> vec4<f32> {
@if(BINDLESS)
    return textureLoad(bindless_textures_2d[surface_indices[slot].frame], vec2<u32>(i, 0u), 0);
@else
    return textureLoad(frame_data, vec2<u32>(i, 0u), 0);
}

fn leaf_noise(p: vec3<f32>) -> f32 {
    let q = p * 13.0;
    let n = 0.5 * vnoise(q.xz + 0.63 * q.y) + 0.5 * vnoise(vec2<f32>(q.y * 1.1 - 0.41 * q.x, q.z * 0.7 + 0.52 * q.x) + 17.3);
    return clamp((n - 0.5) * 1.75 + 0.5, 0.02, 0.98);
}

@if(SURFACE_CUT_AWAY)
fn cut_away(p: vec3<f32>, frag: vec2<f32>) -> bool {
    if (surfaces[sfc].indoor_meta.y > 0.5 && surfaces[sfc].indoor_meta.x > -1.0e4) {
        if (p.y > surfaces[sfc].indoor_meta.x
            && p.x >= surfaces[sfc].indoor_cut.x && p.x <= surfaces[sfc].indoor_cut.z
            && p.z >= surfaces[sfc].indoor_cut.y && p.z <= surfaces[sfc].indoor_cut.w) {
            return true;
        }
    }
    if (surfaces[sfc].indoor_meta.z > 0.5 && surfaces[sfc].indoor_meta.w > 0.5) {
        let count = min(u32(surfaces[sfc].indoor_meta.w + 0.5), 16u);
        for (var i = 0u; i < count; i++) {
            let c = surfaces[sfc].drain_wells[2u * i];
            let a = surfaces[sfc].drain_wells[2u * i + 1u];
            let d = p - c.xyz;
            if (abs(d.y) < a.w) {
                let u = d.x * a.x + d.z * a.y;
                let v = -d.x * a.y + d.z * a.x;
                if (abs(u) < a.z && abs(v) < c.w) {
                    return true;
                }
            }
        }
    }
    let kind = surfaces[sfc].cut_from.w;
    if (surfaces[sfc].cut.w <= 0.0 || kind <= 0.0) {
        return false;
    }
    let walker = frame_at(0u);
    let a = frame_at(1u).xyz;
    let leafy = kind >= 1.5;
    let r = select(walker.w, frame_at(2u).x, leafy);
    if (r <= 0.0) {
        return false;
    }
    let ab = walker.xyz - a;
    let len2 = max(dot(ab, ab), 1e-6);
    let s = dot(p - a, ab) / len2;
    let t = clamp(s, 0.0, 1.0);
    let d = length(p - (a + ab * t));
    if (d >= r) {
        return false;
    }
    if (!leafy) {
        return t < 1.0;
    }
    let beyond = (s - 1.0) * sqrt(len2);
    let cover = (1.0 - smoothstep(r * 0.70, r, d)) * (1.0 - smoothstep(0.0, 0.3, beyond));
    if (cover <= 0.02 || cover > 0.98) {
        return cover > 0.98;
    }
    return cover > leaf_noise(p);
}

fn near_lens(p: vec3<f32>, frag: vec2<f32>) -> bool {
    let near = surfaces[sfc].shiver.z;
    let d = distance(view.world_position, p);
    if (surfaces[sfc].look.y > 1.5 || d >= near || surfaces[sfc].cut_from.w < 1.5 || distance(view.world_position, frame_at(1u).xyz) > 0.1) {
        return false;
    }
    let k = smoothstep(near - surfaces[sfc].shiver.w * 4.0, near, d);
    return k < leaf_noise(p);
}

@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    bind_surface(in.instance_index);
@if(SURFACE_CUT_AWAY)
    if (cut_away(in.world_position.xyz, in.position.xy)) {
        discard;
    }
    if (near_lens(in.world_position.xyz, in.position.xy)) {
        discard;
    }
@if(SURFACE_ALPHA_MASK)
    prepass_sample_color_and_alpha_discard(in);
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    bind_surface(in.instance_index);
@if(SURFACE_CUT_AWAY)
    if (cut_away(in.world_position.xyz, in.position.xy)) {
        discard;
    }
    if (near_lens(in.world_position.xyz, in.position.xy)) {
        discard;
    }
@if(SURFACE_ALPHA_MASK)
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
fn bark_chips(q: vec2<f32>, pixel: f32, grain: f32) -> vec3<f32> {
    let id = vec2<i32>(floor(q));
    let seed = hash2i(id);
    let offset = vec2<f32>(hash2i(id + vec2<i32>(9, 3)), hash2i(id - vec2<i32>(41, 5)));
    let d = fract(q) - (0.32 + offset * 0.36);
    let a = seed * TAU;
    let axis = vec2<f32>(cos(a), sin(a));
    let x = dot(d, axis);
    let y = dot(d, vec2<f32>(-axis.y, axis.x)) - x * x * (offset.x - 0.5);
    let width = (0.035 + 0.094 * offset.y) * (1.0 - abs(x) * 1.32);
    let lengthwise = abs(x) - 0.13 - 0.18 * offset.x;
    let edge = max(lengthwise, abs(y) - width) + (grain - 0.5) * 0.038;
    let chip = (1.0 - smoothstep(-pixel, pixel, edge)) * (1.0 - smoothstep(0.08, 0.32, pixel));
    let light = 0.36 + 1.16 * fract(seed * 17.2) + 0.49 * grain + y * 3.5;
    return mix(vec3<f32>(1.0), light * vec3<f32>(1.48, 1.01, 0.63), chip);
}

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
fn base_uv_transform() -> mat3x3<f32> {
@if(BINDLESS)
    return pbr_bindings::material_array[pbr_bindings::material_indices[slot].material].uv_transform;
@else
    return pbr_bindings::material.uv_transform;
}

@if(!PREPASS_PIPELINE)
fn normal_texel(uv: vec2<f32>) -> vec3<f32> {
    let t = base_uv_transform() * vec3<f32>(uv, 1.0);
@if(BINDLESS)
    return textureSample(bindless_textures_2d[pbr_bindings::material_indices[slot].normal_map_texture], bindless_samplers_filtering[pbr_bindings::material_indices[slot].normal_map_sampler], t.xy).rgb;
@else
    return textureSample(pbr_bindings::normal_map_texture, pbr_bindings::normal_map_sampler, t.xy).rgb;
}

@if(!PREPASS_PIPELINE)
fn base_tint() -> vec3<f32> {
@if(BINDLESS)
    return pbr_bindings::material_array[pbr_bindings::material_indices[slot].material].base_color.rgb;
@else
    return pbr_bindings::material.base_color.rgb;
}

@if(!PREPASS_PIPELINE)
fn tex_mean() -> vec3<f32> {
@if(BINDLESS)
    return textureSampleLevel(bindless_textures_2d[pbr_bindings::material_indices[slot].base_color_texture], bindless_samplers_filtering[pbr_bindings::material_indices[slot].base_color_sampler], vec2<f32>(0.5, 0.5), 16.0).rgb;
@else
    return textureSampleLevel(pbr_bindings::base_color_texture, pbr_bindings::base_color_sampler, vec2<f32>(0.5, 0.5), 16.0).rgb;
}

@if(!PREPASS_PIPELINE)
fn tex_at(uv: vec2<f32>) -> vec3<f32> {
    let t = base_uv_transform() * vec3<f32>(uv, 1.0);
@if(BINDLESS)
    return textureSample(bindless_textures_2d[pbr_bindings::material_indices[slot].base_color_texture], bindless_samplers_filtering[pbr_bindings::material_indices[slot].base_color_sampler], t.xy).rgb;
@else
    return textureSample(pbr_bindings::base_color_texture, pbr_bindings::base_color_sampler, t.xy).rgb;
}

@if(!PREPASS_PIPELINE)
fn nrm_at(uv: vec2<f32>) -> vec3<f32> {
    let t = base_uv_transform() * vec3<f32>(uv, 1.0);
@if(BINDLESS)
    let raw = textureSample(bindless_textures_2d[pbr_bindings::material_indices[slot].normal_map_texture], bindless_samplers_filtering[pbr_bindings::material_indices[slot].normal_map_sampler], t.xy).rgb * 2.0 - 1.0;
@else
    let raw = textureSample(pbr_bindings::normal_map_texture, pbr_bindings::normal_map_sampler, t.xy).rgb * 2.0 - 1.0;
    return normalize(vec3<f32>(raw.x, raw.y, max(raw.z, 0.25)));
}

@if(!PREPASS_PIPELINE)
fn tex_at_grad(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    let t = base_uv_transform() * vec3<f32>(uv, 1.0);
@if(BINDLESS)
    return textureSampleGrad(bindless_textures_2d[pbr_bindings::material_indices[slot].base_color_texture], bindless_samplers_filtering[pbr_bindings::material_indices[slot].base_color_sampler], t.xy, dx, dy).rgb;
@else
    return textureSampleGrad(pbr_bindings::base_color_texture, pbr_bindings::base_color_sampler, t.xy, dx, dy).rgb;
}

@if(!PREPASS_PIPELINE)
fn nrm_at_grad(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    let t = base_uv_transform() * vec3<f32>(uv, 1.0);
@if(BINDLESS)
    let raw = textureSampleGrad(bindless_textures_2d[pbr_bindings::material_indices[slot].normal_map_texture], bindless_samplers_filtering[pbr_bindings::material_indices[slot].normal_map_sampler], t.xy, dx, dy).rgb * 2.0 - 1.0;
@else
    let raw = textureSampleGrad(pbr_bindings::normal_map_texture, pbr_bindings::normal_map_sampler, t.xy, dx, dy).rgb * 2.0 - 1.0;
    return normalize(vec3<f32>(raw.x, raw.y, max(raw.z, 0.25)));
}

@if(!PREPASS_PIPELINE)
fn orm_at(uv: vec2<f32>) -> vec2<f32> {
    let t = base_uv_transform() * vec3<f32>(uv, 1.0);
@if(BINDLESS)
    return textureSample(bindless_textures_2d[pbr_bindings::material_indices[slot].metallic_roughness_texture], bindless_samplers_filtering[pbr_bindings::material_indices[slot].metallic_roughness_sampler], t.xy).rg;
@else
    return textureSample(pbr_bindings::metallic_roughness_texture, pbr_bindings::metallic_roughness_sampler, t.xy).rg;
}

@if(!PREPASS_PIPELINE)
fn orm_at_grad(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec2<f32> {
    let t = base_uv_transform() * vec3<f32>(uv, 1.0);
@if(BINDLESS)
    return textureSampleGrad(bindless_textures_2d[pbr_bindings::material_indices[slot].metallic_roughness_texture], bindless_samplers_filtering[pbr_bindings::material_indices[slot].metallic_roughness_sampler], t.xy, dx, dy).rg;
@else
    return textureSampleGrad(pbr_bindings::metallic_roughness_texture, pbr_bindings::metallic_roughness_sampler, t.xy, dx, dy).rg;
}

@if(!PREPASS_PIPELINE)
fn regrain_rot_uv(uv: vec2<f32>) -> vec2<f32> {
    let xf = base_uv_transform();
    let tile_scale = vec2<f32>(xf[0].x, xf[1].y);
    let rot_uv = vec2<f32>(uv.x * 0.796 - uv.y * 0.605, uv.x * 0.605 + uv.y * 0.796);
    return rot_uv + vec2<f32>(0.5, 0.37) / max(abs(tile_scale), vec2<f32>(1e-4));
}

@if(!PREPASS_PIPELINE)
fn regrain_shift_uv(uv: vec2<f32>) -> vec2<f32> {
    let xf = base_uv_transform();
    let tile_scale = vec2<f32>(xf[0].x, xf[1].y);
    return uv + vec2<f32>(0.5, 0.0) / max(abs(tile_scale), vec2<f32>(1e-4));
}

@if(!PREPASS_PIPELINE)
fn hash_cell_u32(c: vec2<i32>) -> u32 {
    var h = bitcast<u32>(c.x) * 374761393u + bitcast<u32>(c.y) * 668265263u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    return h ^ (h >> 16u);
}

@if(!PREPASS_PIPELINE)
fn lit_size() -> u32 {
@if(BINDLESS)
    return textureDimensions(bindless_textures_2d[surface_indices[slot].lit]).x;
@else
    return textureDimensions(lit_windows).x;
}

@if(!PREPASS_PIPELINE)
fn lit_at(i: u32) -> vec4<f32> {
@if(BINDLESS)
    return textureLoad(bindless_textures_2d[surface_indices[slot].lit], vec2<u32>(i, 0u), 0);
@else
    return textureLoad(lit_windows, vec2<u32>(i, 0u), 0);
}

@if(!PREPASS_PIPELINE)
fn pavement_at(uv: vec2<f32>) -> vec4<f32> {
@if(BINDLESS)
    return textureSampleLevel(bindless_textures_2d[surface_indices[slot].pavement], bindless_samplers_filtering[surface_indices[slot].pavement_sampler], uv, 0.0);
@else
    return textureSampleLevel(pavement, pavement_sampler, uv, 0.0);
}

@if(!PREPASS_PIPELINE)
fn sim_lit(p: vec3<f32>) -> bool {
    let n = lit_size();
    let rad = surfaces[sfc].rooms_light.w;
    if (n <= 1u) {
        let w = lit_at(0u);
        return w.w > 0.0 && distance(w.xyz, p) < rad;
    }
    let mask = n - 1u;
    let cell = vec2<i32>(floor(p.xz * 0.25));
    let base = hash_cell_u32(cell) & mask;
    for (var step = 0u; step < 8u; step++) {
        let at = (base + step) & mask;
        let w = lit_at(at);
        if (w.w <= 0.0) {
            break;
        }
        if (distance(w.xyz, p) < rad) {
            return true;
        }
    }
    return false;
}

@if(!PREPASS_PIPELINE)
fn room(p: vec3<f32>, n: vec3<f32>, colour: vec3<f32>, pane: vec2<f32>) -> vec3<f32> {
    let side = cross(vec3<f32>(0.0, 1.0, 0.0), n);
    if (length(side) < 1e-3) {
        return colour * surfaces[sfc].place.x * surfaces[sfc].rooms.w * 0.5 / PI;
    }
    let right = normalize(side);
    let size = surfaces[sfc].rooms.xyz;
    let v = normalize(p - view.world_position);
    let d = vec3<f32>(dot(v, right) / size.x, v.y / size.z, dot(v, -n) / size.y);
    if (d.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let u_coord = dot(p, right) / size.x;
    let v_coord = p.y / size.z;
    let cell = floor(vec2<f32>(u_coord, v_coord));
    let wall_slab = floor(dot(p - n * 0.05, n) * 0.25 + 0.5);
    let framed = pane.y < -1.9 && pane.x >= -0.01 && pane.x <= 1.01;
    let band = floor(-pane.y * 0.5 + 0.01);
    let rh = select(hash2(cell + vec2<f32>(wall_slab * 13.7, 7.1)), hash2(vec2<f32>(band, 17.0)), framed);
    let f = fract(vec2<f32>(u_coord, v_coord));
    let dx = select(d.x, 1e-5, abs(d.x) < 1e-5);
    let dy = select(d.y, 1e-5, abs(d.y) < 1e-5);
    let tx = (select(0.0, 1.0, dx > 0.0) - f.x) / dx;
    let ty = (select(0.0, 1.0, dy > 0.0) - f.y) / dy;
    let tz = 1.0 / d.z;
    let t = min(tx, min(ty, tz));
    let dark = surfaces[sfc].place.x < surfaces[sfc].place.w;
    let lit = sim_lit(p) || (dark && rh < surfaces[sfc].lamp.w);
    let night_window_scale = select(1.0, 0.32, dark);
    let lux = select(surfaces[sfc].place.x * surfaces[sfc].rooms.w, surfaces[sfc].rooms_light.z * night_window_scale * (0.7 + 0.5 * fract(rh * 17.3)), lit);
    let depth_fade = 1.0 / (1.0 + 0.42 * d.z * t);
    let hit = vec3<f32>(f.x + d.x * t, f.y + d.y * t, d.z * t);
    let edge_x = min(hit.x, 1.0 - hit.x);
    let edge_y = min(hit.y, 1.0 - hit.y);
    let edge_z = 1.0 - clamp(hit.z, 0.0, 1.0);
    let corner_ao = (0.72 + 0.28 * smoothstep(0.0, 0.24, edge_x))
        * (0.74 + 0.26 * smoothstep(0.0, 0.24, edge_y))
        * (0.78 + 0.22 * smoothstep(0.0, 0.22, edge_z));
    let side_shade = surfaces[sfc].wear.w;
    var shade = side_shade * 0.86;
    var lamp = 0.0;
    if (t == tx) {
        shade = side_shade;
    } else if (t == ty) {
        shade = select(surfaces[sfc].rooms_light.x, surfaces[sfc].rooms_light.y, dy > 0.0);
        let to_lamp = vec3<f32>(hit.x - 0.5, 0.0, hit.z - 0.5);
        let r = length(to_lamp * vec3<f32>(size.x, 0.0, size.y));
        let lamp_soft = 1.0 - smoothstep(0.0, max(surfaces[sfc].lamp.x * 3.0, 0.45), r);
        let lamp_peak = min(surfaces[sfc].lamp.y, 12.0) * select(1.0, 0.5, dark);
        lamp = select(0.0, lamp_peak * lamp_soft, lit && dy > 0.0);
    }
    let room_var = 0.78 + 0.40 * fract(rh * 7.31);
    let temp = fract(rh * 29.7);
    let warm_tint = mix(surfaces[sfc].bounce.yzw * vec3<f32>(1.14, 0.88, 0.66), mix(surfaces[sfc].bounce.yzw, vec3<f32>(1.0, 0.94, 0.84), 0.46), temp);
    let light_tint = select(vec3<f32>(0.78, 0.85, 0.96), warm_tint, lit);
    var transmission = 1.0;
    if (framed) {
        let uv = vec2<f32>(pane.x, -pane.y - band * 2.0);
        let edge = min(uv, vec2<f32>(1.0) - uv);
        let reveal = smoothstep(0.0, 0.09, min(edge.x, edge.y));
        let drape_width = 0.08 + 0.28 * fract(rh * 23.7);
        let hem = drape_width * (1.0 - 0.23 * sin(3.14 * uv.y));
        let pleat = 0.27 + 0.12 * cos(uv.x * 83.0 + uv.y * 1.5);
        let curtain = mix(pleat, 1.0, smoothstep(hem - 0.012, hem + 0.012, edge.x));
        let height = 0.26 + 0.62 * fract(rh * 13.1);
        let blind = mix(1.0, 0.23 + 0.07 * cos(uv.y * 106.0), smoothstep(height - 0.01, height + 0.01, uv.y));
        let cover = select(curtain, blind, fract(rh * 7.4) > 0.55);
        let pool = uv - vec2<f32>(0.23 + 0.54 * temp, 0.34 + 0.35 * fract(rh * 4.1));
        let glow = 0.31 + 0.93 * exp(-dot(pool, pool) * 6.0);
        let detail = 1.0 - smoothstep(27.0, 64.0, distance(p, view.world_position));
        transmission = mix(0.58, mix(0.48, 1.0, reveal) * cover * glow, detail);
    }
    let tint = select(light_tint, warm_tint * vec3<f32>(1.0, 0.78, 0.52), dark && lit);
    return (colour * room_var * shade * corner_ao * depth_fade * lux / PI + vec3<f32>(lamp)) * tint * transmission * surfaces[sfc].lamp.z;
}

@if(!PREPASS_PIPELINE)
fn rain_ripple_layer(xz: vec2<f32>, cell_size: f32, t: f32, seed: vec2<f32>, footprint: f32) -> vec2<f32> {
    let keep = 1.0 - smoothstep(cell_size * 0.22, cell_size * 1.15, footprint);
    if (keep <= 0.01) {
        return vec2<f32>(0.0);
    }
    let r = surfaces[sfc].ripples;
    let cell = xz / cell_size;
    let id = floor(cell);
    let f = fract(cell);
    var acc = vec2<f32>(0.0);
    let first = floor(f + 0.5) - 1.0;
    for (var dy = 0; dy < 2; dy++) {
        for (var dx = 0; dx < 2; dx++) {
            let offset = first + vec2<f32>(f32(dx), f32(dy));
            let cid = id + offset;
            let h1 = hash2(cid + seed);
            let h2 = hash2(cid + seed * 1.73 + vec2<f32>(19.1, 47.3));
            let center = vec2<f32>(0.18 + 0.64 * h1, 0.18 + 0.64 * h2);
            let local = f - offset - center;
            let d = length(local);
            if (d >= 0.50) {
                continue;
            }
            let h3 = hash2(cid + seed * 2.41 + vec2<f32>(73.7, 11.9));
            let age = fract(t * r.y * (0.72 + 0.56 * h3) + h3);
            let radius = age * 0.46;
            let fade = smoothstep(0.0, 0.08, age) * (1.0 - age) * (1.0 - age);
            let edge = 1.0 - smoothstep(0.36, 0.50, d);
            let ring = exp(-pow((d - radius) / (r.w * 0.85), 2.0)) * fade * edge;
            acc += normalize(local + vec2<f32>(1e-5)) * ring;
        }
    }
    return acc * r.z * keep;
}

@if(!PREPASS_PIPELINE)
fn rain_ripple(xz: vec2<f32>, cell_size: f32, t: f32, footprint: f32) -> vec2<f32> {
    let rot = vec2<f32>(xz.x * 0.809 - xz.y * 0.588, xz.x * 0.588 + xz.y * 0.809);
    let a = rain_ripple_layer(xz, cell_size, t, vec2<f32>(3.1, 7.4), footprint);
    let b = rain_ripple_layer(rot + vec2<f32>(13.7, 29.3), cell_size * 0.68, t * 1.17 + 0.37, vec2<f32>(41.2, 17.9), footprint);
    let br = vec2<f32>(b.x * 0.809 + b.y * 0.588, -b.x * 0.588 + b.y * 0.809);
    return a * 0.65 + br * 0.45;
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
    let rms = surfaces[sfc].water.x;
    var slope = vec2<f32>(0.0);
    let scales = array<f32, 4>(3.6, 1.35, 0.50, 0.16);
    let weights = array<f32, 4>(0.14, 0.25, 0.34, 0.27);
    let angles = array<f32, 4>(0.28, -0.58, 1.12, -1.35);
    let speeds = array<f32, 4>(0.42, 0.58, 0.78, 1.05);
    for (var k = 0u; k < 4u; k++) {
        let sc = scales[k];
        let keep = 1.0 - smoothstep(sc * 0.14, sc * 0.82, footprint);
        if (keep <= 0.005) {
            continue;
        }
        let a = angles[k];
        let ca = cos(a);
        let sa = sin(a);
        let rot = vec2<f32>(p.x * ca - p.z * sa, p.x * sa + p.z * ca);
        let q = vec2<f32>(rot.x * 0.72, rot.y * 1.38) / sc + vec2<f32>(t * speeds[k] / sc, -t * speeds[k] * 0.35 / sc);
        let g = vnoise_grad(q);
        let g_world = vec2<f32>(g.x * 0.72 * ca + g.y * 1.38 * sa, -g.x * 0.72 * sa + g.y * 1.38 * ca);
        slope += g_world * (rms * weights[k] * 0.94) * keep;
    }
    let warp = (vnoise(p.xz * 0.22 + vec2<f32>(t * 0.08, -t * 0.05)) - 0.5) * 3.2;
    let train_share = rms * 0.10;
    for (var k = 0u; k < 3u; k++) {
        let w = surfaces[sfc].waves[k];
        let kk = TAU / w.x;
        let c = sqrt(surfaces[sfc].water.y / kk);
        let dir = vec2<f32>(cos(w.y), sin(w.y));
        let keep = 1.0 - smoothstep(w.x * 0.22, w.x * 0.95, footprint);
        slope += dir * train_share * cos(kk * (dot(dir, p.xz) - c * t) + warp) * keep;
    }
    if (surfaces[sfc].weather.x > 0.0) {
        slope += rain_ripple(p.xz, surfaces[sfc].ripples.x, t, footprint) * surfaces[sfc].weather.x;
    }
    return normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
}

@if(!PREPASS_PIPELINE)
fn worn(colour: vec3<f32>, along: f32, h: f32, wear: f32, sky: f32) -> vec3<f32> {
    let s = vnoise(vec2<f32>(along / surfaces[sfc].wear.y, h / surfaces[sfc].wear.z));
    var c = colour * (1.0 - surfaces[sfc].wear.x * wear * s * (2.0 - sky) * 0.5);
    let tide = surfaces[sfc].damp.x * (1.0 + surfaces[sfc].damp.z * (vnoise(vec2<f32>(along / surfaces[sfc].damp.x, 0.0)) - 0.5) * 2.0);
    let damp = wear * (1.0 - smoothstep(tide * (1.0 - surfaces[sfc].damp.z), tide, h));
    c = c * (1.0 - surfaces[sfc].damp.y * damp);
    c = mix(c, vec3<f32>(1.0), surfaces[sfc].damp.w * surfaces[sfc].place.y * damp);
    let runoff = vnoise(vec2<f32>(along * 6.5 + s, h * 0.48));
    let splash = vnoise(vec2<f32>(along, h) * 13.0);
    let skirt = surfaces[sfc].place.z * (0.55 + runoff * 0.68 + splash * 0.34);
    let grime = wear * (1.0 - smoothstep(0.0, max(skirt, 0.001), h));
    let streak = smoothstep(0.56, 0.92, runoff) * (0.45 + 0.55 * s);
    c *= 1.0 - wear * streak * (0.04 + 0.09 * damp);
    return mix(c, surfaces[sfc].grime.rgb, clamp(surfaces[sfc].grime.w * grime * (0.65 + splash * 0.7), 0.0, 1.0));
}

@if(!PREPASS_PIPELINE)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    bind_surface(in.instance_index);
@if(SURFACE_CUT_AWAY)
    if (cut_away(in.world_position.xyz, in.position.xy)) {
        discard;
    }
    if (near_lens(in.world_position.xyz, in.position.xy)) {
        discard;
    }
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    var sky = 1.0;
@if(VERTEX_COLORS) {
    sky = in.color.a;
}
    pbr_input.material.base_color.a = pbr_input.material.base_color.a / max(sky, 1e-3);
@if(SURFACE_ALPHA_MASK)
    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color);
    let alpha = pbr_input.material.base_color.a;
@if(LOAD_PREPASS_NORMALS) {
    pbr_input.N = normalize(pbr_input.world_normal);
@if(VERTEX_UVS && VERTEX_TANGENTS && STANDARD_MATERIAL_NORMAL_MAP) {
    let tbn = pbr_functions::calculate_tbn_mikktspace(pbr_input.world_normal, in.world_tangent);
    pbr_input.N = pbr_functions::apply_normal_mapping(pbr_input.material.flags, tbn, false, is_front, normal_texel(in.uv));
}
}
    let p = in.world_position.xyz;
    let cam_dist = distance(view.world_position, p);
    let vehicle_glass = surfaces[sfc].look.x == 7.0;
    let vehicle_paint = surfaces[sfc].look.x == 8.0;
    let canopy = surfaces[sfc].look.x == 9.0 || surfaces[sfc].look.x == 10.0;
    let kind = select(select(surfaces[sfc].look.x, 0.0, vehicle_glass || vehicle_paint), 4.0, canopy);
    if (kind > 3.5 && kind < 4.5 && dot(pbr_input.N, pbr_input.V) < 0.0) {
        pbr_input.world_normal = -pbr_input.world_normal;
        pbr_input.N = -pbr_input.N;
    }
    let up = normalize(pbr_input.world_normal).y;
    var colour = pbr_input.material.base_color.rgb;
    var rough = pbr_input.material.perceptual_roughness;
    let clear_glass = kind < 0.5 && alpha < 0.99;
    let is_window_glass = clear_glass || (kind > 0.5 && kind < 1.5) || (kind < 0.5 && pbr_input.material.perceptual_roughness < 0.07 && pbr_input.material.metallic < 0.1);
    let sky_diff = mix(0.55, 1.0, clamp(sky, 0.0, 1.0));
    let sky_spec = mix(0.45, 1.0, clamp(sky, 0.0, 1.0));
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * sky_diff;
    pbr_input.specular_occlusion = select(pbr_input.specular_occlusion * sky_spec, 0.0, is_window_glass || vehicle_glass);

    var tint_mul = vec3<f32>(1.0);
@if(VERTEX_COLORS) {
    tint_mul = in.color.rgb;
    if (canopy) {
        let turn = smoothstep(1.15, 1.8, tint_mul.r / max(0.01, tint_mul.g));
        let raw = colour / max(tint_mul, vec3<f32>(0.005));
        let leaf_light = dot(raw, vec3<f32>(0.23, 0.68, 0.09));
        colour = mix(colour, leaf_light * vec3<f32>(3.6, 2.1, 1.4) * tint_mul, turn);
    }
}
@if(VERTEX_UVS_A) {
    if (surfaces[sfc].look.z > 0.5 && kind < 0.5 && !clear_glass) {
        let do_tri = surfaces[sfc].look.w > 0.5;
        let anti_mode = surfaces[sfc].bounce.x;
        let do_anti = anti_mode > 0.5;
        let plain = tex_at(in.uv);
        var mixed = plain;
        var wn_raw = normalize(in.world_normal);
        var w = vec3<f32>(0.0, 1.0, 0.0);
        var k = 0.0;
        var alt_uv = in.uv;
        var uv_x = vec2<f32>(0.0);
        var uv_z = vec2<f32>(0.0);
        var dx_x = vec2<f32>(0.0);
        var dy_x = vec2<f32>(0.0);
        var dx_z = vec2<f32>(0.0);
        var dy_z = vec2<f32>(0.0);
        if (do_tri || do_anti) {
            let na = abs(wn_raw);
            w = na / max(na.x + na.y + na.z, 1e-4);
            let ap = vec2<f32>(p.x + p.y * 0.37, p.z + p.y * 0.73);
            k = select(0.0, smoothstep(0.3, 0.7, vnoise(ap / max(surfaces[sfc].tex.x, 0.5))), do_anti);
            alt_uv = select(regrain_shift_uv(in.uv), regrain_rot_uv(in.uv), anti_mode > 1.5);
            if (do_anti) {
                mixed = mix(plain, tex_at(alt_uv), k);
            }
            if (do_tri) {
                uv_x = vec2<f32>(-p.z, p.y);
                uv_z = vec2<f32>(p.x, p.y);
                let xf = base_uv_transform();
                let m2 = mat2x2<f32>(xf[0].xy, xf[1].xy);
                dx_x = m2 * dpdx(uv_x);
                dy_x = m2 * dpdy(uv_x);
                dx_z = m2 * dpdx(uv_z);
                dy_z = m2 * dpdy(uv_z);
                var sx_col = mixed;
                var sz_col = mixed;
                if (w.x > 0.02) {
                    sx_col = tex_at_grad(uv_x, dx_x, dy_x);
                }
                if (w.z > 0.02) {
                    sz_col = tex_at_grad(uv_z, dx_z, dy_z);
                }
                mixed = mixed * w.y + sx_col * w.x + sz_col * w.z;
            }
        }
        var tex_col = mixed;
@if(VERTEX_COLORS) {
        let detail = clamp(mixed / max(tex_mean(), vec3<f32>(0.02)), vec3<f32>(0.25), vec3<f32>(2.4));
        tex_col = tint_mul * detail;
}
        colour = min(tex_col * base_tint(), vec3<f32>(0.92));
        if (do_tri || do_anti) {
            if ((pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_METALLIC_ROUGHNESS_TEXTURE_BIT) != 0u) {
                let orm_plain = orm_at(in.uv);
                var orm_mix = orm_plain;
                if (do_anti) {
                    orm_mix = mix(orm_plain, orm_at(alt_uv), k);
                }
                if (do_tri) {
                    var sx_orm = orm_mix;
                    var sz_orm = orm_mix;
                    if (w.x > 0.02) {
                        sx_orm = orm_at_grad(uv_x, dx_x, dy_x);
                    }
                    if (w.z > 0.02) {
                        sz_orm = orm_at_grad(uv_z, dx_z, dy_z);
                    }
                    orm_mix = orm_mix * w.y + sx_orm * w.x + sz_orm * w.z;
                }
                pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * (orm_mix.x / max(orm_plain.x, 1e-3));
                rough = clamp(rough * (orm_mix.y / max(orm_plain.y, 1e-3)), 0.04, 1.0);
            }
@if(VERTEX_TANGENTS && STANDARD_MATERIAL_NORMAL_MAP) {
            let n_plain = nrm_at(in.uv);
            var nt_y = n_plain;
            if (do_anti) {
                let n_alt_raw = nrm_at(alt_uv);
                var n_alt = n_alt_raw;
                if (anti_mode > 1.5) {
                    n_alt = vec3<f32>(
                        n_alt_raw.x * 0.796 + n_alt_raw.y * 0.605,
                        -n_alt_raw.x * 0.605 + n_alt_raw.y * 0.796,
                        n_alt_raw.z,
                    );
                }
                nt_y = normalize(mix(n_plain, n_alt, k));
            }
            var nw_y = normalize(pbr_input.world_normal);
            if (dot(in.world_tangent.xyz, in.world_tangent.xyz) > 1e-4) {
                let tbn = pbr_functions::calculate_tbn_mikktspace(pbr_input.world_normal, in.world_tangent);
                nw_y = normalize(tbn * nt_y);
            }
            if (do_tri) {
                var nw_x = nw_y;
                var nw_z = nw_y;
                if (w.x > 0.02) {
                    let nx_s = nrm_at_grad(uv_x, dx_x, dy_x);
                    let sx = select(-1.0, 1.0, wn_raw.x >= 0.0);
                    nw_x = normalize(vec3<f32>(sx * nx_s.z, nx_s.y, -nx_s.x));
                }
                if (w.z > 0.02) {
                    let nz_s = nrm_at_grad(uv_z, dx_z, dy_z);
                    let sz = select(-1.0, 1.0, wn_raw.z >= 0.0);
                    nw_z = normalize(vec3<f32>(nz_s.x, nz_s.y, sz * nz_s.z));
                }
                pbr_input.N = normalize(nw_y * w.y + nw_x * w.x + nw_z * w.z);
            } else {
                pbr_input.N = nw_y;
            }
}
        }
    }
}

    var macro01 = 0.5;
    if (kind < 0.5 && !clear_glass && surfaces[sfc].tex.y > 0.0 && surfaces[sfc].tex.z > 0.0) {
        let mp = vec2<f32>(p.x + p.z * 0.37, p.y * 0.65 + p.z * 0.73);
        macro01 = vnoise(mp / surfaces[sfc].tex.y) * 0.65
            + vnoise((mp * 2.7 + vec2<f32>(17.3, 31.7)) / surfaces[sfc].tex.y) * 0.35;
        let macro_wide = vnoise((mp * 0.35 + vec2<f32>(71.3, 19.7)) / surfaces[sfc].tex.y);
        let m = (macro01 - 0.5) * 0.90 + (macro_wide - 0.5) * 0.55;
        colour = colour * (1.0 + m * surfaces[sfc].tex.z);
        rough = clamp(rough + m * surfaces[sfc].tex.w, 0.08, 1.0);
        if (up > 0.85) {
            let edge_wear = (1.0 - smoothstep(0.45, 0.92, sky)) * (0.5 + 0.5 * macro01);
            colour = mix(colour, colour * vec3<f32>(0.84, 0.82, 0.78), edge_wear * 0.35);
            rough = clamp(rough + edge_wear * 0.06, 0.08, 1.0);
        }
    }
    let terrain = surfaces[sfc].terrain;
    if (terrain.x > 0.0) {
        let q = p.xz + vec2<f32>(0.47, -0.83) * p.y;
        let sward = vnoise(q * 0.74 + 0.42 * vnoise(q * 1.97));
        let clump = vnoise(q * 4.8 + sward * 2.1);
        let fine = 1.0 - smoothstep(0.012, 0.058, length(fwidth(q)));
        let grit = mix(0.5, vnoise(q * 19.0), fine);
        let cover = 0.39 * sward + 0.31 * macro01 + 0.20 * clump + 0.10 * grit;
        let dry = smoothstep(0.47, 0.74, cover + (1.0 - up) * 0.24 - 0.12 * surfaces[sfc].weather.x);
        let lush = 1.0 - smoothstep(0.28, 0.53, cover);
        let grass = max(terrain.y, 0.0);
        let verdure = vec3<f32>(1.0) + grass * (dry * vec3<f32>(0.36, 0.025, -0.19) - lush * vec3<f32>(0.25, 0.08, 0.18));
        colour *= verdure * (1.0 + terrain.x * (0.34 * (cover - 0.5) + 0.17 * (grit - 0.5)));
        let meadow = grass * smoothstep(1.8, 9.5, cam_dist) * smoothstep(0.63, 0.94, up);
        colour *= mix(vec3<f32>(1.0), vec3<f32>(0.77, 0.83, 0.60), meadow);
        if (grass > 0.0) {
            let drift = vec2<f32>(vnoise(q * 0.067), vnoise(q * 0.091 + vec2<f32>(41.6, 7.3)));
            let bed = p.xz + 5.7 * drift + 0.56 * (sward - 0.5);
            let drainage = vnoise(bed * 0.056 + vec2<f32>(11.0, 3.5));
            let swath = vec2<f32>(dot(bed, vec2<f32>(0.115, 0.064)), dot(bed, vec2<f32>(-0.19, 0.34)));
            let moisture = 0.48 * drainage + 0.27 * vnoise(swath) + 0.25 * cover + 0.16 * surfaces[sfc].weather.x;
            let straw = 1.0 - smoothstep(0.21, 0.45, moisture);
            let shade = smoothstep(0.54, 0.79, moisture);
            let tint = vec3<f32>(1.0) + straw * vec3<f32>(0.57, 0.19, -0.05) - shade * vec3<f32>(0.47, 0.28, 0.18);
            colour *= mix(vec3<f32>(1.0), tint, grass * smoothstep(0.58, 0.92, up));
            let field = 0.62 * vnoise(p.xz * 0.031 + 3.7 * drift) + 0.38 * vnoise(p.xz * 0.13 + vec2<f32>(8.1, 27.4)) - 0.5;
            let patchy = grass * smoothstep(0.6, 0.92, up);
            colour *= vec3<f32>(1.0) + patchy * field * vec3<f32>(0.95, 0.62, 0.70);
            colour = mix(colour, vec3<f32>(dot(colour, vec3<f32>(0.213, 0.715, 0.072))) * vec3<f32>(1.10, 1.0, 0.62), 0.22 * patchy);
            rough = clamp(rough + grass * (0.055 * straw - 0.12 * shade), 0.08, 1.0);
        }
        let bank = 1.0 - smoothstep(0.32, 0.64, up + 0.18 * (cover - 0.5));
        let mineral = mix(vec3<f32>(0.32, 0.26, 0.19), vec3<f32>(0.21, 0.19, 0.16), surfaces[sfc].env.w);
        let relief = 0.76 + 0.24 * clump + 0.22 * grit;
        let bank_mix = mix(0.62, 0.45, grass);
        colour = mix(colour, mineral * relief, bank * terrain.x * bank_mix);
        var slope = vnoise_grad(q * 4.8) * terrain.z + vnoise_grad(q * 19.0) * terrain.w * fine;
        if (terrain.y < 0.0) {
            let pixel = max(length(fwidth(p.xz)), 0.00012);
            let micro = 1.0 - smoothstep(0.003, 0.016, pixel);
            let fleck = mix(0.5, vnoise(p.xz * 95.0), micro);
            let moss = smoothstep(0.51, 0.77, 0.32 * sward + 0.35 * clump + 0.24 * grit + 0.09 * fleck);
            var humus = mix(vec3<f32>(0.68, 0.47, 0.31), vec3<f32>(0.52, 0.73, 0.28), moss);
            humus *= 0.49 + 0.54 * grit + 0.44 * fleck;
            if (cam_dist < 12.0) {
                let chips = bark_chips(p.xz * 15.0, pixel * 15.0, fleck) * bark_chips(p.xz * 36.0 + vec2<f32>(3.17, 2.64), pixel * 36.0, fleck);
                humus *= mix(chips, vec3<f32>(1.0), smoothstep(6.0, 12.0, cam_dist));
                slope += vnoise_grad(p.xz * 95.0) * micro * 0.28;
            }
            colour *= mix(vec3<f32>(1.0), humus, -terrain.y);
        }
        let n = pbr_input.N;
        let perturb = vec3<f32>(slope.x, 0.47 * slope.x - 0.83 * slope.y, slope.y);
        pbr_input.N = normalize(n - (perturb - n * dot(n, perturb)) * (1.0 - smoothstep(12.0, 42.0, cam_dist)));
    }
    let wn_env = normalize(pbr_input.world_normal);
    let north_face = clamp(-wn_env.z * 0.75 + 0.25, 0.0, 1.0);
    let shade_k = 1.0 - smoothstep(0.45, 0.92, sky);
    if (kind < 0.5 && !clear_glass && surfaces[sfc].answer.x > 0.5 && surfaces[sfc].env.x > 0.02) {
        let moss_n = vnoise(p.xz * 0.48 + vec2<f32>(p.y * 0.6, -p.y * 0.4)) * 0.65 + vnoise(p.xz * 1.55) * 0.35;
        let moss_mask = surfaces[sfc].env.x * (0.28 * north_face * shade_k + 0.16 * (1.0 - smoothstep(0.35, 0.82, sky))) * smoothstep(0.44, 0.76, moss_n);
        colour = mix(colour, vec3<f32>(0.08, 0.13, 0.045), clamp(moss_mask, 0.0, 0.55));
    }
@if(VERTEX_UVS_B && VERTEX_UVS_A) {
    if (in.uv_b.x > 0.0) {
        colour = worn(colour, in.uv.x, p.y - in.uv_b.y, in.uv_b.x, sky);
    }
}
    var emit = vec3<f32>(0.0);
    var pane = vec2<f32>(0.0);
@if(VERTEX_UVS_A)
    pane = in.uv;
    var far_glass = 0.0;
    if (clear_glass && abs(up) < 0.5 && surfaces[sfc].indoor_meta.y > 0.5) {
        far_glass = smoothstep(9.0, 15.0, cam_dist);
        if (far_glass > 0.01) {
            emit = room(p, normalize(in.world_normal), vec3<f32>(0.76, 0.72, 0.66), pane) * far_glass;
        }
    }
    var stream_alpha = alpha;
    if (kind > 0.5 && kind < 1.5) {
        emit = room(p, normalize(in.world_normal), colour, pane);
        colour = vec3<f32>(0.0);
    } else if (kind > 1.5 && kind < 3.5) {
        let footprint = length(fwidth(p.xz));
        let blend = smoothstep(0.12, 2.0, footprint);
        let view_dir = normalize(view.world_position - p);
        var wn = swell(p, globals.time, footprint);
        let refl_y = reflect(-view_dir, wn).y;
        if (refl_y < 0.04) {
            wn = normalize(mix(wn, vec3<f32>(0.0, 1.0, 0.0), clamp((0.04 - refl_y) * 5.0, 0.0, 0.72)));
        }
        pbr_input.N = wn;
        let slick = (vnoise(p.xz * 0.055) * 0.65 + vnoise(p.xz * 0.16 + vec2<f32>(7.1, 13.4)) * 0.35 - 0.5) * 0.032;
        rough = clamp(mix(rough, min(sqrt(surfaces[sfc].water.x * 0.18), 0.10), blend) + slick, 0.015, 0.12);
        let facing = clamp(dot(pbr_input.N, view_dir), 0.0, 1.0);
        let fresnel = 0.02 + 0.98 * pow(1.0 - facing, 5.0);
        let night_k = 1.0 - smoothstep(0.0, max(surfaces[sfc].place.w, 1.0), surfaces[sfc].place.x);
        if (kind > 2.5) {
            let c_uv = p.xz * 1.45;
            let c_a = vnoise(c_uv + vec2<f32>(globals.time * 0.42, -globals.time * 0.31));
            let c_b = vnoise(c_uv * 1.73 - vec2<f32>(globals.time * 0.36, globals.time * 0.49));
            let caustic = 0.78 + 0.44 * pow(clamp(c_a * c_b * 1.7, 0.0, 1.0), 1.6);
            let aqua = mix(colour * 0.85, vec3<f32>(0.02, 0.44, 0.60), 0.56) * caustic;
            let sun_d = normalize(surfaces[sfc].sun_dir.xyz);
            let sun_up = clamp(sun_d.y * 1.6, 0.0, 1.0);
            let pool_lit = max(surfaces[sfc].place.x, 0.35) * mix(0.14, 0.28, sun_up);
            pbr_input.specular_occlusion = mix(sky_spec, sky_spec * 0.55, night_k);
            pbr_input.diffuse_occlusion = vec3<f32>(mix(0.68, 1.0, facing) * sky_diff);
            colour = aqua * (1.0 - fresnel * 0.85) * surfaces[sfc].water.z;
            emit = aqua * (1.0 - fresnel * 0.85) * (pool_lit / PI) * mix(0.50, 1.0, sky_diff);
        } else {
            let grazing_spec = mix(1.0, 0.82, smoothstep(0.05, 0.46, facing));
            let body_diff = mix(0.45, 0.92, smoothstep(0.04, 0.42, facing));
            pbr_input.specular_occlusion = pbr_input.specular_occlusion * mix(grazing_spec, grazing_spec * 0.50, night_k);
            pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * mix(body_diff, body_diff * 0.50, night_k);
            let depth_tint = mix(vec3<f32>(0.58, 0.82, 0.88), vec3<f32>(1.0), smoothstep(0.08, 0.65, facing));
            colour = colour * depth_tint * (0.28 + 0.72 * pow(facing, 0.82));
        }
    } else if (kind > 3.5 && kind < 4.5) {
        let sun_d = normalize(surfaces[sfc].sun_dir.xyz);
        let back = pow(max(dot(-pbr_input.V, sun_d), 0.0), 3.0);
        let sun_lit = clamp(surfaces[sfc].place.x / 100000.0, 0.0, 1.0) * max(sun_d.y, 0.0);
@if(VERTEX_UVS_A) {
        if (surfaces[sfc].look.y > 1.5 && cam_dist < 5.0) {
            let across = abs(in.uv.x);
            let detail = 1.0 - smoothstep(0.12, 0.85, fwidth(in.uv.x));
            let rib = 1.0 - smoothstep(0.015, 0.16, across);
            let edge = smoothstep(0.72, 1.0, across);
            colour *= 1.0 + (0.18 * rib + 0.14 * edge - 0.052) * detail;
        }
}
        pbr_input.material.reflectance *= 0.55;
        rough = max(rough, 0.62);
        let leaf_trans = vec3<f32>(0.88, 1.02, 0.44);
        emit = colour * leaf_trans * (back * 0.28) * sun_lit * sky * 0.06;
    } else if (kind > 5.5) {
        let view_dir = normalize(view.world_position - p);
        let wn_geo = normalize(pbr_input.world_normal);
        let slope = length(wn_geo.xz);
        let flow_xz = select(vec2<f32>(0.707, 0.707), normalize(wn_geo.xz), slope > 0.02);
        let perp_xz = vec2<f32>(-flow_xz.y, flow_xz.x);
        let flow_u = dot(p.xz, flow_xz);
        let flow_v = dot(p.xz, perp_xz);
        let flow_spd = 0.85 + 2.6 * clamp(slope, 0.0, 0.8);
        let q1 = vec2<f32>(flow_u * 1.6 - globals.time * flow_spd, flow_v * 3.4);
        let q2 = vec2<f32>(flow_u * 3.5 - globals.time * flow_spd * 1.35 + 4.1, flow_v * 6.8 - 2.3);
        let g1 = vnoise_grad(q1);
        let g2 = vnoise_grad(q2);
        let dg = g1 * 0.62 + g2 * 0.38;
        let riffle_amp = 0.14 + 0.32 * clamp(slope * 2.2, 0.0, 1.0);
        var wn = normalize(wn_geo + vec3<f32>(
            (flow_xz.x * dg.x + perp_xz.x * dg.y) * riffle_amp,
            0.0,
            (flow_xz.y * dg.x + perp_xz.y * dg.y) * riffle_amp,
        ));
        if (surfaces[sfc].weather.x > 0.0) {
            let rp = rain_ripple(p.xz, surfaces[sfc].ripples.x, globals.time, length(fwidth(p.xz))) * surfaces[sfc].weather.x * 0.45;
            wn = normalize(wn + vec3<f32>(-rp.x, 0.0, -rp.y));
        }
        pbr_input.N = wn;
        let r1 = vnoise(vec2<f32>(flow_u * 1.9 - globals.time * flow_spd * 1.1, flow_v * 3.8));
        let r2 = vnoise(vec2<f32>(flow_u * 4.4 - globals.time * flow_spd * 1.5 + 7.3, flow_v * 7.6 + 2.9));
        let crest = smoothstep(0.54, 0.84, r1 * 0.60 + r2 * 0.40);
        let steepness = smoothstep(0.20, 0.55, slope);
        let foam = clamp(steepness * crest * 0.52 + smoothstep(0.45, 0.78, slope) * 0.16, 0.0, 0.55);
        let facing = clamp(dot(wn, view_dir), 0.0, 1.0);
        let fresnel = 0.02 + 0.98 * pow(1.0 - facing, 5.0);
        let water_tint = mix(colour * 0.48, colour * 0.76, facing);
        colour = mix(water_tint, vec3<f32>(0.76, 0.80, 0.84), foam);
        rough = mix(0.08, 0.56, foam);
        let night_k = 1.0 - smoothstep(0.0, max(surfaces[sfc].place.w, 1.0), surfaces[sfc].place.x);
        emit = vec3<f32>(0.02, 0.025, 0.035) * fresnel * night_k;
        pbr_input.material.reflectance = mix(vec3<f32>(0.24), vec3<f32>(0.16), foam);
        stream_alpha = clamp(mix(alpha, 0.88, max(fresnel * 0.45, foam * 0.75)), 0.34, 0.92);
    }

    let fp_xz = length(fwidth(p.xz));
@if(VERTEX_UVS_A) {
        if (surfaces[sfc].road.z > 0.5 || (surfaces[sfc].road.w > 0.5 && up > 0.88)) {
            let kerb = surfaces[sfc].road.z > 0.5;
            let step_m = select(1.60, 0.915, kerb);
            let cell = in.uv / step_m;
            let edge_m = abs(fract(cell + 0.5) - 0.5) * step_m;
            let gap = select(min(edge_m.x, edge_m.y), edge_m.x, kerb);
            let pixel = max(0.001, fp_xz * 0.42);
            let seam = (1.0 - smoothstep(0.001, 0.009 + pixel, gap)) * min(1.0, 0.013 / pixel);
            let rim = (1.0 - smoothstep(0.0, 0.034 + pixel, gap)) * min(1.0, 0.035 / pixel);
            let id = select(floor(cell), vec2<f32>(floor(cell.x), 0.0), kerb);
            let tone = (hash2(id + vec2<f32>(4.0, 9.0)) - 0.5) * 0.17;
            colour *= (1.0 + tone - 0.51 * seam - 0.14 * rim) * select(1.0, 1.26, kerb);
            rough = min(1.0, rough + seam * 0.09);
            if (kerb && cam_dist < 15.0) {
                let face_uv = in.uv;
                let close = 1.0 - smoothstep(6.0, 15.0, cam_dist);
                let chips = vnoise(face_uv * vec2<f32>(72.0, 97.0));
                let pits = vnoise(face_uv * 232.0);
                let runnels = vnoise(face_uv * vec2<f32>(21.0, 4.3));
                let tide = 0.038 + 0.047 * runnels + 0.025 * (chips - 0.5);
                let deposit = (1.0 - smoothstep(0.0, tide, face_uv.y)) * (1.0 - smoothstep(0.12, 0.48, up));
                let worn = smoothstep(0.53, 0.82, chips * 0.65 + pits * 0.35);
                let fine = 1.0 - smoothstep(0.001, 0.009, pixel);
                colour *= vec3<f32>(1.0) - close * deposit * vec3<f32>(0.53, 0.58, 0.65);
                colour *= 1.0 + close * ((runnels - 0.5) * 0.11 + fine * ((pits - 0.5) * 0.41 - worn * 0.28) - worn * rim * 0.34);
                rough = mix(rough, 0.96, close * clamp(deposit + worn, 0.0, 1.0));
            }
        }
}
    var wheel = 0.0;
    var gutter = 0.0;
    var pooling = 0.0;
    var polish_film = 0.0;
    if (surfaces[sfc].road.x > 0.0 && cam_dist < 135.0) {
        let uv = vec2<f32>(p.x, -p.z) * surfaces[sfc].road.x + 0.5;
        let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
        let fade = (1.0 - smoothstep(0.49, 0.5, edge)) * (1.0 - smoothstep(65.0, 135.0, cam_dist));
        let mask = pavement_at(uv) * fade;
        let contact = (1.0 - 0.68 * mask.b) * (1.0 - 0.72 * mask.a);
        colour *= contact;
        pbr_input.specular_occlusion *= contact;
        let red_lane = smoothstep(0.05, 0.15, tint_mul.r - max(tint_mul.g, tint_mul.b));
        let grain = (vnoise(p.xz * 8.7) - 0.5) * (1.0 - smoothstep(0.04, 0.18, fp_xz));
        let blotch = vnoise(p.xz * 0.84 + vec2<f32>(0.0, 12.7)) - 0.5;
        let mottled = (macro01 - 0.5) * 0.46 + blotch * 0.37 + grain * 0.23;
        wheel = mask.r * surfaces[sfc].road.y * (1.0 - 0.75 * red_lane) * clamp(0.84 + mottled, 0.25, 1.0);
        gutter = mask.g * (1.0 - 0.55 * red_lane) * clamp(0.80 + 1.65 * mottled, 0.18, 1.0);
        let worn = clamp(1.55 * wheel + 0.86 * gutter + 0.45 * surfaces[sfc].road.z * fade, 0.0, 1.0);
        pooling = (0.15 * grain + 0.08 * blotch) * surfaces[sfc].road.y * fade + 0.08 * wheel;
        polish_film = worn * smoothstep(-0.28, 0.26, 0.85 * grain + 0.42 * blotch + 0.09);
        let polish = 0.18 * wheel;
        let stain = gutter * mix(0.27, 0.44, surfaces[sfc].road.y);
        colour *= (1.0 + fade * mottled * mix(0.56, 0.32, red_lane) - polish) * (vec3<f32>(1.0) - stain * vec3<f32>(0.84, 0.94, 1.0));
        rough = mix(rough, 0.80, red_lane * 0.45);
        rough = clamp(rough - 0.10 * wheel + 0.09 * gutter + 0.12 * mottled * fade, 0.12, 1.0);
        if (wheel > 0.02) {
            pbr_input.material.reflectance = mix(pbr_input.material.reflectance, vec3<f32>(0.58), wheel * 0.12);
        }
        if (surfaces[sfc].road.y > 0.5 && cam_dist < 28.0 && up > 0.8) {
            let mid_fine = (1.0 - smoothstep(0.008, 0.045, fp_xz)) * (1.0 - smoothstep(12.0, 28.0, cam_dist));
            let mid_agg = vnoise(p.xz * 22.0) * 0.6 + vnoise(p.xz * 6.5) * 0.4;
            rough = clamp(rough + mid_fine * 0.09 * (mid_agg - 0.5), 0.14, 1.0);
            colour *= 1.0 + mid_fine * 0.14 * (mid_agg - 0.5);
            if (cam_dist < 9.0) {
                let fine = (1.0 - smoothstep(0.0013, 0.009, fp_xz)) * (1.0 - smoothstep(4.0, 9.0, cam_dist));
                let gravel = p.xz * 142.0;
                let coarse = vnoise(gravel);
                let speckle = vnoise(gravel * 2.31);
                let stone = smoothstep(0.51, 0.81, coarse * 0.69 + speckle * 0.31);
                let silt = gutter * smoothstep(0.31, 0.72, vnoise(p.xz * 6.2) + (coarse - 0.5) * 0.58);
                colour *= 1.0 + fine * (0.71 * stone + 0.42 * (speckle - 0.5) - 0.10);
                colour = mix(colour, vec3<f32>(0.115, 0.084, 0.053), silt * (0.24 + 0.31 * fine));
                let bump = vnoise_grad(gravel);
                pbr_input.N = normalize(pbr_input.N - vec3<f32>(bump.x, 0.0, bump.y) * fine * 0.19);
                rough = clamp(rough + fine * (0.10 * silt - 0.14 * stone), 0.15, 1.0);
            }
        }
    }
    let wet_weather = surfaces[sfc].weather.x * surfaces[sfc].answer.x * clamp(0.76 + 0.40 * macro01, 0.0, 1.0);
    let damp_hum = surfaces[sfc].env.x * (0.35 + 0.65 * north_face) * (0.35 + 0.65 * shade_k) * 0.32 * surfaces[sfc].answer.x;
    let wet = max(wet_weather, damp_hum);
    var puddle = 0.0;
    var puddle_rim = 0.0;
    let puddle_dist = 1.0 - smoothstep(38.0, 115.0, cam_dist);
    if (wet_weather > 0.01 && surfaces[sfc].water.w > 0.5 && puddle_dist > 0.01 && kind < 0.5 && !clear_glass && up > 0.945) {
        let pq = p.xz / 5.4;
        let pw = vec2<f32>(vnoise(pq + vec2<f32>(3.1, 7.4)), vnoise(pq + vec2<f32>(19.3, 11.2))) - 0.5;
        let p1 = pq + pw * 0.42;
        let p2 = vec2<f32>(p1.x * 0.799 - p1.y * 0.602, p1.x * 0.602 + p1.y * 0.799) * 2.15 + vec2<f32>(11.7, 23.1);
        let p3 = vec2<f32>(p1.x * 0.326 + p1.y * 0.946, -p1.x * 0.946 + p1.y * 0.326) * 4.3 + vec2<f32>(5.3, 17.9);
        let puddle_n = vnoise(p1) * 0.52 + vnoise(p2) * 0.32 + vnoise(p3) * 0.16 + 0.13 * gutter + pooling;
        let up_k = smoothstep(0.945, 0.992, up) * puddle_dist;
        puddle = smoothstep(0.55, 0.62, puddle_n) * up_k;
        puddle_rim = smoothstep(0.46, 0.55, puddle_n) * (1.0 - smoothstep(0.55, 0.61, puddle_n)) * up_k;
    }
    let wet_albedo = mix(surfaces[sfc].weather.w * (1.0 - 0.15 * puddle_rim), surfaces[sfc].weather.w * 0.66, puddle);
    let damp_rough = clamp(rough * 0.54, 0.26, 0.56) * (1.0 - 0.46 * polish_film);
    let wet_rough = mix(damp_rough, 0.025, puddle);
    colour = mix(colour, colour * wet_albedo, wet);
    rough = mix(rough, min(rough, wet_rough), wet);
    let puddle_film = wet * puddle;
    let film = clamp(wet * 1.4, 0.0, 1.0) * smoothstep(0.4, 0.9, up);
    if (puddle_film > 0.01) {
        pbr_input.material.reflectance = mix(pbr_input.material.reflectance, vec3<f32>(0.54), puddle_film);
        let level = 0.96 - 0.19 * surfaces[sfc].road.y * (1.0 - smoothstep(0.01, 0.08, fp_xz));
        var pn = normalize(mix(pbr_input.N, vec3<f32>(0.0, 1.0, 0.0), puddle_film * level));
        let rp = rain_ripple(p.xz, surfaces[sfc].ripples.x * 1.4, globals.time, fp_xz) * 0.36 * puddle_film;
        pn = normalize(pn + vec3<f32>(-rp.x, 0.0, -rp.y));
        pbr_input.N = pn;
    }
    let snow = surfaces[sfc].weather.y * surfaces[sfc].answer.y * smoothstep(surfaces[sfc].weather.z - 0.08, surfaces[sfc].weather.z + 0.08, up);
    colour = mix(colour, surfaces[sfc].snow.rgb, snow);
    rough = mix(rough, surfaces[sfc].answer.w, snow);
    pbr_input.N = normalize(mix(pbr_input.N, normalize(pbr_input.world_normal), snow * 0.85));
@if(!SKINNED) {
    if (cam_dist < 9.0 && (up > 0.45 || surfaces[sfc].look.y > 1.5)) {
        let delta = p - frame_at(0u).xyz;
        if (dot(delta, delta) < 3.0) {
            let shape = frame_at(3u);
            let h = max(0.06, shape.w);
            let height_fade = 1.0 - smoothstep(h * 0.28, h * 0.66, abs(delta.y + h * 0.43));
            let along = dot(shape.xy, delta.xz);
            let across = dot(shape.xy, vec2<f32>(delta.z, -delta.x));
            let uv = vec2<f32>(along / max(0.05, shape.z * 0.58), across / max(0.045, 0.82 * h));
            let cover = (1.0 - smoothstep(0.02, 1.4, dot(uv, uv))) * height_fade * (1.0 - smoothstep(6.5, 9.0, cam_dist));
            let contact = select(1.0, 1.0 - 0.57 * cover, shape.z > 0.0);
            colour *= contact;
            pbr_input.specular_occlusion *= contact;
        }
    }
}
    let out_alpha = select(alpha, stream_alpha, kind > 5.5);
    let diffuse_rgb = select(colour, colour * out_alpha, clear_glass || kind > 5.5);
    pbr_input.material.base_color = vec4<f32>(diffuse_rgb, out_alpha);
    let is_water_or_glass = is_window_glass || (kind > 1.5 && kind < 3.5) || kind > 5.5;
    rough = max(rough, select(0.12, 0.05, is_water_or_glass));
    let glow = pbr_input.material.emissive.rgb * select(colour, vec3<f32>(1.0), kind > 0.5 && kind < 1.5);
    pbr_input.material.emissive = vec4<f32>(glow + emit, 1.0);
    pbr_input.material.perceptual_roughness = rough;

    var out: FragmentOutput;
    if (kind > 4.5 && kind < 5.5) {
        out.color = vec4<f32>(colour + pbr_input.material.emissive.rgb, out_alpha);
    } else {
        pbr_input.clearcoat_N = normalize(pbr_input.world_normal);
        out.color = apply_pbr_lighting(pbr_input);
        let night_sky = 1.0 - smoothstep(0.0, max(surfaces[sfc].place.w, 1.0), surfaces[sfc].place.x);
        let sky_radiance = min(0.22, night_sky * (0.20 + 0.33 * surfaces[sfc].env.y) * view.exposure / PI);
        if (surfaces[sfc].look.x == 4.0 && surfaces[sfc].look.y < 1.5 && cam_dist < 16.0) {
            let edge = 1.0 - clamp(dot(pbr_input.N, pbr_input.V), 0.0, 1.0);
            let reach = smoothstep(-0.24, 0.65, pbr_input.N.y) * sky * (1.0 - smoothstep(6.0, 16.0, cam_dist));
            let wax = edge * edge * reach * (0.075 * sky_radiance + 0.011 * surfaces[sfc].weather.x);
            out.color = vec4<f32>(out.color.rgb + vec3<f32>(0.45, 0.76, 1.0) * wax * (1.0 - snow), out.color.a);
        }
        if (film > 0.01 && kind < 0.5 && !is_window_glass) {
            let n_dot_v = max(dot(pbr_input.N, pbr_input.V), 0.0001);
            let f0 = 0.16 * pbr_input.material.reflectance * pbr_input.material.reflectance;
            let flat_sheen = ambient_light(vec4<f32>(p, 1.0), pbr_input.N, pbr_input.V, n_dot_v, vec3<f32>(0.0), f0, rough, pbr_input.diffuse_occlusion) * view.exposure;
            let ray = reflect(-pbr_input.V, pbr_input.N);
            let bearing = atan2(ray.z, ray.x);
            let roofs = 0.15 + 0.20 * vnoise(vec2<f32>(bearing * 6.0 + p.x * 0.03, p.z * 0.03)) + 0.05 * vnoise(vec2<f32>(bearing * 27.0, 5.3));
            let open_sky = smoothstep(roofs - 0.03, roofs + 0.05, ray.y);
            let mirrored = mix(0.08 + 0.16 * open_sky, mix(0.20, 0.62, open_sky), puddle);
            let skim = polish_film * (0.23 + 0.20 * open_sky) * wet_weather * (1.0 - snow);
            let sheen_gain = vec3<f32>(mirrored - 1.0) + vec3<f32>(0.57, 0.77, 1.0) * skim;
            out.color = vec4<f32>(max(out.color.rgb + flat_sheen * sheen_gain * film, vec3<f32>(0.0)), out.color.a);
        }
        if (kind > 5.5) {
            out.color.a = out_alpha;
        }
        if (surfaces[sfc].wind.w > 0.01) {
            let ndotv = clamp(dot(pbr_input.N, pbr_input.V), 0.0, 1.0);
            let sun = surfaces[sfc].sun_dir.xyz;
            let backlit = smoothstep(-0.25, 0.94, -dot(sun, pbr_input.V));
            let grazing = pow(1.0 - ndotv, 2.6);
            let light = dot(out.color.rgb, vec3<f32>(0.213, 0.715, 0.072));
            let pigment = dot(diffuse_rgb, vec3<f32>(0.213, 0.715, 0.072));
            let irradiance = min(light / max(pigment, 0.06), surfaces[sfc].place.x * view.exposure / PI);
            var sheen = grazing * (0.065 + 0.23 * backlit);
@if(VERTEX_TANGENTS) {
            let along = dot(in.world_tangent.xyz, sun + pbr_input.V);
            sheen += 0.055 * exp(-5.0 * along * along) * max(dot(pbr_input.N, sun), 0.0);
}
            let sheen_col = mix(diffuse_rgb, vec3<f32>(0.92, 0.90, 0.86), 0.30);
            out.color = vec4<f32>(out.color.rgb + sheen_col * sheen * surfaces[sfc].wind.w * irradiance, out.color.a);
            let moonlit = mix(diffuse_rgb, vec3<f32>(0.42, 0.50, 0.62), 0.10) * vec3<f32>(0.86, 0.95, 1.12);
            let shelter = frame_at(2u).y * (1.0 - smoothstep(2.5, 5.0, cam_dist));
            let loft = smoothstep(-0.65, 0.85, pbr_input.N.y);
            let damp_edge = grazing * loft * surfaces[sfc].weather.x * min(0.045, 0.07 * irradiance + 0.018 * night_sky);
            let air = moonlit * night_sky * (0.10 + 0.16 * ndotv + 0.12 * grazing) + vec3<f32>(0.53, 0.73, 1.0) * damp_edge;
            out.color = vec4<f32>(out.color.rgb + air * (1.0 - shelter), out.color.a);
            if (shelter > 0.0) {
                let luma = dot(out.color.rgb, vec3<f32>(0.213, 0.715, 0.072));
                let peak = max(0.0, luma - 0.15);
                let shoulder = 0.07 + 0.46 * pigment;
                let soft = out.color.rgb * (1.0 - peak / max(luma, 0.001) * (peak / (peak + shoulder)));
                let bounce = mix(vec3<f32>(1.0, 0.68, 0.46), vec3<f32>(0.71, 0.82, 1.0), loft);
                let fill = bounce * (diffuse_rgb * 0.23 + vec3<f32>(0.008 + 0.009 * loft + 0.025 * grazing));
                let lift = dot(fill, vec3<f32>(0.213, 0.715, 0.072));
                let den = soft + fill * (lift / (lift + max(0.0, luma)));
                out.color = vec4<f32>(mix(out.color.rgb, den, shelter), out.color.a);
            }
        }
        if (pbr_input.material.clearcoat > 0.25 && kind < 0.5 && !is_window_glass && !vehicle_glass) {
            let n_dot_v = clamp(dot(pbr_input.N, pbr_input.V), 0.0, 1.0);
            let coat = 0.035 + 0.62 * pow(1.0 - n_dot_v, 5.0);
            let ray = reflect(-pbr_input.V, pbr_input.N);
            let bearing = atan2(ray.z, ray.x);
            let roofs = 0.09 + 0.14 * vnoise(vec2<f32>(bearing * 6.0, 3.7)) + 0.04 * vnoise(vec2<f32>(bearing * 27.0, 9.1));
            let open_sky = smoothstep(roofs - 0.10, roofs + 0.12, ray.y);
            let overhead = mix(vec3<f32>(0.80, 0.86, 0.94), vec3<f32>(0.34, 0.50, 0.76), smoothstep(0.1, 0.9, ray.y));
            let around = mix(vec3<f32>(0.10, 0.098, 0.092), vec3<f32>(0.22, 0.21, 0.195), smoothstep(-0.35, 0.02, ray.y));
            let world = mix(around, overhead * 1.9, open_sky) * (1.0 - snow) * mix(0.35, 1.0, sky);
            let lit = surfaces[sfc].place.x * 0.20 / PI * view.exposure;
            let cool = vec3<f32>(0.34, 0.56, 0.91) * sky_radiance * select(0.0, 0.46, vehicle_paint);
            out.color = vec4<f32>(out.color.rgb * (1.0 - coat * 0.6) + world * coat * (vec3<f32>(lit) + cool), out.color.a);
        }
        if (vehicle_glass) {
            let facing = clamp(abs(dot(pbr_input.N, pbr_input.V)), 0.0, 1.0);
            let fresnel = 0.06 + 0.94 * pow(1.0 - facing, 4.2);
            let ray = reflect(-pbr_input.V, pbr_input.N);
            let horizon = smoothstep(-0.06, 0.14, ray.y);
            let sky_grad = mix(vec3<f32>(0.70, 0.78, 0.88), vec3<f32>(0.20, 0.36, 0.62), smoothstep(0.0, 0.65, max(ray.y, 0.0)));
            let ambient = mix(vec3<f32>(0.075, 0.068, 0.062), sky_grad, horizon);
            let sun_d = normalize(surfaces[sfc].sun_dir.xyz);
            let sun_glint = pow(max(dot(ray, sun_d), 0.0), 110.0) * max(sun_d.y, 0.0) * 1.4;
            let reflected = (ambient + vec3<f32>(sun_glint)) * (surfaces[sfc].place.x / PI) * view.exposure * fresnel * (1.0 - snow);
            let tint = vec3<f32>(0.08, 0.12, 0.15);
            let opacity = mix(max(alpha, 0.86), 1.0, fresnel);
            let sky_edge = sky_grad * sky_radiance * horizon * fresnel * (1.0 - snow) * 0.54;
            out.color = vec4<f32>(out.color.rgb * mix(tint, vec3<f32>(1.0), snow) + reflected * 0.85 + sky_edge, opacity);
        } else if (is_window_glass && abs(up) < 0.65) {
            let ndotv = clamp(dot(pbr_input.N, pbr_input.V), 0.0, 1.0);
            let r0 = pbr_input.material.reflectance.r;
            let f0 = clamp(0.16 * r0 * r0, 0.05, 0.10);
            let fresnel = f0 + (1.0 - f0) * pow(1.0 - ndotv, 4.2);
            let refl_dir = reflect(-pbr_input.V, pbr_input.N);
            let sky_gain = select(mix(0.45, 1.0, sky), 1.0, clear_glass);
            let sky_up = smoothstep(-0.06, 0.14, refl_dir.y) * sky_gain;
            let night_k = 1.0 - smoothstep(0.0, max(surfaces[sfc].place.w, 1.0), surfaces[sfc].place.x);
            let sky_refl = mix(vec3<f32>(0.72, 0.80, 0.90), vec3<f32>(0.20, 0.38, 0.66), smoothstep(0.0, 0.65, max(0.0, refl_dir.y)));
            let bearing = atan2(refl_dir.z, refl_dir.x);
            let skyline = 0.10 + 0.15 * vnoise(vec2<f32>(bearing * 7.0 + p.x * 0.02, 3.7)) + 0.05 * vnoise(vec2<f32>(bearing * 31.0, 9.1));
            let across = smoothstep(skyline - 0.02, skyline + 0.03, refl_dir.y);
            let street = mix(vec3<f32>(0.17, 0.155, 0.14), vec3<f32>(0.24, 0.23, 0.215), vnoise(vec2<f32>(bearing * 23.0, refl_dir.y * 19.0)));
            let day_refl = mix(vec3<f32>(0.095, 0.088, 0.080), mix(street, sky_refl, across), sky_up);
            let night_refl = mix(vec3<f32>(0.036, 0.048, 0.072), vec3<f32>(0.13, 0.18, 0.28), sky_up * across);
            let refl_col = mix(day_refl, night_refl, night_k);
            let sun_d = normalize(surfaces[sfc].sun_dir.xyz);
            let sun_glint = pow(max(dot(refl_dir, sun_d), 0.0), 96.0) * max(sun_d.y, 0.0) * (1.0 - night_k) * 1.1;
            let glass_lux = max(surfaces[sfc].place.x * select(0.42, 0.08, clear_glass), 0.45 * night_k);
            let glass_env = (glass_lux / PI) * view.exposure;
            let reflection = (refl_col + vec3<f32>(sun_glint)) * fresnel * glass_env;
            let framed = pane.y < -1.9 && pane.x >= -0.01 && pane.x <= 1.01;
            let depth = select(1.0, far_glass, clear_glass);
            let interior = emit * view.exposure;
            let light_level = dot(interior, vec3<f32>(0.2126, 0.7152, 0.0722));
            let transmitted = interior / (1.0 + light_level * 0.72);
            let glass = mix(out.color.rgb, transmitted, select(0.0, depth * 0.97, framed));
            let tint_glass = select(glass, glass * 0.35, clear_glass);
            out.color = vec4<f32>(tint_glass + reflection, out.color.a);
            if (clear_glass) {
                out.color.a = clamp(max(alpha + fresnel * (1.0 - alpha) * 0.45, far_glass * 0.92), alpha, 0.92);
            }
        }
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
