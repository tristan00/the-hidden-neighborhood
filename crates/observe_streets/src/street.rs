//! Streets: every road source becomes one network. Separately mapped sidewalks are merged into the
//! street they run beside (never drawn twice). Each edge gets a cross-section (carriageway, verge,
//! sidewalk per side) from its own tags, then from the sidewalk lines beside it, then from values
//! measured around the place, then from defaults; every guess is marked for later concepts
//! (imagery profiles, walls) to replace. A way drawn against its traffic (`oneway=-1`) is turned
//! round, its side tags with it, so left and right follow the traffic. Stated kerbside parking and
//! cycleways are kept per side; parking lanes widen a carriageway whose width comes from its lane
//! count (OSM `lanes` counts travel lanes only), and so do cycle lanes.
//!
//! Before that, a register's road lines lend the facts they state to the ways they run along
//! (`street_tags`); after it, sidewalk tags are carried along a named street to its pieces that
//! state none (when every piece stating them agrees), bends are rounded between unshared vertices,
//! the stated attributes are kept on the record, and the side traffic keeps to is measured from the
//! place's roundabouts and divided roads. Roads beyond the map square are kept as a context ring
//! (drawn, never built on).

use crate::street_tags::{self as tags, Bends, Register, Side};
use map::claims::{matches, Claim, Geom};
use map::gx::{self, P};
use map::schema::{SideParking, Street};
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
    /// oneway tag values meaning one-way against the way's drawing direction
    oneway_reverse: String,
    parking: Parking,
    class: BTreeMap<String, ClassDef>,
    lane_width: f64,
    lane_width_valid: [f64; 2],
    width_valid: [f64; 2],
    sidewalk_width: f64,
    /// classes with no traffic lanes whatever their lanes tag says (a lanes tag on them counts
    /// service or tram lanes)
    no_lane_classes: String,
    /// the narrowest a street of no traffic lanes is (m)
    shared_min_width: f64,
    /// a sidewalk line's stated width is read within these bounds (m)
    walk_width_valid: [f64; 2],
    yes: String,
    no: String,
    /// a street without sidewalk data gets them when its class's measured share reaches this (where
    /// the place's stated sides give no fronting relation)
    presence_share: f64,
    fronting: tags::Fronting,
    absorb: Absorb,
    node_snap: f64,
    dual: Dual,
    register: Register,
    /// attributes kept on the street record as stated
    attrs: Vec<String>,
    bends: Bends,
    side: Side,
    cycle_lane: CycleLane,
    context: Context,
    curbs: Curbs,
}

/// curbed classes measured from mapped kerbs (`barrier=kerb` nodes and lines with `kerb=*`)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Curbs {
    node_kind: String,
    line_kind: String,
    kind_type: String,
    /// kerb values meaning a curb stands there (a lowered kerb is a curb let down), and meaning none
    curbed: String,
    none: String,
    /// a kerb this close (m) to a way is that way's
    reach: f64,
    min_samples: usize,
}

/// a cycle lane inside the carriageway widens one sized from its lane count
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CycleLane {
    values: String,
    width: f64,
    width_valid: [f64; 2],
}

/// roads beyond the map square within `ring` m of it, kept for views down a street
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    ring: f64,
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

/// kerbside parking tags (OSM `parking:<side>` and the older `parking:lane:<side>`)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parking {
    /// values naming where cars stand (the current scheme)
    positions: String,
    /// values naming how cars stand; in the older scheme they also mean "on the carriageway"
    orientations: String,
    /// the position an older-scheme orientation value implies
    old_position: String,
    /// values meaning no parking
    none: String,
    /// positions inside the carriageway (they widen one sized from its lane count)
    in_carriageway: String,
    /// how deep (m, across the kerb) a row of parked cars is, by orientation; parallel when not stated
    depth: BTreeMap<String, f64>,
    default_orientation: String,
}

fn key(p: P, snap: f64) -> (i64, i64) {
    ((p.x / snap).round() as i64, (p.y / snap).round() as i64)
}

/// side values from tags: (left, right) -> Some(yes) / None (unknown), in the way's drawing direction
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

/// the parking a way states on its left (0) or right (1) side, in its drawing direction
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
    // ways drawn against their traffic are turned round (their side tags are read swapped below)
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
    let (rb_right, rb_left) = tags::roundabout_votes(&roads, &d.side);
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
    let (ways, way_rev): (Vec<(Claim, String)>, Vec<bool>) = roads
        .into_iter()
        .zip(reversed)
        .map(|(c, r)| {
            let k = class_of(&c);
            ((c, k), r)
        })
        .filter(|((c, k), _)| matches(Some(k), &d.drivable) && c.line().is_some_and(|l| l.len() >= 2))
        .unzip();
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
    let walk_claims: Vec<&Claim> = w.facts.get("sidewalk").iter().filter(|c| c.line().is_some()).collect();
    let walks: Vec<Vec<P>> = walk_claims.iter().filter_map(|c| c.line().cloned()).collect();
    let mut absorbed: BTreeMap<(usize, usize), Vec<f64>> = BTreeMap::new();
    // stated widths of the sidewalk lines absorbed into each side
    let mut absorbed_w: BTreeMap<(usize, usize), Vec<f64>> = BTreeMap::new();
    let mut used_walk = vec![false; walks.len()];
    let piece_bridge: Vec<bool> = pieces.iter().map(|(wi, _)| ways[*wi].0.s("bridge").is_some_and(|b| !matches(Some(b), &d.no))).collect();
    for (wk, wl) in walks.iter().enumerate() {
        // a sidewalk line stating its bridge state joins only a street of the same state
        let walk_bridge = walk_claims[wk].s("bridge").map(|b| !matches(Some(b), &d.no));
        let samples: Vec<P> = (0..=((gx::length(wl) / d.absorb.sample) as usize)).map(|k| gx::along(wl, k as f64 * d.absorb.sample).0).collect();
        // the piece most of this sidewalk runs beside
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
    // observed verges of absorbed sides, per class, measured in this map
    let mut edges: Vec<Edge> = vec![];
    let mut streets: Vec<Street> = vec![];
    let lw = d.lane_width.clamp(d.lane_width_valid[0], d.lane_width_valid[1]);
    let mut verge_obs: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    // whether a class is curbed: where enough mapped kerbs beside its ways state one, their verdict
    let kerbs: Vec<(Vec<P>, bool)> = [&d.curbs.node_kind, &d.curbs.line_kind].iter().flat_map(|k| w.facts.get(k).iter()).filter(|c| c.s("type") == Some(d.curbs.kind_type.as_str())).filter_map(|c| {
        let curbed = if matches(c.s("kerb"), &d.curbs.curbed) { true } else if matches(c.s("kerb"), &d.curbs.none) { false } else { return None };
        Some((c.point().map(|p| vec![p]).or_else(|| c.line().cloned())?, curbed))
    }).collect();
    let way_lines: Vec<(&[P], &str)> = ways.iter().filter_map(|(c, k)| Some((c.line()?.as_slice(), k.as_str()))).collect();
    let curbed_class = tags::curbed_by_class(&way_lines, &kerbs, d.curbs.reach, d.curbs.min_samples);
    for (k, v) in &curbed_class {
        w.ledger.param(&format!("street.curbed.{k}"), serde_json::json!(v), true, 0);
    }
    let curbed_of = |class: &str, k: &ClassDef| curbed_class.get(class).copied().unwrap_or(k.curbed);
    let mut tmp: Vec<(usize, [f64; 2], (f64, f64), bool, [Option<bool>; 2], [Option<f64>; 2], u32, Vec<String>, [SideParking; 2])> = vec![];
    let is_oneway = |c: &Claim| (matches(c.s("oneway"), &d.oneway_yes) || matches(c.s("class"), &d.oneway_classes)) && c.s("junction") != Some("roundabout");
    // the way's direction at its nearest point to p
    let dir_near = |l: &[P], p: P| -> Option<P> {
        l.windows(2).min_by(|a, b| gx::seg_dist(p, a[0], a[1]).total_cmp(&gx::seg_dist(p, b[0], b[1]))).map(|w| gx::norm(gx::sub(w[1], w[0])))
    };
    // (a divided road's carriageway, the twin on its left: votes for right-hand traffic)
    let dual_of = |pi: usize| -> (bool, Option<bool>) {
        let (wi, l) = &pieces[pi];
        let (c, class) = &ways[*wi];
        let name = c.s("name").unwrap_or("");
        if !is_oneway(c) {
            return (false, None);
        }
        // names agree, or one side is unnamed
        let same_name = |o: &Claim| o.s("name").unwrap_or("").is_empty() || name.is_empty() || o.s("name") == Some(name);
        let total = gx::length(l);
        let n = (total / d.dual.sample).ceil().max(1.0) as usize;
        let (mut hit, mut left) = (0, 0);
        for i in 0..=n {
            let (p, t) = gx::along(l, total * i as f64 / n as f64);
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
        let dual = hit as f64 >= d.dual.share * (n + 1) as f64;
        (dual, dual.then_some(2 * left >= hit))
    };
    let (mut dual_right, mut dual_left) = (0, 0);
    let mut duals = 0;
    let mut oneways = 0;
    for (pi, (wi, _)) in pieces.iter().enumerate() {
        let (c, class) = &ways[*wi];
        let rev = way_rev[*wi];
        let k = d.class.get(class).or_else(|| d.class.get("default")).expect("street.toml needs [class.default]");
        // stated parking, sides in the traffic's direction
        let mut parking = [parking_of(c, 0, &d.parking), parking_of(c, 1, &d.parking)];
        if rev {
            parking.swap(0, 1);
        }
        // attributes a trained model gave the claim (sources::trained: `<attr>:inferred`)
        let mut inferred: Vec<String> = c.attrs.keys().filter_map(|k| k.strip_suffix(":inferred")).map(String::from).collect();
        // a carriageway of a divided road carries half the class's lanes and width; so does an
        // untold one-way street of a class whose lanes run both ways (a lane or more each way): it
        // carries one direction's
        let (dual, twin_left) = dual_of(pi);
        duals += dual as usize;
        match twin_left {
            Some(true) => dual_right += 1,
            Some(false) => dual_left += 1,
            None => {}
        }
        let one_dir = !dual && is_oneway(c) && k.lanes >= 2.0 && c.f("lanes").is_none() && c.f("width").is_none();
        oneways += one_dir as usize;
        let part = if dual || one_dir { 0.5 } else { 1.0 };
        // a class of no traffic lanes (pedestrian streets, shared living streets) keeps none unless
        // the way states its lanes
        let lanes = c.f("lanes").filter(|x| *x >= 1.0 && !matches(Some(class), &d.no_lane_classes)).map(|x| x as u32);
        let width = c.f("width").filter(|x| *x >= d.width_valid[0] && *x <= d.width_valid[1]);
        // a parking lane inside the carriageway widens one sized from its travel lanes
        let lane_park = |s: usize| if matches(Some(&parking[s].position), &d.parking.in_carriageway) { parking[s].depth } else { 0.0 };
        // a cycle lane inside the carriageway widens it too: its stated width, else the place's
        let tag_side0 = |s: usize| if (s == 0) != rev { "left" } else { "right" };
        let lane_cycle = |s: usize| -> f64 {
            let v = c.s(&format!("cycleway_{}", tag_side0(s))).or(c.s("cycleway_both")).or(c.s("cycleway"));
            if !matches(v, &d.cycle_lane.values) {
                return 0.0;
            }
            c.f(&format!("cycleway_{}_width", tag_side0(s))).or(c.f("cycleway_both_width")).filter(|x| *x >= d.cycle_lane.width_valid[0] && *x <= d.cycle_lane.width_valid[1]).unwrap_or(d.cycle_lane.width)
        };
        let (hw, width_inferred) = match (width, lanes) {
            (Some(wd), _) => ([wd / 2.0, wd / 2.0], false),
            (None, Some(n)) => ([n as f64 * lw / 2.0 + lane_park(0) + lane_cycle(0), n as f64 * lw / 2.0 + lane_park(1) + lane_cycle(1)], false),
            (None, None) => {
                inferred.push("width".to_string());
                ([part * k.width / 2.0, part * k.width / 2.0], true)
            }
        };
        let hw1 = hw[0].min(hw[1]);
        // a class of no lanes has one when the way states sidewalks beside it (a carriageway between
        // them), unless the class never has lanes
        let walled_in = !matches(Some(class), &d.no_lane_classes) && side_tags(c, &d).iter().any(|t| *t == Some(true));
        let lanes_n = lanes.unwrap_or_else(|| {
            inferred.push("lanes".into());
            ((part * k.lanes).ceil() as u32).max(if k.lanes > 0.0 || walled_in { 1 } else { 0 })
        });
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
                if curbed_of(class, k) {
                    verge_obs.entry(class.clone()).or_default().push((m - hw[s] - d.sidewalk_width / 2.0).max(0.0));
                }
            }
        }
        // the narrowest the carriageway can be: its lanes at their measured width, or, when the lane
        // count is itself a guess, at the narrowest valid lane
        let floor_lane = if lanes.is_some() { lw } else { d.lane_width_valid[0] };
        // a street of no traffic lanes is at least a footway wide
        let floor_shared = if lanes_n == 0 { d.shared_min_width / 2.0 } else { 0.0 };
        tmp.push((pi, hw, ((lanes_n as f64 * lw / 2.0).min(hw1), (lanes_n as f64 * floor_lane / 2.0 + floor_shared).min(hw1)), width_inferred, tags, walk_off, lanes_n, inferred, parking));
    }
    w.ledger.infer("street pieces read as one carriageway of a divided road (half lanes and width)", duals);
    w.ledger.infer("untold one-way street pieces given one direction's lanes and width (half their class's)", oneways);
    // sidewalk tags carried along a named street to its pieces that state none
    let keys: Vec<(String, String)> = tmp.iter().map(|t| { let (c, k) = &ways[pieces[t.0].0]; (c.s("name").unwrap_or("").to_string(), k.clone()) }).collect();
    let carried = tags::carried_sidewalks(&keys, &tmp.iter().map(|t| t.4).collect::<Vec<_>>());
    let mut carried_n = 0;
    for (t, c) in tmp.iter_mut().zip(&carried) {
        if let Some(b) = c {
            t.4 = [Some(*b), Some(*b)];
            t.7.push("sidewalk_from_continuing_street".into());
            carried_n += 1;
        }
    }
    w.ledger.infer("street pieces given the sidewalk tags of the same named street (all stating pieces agree)", carried_n);
    let mut verge_med: BTreeMap<String, f64> = BTreeMap::new();
    for (k, mut v) in verge_obs {
        v.sort_by(|a, b| a.total_cmp(b));
        let m = v[v.len() / 2];
        w.ledger.param(&format!("street.observed_verge.{k}"), serde_json::json!(m), true, v.len());
        verge_med.insert(k, m);
    }
    // sidewalk presence from how built up each side is, fitted on the sides that state theirs
    let blds: Vec<(P, f64)> = w.bld.iter().filter_map(|b| Some((geo::Centroid::centroid(&b.poly)?.0, geo::Area::unsigned_area(&b.poly)))).collect();
    let lines: Vec<&[P]> = tmp.iter().map(|t| pieces[t.0].1.as_slice()).collect();
    let front = tags::fronting(&lines, &blds, d.fronting.reach);
    let stated: Vec<(f64, bool)> = tmp.iter().zip(&front).flat_map(|(t, f)| (0..2).filter_map(move |s| match (t.5[s], t.4[s]) {
        (Some(_), _) => Some((f[s], true)),
        (None, Some(b)) if t.6 > 0 => Some((f[s], b)),
        _ => None,
    })).collect();
    let threshold = tags::fit_threshold(&stated, d.fronting.min_samples);
    match threshold {
        Some(t) => w.ledger.param("street.fronting_threshold", serde_json::json!(t), true, stated.len()),
        None => w.ledger.gap("sidewalks from fronting buildings", format!("{} stated sides: too few of each answer to fit (the class share is used)", stated.len())),
    }
    let mut by_front = 0;
    for ((pi, hw, (min_hw, floor_hw), width_inferred, tags, walk_off, lanes_n, mut inferred, parking), front) in tmp.into_iter().zip(front) {
        let (wi, pts) = &pieces[pi];
        let (c, class) = &ways[*wi];
        let rev = way_rev[*wi];
        // a side-tag key for side s of the traffic's direction
        let tag_side = |s: usize| if (s == 0) != rev { "left" } else { "right" };
        let k = d.class.get(class).or_else(|| d.class.get("default")).unwrap();
        let mut walk = [0.0; 2];
        let mut verge = [0.0; 2];
        for s in 0..2 {
            let has = match (walk_off[s], tags[s]) {
                (Some(_), _) => true,
                (None, Some(b)) => b,
                // a street of no lanes is walking surface wall to wall: no sidewalk beside it
                (None, None) if lanes_n == 0 => false,
                (None, None) => {
                    inferred.push(format!("sidewalk_{}", if s == 0 { "left" } else { "right" }));
                    match threshold {
                        Some(t) => {
                            by_front += 1;
                            front[s] >= t
                        }
                        None => k.sidewalk_share >= d.presence_share,
                    }
                }
            };
            if has {
                // the way's own tag, then the absorbed sidewalk line's stated width, then the place's
                let line_w = absorbed_w.get(&(pi, s)).map(|v| {
                    let mut v = v.clone();
                    v.sort_by(|a, b| a.total_cmp(b));
                    v[v.len() / 2]
                });
                let valid = |x: &f64| *x >= d.walk_width_valid[0] && *x <= d.walk_width_valid[1];
                let ww = c.f(&format!("sidewalk_{}_width", tag_side(s))).filter(valid).or(c.f("sidewalk_width").filter(valid)).or(line_w).unwrap_or(d.sidewalk_width);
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
        let pts = &tags::round_bends(pts, &d.bends);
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
            // cycleway:both states both sides; a side's own tag wins
            cycleway: vec![
                c.s("cycleway").unwrap_or("").to_string(),
                c.s(&format!("cycleway_{}", tag_side(0))).or(c.s("cycleway_both")).unwrap_or("").to_string(),
                c.s(&format!("cycleway_{}", tag_side(1))).or(c.s("cycleway_both")).unwrap_or("").to_string(),
            ],
            cycleway_width: [0, 1].map(|s| c.f(&format!("cycleway_{}_width", tag_side(s))).or(c.f("cycleway_both_width")).unwrap_or(0.0)),
            parking,
            inferred,
            filled: Vec::new(),
            attrs: tags::attrs_of(c, &d.attrs),
            context: false,
        });
        edges.push(Edge { street: si, pts: pts.clone(), hw, min_hw, floor_hw, verge, walk, bridge: streets[si].bridge, width_inferred, width_stated: !width_inferred, kerb_seen: [false; 2], curbed: curbed_of(class, k), shared: lanes_n == 0, walk_line: walk_off });
    }
    w.ledger.observe("sidewalk lines merged into the street beside them", used_walk.iter().filter(|x| **x).count());
    w.ledger.observe("street edges", edges.len());
    w.ledger.infer("street sides given sidewalks or none by how built up they are (fitted on stated sides)", by_front);
    // the side traffic keeps to: observed road geometry first, else the place_facts claim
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
            w.map.meta.driving_side = s.to_string();
        }
        None => w.ledger.gap("driving side", format!("{right} ways show right-hand traffic, {left} left-hand: too few or too mixed")),
    }
    // roads beyond the map square: a context ring, drawn and never built on
    let ring = gx::minus(&gx::mp(gx::rect_poly(-w.half - d.context.ring, -w.half - d.context.ring, w.half + d.context.ring, w.half + d.context.ring)), &w.bounds);
    for (c, class) in &ways {
        let l = geo::LineString::new(c.line().unwrap().clone());
        for piece in geo::BooleanOps::clip(&ring, &geo::MultiLineString::new(vec![l]), false).0 {
            if piece.0.len() < 2 || gx::length(&piece.0) <= gx::gd().eps_len {
                continue;
            }
            let k = d.class.get(class).or_else(|| d.class.get("default")).unwrap();
            let hw = c.f("width").filter(|x| *x >= d.width_valid[0] && *x <= d.width_valid[1]).unwrap_or(k.width) / 2.0;
            streets.push(Street { id: streets.len(), name: c.s("name").unwrap_or("").into(), class: class.clone(), line: gx::line_of(&piece.0), half: [hw, hw], lanes: k.lanes as u32, surface: c.s("surface").unwrap_or("").into(), context: true, ..Default::default() });
        }
    }
    w.ledger.observe("street pieces in the context ring beyond the map square", streets.iter().filter(|s| s.context).count());
    w.net = Net { edges, carriage: gx::empty(), shared: gx::empty(), kerbside: gx::empty(), outer: gx::empty() };
    w.map.streets = streets;
    Ok(())
}
