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

const PI: f32 = 3.14159265;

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
    return mix(
        mix(hash2(i), hash2(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(hash2(i + vec2<f32>(0.0, 1.0)), hash2(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn fbm(p: vec2<f32>, octaves: i32) -> f32 {
    let rot = mat2x2<f32>(0.80, 0.60, -0.60, 0.80);
    var s = 0.0;
    var w = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < octaves; i = i + 1) {
        s = s + vnoise(q) * a;
        w = w + a;
        q = rot * q * 2.04 + vec2<f32>(17.3, 9.1);
        a = a * 0.5;
    }
    return s / max(w, 1e-4);
}

fn billow(p: vec2<f32>) -> f32 {
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    var s = 0.0;
    var w = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 4; i = i + 1) {
        let n = 1.0 - abs(vnoise(q) * 2.0 - 1.0);
        s = s + n * n * a;
        w = w + a;
        q = rot * q * 2.11 + vec2<f32>(11.7, 23.4);
        a = a * 0.48;
    }
    return s / max(w, 1e-4);
}

fn cumulus(uv: vec2<f32>) -> f32 {
    let warp = vec2<f32>(fbm(uv * 0.72 + vec2<f32>(3.1, 1.7), 4), fbm(uv * 0.72 + vec2<f32>(8.3, 5.9), 4)) - 0.5;
    let base = fbm(uv * 0.52 + warp * 0.58, 5);
    let puffs = billow(uv * 1.65 + warp * 0.92);
    let fine = fbm(uv * 4.2 - warp * 0.4, 3);
    return base * 0.58 + puffs * 0.30 + fine * 0.12;
}

fn cirrus(uv: vec2<f32>) -> f32 {
    let warp = vec2<f32>(fbm(uv * 0.45 + vec2<f32>(19.2, 4.1), 3), fbm(uv * 0.45 + vec2<f32>(6.4, 14.8), 3)) - 0.5;
    let streak = vec2<f32>(uv.x * 0.58, uv.y * 1.85) + warp * 0.95;
    let wisp = fbm(streak, 5);
    let ridge = 1.0 - abs(fbm(streak * 2.1 + vec2<f32>(5.2, 9.7), 3) * 2.0 - 1.0);
    return wisp * 0.68 + ridge * 0.32;
}

fn hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 0.01);
    return (1.0 - g2) / (4.0 * PI * denom * sqrt(denom));
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let d = normalize(in.world_position.xyz - view.world_position);
    let up = clamp(d.y, 0.0, 1.0);
    let s = normalize(sky.sun.xyz);
    let cos_theta = dot(d, s);
    let mu = max(cos_theta, 0.0);

    let rayleigh = exp(-up * 2.15);
    let haze = exp(-up * 6.8);
    let horizon_band = exp(-abs(d.y) * 14.0);
    let sky_t = clamp(0.26 * rayleigh + 0.74 * haze, 0.0, 1.0);
    var c = mix(sky.zenith.rgb, sky.horizon.rgb, sky_t);

    let sun_az = normalize(vec2<f32>(s.x, s.z) + vec2<f32>(1e-4, 0.0));
    let view_az = normalize(vec2<f32>(d.x, d.z) + vec2<f32>(1e-4, 0.0));
    let az_align = max(dot(view_az, sun_az), 0.0);
    let mie = hg_phase(cos_theta, 0.76);
    let aureole = pow(mu, 4.5) * 0.09 + mie * 0.032 * (1.0 + 0.9 * haze) + pow(mu, 140.0) * 0.45;
    let warm_haze = pow(az_align, 2.5) * horizon_band * 0.14;
    c = c + sky.sun_colour.rgb * (aureole + warm_haze) * sky.sun.w;
    c = mix(c, sky.horizon.rgb * 1.04, horizon_band * 0.28);

    if (d.y < 0.0) {
        let below = smoothstep(0.0, -0.22, d.y);
        c = mix(c, sky.horizon.rgb * 0.72, below);
    }

    let cover = sky.cloud.x;
    var occ = 0.0;
    let sun_step = normalize(s.xz + vec2<f32>(0.001, 0.0));

    if (d.y > 0.015) {
        let uv_hi = d.xz / (d.y + 0.19) * 0.68 + sky.cloud.zw * 0.65 + vec2<f32>(0.0012, 0.0007) * sky.cloud.y;
        let cn = cirrus(uv_hi);
        let c_edge = mix(0.62, 0.46, smoothstep(0.0, 1.0, cover));
        let c_dens = smoothstep(c_edge, c_edge + 0.24, cn) * smoothstep(0.015, 0.20, d.y) * (0.24 + 0.30 * cover) * (1.0 - 0.5 * smoothstep(0.7, 1.0, cover));
        let c_col = mix(sky.cloud_colour.rgb * 0.96, sky.horizon.rgb, 0.45 * haze) + sky.sun_colour.rgb * (0.04 + 0.18 * pow(mu, 8.0)) * sky.sun.w;
        c = mix(c, c_col, c_dens * 0.72);
        occ = max(occ, c_dens * 0.45);
    }

    if (d.y > 0.005 && cover > 0.01) {
        let proj = d.y + 0.11 + 0.03 * (1.0 - up);
        let uv = d.xz / proj * 1.08 + sky.cloud.zw + vec2<f32>(0.0032, 0.0019) * sky.cloud.y;
        let n = cumulus(uv);
        let edge = mix(0.60, 0.22, smoothstep(0.0, 1.0, cover));
        let soft_w = 0.12 + cover * 0.09;
        var dens = smoothstep(edge, edge + soft_w, n);
        let thick = smoothstep(edge, edge + 0.28, n);
        let s1 = cumulus(uv + sun_step * 0.08);
        let s2 = cumulus(uv + sun_step * 0.22);
        let shadow_tau = max(s1 - edge, 0.0) * 1.4 + max(s2 - edge, 0.0) * 1.1;
        let beer = exp(-shadow_tau * 2.2);
        let powder = 0.62 + 0.38 * (1.0 - exp(-thick * 3.2));
        let crest = clamp((n - s1) * 3.8, -0.35, 0.45);
        let lit = clamp(0.62 + 0.50 * beer * powder + crest * 0.75, 0.56, 1.18);
        let z_peak = max(max(sky.zenith.r, max(sky.zenith.g, sky.zenith.b)), 0.001);
        let shadow_tint = mix((sky.zenith.rgb / z_peak) * 0.86, vec3<f32>(0.76, 0.81, 0.88), 0.68);
        var cc = sky.cloud_colour.rgb * mix(shadow_tint, vec3<f32>(1.03, 1.01, 0.99), smoothstep(0.50, 1.05, lit)) * lit;
        cc = cc * mix(1.0, 0.82, smoothstep(0.62, 1.0, cover));
        let silver = (pow(mu, 10.0) * 0.55 + mie * 0.055) * (1.0 - thick * 0.72) * sky.sun.w;
        cc = cc + sky.sun_colour.rgb * silver;
        let horizon_fade = smoothstep(0.005, 0.18, d.y);
        dens = dens * horizon_fade;
        let misted = mix(cc, sky.horizon.rgb, 0.62 * haze);
        c = mix(c, misted, dens * 0.95);
        occ = max(occ, dens);
    }

    let sun_disc = smoothstep(0.99972, 0.99988, mu) * 18.0 * sky.sun.w * (1.0 - occ);
    c = c + sky.sun_colour.rgb * sun_disc;
    return vec4<f32>(c, 1.0);
}
