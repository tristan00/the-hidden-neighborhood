
use crate::build::Projection;
use crate::lidar::Grids;
use crate::osm::{LatLon, Osm, OsmWay, Tags};
use crate::scene::Vec2;

const MIN_ROOF_M2: f32 = 14.0;
const COVER_SLACK_M: f32 = 1.2;

fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    let mut c = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
        j = i;
    }
    c
}

fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}

fn home_width(region: &str) -> f32 {
    match region {
        "uk_ireland" => 7.2,
        r if r.starts_with("europe") => 6.5,
        _ => 0.0,
    }
}

pub fn add_roof_homes(osm: &mut Osm, g: &Grids, proj: &Projection, region: &str, veg: Option<&[bool]>) {
    let size = proj.size as f32;
    let to_local = |ll: &LatLon| {
        let (x, y) = proj.project(*ll);
        Vec2::new(x as f32, y as f32)
    };
    let is_building = |t: &Tags| t.get("building").is_some_and(|v| v != "no");
    let mut mapped: Vec<Vec<Vec2>> = Vec::new();
    for w in osm.ways.iter().filter(|w| is_building(&w.tags) && w.geom.len() >= 3) {
        mapped.push(w.geom.iter().map(to_local).collect());
    }
    for r in osm.relations.iter().filter(|r| is_building(&r.tags)) {
        for o in r.outers.iter().filter(|o| o.len() >= 3) {
            mapped.push(o.iter().map(to_local).collect());
        }
    }
    let vehicle = ["motorway", "trunk", "primary", "secondary", "tertiary", "unclassified", "residential", "living_street", "service"];
    let roads: Vec<Vec<Vec2>> = osm
        .ways
        .iter()
        .filter(|w| w.tags.get("highway").is_some_and(|h| vehicle.contains(&h.as_str())) && w.geom.len() >= 2)
        .map(|w| w.geom.iter().map(to_local).collect())
        .collect();

    let (w, h, cell) = (g.w, g.h, g.cell);
    let n = w * h;
    let mut covered = vec![false; n];
    for poly in &mapped {
        let (mut lo, mut hi) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
        for p in poly {
            lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        let i0 = (((lo.x - COVER_SLACK_M - g.ox) / cell).floor().max(0.0)) as usize;
        let j0 = (((lo.y - COVER_SLACK_M - g.oy) / cell).floor().max(0.0)) as usize;
        let i1 = ((((hi.x + COVER_SLACK_M - g.ox) / cell).ceil()) as usize).min(w);
        let j1 = ((((hi.y + COVER_SLACK_M - g.oy) / cell).ceil()) as usize).min(h);
        for j in j0..j1 {
            for i in i0..i1 {
                let c = j * w + i;
                if covered[c] {
                    continue;
                }
                let p = g.centre(c);
                covered[c] = inside(p, poly) || (0..poly.len()).any(|k| dist_seg(p, poly[k], poly[(k + 1) % poly.len()]) < COVER_SLACK_M);
            }
        }
    }
    let rail = |t: &crate::osm::Tags| t.get("railway").is_some_and(|v| matches!(v.as_str(), "rail" | "light_rail" | "tram" | "narrow_gauge" | "subway" | "siding" | "yard"));
    let tracks: Vec<Vec<Vec2>> = osm.ways.iter().filter(|w| rail(&w.tags)).map(|w| w.geom.iter().map(to_local).collect()).collect();
    let rail_land: Vec<Vec<Vec2>> = osm.ways.iter().filter(|w| w.tags.get("landuse").is_some_and(|v| v == "railway") && w.geom.len() >= 4).map(|w| w.geom.iter().map(to_local).collect()).collect();
    if !tracks.is_empty() || !rail_land.is_empty() {
        for c in 0..covered.len() {
            if covered[c] {
                continue;
            }
            let p = g.centre(c);
            covered[c] = tracks.iter().any(|t| t.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 4.0)) || rail_land.iter().any(|r| inside(p, r));
        }
    }
    let roof: Vec<bool> = (0..n).map(|c| g.building[c] && g.ndsm[c] > 2.2 && !veg.is_some_and(|v| v[c])).collect();
    let mut label = vec![u32::MAX; n];
    let mut next_id = osm.ways.iter().map(|w| w.id).min().unwrap_or(0).min(0) - 1_000_000;
    for start in 0..n {
        if !roof[start] || label[start] != u32::MAX {
            continue;
        }
        let id = start as u32;
        let mut cells = vec![start];
        label[start] = id;
        let mut k = 0;
        while k < cells.len() {
            let c = cells[k];
            k += 1;
            let (i, j) = (c % w, c / w);
            let mut push = |cc: usize| {
                if roof[cc] && label[cc] == u32::MAX {
                    label[cc] = id;
                    cells.push(cc);
                }
            };
            if i > 0 {
                push(c - 1);
            }
            if i + 1 < w {
                push(c + 1);
            }
            if j > 0 {
                push(c - w);
            }
            if j + 1 < h {
                push(c + w);
            }
        }
        let cov = cells.iter().filter(|&&c| covered[c]).count();
        if cov * 4 > cells.len() {
            continue;
        }
        let free: Vec<Vec2> = cells.iter().filter(|&&c| !covered[c]).map(|&c| g.centre(c)).collect();
        for part in split_joined(&free, cell) {
            for (poly, garage) in homes_of(&part, cell, &roads, region, &|p| g.ndsm_at(p.x, p.y).unwrap_or(0.0)) {
                let c = poly.iter().fold(Vec2::new(0.0, 0.0), |a, p| Vec2::new(a.x + p.x / 4.0, a.y + p.y / 4.0));
                if c.x < 0.0 || c.y < 0.0 || c.x > size || c.y > size {
                    continue;
                }
                let area = rect_area(&poly);
                let mut tags = Tags::new();
                if area < MIN_ROOF_M2 * 0.85 || g.raster && raster_roof_support(g, &poly) < 0.7 {
                    continue;
                }
                let kind = if garage { "garage" } else { "yes" };
                tags.insert("building".into(), kind.into());
                tags.insert("source".into(), "LiDAR roof".into());
                let mut geom: Vec<LatLon> = poly.iter().map(|p| proj.unproject(p.x as f64, p.y as f64)).collect();
                geom.push(geom[0]);
                osm.ways.push(OsmWay { id: next_id, tags, geom });
                next_id -= 1;
            }
        }
    }
}

fn raster_roof_support(g: &Grids, poly: &[Vec2]) -> f32 {
    let stride = (1.0 / g.cell).ceil().max(1.0) as usize;
    let mut pts: Vec<(f32, f32, f32)> = g.cells_in(poly, Vec2::new(0.0, 0.0)).into_iter().filter_map(|c| {
        let p = g.centre(c);
        ((c % g.w).is_multiple_of(stride) && (c / g.w).is_multiple_of(stride) && g.dsm[c].is_finite()
            && (0..poly.len()).all(|i| dist_seg(p, poly[i], poly[(i + 1) % poly.len()]) >= 0.6))
            .then_some((p.x, p.y, g.dsm[c]))
    }).collect();
    if pts.len() < 9 {
        return 0.0;
    }
    let step = pts.len().div_ceil(256);
    pts = pts.into_iter().step_by(step).collect();
    let total = pts.len();
    let mut state = 0x5eed_u64;
    for _ in 0..3 {
        if pts.len() < 4.max(total / 8) {
            break;
        }
        let mut best = Vec::new();
        for _ in 0..128 {
            let mut pick = || {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                pts[(state >> 32) as usize % pts.len()]
            };
            let (a, b, c) = (pick(), pick(), pick());
            let (dx, dy, dz, ex, ey, ez) = (b.0 - a.0, b.1 - a.1, b.2 - a.2, c.0 - a.0, c.1 - a.1, c.2 - a.2);
            let det = dx * ey - dy * ex;
            if det.abs() < 2.0 {
                continue;
            }
            let (sx, sy) = ((dz * ey - dy * ez) / det, (dx * ez - dz * ex) / det);
            if sx.hypot(sy) > 3.0 {
                continue;
            }
            let inliers: Vec<usize> = pts.iter().enumerate().filter(|(_, p)| (p.2 - a.2 - sx * (p.0 - a.0) - sy * (p.1 - a.1)).abs() <= 0.25).map(|(i, _)| i).collect();
            if inliers.len() > best.len() {
                best = inliers;
            }
        }
        if best.len() < 4.max(total / 8) {
            break;
        }
        for i in best.into_iter().rev() {
            pts.remove(i);
        }
    }
    (total - pts.len()) as f32 / total as f32
}

fn rect_area(p: &[Vec2]) -> f32 {
    let (a, b, c) = (p[0], p[1], p[2]);
    (b.x - a.x).hypot(b.y - a.y) * (c.x - b.x).hypot(c.y - b.y)
}

fn split_joined(pts: &[Vec2], cell: f32) -> Vec<Vec<Vec2>> {
    if pts.len() as f32 * cell * cell < MIN_ROOF_M2 {
        return Vec::new();
    }
    let (mut lo_x, mut lo_y) = (f32::MAX, f32::MAX);
    for p in pts {
        lo_x = lo_x.min(p.x);
        lo_y = lo_y.min(p.y);
    }
    let ij = |p: &Vec2| (((p.x - lo_x) / cell).round() as i64, ((p.y - lo_y) / cell).round() as i64);
    let set: std::collections::BTreeSet<(i64, i64)> = pts.iter().map(ij).collect();
    let r = (1.0 / cell).round() as i64;
    let core: Vec<(i64, i64)> = set
        .iter()
        .copied()
        .filter(|&(i, j)| (-r..=r).all(|d| set.contains(&(i + d, j)) && set.contains(&(i, j + d))))
        .collect();
    let core_set: std::collections::BTreeSet<(i64, i64)> = core.iter().copied().collect();
    let mut lab: std::collections::BTreeMap<(i64, i64), usize> = std::collections::BTreeMap::new();
    let mut sizes = Vec::new();
    for &s in &core {
        if lab.contains_key(&s) {
            continue;
        }
        let id = sizes.len();
        let mut stack = vec![s];
        lab.insert(s, id);
        let mut k = 0;
        while let Some((i, j)) = stack.pop() {
            k += 1;
            for q in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                if core_set.contains(&q) && !lab.contains_key(&q) {
                    lab.insert(q, id);
                    stack.push(q);
                }
            }
        }
        sizes.push(k);
    }
    let big: Vec<usize> = (0..sizes.len()).filter(|&i| sizes[i] as f32 * cell * cell >= 10.0).collect();
    if big.len() < 2 {
        return vec![pts.to_vec()];
    }
    let mut owner: std::collections::BTreeMap<(i64, i64), usize> = std::collections::BTreeMap::new();
    let mut queue = std::collections::VecDeque::new();
    for (&c, &id) in &lab {
        if let Some(k) = big.iter().position(|&b| b == id) {
            owner.insert(c, k);
            queue.push_back(c);
        }
    }
    while let Some((i, j)) = queue.pop_front() {
        let k = owner[&(i, j)];
        for q in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
            if set.contains(&q) && !owner.contains_key(&q) {
                owner.insert(q, k);
                queue.push_back(q);
            }
        }
    }
    let mut parts = vec![Vec::new(); big.len()];
    for p in pts {
        if let Some(&k) = owner.get(&ij(p)) {
            parts[k].push(*p);
        }
    }
    parts.retain(|p| p.len() as f32 * cell * cell >= MIN_ROOF_M2);
    parts
}

fn homes_of(pts: &[Vec2], cell: f32, roads: &[Vec<Vec2>], region: &str, height: &dyn Fn(Vec2) -> f32) -> Vec<(Vec<Vec2>, bool)> {
    if pts.len() < 4 {
        return Vec::new();
    }
    let k = pts.len() as f32;
    let ctr = pts.iter().fold(Vec2::new(0.0, 0.0), |a, p| Vec2::new(a.x + p.x / k, a.y + p.y / k));
    let q = |v: &[f32], f: f32| v[((v.len() - 1) as f32 * f).round() as usize];
    let frame = |ang: f32| {
        let (ux, uy) = (ang.cos(), ang.sin());
        pts.iter().map(move |p| ((p.x - ctr.x) * ux + (p.y - ctr.y) * uy, -(p.x - ctr.x) * uy + (p.y - ctr.y) * ux))
    };
    let mut best = (0.0f32, f32::MAX);
    for d in 0..45 {
        let a = (d as f32 * 2.0).to_radians();
        let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for (u, v) in frame(a) {
            lo = (lo.0.min(u), lo.1.min(v));
            hi = (hi.0.max(u), hi.1.max(v));
        }
        let ar = (hi.0 - lo.0) * (hi.1 - lo.1);
        if ar < best.1 {
            best = (a, ar);
        }
    }
    let mut street: Option<(f32, f32)> = None;
    for r in roads {
        for s in r.windows(2) {
            let d = dist_seg(ctr, s[0], s[1]);
            if d < 45.0 && street.is_none_or(|(bd, _)| d < bd) {
                street = Some((d, (s[1].y - s[0].y).atan2(s[1].x - s[0].x)));
            }
        }
    }
    let quarter = std::f32::consts::FRAC_PI_2;
    let mut ang = best.0;
    let mut squared = false;
    if let Some((_, sa)) = street {
        let sa = sa.rem_euclid(quarter * 2.0);
        let diff = (sa - best.0).rem_euclid(quarter);
        if diff.min(quarter - diff) < 20f32.to_radians() {
            ang = sa;
            squared = true;
        }
    }
    let uv: Vec<(f32, f32)> = frame(ang).collect();
    let (mut us, mut vs): (Vec<f32>, Vec<f32>) = uv.iter().copied().unzip();
    us.sort_by(f32::total_cmp);
    vs.sort_by(f32::total_cmp);
    let (len_u, len_v) = (q(&us, 0.98) - q(&us, 0.02), q(&vs, 0.98) - q(&vs, 0.02));
    let elongated = len_u.max(len_v) >= 1.6 * len_u.min(len_v);
    let along_u = if elongated || !squared { len_u >= len_v } else { true };
    let (ux, uy) = (ang.cos(), ang.sin());
    let at = |a: f32, d: f32| {
        let (u, v) = if along_u { (a, d) } else { (d, a) };
        Vec2::new(ctr.x + u * ux - v * uy, ctr.y + u * uy + v * ux)
    };
    let ad: Vec<(f32, f32, f32)> = uv.iter().zip(pts).map(|(&(u, v), p)| if along_u { (u, v, height(*p)) } else { (v, u, height(*p)) }).collect();
    let mut hs: Vec<f32> = ad.iter().map(|x| x.2).collect();
    hs.sort_by(f32::total_cmp);
    let top = q(&hs, 0.85);
    let a_min = ad.iter().map(|x| x.0).fold(f32::MAX, f32::min);
    let a_max = ad.iter().map(|x| x.0).fold(f32::MIN, f32::max);
    let (depth, front) = (if along_u { len_v } else { len_u }, a_max - a_min + cell);
    let nb = ((a_max - a_min) / cell).round() as usize + 1;
    let bin = |a: f32| (((a - a_min) / cell).round() as usize).min(nb - 1);
    let mut sections: Vec<(usize, usize, bool)> = Vec::new();
    if (depth <= 20.0 || (depth <= 27.0 && front >= 1.8 * depth)) && front >= 8.0 {
        let mut count = vec![0u32; nb];
        let mut bh: Vec<Vec<f32>> = vec![Vec::new(); nb];
        for &(a, _, hh) in &ad {
            count[bin(a)] += 1;
            bh[bin(a)].push(hh);
        }
        let mut cs = count.clone();
        cs.sort();
        let full = cs[(cs.len() - 1) * 9 / 10].max(1);
        let low = (top * 0.6).min(4.0);
        let mut class: Vec<u8> = (0..nb)
            .map(|i| {
                if count[i] == 0 {
                    return 0;
                }
                let mut v = bh[i].clone();
                v.sort_by(f32::total_cmp);
                if q(&v, 0.9) >= low && count[i] * 5 >= full {
                    2
                } else {
                    1
                }
            })
            .collect();
        let min_bins = (1.0 / cell).round() as usize;
        let mut i = 0;
        while i < nb {
            let mut j = i;
            while j + 1 < nb && class[j + 1] == class[i] {
                j += 1;
            }
            if j - i + 1 < min_bins && i > 0 {
                let c = class[i - 1];
                class[i..=j].iter_mut().for_each(|x| *x = c);
            }
            i = j + 1;
        }
        let mut i = 0;
        while i < nb {
            let mut j = i;
            while j + 1 < nb && class[j + 1] == class[i] {
                j += 1;
            }
            match class[i] {
                2 => sections.push((i, j, false)),
                1 => sections.push((i, j, true)),
                _ => {}
            }
            i = j + 1;
        }
        if !sections.iter().any(|s| !s.2) {
            sections = vec![(0, nb - 1, false)];
        }
    } else {
        sections.push((0, nb - 1, false));
    }
    let unit = home_width(region);
    let mut out = Vec::new();
    for (b0, b1, garage) in sections {
        let (a0, a1) = (a_min + b0 as f32 * cell - cell * 0.5, a_min + b1 as f32 * cell + cell * 0.5);
        let mut ds: Vec<f32> = ad.iter().filter(|x| (b0..=b1).contains(&bin(x.0))).map(|x| x.1).collect();
        if ds.len() < 4 {
            continue;
        }
        ds.sort_by(f32::total_cmp);
        let (d0, d1) = (q(&ds, 0.02) - cell * 0.5, q(&ds, 0.98) + cell * 0.5);
        let (w, dep) = (a1 - a0, d1 - d0);
        if w * dep < MIN_ROOF_M2 * if garage { 0.85 } else { 1.0 } || w < 2.2 {
            continue;
        }
        let row = dep <= 20.0 || (dep <= 27.0 && w >= 1.8 * dep);
        let n = if garage {
            1
        } else if unit > 0.0 && row && w >= 1.55 * unit {
            (w / unit).round().max(2.0) as usize
        } else if unit == 0.0 && dep <= 12.0 && w >= 22.0 {
            (w / 6.5).round() as usize
        } else {
            1
        };
        for i in 0..n {
            let (t0, t1) = (a0 + w * i as f32 / n as f32, a0 + w * (i + 1) as f32 / n as f32);
            let (mut e0, mut e1) = (d0, d1);
            if n > 1 {
                let mut hd: Vec<f32> = ad.iter().filter(|x| x.0 >= t0 && x.0 < t1).map(|x| x.1).collect();
                if hd.len() >= 8 {
                    hd.sort_by(f32::total_cmp);
                    (e0, e1) = (q(&hd, 0.03) - cell * 0.5, q(&hd, 0.97) + cell * 0.5);
                }
            }
            out.push((vec![at(t0, e0), at(t1, e0), at(t1, e1), at(t0, e1)], garage));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lidar::{class, Cloud, Point, CELL};

    fn grid(top: impl Fn(f32, f32) -> f32) -> (Grids, Vec<Vec2>) {
        let poly = vec![Vec2::new(8.0, 8.0), Vec2::new(24.0, 8.0), Vec2::new(24.0, 24.0), Vec2::new(8.0, 24.0)];
        let mut points = Vec::new();
        for y in 0..64 {
            for x in 0..64 {
                let (x, y) = ((x as f32 + 0.5) * CELL, (y as f32 + 0.5) * CELL);
                points.push(Point { x, y, z: 100.0, class: class::GROUND, ret: 1, nret: 1 });
                points.push(Point { x, y, z: 100.0 + if inside(Vec2::new(x, y), &poly) { top(x - 16.0, y - 16.0) } else { 0.0 }, class: class::UNCLASSIFIED, ret: 1, nret: 1 });
            }
        }
        let mut g = Grids::new(&Cloud { raw_points: points.len() as u64, points, size: 32.0, work_unit: String::new(), year: 2022, date: String::new(), raster: true });
        for c in 0..g.building.len() {
            g.building[c] = inside(g.centre(c), &poly);
        }
        (g, poly)
    }

    #[test]
    fn raster_candidates_keep_flat_sloped_gabled_hipped_and_tall_roofs() {
        for kind in 0..5 {
            let (g, p) = grid(|x, y| match kind {
                0 => 6.0,
                1 => 7.0 + 0.4 * x + 0.2 * y,
                2 => 8.0 - 0.4 * x.abs(),
                3 => 9.0 - 0.4 * x.abs().max(y.abs()),
                _ => 35.0 + 0.2 * x,
            });
            assert!(raster_roof_support(&g, &p) >= 0.7, "roof {kind}");
        }
    }

    #[test]
    fn raster_candidates_reject_rounded_and_noisy_canopies() {
        for noisy in [false, true] {
            let (g, p) = grid(|x, y| 22.0 - 0.13 * (x * x + y * y) + if noisy { (x * 2.7 + y * 1.9).sin() * 1.8 } else { 0.0 });
            assert!(raster_roof_support(&g, &p) < 0.7, "noisy={noisy}");
            let mut osm = Osm::default();
            add_roof_homes(&mut osm, &g, &Projection::with_size(51.0, 0.0, 32.0), "na_east", None);
            assert!(osm.ways.is_empty());
        }
    }

    #[test]
    fn mapped_footprints_survive_canopy_overlap() {
        let (g, p) = grid(|x, y| 22.0 - 0.13 * (x * x + y * y));
        let proj = Projection::with_size(51.0, 0.0, 32.0);
        let geom: Vec<_> = p.iter().map(|p| proj.unproject(p.x as f64, p.y as f64)).collect();
        let mut osm = Osm { ways: vec![OsmWay { id: 7, tags: [("building".into(), "house".into())].into(), geom: geom.clone() }], ..Osm::default() };
        add_roof_homes(&mut osm, &g, &proj, "na_east", None);
        assert_eq!(osm.ways.len(), 1);
        assert_eq!(osm.ways[0].id, 7);
        assert_eq!(osm.ways[0].geom, geom);
    }

    #[test]
    fn raster_support_threshold_comparison() {
        let names = ["flat", "sloped", "gable", "hip", "tall", "joined_gables", "stepped", "small", "rounded_canopy", "noisy_canopy"];
        let mut samples = Vec::new();
        for (kind, name) in names.iter().enumerate() {
            let (g, mut p) = grid(|x, y| match kind {
                0 | 7 => 6.0,
                1 => 7.0 + 0.4 * x + 0.2 * y,
                2 => 8.0 - 0.4 * x.abs(),
                3 => 9.0 - 0.4 * x.abs().max(y.abs()),
                4 => 35.0 + 0.2 * x,
                5 => if x < 0.0 { 8.0 - 0.35 * (y + 3.0).abs() } else { 10.0 - 0.45 * (y - 2.0).abs() },
                6 => if x < 0.0 { 6.0 } else { 9.0 },
                _ => 22.0 - 0.13 * (x * x + y * y) + if kind == 9 { (x * 2.7 + y * 1.9).sin() * 1.8 } else { 0.0 },
            });
            if kind == 7 {
                p = vec![Vec2::new(13.0, 14.5), Vec2::new(19.0, 14.5), Vec2::new(19.0, 17.5), Vec2::new(13.0, 17.5)];
            }
            let support = raster_roof_support(&g, &p);
            println!("{name}: support={support:.3}");
            samples.push((kind < 8, support));
        }
        for threshold in [0.6, 0.7, 0.8] {
            let tp = samples.iter().filter(|(roof, s)| *roof && *s >= threshold).count();
            let fp = samples.iter().filter(|(roof, s)| !roof && *s >= threshold).count();
            println!("threshold={threshold:.2}: TP={tp}/8 FP={fp}/2");
            assert!(tp >= 6 && fp == 0);
        }
    }
}
