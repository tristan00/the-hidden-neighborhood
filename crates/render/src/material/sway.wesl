@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@if(PREPASS_PIPELINE)
import bevy_pbr::render::{mesh_functions, view_transformations::position_world_to_clip};
@if(PREPASS_PIPELINE)
import bevy_render::globals::Globals;
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::{
    mesh_functions,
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
}

@group(3) @binding(100) var<uniform> surface: Surface;

fn hash3(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(127.1, 311.7, 74.7))) * 43758.5453);
}

fn sway(p: vec3<f32>, t: f32, weight: f32) -> vec2<f32> {
    let w = surface.wind;
    if (surface.look.y < 0.5 || w.x <= 0.0 || weight <= 0.0) {
        return vec2<f32>(0.0);
    }
    let gust = sin(TAU * (t - p.x / w.x) / w.z);
    let eddy = sin(TAU * (t * 0.73 - (p.x * 0.4 + p.z * 0.9) / w.x) / (w.z * 1.37));
    let phase = TAU * hash3(floor(p * 2.0));
    let shiver = surface.shiver.x * w.x * sin(TAU * surface.shiver.y * t + phase);
    return vec2<f32>(w.x * w.y * gust + shiver, w.x * w.y * 0.45 * eddy + shiver * 0.6) * weight;
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var sway_weight = 1.0;
@if(VERTEX_COLORS) {
    sway_weight = clamp((vertex.color.a - 0.35) / 0.65, 0.0, 1.0);
}
@if(PREPASS_PIPELINE) {
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    let d = sway(out.world_position.xyz, globals.time, sway_weight);
    out.world_position.x = out.world_position.x + d.x;
    out.world_position.z = out.world_position.z + d.y;
    out.position = position_world_to_clip(out.world_position.xyz);
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, vertex_in.instance_index);
@if(MOTION_VECTOR_PREPASS) {
    let prev_world_from_local = mesh_functions::get_previous_world_from_local(vertex_in.instance_index);
    var prev_pos = mesh_functions::mesh_position_local_to_world(prev_world_from_local, vec4<f32>(vertex.position, 1.0));
    let prev_d = sway(prev_pos.xyz, globals.time - globals.delta_time, sway_weight);
    prev_pos.x = prev_pos.x + prev_d.x;
    prev_pos.z = prev_pos.z + prev_d.y;
    out.previous_world_position = prev_pos;
}
}
@else {
@if(VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);
@if(VERTEX_POSITIONS) {
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    let d = sway(out.world_position.xyz, globals.time, sway_weight);
    out.world_position.x = out.world_position.x + d.x;
    out.world_position.z = out.world_position.z + d.y;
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
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex_in.instance_index, world_from_local[3]);
    return out;
}
