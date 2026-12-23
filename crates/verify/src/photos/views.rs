use map::schema::{Building, Map, Street};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use super::sheet::Rng;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ViewsDef {
    per_kind: usize,
    size: [u32; 2],
    hfov: f64,
}

#[derive(Deserialize)]
struct RenderCamera {
    eye: f64,
}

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

fn point_clear(m: &Map, q: [f64; 2], margin: f64) -> bool {
    let lim = m.meta.half_size - margin;
    if q[0].abs() > lim || q[1].abs() > lim {
        return false;
    }
    if m.buildings.iter().any(|b| {
        super::pose::inside_rings(&b.rings, q)
            || b.rings.iter().any(|r| r.iter().zip(r.iter().cycle().skip(1)).any(|(a, b)| super::pose::seg_dist(q, *a, *b) < 0.6))
    }) {
        return false;
    }
    if m.trees.iter().any(|t| (t.p[0] - q[0]).hypot(t.p[1] - q[1]) < 1.8) {
        return false;
    }
    if m.shrubs.iter().any(|s| super::pose::inside_rings(&s.rings, q)) {
        return false;
    }
    true
}

fn street_view(m: &Map, s: &Street) -> Option<([f64; 2], f64)> {
    if s.context || s.bridge {
        return None;
    }
    let (p, u) = middle(&s.line)?;
    let side = if s.sidewalk[1] > 0.0 || s.sidewalk[0] == 0.0 { 1 } else { 0 };
    let off = s.half[side] + s.verge[side] + s.sidewalk[side] / 2.0;
    let n = if side == 1 { [u[1], -u[0]] } else { [-u[1], u[0]] };
    let q = [p[0] + n[0] * off, p[1] + n[1] * off];
    if point_clear(m, q, 20.0) {
        return Some((q, bearing(u)));
    }
    if point_clear(m, p, 20.0) {
        return Some((p, bearing(u)));
    }
    None
}

fn shop_view(m: &Map, b: &Building, hfov: f64) -> Option<([f64; 2], f64)> {
    let door = b.doors.first()?;
    let ring = b.rings.first()?;
    let wall = ring.iter().zip(ring.iter().cycle().skip(1)).min_by(|x, y| super::pose::seg_dist(door.p, *x.0, *x.1).total_cmp(&super::pose::seg_dist(door.p, *y.0, *y.1)))?;
    let width = (wall.1[0] - wall.0[0]).hypot(wall.1[1] - wall.0[1]);
    let dist = (width / 2.0 / (hfov.to_radians() / 2.0).tan()).clamp(3.0, 14.0);
    for scale in [1.0, 0.75, 0.55] {
        let q = [door.p[0] + door.dir[0] * (dist * scale), door.p[1] + door.dir[1] * (dist * scale)];
        if point_clear(m, q, 12.0) {
            return Some((q, bearing([-door.dir[0], -door.dir[1]])));
        }
    }
    None
}

fn garden_view(m: &Map, lot: &map::schema::Lot, cell: f64) -> Option<([f64; 2], f64)> {
    let home = m.buildings.get(lot.house?)?;
    let ring = lot.rings.first()?;
    let bx = ring.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| [a[0].min(p[0]), a[1].min(p[1]), a[2].max(p[0]), a[3].max(p[1])]);
    let edges: Vec<([f64; 2], [f64; 2])> = lot
        .rings
        .iter()
        .chain(
            m.buildings
                .iter()
                .filter(|b| b.rings.iter().any(|r| r.iter().any(|p| (p[0] - bx[0]).min(bx[2] - p[0]) >= -6.0 && (p[1] - bx[1]).min(bx[3] - p[1]) >= -6.0)))
                .flat_map(|b| b.rings.iter()),
        )
        .flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)))
        .chain(m.barriers.iter().filter(|br| br.lot == Some(lot.id)).flat_map(|br| br.line.windows(2).map(|w| (w[0], w[1]))))
        .collect();
    let mut best: Option<(f64, [f64; 2])> = None;
    let (nx, ny) = (((bx[2] - bx[0]) / cell) as usize, ((bx[3] - bx[1]) / cell) as usize);
    for i in 0..=nx {
        for j in 0..=ny {
            let q = [bx[0] + i as f64 * cell, bx[1] + j as f64 * cell];
            if !super::pose::inside_rings(&lot.rings, q) || !point_clear(m, q, 12.0) {
                continue;
            }
            let d = edges.iter().map(|(a, b)| super::pose::seg_dist(q, *a, *b)).fold(f64::INFINITY, f64::min);
            if best.is_none_or(|b| d > b.0) {
                best = Some((d, q));
            }
        }
    }
    let (_, q) = best.filter(|(d, _)| *d >= 3.0)?;
    let c = home.rings.first()?.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0], a[1] + p[1]]);
    let n = home.rings[0].len() as f64;
    Some((q, bearing([c[0] / n - q[0], c[1] / n - q[1]])))
}

pub(crate) fn viewpoints(m: &Map, per_kind: usize, seed: u64, hfov: f64, cell: f64) -> Vec<(String, [f64; 2], f64)> {
    let mut rng = Rng::new(seed);
    let mut pick = |n: usize| -> Vec<usize> {
        let mut v: Vec<usize> = (0..n).collect();
        rng.shuffle(&mut v);
        v
    };
    let mut out = vec![];
    let streets: Vec<(String, [f64; 2], f64)> = pick(m.streets.len()).into_iter().filter_map(|i| street_view(m, &m.streets[i]).map(|(p, h)| (format!("street_{i}"), p, h))).take(per_kind).collect();
    let shops: Vec<(String, [f64; 2], f64)> = pick(m.buildings.len()).into_iter().filter(|&i| !m.buildings[i].business.is_empty()).filter_map(|i| shop_view(m, &m.buildings[i], hfov).map(|(p, h)| (format!("shop_{i}"), p, h))).take(per_kind).collect();
    let gardens: Vec<(String, [f64; 2], f64)> = pick(m.lots.len()).into_iter().filter_map(|i| garden_view(m, &m.lots[i], cell).map(|(p, h)| (format!("garden_{i}"), p, h))).take(per_kind).collect();
    out.extend(streets);
    out.extend(shops);
    out.extend(gardens);
    out
}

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
    let exe = std::env::current_exe()?.with_file_name(format!("hidden_kingdom{}", std::env::consts::EXE_SUFFIX));
    let st = std::process::Command::new(&exe).arg(dir).arg("--poses").arg(&list).arg("--size").arg(format!("{}x{}", v.size[0], v.size[1])).status().with_context(|| format!("running {}", exe.display()))?;
    if !st.success() {
        bail!("hidden_kingdom failed on {}", list.display());
    }
    Ok(poses)
}
