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

fn cloud(uv: vec2<f32>) -> f32 {
    let warp = vec2<f32>(fbm(uv * 0.9 + 3.1), fbm(uv * 0.9 + 8.3)) - 0.5;
    return fbm(uv * 0.55 + warp * 0.5) * 0.72 + fbm(uv * 2.3 + warp) * 0.28;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let d = normalize(in.world_position.xyz - view.world_position);
    let up = clamp(d.y, 0.0, 1.0);
    let haze = exp(-up * 5.5);
    var c = mix(sky.zenith.rgb, sky.horizon.rgb, 0.22 * exp(-up * 1.6) + 0.78 * haze);
    let s = normalize(sky.sun.xyz);
    let mu = max(dot(d, s), 0.0);
    c = c + sky.sun_colour.rgb * (pow(mu, 6.0) * 0.1 + pow(mu, 60.0) * 0.3) * sky.sun.w;
    let cover = sky.cloud.x;
    var dens = 0.0;
    if (d.y > 0.01 && cover > 0.01) {
        let uv = d.xz / (d.y + 0.09) * 1.15 + sky.cloud.zw + vec2<f32>(0.0035, 0.0021) * sky.cloud.y;
        let n = cloud(uv);
        let edge = mix(0.6, 0.2, smoothstep(0.0, 1.0, cover));
        dens = smoothstep(edge, edge + 0.13 + cover * 0.1, n);
        let thick = smoothstep(edge, edge + 0.3, n);
        let lit = clamp(0.72 + (n - cloud(uv + normalize(s.xz + vec2<f32>(0.001, 0.0)) * 0.13)) * 3.4 - thick * 0.22, 0.4, 1.12);
        var cc = sky.cloud_colour.rgb * mix(vec3<f32>(0.66, 0.72, 0.82), vec3<f32>(1.0), lit) * lit;
        cc = cc * mix(1.0, 0.86, smoothstep(0.6, 1.0, cover));
        cc = cc + sky.sun_colour.rgb * pow(mu, 12.0) * (1.0 - thick) * 0.5 * sky.sun.w;
        dens = dens * smoothstep(0.01, 0.16, d.y);
        c = mix(c, mix(cc, sky.horizon.rgb, 0.55 * haze), dens * 0.96);
    }
    c = c + sky.sun_colour.rgb * smoothstep(0.99975, 0.99988, mu) * 16.0 * sky.sun.w * (1.0 - dens);
    return vec4<f32>(c, 1.0);
}
