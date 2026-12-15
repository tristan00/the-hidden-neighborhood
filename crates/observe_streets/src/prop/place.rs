//! Mapped props: each claim a rule names becomes a prop where its source puts it, off the
//! carriageway and out of buildings, facing by its rule, with its stated attributes, form and text.
//! Props of one kind from two sources merge within the reach measured between those sources here.

use super::{at, bearing, Def};
use map::claims::{matches, Claim};
use map::gx::{self, P};
use map::schema::Prop;
use observe::world::World;
use geo::Contains;
use std::collections::BTreeMap;

/// the text a claim states: its legend, name or inscription
fn text_of(c: &Claim, d: &Def) -> String {
    d.text.iter().find_map(|k| c.s(k)).unwrap_or("").to_string()
}

/// walk lines: sidewalk centres of the street edges and mapped paths
fn walk_index(w: &World) -> gx::SegIndex {
    let mut idx = gx::SegIndex::new();
    for (i, e) in w.net.edges.iter().enumerate() {
        for s in 0..2 {
            if e.walk[s] > 0.0 {
                let off = e.hw[s] + e.verge[s] + e.walk[s] / 2.0;
                let l: Vec<P> = e.pts.windows(2).flat_map(|q| {
                    let n = gx::mul(gx::perp(gx::norm(gx::sub(q[1], q[0]))), if s == 0 { off } else { -off });
                    [gx::add(q[0], n), gx::add(q[1], n)]
                }).collect();
                idx.add_line(&l, i);
            }
        }
    }
    for c in w.facts.get("path").iter().chain(w.facts.get("sidewalk")) {
        if let Some(l) = c.line() {
            idx.add_line(l, usize::MAX);
        }
    }
    idx
}

/// the yaw a prop takes from its rule where no direction is stated
pub fn face(how: &str, p: P, edge: &gx::SegIndex, walks: &gx::SegIndex, ways: &gx::SegIndex, d: &Def) -> f64 {
    let road = || edge.near(p, d.face_reach).map(|(q, _, _)| bearing(p, q)).unwrap_or(0.0);
    match how {
        "walk" => match walks.near(p, d.face_reach) {
            Some((q, dd, _)) if dd > d.on_walk => bearing(p, q),
            _ => road(),
        },
        "along" => match ways.near(p, d.face_reach) {
            Some((q, _, _)) => {
                // the way's direction at its nearest point: across the normal toward it
                let n = bearing(p, q);
                n + std::f64::consts::FRAC_PI_2
            }
            None => road(),
        },
        _ => road(),
    }
}

/// the reach two sources' props of one kind are one within: a quantile of the distances from each
/// prop to its nearest of another source, where enough such pairs lie within `max`
fn reaches(cands: &[Prop], d: &Def) -> BTreeMap<String, (f64, usize)> {
    use std::collections::HashMap;
    let cell = d.merge.max.max(1.0);
    let key = |p: [f64; 2]| ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64);
    let mut grid: HashMap<(&str, i64, i64), Vec<usize>> = HashMap::new();
    for (i, a) in cands.iter().enumerate() {
        let (gx, gy) = key(a.p);
        grid.entry((a.kind.as_str(), gx, gy)).or_default().push(i);
    }
    let mut by: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (i, a) in cands.iter().enumerate() {
        let (gx, gy) = key(a.p);
        let pa = at(a);
        let mut nn = f64::INFINITY;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(bucket) = grid.get(&(a.kind.as_str(), gx + dx, gy + dy)) {
                    for &j in bucket {
                        if j != i && cands[j].source != a.source {
                            let dist = gx::dist(pa, at(&cands[j]));
                            if dist < nn {
                                nn = dist;
                            }
                        }
                    }
                }
            }
        }
        if nn <= d.merge.max {
            by.entry(a.kind.clone()).or_default().push(nn);
        }
    }
    by.into_iter()
        .map(|(k, mut v)| {
            v.sort_by(|a, b| a.total_cmp(b));
            let n = v.len();
            let r = if n >= d.merge.min_pairs { v[((n - 1) as f64 * d.merge.q).round() as usize] } else { d.merge.default };
            (k, (r, n))
        })
        .collect()
}

pub fn mapped(w: &mut World, d: &Def, props: &mut Vec<Prop>) {
    let carriage = w.net.carriage.clone();
    let mut edge = gx::SegIndex::new();
    edge.add_mp(&carriage, 0);
    let walks = walk_index(w);
    let mut ways = gx::SegIndex::new();
    for (i, e) in w.net.edges.iter().enumerate() {
        ways.add_line(&e.pts, i);
    }
    for c in w.facts.get("path") {
        if let Some(l) = c.line() {
            ways.add_line(l, usize::MAX);
        }
    }
    let (mut moved, mut walled, mut indoors, mut unseen) = (0, 0, 0, 0);
    let mut cands: Vec<Prop> = vec![];
    for (kind, cs) in w.facts.kinds() {
        for c in cs {
            let Some(rule) = d.rule.iter().find(|r| &r.kind == kind && r.when.iter().all(|(k, p)| matches(c.s(k), p))) else { continue };
            // a rule with no prop names something that is not a prop, or not seen (an underground hydrant)
            if rule.prop.is_empty() {
                unseen += 1;
                continue;
            }
            let Some(mut p) = c.point() else { continue };
            if !w.in_bounds(p) {
                continue;
            }
            let mut inferred = false;
            if !rule.in_road && carriage.contains(&geo::Point(p)) {
                if let Some((q, _, _)) = edge.near(p, d.face_reach) {
                    p = gx::add(q, gx::mul(gx::norm(gx::sub(q, p)), d.setback));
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
            // if nudging off one obstacle pushed the prop into a carriageway or another building, drop it
            if (!rule.in_road && carriage.contains(&geo::Point(p))) || w.bld.iter().any(|b| b.poly.contains(&geo::Point(p))) {
                indoors += 1;
                continue;
            }
            let yaw = match c.f("direction") {
                Some(deg) => deg.to_radians(),
                None => face(&rule.face, p, &edge, &walks, &ways, d),
            };
            let height = c.f("height").filter(|h| *h >= d.height_valid[0] && *h <= d.height_valid[1]).unwrap_or(rule.height);
            let mut attrs: BTreeMap<String, String> = d.keep.iter().filter_map(|k| Some((k.clone(), c.s(k)?.to_string()))).collect();
            if let Some(f) = d.form.iter().find(|f| f.prop == rule.prop && f.when.iter().all(|(k, pat)| matches(c.s(k), pat))) {
                attrs.insert("form".into(), f.form.clone());
                attrs.insert("form_from".into(), "tag".into());
            }
            if let Some(code) = c.s("type").filter(|_| kind == "sign") {
                attrs.insert("code".into(), code.to_string());
            }
            cands.push(Prop { kind: rule.prop.clone(), p: gx::round_pt(p), yaw, height, text: text_of(c, d), source: c.source.clone(), inferred, attrs, filled_by: String::new() });
        }
    }
    // merge per kind within the reach measured between this place's sources
    let reach = reaches(&cands, d);
    for (k, (r, n)) in &reach {
        w.ledger.param(&format!("prop.merge.{k}"), serde_json::json!(r), *n >= d.merge.min_pairs, *n);
    }
    let mut merged = 0;
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let merge_cell = reach.values().map(|x| x.0).fold(d.merge.default, f64::max).max(1.0);
    let mkey = |p: [f64; 2]| ((p[0] / merge_cell).floor() as i64, (p[1] / merge_cell).floor() as i64);
    let mut prop_grid: std::collections::HashMap<(String, i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (i, o) in props.iter().enumerate() {
        let (gx, gy) = mkey(o.p);
        prop_grid.entry((o.kind.clone(), gx, gy)).or_default().push(i);
    }
    for c in cands {
        let r = reach.get(&c.kind).map(|x| x.0).unwrap_or(d.merge.default);
        let (gx, gy) = mkey(c.p);
        let pc = at(&c);
        let mut hit = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(bucket) = prop_grid.get(&(c.kind.clone(), gx + dx, gy + dy)) {
                    for &idx in bucket {
                        if hit.is_some_and(|best| idx >= best) {
                            continue;
                        }
                        let o = &props[idx];
                        if gx::dist(at(o), pc) < r && (o.attrs.get("code").is_none() || c.attrs.get("code").is_none() || o.attrs.get("code") == c.attrs.get("code") || (!o.text.is_empty() && o.text == c.text)) {
                            hit = Some(idx);
                        }
                    }
                }
            }
        }
        if let Some(idx) = hit {
            let o = &mut props[idx];
            for (k, v) in &c.attrs {
                o.attrs.entry(k.clone()).or_insert_with(|| v.clone());
            }
            if o.text.is_empty() {
                o.text = c.text.clone();
            }
            merged += 1;
            continue;
        }
        *n.entry(c.kind.clone()).or_default() += 1;
        let idx = props.len();
        prop_grid.entry((c.kind.clone(), gx, gy)).or_default().push(idx);
        props.push(c);
    }
    for (k, v) in &n {
        w.ledger.observe(&format!("props: {k}"), *v);
    }
    w.ledger.infer("props mapped on the carriageway moved just off it", moved);
    w.ledger.observe("props given by two sources (kept once, attributes merged)", merged);
    w.ledger.infer("props mapped just inside a footprint set on its wall", walled);
    w.ledger.observe("props mapped deep inside a building (indoors, left out)", indoors);
    w.ledger.observe("mapped things not seen above ground (underground hydrants, kerb nodes; left out)", unseen);
}
