use crate::street_tags::{self as tags, Bends, Register, Side};
use map::claims::{matches, Claim, Geom};
use map::gx::{self, P};
use map::area::ObservedStreet;
use map::schema::SideParking;
use observe::world::{Edge, Net, World};
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassRule {
    when: BTreeMap<String, String>,
    class: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Absorb {
    max_offset: f64,
    share: f64,
    parallel_cos: f64,
    sample: f64,
}

#[derive(Deserialize)]
pub struct Def {
    rule: Vec<ClassRule>,
    drivable: String,
    oneway_classes: String,
    oneway_yes: String,
    oneway_reverse: String,
    parking: Parking,
    width_valid: [f64; 2],
    sidewalk_width: f64,
    no_lane_classes: String,
    walk_width_valid: [f64; 2],
    yes: String,
    no: String,
    absorb: Absorb,
    node_snap: f64,
    dual: Dual,
    register: Register,
    traffic: tags::Traffic,
    attrs: Vec<String>,
    bends: Bends,
    side: Side,
    cycle_lane: CycleLane,
    context: Context,
    curbs: Curbs,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Curbs {
    node_kind: String,
    line_kind: String,
    kind_type: String,
    curbed: String,
    none: String,
    reach: f64,
}

#[derive(Deserialize)]
struct CycleLane {
    width_valid: [f64; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    ring: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dual {
    max_gap: f64,
    share: f64,
    parallel_cos: f64,
    sample: f64,
}

#[derive(Deserialize)]
struct Parking {
    positions: String,
    orientations: String,
    old_position: String,
    none: String,
    depth: BTreeMap<String, f64>,
    default_orientation: String,
}

fn key(p: P, snap: f64) -> (i64, i64) {
    ((p.x / snap).round() as i64, (p.y / snap).round() as i64)
}

fn side_tags(c: &Claim, d: &Def) -> [Option<bool>; 2] {
    let v = |k: &str| c.s(k).map(|s| if matches(Some(s), &d.yes) { Some(true) } else if matches(Some(s), &d.no) { Some(false) } else { None }).flatten();
    let mut out = [None, None];
    match c.s("sidewalk") {
        Some("both") | Some("separate") | Some("yes") => out = [Some(true), Some(true)],
        Some("left") => out = [Some(true), Some(false)],
        Some("right") => out = [Some(false), Some(true)],
        Some(s) if matches(Some(s), &d.no) => out = [Some(false), Some(false)],
        _ => {}
    }
    if let Some(b) = v("sidewalk_both") {
        out = [Some(b), Some(b)];
    }
    if let Some(b) = v("sidewalk_left") {
        out[0] = Some(b);
    }
    if let Some(b) = v("sidewalk_right") {
        out[1] = Some(b);
    }
    out
}

fn parking_of(c: &Claim, s: usize, p: &Parking) -> SideParking {
    let side = if s == 0 { "left" } else { "right" };
    let pos = c.s(&format!("parking_{side}")).or(c.s("parking_both")).unwrap_or("");
    let orient = c.s(&format!("parking_{side}_orientation")).or(c.s("parking_both_orientation")).unwrap_or("");
    let (position, orientation) = if pos.is_empty() {
        (String::new(), orient.to_string())
    } else if matches(Some(pos), &p.none) {
        ("no".to_string(), String::new())
    } else if matches(Some(pos), &p.orientations) {
        (p.old_position.clone(), pos.to_string())
    } else if matches(Some(pos), &p.positions) {
        (pos.to_string(), orient.to_string())
    } else {
        (String::new(), String::new())
    };
    let depth = if position.is_empty() || position == "no" || position == "separate" {
        0.0
    } else {
        let o = if orientation.is_empty() { &p.default_orientation } else { &orientation };
        *p.depth.get(o.as_str()).or_else(|| p.depth.get(&p.default_orientation)).unwrap_or(&0.0)
    };
    SideParking { position, orientation, depth }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("street")?;
    let mut reversed: Vec<bool> = vec![];
    let roads: Vec<Claim> = w
        .facts
        .get("road")
        .iter()
        .map(|c| {
            let mut c = c.clone();
            let rev = matches(c.s("oneway"), &d.oneway_reverse);
            if rev {
                if let Geom::Line(l) = &mut c.geom {
                    l.reverse();
                }
            }
            reversed.push(rev);
            c
        })
        .collect();
    w.ledger.observe("ways mapped against their one-way traffic (turned round)", reversed.iter().filter(|r| **r).count());
    let mut roads = roads;
    let register_lines = w.evidence.get(&d.register.kind).to_vec();
    let lent = tags::register(&mut roads, &register_lines, &d.register);
    w.ledger.observe("ways given facts by a register line running along them", lent);
    let traffic_pts = w.evidence.get(&d.traffic.kind).to_vec();
    let counted = tags::traffic_counts(&mut roads, &traffic_pts, &d.traffic);
    w.ledger.observe("ways given AADT by a traffic count point", counted);
    let (rb_right, rb_left) = tags::roundabout_votes(&roads, &d.side);
    let class_of = |c: &Claim| -> String {
        let raw = c.s("class").unwrap_or("").to_string();
        for r in &d.rule {
            if r.when.iter().all(|(k, p)| matches(c.s(k), p)) {
                return r.class.clone();
            }
        }
        raw
    };
    let (ways, way_rev): (Vec<(Claim, String)>, Vec<bool>) = roads
        .into_iter()
        .zip(reversed)
        .map(|(c, r)| {
            let k = class_of(&c);
            ((c, k), r)
        })
        .filter(|((c, k), _)| matches(Some(k), &d.drivable) && c.line().is_some_and(|l| l.len() >= 2))
        .unzip();
    let mut count: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    for (c, _) in &ways {
        let l = c.line().unwrap();
        for p in l {
            *count.entry(key(*p, d.node_snap)).or_default() += 1;
        }
    }
    let mut pieces: Vec<(usize, Vec<P>)> = vec![];
    for (wi, (c, _)) in ways.iter().enumerate() {
        let l = c.line().unwrap();
        let mut cur = vec![l[0]];
        for (i, p) in l.iter().enumerate().skip(1) {
            cur.push(*p);
            if i < l.len() - 1 && count[&key(*p, d.node_snap)] >= 2 {
                pieces.push((wi, std::mem::replace(&mut cur, vec![*p])));
            }
        }
        if cur.len() >= 2 && gx::length(&cur) > gx::gd().eps_len {
            pieces.push((wi, cur));
        }
    }
    let mut degree: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    for (_, l) in &pieces {
        *degree.entry(key(l[0], d.node_snap)).or_default() += 1;
        *degree.entry(key(*l.last().unwrap(), d.node_snap)).or_default() += 1;
    }
    let walk_claims: Vec<&Claim> = w.facts.get("sidewalk").iter().filter(|c| c.line().is_some()).collect();
    let walks: Vec<Vec<P>> = walk_claims.iter().filter_map(|c| c.line().cloned()).collect();
    let mut absorbed: BTreeMap<(usize, usize), Vec<f64>> = BTreeMap::new();
    let mut absorbed_w: BTreeMap<(usize, usize), Vec<f64>> = BTreeMap::new();
    let mut used_walk = vec![false; walks.len()];
    let piece_bridge: Vec<bool> = pieces.iter().map(|(wi, _)| ways[*wi].0.s("bridge").is_some_and(|b| !matches(Some(b), &d.no))).collect();
    for (wk, wl) in walks.iter().enumerate() {
        let walk_bridge = walk_claims[wk].s("bridge").map(|b| !matches(Some(b), &d.no));
        let samples: Vec<P> = (0..=((gx::length(wl) / d.absorb.sample) as usize)).map(|k| gx::along(wl, k as f64 * d.absorb.sample).0).collect();
        let mut best: BTreeMap<(usize, usize), Vec<f64>> = BTreeMap::new();
        for s in &samples {
            let mut near: Option<(f64, usize, usize, f64)> = None;
            for (pi, (_, l)) in pieces.iter().enumerate() {
                if walk_bridge.is_some_and(|b| b != piece_bridge[pi]) {
                    continue;
                }
                let (q, _, si) = gx::line_closest(*s, l);
                let dd = gx::dist(*s, q);
                if dd > d.absorb.max_offset {
                    continue;
                }
                let dir = gx::norm(gx::sub(l[si + 1], l[si]));
                let (_, wd) = gx::along(wl, gx::line_closest(*s, wl).1);
                if gx::dot(dir, wd).abs() < d.absorb.parallel_cos {
                    continue;
                }
                let side = if gx::cross(dir, gx::sub(*s, q)) > 0.0 { 0 } else { 1 };
                if near.is_none_or(|n| dd < n.0) {
                    near = Some((dd, pi, side, dd));
                }
            }
            if let Some((_, pi, side, off)) = near {
                best.entry((pi, side)).or_default().push(off);
            }
        }
        if let Some(((pi, side), offs)) = best.into_iter().max_by_key(|(_, v)| v.len()) {
            if offs.len() as f64 >= d.absorb.share * samples.len() as f64 {
                used_walk[wk] = true;
                absorbed.entry((pi, side)).or_default().extend(offs);
                if let Some(x) = walk_claims[wk].f("width").filter(|x| *x >= d.walk_width_valid[0] && *x <= d.walk_width_valid[1]) {
                    absorbed_w.entry((pi, side)).or_default().push(x);
                }
            }
        }
    }
    let mut edges: Vec<Edge> = vec![];
    let mut streets: Vec<ObservedStreet> = vec![];
    let mut verge_obs: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut tmp: Vec<(usize, [Option<f64>; 2], [Option<bool>; 2], [Option<f64>; 2], Option<u32>, [Option<SideParking>; 2], bool)> = vec![];
    let is_oneway = |c: &Claim| (matches(c.s("oneway"), &d.oneway_yes) || matches(c.s("class"), &d.oneway_classes)) && c.s("junction") != Some("roundabout");
    let dir_near = |l: &[P], p: P| -> Option<P> {
        l.windows(2).min_by(|a, b| gx::seg_dist(p, a[0], a[1]).total_cmp(&gx::seg_dist(p, b[0], b[1]))).map(|w| gx::norm(gx::sub(w[1], w[0])))
    };
    let dual_of = |pi: usize| -> (bool, Option<bool>, bool) {
        let (wi, l) = &pieces[pi];
        let (c, class) = &ways[*wi];
        let name = c.s("name").unwrap_or("");
        let stated_ow = is_oneway(c);
        let twin_elig = !stated_ow
            && !name.is_empty()
            && c.s("oneway").is_none()
            && matches(Some(class.as_str()), "primary|trunk|motorway|secondary")
            && gx::length(l) >= 15.0;
        if !stated_ow && !twin_elig {
            return (false, None, false);
        }
        let same_name = |o: &Claim| o.s("name").unwrap_or("").is_empty() || name.is_empty() || o.s("name") == Some(name);
        let total = gx::length(l);
        let n = (total / d.dual.sample).ceil().max(1.0) as usize;
        let (mut hit, mut left, mut twin_hit) = (0, 0, 0);
        for i in 0..=n {
            let (p, t) = gx::along(l, total * i as f64 / n as f64);
            if stated_ow {
                let twin = pieces.iter().enumerate().find(|(qi, (wj, m))| {
                    let (o, oc) = &ways[*wj];
                    *qi != pi && *wj != *wi && oc == class && same_name(o) && is_oneway(o) && gx::line_dist(p, m) <= d.dual.max_gap && dir_near(m, p).is_some_and(|u| gx::dot(u, t) <= -d.dual.parallel_cos)
                });
                if let Some((_, (_, m))) = twin {
                    hit += 1;
                    let q = gx::line_closest(p, m).0;
                    left += (gx::cross(t, gx::sub(q, p)) > 0.0) as usize;
                }
            }
            if twin_elig {
                let pair = pieces.iter().enumerate().any(|(qi, (wj, m))| {
                    let (o, oc) = &ways[*wj];
                    qi != pi
                        && *wj != *wi
                        && oc == class
                        && o.s("name") == Some(name)
                        && !o.s("oneway").is_some_and(|v| matches(Some(v), &d.no))
                        && gx::length(m) >= 15.0
                        && gx::line_dist(p, m) <= 25.0
                        && dir_near(m, p).is_some_and(|u| gx::dot(u, t).abs() >= d.dual.parallel_cos)
                });
                if pair {
                    twin_hit += 1;
                }
            }
        }
        let dual = stated_ow && hit as f64 >= d.dual.share * (n + 1) as f64;
        let twin_pair = twin_elig && twin_hit as f64 >= d.dual.share * (n + 1) as f64;
        (dual, dual.then_some(2 * left >= hit), twin_pair)
    };
    let mut kerb_lines: Vec<(Vec<P>, bool, String)> = vec![];
    for c in w.facts.get(&d.curbs.line_kind) {
        if matches(c.s("type"), &d.curbs.kind_type) {
            if let Some(l) = c.line() {
                if l.len() >= 2 {
                    let is_curbed = !matches(c.s("kerb"), &d.curbs.none);
                    kerb_lines.push((l.clone(), is_curbed, c.source.clone()));
                }
            }
        }
    }
    let mut kerb_line_idx = gx::SegIndex::new();
    for (ki, (l, _, _)) in kerb_lines.iter().enumerate() {
        kerb_line_idx.add_line(l, ki);
    }
    let kerb_nodes: Vec<(P, bool, String)> = w
        .facts
        .get(&d.curbs.node_kind)
        .iter()
        .filter(|c| matches(c.s("type"), &d.curbs.kind_type))
        .filter_map(|c| {
            let p = c.point()?;
            let is_curbed = !matches(c.s("kerb"), &d.curbs.none);
            Some((p, is_curbed, c.source.clone()))
        })
        .collect();
    let mut curbed_mapped = 0usize;
    let (mut dual_right, mut dual_left) = (0, 0);
    for (pi, (wi, _)) in pieces.iter().enumerate() {
        let (c, _class) = &ways[*wi];
        let rev = way_rev[*wi];
        let mut parking: [Option<SideParking>; 2] = [0, 1].map(|s| {
            let pk = parking_of(c, s, &d.parking);
            (!pk.position.is_empty() || pk.depth > 0.0).then_some(pk)
        });
        if rev {
            parking.swap(0, 1);
        }
        let (_dual, twin_left, twin_pair) = dual_of(pi);
        match twin_left {
            Some(true) => dual_right += 1,
            Some(false) => dual_left += 1,
            None => {}
        }
        let lanes = c.f("lanes").filter(|x| *x >= 1.0 && !matches(Some(_class), &d.no_lane_classes)).map(|x| x as u32);
        let width = c.f("width").filter(|x| *x >= d.width_valid[0] && *x <= d.width_valid[1]);
        let hw = match width {
            Some(wd) => [Some(wd / 2.0), Some(wd / 2.0)],
            None => [None, None],
        };
        let mut tags = side_tags(c, &d);
        if rev {
            tags.swap(0, 1);
        }
        let mut walk_off = [None, None];
        for s in 0..2 {
            if let Some(offs) = absorbed.get(&(pi, s)) {
                let mut o = offs.clone();
                o.sort_by(|a, b| a.total_cmp(b));
                let m = o[o.len() / 2];
                walk_off[s] = Some(m);
                if let Some(h) = hw[s] {
                    verge_obs.entry(_class.clone()).or_default().push((m - h - d.sidewalk_width / 2.0).max(0.0));
                }
            }
        }
        tmp.push((pi, hw, tags, walk_off, lanes, parking, twin_pair));
    }
    for (k, mut v) in verge_obs {
        v.sort_by(|a, b| a.total_cmp(b));
        let m = v[v.len() / 2];
        w.ledger.param(&format!("street.observed_verge.{k}"), serde_json::json!(m), true, v.len());
    }
    for (pi, hw, tags, walk_off, lanes_n, parking, twin_pair) in tmp {
        let (wi, pts) = &pieces[pi];
        let (c, class) = &ways[*wi];
        let rev = way_rev[*wi];
        let tag_side = |s: usize| if (s == 0) != rev { "left" } else { "right" };
        let mut walk: [Option<f64>; 2] = [None, None];
        let mut walk_present: [Option<bool>; 2] = [None, None];
        let mut verge: [Option<f64>; 2] = [None, None];
        for s in 0..2 {
            let present = match (walk_off[s], tags[s]) {
                (Some(_), _) => Some(true),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            walk_present[s] = present;
            if present == Some(true) {
                let line_w = absorbed_w.get(&(pi, s)).map(|v| {
                    let mut v = v.clone();
                    v.sort_by(|a, b| a.total_cmp(b));
                    v[v.len() / 2]
                });
                let valid = |x: &f64| *x >= d.walk_width_valid[0] && *x <= d.walk_width_valid[1];
                let ww = c.f(&format!("sidewalk_{}_width", tag_side(s))).filter(valid).or(c.f("sidewalk_width").filter(valid)).or(line_w);
                walk[s] = ww;
                verge[s] = walk_off[s].and_then(|o| hw[s].and_then(|h| ww.map(|w| (o - h - w / 2.0).max(0.0))));
            }
        }
        let si = streets.len();
        let pts = &tags::round_bends(pts, &d.bends);
        let mut attr_sources = BTreeMap::new();
        let oneway_stated = if c.s("oneway").is_some() {
            attr_sources.insert("oneway".into(), c.source.clone());
            Some(matches(c.s("oneway"), &d.oneway_yes))
        } else if matches(c.s("class"), &d.oneway_classes)
            || matches(c.s("junction"), &d.side.roundabout)
            || twin_pair
        {
            attr_sources.insert("oneway".into(), "highway_class".into());
            Some(true)
        } else {
            None
        };
        if c.s("name").is_some() {
            attr_sources.insert("name".into(), c.source.clone());
        }
        if hw[0].is_some() {
            attr_sources.insert("half_left".into(), c.source.clone());
        }
        if hw[1].is_some() {
            attr_sources.insert("half_right".into(), c.source.clone());
        }
        if lanes_n.is_some() {
            attr_sources.insert("lanes".into(), c.source.clone());
        }
        if c.s("surface").is_some() {
            attr_sources.insert("surface".into(), c.source.clone());
        }
        for s in 0..2 {
            if walk_present[s].is_some() {
                let src = if walk_off[s].is_some() { "sidewalk_line" } else { c.source.as_str() };
                attr_sources.insert(format!("sidewalk_{}", if s == 0 { "left" } else { "right" }), src.to_string());
            }
        }
        let mut curbed: Option<bool> = if matches(c.s("kerb"), &d.curbs.curbed) {
            attr_sources.insert("curbed".into(), c.source.clone());
            Some(true)
        } else if matches(c.s("kerb"), &d.curbs.none) {
            attr_sources.insert("curbed".into(), c.source.clone());
            Some(false)
        } else {
            None
        };
        if curbed.is_none() {
            let k_reach = hw[0].or(hw[1]).map_or(d.curbs.reach, |h| (h + 4.0).min(d.curbs.reach));
            let (mut yes_n, mut no_n) = (0usize, 0usize);
            let mut kerb_src = String::new();
            let total_l = gx::length(pts);
            let n_samp = (total_l / 8.0).ceil().clamp(1.0, 12.0) as usize;
            for si_k in 0..=n_samp {
                let q = gx::along(pts, total_l * si_k as f64 / n_samp as f64).0;
                if let Some((_, _, ki)) = kerb_line_idx.near(q, k_reach) {
                    if kerb_lines[ki].1 {
                        yes_n += 2;
                    } else {
                        no_n += 2;
                    }
                    if kerb_src.is_empty() {
                        kerb_src = kerb_lines[ki].2.clone();
                    }
                }
            }
            for (kp, kc, ks) in &kerb_nodes {
                if gx::line_dist(*kp, pts) <= k_reach {
                    if *kc {
                        yes_n += 1;
                    } else {
                        no_n += 1;
                    }
                    if kerb_src.is_empty() {
                        kerb_src = ks.clone();
                    }
                }
            }
            if yes_n >= 2 && yes_n > no_n {
                curbed = Some(true);
                attr_sources.insert("curbed".into(), kerb_src);
                curbed_mapped += 1;
            } else if no_n >= 2 && no_n > yes_n {
                curbed = Some(false);
                attr_sources.insert("curbed".into(), kerb_src);
                curbed_mapped += 1;
            }
        } else {
            curbed_mapped += 1;
        }
        let bridge = c.s("bridge").is_some_and(|b| !matches(Some(b), &d.no));
        let shared = lanes_n == Some(0) || matches(Some(class), &d.no_lane_classes);
        let street_attrs = tags::attrs_of(c, &d.attrs);
        streets.push(ObservedStreet {
            id: si,
            name: c.s("name").filter(|s| !s.is_empty()).map(str::to_string),
            class: class.clone(),
            line: gx::line_of(pts),
            half: hw,
            lanes: lanes_n,
            oneway: oneway_stated,
            verge,
            sidewalk: walk,
            sidewalk_present: walk_present,
            surface: c.s("surface").filter(|s| !s.is_empty()).map(str::to_string),
            sidewalk_surface: [None, None],
            bridge,
            curbed,
            shared,
            cycleway: vec![
                c.s("cycleway").unwrap_or("").to_string(),
                c.s(&format!("cycleway_{}", tag_side(0))).or(c.s("cycleway_both")).unwrap_or("").to_string(),
                c.s(&format!("cycleway_{}", tag_side(1))).or(c.s("cycleway_both")).unwrap_or("").to_string(),
            ],
            cycleway_width: [0, 1].map(|s| c.f(&format!("cycleway_{}_width", tag_side(s))).or(c.f("cycleway_both_width")).filter(|x| *x >= d.cycle_lane.width_valid[0] && *x <= d.cycle_lane.width_valid[1])),
            parking,
            attrs: street_attrs,
            source: c.source.clone(),
            attr_sources,
            context: false,
            parking_regime: None,
        });
        edges.push(Edge { street: si, pts: pts.clone(), hw, verge, walk, bridge, kerb_seen: [false; 2], curbed, shared, walk_line: walk_off });
    }
    w.ledger.observe("streets with curbed state from road or kerb facts", curbed_mapped);
    w.ledger.observe("sidewalk lines merged into the street beside them", used_walk.iter().filter(|x| **x).count());
    w.ledger.observe("street edges", edges.len());
    let (right, left) = (rb_right + dual_right, rb_left + dual_left);
    w.ledger.observe("roundabout ways and divided-road carriageways showing right-hand traffic", right);
    w.ledger.observe("roundabout ways and divided-road carriageways showing left-hand traffic", left);
    let geom_side = tags::side_of(right, left, &d.side);
    let place_side = w.facts.get("place").iter().find_map(|c| c.s("driving_side")).filter(|s| *s == "right" || *s == "left");
    match geom_side.or(place_side) {
        Some(s) => {
            if geom_side.is_none() {
                w.ledger.observe("driving side from place_facts", 1);
            }
            w.area.meta.driving_side = Some(s.to_string());
        }
        None => w.ledger.gap("driving side", format!("{right} ways show right-hand traffic, {left} left-hand: too few or too mixed")),
    }
    let ring = gx::minus(&gx::mp(gx::rect_poly(-w.half - d.context.ring, -w.half - d.context.ring, w.half + d.context.ring, w.half + d.context.ring)), &w.bounds);
    for (c, class) in &ways {
        let l = geo::LineString::new(c.line().unwrap().clone());
        for piece in geo::BooleanOps::clip(&ring, &geo::MultiLineString::new(vec![l]), false).0 {
            if piece.0.len() < 2 || gx::length(&piece.0) <= gx::gd().eps_len {
                continue;
            }
            let hw = c.f("width").filter(|x| *x >= d.width_valid[0] && *x <= d.width_valid[1]).map(|w| [Some(w / 2.0), Some(w / 2.0)]).unwrap_or([None, None]);
            let lanes = c.f("lanes").filter(|x| *x >= 1.0 && !matches(Some(class), &d.no_lane_classes)).map(|x| x as u32);
            let mut ctx_sources = BTreeMap::new();
            let ctx_oneway = if c.s("oneway").is_some() {
                ctx_sources.insert("oneway".into(), c.source.clone());
                Some(matches(c.s("oneway"), &d.oneway_yes))
            } else if matches(c.s("class"), &d.oneway_classes) || matches(c.s("junction"), &d.side.roundabout) {
                ctx_sources.insert("oneway".into(), "highway_class".into());
                Some(true)
            } else {
                None
            };
            streets.push(ObservedStreet {
                id: streets.len(),
                name: c.s("name").filter(|s| !s.is_empty()).map(str::to_string),
                class: class.clone(),
                line: gx::line_of(&piece.0),
                half: hw,
                lanes,
                oneway: ctx_oneway,
                surface: c.s("surface").filter(|s| !s.is_empty()).map(str::to_string),
                source: c.source.clone(),
                attr_sources: ctx_sources,
                context: true,
                ..Default::default()
            });
        }
    }
    w.ledger.observe("street pieces in the context ring beyond the map square", streets.iter().filter(|s| s.context).count());
    w.net = Net { edges, carriage: gx::empty(), shared: gx::empty(), kerbside: gx::empty(), outer: gx::empty() };
    w.area.streets = streets;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::ByKind;
    use map::ledger::Ledger;
    use observe::world::Place;

    #[test]
    fn mapped_kerb_lines_and_road_tags_set_curbed_truthfully() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let facts = ByKind::new(vec![
            Claim {
                source: "osm".into(),
                unit: String::new(),
                fid: "r1".into(),
                kind: "road".into(),
                geom: Geom::Line(vec![P { x: -30.0, y: 0.0 }, P { x: 30.0, y: 0.0 }]),
                attrs: [("class".into(), serde_json::json!("residential"))].into(),
                priority: 50,
                attrs_only: false,
            },
            Claim {
                source: "osm".into(),
                unit: String::new(),
                fid: "r2".into(),
                kind: "road".into(),
                geom: Geom::Line(vec![P { x: -30.0, y: 25.0 }, P { x: 30.0, y: 25.0 }]),
                attrs: [("class".into(), serde_json::json!("unclassified")), ("kerb".into(), serde_json::json!("no"))].into(),
                priority: 50,
                attrs_only: false,
            },
            Claim {
                source: "bgt".into(),
                unit: String::new(),
                fid: "k1".into(),
                kind: "barrier".into(),
                geom: Geom::Line(vec![P { x: -20.0, y: 3.5 }, P { x: 20.0, y: 3.5 }]),
                attrs: [("type".into(), serde_json::json!("kerb"))].into(),
                priority: 60,
                attrs_only: false,
            },
        ]);
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 50.0, label: "t".into() }, facts, vec![], Ledger::default());
        run(&mut w).unwrap();
        assert_eq!(w.area.streets[0].curbed, Some(true));
        assert_eq!(w.area.streets[0].attr_sources.get("curbed").map(String::as_str), Some("bgt"));
        assert_eq!(w.area.streets[1].curbed, Some(false));
        assert_eq!(w.area.streets[1].attr_sources.get("curbed").map(String::as_str), Some("osm"));
    }

    #[test]
    fn highway_class_roundabout_and_twin_carriageways_set_oneway() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let facts = ByKind::new(vec![
            Claim {
                source: "osm".into(),
                unit: String::new(),
                fid: "r_link".into(),
                kind: "road".into(),
                geom: Geom::Line(vec![P { x: -40.0, y: -30.0 }, P { x: 0.0, y: -30.0 }]),
                attrs: [("class".into(), serde_json::json!("motorway_link"))].into(),
                priority: 50,
                attrs_only: false,
            },
            Claim {
                source: "osm".into(),
                unit: String::new(),
                fid: "r_rb".into(),
                kind: "road".into(),
                geom: Geom::Line(vec![P { x: 10.0, y: -30.0 }, P { x: 30.0, y: -30.0 }]),
                attrs: [("class".into(), serde_json::json!("tertiary")), ("junction".into(), serde_json::json!("circular"))].into(),
                priority: 50,
                attrs_only: false,
            },
            Claim {
                source: "osm".into(),
                unit: String::new(),
                fid: "r_twin_a".into(),
                kind: "road".into(),
                geom: Geom::Line(vec![P { x: -40.0, y: 10.0 }, P { x: 40.0, y: 10.0 }]),
                attrs: [("class".into(), serde_json::json!("primary")), ("name".into(), serde_json::json!("Grand Blvd"))].into(),
                priority: 50,
                attrs_only: false,
            },
            Claim {
                source: "osm".into(),
                unit: String::new(),
                fid: "r_twin_b".into(),
                kind: "road".into(),
                geom: Geom::Line(vec![P { x: 40.0, y: 22.0 }, P { x: -40.0, y: 22.0 }]),
                attrs: [("class".into(), serde_json::json!("primary")), ("name".into(), serde_json::json!("Grand Blvd"))].into(),
                priority: 50,
                attrs_only: false,
            },
        ]);
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 50.0, label: "t2".into() }, facts, vec![], Ledger::default());
        run(&mut w).unwrap();
        for s in &w.area.streets {
            assert_eq!(s.oneway, Some(true), "street {} {}", s.id, s.class);
            assert_eq!(s.attr_sources.get("oneway").map(String::as_str), Some("highway_class"));
        }
    }
}
