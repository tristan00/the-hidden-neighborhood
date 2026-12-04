@if(PREPASS_PIPELINE)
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
    mesh_view_bindings::{lights, globals as clock},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{Vertex, VertexOutput, FragmentOutput, decompress_vertex},
};

@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> clock: Globals;

@group(3) @binding(100) var<uniform> wind: vec4<f32>;
@group(3) @binding(101) var tones: texture_2d_array<f32>;
@group(3) @binding(102) var taps: sampler;
@group(3) @binding(103) var details: texture_2d_array<f32>;
@group(3) @binding(104) var<uniform> reach: vec4<f32>;

const PETALS = array<vec3<f32>, 8>(
    vec3<f32>(0.86, 0.83, 0.8),
    vec3<f32>(0.8, 0.42, 0.52),
    vec3<f32>(0.62, 0.05, 0.08),
    vec3<f32>(0.85, 0.58, 0.07),
    vec3<f32>(0.36, 0.24, 0.62),
    vec3<f32>(0.82, 0.26, 0.1),
    vec3<f32>(0.86, 0.64, 0.68),
    vec3<f32>(0.3, 0.36, 0.75),
);

const SPRAYS = 33u;
const WIRE = 44u;
const FALLEN = 45u;
const NEEDLE = 48u;
const DRAPE = 49u;
const THICKET = 51u;
const BARK = 52u;

fn sway(w: vec3<f32>, flex: f32, t: f32) -> vec3<f32> {
    let phase = dot(w.xz, vec2<f32>(0.21, 0.17));
    let gust = 0.55 + 0.45 * sin(t * 0.6 + phase * 0.35);
    let bend = (sin(t * 1.4 + phase) * 0.5 + 0.35) * gust * 0.1;
    let shiver = vec3<f32>(sin(t * 4.3 + w.x * 2.7 + w.y * 3.1), sin(t * 5.1 + w.z * 3.3), sin(t * 4.7 + w.y * 2.9 + w.z * 2.3)) * 0.016 * gust;
    return (vec3<f32>(wind.x, -0.15, wind.y) * bend + shiver) * flex * wind.z;
}

fn hash3(p: vec3<f32>) -> f32 {
    let q = vec3<u32>(vec3<i32>(floor(p * 4.0)) + vec3<i32>(65536));
    var h = (q.x * 1597334677u) ^ (q.y * 3812015801u) ^ (q.z * 2798796415u);
    h = (h ^ (h >> 15u)) * 2246822519u;
    h = h ^ (h >> 13u);
    return f32(h) / 4294967295.0;
}

fn ortho() -> bool {
    return view.clip_from_view[3].w == 1.0;
}

fn brink(end: f32) -> vec2<f32> {
    return vec2<f32>(0.78, 1.0) * max(end, 0.1);
}

fn lod(code: u32) -> u32 {
    return code >> 9u;
}

fn gone(mode: u32, d: f32) -> bool {
    let rim = brink(reach.x);
    let brow = brink(reach.y);
    let close = (mode == 1u || mode == 4u) && d > rim.y + 4.0;
    let middling = mode == 2u && ((d < rim.x - 4.0 && !ortho()) || d > brow.y + 4.0);
    return close || middling || (mode == 3u && d < brow.x - 4.0);
}

fn grain(at: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(at + 5.588238 * f32(clock.frame_count % 16u), vec2<f32>(0.06711056, 0.00583715))));
}

@vertex
fn vertex(raw: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let v = decompress_vertex(raw, raw.instance_index);
    let model = mesh_functions::get_world_from_local(raw.instance_index);
    let still = mesh_functions::mesh_position_local_to_world(model, vec4<f32>(v.position, 1.0)).xyz;
    var flex = 0.0;
    var size = 0.0;
    var code = 0u;
@if(VERTEX_UVS_B) {
    flex = fract(v.uv_b.y + 0.004);
    size = floor(v.uv_b.y + 0.004) / 50.0;
    code = u32(v.uv_b.x + 0.5);
    out.uv_b = vec2<f32>(v.uv_b.x, size);
}
    let mode = lod(code);
    var spread = vec3<f32>(0.0);
    var uv = vec2<f32>(0.0);
@if(VERTEX_UVS_A)
    uv = v.uv;
    if (size > 0.0) {
        let toward = select(normalize(view.world_position - still), view.world_from_view[2].xyz, ortho());
        let right = normalize(select(vec3<f32>(toward.z, 0.0, -toward.x), vec3<f32>(1.0, 0.0, 0.0), abs(toward.y) > 0.98));
        let up = cross(toward, right);
        let layer = code % 64u;
        let squash = select(1.0, 1.0 - 0.1 * f32((code / 64u) % 8u), layer <= NEEDLE);
        let c = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let turn = (hash3(v.position * 7.0) - 0.5) * select(5.0, 0.3, layer == DRAPE);
        let q = vec2<f32>(c.x * cos(turn) - c.y * sin(turn), c.x * sin(turn) + c.y * cos(turn));
        spread = (right * q.x + up * q.y * squash) * size;
    }
    let w = still + spread + sway(still, flex, clock.time);
    out.world_position = vec4<f32>(w, 1.0);
    out.position = position_world_to_clip(w);
    let away = distance(still, view.lod_view_world_position);
    let tiny = mode == 0u && ((code % 64u == FALLEN && away > select(36.0, 12.0, ortho())) || (code % 64u > SPRAYS && code % 64u < WIRE && away > 80.0));
    if (tiny || gone(mode, away) || (ortho() && mode == 2u && size == 0.0 && code % 64u < SPRAYS)) {
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(VERTEX_UVS_A)
    out.uv = uv;
@if(!PREPASS_PIPELINE && VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, raw.instance_index);
@if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, raw.instance_index);
@if(VERTEX_COLORS) {
    var tone = v.color.rgb * v.color.rgb;
    if (mode == 1u) {
        tone = tone * mix(vec3<f32>(0.88, 0.9, 0.86), vec3<f32>(1.16, 1.06, 0.96), hash3(model[3].xyz)) * (0.9 + 0.2 * hash3(model[3].zyx + 3.7));
    }
    out.color = vec4<f32>(tone, v.color.a);
}
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS)
    out.previous_world_position = vec4<f32>(still + spread + sway(still, flex, clock.time - clock.delta_time), 1.0);
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = raw.instance_index;
    return out;
}

fn cut(w: vec3<f32>, at: vec2<f32>, code: u32, size: f32, alpha: f32, dx: vec3<f32>, dy: vec3<f32>) -> bool {
    let layer = code % 64u;
    if (layer < THICKET && alpha < 0.5) {
        return true;
    }
    let g = grain(at);
    let mode = lod(code);
    let away = distance(w, view.lod_view_world_position);
    let rim = brink(reach.x);
    let brow = brink(reach.y);
    let inner = mix(rim.x, rim.y, 0.5);
    let outer = mix(brow.x, brow.y, 0.5);
    let mid = g < smoothstep(rim.x, inner, away) && g >= smoothstep(outer, brow.y, away);
    if (((mode == 1u || mode == 4u) && g < smoothstep(inner, rim.y, away)) || (mode == 2u && !mid) || (mode == 3u && g >= smoothstep(brow.x, outer, away))) {
        return true;
    }
    if (layer != WIRE && smoothstep(1.0, 0.4, distance(w, view.world_position)) > g) {
        return true;
    }
    let face = normalize(cross(dx, dy));
    return layer < SPRAYS && size == 0.0 && smoothstep(0.14, 0.03, abs(dot(face, normalize(view.world_position - w)))) > g;
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let code = u32(in.uv_b.x + 0.5);
    if (cut(in.world_position.xyz, in.position.xy, code, in.uv_b.y, textureSampleBias(tones, taps, in.uv, code % 64u, view.mip_bias).a, dpdx(in.world_position.xyz), dpdy(in.world_position.xyz))) {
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
    let layer = u32(in.uv_b.x + 0.5) % 64u;
    if (textureSampleBias(tones, taps, in.uv, layer, -2.0).a < 0.5 && layer < THICKET) {
        discard;
    }
}

@if(!PREPASS_PIPELINE)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let code = u32(in.uv_b.x + 0.5);
    let layer = code % 64u;
    let tone = textureSampleBias(tones, taps, in.uv, layer, view.mip_bias);
    let detail = textureSampleBias(details, taps, in.uv, layer, view.mip_bias);
    let w = in.world_position.xyz;
    let dx = dpdx(w);
    let dy = dpdy(w);
    let ux = dpdx(in.uv);
    let uy = dpdy(in.uv);
    if (cut(w, in.position.xy, code, in.uv_b.y, tone.a, dx, dy)) {
        discard;
    }
    var pbr_input = pbr_input_from_standard_material(in, true);
    let sun = lights.directional_lights[0].direction_to_light;
    let eye = normalize(view.world_position - w);
    var round = normalize(in.world_normal);
    var shade = in.color.a * (0.55 + 0.45 * detail.w);
    let t = normalize(dx * uy.y - dy * ux.y + vec3<f32>(1e-6, 0.0, 0.0));
    let b = normalize(dy * ux.x - dx * uy.x + vec3<f32>(0.0, 1e-6, 0.0));
    let n2 = detail.xy * 2.0 - 1.0;
    let petal = smoothstep(0.3, 0.8, detail.z);
    let colour = mix(in.color.rgb, PETALS[(code / 64u) % 8u], petal) * tone.rgb * 2.0;
    let leafy = layer < BARK && layer != WIRE;
    if (in.uv_b.y > 0.0) {
        let c = vec2<f32>(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
        let right = normalize(vec3<f32>(eye.z, 1e-5, -eye.x));
        round = normalize(round + 0.4 * (right * c.x + cross(eye, right) * c.y + eye * sqrt(max(0.0, 1.0 - dot(c, c)))));
        shade = shade * (0.82 + 0.18 * c.y);
    }
    pbr_input.N = normalize(round + (t * n2.x + b * n2.y) * select(1.0, 0.95, leafy));
    pbr_input.world_normal = round;
    pbr_input.material.perceptual_roughness = 0.9;
    pbr_input.material.reflectance = vec3<f32>(0.12);
    pbr_input.material.base_color = vec4<f32>(colour, 1.0);
    pbr_input.material.diffuse_transmission = 0.0;
    if (leafy) {
        let glow = pow(saturate(dot(-eye, sun)), 2.0);
        pbr_input.material.diffuse_transmission = 0.46 + 0.12 * glow;
        pbr_input.material.base_color = vec4<f32>(colour * mix(vec3<f32>(1.0), vec3<f32>(1.1, 1.06, 0.76), (0.1 + 0.9 * glow) * (1.0 - petal)), 1.0);
        pbr_input.material.reflectance = vec3<f32>(select(0.16, 0.04, in.uv_b.y > 0.0) * (1.0 - glow));
        pbr_input.material.perceptual_roughness = select(0.72, 0.45, layer == 14u || layer == 24u || layer == 27u || layer == 32u);
        pbr_input.world_position = vec4<f32>(w + sun * 0.7, 1.0);
    }
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * shade;
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * shade * 0.5;
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    pbr_input.world_position = in.world_position;
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
