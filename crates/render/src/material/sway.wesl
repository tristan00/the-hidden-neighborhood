import bevy_pbr::render::mesh_bindings::mesh;
@if(BINDLESS)
import bevy_render::bindless::bindless_textures_2d;
@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@if(PREPASS_PIPELINE)
import bevy_pbr::render::{mesh_functions, skinning, view_transformations::position_world_to_clip};
@if(PREPASS_PIPELINE)
import bevy_render::globals::Globals;
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::{
    mesh_functions,
    skinning,
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::globals,
};

@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> globals: Globals;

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
@group(3) @binding(54) var frame_data: texture_2d<f32>;
}

var<private> sfc: u32;

@if(SURFACE_SWAY)
fn sway(p: vec3<f32>, t: f32, weight: f32) -> vec3<f32> {
    let w = surfaces[sfc].wind;
    if (surfaces[sfc].look.y < 0.5 || w.x <= 0.0 || weight <= 0.0) {
        return vec3<f32>(0.0);
    }
    let transit = dot(p.xz, vec2<f32>(0.88, 0.475)) / max(w.x, 2.0);
    let gust = sin(TAU * (t - transit) / w.z);
    let eddy = sin(TAU * (t * 0.73 - transit * 0.65) / (w.z * 1.37) + p.y * 0.31);
    let phase = dot(p, vec3<f32>(2.3, 1.25, -1.4));
    let ripple = sin(TAU * t * 1.65 / w.z - phase);
    let shiver = surfaces[sfc].shiver.x * w.x * sin(TAU * surfaces[sfc].shiver.y * t + phase * 2.7);
    let wind = w.x * w.y / (1.0 + 0.035 * w.x);
    let dx = (wind * (gust * 0.65 + eddy * 0.25 + ripple * 0.12) + shiver) * weight;
    let dz = (wind * (gust * 0.32 + eddy * 0.28 - ripple * 0.10) + shiver * 0.6) * weight;
    let dy = (-0.18 * abs(dx) + shiver * 0.35 * weight);
    return vec3<f32>(dx, dy, dz);
}

@if(SURFACE_SWAY && VERTEX_UVS_A)
fn part_grass(p: vec3<f32>, height: f32, instance: u32, start: u32) -> vec3<f32> {
    var offset = vec2<f32>(0.0);
    if (surfaces[sfc].look.y > 1.5 && height > 0.0 && height < 0.55) {
        for (var i = 0u; i < 6u; i++) {
@if(BINDLESS) {
            let slot = mesh[instance].material_and_lightmap_bind_group_slot & 0xffffu;
            let actor = textureLoad(bindless_textures_2d[surface_indices[slot].frame], vec2<u32>(start + i, 0u), 0);
}
@else
            let actor = textureLoad(frame_data, vec2<u32>(start + i, 0u), 0);
            if (actor.z <= 0.0) {
                break;
            }
            let delta = p.xz - actor.xy;
            let r = length(delta);
            offset += delta * (actor.w * height * max(0.0, 1.0 - r / actor.z) / max(r, 0.06));
        }
    }
    return vec3<f32>(offset.x, 0.0, offset.y);
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
@if(BINDLESS)
    sfc = surface_indices[mesh[vertex_in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu].data;
@else
    sfc = 0u;
    let vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    let mesh_world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
@if(SKINNED)
    var world_from_local = skinning::skin_model(vertex.joint_indices, vertex.joint_weights, vertex_in.instance_index);
@else
    var world_from_local = mesh_world_from_local;
@if(SURFACE_SWAY) {
    var sway_weight = 1.0;
@if(VERTEX_COLORS) {
    sway_weight = clamp((vertex.color.a - 0.35) / 0.65, 0.0, 1.0);
}
@if(VERTEX_UVS_A) {
    if (surfaces[sfc].look.y > 1.5) {
        sway_weight *= min(0.72, max(vertex.uv.y, 0.0) * 3.35);
    }
    if (surfaces[sfc].look.x == 9.0 || surfaces[sfc].look.x == 10.0) {
        let willow = surfaces[sfc].look.x == 10.0;
        let tip = select(1.0 - vertex.uv.y, vertex.uv.y, willow);
        sway_weight *= mix(0.065, select(0.86, 1.36, willow), smoothstep(0.05, 1.0, tip));
    }
}
}
@if(PREPASS_PIPELINE) {
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
@if(SURFACE_SWAY) {
    var d = sway(out.world_position.xyz, globals.time, sway_weight);
@if(VERTEX_UVS_A)
    d += part_grass(out.world_position.xyz, vertex.uv.y, vertex_in.instance_index, 4u);
    out.world_position = vec4<f32>(out.world_position.xyz + d, out.world_position.w);
}
    out.position = position_world_to_clip(out.world_position.xyz);
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS && SKINNED)
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS && !SKINNED)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, vertex_in.instance_index);
@if(MOTION_VECTOR_PREPASS) {
@if(SKINNED && HAS_PREVIOUS_SKIN)
    let prev_world_from_local = skinning::skin_prev_model(vertex.joint_indices, vertex.joint_weights, vertex_in.instance_index);
@else
    let prev_world_from_local = mesh_functions::get_previous_world_from_local(vertex_in.instance_index);
    var prev_pos = mesh_functions::mesh_position_local_to_world(prev_world_from_local, vec4<f32>(vertex.position, 1.0));
@if(SURFACE_SWAY) {
    var prev_d = sway(prev_pos.xyz, globals.time - globals.delta_time, sway_weight);
@if(VERTEX_UVS_A)
    prev_d += part_grass(prev_pos.xyz, vertex.uv.y, vertex_in.instance_index, 10u);
    prev_pos = vec4<f32>(prev_pos.xyz + prev_d, prev_pos.w);
}
    out.previous_world_position = prev_pos;
}
}
@else {
@if(VERTEX_NORMALS && SKINNED)
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
@if(VERTEX_NORMALS && !SKINNED)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);
@if(VERTEX_POSITIONS) {
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
@if(SURFACE_SWAY) {
    var d = sway(out.world_position.xyz, globals.time, sway_weight);
@if(VERTEX_UVS_A)
    d += part_grass(out.world_position.xyz, vertex.uv.y, vertex_in.instance_index, 4u);
    out.world_position = vec4<f32>(out.world_position.xyz + d, out.world_position.w);
}
    out.position = position_world_to_clip(out.world_position.xyz);
}
@if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, vertex_in.instance_index);
}
@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;
@if(VERTEX_COLORS)
    out.color = vertex.color;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
@if(VISIBILITY_RANGE_DITHER) {
    if (mesh_functions::get_tag(vertex_in.instance_index) == 1u) {
        out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex_in.instance_index, mesh_world_from_local[3]);
    }
}
    return out;
}
