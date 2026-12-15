//! Parts into a skinned mesh: a tube is a tapered capsule swept along a bone (a superellipse
//! section, rounded ends), an ellipsoid a blob on a bone, a block a box (props). Each vertex is
//! weighted to its bone and, near a tube's ends, to the bone it joins, so joints bend smoothly;
//! weights sum to one. Colours follow each part's paint (upper and under colours by the way the
//! surface faces, a tip, bands); strands stand out where a part asks for them. Skinning on the CPU
//! turns the mesh and a pose into render_kit pieces.

use crate::defs::Level;
use crate::math::{add, cross, dot, len, lerp, mul, sub, unit, Frame, V3};
use render_kit::{Mesh, Piece, Rgb};
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI};

#[derive(Clone, Debug)]
pub enum Shape {
    /// from `a` to `b`, radii at each end (the second radius; the side one is times `aspect`),
    /// superellipse exponent `n`
    /// `cap`: how deep each end's rounded cap is, as a share of its radius (1 a half sphere, 0
    /// flat, a cut hem)
    Tube { a: V3, b: V3, r: [f64; 2], aspect: [f64; 2], n: f64, cap: [f64; 2], end_dir: [Option<V3>; 2] },
    Ellipsoid { c: V3, radii: V3 },
    Block { c: V3, size: V3 },
}

#[derive(Clone, Debug)]
pub struct Strands {
    pub len: f64,
    pub width: f64,
    pub lean: f64,
    pub cut: f64,
    pub colour: Rgb,
}

/// one part, its geometry in the figure's rest frame (m)
#[derive(Clone, Debug)]
pub struct Part {
    pub bone: usize,
    pub shape: Shape,
    pub material: String,
    pub colour: Rgb,
    /// colour where the surface faces up more than the cut (normal z)
    pub over: Option<(Rgb, f64)>,
    /// colour where it faces down more than the cut
    pub under: Option<(Rgb, f64)>,
    /// colour over the last share of a tube
    pub tip: Option<(Rgb, f64)>,
    /// every other of this many bands along a tube
    pub bands: Option<(Rgb, f64)>,
    pub strands: Option<Strands>,
    /// bones a tube blends into at its start and its end
    pub blend: [Option<usize>; 2],
    /// what clothing can cover (empty: nothing)
    pub tag: String,
    /// the share of its bone's tube this part spans (a sleeve over part of an arm), for weights
    pub span: [f64; 2],
}

impl Part {
    pub fn plain(bone: usize, shape: Shape, material: &str, colour: Rgb) -> Part {
        Part { bone, shape, material: material.into(), colour, over: None, under: None, tip: None, bands: None, strands: None, blend: [None, None], tag: String::new(), span: [0.0, 1.0] }
    }
}

/// a skinned mesh in one material: smooth vertices with rest-space metric UVs and up to four bone weights
#[derive(Clone, Debug, Default)]
pub struct SkinPiece {
    pub material: String,
    pub positions: Vec<V3>,
    pub normals: Vec<V3>,
    pub uvs: Vec<[f32; 2]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub colours: Vec<Rgb>,
    pub indices: Vec<u32>,
}

/// vertices of one part before they join a piece
#[derive(Default)]
struct Raw {
    p: Vec<V3>,
    uv: Vec<[f32; 2]>,
    /// share along the tube (weights, tips, bands)
    t: Vec<f64>,
    tris: Vec<[usize; 3]>,
    /// (rows, stride) for seam-welded wrapped grids so first/last column normals stay seamless
    seam: Option<(usize, usize)>,
}

impl Raw {
    /// a grid of rings (each `ring + 1` columns, the last duplicating the first with wrapped u)
    fn grid_wrapped(&mut self, rows: usize, ring: usize) {
        let stride = ring + 1;
        for k in 0..rows.saturating_sub(1) {
            for j in 0..ring {
                let (a, b) = (k * stride + j, k * stride + j + 1);
                let (c, d) = (b + stride, a + stride);
                self.tris.push([a, b, c]);
                self.tris.push([a, c, d]);
            }
        }
        self.seam = Some((rows, stride));
    }
}

fn superellipse(phi: f64, n: f64) -> (f64, f64) {
    let (s, c) = phi.sin_cos();
    let e = 2.0 / n;
    (c.signum() * c.abs().powf(e), s.signum() * s.abs().powf(e))
}

/// two unit vectors square to `d`: the first as near the figure's left (y) as can be
pub fn section_axes(d: V3) -> (V3, V3) {
    let y = [0.0, 1.0, 0.0];
    let mut u = sub(y, mul(d, dot(y, d)));
    if len(u) < 0.5 {
        let x = [1.0, 0.0, 0.0];
        u = sub(x, mul(d, dot(x, d)));
    }
    let u = unit(u);
    (u, cross(d, u))
}

fn tube(a: V3, b: V3, r: [f64; 2], aspect: [f64; 2], n: f64, cap: [f64; 2], end_dir: [Option<V3>; 2], lv: &Level) -> Raw {
    let axis = sub(b, a);
    let l = len(axis);
    let d = if l > 0.0 { mul(axis, 1.0 / l) } else { [0.0, 0.0, 1.0] };
    let d0 = if cap[0] < 0.0 { end_dir[0].unwrap_or(d) } else { d };
    let d1 = if cap[1] < 0.0 { end_dir[1].unwrap_or(d) } else { d };
    let dir_at = |t: f64| -> V3 {
        let blend = if t <= 0.5 {
            let w = (t * 2.0).clamp(0.0, 1.0);
            add(mul(d0, 1.0 - w), mul(d, w))
        } else {
            let w = ((t - 0.5) * 2.0).clamp(0.0, 1.0);
            add(mul(d, 1.0 - w), mul(d1, w))
        };
        if len(blend) > 1e-6 { unit(blend) } else { d }
    };
    let caps = (lv.rings / 2).max(2);
    // (offset along the axis, radius, t along tube) of each ring; cap < 0 leaves that end open so
    // meeting tubes at an internal joint share one bisector plane with zero crack or pinch crease
    let mut rows: Vec<(f64, f64, f64)> = vec![];
    if cap[0] >= 0.0 {
        for k in 0..caps {
            let th = -FRAC_PI_2 + FRAC_PI_2 * k as f64 / caps as f64;
            rows.push((r[0] * cap[0] * th.sin(), r[0] * th.cos(), 0.0));
        }
    }
    for k in 0..=lv.rings {
        let t = k as f64 / lv.rings as f64;
        rows.push((t * l, lerp(r[0], r[1], t), t));
    }
    if cap[1] >= 0.0 {
        for k in 1..=caps {
            let th = FRAC_PI_2 * k as f64 / caps as f64;
            rows.push((l + r[1] * cap[1] * th.sin(), r[1] * th.cos(), 1.0));
        }
    }
    let mean_aspect = 0.5 * (aspect[0] + aspect[1]);
    let mean_circum = 2.0 * PI * 0.5 * (r[0] + r[1]) * (0.5 + 0.5 * mean_aspect);
    let mut raw = Raw::default();
    for &(s, rad, t_row) in &rows {
        let (u, v) = section_axes(dir_at(t_row));
        let asp = lerp(aspect[0], aspect[1], t_row);
        for j in 0..=lv.ring {
            let frac = j as f64 / lv.ring as f64;
            let (cx, cy) = superellipse(2.0 * PI * (j % lv.ring) as f64 / lv.ring as f64, n);
            raw.p.push(add(add(a, mul(d, s)), add(mul(u, cx * rad * asp), mul(v, cy * rad))));
            raw.uv.push([(frac * mean_circum) as f32, s as f32]);
            raw.t.push(if l > 0.0 { (s / l).clamp(0.0, 1.0) } else { 0.5 });
        }
    }
    raw.grid_wrapped(rows.len(), lv.ring);
    raw
}

fn ellipsoid(c: V3, r: V3, lv: &Level) -> Raw {
    let rows = lv.sphere / 2 + 1;
    let eq_circum = 2.0 * PI * 0.5 * (r[0] + r[1]);
    let mer_len = PI * r[2];
    let mut raw = Raw::default();
    for k in 0..rows {
        let vf = k as f64 / (rows - 1) as f64;
        let lat = -FRAC_PI_2 + PI * vf;
        for j in 0..=lv.sphere {
            let uf = j as f64 / lv.sphere as f64;
            let lon = 2.0 * PI * (j % lv.sphere) as f64 / lv.sphere as f64;
            raw.p.push(add(c, [r[0] * lat.cos() * lon.cos(), r[1] * lat.cos() * lon.sin(), r[2] * lat.sin()]));
            raw.uv.push([(uf * eq_circum) as f32, (vf * mer_len) as f32]);
            raw.t.push(0.5);
        }
    }
    raw.grid_wrapped(rows, lv.sphere);
    raw
}

fn block(c: V3, s: V3) -> Raw {
    let mut raw = Raw::default();
    for axis in 0..3 {
        for side in [-1.0, 1.0] {
            let (i, j) = ((axis + 1) % 3, (axis + 2) % 3);
            let base = raw.p.len();
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let mut p = c;
                p[axis] += side * s[axis] * 0.5;
                p[i] += a * s[i] * 0.5;
                p[j] += b * s[j] * 0.5;
                raw.p.push(p);
                raw.uv.push([(a * s[i] * 0.5) as f32, (b * s[j] * 0.5) as f32]);
                raw.t.push(0.5);
            }
            // faces wound outward
            if side > 0.0 {
                raw.tris.extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
            } else {
                raw.tris.extend([[base, base + 2, base + 1], [base, base + 3, base + 2]]);
            }
        }
    }
    raw
}

fn normals(raw: &Raw, fallback: V3) -> Vec<V3> {
    let mut n = vec![[0.0; 3]; raw.p.len()];
    for t in &raw.tris {
        let f = cross(sub(raw.p[t[1]], raw.p[t[0]]), sub(raw.p[t[2]], raw.p[t[0]]));
        for &i in t {
            n[i] = add(n[i], f);
        }
    }
    // weld seam normals between column 0 and column ring so wrapped UVs have zero lighting seam
    if let Some((rows, stride)) = raw.seam {
        for k in 0..rows {
            let a = k * stride;
            let b = a + stride - 1;
            let sum = add(n[a], n[b]);
            n[a] = sum;
            n[b] = sum;
        }
    }
    n.into_iter().map(|v| if len(v) > 0.0 { unit(v) } else { fallback }).collect()
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix_rgb(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f64 + (b[0] as f64 - a[0] as f64) * t).round().clamp(0.0, 255.0) as u8,
        (a[1] as f64 + (b[1] as f64 - a[1] as f64) * t).round().clamp(0.0, 255.0) as u8,
        (a[2] as f64 + (b[2] as f64 - a[2] as f64) * t).round().clamp(0.0, 255.0) as u8,
    ]
}

fn paint(part: &Part, n: V3, t: f64) -> Rgb {
    let mut c = part.colour;
    if let Some((col, k)) = part.bands {
        if k > 0.0 {
            let phase = (t * k).rem_euclid(2.0);
            let m = smoothstep(0.88, 1.12, phase) * (1.0 - smoothstep(1.88, 2.0, phase));
            c = mix_rgb(c, col, m);
        }
    }
    if let Some((col, cut)) = part.under {
        c = mix_rgb(c, col, smoothstep(cut + 0.18, cut - 0.18, n[2]));
    }
    if let Some((col, cut)) = part.over {
        c = mix_rgb(c, col, smoothstep(cut - 0.18, cut + 0.18, n[2]));
    }
    if let Some((col, share)) = part.tip {
        if share > 0.0 {
            let start = (1.0 - share).clamp(0.0, 1.0);
            c = mix_rgb(c, col, smoothstep((start - 0.07).max(0.0), (start + 0.05).min(1.0), t));
        }
    }
    // subtle dorsal-ventral anatomical shading for organic volume without crushing eyes
    if part.material != "figure_eye" {
        let shade = 0.90 + 0.12 * (0.5 + 0.5 * n[2].clamp(-1.0, 1.0));
        c = c.map(|v| (v as f64 * shade).round().clamp(0.0, 255.0) as u8);
    }
    c
}

/// bone weights of a point a share `t` along a part: its bone, blended toward the bones it joins
/// over the `blend` share at each end (half and half at the joint)
fn weights(part: &Part, t: f64, blend: f64) -> ([u16; 4], [f32; 4]) {
    let t = lerp(part.span[0], part.span[1], t);
    let mut j = [part.bone as u16, 0, 0, 0];
    let mut w = [1.0f64, 0.0, 0.0, 0.0];
    if let (Some(p), true) = (part.blend[0], t < blend) {
        j[1] = p as u16;
        w[1] = 0.5 * (1.0 - t / blend);
    }
    if let (Some(c), true) = (part.blend[1], t > 1.0 - blend) {
        j[2] = c as u16;
        w[2] = 0.5 * (t - (1.0 - blend)) / blend;
    }
    w[0] = 1.0 - w[1] - w[2];
    (j, w.map(|x| x as f32))
}

/// the parts as skinned pieces, one per material
pub fn build(parts: &[Part], lv: &Level, blend: f64) -> Vec<SkinPiece> {
    let mut out: BTreeMap<String, SkinPiece> = BTreeMap::new();
    for part in parts {
        let (raw, along) = match &part.shape {
            Shape::Tube { a, b, r, aspect, n, cap, end_dir } => (tube(*a, *b, *r, *aspect, *n, *cap, *end_dir, lv), unit(sub(*b, *a))),
            Shape::Ellipsoid { c, radii } => (ellipsoid(*c, *radii, lv), [1.0, 0.0, 0.0]),
            Shape::Block { c, size } => (block(*c, *size), [1.0, 0.0, 0.0]),
        };
        let nrm = normals(&raw, along);
        let piece = out.entry(part.material.clone()).or_insert_with(|| SkinPiece { material: part.material.clone(), ..Default::default() });
        let base = piece.positions.len() as u32;
        for i in 0..raw.p.len() {
            let (j, w) = weights(part, raw.t[i], blend);
            piece.positions.push(raw.p[i]);
            piece.normals.push(nrm[i]);
            piece.uvs.push(raw.uv[i]);
            piece.joints.push(j);
            piece.weights.push(w);
            piece.colours.push(paint(part, nrm[i], raw.t[i]));
        }
        piece.indices.extend(raw.tris.iter().flat_map(|t| t.map(|i| base + i as u32)));
        if let (Some(s), true) = (&part.strands, lv.tufts) {
            let sw = (s.width * s.len) as f32;
            let sl = s.len as f32;
            let strand_uvs = [[0.0, 0.0], [sw, 0.0], [sw * 0.5, sl]];
            for i in 0..raw.p.len() {
                // skip duplicated seam column so strands aren't doubled along the UV seam
                if let Some((_, stride)) = raw.seam {
                    if i % stride == stride - 1 {
                        continue;
                    }
                }
                let n = nrm[i];
                let side = cross(n, along);
                if n[2] < s.cut || len(side) == 0.0 {
                    continue;
                }
                let h0 = ((i as f64 * 12.9898 + raw.t[i] * 78.233).sin() * 43758.5453).fract().abs();
                let h1 = ((i as f64 * 39.3468 + raw.t[i] * 11.1353).sin() * 24634.6345).fract().abs();
                let len_var = s.len * (0.78 + 0.40 * h0);
                let lean_var = s.lean * (0.85 + 0.30 * h1);
                let side = mul(unit(side), s.width * len_var * 0.5);
                // double-sided quill with subtle deterministic variation so spines read naturally from all sides
                let tip = add(raw.p[i], mul(unit(sub(n, mul(along, lean_var))), len_var));
                let (j, w) = weights(part, raw.t[i], blend);
                let col = s.colour.map(|v| (v as f64 * (0.86 + 0.24 * h0)).round().clamp(0.0, 255.0) as u8);
                let at = piece.positions.len() as u32;
                for (p, uv) in [add(raw.p[i], side), sub(raw.p[i], side), tip].into_iter().zip(strand_uvs) {
                    piece.positions.push(p);
                    piece.normals.push(n);
                    piece.uvs.push(uv);
                    piece.joints.push(j);
                    piece.weights.push(w);
                    piece.colours.push(col);
                }
                piece.indices.extend([at, at + 1, at + 2, at + 1, at, at + 2]);
            }
        }
    }
    // weld smooth normals and vertex colours across coincident open-joint rings meeting between
    // adjacent parts of the same material (e.g. waist/belly/chest, upperarm/forearm, tail segments)
    // while keeping hard block corners intact (dot > 0.35)
    for sp in out.values_mut() {
        let mut buckets: std::collections::HashMap<[i64; 3], Vec<usize>> = std::collections::HashMap::with_capacity(sp.positions.len());
        for (i, p) in sp.positions.iter().enumerate() {
            let key = [(p[0] * 2e4).round() as i64, (p[1] * 2e4).round() as i64, (p[2] * 2e4).round() as i64];
            buckets.entry(key).or_default().push(i);
        }
        for group in buckets.values() {
            if group.len() < 2 {
                continue;
            }
            let base_n = sp.normals[group[0]];
            if !group.iter().skip(1).all(|&i| dot(sp.normals[i], base_n) > 0.35) {
                continue;
            }
            let mut nsum = [0.0; 3];
            let mut csum = [0.0; 3];
            for &i in group {
                nsum = add(nsum, sp.normals[i]);
                csum[0] += sp.colours[i][0] as f64;
                csum[1] += sp.colours[i][1] as f64;
                csum[2] += sp.colours[i][2] as f64;
            }
            if len(nsum) > 1e-6 {
                let n = unit(nsum);
                let inv = 1.0 / group.len() as f64;
                let col = [
                    (csum[0] * inv).round().clamp(0.0, 255.0) as u8,
                    (csum[1] * inv).round().clamp(0.0, 255.0) as u8,
                    (csum[2] * inv).round().clamp(0.0, 255.0) as u8,
                ];
                for &i in group {
                    sp.normals[i] = n;
                    sp.colours[i] = col;
                }
            }
        }
    }
    out.into_values().collect()
}

/// a rest point carried by the skinning frames with its weights
pub fn carry(frames: &[Frame], p: V3, j: [u16; 4], w: [f32; 4]) -> V3 {
    let mut out = [0.0; 3];
    for k in 0..4 {
        if w[k] > 0.0 {
            out = add(out, mul(frames[j[k] as usize].apply(p), w[k] as f64));
        }
    }
    out
}

/// a rest normal rotated by the skinning frames with its weights
fn carry_normal(frames: &[Frame], n: V3, j: [u16; 4], w: [f32; 4]) -> V3 {
    let mut out = [0.0; 3];
    for k in 0..4 {
        if w[k] > 0.0 {
            out = add(out, mul(frames[j[k] as usize].rot.rotate(n), w[k] as f64));
        }
    }
    let l = len(out);
    if l > 0.0 {
        mul(out, 1.0 / l)
    } else {
        n
    }
}

/// the skinned pieces posed by the skinning frames, keeping smooth normals and per-vertex colours
pub fn skin(pieces: &[SkinPiece], frames: &[Frame]) -> Vec<Piece> {
    pieces
        .iter()
        .map(|sp| {
            let posed: Vec<V3> = (0..sp.positions.len()).map(|i| carry(frames, sp.positions[i], sp.joints[i], sp.weights[i])).collect();
            let nrms: Vec<V3> = (0..sp.normals.len()).map(|i| carry_normal(frames, sp.normals[i], sp.joints[i], sp.weights[i])).collect();
            let mut mesh = Mesh::default();
            for t in sp.indices.chunks(3) {
                let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
                let uvs = (sp.uvs.len() == sp.positions.len()).then(|| [sp.uvs[a], sp.uvs[b], sp.uvs[c]]);
                mesh.push_nc_uv(posed[a], posed[b], posed[c], Some([nrms[a], nrms[b], nrms[c]]), [sp.colours[a], sp.colours[b], sp.colours[c]], uvs);
            }
            Piece { mesh, material: sp.material.clone() }
        })
        .filter(|p| !p.mesh.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Quat;

    #[test]
    fn skin_preserves_smooth_normals_rest_uvs_and_vertex_colours() {
        let sp = SkinPiece {
            material: "figure_fur".into(),
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            uvs: vec![[0.1, 0.2], [0.4, 0.2], [0.1, 0.6]],
            joints: vec![[0, 0, 0, 0]; 3],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            colours: vec![[180, 90, 50], [230, 225, 220], [40, 40, 40]],
            indices: vec![0, 1, 2],
        };
        let rot = Quat::axis_angle([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2);
        let frames = vec![Frame { at: [12.0, -5.0, 3.0], rot }];
        let out = skin(&[sp], &frames);
        assert_eq!(out.len(), 1);
        let m = &out[0].mesh;
        assert_eq!(m.colours, vec![[180, 90, 50], [230, 225, 220], [40, 40, 40]]);
        // rest-space UVs stay pinned to the mesh regardless of world translation/rotation
        assert_eq!(m.uvs, vec![[0.1, 0.2], [0.4, 0.2], [0.1, 0.6]]);
        // [1, 0, 0] rotated +90 deg about z -> [0, 1, 0]
        assert!(m.normals[0][1] > 0.99);
        assert!(m.normals[1][0] < -0.99);
        assert!(m.normals[2][2] > 0.99);
    }

    #[test]
    fn paint_blends_smoothly_across_under_and_tip_transitions() {
        let mut part = Part::plain(0, Shape::Block { c: [0.0; 3], size: [1.0; 3] }, "figure_fur", [200, 100, 40]);
        part.under = Some(([240, 230, 220], -0.35));
        part.tip = Some(([240, 240, 235], 0.25));
        let top = paint(&part, [0.0, 0.0, 1.0], 0.1);
        let mid = paint(&part, [0.0, 0.0, -0.35], 0.1);
        let belly = paint(&part, [0.0, 0.0, -1.0], 0.1);
        assert!(mid[2] > top[2] && mid[2] < belly[2], "expected smooth ventral blend, got top={top:?} mid={mid:?} belly={belly:?}");
        let base_tail = paint(&part, [0.0, 1.0, 0.0], 0.2);
        let tip_edge = paint(&part, [0.0, 1.0, 0.0], 0.74);
        let tip_end = paint(&part, [0.0, 1.0, 0.0], 0.95);
        assert!(tip_edge[2] > base_tail[2] && tip_edge[2] < tip_end[2], "expected smooth tip blend, got base={base_tail:?} edge={tip_edge:?} end={tip_end:?}");
    }

    #[test]
    fn open_tube_joint_keeps_pure_outward_normals_without_end_caps() {
        let lv = Level { distance: 0.0, ring: 8, rings: 2, sphere: 8, tufts: false, gait: String::new(), rate: 60.0 };
        let open = tube([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.2, 0.2], [1.0, 1.0], 2.0, [-1.0, -1.0], [None, None], &lv);
        let nrm = normals(&open, [0.0, 0.0, 1.0]);
        assert_eq!(open.p.len(), (lv.rings + 1) * (lv.ring + 1));
        assert!(nrm.iter().all(|n| n[2].abs() < 1e-6), "open cylinder wall normals must stay purely radial: {nrm:?}");
    }
}
