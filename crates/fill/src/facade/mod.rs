//! Facades: every wall run of every building cut into bays and openings (windows, doors, shop
//! fronts, garage doors) and facade elements (steps, fascia signs, gutters and downpipes, dormers,
//! and the kinds a place's observed buildings show at a measured share), by the facade table
//! (defs/fill/facade.toml) keyed on what is observed of each building. Also the envelope values the
//! drawing needs and nothing observes: the ground the building stands on, its ground floor's height,
//! its eaves' overhang and which of its holes are light wells. Openings and elements carry
//! filled_by = "facade", the building's attributes are listed in its `filled`; observed doors stay
//! as observed (a building with none gets one, marked filled).

mod elements;
mod openings;
mod spec;
mod walls;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result};
use map::layers::{Element, Opening};
use map::ledger::Ledger;
use map::schema::{Building, Door, Map, Pt, Terrain};
use openings::{door_on, DoorAt, On};
use spec::Spec;
use std::collections::BTreeMap;
use walls::{add, bodies, cross, dot, len, mul, open, perimeter, signed_area, sub, Body, Index, Run};

pub const FILLED_BY: &str = "facade";

/// the storeys laid on a body: the ground floor's height over its base, the storey height, how many
pub struct Storeys {
    pub floor: f64,
    pub h: f64,
    pub levels: usize,
}

/// what the facade fill gives one building
#[derive(Default)]
struct Filled {
    floor: Option<f64>,
    ground: Option<f64>,
    overhang: Option<f64>,
    wells: Option<Vec<usize>>,
    door: Option<Door>,
    openings: Vec<Opening>,
    elements: Vec<Element>,
    /// where the kinds filled at a share go
    anchors: Vec<Anchor>,
}

/// a place a kind filled at a share can go: the anchor kind, the point on the wall, out, the floor
/// it stands on (over the ground, and over the opening's base), its width, and the opening there
struct Anchor {
    at: &'static str,
    p: Pt,
    out: Pt,
    z: f64,
    floor: f64,
    width: f64,
    opening: Option<usize>,
}

pub fn run(map: &mut Map, ledger: &mut Ledger) -> Result<()> {
    let spec = Spec::load()?;
    let plinth = plinths(&spec)?;
    let index = Index::new(&map.buildings);
    let mut all = vec![];
    for (bi, b) in map.buildings.iter().enumerate() {
        let floor = match b.floor {
            Some(f) => f,
            None => *plinth.get(&b.class).with_context(|| format!("defs/{}.toml [class] has no {}", spec.floor.from, b.class))?,
        };
        all.push(building(&spec, &index, map, bi, floor));
    }
    let shares = measure(&spec, &map.buildings);
    let mut counts = BTreeMap::<String, usize>::new();
    for (bi, mut f) in all.into_iter().enumerate() {
        let b = &mut map.buildings[bi];
        apply_shares(&spec, &shares, b, &mut f);
        let mut mark = |what: &str| b.filled.push(what.into());
        if b.floor.is_none() {
            mark("floor");
        }
        if f.ground.is_some() && b.ground.is_none() {
            mark("ground");
        }
        if f.overhang.is_some() && b.overhang.is_none() {
            mark("overhang");
        }
        if f.wells.as_ref().is_some_and(|w| !w.is_empty()) {
            mark("wells");
        }
        b.floor = b.floor.or(f.floor);
        b.ground = b.ground.or(f.ground);
        b.overhang = b.overhang.or(f.overhang);
        if let Some(w) = f.wells {
            b.wells = w;
        }
        if let Some(d) = f.door {
            *counts.entry("door".into()).or_default() += 1;
            b.doors.push(d);
        }
        for o in &f.openings {
            *counts.entry(o.kind.clone()).or_default() += 1;
        }
        for e in &f.elements {
            *counts.entry(e.kind.clone()).or_default() += 1;
        }
        b.openings.extend(f.openings);
        b.elements.extend(f.elements);
    }
    for (k, n) in counts {
        ledger.infer(&format!("filled/facade/{k}"), n);
    }
    for ((kind, class), s) in shares {
        ledger.param(&format!("facade/share/{kind}/{class}"), serde_json::json!(s), true, 0);
    }
    Ok(())
}

/// each class's plinth, from the definition the storey counts were measured with
fn plinths(spec: &Spec) -> Result<BTreeMap<String, f64>> {
    let v = map::defs::raw(&spec.floor.from)?;
    let t = v.get("class").and_then(|c| c.as_table()).with_context(|| format!("defs/{}.toml has no [class]", spec.floor.from))?;
    Ok(t.iter().filter_map(|(k, c)| Some((k.clone(), c.get("plinth")?.as_float()?))).collect())
}

/// the mean of the ground under an outline's corners
fn ground(t: &Terrain, rings: &[Vec<Pt>]) -> Option<f64> {
    let gs: Vec<f64> = rings.iter().flat_map(|r| open(r)).map(|p| t.at(*p)).collect();
    (!gs.is_empty()).then(|| gs.iter().sum::<f64>() / gs.len() as f64)
}

/// how many storeys fit a body and how high each is
fn storeys(spec: &Spec, body: &Body, floor: f64) -> Storeys {
    let avail = body.eave - body.base - floor;
    let mut levels = body.levels.round().max(1.0);
    if avail / levels < spec.storey.least {
        levels = (avail / spec.storey.least).floor().max(0.0);
    }
    Storeys { floor, h: if levels > 0.0 { avail / levels } else { avail }, levels: levels as usize }
}

fn unit(d: Pt) -> Pt {
    let l = len(d);
    if l > 0.0 { mul(d, 1.0 / l) } else { [1.0, 0.0] }
}

/// the run whose outward side faces a point most squarely (long enough for a door and its piers,
/// and not against another building)
fn facing(runs: &[Run], target: Pt, width: f64, spec: &Spec, open: &dyn Fn(&Run) -> bool) -> Option<usize> {
    runs.iter()
        .enumerate()
        .filter(|(_, r)| r.ring == 0 && r.len() >= width + 2.0 * spec.pier && open(r))
        .map(|(k, r)| {
            let (p, _, o, _, _) = r.at(r.len() / 2.0);
            (k, dot(o, unit(sub(target, p))))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
}

/// where a door-less building's door faces: an outbuilding its lot's house, others the nearest street
fn door_target(map: &Map, bi: usize) -> Option<Pt> {
    let b = &map.buildings[bi];
    let c = centroid(&b.rings);
    let house = map.lots.iter().find(|l| l.buildings.contains(&bi)).and_then(|l| l.house).filter(|&h| h != bi);
    if let (Some(h), "outbuilding") = (house, b.class.as_str()) {
        return Some(centroid(&map.buildings[h].rings));
    }
    let mut best: Option<(f64, Pt)> = None;
    for s in &map.streets {
        for w in s.line.windows(2) {
            let (q, _) = walls::closest(c, w[0], w[1]);
            let d = len(sub(q, c));
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, q));
            }
        }
    }
    best.map(|b| b.1)
}

fn centroid(rings: &[Vec<Pt>]) -> Pt {
    let r = rings.first().map(|r| open(r)).unwrap_or(&[]);
    let n = r.len().max(1) as f64;
    r.iter().fold([0.0, 0.0], |a, p| add(a, mul(*p, 1.0 / n)))
}

fn building(spec: &Spec, index: &Index, map: &Map, bi: usize, floor: f64) -> Filled {
    let b = &map.buildings[bi];
    let mut f = Filled { floor: Some(floor), ..Default::default() };
    f.ground = b.ground.or_else(|| map.terrain.as_ref().and_then(|t| ground(t, &b.rings)));
    let pitched = |roof: &str, rise: f64| rise > 0.0 && !spec.roof.no_eaves.iter().any(|r| r == roof);
    let bs = bodies(b);
    if bs.iter().any(|x| pitched(x.roof, x.ridge - x.eave)) {
        f.overhang = Some(spec.roof.overhang);
    }
    f.wells = Some(wells(spec, b));
    // a building with no door gets one, on its ground body
    let mut doors: Vec<Door> = b.doors.clone();
    if doors.is_empty() {
        let size = spec.added_door.get(&b.class).unwrap_or(&spec.added_door["default"]);
        if let (Some(body), Some(target)) = (bs.iter().find(|x| x.grounded), door_target(map, bi)) {
            let runs = walls::runs(body, spec.run_turn);
            let height = body.base + floor + size.height;
            let open = |r: &Run| {
                let (p, _, o, _, _) = r.at(r.len() / 2.0);
                !index.against(bi, body.part, add(p, mul(o, spec.neighbour.party)), body.base, height)
            };
            if let Some(k) = facing(&runs, target, size.width, spec, &open) {
                let r = &runs[k];
                let (p, _, o, _, _) = r.at(r.len() / 2.0);
                let d = Door { p, dir: o, width: size.width, height: size.height, kind: size.kind.clone(), inferred: true, filled_by: FILLED_BY.into() };
                doors.push(d.clone());
                f.door = Some(d);
            }
        }
    }
    // each door on the ground body whose walls pass nearest it
    let near = |body: &Body, p: Pt| body.rings.iter().flat_map(|r| r.windows(2)).map(|s| len(sub(walls::closest(p, s[0], s[1]).0, p))).fold(f64::INFINITY, f64::min);
    let door_body: Vec<Option<usize>> = doors.iter().map(|d| (0..bs.len()).filter(|&k| bs[k].grounded).min_by(|&x, &y| near(&bs[x], d.p).total_cmp(&near(&bs[y], d.p)))).collect();
    for (k, body) in bs.iter().enumerate() {
        let mine: Vec<&Door> = doors.iter().zip(&door_body).filter(|(_, o)| **o == Some(k)).map(|(d, _)| d).collect();
        lay(spec, index, map, bi, body, &mine, if body.grounded { floor } else { 0.0 }, &mut f);
    }
    f
}

/// holes narrower than a courtyard: light wells
fn wells(spec: &Spec, b: &Building) -> Vec<usize> {
    (0..b.rings.len())
        .filter(|&i| {
            let r = open(&b.rings[i]);
            let hole = b.rings.iter().enumerate().any(|(j, o)| j != i && r.first().is_some_and(|p| walls::inside(std::slice::from_ref(o), *p)));
            let (a, p) = (signed_area(r).abs(), perimeter(r));
            hole && p > 0.0 && 4.0 * a / p < spec.roof.courtyard_width
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn lay(spec: &Spec, index: &Index, map: &Map, bi: usize, body: &Body, doors: &[&Door], floor: f64, f: &mut Filled) {
    let b = &map.buildings[bi];
    let st = storeys(spec, body, floor);
    let win = spec.window(b, body.material, st.levels as f64);
    let wall = spec.wall(body.material);
    let runs = walls::runs(body, spec.run_turn);
    let mut on_run: Vec<Vec<DoorAt>> = runs.iter().map(|_| vec![]).collect();
    for d in doors {
        if let Some((k, _, s)) = door_on(&runs, d.p) {
            on_run[k].push(DoorAt { along: s, door: d });
        }
    }
    let (eave, ridge) = (body.eave - body.base, body.ridge - body.base);
    let pitched = ridge > eave && !spec.roof.no_eaves.iter().any(|r| r == body.roof);
    let gabled = spec.roof.gable_forms.iter().any(|r| r == body.roof);
    let roof_storeys = b.roof_levels.unwrap_or(0.0) >= 1.0 && pitched;
    let ridge_dir = unit(body.roof_dir);
    // the roof's pitch: its rise over the half width across the ridge
    let across = [-ridge_dir[1], ridge_dir[0]];
    let ts: Vec<f64> = body.rings.iter().flatten().map(|p| dot(*p, across)).collect();
    let half = (ts.iter().cloned().fold(f64::MIN, f64::max) - ts.iter().cloned().fold(f64::MAX, f64::min)) / 2.0;
    let pitch = if half > 0.0 { (ridge - eave) / half } else { 0.0 };
    for (k, run) in runs.iter().enumerate() {
        let on = On { spec, index, bi, part: body.part, run, st: &st, win, wall, base: body.base };
        let here = &on_run[k];
        let shop = here.iter().any(|d| spec.shopfront.doors.contains(&d.door.kind));
        let mut ops = vec![];
        let front = if shop { on.shopfront(here, &mut ops) } else { None };
        if let Some((s0, s1, head)) = front {
            f.elements.push(elements::fascia(spec, b, run, s0, s1, body.base + head));
        }
        on.windows(here, front.is_some(), &mut ops);
        on.doors(here, &mut ops);
        // steps up to each door's floor from the ground outside it
        let first = f.openings.len();
        for (i, o) in ops.iter().enumerate().filter(|(_, o)| o.kind == "door") {
            let (p, _, out, _, _) = run.at(run_distance(run, o));
            let outside = add(p, mul(out, spec.steps.landing));
            let rise = match (map.terrain.as_ref(), f.ground) {
                (Some(t), Some(g)) => g + body.base + o.sill - t.at(outside),
                _ => body.base + o.sill,
            };
            f.elements.extend(elements::steps(spec, p, out, o.width, rise));
            f.anchors.push(Anchor { at: "doors", p, out, z: body.base + o.sill, floor: o.sill, width: o.width, opening: Some(first + i) });
        }
        for (i, o) in ops.iter().enumerate().filter(|(_, o)| o.kind == "window") {
            let s = run_distance(run, o);
            let (p, _, out, _, _) = run.at(s);
            let level = ((o.sill - st.floor) / st.h).floor();
            let floor = st.floor + level * st.h;
            let a = |at| Anchor { at, p, out, z: body.base + floor, floor, width: o.width, opening: Some(first + i) };
            f.anchors.push(a("windows"));
            if level >= 1.0 {
                f.anchors.push(a("upper_windows"));
            }
        }
        if !here.is_empty() {
            let (p, _, out, _, _) = run.at(run.len() / 2.0);
            for l in 0..st.levels {
                let floor = st.floor + l as f64 * st.h;
                f.anchors.push(Anchor { at: "street_run", p, out, z: body.base + floor, floor, width: run.len(), opening: None });
            }
        }
        // the roof over the run: a gable end (across the ridge) or an eave
        let rd = run.dir();
        let gable = gabled && cross(rd, ridge_dir).abs() > dot(rd, ridge_dir).abs();
        let (mid, _, out, _, _) = run.at(run.len() / 2.0);
        let party = index.against(bi, body.part, add(mid, mul(out, spec.neighbour.party)), body.eave - spec.gutter.size, body.eave);
        if roof_storeys && gable && !party {
            on.gable(eave, ridge, &mut ops);
        }
        if pitched && !gable && !party {
            elements::gutters(spec, run, body.eave, f.overhang.unwrap_or(0.0), &mut f.elements);
            if roof_storeys && run.ring == 0 {
                elements::dormers(spec, run, win, body.eave, pitch, &win.frame, &mut f.elements);
            }
        }
        f.openings.extend(ops);
    }
}

/// an opening's distance along its run
fn run_distance(run: &Run, o: &Opening) -> f64 {
    let mut before = 0.0;
    for &e in &run.edges {
        if e % run.r.len() == o.edge {
            return before + o.along;
        }
        before += run.edge(e).2;
    }
    o.along
}

/// for each kind filled at a share and each class: the share of the class's buildings holding an
/// observed one
fn measure(spec: &Spec, bs: &[Building]) -> BTreeMap<(String, String), f64> {
    let mut out = BTreeMap::new();
    let mut classes = BTreeMap::<&str, usize>::new();
    for b in bs {
        *classes.entry(&b.class).or_default() += 1;
    }
    for sh in &spec.share {
        for (class, n) in &classes {
            let has = bs.iter().filter(|b| b.class == *class).filter(|b| observed(b, &sh.kind, sh.attr.as_deref())).count();
            out.insert((sh.kind.clone(), class.to_string()), has as f64 / *n as f64);
        }
    }
    out
}

fn observed(b: &Building, kind: &str, attr: Option<&str>) -> bool {
    match attr {
        Some(a) => b.openings.iter().any(|o| o.filled_by.is_empty() && o.attrs.contains_key(a)),
        None => b.elements.iter().any(|e| e.filled_by.is_empty() && e.kind == kind),
    }
}

/// where at least half the class's buildings hold an observed one, the others get one at each anchor
fn apply_shares(spec: &Spec, shares: &BTreeMap<(String, String), f64>, b: &Building, f: &mut Filled) {
    for sh in &spec.share {
        let s = shares.get(&(sh.kind.clone(), b.class.clone())).copied().unwrap_or(0.0);
        if s < 0.5 || observed(b, &sh.kind, sh.attr.as_deref()) {
            continue;
        }
        if let Some(a) = &sh.attr {
            for o in f.openings.iter_mut().filter(|o| o.kind == "window") {
                o.attrs.insert(a.clone(), "yes".into());
            }
            continue;
        }
        for a in f.anchors.iter().filter(|x| x.at == sh.anchor) {
            f.elements.push(elements::shared(&sh.kind, a.p, a.out, a.z, [a.width + sh.size[0], sh.size[1], sh.size[2]]));
            // a window opening onto it becomes a glazed door down to its floor
            if let (Some(leaf), Some(o)) = (&sh.opens, a.opening.and_then(|k| f.openings.get_mut(k))) {
                if o.kind == "window" {
                    let (head, panes) = (o.sill + o.height, o.attrs.get("panes").cloned().unwrap_or_default());
                    (o.kind, o.sill, o.height) = ("door".into(), a.floor, head - a.floor);
                    o.attrs.insert("leaf".into(), leaf.clone());
                    o.attrs.insert("panels".into(), panes);
                    o.attrs.remove("sill");
                    if let Some(c) = o.attrs.get("frame_colour").cloned() {
                        o.attrs.insert("colour".into(), c);
                    }
                }
            }
        }
    }
}
