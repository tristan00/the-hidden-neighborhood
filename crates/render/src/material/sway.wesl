// The world's vertices: the engine's own mesh vertex stage (bevy_pbr render/mesh.wesl, without
// skinning or morph targets, which the map's meshes never have), and a sway for the rows whose look
// is foliage (crates/render/src/material/look.rs): leaves and blades swing with the wind, the
// gusts running along the wind at its speed, and shiver; values from the surface uniform
// (defs/render/materials.toml [look.foliage], the weather's wind). The wind's bearing is stated
// nowhere: it blows along the engine's x. The main pass only: shadows keep the rest pose.
import bevy_pbr::render::{
    mesh_functions,
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::globals,
};

const TAU: f32 = 6.2831853;

// the same struct as world.wesl's (one uniform, read by both stages)
struct Surface {
    // x wetness, y snow cover, z the cosine of the steepest slope snow lies on, w albedo share of a wet surface
    weather: vec4<f32>,
    // x takes wetness, y takes snow, z roughness of a wet surface, w roughness of snow
    answer: vec4<f32>,
    // linear colour of snow
    snow: vec4<f32>,
    // cutaway: the walker's eye (world, xyz) and the radius (w, 0 when off); the camera (xyz) and
    // whether this surface is solid (w)
    cut: vec4<f32>,
    cut_from: vec4<f32>,
    // x: the luminance (cd/m2) of the surroundings (facades, ground), lighting what sees no sky
    bounce: vec4<f32>,
    // x the look (0 plain, 1 rooms, 2 water, 3 clear water, 4 foliage, 5 unlit), y sways (1),
    // z textured (1), w irregular ground texture (1: three sides, repeat broken)
    look: vec4<f32>,
    // x the noise (m) mixing in the second sample that breaks a texture's repeat
    tex: vec4<f32>,
    // a room's width along the pane, depth and storey height (m); the daylight factor
    rooms: vec4<f32>,
    // floor and ceiling shade of the room's colour, a lit room's illuminance (lux), a lit window's reach (m)
    rooms_light: vec4<f32>,
    // the lamp shade's radius (m) and luminance (cd/m2); the pane's transmittance
    lamp: vec4<f32>,
    // water: rms slope of the swell (Cox & Munk), gravity (m/s2), a clear body's brightening
    water: vec4<f32>,
    // three wave trains: wavelength (m), bearing (radians)
    waves: array<vec4<f32>, 3>,
    // rain rings: cell (m), rings a second, slope, width (share of the cell)
    ripples: vec4<f32>,
    // wind (m/s), sway (m per m/s), gust period (s)
    wind: vec4<f32>,
    // leaf shiver (m per m/s) and frequency (Hz)
    shiver: vec4<f32>,
    // weathering: streak darkening, spacing (m), length (m)
    wear: vec4<f32>,
    // rising damp: height (m), darkening, tide line wander (share), frost chalk whitening
    damp: vec4<f32>,
    // grime: linear colour, amount
    grime: vec4<f32>,
    // daylight illuminance (lux), share of the year freezing, grime height (m)
    place: vec4<f32>,
}

@group(3) @binding(100) var<uniform> surface: Surface;

fn hash3(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(127.1, 311.7, 74.7))) * 43758.5453);
}

// how far a leaf or blade at `p` is pushed along x at time `t` (m)
fn sway(p: vec3<f32>, t: f32) -> f32 {
    let w = surface.wind;
    if (surface.look.y < 0.5 || w.x <= 0.0) {
        return 0.0;
    }
    // a gust travels with the wind: its phase is the time less the distance downwind over the speed
    let gust = sin(TAU * (t - p.x / w.x) / w.z);
    let shiver = surface.shiver.x * w.x * sin(TAU * surface.shiver.y * t + TAU * hash3(p));
    return w.x * w.y * gust + shiver;
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
@if(VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);
@if(VERTEX_POSITIONS) {
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    out.world_position.x = out.world_position.x + sway(out.world_position.xyz, globals.time);
    out.position = position_world_to_clip(out.world_position.xyz);
}
@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;
@if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, vertex_in.instance_index);
@if(VERTEX_COLORS)
    out.color = vertex.color;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex_in.instance_index, world_from_local[3]);
    return out;
}
