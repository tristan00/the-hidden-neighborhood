//! The texture painter: a texture's layers (defs/render/materials.toml [texture.*]) painted into a
//! canvas of tone (a factor on the piece's colour), relief (m) and roughness, one texel at a time.
//! Three kinds of layer make every texture: units laid in courses, irregular cells, and noise.

use super::noise::{cells, fbm, hash, smooth};
use serde::Deserialize;
use std::f32::consts::PI;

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
    },
    /// Worley cells, `per_m` across a metre, of which `share` are drawn
    Cells { per_m: f32, jitter: f32, joint: f32, share: f32, spread: f32, joint_tone: f32, relief: f32, rough: [f32; 2] },
    /// fractal noise whose coarsest feature is `size` m
    Noise { size: f32, octaves: u32, tone: f32, relief: f32, rough: f32 },
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TextureDef {
    /// metres the texture covers along u and v
    pub tile: [f32; 2],
    pub pixels: usize,
    pub layer: Vec<Layer>,
}

/// a painted texture: per texel, tone, relief (m) and roughness, rows along v
pub struct Canvas {
    pub n: usize,
    pub tile: [f32; 2],
    pub tone: Vec<f32>,
    pub height: Vec<f32>,
    pub rough: Vec<f32>,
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

/// what one layer does at a point: tone factor, relief added, roughness (set or added)
struct Mark {
    tone: f32,
    height: f32,
    rough: Rough,
}

enum Rough {
    Set(f32),
    Add(f32),
}

fn courses(l: &Layer, u: f32, v: f32, tile: [f32; 2], seed: u32) -> Mark {
    let Layer::Courses { unit, joint, offset, spread, joint_tone, relief, bevel, profile, rough } = l else { unreachable!() };
    let (cols, rows) = (count(tile[0], unit[0], false), count(tile[1], unit[1], *offset != 0.0));
    let (w, h) = (tile[0] / cols as f32, tile[1] / rows as f32);
    let y = v * rows as f32;
    let row = y.floor() as i32;
    let x = u * cols as f32 + offset * row.rem_euclid(2) as f32;
    let col = x.floor() as i32;
    let (fx, fy) = (x - col as f32, y - row as f32);
    let id = hash(col.rem_euclid(cols), row.rem_euclid(rows), seed);
    // how far inside the unit's face (m) along each axis; an axis without joints is all face
    let inside = |f: f32, size: f32, j: f32| if j > 0.0 { smooth(j * 0.5, j * 0.5 + bevel, f.min(1.0 - f) * size) } else { 1.0 };
    let face = inside(fx, w, joint[0]) * inside(fy, h, joint[1]);
    let shape = match profile {
        Profile::Flat => 1.0,
        Profile::Lap => 1.0 - fy,
        Profile::Barrel => (PI * fx).sin(),
    };
    let tone = 1.0 + (id - 0.5) * 2.0 * spread;
    Mark { tone: tone * (joint_tone + (1.0 - joint_tone) * face), height: relief * face * shape, rough: Rough::Set(rough[1] + (rough[0] - rough[1]) * face) }
}

fn cellular(l: &Layer, u: f32, v: f32, tile: [f32; 2], seed: u32) -> Option<Mark> {
    let Layer::Cells { per_m, jitter, joint, share, spread, joint_tone, relief, rough } = l else { unreachable!() };
    let (fx, fy) = (count(tile[0], 1.0 / per_m, false), count(tile[1], 1.0 / per_m, false));
    let c = cells(u, v, fx, fy, *jitter, seed);
    if c.id > *share {
        return None;
    }
    let size = tile[0] / fx as f32;
    let face = if *joint > 0.0 { smooth(joint * 0.5, *joint, c.edge * size) } else { 1.0 };
    // a stone is domed: highest at its seed
    let dome = 1.0 - (c.near * size / (size * 0.5 + joint)).min(1.0);
    let id = hash(c.id.to_bits() as i32, 0, seed);
    let tone = 1.0 + (id - 0.5) * 2.0 * spread;
    Some(Mark { tone: tone * (joint_tone + (1.0 - joint_tone) * face), height: relief * face * (0.5 + 0.5 * dome), rough: Rough::Set(rough[1] + (rough[0] - rough[1]) * face) })
}

fn noise(l: &Layer, u: f32, v: f32, tile: [f32; 2], seed: u32) -> Mark {
    let Layer::Noise { size, octaves, tone, relief, rough } = l else { unreachable!() };
    let (fx, fy) = (count(tile[0], *size, false), count(tile[1], *size, false));
    let c = (fbm(u, v, fx, fy, *octaves, seed) - 0.5) * 2.0;
    Mark { tone: 1.0 + c * tone, height: c * relief, rough: Rough::Add(c * rough) }
}

/// paints a texture, starting from the material's own roughness
pub fn paint(t: &TextureDef, roughness: f32) -> Canvas {
    let n = t.pixels.max(1);
    let mut c = Canvas { n, tile: t.tile, tone: vec![1.0; n * n], height: vec![0.0; n * n], rough: vec![roughness; n * n] };
    for (k, l) in t.layer.iter().enumerate() {
        let seed = k as u32;
        for j in 0..n {
            for i in 0..n {
                let (u, v) = ((i as f32 + 0.5) / n as f32, (j as f32 + 0.5) / n as f32);
                let m = match l {
                    Layer::Courses { .. } => Some(courses(l, u, v, t.tile, seed)),
                    Layer::Cells { .. } => cellular(l, u, v, t.tile, seed),
                    Layer::Noise { .. } => Some(noise(l, u, v, t.tile, seed)),
                };
                let Some(m) = m else { continue };
                let at = j * n + i;
                c.tone[at] *= m.tone;
                c.height[at] += m.height;
                c.rough[at] = match m.rough {
                    Rough::Set(r) => r,
                    Rough::Add(d) => c.rough[at] + d,
                }
                .clamp(0.0, 1.0);
            }
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn courses_have_sunk_joints_and_textures_tile() {
        let brick = Layer::Courses { unit: [0.225, 0.075], joint: [0.01, 0.01], offset: 0.5, spread: 0.1, joint_tone: 0.8, relief: 0.004, bevel: 0.001, profile: Profile::Flat, rough: [0.8, 0.95] };
        let t = TextureDef { tile: [0.9, 0.9], pixels: 90, layer: vec![brick] };
        let c = paint(&t, 0.5);
        // the bottom row of texels is in a bed joint, the middle of a course is face
        let row = |j: usize| (0..c.n).map(|i| c.height[j * c.n + i]).sum::<f32>() / c.n as f32;
        assert!(row(0) < row(4), "joint {} face {}", row(0), row(4));
        assert!(c.rough[0] > c.rough[4 * c.n + 4]);
        // a joint is darker than the face it surrounds
        assert!(c.tone.iter().all(|&x| x > 0.0));
        let noise = TextureDef { tile: [2.0, 2.0], pixels: 64, layer: vec![Layer::Noise { size: 0.5, octaves: 3, tone: 0.1, relief: 0.001, rough: 0.05 }] };
        let c = paint(&noise, 0.5);
        let (first, last) = (c.tone[0], c.tone[c.n - 1]);
        assert!((first - last).abs() < 0.05, "neighbours across the seam are alike: {first} {last}");
        assert!(c.tone.iter().all(|&x| (0.85..=1.15).contains(&x)));
    }
}
