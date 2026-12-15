//! The texture painter: a texture's layers (defs/render/materials.toml [texture.*]) painted into a
//! canvas of tone (a factor on the piece's colour), relief (m) and roughness, one texel at a time.
//! Four kinds of layer make every texture: units laid in courses, irregular cells, noise, and
//! leaves of a painted shape, outside which the texture is cut away (its coverage).

use super::noise::{cells, fbm, hash, smooth};
use serde::Deserialize;
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

/// leaf outline proportions (defs/render/leaves.toml)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LeafDef {
    seed_stride: u32,
    oval: Oval,
    lobed: Lobed,
    heart: Heart,
    needle: Needle,
    palmate: Palmate,
    wedge: Wedge,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Oval {
    width: f32,
    teeth: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lobed {
    width: f32,
    base: f32,
    lobe: f32,
    lobes: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Heart {
    width: f32,
    power: f32,
    cut: f32,
    notch: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Needle {
    width: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Palmate {
    base: f32,
    lobe: f32,
    lobes: f32,
    fan: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wedge {
    fan: f32,
    notch: f32,
    depth: f32,
}

static LEAF: OnceLock<LeafDef> = OnceLock::new();

fn leaf_def() -> &'static LeafDef {
    map::defs::once(&LEAF, "render/leaves")
}

/// how a course's face rises across it
#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    /// flat face, joints sunk by the relief
    #[default]
    Flat,
    /// lapped boards, slates and shingles: thickest at the lower edge of each course
    Lap,
    /// channel tiles: a half round across each unit
    Barrel,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Layer {
    /// units of `unit` m (along, up) with `joint` m between them, every other course shifted by
    /// `offset` of a unit
    Courses {
        unit: [f32; 2],
        joint: [f32; 2],
        offset: f32,
        /// each unit's tone varies by up to this share either way
        spread: f32,
        joint_tone: f32,
        relief: f32,
        bevel: f32,
        #[serde(default)]
        profile: Profile,
        /// roughness of the face and of the joint
        rough: [f32; 2],
        /// every other course laid of units this long instead (headers in English bond), unshifted;
        /// 0: every course alike
        #[serde(default)]
        odd: f32,
    },
    /// Worley cells, `per_m` across a metre, of which `share` are drawn
    Cells { per_m: f32, jitter: f32, joint: f32, share: f32, spread: f32, joint_tone: f32, relief: f32, rough: [f32; 2] },
    /// fractal noise whose coarsest feature is `size` m
    Noise { size: f32, octaves: u32, tone: f32, relief: f32, rough: f32 },
    /// leaves of `shape`, `size` m long, one per cell of a grid `per_m` across a metre, turned and
    /// shifted at random; `vein` darkens the midrib (share of the leaf's width), `curl` shades a
    /// leaf across from its midrib to its edge; each leaf's tone varies by `spread`
    Leaves { shape: Shape, per_m: f32, size: f32, spread: f32, vein: f32, curl: f32, teeth: f32, relief: f32, rough: f32 },
}

/// a leaf's outline (VEG46): the commonest blades of urban trees
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// elliptic with a toothed margin (elms, hornbeams, cherries)
    Oval,
    /// deep rounded lobes along the midrib (oaks)
    Lobed,
    /// broad and heart-shaped at the base (lindens)
    Heart,
    /// five lobes spread from the base (maples, planes, sweetgums)
    Palmate,
    /// a fan notched at its edge (ginkgos)
    Wedge,
    /// a narrow needle (conifers)
    Needle,
}

/// whether a point (x along the midrib from the base, 0-1; y across, in leaf lengths) is on the
/// leaf, and how far from its midrib towards its edge (0-1)
#[inline]
fn on_leaf(shape: Shape, x: f32, y: f32, teeth: f32, d: &LeafDef) -> Option<f32> {
    if !(0.0..=1.0).contains(&x) {
        return None;
    }
    let ay = y.abs();
    // half width at x along the blade, as a share of the length
    let half = match shape {
        Shape::Oval => d.oval.width * (PI * x).sin() * (1.0 - teeth * (x * d.oval.teeth).fract()),
        Shape::Lobed => d.lobed.width * (PI * x).sin() * (d.lobed.base + d.lobed.lobe * (x * d.lobed.lobes * PI).cos().abs()),
        Shape::Heart => d.heart.width * (PI * x).sin().powf(d.heart.power) * (1.0 - d.heart.cut * (1.0 - (x / d.heart.notch).min(1.0))),
        Shape::Needle => d.needle.width,
        Shape::Palmate | Shape::Wedge => {
            // polar from the base: lobes (palmate) or a fan with a notch (wedge)
            let (r, a) = ((x * x + y * y).sqrt(), y.atan2(x));
            let reach = match shape {
                Shape::Palmate => (d.palmate.base + d.palmate.lobe * (d.palmate.lobes * a).cos().abs()) * f32::from(a.abs() < d.palmate.fan * PI),
                _ => f32::from(a.abs() < d.wedge.fan) * (1.0 - d.wedge.depth * f32::from(a.abs() < d.wedge.notch)),
            };
            return (r < reach).then(|| (a.abs() / (d.palmate.fan * PI)).min(1.0));
        }
    };
    (ay < half).then(|| ay / half.max(f32::EPSILON))
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TextureDef {
    /// metres the texture covers along u and v
    pub tile: [f32; 2],
    pub pixels: usize,
    pub layer: Vec<Layer>,
    /// cut away where no leaf layer covers it (leaf cards); else leaves only paint the tone
    #[serde(default)]
    pub cut: bool,
}

/// a painted texture: per texel, tone, relief (m) and roughness, rows along v
pub struct Canvas {
    pub n: usize,
    pub tile: [f32; 2],
    pub tone: Vec<f32>,
    pub height: Vec<f32>,
    pub rough: Vec<f32>,
    /// share of each texel covered (a leaf layer's): None, all covered
    pub cover: Option<Vec<f32>>,
}

/// units across a tile: at least one, and an even number of courses when every other is shifted
fn count(tile: f32, unit: f32, even: bool) -> i32 {
    let n = ((tile / unit).round() as i32).max(1);
    if even && n % 2 == 1 {
        n + 1
    } else {
        n
    }
}

enum Rough {
    Set(f32),
    Add(f32),
}

/// paints a texture, starting from the material's own roughness
pub fn paint(t: &TextureDef, roughness: f32) -> Canvas {
    let n = t.pixels.max(1);
    let inv_n = 1.0 / n as f32;
    let mut c = Canvas { n, tile: t.tile, tone: vec![1.0; n * n], height: vec![0.0; n * n], rough: vec![roughness; n * n], cover: t.cut.then(|| vec![0.0; n * n]) };
    let apply = |c: &mut Canvas, at: usize, tone: f32, height: f32, rough: Rough| {
        c.tone[at] *= tone;
        c.height[at] += height;
        c.rough[at] = match rough {
            Rough::Set(r) => r,
            Rough::Add(d) => c.rough[at] + d,
        }
        .clamp(0.0, 1.0);
    };
    for (k, l) in t.layer.iter().enumerate() {
        let seed = k as u32;
        match l {
            Layer::Courses { unit, joint, offset, spread, joint_tone, relief, bevel, profile, rough, odd } => {
                let rows = count(t.tile[1], unit[1], *offset != 0.0 || *odd > 0.0);
                let h = t.tile[1] / rows as f32;
                let cols_even = count(t.tile[0], unit[0], false);
                let cols_odd = if *odd > 0.0 { count(t.tile[0], *odd, false) } else { cols_even };
                let (w_even, w_odd) = (t.tile[0] / cols_even as f32, t.tile[0] / cols_odd as f32);
                let inside = |f: f32, size: f32, j: f32| if j > 0.0 { smooth(j * 0.5, j * 0.5 + bevel, f.min(1.0 - f) * size) } else { 1.0 };
                for j in 0..n {
                    let v = (j as f32 + 0.5) * inv_n;
                    let y = v * rows as f32;
                    let row = y.floor() as i32;
                    let fy = y - row as f32;
                    let row_mod = row.rem_euclid(rows);
                    let row_odd = row.rem_euclid(2) == 1;
                    let alt = *odd > 0.0 && row_odd;
                    let (cols, w) = if alt { (cols_odd, w_odd) } else { (cols_even, w_even) };
                    let shift = if alt || *odd > 0.0 { 0.0 } else if row_odd { *offset } else { 0.0 };
                    let face_y = inside(fy, h, joint[1]);
                    let base_at = j * n;
                    for i in 0..n {
                        let u = (i as f32 + 0.5) * inv_n;
                        let x = u * cols as f32 + shift;
                        let col = x.floor() as i32;
                        let fx = x - col as f32;
                        let id = hash(col.rem_euclid(cols), row_mod, seed);
                        let face = inside(fx, w, joint[0]) * face_y;
                        let shape = match profile {
                            Profile::Flat => 1.0,
                            Profile::Lap => 1.0 - fy,
                            Profile::Barrel => (PI * fx).sin(),
                        };
                        let tone = (1.0 + (id - 0.5) * 2.0 * spread) * (joint_tone + (1.0 - joint_tone) * face);
                        apply(&mut c, base_at + i, tone, relief * face * shape, Rough::Set(rough[1] + (rough[0] - rough[1]) * face));
                    }
                }
            }
            Layer::Cells { per_m, jitter, joint, share, spread, joint_tone, relief, rough } => {
                let (fx, fy) = (count(t.tile[0], 1.0 / per_m, false), count(t.tile[1], 1.0 / per_m, false));
                let size = t.tile[0] / fx as f32;
                let dome_den = size * 0.5 + joint;
                for j in 0..n {
                    let v = (j as f32 + 0.5) * inv_n;
                    let base_at = j * n;
                    for i in 0..n {
                        let u = (i as f32 + 0.5) * inv_n;
                        let cell = cells(u, v, fx, fy, *jitter, seed);
                        if cell.id > *share {
                            continue;
                        }
                        let face = if *joint > 0.0 { smooth(joint * 0.5, *joint, cell.edge * size) } else { 1.0 };
                        let dome = 1.0 - (cell.near * size / dome_den).min(1.0);
                        let id = hash(cell.id.to_bits() as i32, 0, seed);
                        let tone = (1.0 + (id - 0.5) * 2.0 * spread) * (joint_tone + (1.0 - joint_tone) * face);
                        apply(&mut c, base_at + i, tone, relief * face * (0.5 + 0.5 * dome), Rough::Set(rough[1] + (rough[0] - rough[1]) * face));
                    }
                }
            }
            Layer::Noise { size, octaves, tone, relief, rough } => {
                let (fx, fy) = (count(t.tile[0], *size, false), count(t.tile[1], *size, false));
                for j in 0..n {
                    let v = (j as f32 + 0.5) * inv_n;
                    let base_at = j * n;
                    for i in 0..n {
                        let u = (i as f32 + 0.5) * inv_n;
                        let val = (fbm(u, v, fx, fy, *octaves, seed) - 0.5) * 2.0;
                        apply(&mut c, base_at + i, 1.0 + val * tone, val * relief, Rough::Add(val * rough));
                    }
                }
            }
            Layer::Leaves { shape, per_m, size, spread, vein, curl, teeth, relief, rough } => {
                let ld = leaf_def();
                let (cols, rows) = (count(t.tile[0], 1.0 / per_m, false), count(t.tile[1], 1.0 / per_m, false));
                let (cw, ch) = (t.tile[0] / cols as f32, t.tile[1] / rows as f32);
                let inv_size = 1.0 / *size;
                let seed_base = seed * ld.seed_stride;
                // precompute per-cell leaf offset, orientation (cos/sin) and tone id once per layer;
                // for cut-out leaf cards (`t.cut`), shape leaves into an organic card-centred sprig
                // with radiating outer leaf tips so no leaf is ever sliced flat at the quad border
                let mut grid = Vec::with_capacity((cols * rows) as usize);
                // keep outer leaf tips cleanly inside the card margin for every blade length
                let tip_reach = (*size / t.tile[0].min(t.tile[1]).max(f32::EPSILON)) * 0.90;
                let max_r = (0.47 - tip_reach).clamp(0.18, 0.34);
                for rj in 0..rows {
                    for ri in 0..cols {
                        let ox = hash(ri, rj, seed_base + 1);
                        let oy = hash(ri, rj, seed_base + 2);
                        let u_cell = (ri as f32 + ox) / cols as f32;
                        let v_cell = (rj as f32 + oy) / rows as f32;
                        let du = u_cell - 0.5;
                        let dv = v_cell - 0.5;
                        let rad = du.hypot(dv);
                        let keep = !t.cut || rad < max_r;
                        let ang = if t.cut && rad > max_r * 0.42 {
                            // bias outer blades radially outward so card silhouettes end in natural leaf tips
                            dv.atan2(du) + (hash(ri, rj, seed_base + 3) - 0.5) * 1.0
                        } else {
                            hash(ri, rj, seed_base + 3) * TAU
                        };
                        let (st, ct) = ang.sin_cos();
                        let id4 = hash(ri, rj, seed_base + 4);
                        grid.push((ox, oy, ct, st, id4, keep));
                    }
                }
                for j in 0..n {
                    let v = (j as f32 + 0.5) * inv_n;
                    let y = v * rows as f32;
                    let cj = y.floor() as i32;
                    let py = y * ch;
                    let base_at = j * n;
                    for i in 0..n {
                        let u = (i as f32 + 0.5) * inv_n;
                        // keep a 2% transparent margin at cut-card borders so mips never bleed flat edges
                        if t.cut && (u < 0.02 || u > 0.98 || v < 0.02 || v > 0.98) {
                            continue;
                        }
                        let x = u * cols as f32;
                        let ci = x.floor() as i32;
                        let px = x * cw;
                        let mut best: Option<(f32, f32)> = None;
                        // a leaf can reach over from neighbouring cells; 5x5 radius keeps large dense leaves unclipped
                        for dj in -2..=2 {
                            let gj = cj + dj;
                            if t.cut && (gj < 0 || gj >= rows) {
                                continue;
                            }
                            let rj = gj.rem_euclid(rows) as usize;
                            let row_off = rj * cols as usize;
                            for di in -2..=2 {
                                let gi = ci + di;
                                if t.cut && (gi < 0 || gi >= cols) {
                                    continue;
                                }
                                let ri = gi.rem_euclid(cols) as usize;
                                let (ox, oy, ct, st, id4, keep) = grid[row_off + ri];
                                if !keep {
                                    continue;
                                }
                                let dx = px - (gi as f32 + ox) * cw;
                                let dy = py - (gj as f32 + oy) * ch;
                                let (lx, ly) = ((dx * ct + dy * st) * inv_size, (-dx * st + dy * ct) * inv_size);
                                if let Some(edge) = on_leaf(*shape, lx, ly, *teeth, ld) {
                                    best = Some((edge, id4));
                                }
                            }
                        }
                        let Some((edge, id)) = best else { continue };
                        let at = base_at + i;
                        if let Some(cv) = c.cover.as_mut() {
                            cv[at] = 1.0;
                        }
                        let midrib = if edge < *vein { 1.0 - 0.5 * (1.0 - edge / vein) } else { 1.0 };
                        let tone = (1.0 + (id - 0.5) * 2.0 * spread) * (1.0 - curl * edge) * midrib;
                        apply(&mut c, at, tone, relief * (1.0 - edge), Rough::Set(*rough));
                    }
                }
            }
        }
    }
    c
}
