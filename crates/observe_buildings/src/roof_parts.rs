use crate::roof_lidar::{self, sample::Lidar};
use map::grid::Mask;
use map::gx::{self};
use map::area::ObservedPart;
use observe::world::World;
use anyhow::Result;
use geo::Area;
use serde::Deserialize;

fn default_min_density() -> f64 {
    4.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    step_m: f64,
    min_area: f64,
    min_height: f64,
    simplify: f64,
    max_parts: usize,
    #[serde(default = "default_min_density")]
    min_density: f64,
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
    let l = match Lidar::of(w, &rd.lidar) {
        Ok(l) => l,
        Err(why) => {
            w.ledger.gap("building parts from lidar height zones", why);
            return Ok(());
        }
    };
    let lidar_r = w.raster(&rd.lidar.raster).cloned();
    let density_band = lidar_r.as_ref().and_then(|r| r.band("density"));
    let raster_density_ok = lidar_r.as_ref().is_some_and(|r| {
        let pm = r.pixel_m();
        pm > 0.0 && (pm <= 1.05 || (1.0 / (pm * pm)) >= d.min_density - 0.1)
    });
    if !raster_density_ok && density_band.is_none() {
        w.ledger.gap("building parts from lidar height zones", "lidar density below 4 pts/m^2");
        return Ok(());
    }
    use rayon::prelude::*;
    let step = rd.sample.step;
    let tallies: Vec<(usize, usize)> = w
        .bld
        .par_iter_mut()
        .map(|b| {
            if !b.b.parts.is_empty() || b.b.open {
                return (0, 0);
            }
            if let (Some(r), Some(db)) = (lidar_r.as_ref(), density_band) {
                let mut ds: Vec<f64> = roof_lidar::sample::grid(&b.poly, step)
                    .into_iter()
                    .filter_map(|p| r.at(db, p).map(|v| v as f64))
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .collect();
                if !ds.is_empty() && map::quantile(&mut ds, 0.5).unwrap_or(f64::NAN) < d.min_density {
                    return (0, 0);
                }
            }
            let Some((g, obs)) = l.ground_of(&b.poly, &rd.sample) else { return (0, 0) };
            let Some(roof) = l.roof(&b.poly, &rd.sample, g, obs) else { return (0, 0) };
            let z = zones(&roof.pts, step, d.step_m);
            let mut by: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
            for (i, r) in z.iter().enumerate() {
                by.entry(*r).or_default().push(i);
            }
            let cell = step * step;
            let median = |v: &[usize]| {
                let mut h: Vec<f64> = v.iter().map(|&i| roof.pts[i][2]).collect();
                map::quantile(&mut h, 0.5).unwrap_or(f64::NAN)
            };
            let mut big: Vec<Vec<usize>> = by
                .into_values()
                .filter(|v| v.len() as f64 * cell >= d.min_area && median(v) >= d.min_height)
                .collect();
            if big.len() < 2 {
                return (0, 0);
            }
            big.sort_by(|a, c| median(c).total_cmp(&median(a)));
            big.truncate(d.max_parts);
            let Some(bb) = geo::BoundingRect::bounding_rect(&b.poly) else { return (0, 0) };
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
            let mut placed = gx::empty();
            let mut parts: Vec<ObservedPart> = vec![];
            for z in 0..big.len() {
                let mut m = Mask::empty(nx, ny, x0, y0, step);
                for c in 0..total {
                    m.v[c] = label[c] == Some(z);
                }
                let shape = gx::clean(gx::minus(&gx::inter(&geo::Buffer::buffer(&m.polys(d.simplify), step), &b.poly), &placed));
                if shape.unsigned_area() < d.min_area {
                    continue;
                }
                placed = gx::union_all(&[placed, shape.clone()]);
                let read = l.ground_of(&shape, &rd.sample).and_then(|(g, obs)| l.roof(&shape, &rd.sample, g, obs)).and_then(|r| roof_lidar::read(&l, &shape, &r, &rd, &roof_def).ok());
                let top = median(&big[z]);
                let base_v = b.b.base.unwrap_or(0.0);
                let mut attr_sources = std::collections::BTreeMap::new();
                attr_sources.insert("eave".into(), "lidar".into());
                attr_sources.insert("ridge".into(), "lidar".into());
                let (roof, eave_v, ridge_v, roof_dir) = match &read {
                    Some(r) => {
                        let mut sh = r.m.shape.clone();
                        let mut rise = r.m.rise;
                        let sloped = map::claims::matches(Some(&sh), &roof_def.sloped);
                        if sloped && rise <= roof_def.min_rise {
                            sh = "flat".to_string();
                            rise = 0.0;
                        }
                        let tv = r.m.top.unwrap_or(top + rise / 2.0);
                        let ev = base_v + (tv - rise).max(0.0);
                        let g = r.m.dir.to_radians();
                        attr_sources.insert("roof".into(), "lidar".into());
                        attr_sources.insert("roof_dir".into(), "lidar".into());
                        (Some(sh), ev, base_v + tv, Some([g.sin(), g.cos()]))
                    }
                    None => (None, base_v + top, base_v + top, None),
                };
                parts.push(ObservedPart {
                    rings: gx::rings_of(&shape),
                    base: b.b.base,
                    eave: Some(eave_v),
                    ridge: Some(ridge_v),
                    levels: None,
                    roof,
                    roof_dir,
                    roof_material: b.b.roof_material.clone(),
                    roof_colour: b.b.roof_colour,
                    wall_material: b.b.wall_material.clone(),
                    wall_colour: b.b.wall_colour,
                    source: "lidar".into(),
                    attr_sources,
                });
            }
            if parts.len() >= 2 {
                let np = parts.len();
                b.b.parts = parts;
                b.b.attr_sources.insert("parts".into(), "lidar".into());
                (1, np)
            } else {
                (0, 0)
            }
        })
        .collect();
    let (mut parted, mut n_parts) = (0, 0);
    for (p, np) in tallies {
        parted += p;
        n_parts += np;
    }
    w.ledger.infer("buildings parted at height steps in the lidar", parted);
    w.ledger.infer("building parts from lidar height zones", n_parts);
    Ok(())
}
