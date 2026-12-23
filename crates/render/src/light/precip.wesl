import bevy_pbr::render::mesh_view_bindings::{view, globals};

struct Fall {
    shape: vec4<f32>,
    drift: vec4<f32>,
    tint: vec4<f32>,
    reach: vec4<f32>,
}

@group(3) @binding(0) var<uniform> fall: Fall;

struct In {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
}

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) shade: f32,
}

@vertex
fn vertex(in: In) -> Out {
    let box = fall.reach.xyz;
    let eye = view.world_position;
    let pace = 0.82 + 0.36 * in.normal.x;
    let t = globals.time;
    var moved = in.position * box + fall.drift.xyz * pace * t;
    let sway = fall.shape.z;
    moved.x += sway * sin(t * (0.9 + in.normal.y) + in.normal.z * 6.283);
    moved.z += sway * cos(t * (0.7 + in.normal.z) + in.normal.y * 6.283);
    let rel = moved - eye;
    let local = (rel / box - floor(rel / box) - 0.5) * box;
    let centre = eye + local;
    let away = length(local);
    let to_eye = -local / max(away, 0.001);
    let wide = max(fall.shape.x * (0.7 + 0.6 * in.normal.y), away * fall.shape.w);
    var along = normalize(fall.drift.xyz);
    var half_long = fall.shape.y * 0.5 * pace;
    if (sway > 0.0) {
        along = normalize(cross(to_eye, vec3<f32>(0.31, 0.12, 0.94)));
        half_long = wide;
    }
    let side = normalize(cross(along, to_eye) + vec3<f32>(1e-5, 0.0, 0.0));
    let world = centre + side * (in.uv.x * wide) + along * (in.uv.y * half_long);
    var out: Out;
    out.clip = view.clip_from_world * vec4<f32>(world, 1.0);
    out.uv = in.uv;
    let rim = max(max(abs(local.x) / box.x, abs(local.y) / box.y), abs(local.z) / box.z) * 2.0;
    out.shade = smoothstep(0.35, 1.1, away) * (1.0 - smoothstep(0.72, 1.0, rim));
    return out;
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    var body = 1.0 - abs(in.uv.x);
    if (fall.shape.z > 0.0) {
        body = 1.0 - smoothstep(0.35, 1.0, length(in.uv));
    } else {
        body *= 1.0 - in.uv.y * in.uv.y;
    }
    let a = body * in.shade * fall.tint.a;
    if (a < 0.004) {
        discard;
    }
    return vec4<f32>(fall.tint.rgb * view.exposure, a);
}
