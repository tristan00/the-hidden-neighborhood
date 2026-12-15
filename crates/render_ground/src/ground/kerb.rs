//! Kerbs: a kerb stone chained along each kerb line (a profile with its top edges chamfered, drawn
//! along every segment, its bed on the ground), as high as the map says; a kerb line with no height
//! is drawn flush, a stripe that shows where the kerb runs. Where a raised kerb ends against a
//! lowered one (a dropped kerb at a crossing or a drive) it slopes down to it over the flare length
//! (defs/render/curbs.toml).

use anyhow::Result;
use map::schema::{Curb, Map};
use render_kit::plane::dir;
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    width: f64,
    chamfer: f64,
    /// a raised kerb's end within this of a lowered kerb's end meets it (m)
    join: f64,
    flare: f64,
    colour: Rgb,
}

/// the kerb's height at a distance along it: its own, sloping over the flare to a lowered kerb
/// that meets an end
fn height_at(s: f64, len: f64, h: f64, ends: [Option<f64>; 2], flare: f64) -> f64 {
    let mut z = h;
    for (k, low) in ends.iter().enumerate() {
        if let Some(lo) = low {
            let from = if k == 0 { s } else { len - s };
            if from < flare {
                z = z.min(lo + (h - lo) * from / flare);
            }
        }
    }
    z
}

pub fn draw(b: &mut Builder, map: &Map) -> Result<()> {
    let d: Def = map::defs::load("render/curbs")?;
    let paint = Paint::new("curb", d.colour);
    let near = |p: Pt, q: Pt| (p[0] - q[0]).hypot(p[1] - q[1]) <= d.join;
    let lowered: Vec<&Curb> = map.curbs.iter().filter(|c| c.lowered).collect();
    for c in &map.curbs {
        let (Some(first), Some(last)) = (c.line.first(), c.line.last()) else { continue };
        let meets = |p: Pt| if c.lowered { None } else { lowered.iter().find(|l| l.line.first().is_some_and(|q| near(p, *q)) || l.line.last().is_some_and(|q| near(p, *q))).map(|l| l.height) };
        let ends = [meets(*first), meets(*last)];
        let len: f64 = c.line.windows(2).filter_map(|s| dir(s[0], s[1])).map(|x| x.1).sum();
        // the line cut where a flare starts, so each piece slopes evenly
        let mut along = 0.0;
        for s in c.line.windows(2) {
            let Some((u, l)) = dir(s[0], s[1]) else { continue };
            let mut cuts = vec![0.0, l];
            for x in [d.flare - along, len - d.flare - along] {
                if x > 0.0 && x < l {
                    cuts.push(x);
                }
            }
            cuts.sort_by(f64::total_cmp);
            for w in cuts.windows(2) {
                let (a, e) = ([s[0][0] + u[0] * w[0], s[0][1] + u[1] * w[0]], [s[0][0] + u[0] * w[1], s[0][1] + u[1] * w[1]]);
                let (ha, he) = (height_at(along + w[0], len, c.height, ends, d.flare), height_at(along + w[1], len, c.height, ends, d.flare));
                stone(b, a, e, ha, he, &d, &paint);
            }
            along += l;
        }
    }
    Ok(())
}

/// a kerb stone from a to e, its top rising from ha to he, its top edges chamfered
fn stone(b: &mut Builder, a: Pt, e: Pt, ha: f64, he: f64, d: &Def, paint: &Paint) {
    let Some((u, _)) = dir(a, e) else { return };
    let n = [-u[1], u[0]];
    let w = d.width / 2.0;
    let at = |p: Pt, off: f64, z: f64| [p[0] + n[0] * off, p[1] + n[1] * off, z];
    let section = |p: Pt, h: f64| -> Vec<[f64; 3]> {
        let c = d.chamfer.min(h / 2.0);
        vec![at(p, -w, 0.0), at(p, w, 0.0), at(p, w, h - c), at(p, w - c, h), at(p, c - w, h), at(p, -w, h - c)]
    };
    let (sa, se) = (section(a, ha), section(e, he));
    let k = sa.len();
    for i in 0..k {
        let j = (i + 1) % k;
        b.quad(sa[i], sa[j], se[j], se[i], paint);
    }
    for i in 1..k - 1 {
        b.tri(sa[0], sa[i + 1], sa[i], paint);
        b.tri(se[0], se[i], se[i + 1], paint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kerb_stone_normals_face_outward() {
        let mut b = Builder::new(None);
        let d = Def { width: 0.15, chamfer: 0.02, join: 0.5, flare: 0.5, colour: [180, 180, 180] };
        let paint = Paint::new("curb", d.colour);
        stone(&mut b, [0.0, 0.0], [2.0, 0.0], 0.15, 0.15, &d, &paint);
        let m = &b.finish()[0].mesh;
        let center = [1.0f32, 0.0, 0.075];
        for (ps, ns) in m.positions.chunks_exact(3).zip(m.normals.chunks_exact(3)) {
            let mid = [(ps[0][0] + ps[1][0] + ps[2][0]) / 3.0, (ps[0][1] + ps[1][1] + ps[2][1]) / 3.0, (ps[0][2] + ps[1][2] + ps[2][2]) / 3.0];
            let out = [mid[0] - center[0], mid[1] - center[1], mid[2] - center[2]];
            let dot = out[0] * ns[0][0] + out[1] * ns[0][1] + out[2] * ns[0][2];
            assert!(dot > 0.0, "kerb face normal {:?} at {:?} should point outward", ns[0], mid);
        }
    }
}
