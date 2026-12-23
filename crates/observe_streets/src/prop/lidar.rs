use super::{at, Def};
use map::area::ObservedProp;
use map::claims::matches;
use map::gx::{self, P};
use map::schema::Wire;
use observe::world::World;
use geo::{Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Lines {
    kinds: Vec<String>,
    buried: String,
    valid: [f64; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drops {
    span: [f64; 2],
    min_height: f64,
    share: f64,
    kind: String,
}

#[derive(Deserialize)]
pub struct Poles {
    raster: String,
    height_band: String,
    low_band: String,
    min_height: f64,
    min_span: f64,
    around: f64,
    tall: f64,
    max_cells: usize,
    top_margin: f64,
    ground_max: f64,
    top_radius: f64,
    #[serde(default)]
    arm_reach: f64,
    apart: f64,
    kinds: Vec<String>,
    kind: String,
    #[serde(default)]
    arm_form: BTreeMap<String, String>,
    #[serde(default)]
    post_top_max: f64,
    #[serde(default)]
    post_top_form: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wires {
    raster: String,
    height_band: String,
    low_band: String,
    thin: f64,
    span: [f64; 2],
    min_height: f64,
    top_margin: f64,
    end_clear: f64,
    share: f64,
    via: f64,
    kind: String,
}

fn along_span(w: &World, d: &Wires, a: P, b: P, lo_h: f64, top: f64) -> Option<(f64, f64)> {
    let r = w.raster(&d.raster)?;
    let (hb, lb) = (r.band(&d.height_band)?, r.band(&d.low_band)?);
    let pm = r.pixel_m();
    let len = gx::dist(a, b);
    let dir = gx::norm(gx::sub(b, a));
    let across = gx::perp(dir);
    let n = ((len - 2.0 * d.end_clear) / pm).floor().max(0.0) as usize;
    if n == 0 {
        return Some((0.0, 0.0));
    }
    let mut hits: Vec<f64> = vec![];
    for k in 0..n {
        let p = gx::add(a, gx::mul(dir, d.end_clear + (k as f64 + 0.5) * pm));
        let seen = [-1.0, 0.0, 1.0].iter().filter_map(|o| {
            let q = gx::add(p, gx::mul(across, o * pm));
            let (h, lo) = (r.at(hb, q)? as f64, r.at(lb, q)? as f64);
            (h >= lo_h && h <= top && lo > 0.0 && h - lo <= d.thin).then_some(h)
        }).fold(None, |m: Option<f64>, h| Some(m.map_or(h, |m| m.max(h))));
        if let Some(h) = seen {
            hits.push(h);
        }
    }
    hits.sort_by(|x, y| x.total_cmp(y));
    Some((hits.len() as f64 / n as f64, hits.get(hits.len() / 2).copied().unwrap_or(0.0)))
}

fn lidar_wires(w: &World, d: &Wires, poles: &[(P, f64)], blds: &geo::MultiPolygon) -> Option<Vec<(P, P, f64)>> {
    w.raster(&d.raster)?.band(&d.low_band)?;
    let mut out = vec![];
    for i in 0..poles.len() {
        for j in i + 1..poles.len() {
            let ((a, ha), (b, hb2)) = (poles[i], poles[j]);
            let len = gx::dist(a, b);
            if len < d.span[0] || len > d.span[1] {
                continue;
            }
            let ab = vec![a, b];
            if poles.iter().enumerate().any(|(k, (q, _))| k != i && k != j && gx::line_dist(*q, &ab) <= d.via && gx::dist(*q, a) > d.via && gx::dist(*q, b) > d.via) {
                continue;
            }
            if geo::Intersects::intersects(blds, &geo::LineString::new(ab.clone())) {
                continue;
            }
            let top = ha.max(hb2) + d.top_margin;
            let (share, h) = along_span(w, d, a, b, d.min_height, top)?;
            if share >= d.share {
                out.push((a, b, h));
            }
        }
    }
    Some(out)
}

fn lidar_poles(w: &World, d: &Poles, blds: &geo::MultiPolygon, excl: &gx::PolyBoxes) -> Option<Vec<(P, f64)>> {
    use rayon::prelude::*;
    let r = w.raster(&d.raster)?;
    let (hb, lb) = (r.band(&d.height_band)?, r.band(&d.low_band)?);
    let pm = r.pixel_m();
    let k = (d.around / pm).ceil() as i64;
    let kt = (d.top_radius / pm).ceil() as i64;
    let (nx, ny) = (r.w as i64, r.h as i64);
    let around_offs: Vec<(i64, i64)> = (-k..=k)
        .flat_map(|dy| (-k..=k).map(move |dx| (dx, dy)))
        .filter(|&(dx, dy)| ((dx * dx + dy * dy) as f64).sqrt() * pm <= d.around)
        .collect();
    let top_offs: Vec<(i64, i64)> = (-kt..=kt)
        .flat_map(|dy| (-kt..=kt).map(move |dx| (dx, dy)))
        .filter(|&(dx, dy)| ((dx * dx + dy * dy) as f64).sqrt() * pm <= d.top_radius)
        .collect();
    let xs: Vec<f64> = (0..r.w).map(|x| r.at_px_x(x as f64)).collect();
    let h = |x: i64, y: i64| if x < 0 || y < 0 || x >= nx || y >= ny { 0.0 } else { r.get(hb, x as usize, y as usize) as f64 };
    let mid = around_offs.len() / 2;
    let mut out: Vec<(P, f64)> = (0..ny)
        .into_par_iter()
        .map_init(
            || Vec::with_capacity(around_offs.len()),
            |around, y| {
                let mut row_out = vec![];
                let py = r.at_px_y(y as f64);
                for x in 0..nx {
                    let v = h(x, y);
                    if v < d.min_height {
                        continue;
                    }
                    let mut tall = 0;
                    around.clear();
                    for &(dx, dy) in &around_offs {
                        let (ux, uy) = (x + dx, y + dy);
                        let u = h(ux, uy);
                        if u >= d.tall && ux >= 0 && uy >= 0 && ux < nx && uy < ny && u - r.get(lb, ux as usize, uy as usize) as f64 >= d.min_span {
                            tall += 1;
                            if tall > d.max_cells {
                                break;
                            }
                        }
                        around.push(u);
                    }
                    if tall > d.max_cells {
                        continue;
                    }
                    let (_, median, _) = around.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
                    if *median > d.ground_max {
                        continue;
                    }
                    let mut top = true;
                    for &(dx, dy) in &top_offs {
                        let (ux, uy) = (x + dx, y + dy);
                        let u = h(ux, uy);
                        let standing = ux >= 0 && uy >= 0 && ux < nx && uy < ny && u - r.get(lb, ux as usize, uy as usize) as f64 >= d.min_span;
                        if !standing && u <= v + d.top_margin && (u > v || (u == v && (dy < 0 || (dy == 0 && dx < 0)))) {
                            top = false;
                            break;
                        }
                    }
                    if !top {
                        continue;
                    }
                    let p = P { x: xs[x as usize], y: py };
                    if w.in_bounds(p) && !blds.contains(&geo::Point(p)) && !excl.contains_pt(p) && !w.area.trees.iter().any(|t| t.crown.is_some_and(|c| gx::dist(P { x: t.p[0], y: t.p[1] }, p) <= c / 2.0)) {
                        row_out.push((p, v));
                    }
                }
                row_out
            },
        )
        .flatten()
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.x.total_cmp(&b.0.x)).then(a.0.y.total_cmp(&b.0.y)));
    let mut kept: Vec<(P, f64)> = vec![];
    for (p, v) in out {
        if kept.iter().all(|(q, _)| gx::dist(*q, p) > d.apart) {
            kept.push((p, v));
        }
    }
    Some(kept)
}

pub fn run(w: &mut World, d: &Def, props: &mut Vec<ObservedProp>, wires: &mut Vec<Wire>) {
    let carriage = w.net.carriage.clone();
    let mut edge = gx::SegIndex::new();
    edge.add_mp(&carriage, 0);
    let mut mapped = 0;
    for kind in &d.lines.kinds {
        for c in w.facts.get(kind) {
            let Some(l) = c.line() else { continue };
            if !geo::LineString::new(l.clone()).intersects(&w.bounds) || matches(c.s("location"), &d.lines.buried) {
                continue;
            }
            let ty = c.s("type").unwrap_or("");
            if let Some(h) = c.f("height").filter(|h| *h >= d.lines.valid[0] && *h <= d.lines.valid[1]) {
                let clipped = geo::BooleanOps::clip(&w.bounds, &geo::MultiLineString::new(vec![geo::LineString::new(l.clone())]), false);
                for piece in clipped.0 {
                    if piece.0.len() < 2 || gx::length(&piece.0) <= gx::gd().eps_len {
                        continue;
                    }
                    wires.push(Wire { kind: if ty.is_empty() { kind.clone() } else { ty.to_string() }, line: gx::line_of(&piece.0), height: h, heights: vec![], source: c.source.clone(), filled_by: String::new() });
                    mapped += 1;
                }
            }
        }
    }
    w.ledger.observe("wires along mapped power and telecom lines", mapped);
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let mut natural_polys: Vec<geo::Polygon> = vec![];
    for wa in &w.area.water {
        natural_polys.extend(gx::poly_of(&wa.rings).0);
    }
    for wd in &w.area.woods {
        natural_polys.extend(gx::poly_of(&wd.rings).0);
    }
    for s in w.area.surfaces.iter().filter(|s| s.kind == "wetland") {
        natural_polys.extend(gx::poly_of(&s.rings).0);
    }
    let bridges = gx::union_all(
        &w.net
            .edges
            .iter()
            .filter(|e| e.bridge && e.hw[0].is_some() && e.hw[1].is_some())
            .map(|e| gx::strip(&e.pts, e.hw[0].unwrap_or(0.0) + 1.0, e.hw[1].unwrap_or(0.0) + 1.0))
            .collect::<Vec<_>>(),
    );
    let mut excl_polys = natural_polys;
    excl_polys.extend(bridges.0);
    let excl = gx::PolyBoxes::from_iter(excl_polys.iter());
    let max_pole_for = |kind: &str| -> f64 {
        match kind {
            "power_tower" => d.height_valid[1],
            "traffic_signal" => 10.0,
            "street_lamp" => 15.0,
            _ => 16.0,
        }
    };
    let mut snapped_out = 0usize;
    let mut new_lidar_idxs: Vec<(usize, P, f64, bool)> = vec![];
    let carriage_boxes = gx::PolyBoxes::of(&carriage);
    let bld_boxes = gx::PolyBoxes::of(&blds);
    let has_arm = |w: &World, p: P, h: f64, dir_to_road: P| -> bool {
        if d.poles.arm_reach <= 0.0 {
            return false;
        }
        let Some(r) = w.raster(&d.poles.raster) else { return false };
        let (Some(hb), Some(lb)) = (r.band(&d.poles.height_band), r.band(&d.poles.low_band)) else { return false };
        let step = r.pixel_m().max(0.4);
        let n = (d.poles.arm_reach / step).floor() as usize;
        let mut hits = 0usize;
        for k in 1..=n {
            let q = gx::add(p, gx::mul(dir_to_road, k as f64 * step));
            let (Some(hv), Some(lv)) = (r.at(hb, q).map(|v| v as f64), r.at(lb, q).map(|v| v as f64)) else { continue };
            if hv >= h - 1.5 && hv <= h + 1.0 && lv > 0.0 && hv - lv <= 1.5 {
                hits += 1;
            }
        }
        hits >= 2
    };
    match lidar_poles(w, &d.poles, &blds, &excl) {
        Some(seen) => {
            let (mut sized, mut added) = (0, 0);
            for (p, h) in seen {
                let reach = d.merge.default;
                if let Some(o) = props.iter_mut().filter(|o| d.poles.kinds.contains(&o.kind) || o.kind == d.poles.kind).min_by(|a, b| gx::dist(at(a), p).total_cmp(&gx::dist(at(b), p))).filter(|o| gx::dist(at(o), p) < reach) {
                    let max_h = max_pole_for(&o.kind);
                    o.height = Some(h.clamp(d.poles.min_height, max_h));
                    sized += 1;
                    continue;
                }
                if h > 24.0 {
                    continue;
                }
                let placed = if carriage_boxes.contains_pt(p) {
                    if let Some((q, dist, _)) = edge.near(p, 1.8) {
                        let out_dir = if dist > 1e-6 { gx::norm(gx::sub(q, p)) } else { P { x: 0.0, y: 0.0 } };
                        let step_out = d.setback.min(1.8 - dist);
                        let moved = gx::add(q, gx::mul(out_dir, step_out));
                        if step_out > 1e-3 && gx::dist(p, moved) <= 1.8 + 1e-6 && w.in_bounds(moved) && !carriage_boxes.contains_pt(moved) && !bld_boxes.contains_pt(moved) {
                            snapped_out += 1;
                            moved
                        } else {
                            p
                        }
                    } else {
                        p
                    }
                } else {
                    p
                };
                let near_road = edge.near(placed, 3.5);
                let arm = near_road.is_some_and(|(q, dist, _)| dist > 1e-6 && has_arm(w, placed, h, gx::norm(gx::sub(q, placed))));
                let clamped = h.clamp(d.poles.min_height, max_pole_for(&d.poles.kind));
                let idx = props.len();
                props.push(ObservedProp { kind: d.poles.kind.clone(), p: gx::round_pt(placed), yaw: None, height: Some(clamped), text: None, source: d.poles.raster.clone(), attrs: BTreeMap::new() });
                new_lidar_idxs.push((idx, placed, clamped, arm));
                added += 1;
            }
            w.ledger.observe("mapped poles given the height the lidar measures", sized);
            w.ledger.observe("poles seen in the lidar that no source maps", added);
            w.ledger.observe("lidar poles snapped out of the carriageway", snapped_out);
        }
        None => w.ledger.gap("poles from lidar", format!("no {} raster with {} and {} here", d.poles.raster, d.poles.height_band, d.poles.low_band)),
    }
    let poles: Vec<(P, f64)> = props.iter().filter_map(|o| (d.poles.kinds.contains(&o.kind) || o.kind == d.poles.kind).then(|| Some((at(o), o.height?))).flatten()).collect();
    match lidar_wires(w, &d.wires, &poles, &blds) {
        Some(seen) => {
            let n = seen.len();
            for (a, b, h) in seen {
                wires.push(Wire { kind: d.wires.kind.clone(), line: gx::line_of(&[a, b]), height: h, heights: vec![h, h], source: d.wires.raster.clone(), filled_by: String::new() });
            }
            w.ledger.observe("wires between poles seen in the lidar", n);
        }
        None => w.ledger.gap("wires from lidar", format!("no {} raster with {} and {} here", d.wires.raster, d.wires.height_band, d.wires.low_band)),
    }
    let carrying: Vec<(P, f64)> = poles.into_iter().filter(|(p, _)| wires.iter().any(|x| x.line.iter().any(|q| gx::dist(P { x: q[0], y: q[1] }, *p) <= d.wires.via))).collect();
    let mut drops = 0;
    for (p, h) in &carrying {
        for b in &w.bld {
            let Some(q) = (match geo::ClosestPoint::closest_point(&b.poly, &geo::Point(*p)) {
                geo::Closest::SinglePoint(q) | geo::Closest::Intersection(q) => Some(q.0),
                geo::Closest::Indeterminate => None,
            }) else { continue };
            let len = gx::dist(*p, q);
            if len < d.drops.span[0] || len > d.drops.span[1] {
                continue;
            }
            if let Some((share, hh)) = along_span(w, &d.wires, *p, q, d.drops.min_height, h + d.wires.top_margin) {
                if share >= d.drops.share {
                    wires.push(Wire { kind: d.drops.kind.clone(), line: gx::line_of(&[*p, q]), height: hh, heights: vec![], source: d.wires.raster.clone(), filled_by: String::new() });
                    drops += 1;
                }
            }
        }
    }
    w.ledger.observe("service drops from a pole to a house seen in the lidar", drops);
    let mut lamps_added = 0usize;
    let mut utils_added = 0usize;
    for (idx, p, h, arm) in new_lidar_idxs {
        let has_wire = wires.iter().any(|x| x.line.iter().any(|q| gx::dist(P { x: q[0], y: q[1] }, p) <= d.wires.via));
        let near_road = edge.near(p, 3.5);
        if let Some((q, _, _)) = near_road {
            props[idx].kind = "street_lamp".into();
            props[idx].yaw = Some(super::bearing(p, q));
            let form = if !arm && d.poles.post_top_max > 0.0 && h <= d.poles.post_top_max && !d.poles.post_top_form.is_empty() {
                d.poles.post_top_form.clone()
            } else {
                d.poles.arm_form.get("street_lamp").cloned().unwrap_or_default()
            };
            if !form.is_empty() {
                props[idx].attrs.insert("form".into(), form);
            }
            lamps_added += 1;
        } else if h >= 14.0 && has_wire {
            props[idx].kind = "utility_pole".into();
            utils_added += 1;
        }
    }
    w.ledger.observe("street lamps classified from roadside lidar poles", lamps_added);
    w.ledger.observe("utility poles classified from lidar poles", utils_added);
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::ByKind;
    use map::ledger::Ledger;
    use map::proj::Proj;
    use map::raster::{Band, Raster};
    use observe::world::Place;

    #[test]
    fn clamps_and_filters_oversized_lidar_poles() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        let (mx, my) = map::proj::merc(0.0, 0.0);
        let (rw, rh) = (40usize, 40usize);
        let mut h_band = vec![0.0f32; rw * rh];
        let mut l_band = vec![0.0f32; rw * rh];
        h_band[10 * rw + 10] = 19.5;
        l_band[10 * rw + 10] = 0.0;
        h_band[30 * rw + 30] = 30.1;
        l_band[30 * rw + 30] = 0.0;
        w.rasters.push(Raster {
            source: "lidar".into(),
            bands: vec!["height".into(), "low".into()],
            w: rw,
            h: rh,
            data: vec![Band::F32(h_band), Band::F32(l_band)],
            merc: [mx - 20.0, my - 20.0, mx + 20.0, my + 20.0],
            proj: Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        });
        let d: Def = w.def("prop").unwrap();
        let mut props = vec![];
        let mut wires = vec![];
        run(&mut w, &d, &mut props, &mut wires);
        assert_eq!(props.len(), 1);
        assert!(props[0].height.unwrap() <= 16.0);
    }

    #[test]
    fn roadside_lidar_pole_becomes_street_lamp_and_snaps_off_carriageway() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        w.net.carriage = gx::mp(gx::rect_poly(-20.0, -3.0, 20.0, 3.0));
        let (mx, my) = map::proj::merc(0.0, 0.0);
        let (rw, rh) = (40usize, 40usize);
        let mut h_band = vec![0.0f32; rw * rh];
        let mut l_band = vec![0.0f32; rw * rh];
        let px_in_road = 20usize;
        let py_in_road = 18usize;
        h_band[py_in_road * rw + px_in_road] = 5.5;
        l_band[py_in_road * rw + px_in_road] = 0.0;
        let px_curb = 30usize;
        let py_curb = 15usize;
        h_band[py_curb * rw + px_curb] = 8.0;
        l_band[py_curb * rw + px_curb] = 0.0;
        w.rasters.push(Raster {
            source: "lidar".into(),
            bands: vec!["height".into(), "low".into()],
            w: rw,
            h: rh,
            data: vec![Band::F32(h_band), Band::F32(l_band)],
            merc: [mx - 20.0, my - 20.0, mx + 20.0, my + 20.0],
            proj: Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        });
        let d: Def = w.def("prop").unwrap();
        let mut props = vec![];
        let mut wires = vec![];
        run(&mut w, &d, &mut props, &mut wires);
        assert_eq!(props.len(), 2);
        let c_boxes = gx::PolyBoxes::of(&w.net.carriage);
        for p in &props {
            assert_eq!(p.kind, "street_lamp");
            assert!(!c_boxes.contains_pt(at(p)), "lamp landed inside carriageway: {:?}", p.p);
            assert!(p.yaw.is_some());
        }
        assert!(props.iter().any(|p| p.attrs.get("form").map(String::as_str) == Some("post_top")));
        assert!(props.iter().any(|p| p.attrs.get("form").map(String::as_str) == Some("column_arm")));
    }

    #[test]
    fn roadside_and_median_poles_preserve_street_lamps_and_only_tall_wired_non_road_becomes_utility() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        w.net.carriage = gx::mp(gx::rect_poly(-20.0, -4.0, 20.0, 4.0));
        let (mx, my) = map::proj::merc(0.0, 0.0);
        let (rw, rh) = (40usize, 40usize);
        let mut h_band = vec![0.0f32; rw * rh];
        let l_band = vec![0.0f32; rw * rh];
        h_band[15 * rw + 10] = 8.5;
        h_band[20 * rw + 20] = 6.0;
        h_band[17 * rw + 30] = 5.5;
        h_band[15 * rw + 35] = 12.0;
        h_band[5 * rw + 10] = 15.0;
        w.rasters.push(Raster {
            source: "lidar".into(),
            bands: vec!["height".into(), "low".into()],
            w: rw,
            h: rh,
            data: vec![Band::F32(h_band), Band::F32(l_band)],
            merc: [mx - 20.0, my - 20.0, mx + 20.0, my + 20.0],
            proj: Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        });
        let d: Def = w.def("prop").unwrap();
        let mut props = vec![];
        let mut wires = vec![
            Wire { kind: "line".into(), line: vec![[-12.0, 4.5], [0.0, 4.5]], height: 8.5, heights: vec![8.5, 8.5], source: "lidar".into(), filled_by: String::new() },
            Wire { kind: "line".into(), line: vec![[-9.5, 14.5], [-7.0, 14.5]], height: 15.0, heights: vec![15.0, 15.0], source: "lidar".into(), filled_by: String::new() },
        ];
        run(&mut w, &d, &mut props, &mut wires);
        assert_eq!(props.len(), 5);
        let lamp_wire = props.iter().find(|p| p.p[0] < -5.0 && p.p[1] < 10.0).unwrap();
        assert_eq!(lamp_wire.kind, "street_lamp");
        let median_pole = props.iter().find(|p| p.p[0].abs() < 2.0).unwrap();
        assert_eq!(median_pole.kind, "pole");
        let snapped = props.iter().find(|p| p.p[0] > 8.0 && p.p[0] < 12.0).unwrap();
        assert_eq!(snapped.kind, "street_lamp");
        assert!(gx::dist(at(snapped), P { x: 10.5, y: 2.5 }) <= 1.81);
        let cobra_lamp = props.iter().find(|p| p.p[0] > 14.0).unwrap();
        assert_eq!(cobra_lamp.kind, "street_lamp");
        let tall_utility = props.iter().find(|p| p.p[1] > 12.0).unwrap();
        assert_eq!(tall_utility.kind, "utility_pole");
    }
}
