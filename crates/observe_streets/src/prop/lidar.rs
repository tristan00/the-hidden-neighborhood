//! What the lidar adds to the props: poles (thin, standing, mostly single-return cells, isolated
//! from crowns and roofs), the arm of a lamp or signal whose top hangs over the road (its length
//! kept), wires along spans between poles where thin returns run along them, and service drops from
//! a pole to a house's eave where they run the same way. Mapped power and telecom lines are wires
//! at their stated height, else their type's.

use super::{at, bearing, Def};
use map::claims::matches;
use map::gx::{self, P};
use map::schema::{Prop, Wire};
use observe::world::World;
use geo::{Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

/// mapped overhead lines: claim kinds and their wire heights by type
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lines {
    kinds: Vec<String>,
    /// location values meaning not overhead
    buried: String,
    height: BTreeMap<String, f64>,
    default: f64,
    /// a stated wire height is read within these bounds (m)
    valid: [f64; 2],
}

/// service drops from a pole to a building: spans this long, read like pole wires
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drops {
    span: [f64; 2],
    min_height: f64,
    share: f64,
    kind: String,
}

/// poles seen in a lidar raster: a cell standing at least `min_height` over the ground with returns
/// down its height (its lowest return at least `min_span` below its top: a wire has one height),
/// with few tall cells around it (a crown or roof has many), outside buildings
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Poles {
    raster: String,
    height_band: String,
    low_band: String,
    min_height: f64,
    min_span: f64,
    /// within `around` metres, at most `max_cells` cells may stand over `tall` with returns down
    /// their height
    around: f64,
    tall: f64,
    max_cells: usize,
    /// only thin cells at most this much taller (m) outrank a pole top (wires, its own smear)
    top_margin: f64,
    /// the median height within `around` must be at most this (m): the pole stands on the ground
    ground_max: f64,
    /// a pole top over the carriageway stands on a shaft at most this far (m) off, at the kerb
    arm_reach: f64,
    /// a pole top is the highest thin cell (one without returns down its height) within this radius (m)
    top_radius: f64,
    /// detections closer than this (m) are one pole (the tallest stands)
    apart: f64,
    /// prop kinds a seen pole is (a mapped one within `merge` takes the measured height)
    kinds: Vec<String>,
    /// the kind of a pole no source names
    kind: String,
    /// the form a prop of each kind takes when the lidar shows its top over the road (an arm)
    arm_form: BTreeMap<String, String>,
    /// a prop of these kinds no tag or arm gives a form is a post-top one up to this height (m)
    post_top_kinds: Vec<String>,
    post_top_max: f64,
    post_top_form: String,
}

/// overhead wires between poles, seen in the lidar along the span
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wires {
    raster: String,
    height_band: String,
    /// lowest return over the ground: a wire's returns sit at one height (a crown's spread down)
    low_band: String,
    /// a cell is thin when its highest and lowest returns over the ground are this close (m)
    thin: f64,
    /// pole pairs this far apart (m) may carry a wire
    span: [f64; 2],
    /// a wire hangs at least this high (m), and at most `top_margin` over the taller pole
    min_height: f64,
    top_margin: f64,
    /// span ends this close (m) to a pole are not read (the pole itself)
    end_clear: f64,
    /// a span carries a wire when this share of its read points show one (within one cell across)
    share: f64,
    /// a third pole this close (m) to a span's line makes it two spans
    via: f64,
    kind: String,
}

/// the share of a span's points showing a thin return, and their median height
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

/// wires between the given poles: (a, b, height)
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

/// poles in the lidar: (point, height)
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
                    // standing cells around: tall with returns down their height (wires through the
                    // pole's top have one height and do not count)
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
                    // a pole stands on the ground: most of what is around it is ground (on a roof it is roof)
                    if tall > d.max_cells {
                        continue;
                    }
                    let (_, median, _) = around.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
                    if *median > d.ground_max {
                        continue;
                    }
                    // the highest within top_radius: a wire sags between the poles it hangs from
                    let mut top = true;
                    for &(dx, dy) in &top_offs {
                        let (ux, uy) = (x + dx, y + dy);
                        let u = h(ux, uy);
                        // compared with thin things only (wires, other pole tops), not crowns or roofs
                        let standing = ux >= 0 && uy >= 0 && ux < nx && uy < ny && u - r.get(lb, ux as usize, uy as usize) as f64 >= d.min_span;
                        // much taller things (a crown's edge, a roof) are not what sags from this pole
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
    // cells of one pole top: within `apart` the tallest stands for them all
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
    // mapped overhead lines (power, telecom)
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
                // the top of a pole over the road is its arm or lamp head: the shaft stands at the
                // kerb within an arm's reach; farther in, nothing stands (a gantry, a wire sag)
                let mut p = top;
                let mut arm = None;
                if carriage.contains(&geo::Point(top)) {
                    match edge.near(top, d.poles.arm_reach) {
                        Some((q, _, _)) => {
                            p = gx::add(q, gx::mul(gx::norm(gx::sub(q, top)), d.setback));
                            // a wall at the kerb leaves no room for a shaft: the top is a wall lamp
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
    // a lamp no tag or arm gives a form: post-top when short
    let mut post_top = 0;
    for o in props.iter_mut().filter(|o| d.poles.post_top_kinds.contains(&o.kind) && !o.attrs.contains_key("form")) {
        if o.height <= d.poles.post_top_max {
            o.attrs.insert("form".into(), d.poles.post_top_form.clone());
            o.attrs.insert("form_from".into(), "height".into());
            post_top += 1;
        }
    }
    w.ledger.infer("lamps read as post-top by their height (no tag or arm says)", post_top);
    // wires between poles, where the lidar shows them along the span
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
    // service drops: from a pole carrying a wire to the nearest wall of a building within a span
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
