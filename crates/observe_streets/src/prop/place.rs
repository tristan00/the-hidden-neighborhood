use super::{at, bearing, Def};
use map::claims::{matches, Claim};
use map::gx::{self, P};
use map::area::ObservedProp;
use observe::world::World;
use std::collections::BTreeMap;

fn normalize_prop_kind(raw_prop: &str, c: &Claim) -> String {
    if raw_prop != "furniture" {
        return raw_prop.to_string();
    }
    match c.s("type").unwrap_or("").to_ascii_lowercase().as_str() {
        "bench" | "park_bench" => "bench".into(),
        "waste_basket" | "trash_can" | "litter_bin" | "waste_receptacle" | "waste_bin" => "trash_can".into(),
        "post_box" | "letter_box" | "mailbox" | "mail_box" | "letterbox" | "collection_box" => "mailbox".into(),
        "fire_hydrant" | "hydrant" => "fire_hydrant".into(),
        "bollard" => "bollard".into(),
        _ => "furniture".into(),
    }
}

fn text_of(c: &Claim, d: &Def) -> String {
    d.text.iter().find_map(|k| c.s(k)).unwrap_or("").to_string()
}

fn walk_index(w: &World) -> gx::SegIndex {
    let mut idx = gx::SegIndex::new();
    for (i, e) in w.net.edges.iter().enumerate() {
        for s in 0..2 {
            if let (Some(hw), Some(wk)) = (e.hw[s], e.walk[s]) {
                if wk > 0.0 {
                    let off = hw + e.verge[s].unwrap_or(0.0) + wk / 2.0;
                    let l: Vec<P> = e.pts.windows(2).flat_map(|q| {
                        let n = gx::mul(gx::perp(gx::norm(gx::sub(q[1], q[0]))), if s == 0 { off } else { -off });
                        [gx::add(q[0], n), gx::add(q[1], n)]
                    }).collect();
                    idx.add_line(&l, i);
                }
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

pub fn face(how: &str, p: P, edge: &gx::SegIndex, walks: &gx::SegIndex, ways: &gx::SegIndex, d: &Def) -> f64 {
    let road = || edge.near(p, d.face_reach).map(|(q, _, _)| bearing(p, q)).unwrap_or(0.0);
    match how {
        "walk" => match walks.near(p, d.face_reach) {
            Some((q, dd, _)) if dd > d.on_walk => bearing(p, q),
            _ => road(),
        },
        "along" => match ways.near(p, d.face_reach) {
            Some((q, _, _)) => bearing(p, q) + std::f64::consts::FRAC_PI_2,
            None => edge.near(p, d.face_reach).map(|(q, _, _)| bearing(p, q) + std::f64::consts::FRAC_PI_2).unwrap_or(0.0),
        },
        _ => road(),
    }
}

fn reaches(cands: &[ObservedProp], d: &Def) -> BTreeMap<String, (f64, usize)> {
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

pub fn mapped(w: &mut World, d: &Def, props: &mut Vec<ObservedProp>) {
    let mut unseen = 0;
    let mut cands: Vec<ObservedProp> = vec![];
    let mut edge = gx::SegIndex::new();
    edge.add_mp(&w.net.carriage, 0);
    let walks = walk_index(w);
    let mut ways = gx::SegIndex::new();
    for (i, e) in w.net.edges.iter().enumerate() {
        if !e.bridge && (e.hw[0].unwrap_or(0.0) > 0.0 || e.hw[1].unwrap_or(0.0) > 0.0) && e.pts.len() >= 2 {
            ways.add_line(&e.pts, i);
        }
    }
    let vehicle_ways: Vec<(&Vec<P>, usize)> = w
        .net
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.bridge && (e.hw[0].unwrap_or(0.0) > 0.0 || e.hw[1].unwrap_or(0.0) > 0.0) && e.pts.len() >= 2)
        .map(|(i, e)| (&e.pts, i))
        .collect();
    for (kind, cs) in w.facts.kinds() {
        for c in cs {
            let Some(rule) = d.rule.iter().find(|r| &r.kind == kind && r.when.iter().all(|(k, p)| matches(c.s(k), p))) else { continue };
            if rule.prop.is_empty() {
                unseen += 1;
                continue;
            }
            let Some(p) = c.point() else { continue };
            if !w.in_bounds(p) {
                continue;
            }
            let yaw = c.f("direction").map(f64::to_radians).or_else(|| {
                if rule.face == "along" {
                    let best = vehicle_ways
                        .iter()
                        .map(|(pts, _)| {
                            let (q, _, seg) = gx::line_closest(p, pts);
                            (gx::dist(p, q), pts, seg)
                        })
                        .filter(|(dist, _, _)| *dist <= d.face_reach)
                        .min_by(|a, b| a.0.total_cmp(&b.0));
                    if let Some((_, pts, seg)) = best {
                        let a = pts[seg];
                        let b = pts[(seg + 1).min(pts.len() - 1)];
                        let u = gx::norm(gx::sub(b, a));
                        if gx::len(u) > 0.0 {
                            return Some(u.x.atan2(u.y));
                        }
                    }
                    Some(face(&rule.face, p, &edge, &walks, &ways, d))
                } else if !rule.face.is_empty() {
                    Some(face(&rule.face, p, &edge, &walks, &ways, d))
                } else {
                    None
                }
            });
            let height = c.f("height").filter(|h| *h >= d.height_valid[0] && *h <= d.height_valid[1]);
            let mut attrs: BTreeMap<String, String> = d.keep.iter().filter_map(|k| Some((k.clone(), c.s(k)?.to_string()))).collect();
            if let Some(f) = d.form.iter().find(|f| f.prop == rule.prop && f.when.iter().all(|(k, pat)| matches(c.s(k), pat))) {
                attrs.insert("form".into(), f.form.clone());
                attrs.insert("form_from".into(), "tag".into());
            }
            if let Some(code) = c.s("type").filter(|_| kind == "sign") {
                attrs.insert("code".into(), code.to_string());
            }
            let txt = text_of(c, d);
            cands.push(ObservedProp {
                kind: normalize_prop_kind(&rule.prop, c),
                p: gx::round_pt(p),
                yaw,
                height,
                text: (!txt.is_empty()).then_some(txt),
                source: c.source.clone(),
                attrs,
            });
        }
    }
    let reach = reaches(&cands, d);
    for (k, (r, n)) in &reach {
        w.ledger.param(&format!("prop.merge.{k}"), serde_json::json!(r), *n >= d.merge.min_pairs, *n);
    }
    let mut merged = 0;
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let merge_cell = reach.values().map(|x| x.0).fold(d.merge.default, f64::max).max(3.5);
    let mkey = |p: [f64; 2]| ((p[0] / merge_cell).floor() as i64, (p[1] / merge_cell).floor() as i64);
    let mut prop_grid: std::collections::HashMap<(String, i64, i64), Vec<usize>> = std::collections::HashMap::new();
    let mut prop_offs: Vec<Option<(usize, usize, f64, f64)>> = Vec::with_capacity(props.len() + cands.len());
    for (i, o) in props.iter().enumerate() {
        let (gx, gy) = mkey(o.p);
        prop_grid.entry((o.kind.clone(), gx, gy)).or_default().push(i);
        prop_offs.push(super::road_offset(w, &ways, at(o), 18.0));
    }
    for c in cands {
        let mut r = reach.get(&c.kind).map(|x| x.0).unwrap_or(d.merge.default);
        let is_shelter = matches!(c.kind.as_str(), "shelter" | "bus_stop" | "tram_stop");
        if is_shelter {
            r = r.max(8.0);
        }
        let (gx, gy) = mkey(c.p);
        let pc = at(&c);
        let c_off = super::road_offset(w, &ways, pc, 18.0);
        let mut hit = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(bucket) = prop_grid.get(&(c.kind.clone(), gx + dx, gy + dy)) {
                    for &idx in bucket {
                        if hit.is_some_and(|best| idx >= best) {
                            continue;
                        }
                        let o = &props[idx];
                        let code_ok = is_shelter || o.attrs.get("code").is_none() || c.attrs.get("code").is_none() || o.attrs.get("code") == c.attrs.get("code") || (o.text.is_some() && o.text == c.text);
                        let same_road = o.source != c.source
                            && match (prop_offs[idx], c_off) {
                                (Some((ei1, s1, a1, l1)), Some((ei2, s2, a2, l2))) => ei1 == ei2 && s1 == s2 && (a1 - a2).abs() <= d.merge.default && (l1 - l2).abs() <= 3.0,
                                _ => false,
                            };
                        if (gx::dist(at(o), pc) < r || same_road) && code_ok {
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
            if o.text.is_none() {
                o.text = c.text.clone();
            }
            merged += 1;
            continue;
        }
        *n.entry(c.kind.clone()).or_default() += 1;
        let idx = props.len();
        prop_grid.entry((c.kind.clone(), gx, gy)).or_default().push(idx);
        prop_offs.push(c_off);
        props.push(c);
    }
    for (k, v) in &n {
        w.ledger.observe(&format!("props: {k}"), *v);
    }
    w.ledger.observe("props given by two sources (kept once, attributes merged)", merged);
    w.ledger.observe("mapped things not seen above ground (underground hydrants, kerb nodes; left out)", unseen);
}
