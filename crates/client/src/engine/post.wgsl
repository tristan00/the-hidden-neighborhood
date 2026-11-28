
struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

struct Post {
    outline: vec4<f32>,
    edge: vec4<f32>,
    ramp: vec4<f32>,
    shade: vec4<f32>,
    light: vec4<f32>,
    lift: vec4<f32>,
    misc: vec4<f32>,
};

@group(0) @binding(0) var screen: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> p: Post;

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn depth_at(px: vec2<i32>) -> f32 {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    return textureLoad(depth_tex, clamp(px, vec2<i32>(0, 0), dims - vec2<i32>(1, 1)), 0).x;
}

fn hash(q: vec2<f32>) -> f32 {
    return fract(sin(dot(q, vec2<f32>(12.9898, 78.233))) * 43758.5453);
}

fn spike(px: vec2<i32>) -> bool {
    let c0 = depth_at(px);
    let zc = p.misc.x / max(c0, 1e-9);
    let k = select(select(3, 7, zc > 10.0), 12, zc > 18.0);
    let sx = max(depth_at(px + vec2<i32>(-k, 0)), depth_at(px + vec2<i32>(k, 0))) < c0 * 0.9;
    let sy = max(depth_at(px + vec2<i32>(0, -k)), depth_at(px + vec2<i32>(0, k))) < c0 * 0.9;
    return sx || sy;
}

@fragment
fn fragment(in: VertexOut) -> @location(0) vec4<f32> {
    var c = textureSample(screen, samp, in.uv).rgb;
    if (p.misc.y < 0.5) {
        return vec4<f32>(c, 1.0);
    }
    let dims = vec2<f32>(textureDimensions(screen));
    let px = vec2<i32>(in.uv * dims);
    let dc = depth_at(px);
    let z = p.misc.x / max(dc, 1e-9);
    let world = z < p.misc.z;

    let l0 = luma(c);
    if (p.ramp.x > 0.5 && world) {
        let n = p.ramp.x;
        let x = clamp(l0, 0.0, 1.0) * n;
        let f = floor(x);
        let t = smoothstep(0.5 - p.ramp.y, 0.5 + p.ramp.y, x - f);
        let lq = mix(p.misc.w * smoothstep(0.06, 0.18, l0), 1.0, (f + t) / n);
        c = mix(c, c * (lq / max(l0, 1e-3)), p.ramp.z * smoothstep(0.03, 0.12, l0));
    }

    let k = smoothstep(0.1, 0.9, luma(c));
    let tint = mix(p.shade.rgb, p.light.rgb, k);
    let amount = mix(p.shade.a, p.light.a, k);
    c = mix(c, c * tint, amount);
    c = mix(c, p.lift.rgb, p.lift.a * (1.0 - smoothstep(0.0, 0.6, luma(c))));
    let grain = (hash(floor(in.position.xy / 1.5)) - 0.5) * p.ramp.w;
    c = c + vec3<f32>(grain);

    if (p.outline.a > 0.0 && world) {
        let w = i32(max(p.edge.x, 1.0));
        let l = depth_at(px + vec2<i32>(-w, 0));
        let r = depth_at(px + vec2<i32>(w, 0));
        let u = depth_at(px + vec2<i32>(0, -w));
        let d = depth_at(px + vec2<i32>(0, w));
        let e = max(abs(l + r - 2.0 * dc), abs(u + d - 2.0 * dc)) / max(dc, 1e-9);
        let th = p.edge.y * mix(1.0, 8.0, smoothstep(10.0, 30.0, z));
        var line = smoothstep(th, th * 2.0, e) * (1.0 - smoothstep(p.edge.z, p.edge.w, z));
        if (line > 0.01) {
            let thin = spike(px) || spike(px + vec2<i32>(-1, 0)) || spike(px + vec2<i32>(1, 0)) || spike(px + vec2<i32>(0, -1)) || spike(px + vec2<i32>(0, 1));
            line = line * select(1.0, 0.0, thin);
        }
        c = mix(c, p.outline.rgb, clamp(line * p.outline.a, 0.0, 1.0));
    }
    return vec4<f32>(max(c, vec3<f32>(0.0)), 1.0);
}
