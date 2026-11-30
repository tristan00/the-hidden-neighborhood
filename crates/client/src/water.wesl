import bevy_pbr::render::{
    mesh_view_bindings::{view, globals},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
};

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
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return mix(mix(hash2(i), hash2(i + vec2<f32>(1.0, 0.0)), u.x), mix(hash2(i + vec2<f32>(0.0, 1.0)), hash2(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

fn swell(p: vec2<f32>, t: f32) -> f32 {
    let q = p + vec2<f32>(vnoise(p * 0.7 + t * 0.1), vnoise(p * 0.7 + 9.0 - t * 0.1)) * 0.6;
    return vnoise(q * 1.3 + vec2<f32>(t * 0.35, t * 0.2)) * 0.5 + vnoise(q * 3.1 - vec2<f32>(t * 0.3, -t * 0.5)) * 0.3 + vnoise(q * 7.3 + vec2<f32>(-t * 0.7, t * 0.6)) * 0.14;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let w = in.world_position.xyz;
    let t = globals.time;
    let away = distance(w, view.world_position);
    let e = 0.02 + away * 0.004;
    let h = swell(w.xz, t);
    let slope = vec2<f32>(swell(w.xz + vec2<f32>(e, 0.0), t) - h, swell(w.xz + vec2<f32>(0.0, e), t) - h) / e;
    let calm = 0.075 / (1.0 + away * 0.05);
    pbr_input.N = normalize(vec3<f32>(-slope.x * calm, 1.0, -slope.y * calm));
    let facing = saturate(dot(pbr_input.V, vec3<f32>(0.0, 1.0, 0.0)));
    let base = pbr_input.material.base_color.rgb;
    let clear = smoothstep(0.2, 0.36, base.b);
    let deep = mix(base * mix(vec3<f32>(0.5, 0.62, 0.6), vec3<f32>(0.26, 0.4, 0.38), facing), base * vec3<f32>(0.75, 1.1, 1.15), clear);
    pbr_input.material.base_color = vec4<f32>(deep * (0.9 + 0.25 * h), 1.0);
    pbr_input.material.perceptual_roughness = 0.06 + 0.1 * smoothstep(5.0, 60.0, away);
    pbr_input.material.reflectance = vec3<f32>(0.5);
    pbr_input.material.metallic = 0.0;
    let bounce = reflect(-pbr_input.V, pbr_input.N);
    let banks = 1.0 - smoothstep(0.02, 0.3, bounce.y);
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * mix(1.0, 0.3, banks * (1.0 - clear));
    pbr_input.material.base_color = vec4<f32>(mix(pbr_input.material.base_color.rgb, base * vec3<f32>(0.2, 0.3, 0.2), banks * 0.6 * (1.0 - clear)), 1.0);
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
