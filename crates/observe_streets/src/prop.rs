//! Props: street furniture where a source puts it (street lamps, signals, signs, poles, hydrants,
//! benches, ...), and wires along mapped power lines. Height is stated, else the kind's default.
//! A prop mapped on the carriageway (a node of the road line, as signs and signals often are)
//! stands just off it: it is moved to the nearest point beyond the carriageway's edge, and that
//! move is marked. A prop faces its stated direction, else the nearest carriageway.

use map::claims::matches;
use map::gx::{self, P};
use map::schema::{Prop, Wire};
use observe::world::World;
use anyhow::Result;
use geo::{Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    /// claim kind and attribute patterns
    kind: String,
    #[serde(default)]
    when: BTreeMap<String, String>,
    /// the prop's kind in the map
    prop: String,
    height: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// a mapped prop this close (m) inside a footprint's wall is on the wall; deeper, indoors
    wall_reach: f64,
    rule: Vec<Rule>,
    wires: Wires,
    /// a moved prop stands this far beyond the carriageway's edge
    setback: f64,
    /// how far to look for a carriageway to face
    face_reach: f64,
    /// props of one map kind closer than this are one (the same thing from two sources)
    merge: f64,
    wire_kind: String,
    /// wire height by line type, and for others
    wire_height: BTreeMap<String, f64>,
    wire_default: f64,
    height_valid: [f64; 2],
    poles: Poles,
}

/// poles seen in a lidar raster: a cell standing at least `min_height` over the ground with returns
/// down its height (its lowest return at least `min_span` below its top: a wire has one height),
/// with few tall cells around it (a crown or roof has many), outside buildings
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Poles {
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
}

/// overhead wires between poles, seen in the lidar along the span
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wires {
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

/// wires between the given poles: (a, b, height)
fn lidar_wires(w: &World, d: &Wires, poles: &[(P, f64)], blds: &geo::MultiPolygon) -> Option<Vec<(P, P, f64)>> {
    let r = w.raster(&d.raster)?;
    let (hb, lb) = (r.band(&d.height_band)?, r.band(&d.low_band)?);
    let pm = r.pixel_m();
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
            let dir = gx::norm(gx::sub(b, a));
            let across = gx::perp(dir);
            let n = ((len - 2.0 * d.end_clear) / pm).floor().max(0.0) as usize;
            if n == 0 {
                continue;
            }
            let mut hits: Vec<f64> = vec![];
            for k in 0..n {
                let p = gx::add(a, gx::mul(dir, d.end_clear + (k as f64 + 0.5) * pm));
                let seen = [-1.0, 0.0, 1.0].iter().filter_map(|o| {
                    let q = gx::add(p, gx::mul(across, o * pm));
                    let (h, lo) = (r.at(hb, q)? as f64, r.at(lb, q)? as f64);
                    (h >= d.min_height && h <= top && lo > 0.0 && h - lo <= d.thin).then_some(h)
                }).fold(None, |m: Option<f64>, h| Some(m.map_or(h, |m| m.max(h))));
                if let Some(h) = seen {
                    hits.push(h);
                }
            }
            if hits.len() as f64 >= d.share * n as f64 {
                hits.sort_by(|x, y| x.total_cmp(y));
                out.push((a, b, hits[hits.len() / 2]));
            }
        }
    }
    Some(out)
}

/// poles in the lidar: (point, height)
fn lidar_poles(w: &World, d: &Poles, blds: &geo::MultiPolygon) -> Option<Vec<(P, f64)>> {
    let r = w.raster(&d.raster)?;
    let (hb, lb) = (r.band(&d.height_band)?, r.band(&d.low_band)?);
    let pm = r.pixel_m();
    let k = (d.around / pm).ceil() as i64;
    let kt = (d.top_radius / pm).ceil() as i64;
    let (nx, ny) = (r.w as i64, r.h as i64);
    let h = |x: i64, y: i64| if x < 0 || y < 0 || x >= nx || y >= ny { 0.0 } else { r.get(hb, x as usize, y as usize) as f64 };
    let mut out: Vec<(P, f64)> = vec![];
    for y in 0..ny {
        for x in 0..nx {
            let v = h(x, y);
            if v < d.min_height {
                continue;
            }
            // standing cells around: tall with returns down their height (wires through the
            // pole's top have one height and do not count)
            let mut tall = 0;
            let mut around: Vec<f64> = vec![];
            for dy in -k..=k {
                for dx in -k..=k {
                    if ((dx * dx + dy * dy) as f64).sqrt() * pm > d.around {
                        continue;
                    }
                    let (ux, uy) = (x + dx, y + dy);
                    let u = h(ux, uy);
                    around.push(u);
                    if u >= d.tall && ux >= 0 && uy >= 0 && ux < nx && uy < ny && u - r.get(lb, ux as usize, uy as usize) as f64 >= d.min_span {
                        tall += 1;
                    }
                }
            }
            // a pole stands on the ground: most of what is around it is ground (on a roof it is roof)
            around.sort_by(|a, b| a.total_cmp(b));
            if tall > d.max_cells || around[around.len() / 2] > d.ground_max {
                continue;
            }
            // the highest within top_radius: a wire sags between the poles it hangs from
            let mut top = true;
            't: for dy in -kt..=kt {
                for dx in -kt..=kt {
                    if ((dx * dx + dy * dy) as f64).sqrt() * pm > d.top_radius {
                        continue;
                    }
                    let (ux, uy) = (x + dx, y + dy);
                    let u = h(ux, uy);
                    // compared with thin things only (wires, other pole tops), not crowns or roofs
                    let standing = ux >= 0 && uy >= 0 && ux < nx && uy < ny && u - r.get(lb, ux as usize, uy as usize) as f64 >= d.min_span;
                    // much taller things (a crown's edge, a roof) are not what sags from this pole
                    if !standing && u <= v + d.top_margin && (u > v || (u == v && (dy < 0 || (dy == 0 && dx < 0)))) {
                        top = false;
                        break 't;
                    }
                }
            }
            if !top {
                continue;
            }
            let p = r.at_px(x as f64, y as f64);
            if w.in_bounds(p) && !blds.contains(&geo::Point(p)) && !w.map.trees.iter().any(|t| gx::dist(P { x: t.p[0], y: t.p[1] }, p) <= t.crown / 2.0) {
                out.push((p, v));
            }
        }
    }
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

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("prop")?;
    let carriage = w.net.carriage.clone();
    let mut edge = gx::SegIndex::new();
    edge.add_mp(&carriage, 0);
    let mut props: Vec<Prop> = vec![];
    let (mut moved, mut merged, mut walled, mut indoors) = (0, 0, 0, 0);
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    for (kind, cs) in w.facts.kinds() {
        for c in cs {
            let Some(rule) = d.rule.iter().find(|r| &r.kind == kind && r.when.iter().all(|(k, p)| matches(c.s(k), p))) else { continue };
            // a rule with no prop names something that is not a prop (a kerb node)
            if rule.prop.is_empty() {
                continue;
            }
            let Some(mut p) = c.point() else { continue };
            if !w.in_bounds(p) {
                continue;
            }
            let mut inferred = false;
            if carriage.contains(&geo::Point(p)) {
                if let Some((q, _, _)) = edge.near(p, d.face_reach) {
                    let away = gx::norm(gx::sub(q, p));
                    p = gx::add(q, gx::mul(away, d.setback));
                    inferred = true;
                    moved += 1;
                }
            }
            // inside a footprint: near the wall it is mounted on the wall, deeper it is indoors
            if let Some(b) = w.bld.iter().find(|b| b.poly.contains(&geo::Point(p))) {
                let wall = geo::MultiLineString::new(b.poly.0.iter().map(|q| q.exterior().clone()).collect());
                match geo::ClosestPoint::closest_point(&wall, &geo::Point(p)) {
                    geo::Closest::Intersection(q) | geo::Closest::SinglePoint(q) if gx::dist(q.0, p) <= d.wall_reach => {
                        p = gx::add(q.0, gx::mul(gx::norm(gx::sub(q.0, p)), d.setback));
                        inferred = true;
                        walled += 1;
                    }
                    _ => {
                        indoors += 1;
                        continue;
                    }
                }
            }
            if props.iter().any(|o| o.kind == rule.prop && gx::dist(P { x: o.p[0], y: o.p[1] }, p) < d.merge) {
                merged += 1;
                continue;
            }
            let yaw = match c.f("direction") {
                Some(deg) => deg.to_radians(),
                None => match edge.near(p, d.face_reach) {
                    Some((q, _, _)) => {
                        let v = gx::sub(q, p);
                        v.x.atan2(v.y)
                    }
                    None => 0.0,
                },
            };
            let height = c.f("height").filter(|h| *h >= d.height_valid[0] && *h <= d.height_valid[1]).unwrap_or(rule.height);
            *n.entry(rule.prop.clone()).or_default() += 1;
            props.push(Prop { kind: rule.prop.clone(), p: gx::round_pt(p), yaw, height, text: c.s("type").unwrap_or("").to_string(), source: c.source.clone(), inferred, attrs: Default::default(), filled_by: String::new() });
        }
    }
    let mut wires = vec![];
    for c in w.facts.get(&d.wire_kind) {
        let Some(l) = c.line() else { continue };
        if !geo::LineString::new(l.clone()).intersects(&w.bounds) || c.s("location").is_some_and(|x| matches(Some(x), "underground|underwater")) {
            continue;
        }
        let ty = c.s("type").unwrap_or("");
        let h = c.f("height").unwrap_or_else(|| *d.wire_height.get(ty).unwrap_or(&d.wire_default));
        wires.push(Wire { kind: ty.to_string(), line: gx::line_of(l), height: h, source: c.source.clone(), filled_by: String::new() });
    }
    for (k, v) in &n {
        w.ledger.observe(&format!("props: {k}"), *v);
    }
    w.ledger.infer("props mapped on the carriageway moved just off it", moved);
    w.ledger.observe("props given by two sources (kept once)", merged);
    w.ledger.infer("props mapped just inside a footprint set on its wall", walled);
    w.ledger.observe("props mapped deep inside a building (indoors, left out)", indoors);
    w.ledger.observe("wires along mapped power lines", wires.len());
    if props.is_empty() {
        w.ledger.gap("street furniture", "no source maps any here");
    }
    // poles in the lidar: a mapped pole there takes the measured height, others are added
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    match lidar_poles(w, &d.poles, &blds) {
        Some(seen) => {
            let (mut sized, mut added, mut armed, mut over) = (0, 0, 0, 0);
            for (mut p, h) in seen {
                // the top of a pole over the road is its arm or lamp head: the shaft stands at the
                // kerb within an arm's reach; farther in, nothing stands (a gantry, a wire sag)
                if carriage.contains(&geo::Point(p)) {
                    match edge.near(p, d.poles.arm_reach) {
                        Some((q, _, _)) => {
                            p = gx::add(q, gx::mul(gx::norm(gx::sub(q, p)), d.setback));
                            // a wall at the kerb leaves no room for a shaft: the top is a wall lamp
                            if blds.contains(&geo::Point(p)) {
                                over += 1;
                                continue;
                            }
                            armed += 1;
                        }
                        None => {
                            over += 1;
                            continue;
                        }
                    }
                }
                if let Some(o) = props.iter_mut().find(|o| d.poles.kinds.contains(&o.kind) && gx::dist(P { x: o.p[0], y: o.p[1] }, p) < d.merge) {
                    o.height = h;
                    sized += 1;
                    continue;
                }
                let yaw = edge.near(p, d.face_reach).map(|(q, _, _)| { let v = gx::sub(q, p); v.x.atan2(v.y) }).unwrap_or(0.0);
                props.push(Prop { kind: d.poles.kind.clone(), p: gx::round_pt(p), yaw, height: h, text: String::new(), source: d.poles.raster.clone(), inferred: false, attrs: Default::default(), filled_by: String::new() });
                added += 1;
            }
            w.ledger.infer("lidar pole tops over the road: shaft set at the kerb", armed);
            w.ledger.observe("lidar tall points over the road with no room for a shaft at the kerb (left out)", over);
            w.ledger.observe("mapped poles given the height the lidar measures", sized);
            w.ledger.observe("poles seen in the lidar that no source maps", added);
        }
        None => w.ledger.gap("poles from lidar", format!("no {} raster with {} and {} here", d.poles.raster, d.poles.height_band, d.poles.low_band)),
    }
    // wires between poles, where the lidar shows them along the span
    let poles: Vec<(P, f64)> = props.iter().filter(|o| d.poles.kinds.contains(&o.kind) || o.kind == d.poles.kind).map(|o| (P { x: o.p[0], y: o.p[1] }, o.height)).collect();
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
    w.map.props = props;
    w.map.wires = wires;
    Ok(())
}
