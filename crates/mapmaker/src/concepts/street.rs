//! Streets: every road source becomes one network. Separately mapped sidewalks are merged into the
//! street they run beside (never drawn twice). Each edge gets a cross-section (carriageway, verge,
//! sidewalk per side) from its own tags, then from the sidewalk lines beside it, then from values
//! measured around the place, then from defaults; every guess is marked for later concepts
//! (imagery profiles, walls) to replace.

use crate::core::claims::{matches, Claim};
use crate::core::gx::{self, P};
use crate::core::map::Street;
use crate::core::world::{Edge, Net, World};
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
struct ClassDef {
    lanes: f64,
    width: f64,
    sidewalk_share: f64,
    verge: f64,
    curbed: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Absorb {
    /// a sidewalk line is part of a street when this share of it lies within `max_offset`
    max_offset: f64,
    share: f64,
    /// and runs within this cosine of parallel
    parallel_cos: f64,
    sample: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    rule: Vec<ClassRule>,
    drivable: String,
    /// classes one-way without a tag
    oneway_classes: String,
    /// oneway tag values meaning one-way
    oneway_yes: String,
    class: BTreeMap<String, ClassDef>,
    lane_width: f64,
    lane_width_valid: [f64; 2],
    width_valid: [f64; 2],
    sidewalk_width: f64,
    yes: String,
    no: String,
    /// a street without sidewalk data gets them when its class's measured share reaches this
    presence_share: f64,
    absorb: Absorb,
    node_snap: f64,
    dual: Dual,
}

/// one carriageway of a divided road: a one-way way with a twin of the same name (or unnamed) running
/// the other way beside it carries half the class's lanes and width
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dual {
    /// the twin lies within this distance (m) of `share` of the way's sample points
    max_gap: f64,
    share: f64,
    /// running within this cosine of antiparallel
    parallel_cos: f64,
    sample: f64,
}

fn key(p: P, snap: f64) -> (i64, i64) {
    ((p.x / snap).round() as i64, (p.y / snap).round() as i64)
}

/// side values from tags: (left, right) -> Some(yes) / None (unknown)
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

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("street")?;
    let roads: Vec<Claim> = w.facts.get("road").to_vec();
    // classes after renaming rules; only drivable ways form the network
    let class_of = |c: &Claim| -> String {
        let raw = c.s("class").unwrap_or("").to_string();
        for r in &d.rule {
            if r.when.iter().all(|(k, p)| matches(c.s(k), p)) {
                return r.class.clone();
            }
        }
        raw
    };
    let ways: Vec<(Claim, String)> = roads.into_iter().map(|c| {
        let k = class_of(&c);
        (c, k)
    }).filter(|(c, k)| matches(Some(k), &d.drivable) && c.line().is_some_and(|l| l.len() >= 2)).collect();
    // split ways at shared vertices so the network has real joints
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
    // separately mapped sidewalks: which side of which piece they belong to, and at what offset
    let walks: Vec<Vec<P>> = w.facts.get("sidewalk").iter().filter_map(|c| c.line().cloned()).collect();
    let mut absorbed: BTreeMap<(usize, usize), Vec<f64>> = BTreeMap::new();
    let mut used_walk = vec![false; walks.len()];
    for (wk, wl) in walks.iter().enumerate() {
        let samples: Vec<P> = (0..=((gx::length(wl) / d.absorb.sample) as usize)).map(|k| gx::along(wl, k as f64 * d.absorb.sample).0).collect();
        // the piece most of this sidewalk runs beside
        let mut best: BTreeMap<(usize, usize), Vec<f64>> = BTreeMap::new();
        for s in &samples {
            let mut near: Option<(f64, usize, usize, f64)> = None;
            for (pi, (_, l)) in pieces.iter().enumerate() {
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
            }
        }
    }
    // observed verges of absorbed sides, per class, measured in this map
    let mut edges: Vec<Edge> = vec![];
    let mut streets: Vec<Street> = vec![];
    let lw = d.lane_width.clamp(d.lane_width_valid[0], d.lane_width_valid[1]);
    let mut verge_obs: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut tmp: Vec<(usize, [f64; 2], (f64, f64), bool, [Option<bool>; 2], [Option<f64>; 2], u32, Vec<String>)> = vec![];
    let is_oneway = |c: &Claim| (matches(c.s("oneway"), &d.oneway_yes) || matches(c.s("class"), &d.oneway_classes)) && c.s("junction") != Some("roundabout");
    // the way's direction at its nearest point to p
    let dir_near = |l: &[P], p: P| -> Option<P> {
        l.windows(2).min_by(|a, b| gx::seg_dist(p, a[0], a[1]).total_cmp(&gx::seg_dist(p, b[0], b[1]))).map(|w| gx::norm(gx::sub(w[1], w[0])))
    };
    let dual_of = |pi: usize| -> bool {
        let (wi, l) = &pieces[pi];
        let (c, class) = &ways[*wi];
        let name = c.s("name").unwrap_or("");
        if !is_oneway(c) {
            return false;
        }
        // names agree, or one side is unnamed
        let same_name = |o: &Claim| o.s("name").unwrap_or("").is_empty() || name.is_empty() || o.s("name") == Some(name);
        let total = gx::length(l);
        let n = (total / d.dual.sample).ceil().max(1.0) as usize;
        let mut hit = 0;
        for i in 0..=n {
            let (p, t) = gx::along(l, total * i as f64 / n as f64);
            let twin = pieces.iter().enumerate().any(|(qi, (wj, m))| {
                let (o, oc) = &ways[*wj];
                qi != pi && *wj != *wi && oc == class && same_name(o) && is_oneway(o) && gx::line_dist(p, m) <= d.dual.max_gap && dir_near(m, p).is_some_and(|u| gx::dot(u, t) <= -d.dual.parallel_cos)
            });
            hit += twin as usize;
        }
        hit as f64 >= d.dual.share * (n + 1) as f64
    };
    let mut duals = 0;
    for (pi, (wi, _)) in pieces.iter().enumerate() {
        let (c, class) = &ways[*wi];
        let k = d.class.get(class).or_else(|| d.class.get("default")).expect("street.toml needs [class.default]");
        let mut inferred = vec![];
        // a carriageway of a divided road carries half the class's lanes and width
        let dual = dual_of(pi);
        duals += dual as usize;
        let part = if dual { 0.5 } else { 1.0 };
        let lanes = c.f("lanes").filter(|x| *x >= 1.0).map(|x| x as u32);
        let width = c.f("width").filter(|x| *x >= d.width_valid[0] && *x <= d.width_valid[1]);
        let (hw, width_inferred) = match (width, lanes) {
            (Some(wd), _) => (wd / 2.0, false),
            (None, Some(n)) => (n as f64 * lw / 2.0, false),
            (None, None) => {
                inferred.push("width".to_string());
                (part * k.width / 2.0, true)
            }
        };
        let lanes_n = lanes.unwrap_or_else(|| {
            inferred.push("lanes".into());
            ((part * k.lanes).ceil() as u32).max(1)
        });
        let tags = side_tags(c, &d);
        let mut walk_off = [None, None];
        for s in 0..2 {
            if let Some(offs) = absorbed.get(&(pi, s)) {
                let mut o = offs.clone();
                o.sort_by(|a, b| a.total_cmp(b));
                let m = o[o.len() / 2];
                walk_off[s] = Some(m);
                if k.curbed {
                    verge_obs.entry(class.clone()).or_default().push((m - hw - d.sidewalk_width / 2.0).max(0.0));
                }
            }
        }
        // the narrowest the carriageway can be: its lanes at their measured width, or, when the lane
        // count is itself a guess, at the narrowest valid lane
        let floor_lane = if lanes.is_some() { lw } else { d.lane_width_valid[0] };
        tmp.push((pi, [hw, hw], ((lanes_n as f64 * lw / 2.0).min(hw), (lanes_n as f64 * floor_lane / 2.0).min(hw)), width_inferred, tags, walk_off, lanes_n, inferred));
    }
    w.ledger.infer("street pieces read as one carriageway of a divided road (half lanes and width)", duals);
    let mut verge_med: BTreeMap<String, f64> = BTreeMap::new();
    for (k, mut v) in verge_obs {
        v.sort_by(|a, b| a.total_cmp(b));
        let m = v[v.len() / 2];
        w.ledger.param(&format!("street.observed_verge.{k}"), serde_json::json!(m), true, v.len());
        verge_med.insert(k, m);
    }
    for (pi, hw, (min_hw, floor_hw), width_inferred, tags, walk_off, lanes_n, mut inferred) in tmp {
        let (wi, pts) = &pieces[pi];
        let (c, class) = &ways[*wi];
        let k = d.class.get(class).or_else(|| d.class.get("default")).unwrap();
        let mut walk = [0.0; 2];
        let mut verge = [0.0; 2];
        for s in 0..2 {
            let has = match (walk_off[s], tags[s]) {
                (Some(_), _) => true,
                (None, Some(b)) => b,
                (None, None) => {
                    inferred.push(format!("sidewalk_{}", if s == 0 { "left" } else { "right" }));
                    k.sidewalk_share >= d.presence_share
                }
            };
            if has {
                let ww = c.f(if s == 0 { "sidewalk_left_width" } else { "sidewalk_right_width" }).or(c.f("sidewalk_width")).unwrap_or(d.sidewalk_width);
                walk[s] = ww;
                verge[s] = match walk_off[s] {
                    Some(o) => (o - hw[s] - ww / 2.0).max(0.0),
                    None => {
                        inferred.push(format!("verge_{}", if s == 0 { "left" } else { "right" }));
                        *verge_med.get(class).unwrap_or(&k.verge)
                    }
                };
            }
        }
        let si = streets.len();
        let oneway = matches(c.s("oneway"), &d.oneway_yes) || matches(c.s("class"), &d.oneway_classes) || c.s("junction") == Some("roundabout");
        streets.push(Street {
            id: si,
            name: c.s("name").unwrap_or("").to_string(),
            class: class.clone(),
            line: gx::line_of(pts),
            half: hw,
            lanes: lanes_n,
            oneway,
            verge,
            sidewalk: walk,
            surface: c.s("surface").unwrap_or("").to_string(),
            bridge: c.s("bridge").is_some_and(|b| !matches(Some(b), &d.no)),
            cycleway: ["cycleway", "cycleway_left", "cycleway_right"].iter().map(|k| c.s(k).unwrap_or("").to_string()).collect(),
            inferred,
        });
        edges.push(Edge { street: si, pts: pts.clone(), hw, min_hw, floor_hw, verge, walk, bridge: streets[si].bridge, width_inferred, curbed: k.curbed, walk_line: walk_off });
    }
    w.ledger.observe("sidewalk lines merged into the street beside them", used_walk.iter().filter(|x| **x).count());
    w.ledger.observe("street edges", edges.len());
    w.net = Net { edges, carriage: gx::empty(), kerbside: gx::empty(), outer: gx::empty() };
    w.map.streets = streets;
    Ok(())
}
