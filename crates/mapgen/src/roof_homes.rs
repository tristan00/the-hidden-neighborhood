//! Buildings from LiDAR roofs where no map source has them. OSM and Overture both miss whole streets in places (outer
//! London's 1930s semis: Harrow has `landuse=residential` and nothing else), but the elevation survey sees every roof.
//! A roof the survey shows that no footprint covers becomes a building: squared to its street (or to its own shape
//! where no street is near), and a long block in a place of semis and terraces split into one home per house width.

use crate::build::Projection;
use crate::lidar::Grids;
use crate::osm::{LatLon, Osm, OsmWay, Tags};
use sim::map::Vec2;

/// What [`add_roof_homes`] added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoofHomesReport {
    /// Roof blocks found that no footprint covers.
    pub blocks: usize,
    /// Buildings added (a block of semis or a terrace gives several).
    pub buildings: usize,
}

/// Smallest roof taken (m²): below it is a van, a shed roof the planarity test caught, or noise.
const MIN_ROOF_M2: f32 = 14.0;
/// A roof cell within this of a mapped footprint belongs to it (registration slack between the survey and the map).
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

/// Width of one home along the street when a long roof block is a pair of semis or a terrace, by region (0: blocks
/// are not split by width, as in North America where a long roof is one house or a garage wing).
fn home_width(region: &str) -> f32 {
    match region {
        "uk_ireland" => 7.2,
        r if r.starts_with("europe") => 6.5,
        _ => 0.0,
    }
}

/// Add to `osm` a building for every roof block in `g` that no OSM (or Overture) building covers. `region` picks the
/// home width a block is split by. Returns what was added.
pub fn add_roof_homes(osm: &mut Osm, g: &Grids, proj: &Projection, region: &str, veg: Option<&[bool]>) -> RoofHomesReport {
    let mut rep = RoofHomesReport::default();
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
    // Cells a mapped footprint covers (with slack).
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
    // A flat-topped block on a railway is rolling stock (wagons on a siding: Duesseldorf's Eller yard gave six 27 m2
    // "garages" 10 m apart), not a building: no roof home within 4 m of a track or on railway land.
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
    // On a raster surface model a smooth tree crown reads as roof: cells the photo shows as plants are not roof.
    let roof: Vec<bool> = (0..n).map(|c| g.building[c] && g.ndsm[c] > 2.2 && !veg.is_some_and(|v| v[c])).collect();
    // Roof blocks: 4-connected components.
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
        // A block mostly under a mapped building is that building (its overhang, a wing the outline trims).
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
                if area < MIN_ROOF_M2 * 0.85 {
                    continue;
                }
                let kind = if garage { "garage" } else { "yes" };
                tags.insert("building".into(), kind.into());
                tags.insert("source".into(), "LiDAR roof".into());
                let mut geom: Vec<LatLon> = poly.iter().map(|p| proj.unproject(p.x as f64, p.y as f64)).collect();
                geom.push(geom[0]);
                osm.ways.push(OsmWay { id: next_id, tags, geom });
                next_id -= 1;
                rep.buildings += 1;
            }
            rep.blocks += 1;
        }
    }
    rep
}

fn rect_area(p: &[Vec2]) -> f32 {
    let (a, b, c) = (p[0], p[1], p[2]);
    (b.x - a.x).hypot(b.y - a.y) * (c.x - b.x).hypot(c.y - b.y)
}

/// Two roofs the survey joined (touching gutters, a carport between): eroding by a metre separates them; each part
/// keeps the cells nearest it. One part if the block does not come apart.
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
    // Components of the core.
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
    // Grow the big parts back over the block (breadth first), so each cell joins the part it is nearest.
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

/// The buildings a roof block's cells make, each a rectangle and whether it is a garage. The block is squared to the
/// nearest street when its shape agrees (within 20 degrees), else to its own tightest fit. A row no deeper than a house
/// is cut along the street where its roof drops to a garage or link roof or stops: the full-height stretches are
/// houses, the low ones garages, each with its own depth. A house stretch in a place of semis and terraces at least one
/// and a half home widths long is split into homes of equal width. Extents are trimmed of the stray 2% each side.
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
    // Tightest fit: the angle (0..90) whose bounding box is smallest.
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
    // The nearest street's direction.
    let mut street: Option<(f32, f32)> = None; // (distance, angle)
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
    // A row (half again as long as it is deep) runs along its street; a single house or pair fronts the nearest street
    // when squared to it; else the longer side is the front. (a, d): along the front, into the depth.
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
    // Sections along the front: (first bin, last bin, garage).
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
        // 0 empty, 1 low (a garage or link roof: its highest part under 4 m and well under the block's), 2 full height
        // (a hipped end still reaches the eave).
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
        // Runs shorter than a metre take their neighbour's class.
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
        // A block with no full-height stretch (all one low roof) is one building.
        if !sections.iter().any(|s| !s.2) {
            sections = vec![(0, nb - 1, false)];
        }
    } else {
        sections.push((0, nb - 1, false));
    }
    let unit = home_width(region);
    let mut out = Vec::new();
    if std::env::var("MAPGEN_DEBUG_ROOFS").is_ok() && front * depth > 250.0 {
        eprintln!("roofs: block at ({:.0},{:.0}) front {front:.1} depth {depth:.1} squared {squared} along_u {along_u} top {top:.1} sections {:?}", ctr.x, ctr.y, sections);
    }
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
        // Rows run 9 m deep plus rear extensions and outriggers: up to 20 m, or 27 m on a long row.
        let row = dep <= 20.0 || (dep <= 27.0 && w >= 1.8 * dep);
        let n = if garage {
            1
        } else if unit > 0.0 && row && w >= 1.55 * unit {
            (w / unit).round().max(2.0) as usize
        } else if unit == 0.0 && dep <= 12.0 && w >= 22.0 {
            // North America: a long, shallow roof is a row of townhouses.
            (w / 6.5).round() as usize
        } else {
            1
        };
        for i in 0..n {
            let (t0, t1) = (a0 + w * i as f32 / n as f32, a0 + w * (i + 1) as f32 / n as f32);
            // Each home its own depth (a staggered row, one with an extension).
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

    fn block(x0: f32, y0: f32, wx: f32, wy: f32, cell: f32) -> Vec<Vec2> {
        let mut v = Vec::new();
        let (nx, ny) = ((wx / cell) as i32, (wy / cell) as i32);
        for i in 0..nx {
            for j in 0..ny {
                v.push(Vec2::new(x0 + (i as f32 + 0.5) * cell, y0 + (j as f32 + 0.5) * cell));
            }
        }
        v
    }

    #[test]
    fn a_pair_of_semis_along_a_british_street_is_two_homes() {
        let pts = block(10.0, 10.0, 15.0, 9.0, 0.5);
        let road = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(60.0, 0.0)]];
        let homes = homes_of(&pts, 0.5, &road, "uk_ireland", &|_| 7.0);
        assert_eq!(homes.len(), 2);
        for (h, _) in &homes {
            let a = rect_area(h);
            assert!((a - 67.5).abs() < 6.0, "{a}");
        }
    }

    #[test]
    fn a_row_of_semis_joined_by_low_garages_comes_apart() {
        // Three pairs of semis (15 m by 9 m, 7 m high) joined by 3 m garages 2.6 m high and 6 m deep.
        let mut pts = Vec::new();
        for k in 0..3 {
            let x = 10.0 + k as f32 * 18.0;
            pts.extend(block(x, 10.0, 15.0, 9.0, 0.5));
            if k < 2 {
                pts.extend(block(x + 15.0, 10.0, 3.0, 6.0, 0.5));
            }
        }
        let road = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(90.0, 0.0)]];
        let h = |p: Vec2| if (p.x - 10.0).rem_euclid(18.0) > 15.0 { 2.6 } else { 7.0 };
        let homes = homes_of(&pts, 0.5, &road, "uk_ireland", &h);
        assert_eq!(homes.iter().filter(|x| !x.1).count(), 6, "{:?}", homes.iter().map(|x| (rect_area(&x.0), x.1)).collect::<Vec<_>>());
        assert_eq!(homes.iter().filter(|x| x.1).count(), 2);
    }

    #[test]
    fn hipped_ends_are_not_garages() {
        // A pair of semis under one hipped roof: eave 5 m at the ends rising to an 8 m ridge 4 m in.
        let pts = block(10.0, 10.0, 15.0, 9.0, 0.5);
        let road = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(60.0, 0.0)]];
        let h = |p: Vec2| 5.0 + 3.0 * ((p.x - 10.0).min(25.0 - p.x) / 4.0).min(1.0);
        let homes = homes_of(&pts, 0.5, &road, "uk_ireland", &h);
        assert!(homes.iter().all(|x| !x.1), "{:?}", homes.iter().map(|x| (rect_area(&x.0), x.1)).collect::<Vec<_>>());
        assert_eq!(homes.len(), 2);
    }

    #[test]
    fn a_row_along_a_side_street_is_cut_along_that_street() {
        // A row of three pairs running north, beside a street running north, near the end of a street running east.
        let mut pts = Vec::new();
        for k in 0..3 {
            pts.extend(block(10.0, 10.0 + k as f32 * 15.5, 9.0, 15.0, 0.5));
        }
        let roads = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(0.0, 80.0)], vec![Vec2::new(0.0, 5.0), Vec2::new(60.0, 5.0)]];
        let homes = homes_of(&pts, 0.5, &roads, "uk_ireland", &|_| 7.0);
        assert!(homes.len() >= 6, "{}", homes.len());
    }

    #[test]
    fn a_detached_american_house_stays_one() {
        let pts = block(10.0, 10.0, 15.0, 11.0, 0.5);
        let road = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(60.0, 0.0)]];
        assert_eq!(homes_of(&pts, 0.5, &road, "na_east", &|_| 7.0).len(), 1);
    }

    #[test]
    fn two_roofs_joined_by_a_strip_come_apart() {
        let mut pts = block(0.0, 0.0, 8.0, 8.0, 0.5);
        pts.extend(block(8.0, 3.5, 2.0, 1.0, 0.5));
        pts.extend(block(10.0, 0.0, 8.0, 8.0, 0.5));
        assert_eq!(split_joined(&pts, 0.5).len(), 2);
    }

    #[test]
    fn a_tilted_block_is_squared_to_its_street() {
        let a = 30f32.to_radians();
        let pts: Vec<Vec2> = block(-7.5, -4.5, 15.0, 9.0, 0.5).iter().map(|p| Vec2::new(50.0 + p.x * a.cos() - p.y * a.sin(), 50.0 + p.x * a.sin() + p.y * a.cos())).collect();
        let road = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(100.0 * a.cos(), 100.0 * a.sin())]];
        let homes = homes_of(&pts, 0.5, &road, "uk_ireland", &|_| 7.0);
        assert_eq!(homes.len(), 2);
        let (p, q) = (homes[0].0[0], homes[0].0[1]);
        let ang = (q.y - p.y).atan2(q.x - p.x).rem_euclid(std::f32::consts::PI);
        assert!((ang - a).abs() < 0.03, "{ang}");
    }
}
