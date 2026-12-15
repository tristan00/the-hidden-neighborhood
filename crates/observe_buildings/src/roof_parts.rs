//! Building parts the lidar shows where none are mapped: a footprint whose roof stands at heights
//! parted by steps (a lower wing, an attached garage, a two-level block). Roof samples next to each
//! other join when their heights differ by less than `step_m` (a pitched roof rises far less than
//! that between neighbouring samples); the joined zones holding a part's area are its parts. Every
//! sample of the footprint goes to the nearest zone; each zone's cells become an outline clipped to
//! the footprint; each part's roof is read from its own samples (roof_lidar), its top measured. A
//! footprint with a zone standing on the ground (an open court the outline wrongly covers) is not
//! parted. Parts are marked inferred: their outlines are where the lidar's steps are, not mapped.

use crate::building::Def as BDef;
use crate::roof_lidar::{self, sample::Lidar};
use map::grid::Mask;
use map::gx::{self, P};
use map::schema::Part;
use observe::world::World;
use anyhow::Result;
use geo::Area;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// neighbouring samples differing by at least this (m) are parted by a step
    step_m: f64,
    /// a part holds at least this much roof (m2)
    min_area: f64,
    /// a zone lower than this (m) over the ground is ground, not roof
    min_height: f64,
    /// outlines' cell steps simplified away within this (m)
    simplify: f64,
    /// at most this many parts
    max_parts: usize,
}

fn find(p: &mut [usize], i: usize) -> usize {
    let mut r = i;
    while p[r] != r {
        r = p[r];
    }
    let mut j = i;
    while p[j] != r {
        let n = p[j];
        p[j] = r;
        j = n;
    }
    r
}

/// the zones of a roof's samples on their grid: each sample's zone, the zones' sizes
fn zones(pts: &[[f64; 3]], step: f64, step_m: f64) -> Vec<usize> {
    let key = |p: &[f64; 3]| ((p[0] / step).floor() as i64, (p[1] / step).floor() as i64);
    let at: std::collections::HashMap<(i64, i64), usize> = pts.iter().enumerate().map(|(i, p)| (key(p), i)).collect();
    let mut parent: Vec<usize> = (0..pts.len()).collect();
    for (i, p) in pts.iter().enumerate() {
        let (a, b) = key(p);
        for (da, db) in [(1, 0), (0, 1)] {
            if let Some(&j) = at.get(&(a + da, b + db)) {
                if (pts[j][2] - p[2]).abs() < step_m {
                    let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                    parent[ri] = rj;
                }
            }
        }
    }
    (0..pts.len()).map(|i| find(&mut parent, i)).collect()
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_parts")?;
    let rd: roof_lidar::Def = w.def("roof_lidar")?;
    let roof_def: crate::roof::Def = w.def("roof")?;
    let bd: BDef = w.def("building")?;
    let l = match Lidar::of(w, &rd.lidar) {
        Ok(l) => l,
        Err(why) => {
            w.ledger.gap("building parts from lidar height zones", why);
            return Ok(());
        }
    };
    use rayon::prelude::*;
    let step = rd.sample.step;
    let tallies: Vec<(usize, usize, usize)> = w
        .bld
        .par_iter_mut()
        .map(|b| {
            if !b.b.parts.is_empty() || b.b.open {
                return (0, 0, 0);
            }
            let Some((g, obs)) = l.ground_of(&b.poly, &rd.sample) else { return (0, 0, 0) };
            let Some(roof) = l.roof(&b.poly, &rd.sample, g, obs) else { return (0, 0, 0) };
            let z = zones(&roof.pts, step, d.step_m);
            let mut by: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
            for (i, r) in z.iter().enumerate() {
                by.entry(*r).or_default().push(i);
            }
            let cell = step * step;
            let mut big: Vec<Vec<usize>> = by.into_values().filter(|v| v.len() as f64 * cell >= d.min_area).collect();
            if big.len() < 2 {
                return (0, 0, 0);
            }
            let median = |v: &[usize]| {
                let mut h: Vec<f64> = v.iter().map(|&i| roof.pts[i][2]).collect();
                roof_lidar::sample::quantile(&mut h, 0.5)
            };
            if big.iter().any(|v| median(v) < d.min_height) {
                return (0, 0, 1);
            }
            big.sort_by(|a, c| median(c).total_cmp(&median(a)));
            big.truncate(d.max_parts);
            // every footprint cell to its nearest zone, spread one ring of cells at a time (level-synchronous BFS)
            let Some(bb) = geo::BoundingRect::bounding_rect(&b.poly) else { return (0, 0, 0) };
            let (x0, y0) = ((bb.min().x / step).floor() * step - step, (bb.min().y / step).floor() * step - step);
            let nx = ((bb.max().x - x0) / step).ceil() as usize + 1;
            let ny = ((bb.max().y - y0) / step).ceil() as usize + 1;
            let mut inside = Mask::empty(nx, ny, x0, y0, step);
            inside.fill(&b.poly, true);
            let total = nx * ny;
            let mut label: Vec<Option<usize>> = vec![None; total];
            let mut seeded: Vec<usize> = Vec::new();
            for (k, v) in big.iter().enumerate() {
                for &i in v {
                    let (a, c) = (((roof.pts[i][0] - x0) / step).floor() as usize, ((roof.pts[i][1] - y0) / step).floor() as usize);
                    if a < nx && c < ny {
                        let idx = c * nx + a;
                        if label[idx].is_none() {
                            seeded.push(idx);
                        }
                        label[idx] = Some(k);
                    }
                }
            }
            let mut queued = vec![false; total];
            let mut cand: Vec<usize> = Vec::new();
            let mut updates: Vec<(usize, usize)> = Vec::new();
            let push_nbrs = |idx: usize, inside: &Mask, label: &[Option<usize>], queued: &mut [bool], cand: &mut Vec<usize>| {
                let (i, j) = (idx % nx, idx / nx);
                for (a, c) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                    if a < nx && c < ny {
                        let ni = c * nx + a;
                        if inside.v[ni] && label[ni].is_none() && !queued[ni] {
                            queued[ni] = true;
                            cand.push(ni);
                        }
                    }
                }
            };
            for &idx in &seeded {
                push_nbrs(idx, &inside, &label, &mut queued, &mut cand);
            }
            while !cand.is_empty() {
                updates.clear();
                for &idx in &cand {
                    let (i, j) = (idx % nx, idx / nx);
                    let near = [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)]
                        .into_iter()
                        .filter(|(a, c)| *a < nx && *c < ny)
                        .find_map(|(a, c)| label[c * nx + a]);
                    if let Some(z) = near {
                        updates.push((idx, z));
                    }
                }
                cand.clear();
                for &(idx, z) in &updates {
                    label[idx] = Some(z);
                }
                for &(idx, _) in &updates {
                    push_nbrs(idx, &inside, &label, &mut queued, &mut cand);
                }
            }
            let k = bd.class.get(&b.b.class).unwrap_or(&bd.class["other"]).clone();
            let mut placed = gx::empty();
            let mut parts = vec![];
            for z in 0..big.len() {
                let mut m = Mask::empty(nx, ny, x0, y0, step);
                for c in 0..total {
                    m.v[c] = label[c] == Some(z);
                }
                // grown by a cell so the clip keeps the true walls; higher zones first keep the overlap
                let shape = gx::clean(gx::minus(&gx::inter(&geo::Buffer::buffer(&m.polys(d.simplify), step), &b.poly), &placed));
                if shape.unsigned_area() < d.min_area {
                    continue;
                }
                placed = gx::union_all(&[placed, shape.clone()]);
                let read = l.ground_of(&shape, &rd.sample).and_then(|(g, obs)| l.roof(&shape, &rd.sample, g, obs)).and_then(|r| roof_lidar::read(&l, &shape, &r, &rd, &roof_def).ok());
                let top = median(&big[z]);
                let (mut roof, mut rise, dir, top) = match &read {
                    Some(r) => (r.m.shape.clone(), r.m.rise, Some(r.m.dir), r.m.top.unwrap_or(top + r.m.rise / 2.0)),
                    None => ("flat".to_string(), 0.0, None, top),
                };
                let sloped = map::claims::matches(Some(&roof), &roof_def.sloped);
                if sloped && rise <= roof_def.min_rise {
                    roof = "flat".to_string();
                    rise = 0.0;
                }
                let roof_material = crate::roof::inherit_material(&roof_def, &b.b.class, &roof, &b.b.roof_material).unwrap_or_else(|| b.b.roof_material.clone());
                let (_, axis, _, _) = gx::obb(&shape).unwrap_or((P { x: 0.0, y: 0.0 }, P { x: 1.0, y: 0.0 }, 0.0, 0.0));
                let roof_dir = dir.map(|g| [g.to_radians().sin(), g.to_radians().cos()]).unwrap_or([axis.x, axis.y]);
                let eave = b.b.base + (top - rise).max(0.0);
                let mut inferred = vec!["footprint: a height zone in the lidar (roof_parts)".to_string()];
                if read.is_none() {
                    inferred.push("roof".into());
                }
                parts.push(Part {
                    rings: gx::rings_of(&shape),
                    base: b.b.base,
                    eave,
                    ridge: b.b.base + top,
                    levels: ((eave - b.b.base - k.plinth) / k.floor_height).round().max(1.0),
                    roof,
                    roof_dir,
                    roof_material,
                    roof_colour: b.b.roof_colour.clone(),
                    wall_material: b.b.wall_material.clone(),
                    wall_colour: b.b.wall_colour.clone(),
                    source: "lidar".into(),
                    inferred,
                });
            }
            if parts.len() >= 2 {
                let np = parts.len();
                b.b.parts = parts;
                (1, np, 0)
            } else {
                (0, 0, 0)
            }
        })
        .collect();
    let (mut parted, mut n_parts, mut grounded) = (0, 0, 0);
    for (p, np, g) in tallies {
        parted += p;
        n_parts += np;
        grounded += g;
    }
    w.ledger.infer("buildings parted at height steps in the lidar", parted);
    w.ledger.infer("building parts from lidar height zones", n_parts);
    w.ledger.observe("footprints with a zone on the ground in the lidar (not parted)", grounded);
    Ok(())
}
