//! Named viewpoints of a built map (EVL-113), for repeatable review beside the street photos:
//! `street` (on the sidewalk, or at the kerb where there is none, looking along the street),
//! `shop` (facing a business's door from as far as its wall's width fills the view) and `garden`
//! (the point of a home's lot farthest from its buildings and edges, looking at the home). Drawn
//! at a seeded random choice of streets, shops and lots; the poses are written for mapview
//! (`views/poses.json`) and rendered headless.

use map::schema::{Building, Map, Street};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use super::sheet::Rng;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ViewsDef {
    /// viewpoints of each kind per map
    per_kind: usize,
    /// render size (px) and horizontal field of view (degrees)
    size: [u32; 2],
    hfov: f64,
}

#[derive(Deserialize)]
struct RenderCamera {
    eye: f64,
}

/// the point and the unit direction at the middle of a line (by length)
fn middle(l: &[[f64; 2]]) -> Option<([f64; 2], [f64; 2])> {
    let len: f64 = l.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
    let mut left = len / 2.0;
    for w in l.windows(2) {
        let s = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        if s > 0.0 && left <= s {
            let u = [(w[1][0] - w[0][0]) / s, (w[1][1] - w[0][1]) / s];
            return Some(([w[0][0] + u[0] * left, w[0][1] + u[1] * left], u));
        }
        left -= s;
    }
    None
}

fn bearing(u: [f64; 2]) -> f64 {
    u[0].atan2(u[1]).to_degrees().rem_euclid(map::units::DEG_TURN)
}

/// on the sidewalk's middle (else at the kerb) of the street's side that has one, looking along it
fn street_view(s: &Street) -> Option<([f64; 2], f64)> {
    let (p, u) = middle(&s.line)?;
    // the right side first (index 1), else the left; left of the direction is (-u.y, u.x)
    let side = if s.sidewalk[1] > 0.0 || s.sidewalk[0] == 0.0 { 1 } else { 0 };
    let off = s.half[side] + s.verge[side] + s.sidewalk[side] / 2.0;
    let n = if side == 1 { [u[1], -u[0]] } else { [-u[1], u[0]] };
    Some(([p[0] + n[0] * off, p[1] + n[1] * off], bearing(u)))
}

/// in front of a business's door, as far out as the wall holding it needs to fill the view
fn shop_view(b: &Building, hfov: f64) -> Option<([f64; 2], f64)> {
    let door = b.doors.first()?;
    let ring = b.rings.first()?;
    let wall = ring.iter().zip(ring.iter().cycle().skip(1)).min_by(|x, y| super::pose::seg_dist(door.p, *x.0, *x.1).total_cmp(&super::pose::seg_dist(door.p, *y.0, *y.1)))?;
    let width = (wall.1[0] - wall.0[0]).hypot(wall.1[1] - wall.0[1]);
    let dist = width / 2.0 / (hfov.to_radians() / 2.0).tan();
    Some(([door.p[0] + door.dir[0] * dist, door.p[1] + door.dir[1] * dist], bearing([-door.dir[0], -door.dir[1]])))
}

/// the point of a lot farthest from its edges and its buildings (a grid of the scene's cell),
/// looking at its home's centre
fn garden_view(m: &Map, lot: &map::schema::Lot, cell: f64) -> Option<([f64; 2], f64)> {
    let home = m.buildings.get(lot.house?)?;
    let ring = lot.rings.first()?;
    let bx = ring.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| [a[0].min(p[0]), a[1].min(p[1]), a[2].max(p[0]), a[3].max(p[1])]);
    let edges: Vec<([f64; 2], [f64; 2])> = lot.rings.iter().chain(lot.buildings.iter().filter_map(|&i| m.buildings.get(i)).flat_map(|b| b.rings.iter())).flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)).map(|(a, b)| (*a, *b))).collect();
    let mut best: Option<(f64, [f64; 2])> = None;
    let (nx, ny) = (((bx[2] - bx[0]) / cell) as usize, ((bx[3] - bx[1]) / cell) as usize);
    for i in 0..=nx {
        for j in 0..=ny {
            let q = [bx[0] + i as f64 * cell, bx[1] + j as f64 * cell];
            if !super::pose::inside_rings(&lot.rings, q) || lot.buildings.iter().filter_map(|&k| m.buildings.get(k)).any(|b| super::pose::inside_rings(&b.rings, q)) {
                continue;
            }
            let d = edges.iter().map(|(a, b)| super::pose::seg_dist(q, *a, *b)).fold(f64::INFINITY, f64::min);
            if best.is_none_or(|b| d > b.0) {
                best = Some((d, q));
            }
        }
    }
    let (_, q) = best?;
    let c = home.rings.first()?.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0], a[1] + p[1]]);
    let n = home.rings[0].len() as f64;
    Some((q, bearing([c[0] / n - q[0], c[1] / n - q[1]])))
}

/// the named viewpoints of a map: (name, x, y, heading)
pub(crate) fn viewpoints(m: &Map, per_kind: usize, seed: u64, hfov: f64, cell: f64) -> Vec<(String, [f64; 2], f64)> {
    let mut rng = Rng::new(seed);
    let mut pick = |n: usize| -> Vec<usize> {
        let mut v: Vec<usize> = (0..n).collect();
        rng.shuffle(&mut v);
        v
    };
    let mut out = vec![];
    let streets: Vec<(String, [f64; 2], f64)> = pick(m.streets.len()).into_iter().filter(|&i| !m.streets[i].bridge).filter_map(|i| street_view(&m.streets[i]).map(|(p, h)| (format!("street_{i}"), p, h))).take(per_kind).collect();
    let shops: Vec<(String, [f64; 2], f64)> = pick(m.buildings.len()).into_iter().filter(|&i| !m.buildings[i].business.is_empty()).filter_map(|i| shop_view(&m.buildings[i], hfov).map(|(p, h)| (format!("shop_{i}"), p, h))).take(per_kind).collect();
    let gardens: Vec<(String, [f64; 2], f64)> = pick(m.lots.len()).into_iter().filter_map(|i| garden_view(m, &m.lots[i], cell).map(|(p, h)| (format!("garden_{i}"), p, h))).take(per_kind).collect();
    out.extend(streets);
    out.extend(shops);
    out.extend(gardens);
    out
}

/// write `<dir>/views/poses.json` and render it with mapview; returns the poses
pub fn run(dir: &Path) -> Result<Vec<Value>> {
    let d: super::Def = map::defs::load("photos")?;
    let v = &d.views;
    let eye = map::defs::load::<RenderCamera>("render/camera")?.eye;
    let m: Map = serde_json::from_slice(&std::fs::read(dir.join("map.json")).context("map.json")?)?;
    let out = dir.join("views");
    std::fs::create_dir_all(&out)?;
    let vfov = 2.0 * ((v.hfov.to_radians() / 2.0).tan() * v.size[1] as f64 / v.size[0] as f64).atan().to_degrees();
    let poses: Vec<Value> = viewpoints(&m, v.per_kind, d.sample.seed, v.hfov, d.ground.cell)
        .into_iter()
        .map(|(name, p, h)| json!({"out": out.join(format!("{name}.png")), "cam": [p[0], p[1], h, 0.0, eye], "fov": vfov}))
        .collect();
    let list: PathBuf = out.join("poses.json");
    std::fs::write(&list, serde_json::to_string_pretty(&poses)?)?;
    let exe = std::env::current_exe()?.with_file_name(format!("mapview{}", std::env::consts::EXE_SUFFIX));
    let st = std::process::Command::new(&exe).arg(dir).arg("--poses").arg(&list).arg("--size").arg(format!("{}x{}", v.size[0], v.size[1])).status().with_context(|| format!("running {}", exe.display()))?;
    if !st.success() {
        bail!("mapview failed on {}", list.display());
    }
    Ok(poses)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_street_view_stands_on_the_sidewalk_looking_along() {
        let s = Street { line: vec![[0.0, 0.0], [0.0, 100.0]], half: [3.0, 3.0], verge: [1.0, 1.0], sidewalk: [2.0, 2.0], ..Default::default() };
        let (p, h) = street_view(&s).unwrap();
        // northward street: the right side is east, 3 + 1 + 1 m from the line
        assert!((p[0] - 5.0).abs() < 1e-9 && (p[1] - 50.0).abs() < 1e-9, "{p:?}");
        assert!(h.abs() < 1e-9);
    }
}
