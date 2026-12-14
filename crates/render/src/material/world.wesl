// The world's surfaces: the engine's standard material (colour per vertex times the procedural
// texture, normal map, occlusion-roughness-metalness), then what the render's conditions do to it:
// the sky a vertex sees (baked into the vertex colour's alpha), wetness and lying snow. Every value
// comes from the uniforms (defs/render/weather.toml, defs/render/materials.toml, defs/render/ui.toml).
// The cutaway (window only, third person, never offline) cuts solid surfaces near the line from
// the camera to the walker, in the prepass and the main pass alike.
@if(PREPASS_PIPELINE)
import bevy_pbr::{prepass::{io::VertexOutput, bindings::previous_view_uniforms}, render::mesh_view_bindings::view};
@else
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;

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
}

@group(3) @binding(100) var<uniform> surface: Surface;

// whether a point lies in the cutaway: within the radius of the segment from the camera to the
// walker's eye, on a solid surface
fn cut_away(p: vec3<f32>) -> bool {
    if (surface.cut.w <= 0.0 || surface.cut_from.w <= 0.0) {
        return false;
    }
    let a = surface.cut_from.xyz;
    let ab = surface.cut.xyz - a;
    let t = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
    return t < 1.0 && length(p - (a + ab * t)) < surface.cut.w;
}

@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    if (cut_away(in.world_position.xyz)) {
        discard;
    }
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    if (cut_away(in.world_position.xyz)) {
        discard;
    }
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
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    if (cut_away(in.world_position.xyz)) {
        discard;
    }
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    var sky = 1.0;
@if(VERTEX_COLORS) {
    sky = in.color.a;
}
    pbr_input.material.base_color.a = 1.0;
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * sky;
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * sky;

    let up = normalize(in.world_normal).y;
    var colour = pbr_input.material.base_color.rgb;
    var rough = pbr_input.material.perceptual_roughness;
    let wet = surface.weather.x * surface.answer.x;
    colour = mix(colour, colour * surface.weather.w, wet);
    rough = mix(rough, min(rough, surface.answer.z), wet);
    let snow = surface.weather.y * surface.answer.y * step(surface.weather.z, up);
    colour = mix(colour, surface.snow.rgb, snow);
    rough = mix(rough, surface.answer.w, snow);
    pbr_input.N = normalize(mix(pbr_input.N, normalize(in.world_normal), snow));
    pbr_input.material.base_color = vec4<f32>(colour, 1.0);
    // one bounce from the surroundings over the share of the hemisphere that sees no sky; diffuse
    // only (a metal reflects, it does not scatter), exposed like the rest of the light (alpha 1)
    let bounce = colour * (1.0 - pbr_input.material.metallic) * (1.0 - sky) * surface.bounce.x;
    pbr_input.material.emissive = vec4<f32>(pbr_input.material.emissive.rgb + bounce, 1.0);
    pbr_input.material.perceptual_roughness = rough;

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
