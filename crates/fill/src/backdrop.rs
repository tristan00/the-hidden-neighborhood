use crate::Ctx;
use anyhow::Result;
use map::gx::{self, P};
use map::land::{FarBuilding, FarTree, Horizon};
use std::collections::BTreeMap;

const EARTH_CURVE: f64 = 1.0 / (2.0 * 6_371_000.0);

fn horizon_z(h: &Horizon, edge_reach: f64, p: [f64; 2]) -> Option<f64> {
    let far_lim = h.rings.get(3).copied().unwrap_or(edge_reach * 4.5).min(1800.0);
    let dist = p[0].hypot(p[1]);
    if dist <= edge_reach + 16.0 || dist >= far_lim || h.rings.is_empty() || h.bins == 0 {
        return None;
    }
    let ang = p[1].atan2(p[0]).rem_euclid(std::f64::consts::TAU);
    let bin_f = ang / std::f64::consts::TAU * h.bins as f64;
    let b0 = (bin_f.floor() as usize) % h.bins;
    let b1 = (b0 + 1) % h.bins;
    let bt = bin_f.fract();
    let ring_at = |ri: usize| -> f64 {
        let z = h.node(ri, b0)[2] * (1.0 - bt) + h.node(ri, b1)[2] * bt;
        z - h.rings[ri] * h.rings[ri] * EARTH_CURVE
    };
    if dist <= h.rings[0] {
        let [nx, ny, _] = h.node(0, b0);
        let s = edge_reach / nx.abs().max(ny.abs()).max(f64::EPSILON);
        let r_edge = (nx * s).hypot(ny * s).max(edge_reach);
        let t = ((dist - r_edge) / (h.rings[0] - r_edge).max(1.0)).clamp(0.0, 1.0);
        return Some(ring_at(0) * t);
    }
    let mut r_idx = 0usize;
    while r_idx + 1 < h.rings.len() && h.rings[r_idx + 1] < dist {
        r_idx += 1;
    }
    let z0 = ring_at(r_idx);
    if r_idx + 1 < h.rings.len() {
        let z1 = ring_at(r_idx + 1);
        let rt = ((dist - h.rings[r_idx]) / (h.rings[r_idx + 1] - h.rings[r_idx]).max(1.0)).clamp(0.0, 1.0);
        Some(z0 * (1.0 - rt) + z1 * rt)
    } else {
        Some(z0)
    }
}

fn terrain_z(back: &map::land::Backdrop, h: &Horizon, edge_reach: f64, p: [f64; 2]) -> Option<f64> {
    if p[0].abs().max(p[1].abs()) <= edge_reach {
        back.terrain.as_ref().map(|t| t.at(p)).or(Some(0.0))
    } else {
        horizon_z(h, edge_reach, p)
    }
}

fn terrain_slope(back: &map::land::Backdrop, h: &Horizon, edge_reach: f64, p: [f64; 2]) -> Option<f64> {
    let d = 12.0;
    let z0 = terrain_z(back, h, edge_reach, p)?;
    let zx0 = terrain_z(back, h, edge_reach, [p[0] - d, p[1]])?;
    let zx1 = terrain_z(back, h, edge_reach, [p[0] + d, p[1]])?;
    let zy0 = terrain_z(back, h, edge_reach, [p[0], p[1] - d])?;
    let zy1 = terrain_z(back, h, edge_reach, [p[0], p[1] + d])?;
    let grad = ((zx1 - zx0) / (2.0 * d)).hypot((zy1 - zy0) / (2.0 * d));
    let relief = [zx0, zx1, zy0, zy1].into_iter().map(|z| (z - z0).abs()).fold(0.0, f64::max) / d;
    Some(grad.max(relief))
}

fn detail_boxes(buildings: &[map::schema::Building], pad: f64) -> Vec<[f64; 4]> {
    buildings
        .iter()
        .filter_map(|b| {
            let r = b.rings.first()?;
            if r.is_empty() {
                return None;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            for q in r {
                x0 = x0.min(q[0]);
                y0 = y0.min(q[1]);
                x1 = x1.max(q[0]);
                y1 = y1.max(q[1]);
            }
            Some([x0 - pad, y0 - pad, x1 + pad, y1 + pad])
        })
        .collect()
}

fn cull_overlapping_buildings(back: &mut map::land::Backdrop, buildings: &[map::schema::Building], half: f64) -> usize {
    use geo::{Area, BooleanOps, BoundingRect, Intersects};
    let duplicates = back.covered_buildings(buildings, half);
    let details: Vec<_> = buildings
        .iter()
        .filter_map(|b| {
            let shape = gx::poly_of(&b.rings);
            let bounds = shape.bounding_rect()?;
            let area = shape.unsigned_area();
            (area > 0.0).then_some((bounds, shape, area))
        })
        .collect();
    let mut keep = Vec::with_capacity(back.buildings.len());
    for (fb, dup) in back.buildings.iter().zip(duplicates) {
        if dup {
            keep.push(false);
            continue;
        }
        let fp = gx::poly_of(&fb.rings);
        let Some(bounds) = fp.bounding_rect() else {
            keep.push(false);
            continue;
        };
        let area = fp.unsigned_area();
        if area <= 0.0 {
            keep.push(false);
            continue;
        }
        let overlaps = details.iter().any(|(bb, shape, d_area)| {
            if !bb.intersects(&bounds) {
                return false;
            }
            let inter = fp.intersection(shape).unsigned_area();
            inter >= 0.25 * area || inter >= 0.50 * *d_area || (fb.inferred && inter > 0.0)
        });
        keep.push(!overlaps);
    }
    let removed = keep.iter().filter(|&&k| !k).count();
    if removed > 0 {
        let mut it = keep.into_iter();
        back.buildings.retain(|_| it.next().unwrap_or(false));
    }
    removed
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let mut bld_hs: Vec<f64> = c.map.buildings.iter().map(|b| b.ridge).filter(|h| *h > 0.0).collect();
    let place_h = map::median(&mut bld_hs).unwrap_or(6.0);

    let mut by_class: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut ctx_by_class: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut all_w = vec![];
    for s in &c.map.streets {
        let w = s.half[0] + s.half[1];
        if (2.0..=60.0).contains(&w) {
            if s.context {
                ctx_by_class.entry(s.class.clone()).or_default().push(w);
            } else {
                by_class.entry(s.class.clone()).or_default().push(w);
            }
            all_w.push(w);
        }
    }
    let mut all_w = all_w;
    let overall_w = map::median(&mut all_w).unwrap_or(6.5);
    let mut class_w: BTreeMap<String, f64> = ctx_by_class.into_iter().filter_map(|(k, mut v)| Some((k, map::median(&mut v)?))).collect();
    for (k, mut v) in by_class {
        if let Some(m) = map::median(&mut v) {
            class_w.insert(k, m);
        }
    }
    let sw = map::street::StreetWidths::load().ok();

    let mut water_levels: Vec<f64> = c.map.water.iter().filter(|w| w.level.is_finite()).map(|w| w.level).collect();
    let water_level = map::median(&mut water_levels);

    let Some(back) = c.map.backdrop.as_mut() else {
        return Ok(());
    };
    let mut filled_b = 0usize;
    for b in &mut back.buildings {
        if !b.height.is_finite() || b.height <= 0.0 {
            b.height = place_h;
            b.inferred = true;
            filled_b += 1;
        }
    }
    let area_roads = c.area.and_then(|a| a.backdrop.as_ref()).map(|bk| &bk.roads);
    let mut filled_r = 0usize;
    let mut r_site = 0usize;
    let mut r_prior = 0usize;
    let mut r_def = 0usize;
    for (i, r) in back.roads.iter_mut().enumerate() {
        if !r.width.is_finite() || r.width <= 0.0 {
            let raw_cls = area_roads.and_then(|rs| rs.get(i)).map(|ar| ar.class.as_str()).unwrap_or("");
            let cls = if raw_cls.ends_with("_link") { "link" } else { raw_cls };
            if let Some(&w) = class_w.get(cls).or_else(|| class_w.get(raw_cls)) {
                r.width = w;
                r_site += 1;
            } else if !cls.is_empty() {
                if let Some(sw) = sw.as_ref() {
                    r.width = sw.half_and_verge(cls, None, None).0 * 2.0;
                    r_prior += 1;
                } else {
                    r.width = overall_w;
                    r_def += 1;
                }
            } else {
                r.width = overall_w;
                r_def += 1;
            }
            filled_r += 1;
        }
    }
    crate::signals::record_provenance(c.ledger, "backdrop", "road_width", crate::signals::Tier::SiteObservedDist, r_site);
    crate::signals::record_provenance(c.ledger, "backdrop", "road_width", crate::signals::Tier::FabricPrior, r_prior);
    crate::signals::record_provenance(c.ledger, "backdrop", "road_width", crate::signals::Tier::GlobalDefault, r_def);

    let mut synth_b = 0usize;
    let mut synth_t = 0usize;
    if let Some(h) = back.horizon.clone() {
        let edge_reach = if back.terrain.is_some() { back.reach } else { c.map.meta.half_size };
        let has_trees = !back.trees.is_empty();
        let has_blds = !back.buildings.is_empty();
        if (has_trees || has_blds) && !h.rings.is_empty() && h.bins > 0 {
            let far_lim = h.rings.get(3).copied().unwrap_or(edge_reach * 4.5).min(1800.0);
            let step = 48.0;
            let n = ((far_lim * 2.0) / step).ceil() as isize;
            let near_road = |p: [f64; 2]| -> bool {
                back.roads.iter().any(|rd| {
                    let clear = rd.width * 0.5 + 18.0;
                    rd.line.windows(2).any(|w| gx::seg_dist(P { x: p[0], y: p[1] }, P { x: w[0][0], y: w[0][1] }, P { x: w[1][0], y: w[1][1] }) <= clear)
                })
            };
            let mut bld_boxes = detail_boxes(&c.map.buildings, 8.0);
            for b in &back.buildings {
                if let Some(r) = b.rings.first() {
                    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                    for q in r {
                        x0 = x0.min(q[0]);
                        y0 = y0.min(q[1]);
                        x1 = x1.max(q[0]);
                        y1 = y1.max(q[1]);
                    }
                    bld_boxes.push([x0 - 12.0, y0 - 12.0, x1 + 12.0, y1 + 12.0]);
                }
            }
            let near_detail_road = |p: [f64; 2]| -> bool {
                c.map.streets.iter().any(|st| {
                    !st.context && !st.bridge && st.line.windows(2).any(|w| {
                        let clear = st.half[0].max(st.half[1]) + 10.0;
                        gx::seg_dist(P { x: p[0], y: p[1] }, P { x: w[0][0], y: w[0][1] }, P { x: w[1][0], y: w[1][1] }) <= clear
                    })
                })
            };
            for j in -n / 2..=n / 2 {
                for i in -n / 2..=n / 2 {
                    let cx = i as f64 * step;
                    let cy = j as f64 * step;
                    if cx.abs() <= edge_reach + 10.0 && cy.abs() <= edge_reach + 10.0 {
                        continue;
                    }
                    if near_road([cx, cy]) || near_detail_road([cx, cy]) || bld_boxes.iter().any(|bb| cx >= bb[0] && cx <= bb[2] && cy >= bb[1] && cy <= bb[3]) {
                        continue;
                    }
                    let Some(z0) = horizon_z(&h, edge_reach, [cx, cy]) else { continue };
                    let dist = cx.hypot(cy);
                    if water_level.is_some_and(|wl| z0 + dist * dist * EARTH_CURVE < wl - 0.5) {
                        continue;
                    }
                    let hash = ((cx * 12.9898 + cy * 78.233).sin() * 43758.5453).fract().abs();
                    let n1 = (cx * 0.00085 + cy * 0.00115).sin() * 0.5 + 0.5;
                    let patch = ((cx * 0.011 + 1.1).sin() * (cy * 0.0095 - 0.6).cos()) * 0.5 + 0.5;
                    let flat_enough = terrain_slope(back, &h, edge_reach, [cx, cy]).is_some_and(|sl| sl <= 0.16);
                    if has_blds && flat_enough && dist < edge_reach + 960.0 && hash < if dist < edge_reach + 420.0 { 0.36 } else if dist < edge_reach + 720.0 { 0.22 } else { 0.10 } {
                        let w = 7.5 + (hash * 11.0) % 4.0;
                        let d_box = 6.5 + (hash * 17.0) % 3.5;
                        let ht = 4.2 + (hash * 7.0) % 3.2;
                        let (hx, hy) = (w * 0.5, d_box * 0.5);
                        let ring = vec![[cx - hx, cy - hy], [cx + hx, cy - hy], [cx + hx, cy + hy], [cx - hx, cy + hy], [cx - hx, cy - hy]];
                        back.buildings.push(FarBuilding {
                            rings: vec![ring],
                            height: gx::round_pt(P { x: ht, y: 0.0 })[0],
                            inferred: true,
                        });
                        synth_b += 1;
                    } else if has_trees && n1 < 0.72 && patch > 0.22 && hash < 0.72 {
                        let clusters = 2 + ((hash * 10.0) as usize % 2);
                        for ci in 0..clusters {
                            let ang = hash * std::f64::consts::TAU + ci as f64 * 2.1;
                            let off = 4.0 + ci as f64 * 5.0;
                            let tx = cx + ang.cos() * off;
                            let ty = cy + ang.sin() * off;
                            if horizon_z(&h, edge_reach, [tx, ty]).is_none() {
                                continue;
                            }
                            let r = 4.5 + ((hash * (ci as f64 + 2.3)).fract()) * 3.0;
                            let ht = 6.5 + patch * 5.0 + ci as f64 * 1.2;
                            back.trees.push(FarTree {
                                p: gx::round_pt(P { x: tx, y: ty }),
                                height: gx::round_pt(P { x: ht, y: 0.0 })[0],
                                crown: gx::round_pt(P { x: 2.0 * r, y: 0.0 })[0],
                            });
                            synth_t += 1;
                        }
                    }
                }
            }
        }
    }
    let removed = cull_overlapping_buildings(back, &c.map.buildings, c.map.meta.half_size);
    if removed > 0 {
        c.ledger.infer("skyline footprints already represented by detailed buildings (fill/backdrop)", removed);
    }
    if filled_b > 0 {
        c.ledger.infer("backdrop buildings given the place's median height (fill/backdrop)", filled_b);
    }
    if filled_r > 0 {
        c.ledger.infer("backdrop road widths inferred by street class (fill/backdrop)", filled_r);
    }
    if synth_b + synth_t > 0 {
        c.ledger.infer("synthetic horizon massing buildings added (fill/backdrop)", synth_b);
        c.ledger.infer("synthetic horizon trees added (fill/backdrop)", synth_t);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::land::Backdrop;
    use map::ledger::Ledger;
    use map::schema::{Building, Map, Meta};

    #[test]
    fn skips_steep_mountain_slopes_and_culls_overlaps() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let bins = 16usize;
        let rings = vec![120.0, 260.0, 520.0, 900.0];
        let mut z = Vec::with_capacity(rings.len() * bins);
        for (ri, &r) in rings.iter().enumerate() {
            for b in 0..bins {
                let ang = std::f64::consts::TAU * b as f64 / bins as f64;
                let elev = if ang.cos() > 0.0 { (r - 100.0) * 0.45 * (ri + 1) as f64 } else { 2.0 };
                z.push(elev as f32);
            }
        }
        let sq = |x0: f64, y0: f64, w: f64| vec![vec![[x0, y0], [x0 + w, y0], [x0 + w, y0 + w], [x0, y0 + w], [x0, y0]]];
        let mut map = Map {
            meta: Meta { half_size: 100.0, ..Meta::default() },
            buildings: vec![Building {
                id: 1,
                rings: sq(10.0, 10.0, 12.0),
                ridge: 8.0,
                ..Default::default()
            }],
            backdrop: Some(Backdrop {
                reach: 100.0,
                buildings: vec![
                    FarBuilding { rings: sq(11.0, 11.0, 16.0), height: 6.0, inferred: false },
                    FarBuilding { rings: sq(-220.0, 10.0, 10.0), height: 6.0, inferred: false },
                ],
                horizon: Some(Horizon { rings, bins, z, filled: vec![] }),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut map, area: None, ledger: &mut ledger, country: None };
        run(&mut ctx).unwrap();
        let bk = map.backdrop.as_ref().unwrap();
        assert!(bk.buildings.iter().any(|b| b.rings[0][0][0] < -200.0));
        assert!(!bk.buildings.iter().any(|b| b.rings[0][0][0] > 0.0 && b.rings[0][0][0] < 30.0));
        assert!(
            bk.buildings.iter().filter(|b| b.inferred).all(|b| b.rings[0][0][0] <= 100.0),
            "steep mountain slope should receive zero synthetic backdrop houses"
        );
    }

    #[test]
    fn fills_backdrop_road_widths_from_site_class_and_defaults_with_provenance() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let area = map::area::ObservedArea {
            backdrop: Some(map::area::ObservedBackdrop {
                reach: 100.0,
                roads: vec![
                    map::area::ObservedFarRoad { line: vec![[-150.0, 120.0], [150.0, 120.0]], width: None, class: "residential".into(), source: "osm".into() },
                    map::area::ObservedFarRoad { line: vec![[-150.0, 140.0], [150.0, 140.0]], width: None, class: "secondary".into(), source: "osm".into() },
                    map::area::ObservedFarRoad { line: vec![[-150.0, 160.0], [150.0, 160.0]], width: Some(18.0), class: "primary".into(), source: "osm".into() },
                ],
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut m = area.to_unfilled_map();
        m.streets.push(map::schema::Street { class: "residential".into(), half: [3.5, 3.5], ..Default::default() });
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: Some(&area), ledger: &mut ledger, country: None };
        run(&mut ctx).unwrap();
        let roads = &m.backdrop.as_ref().unwrap().roads;
        assert_eq!(roads[0].width, 7.0);
        assert_eq!(roads[1].width, 13.0);
        assert_eq!(roads[2].width, 18.0);
        let prov = ledger.output.get("fill_provenance").unwrap();
        assert!(prov["by_layer"]["backdrop"]["metrics"]["road_width"]["site_observed_dist"].as_u64() == Some(1));
        assert!(prov["by_layer"]["backdrop"]["metrics"]["road_width"]["fabric_prior"].as_u64() == Some(1));
    }
}
