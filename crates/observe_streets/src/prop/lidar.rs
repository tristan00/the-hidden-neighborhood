use super::{at, bearing, Def};
use map::claims::matches;
use map::gx::{self, P};
use map::schema::{Prop, Wire};
use observe::world::World;
use geo::{Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lines {
    kinds: Vec<String>,
    buried: String,
    height: BTreeMap<String, f64>,
    default: f64,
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
#[serde(deny_unknown_fields)]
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
    arm_reach: f64,
    top_radius: f64,
    apart: f64,
    kinds: Vec<String>,
    kind: String,
    arm_form: BTreeMap<String, String>,
    post_top_kinds: Vec<String>,
    post_top_max: f64,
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

fn lidar_poles(w: &World, d: &Poles, blds: &geo::MultiPolygon) -> Option<Vec<(P, f64)>> {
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
                    if w.in_bounds(p) && !blds.contains(&geo::Point(p)) && !w.map.trees.iter().any(|t| gx::dist(P { x: t.p[0], y: t.p[1] }, p) <= t.crown / 2.0) {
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

pub fn run(w: &mut World, d: &Def, props: &mut Vec<Prop>, wires: &mut Vec<Wire>) {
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
            let h = c.f("height").filter(|h| *h >= d.lines.valid[0] && *h <= d.lines.valid[1]).unwrap_or_else(|| *d.lines.height.get(ty).unwrap_or(&d.lines.default));
            wires.push(Wire { kind: if ty.is_empty() { kind.clone() } else { ty.to_string() }, line: gx::line_of(l), height: h, source: c.source.clone(), filled_by: String::new() });
            mapped += 1;
        }
    }
    w.ledger.observe("wires along mapped power and telecom lines", mapped);
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    match lidar_poles(w, &d.poles, &blds) {
        Some(seen) => {
            let (mut sized, mut added, mut armed, mut over) = (0, 0, 0, 0);
            for (top, h) in seen {
                let mut p = top;
                let mut arm = None;
                if carriage.contains(&geo::Point(top)) {
                    match edge.near(top, d.poles.arm_reach) {
                        Some((q, _, _)) => {
                            p = gx::add(q, gx::mul(gx::norm(gx::sub(q, top)), d.setback));
                            if blds.contains(&geo::Point(p)) {
                                over += 1;
                                continue;
                            }
                            arm = Some(gx::dist(p, top));
                            armed += 1;
                        }
                        None => {
                            over += 1;
                            continue;
                        }
                    }
                }
                let reach = d.merge.default.max(arm.unwrap_or(0.0));
                if let Some(o) = props.iter_mut().filter(|o| d.poles.kinds.contains(&o.kind)).min_by(|a, b| gx::dist(at(a), p).total_cmp(&gx::dist(at(b), p))).filter(|o| gx::dist(at(o), p) < reach) {
                    o.height = h;
                    if let (Some(len), Some(form)) = (arm, d.poles.arm_form.get(&o.kind)) {
                        o.attrs.insert("arm".into(), format!("{len:.1}"));
                        o.yaw = bearing(at(o), top);
                        if !o.attrs.contains_key("form") {
                            o.attrs.insert("form".into(), form.clone());
                            o.attrs.insert("form_from".into(), "lidar".into());
                        }
                    }
                    sized += 1;
                    continue;
                }
                let yaw = match arm {
                    Some(_) => bearing(p, top),
                    None => edge.near(p, d.face_reach).map(|(q, _, _)| bearing(p, q)).unwrap_or(0.0),
                };
                let mut attrs = BTreeMap::new();
                if let Some(len) = arm {
                    attrs.insert("arm".to_string(), format!("{len:.1}"));
                }
                props.push(Prop { kind: d.poles.kind.clone(), p: gx::round_pt(p), yaw, height: h, text: String::new(), source: d.poles.raster.clone(), inferred: false, attrs, filled_by: String::new() });
                added += 1;
            }
            w.ledger.infer("lidar pole tops over the road: shaft set at the kerb, the arm's length kept", armed);
            w.ledger.observe("lidar tall points over the road with no room for a shaft at the kerb (left out)", over);
            w.ledger.observe("mapped poles given the height the lidar measures", sized);
            w.ledger.observe("poles seen in the lidar that no source maps", added);
        }
        None => w.ledger.gap("poles from lidar", format!("no {} raster with {} and {} here", d.poles.raster, d.poles.height_band, d.poles.low_band)),
    }
    let mut post_top = 0;
    for o in props.iter_mut().filter(|o| d.poles.post_top_kinds.contains(&o.kind) && !o.attrs.contains_key("form")) {
        if o.height <= d.poles.post_top_max {
            o.attrs.insert("form".into(), d.poles.post_top_form.clone());
            o.attrs.insert("form_from".into(), "height".into());
            post_top += 1;
        }
    }
    w.ledger.infer("lamps read as post-top by their height (no tag or arm says)", post_top);
    let poles: Vec<(P, f64)> = props.iter().filter(|o| d.poles.kinds.contains(&o.kind) || o.kind == d.poles.kind).map(|o| (at(o), o.height)).collect();
    match lidar_wires(w, &d.wires, &poles, &blds) {
        Some(seen) => {
            let n = seen.len();
            for (a, b, h) in seen {
                wires.push(Wire { kind: d.wires.kind.clone(), line: gx::line_of(&[a, b]), height: h, source: d.wires.raster.clone(), filled_by: String::new() });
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
                    wires.push(Wire { kind: d.drops.kind.clone(), line: gx::line_of(&[*p, q]), height: hh, source: d.wires.raster.clone(), filled_by: String::new() });
                    drops += 1;
                }
            }
        }
    }
    w.ledger.observe("service drops from a pole to a house seen in the lidar", drops);
}
