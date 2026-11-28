import bevy_pbr::render::{forward_io::VertexOutput, mesh_view_bindings::view};

struct SkyParams {
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    sun: vec4<f32>,
    sun_colour: vec4<f32>,
    cloud: vec4<f32>,
    cloud_colour: vec4<f32>,
}

@group(3) @binding(0) var<uniform> sky: SkyParams;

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

fn fbm(p: vec2<f32>) -> f32 {
    var s = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 6; i = i + 1) {
        s = s + vnoise(q) * a;
        q = q * 2.07 + vec2<f32>(13.1, 7.7);
        a = a * 0.5;
    }
    return s / 0.984;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let d = normalize(in.world_position.xyz - view.world_position);
    let up = clamp(d.y, 0.0, 1.0);
    var c = mix(sky.horizon.rgb, sky.zenith.rgb, pow(up, 0.38));
    let s = normalize(sky.sun.xyz);
    let mu = max(dot(d, s), 0.0);
    c = c + sky.sun_colour.rgb * (pow(mu, 5.0) * 0.22 + pow(mu, 48.0) * 0.4) * sky.sun.w;
    let cover = sky.cloud.x;
    var dens = 0.0;
    if (d.y > 0.0 && cover > 0.01) {
        let uv = d.xz / (d.y + 0.15) * 1.5 + sky.cloud.zw;
        let n = fbm(uv + vec2<f32>(fbm(uv * 0.7 + 3.1), fbm(uv * 0.7 + 8.3)) * 0.8);
        let edge = 0.95 - cover * 0.98;
        dens = smoothstep(edge, edge + 0.07 + cover * 0.25, n) * smoothstep(0.0, 0.2, d.y);
        let lit = clamp(0.8 + (n - fbm(uv + s.xz * 0.15)) * 3.0, 0.5, 1.15);
        var cc = sky.cloud_colour.rgb * mix(lit, 0.78 + 0.3 * n, smoothstep(0.6, 1.0, cover));
        cc = cc + sky.sun_colour.rgb * pow(mu, 10.0) * 0.6 * sky.sun.w * (1.0 - cover);
        let far = smoothstep(0.0, 0.35, d.y);
        c = mix(c, mix(sky.horizon.rgb, cc, 0.55 + 0.45 * far), dens);
    }
    c = c + sky.sun_colour.rgb * smoothstep(0.99975, 0.99988, mu) * 24.0 * sky.sun.w * (1.0 - dens);
    return vec4<f32>(c, 1.0);
}
