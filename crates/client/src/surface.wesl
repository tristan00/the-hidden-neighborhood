// The world's surfaces, drawn in world space over the vertex colour. The first UV channel carries
// [surface, variant]: see `surface.rs` for the list. Every pattern fades to its mean as it shrinks below a
// few pixels, so distant walls and pavements stay calm instead of shimmering.

import bevy_pbr::render::{
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
};

const PI: f32 = 3.14159265;

@group(3) @binding(100) var<uniform> weather: vec4<f32>;

fn hash2(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q = q + dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2<f32>(1.0, 0.0));
    let c = hash2(i + vec2<f32>(0.0, 1.0));
    let d = hash2(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    return vnoise(p) * 0.5 + vnoise(p * 2.03 + 17.1) * 0.3 + vnoise(p * 4.11 + 3.7) * 0.2;
}

// What a pattern gives at a point: its relief (for the bump), how much of the joint colour shows, the tone of the
// unit (multiplies the vertex colour) and the roughness.
struct Pat {
    h: f32,
    joint: f32,
    tone: f32,
    rough: f32,
    // the tone that stays when the fine detail fades: wear, stains, patches
    far: f32,
}

fn pat(h: f32, joint: f32, tone: f32, rough: f32) -> Pat {
    var o: Pat;
    o.h = h;
    o.joint = joint;
    o.tone = tone;
    o.rough = rough;
    o.far = 1.0;
    return o;
}

fn pat_far(h: f32, joint: f32, tone: f32, rough: f32, far: f32) -> Pat {
    var o = pat(h, joint, tone, rough);
    o.far = far;
    return o;
}

// A grid of units `size` wide with every other row shifted by `shift` of a unit. Returns the distance to the
// nearest joint (metres) and the unit's id.
struct Cell {
    d: f32,
    id: vec2<f32>,
    f: vec2<f32>,
}

fn running(p: vec2<f32>, size: vec2<f32>, shift: f32) -> Cell {
    let row = floor(p.y / size.y);
    let x = p.x / size.x + shift * (row - 2.0 * floor(row * 0.5));
    let col = floor(x);
    let f = vec2<f32>(fract(x) * size.x, (p.y / size.y - row) * size.y);
    var c: Cell;
    c.d = min(min(f.x, size.x - f.x), min(f.y, size.y - f.y));
    c.id = vec2<f32>(col, row);
    c.f = f / size;
    return c;
}

fn units(p: vec2<f32>, size: vec2<f32>, shift: f32, mortar: f32, spread: f32, rough: f32) -> Pat {
    let c = running(p, size, shift);
    let inside = smoothstep(mortar * 0.5, mortar, c.d);
    let tone = 1.0 + (hash2(c.id) - 0.5) * spread + (vnoise(p * 9.0) - 0.5) * 0.06;
    return pat(inside * (0.7 + 0.3 * vnoise(p * 23.0)), 1.0 - inside, tone, rough);
}

fn surface(kind: u32, variant: f32, p: vec2<f32>, wy: f32) -> Pat {
    switch kind {
        // brick: stretcher bond; a variant above 0.5 is Flemish bond (headers between stretchers)
        case 1u: {
            if (variant > 0.5) {
                let row = floor(p.y / 0.075);
                let q = vec2<f32>(p.x + 0.17 * (row - 2.0 * floor(row * 0.5)), p.y);
                let c = running(q, vec2<f32>(0.34, 0.075), 0.0);
                let split = abs(c.f.x * 0.34 - 0.225);
                let d = min(c.d, split);
                let inside = smoothstep(0.004, 0.009, d);
                let header = select(0.0, 1.0, c.f.x * 0.34 > 0.225);
                let tone = 1.0 + (hash2(c.id + header * 31.0) - 0.5) * 0.34 - header * 0.1 + (vnoise(p * 9.0) - 0.5) * 0.06;
                return pat(inside, 1.0 - inside, tone, 0.9);
            }
            return units(p, vec2<f32>(0.225, 0.075), 0.5, 0.009, 0.32, 0.9);
        }
        // render, stucco, plaster: soft mottling and a darker splash band at the foot of the wall
        case 2u: {
            let big = fbm(p * 0.4);
            let n = fbm(p * 1.3) * 0.7 + fbm(p * 7.0) * 0.3;
            let foot = 1.0 - 0.14 * (1.0 - smoothstep(0.15, 0.6, wy));
            let far = (0.95 + big * 0.1) * foot;
            return pat_far(vnoise(p * 30.0) * 0.4, 0.0, far * (0.96 + n * 0.08), 0.95, far);
        }
        // weatherboard / clapboard: lapped boards with a shadow under each lap and butt joints
        case 3u: {
            let b = 0.17 + variant * 0.06;
            let v = p.y / b;
            let f = fract(v);
            let row = floor(v);
            let seam = fract(p.x / 4.2 + hash2(vec2<f32>(row, 3.0)));
            let butt = 1.0 - smoothstep(0.0, 0.004, min(seam, 1.0 - seam) * 4.2);
            let tone = 0.74 + 0.26 * smoothstep(0.0, 0.22, f) + (hash2(vec2<f32>(row, floor(p.x / 4.2))) - 0.5) * 0.05;
            return pat(f, butt * 0.6, tone, 0.75);
        }
        // coursed stone
        case 4u: {
            let course = 0.28 + variant * 0.12;
            return units(p, vec2<f32>(course * 2.1, course), 0.37, 0.012, 0.2, 0.9);
        }
        // concrete: cast panels with fine pores
        case 5u: {
            let c = running(p, vec2<f32>(2.4, 1.2), 0.0);
            let inside = smoothstep(0.004, 0.012, c.d);
            let tone = 0.95 + fbm(p * 2.0) * 0.1 + (hash2(c.id) - 0.5) * 0.05 - vnoise(p * 60.0) * 0.04;
            return pat(inside, (1.0 - inside) * 0.5, tone, 0.92);
        }
        // asphalt shingles: staggered tabs, a dark shadow line under each course, strong granule speckle
        case 6u: {
            let c = running(p, vec2<f32>(0.33, 0.14), 0.5);
            let shadow = smoothstep(0.0, 0.25, c.f.y);
            let slot = 1.0 - smoothstep(0.004, 0.01, min(c.f.x, 1.0 - c.f.x) * 0.33);
            let tone = (0.72 + 0.28 * shadow) * (1.0 + (hash2(c.id) - 0.5) * 0.22) * (0.92 + vnoise(p * 70.0) * 0.16);
            return pat(c.f.y, slot * 0.8, tone, 0.95);
        }
        // slate: narrow slates in courses, a crisp shadow under each, a faint sheen
        case 7u: {
            let c = running(p, vec2<f32>(0.25, 0.2), 0.5);
            let shadow = smoothstep(0.0, 0.18, c.f.y);
            let slot = 1.0 - smoothstep(0.002, 0.006, min(c.f.x, 1.0 - c.f.x) * 0.25);
            let tone = (0.7 + 0.3 * shadow) * (1.0 + (hash2(c.id) - 0.5) * 0.16);
            return pat(c.f.y, slot * 0.7, tone, 0.55);
        }
        // clay pantiles: rolls across the slope, courses up it
        case 8u: {
            let roll = abs(sin(PI * p.x / 0.21));
            let row = floor(p.y / 0.32);
            let f = fract(p.y / 0.32);
            let shadow = smoothstep(0.0, 0.2, f);
            let tone = (0.66 + 0.34 * roll) * (0.75 + 0.25 * shadow) * (1.0 + (hash2(vec2<f32>(floor(p.x / 0.21), row)) - 0.5) * 0.18);
            return pat(roll * 0.6 + f * 0.4, 0.0, tone, 0.7);
        }
        // metal: standing seams up the slope
        case 9u: {
            let s = fract(p.x / 0.46);
            let seam = 1.0 - smoothstep(0.0, 0.03, min(s, 1.0 - s));
            return pat(seam, 0.0, 1.0 - seam * 0.12 + (fbm(p * 0.8) - 0.5) * 0.06, 0.4);
        }
        // flat roof membrane and gravel ballast
        case 10u: {
            let far = 0.9 + fbm(p * 0.6) * 0.18;
            return pat_far(vnoise(p * 40.0), 0.0, far + (hash2(floor(p * 50.0)) - 0.5) * 0.08, 0.95, far);
        }
        // asphalt: aggregate speckle, patched and worn
        case 11u: {
            let worn = fbm(p * 0.25);
            let patched = smoothstep(0.62, 0.66, vnoise(p * 0.12 + 7.0));
            let speck = hash2(floor(p * 55.0));
            let far = 0.92 + worn * 0.16 - patched * 0.12;
            return pat_far(speck * 0.5, 0.0, far + (speck - 0.5) * 0.14, 0.88, far);
        }
        // paving flags 600 x 900, laid in stretcher rows
        case 12u: {
            let c = running(p, vec2<f32>(0.9, 0.6), 0.5);
            let inside = smoothstep(0.003, 0.008, c.d);
            let tone = 1.0 + (hash2(c.id) - 0.5) * 0.14 + (fbm(p * 3.0) - 0.5) * 0.08;
            return pat(inside, 1.0 - inside, tone, 0.85);
        }
        // poured concrete sidewalk scored in 1.5 m squares, broom-finished
        case 13u: {
            let c = running(p, vec2<f32>(1.5, 1.5), 0.0);
            let inside = smoothstep(0.004, 0.012, c.d);
            let tone = 1.0 + (hash2(c.id) - 0.5) * 0.1 + (fbm(p * 1.5) - 0.5) * 0.1 + (vnoise(vec2<f32>(p.x * 2.0, p.y * 90.0)) - 0.5) * 0.04;
            return pat(inside, 1.0 - inside, tone, 0.9);
        }
        // 300 mm tiles
        case 14u: {
            let c = running(p, vec2<f32>(0.3, 0.3), 0.0);
            let inside = smoothstep(0.003, 0.007, c.d);
            let tone = 1.0 + (hash2(c.id) - 0.5) * 0.1 + (fbm(p * 2.0) - 0.5) * 0.06;
            return pat(inside, 1.0 - inside, tone, 0.85);
        }
        // granite setts, domed, in courses
        case 15u: {
            let c = running(p, vec2<f32>(0.18, 0.11), 0.5);
            let inside = smoothstep(0.006, 0.016, c.d);
            let dome = 1.0 - length(c.f - 0.5) * 1.4;
            let tone = 1.0 + (hash2(c.id) - 0.5) * 0.3;
            return pat(inside * (0.5 + 0.5 * dome), 1.0 - inside, tone, 0.75);
        }
        // small mosaic setts in irregular rows
        case 16u: {
            let row = floor(p.y / 0.065);
            let q = vec2<f32>(p.x + hash2(vec2<f32>(row, 1.0)) * 0.065, p.y);
            let c = running(q, vec2<f32>(0.065 + hash2(vec2<f32>(row, 2.0)) * 0.02, 0.065), 0.0);
            let inside = smoothstep(0.004, 0.01, c.d);
            let tone = 1.0 + (hash2(c.id) - 0.5) * 0.36;
            return pat(inside, 1.0 - inside, tone, 0.8);
        }
        // clay brick paving: herringbone-free stretcher rows of klinkers
        case 17u: {
            return units(p, vec2<f32>(0.2, 0.1), 0.5, 0.008, 0.3, 0.85);
        }
        // grass: patchy, never a flat green
        case 18u: {
            let big = fbm(p * 0.18);
            let mid = fbm(p * 1.1);
            let fine = vnoise(p * 14.0);
            let far = 0.84 + big * 0.22 + mid * 0.1;
            return pat_far(fine, 0.0, far + (fine - 0.5) * 0.14, 1.0, far);
        }
        // garden soil
        case 19u: {
            let n = fbm(p * 3.0);
            return pat(n, 0.0, 0.8 + n * 0.35 + (hash2(floor(p * 40.0)) - 0.5) * 0.12, 1.0);
        }
        // boards: vertical fence or deck boards with dark gaps and grain
        case 20u: {
            let w = 0.1 + variant * 0.06;
            let x = p.x / w;
            let f = fract(x);
            let gap = 1.0 - smoothstep(0.02, 0.06, min(f, 1.0 - f));
            let grain = vnoise(vec2<f32>(x * 6.0, p.y * 0.8)) * 0.12;
            let tone = 0.9 + (hash2(vec2<f32>(floor(x), 5.0)) - 0.5) * 0.2 + grain;
            return pat(1.0 - gap, gap, tone, 0.85);
        }
        // gravel
        case 21u: {
            let s = hash2(floor(p * 38.0));
            return pat(s, 0.0, 0.8 + s * 0.4, 0.95);
        }
        // foliage: clumps of leaves with deep gaps
        case 22u: {
            let n = fbm(p * 2.2);
            let leaf = vnoise(p * 11.0);
            return pat(n * 0.7 + leaf * 0.3, 0.0, 0.62 + n * 0.5 + (leaf - 0.5) * 0.2, 0.9);
        }
        // bark: vertical fissures
        case 23u: {
            let n = vnoise(vec2<f32>(p.x * 14.0, p.y * 1.6));
            let fiss = smoothstep(0.25, 0.5, n);
            return pat(fiss, 0.0, 0.62 + fiss * 0.45, 0.95);
        }
        // granite kerb stones
        case 24u: {
            let c = running(p, vec2<f32>(0.9, 4.0), 0.0);
            let inside = smoothstep(0.003, 0.008, c.d);
            let tone = 1.0 + (hash2(c.id) - 0.5) * 0.08 + (hash2(floor(p * 60.0)) - 0.5) * 0.1;
            return pat(inside, 1.0 - inside, tone, 0.8);
        }
        default: {
            let n = fbm(p * 0.9);
            return pat(0.0, 0.0, 0.96 + n * 0.08, 0.88);
        }
    }
}

// The size below which each surface's detail is lost, for the fade.
fn feature(kind: u32) -> f32 {
    switch kind {
        case 1u, 17u: { return 0.075; }
        case 16u: { return 0.06; }
        case 15u: { return 0.11; }
        case 6u, 3u: { return 0.15; }
        case 7u, 8u, 20u: { return 0.2; }
        case 14u, 4u: { return 0.3; }
        case 9u, 12u, 24u: { return 0.5; }
        case 11u, 21u, 10u: { return 0.05; }
        case 18u, 19u: { return 0.08; }
        case 13u, 5u: { return 1.2; }
        default: { return 0.5; }
    }
}

fn joint_colour(kind: u32, base: vec3<f32>) -> vec3<f32> {
    switch kind {
        // lime and cement mortar
        case 1u, 4u: { return vec3<f32>(0.42, 0.4, 0.36); }
        // sand between pavers and setts
        case 15u, 16u, 17u, 14u, 12u: { return base * 0.55 + vec3<f32>(0.05, 0.045, 0.035); }
        default: { return base * 0.45; }
    }
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

@if(VERTEX_UVS_A) {
    let kind = u32(round(in.uv.x));
    let variant = in.uv.y;
    let w = in.world_position.xyz;
    let n = normalize(in.world_normal);

    // The plane the pattern lies in: walls run along their own direction and up; the ground lines up with the
    // street through the variant; a roof runs along its eaves and up its slope.
    var t: vec3<f32>;
    var b: vec3<f32>;
    let ground = kind >= 11u && kind != 20u && kind != 22u && kind != 23u && abs(n.y) > 0.7;
    if (ground) {
        let a = variant * PI;
        t = vec3<f32>(cos(a), 0.0, -sin(a));
        b = vec3<f32>(sin(a), 0.0, cos(a));
    } else if (abs(n.y) > 0.97) {
        t = vec3<f32>(1.0, 0.0, 0.0);
        b = vec3<f32>(0.0, 0.0, 1.0);
    } else {
        t = normalize(vec3<f32>(-n.z, 0.0, n.x));
        b = normalize(cross(n, t));
        if (b.y < 0.0) {
            b = -b;
        }
    }
    var p = vec2<f32>(dot(w, t), dot(w, b));
    if (abs(n.y) < 0.3) {
        p.y = w.y;
    }

    // Fade the detail out where a unit is only a few pixels across.
    let px = max(length(dpdx(w)), length(dpdy(w)));
    let k = 1.0 - smoothstep(0.12, 0.45, px / feature(kind));

    let s = surface(kind, variant, p, w.y);
    let base = pbr_input.material.base_color.rgb;
    var tone = mix(s.far, s.tone, k);
    if (kind == 0u) {
        tone = s.tone;
    }
    var col = base * tone;
    col = mix(col, joint_colour(kind, base), s.joint * k * 0.9);
    if (weather.x > 0.0) {
        let g = vec2<f32>(w.x, w.z);
        let lie = fbm(g * 0.3) * 0.55 + vnoise(g * 2.7) * 0.3 + vnoise(g * 11.0) * 0.15;
        var cover = smoothstep(0.45, 0.85, n.y) * smoothstep(0.95 - weather.x, 1.05 - weather.x * 0.9, lie);
        if (kind == 11u) {
            cover = cover * 0.3;
        }
        col = mix(col, vec3<f32>(0.86, 0.88, 0.92), cover);
        pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, 0.6, cover);
    }
    var alpha = pbr_input.material.base_color.a;
    if (alpha < 0.99) {
        let facing = abs(dot(n, normalize(view.world_position - w)));
        alpha = alpha * smoothstep(0.08, 0.75, facing) * (0.2 + 1.2 * smoothstep(0.3, 0.75, fbm(p * 5.0)));
    }
    pbr_input.material.base_color = vec4<f32>(col, alpha);
    pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, s.rough, 0.85);

    // Relief: the pattern's slope bends the normal.
    if (kind != 0u && k > 0.01) {
        let e = 0.004;
        let hx = surface(kind, variant, p + vec2<f32>(e, 0.0), w.y).h - s.h;
        let hy = surface(kind, variant, p + vec2<f32>(0.0, e), w.y).h - s.h;
        let strength = 0.012 * k / e;
        var by = b;
        if (abs(n.y) < 0.3) {
            by = vec3<f32>(0.0, 1.0, 0.0);
        }
        let bent = normalize(pbr_input.N - (t * hx + by * hy) * strength);
        pbr_input.N = bent;
    }
}

    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color);
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
