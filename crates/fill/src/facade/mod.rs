mod elements;
mod entrances;
mod openings;
mod ornament;
mod spec;
mod walls;

use anyhow::{Context, Result};
use map::layers::{Element, Opening};
use map::ledger::Ledger;
use map::schema::{Building, Door, Lot, Map, Pt, Terrain};
use openings::{door_on, DoorAt, On};
use spec::Spec;
use std::collections::BTreeMap;
use walls::{add, bodies, cross, dot, len, mul, open, perimeter, signed_area, sub, Body, Index, Run};

pub const FILLED_BY: &str = "facade";

pub struct Storeys {
    pub floor: f64,
    pub h: f64,
    pub levels: usize,
}

#[derive(Default)]
struct Filled {
    floor: Option<f64>,
    ground: Option<f64>,
    overhang: Option<f64>,
    wells: Option<Vec<usize>>,
    doors: Vec<Door>,
    openings: Vec<Opening>,
    elements: Vec<Element>,
    anchors: Vec<Anchor>,
}

struct Anchor {
    at: &'static str,
    p: Pt,
    out: Pt,
    z: f64,
    floor: f64,
    width: f64,
    opening: Option<usize>,
}

pub fn run(map: &mut Map, ledger: &mut Ledger, _country: Option<&str>) -> Result<()> {
    let spec = Spec::load()?;
    let plinth = plinths(&spec)?;
    let index = Index::new(&map.buildings);
    let back = entrances::back_share(&spec, map);
    ledger.param("facade/back_door_share", serde_json::json!(back), true, 0);
    let mut lot_of = vec![None; map.buildings.len()];
    for (li, l) in map.lots.iter().enumerate() {
        for &b in &l.buildings {
            if let Some(x) = lot_of.get_mut(b) {
                *x = Some(li);
            }
        }
    }
    use rayon::prelude::*;
    let floors: Vec<f64> = map
        .buildings
        .iter()
        .map(|b| match b.floor {
            Some(f) => Ok(f),
            None => plinth.get(&b.class).copied().with_context(|| format!("defs/{}.toml [class] has no {}", spec.floor.from, b.class)),
        })
        .collect::<Result<_>>()?;
    let all: Vec<Filled> = floors
        .par_iter()
        .enumerate()
        .map(|(bi, &floor)| {
            let at = At { spec: &spec, index: &index, map, bi, lot: lot_of[bi].map(|l| &map.lots[l]), back };
            building(&at, floor)
        })
        .collect();
    let shares = measure(&spec, &map.buildings);
    let climate = map.meta.fabric.climate_biome.clone();
    let lot_porches: Vec<bool> = lot_of
        .iter()
        .map(|ol| ol.is_some_and(|l| map.lots[l].facts.get("porches").and_then(|v| v.parse::<f64>().ok()).is_some_and(|n| n >= 1.0)))
        .collect();
    let mut porch_facts_n = 0usize;
    let roads = crate::common::carriageways(map);
    let boxes = map::gx::PolyBoxes::of(&roads);
    let mut counts = BTreeMap::<String, usize>::new();
    for (bi, mut f) in all.into_iter().enumerate() {
        let primary_dir = primary_facade_dir(map, bi);
        let b = &mut map.buildings[bi];
        let used_porch = apply_shares(&spec, &shares, primary_dir, b, &mut f, false, lot_porches[bi], climate.as_deref());
        f.elements.retain(|e| {
            use crate::common::{p, rect};
            use geo::Intersects;
            use map::gx;
            if !matches!(e.kind.as_str(), "porch" | "vestibule" | "bay_window" | "loading_dock") || e.z > 2.5 {
                return true;
            }
            let dir = gx::norm(p(e.dir));
            let centre = gx::add(p(e.p), gx::mul(dir, e.size[1] * 0.5));
            let footprint = gx::poly_of(&vec![rect(centre, dir, e.size[0], e.size[1])]);
            !boxes.near(&footprint).intersects(&footprint)
        });
        if used_porch && f.elements.iter().any(|e| e.kind == "porch") {
            porch_facts_n += 1;
        }
        if !b.attrs.contains_key("wall_finish") {
            let fin = &spec.finish;
            let finish = match b.wall_material.as_str() {
                "brick" if b.year.is_some_and(|y| y < fin.solid_brick_before) => Some(&fin.solid_bond),
                "stone" if b.levels < fin.ashlar_levels => Some(&fin.rubble),
                _ => None,
            };
            if let Some(x) = finish {
                b.attrs.insert("wall_finish".into(), x.clone());
                b.filled.push("wall_finish".into());
            }
        }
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
        for d in f.doors {
            *counts.entry(format!("added_door/{}", d.kind)).or_default() += 1;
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
        if b.class == "house"
            && b.year.is_none_or(|y| y < 1975)
            && matches!(b.roof.as_str(), "gabled" | "hipped" | "half-hipped" | "gambrel" | "mansard" | "saltbox")
            && b.ridge > b.eave + 0.5
            && !b.elements.iter().any(|e| e.kind == "chimney")
            && share_roll(b, "chimney") < 0.72
        {
            let c = centroid(&b.rings);
            let rd = unit(b.roof_dir);
            let sign = if share_roll(b, "chimney_side") < 0.5 { 1.0 } else { -1.0 };
            let p = add(c, mul(rd, sign * 1.4));
            if walls::inside(&b.rings, p) {
                b.elements.push(elements::shared("chimney", p, rd, b.ridge - b.base - 0.15, [0.68, 0.54, 1.05]));
                *counts.entry("chimney".into()).or_default() += 1;
            }
        }
    }
    for (k, n) in counts {
        let tier = if shares.iter().any(|((sk, _), v)| sk == &k && *v >= 0.25) {
            crate::signals::Tier::SiteObservedDist
        } else if climate.is_some() {
            crate::signals::Tier::FabricPrior
        } else {
            crate::signals::Tier::GlobalDefault
        };
        crate::signals::record_provenance(ledger, "facade", &k, tier, n);
        ledger.infer(&format!("filled/facade/{k}"), n);
    }
    crate::signals::record_provenance(
        ledger,
        "facade",
        "lot_facts_porch",
        crate::signals::Tier::SiteObservedDist,
        porch_facts_n,
    );
    for ((kind, class), s) in shares {
        ledger.param(&format!("facade/share/{kind}/{class}"), serde_json::json!(s), true, 0);
    }
    Ok(())
}

fn plinths(spec: &Spec) -> Result<BTreeMap<String, f64>> {
    let v = map::defs::raw(&spec.floor.from)?;
    let t = v.get("class").and_then(|c| c.as_table()).with_context(|| format!("defs/{}.toml has no [class]", spec.floor.from))?;
    Ok(t.iter().filter_map(|(k, c)| Some((k.clone(), c.get("plinth")?.as_float()?))).collect())
}

fn ground(t: &Terrain, rings: &[Vec<Pt>]) -> Option<f64> {
    let gs: Vec<f64> = rings.iter().flat_map(|r| open(r)).map(|p| t.at(*p)).collect();
    (!gs.is_empty()).then(|| gs.iter().sum::<f64>() / gs.len() as f64)
}

fn storeys(spec: &Spec, body: &Body, floor: f64) -> Storeys {
    let avail = body.eave - body.base - floor;
    let mut levels = body.levels.round().max(1.0);
    if avail / levels < spec.storey.least {
        levels = (avail / spec.storey.least).floor().max(0.0);
    }
    Storeys { floor, h: if levels > 0.0 { avail / levels } else { avail }, levels: levels as usize }
}

pub(crate) fn unit(d: Pt) -> Pt {
    let l = len(d);
    if l > 0.0 { mul(d, 1.0 / l) } else { [1.0, 0.0] }
}

pub(crate) fn door_target(map: &Map, bi: usize) -> Option<Pt> {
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

pub(crate) fn centroid(rings: &[Vec<Pt>]) -> Pt {
    let r = rings.first().map(|r| open(r)).unwrap_or(&[]);
    let n = r.len().max(1) as f64;
    r.iter().fold([0.0, 0.0], |a, p| add(a, mul(*p, 1.0 / n)))
}

struct At<'a> {
    spec: &'a Spec,
    index: &'a Index,
    map: &'a Map,
    bi: usize,
    lot: Option<&'a Lot>,
    back: f64,
}

fn building(at: &At, floor: f64) -> Filled {
    let (spec, index, map, bi) = (at.spec, at.index, at.map, at.bi);
    let b = &map.buildings[bi];
    let mut f = Filled::default();
    f.ground = b.ground.or_else(|| map.terrain.as_ref().and_then(|t| ground(t, &b.rings)));
    let floor = match (b.floor, map.terrain.as_ref(), f.ground) {
        (None, Some(t), Some(g)) => {
            let c = centroid(&b.rings);
            let front_pts: Vec<Pt> = b
                .doors
                .iter()
                .filter(|d| matches!(d.kind.as_str(), "front" | "shop" | "main" | "entrance" | "default" | ""))
                .map(|d| d.p)
                .collect();
            let street_z = if !front_pts.is_empty() {
                front_pts.iter().map(|p| t.at(*p)).sum::<f64>() / front_pts.len() as f64
            } else if let Some(tgt) = door_target(map, bi) {
                let fd = unit(sub(tgt, c));
                let mut sum = 0.0;
                let mut cnt = 0usize;
                for r in &b.rings {
                    for p in open(r) {
                        if dot(sub(*p, c), fd) >= 0.0 {
                            sum += t.at(*p);
                            cnt += 1;
                        }
                    }
                }
                if cnt > 0 { sum / cnt as f64 } else { g }
            } else {
                g
            };
            let max_df = if b.shop || matches!(b.class.as_str(), "commercial" | "retail" | "supermarket") { 0.35 } else { 0.65 };
            let door_floor = (street_z - g).clamp(0.0, max_df);
            let want = b.levels.round().max(1.0);
            let headroom = (b.eave.max(b.ridge) - b.base - want * spec.storey.least).max(floor);
            (floor + door_floor).min(headroom)
        }
        _ => floor,
    };
    f.floor = Some(floor);
    let pitched = |roof: &str, rise: f64| rise > 0.0 && !spec.roof.no_eaves.iter().any(|r| r == roof);
    let bs = bodies(b);
    if b.roof_faces.is_empty() && bs.iter().any(|x| pitched(x.roof, x.ridge - x.eave)) {
        f.overhang = Some(spec.roof.overhang);
    }
    f.wells = Some(wells(spec, b));
    if b.open {
        return f;
    }
    let mut doors: Vec<Door> = b.doors.clone();
    if !b.rings.is_empty() && bs.iter().any(|x| x.grounded) {
        let foot = Body { part: None, rings: &b.rings, base: b.base, eave: b.eave, ridge: b.ridge, levels: b.levels, roof: &b.roof, roof_dir: b.roof_dir, material: &b.wall_material, grounded: true };
        let size = spec.added_door.get(&b.class).unwrap_or(&spec.added_door["default"]);
        let g = entrances::Ground::new(spec, map, index, bi, &foot, floor + size.height);
        let area = foot.rings.iter().map(|r| signed_area(open(r))).sum::<f64>().abs();
        f.doors = entrances::added(spec, map, index, bi, &g, &doors, at.back, area);
        doors.extend(f.doors.iter().cloned());
    }
    let near = |body: &Body, p: Pt| body.rings.iter().flat_map(|r| r.windows(2)).map(|s| len(sub(walls::closest(p, s[0], s[1]).0, p))).fold(f64::INFINITY, f64::min);
    let door_body: Vec<Option<usize>> = doors.iter().map(|d| (0..bs.len()).filter(|&k| bs[k].grounded).min_by(|&x, &y| near(&bs[x], d.p).total_cmp(&near(&bs[y], d.p)))).collect();
    for (k, body) in bs.iter().enumerate() {
        let mine: Vec<&Door> = doors.iter().zip(&door_body).filter(|(_, o)| **o == Some(k)).map(|(d, _)| d).collect();
        lay(at, body, &mine, if body.grounded { floor } else { 0.0 }, &mut f);
    }
    f
}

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

fn lay(at: &At, body: &Body, doors: &[&Door], floor: f64, f: &mut Filled) {
    let (spec, index, map, bi) = (at.spec, at.index, at.map, at.bi);
    let b = &map.buildings[bi];
    let st = storeys(spec, body, floor);
    let win = spec.window(b, body.material, st.levels as f64);
    let wall = spec.wall(body.material);
    let runs = walls::runs(body, spec.run_turn);
    let ground_area = if body.grounded { body.rings.iter().map(|r| signed_area(open(r))).sum::<f64>().abs() } else { 0.0 };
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
    let across = [-ridge_dir[1], ridge_dir[0]];
    let ts: Vec<f64> = body.rings.iter().flatten().map(|p| dot(*p, across)).collect();
    let half = (ts.iter().cloned().fold(f64::MIN, f64::max) - ts.iter().cloned().fold(f64::MAX, f64::min)) / 2.0;
    let pitch = if half > 0.0 { (ridge - eave) / half } else { 0.0 };
    let rows = ornament::rows(spec, b, body, &st);
    let is_comm_front = !residential(b) && (b.shop || !b.business.is_empty() || spec.shopfront.front_only.contains(&b.class) || matches!(b.kind.as_str(), "retail" | "commercial" | "shop" | "supermarket" | "kiosk"));
    for (k, run) in runs.iter().enumerate() {
        let on = On { spec, index, bi, part: body.part, run, st: &st, win, wall, base: body.base };
        let here = &on_run[k];
        let street_facing = body.grounded && faces_street(at, run);
        let shop = here.iter().any(|d| spec.shopfront.doors.contains(&d.door.kind))
            || (is_comm_front && (!here.is_empty() || (street_facing && run.len() >= 2.2)));
        let mut ops = vec![];
        let fronts = if shop { on.shopfront(here, residential(b), &mut ops) } else { vec![] };
        let mut primary_fascia = 0usize;
        if fronts.len() > 1 && b.business.len() <= 1 && !here.is_empty() {
            primary_fascia = fronts
                .iter()
                .enumerate()
                .min_by(|(_, (a0, a1, _)), (_, (b0, b1, _))| {
                    let ma = (a0 + a1) * 0.5;
                    let mb = (b0 + b1) * 0.5;
                    let da = here.iter().map(|d| (d.along - ma).abs()).fold(f64::INFINITY, f64::min);
                    let db = here.iter().map(|d| (d.along - mb).abs()).fold(f64::INFINITY, f64::min);
                    da.total_cmp(&db)
                })
                .map_or(0, |(idx, _)| idx);
        }
        for (fi, &(s0, s1, head)) in fronts.iter().enumerate() {
            let show_text = b.business.len() > 1 || fi == primary_fascia;
            f.elements.push(elements::fascia(spec, b, run, s0, s1, body.base + head, show_text, k * 16 + fi));
        }
        on.doors(b, here, &mut ops);
        let first = f.openings.len();
        for (i, o) in ops.iter().enumerate().filter(|(_, o)| o.kind == "door") {
            let (p, _, out, _, _) = run.at(run_distance(run, o));
            let outside = add(p, mul(out, spec.steps.landing));
            let rise = match (map.terrain.as_ref(), f.ground) {
                (Some(t), Some(g)) => g + body.base + o.sill - t.at(outside),
                _ => body.base + o.sill,
            };
            let max_depth = clear_step_depth(map, p, out);
            f.elements.extend(elements::steps(spec, p, out, o.width, body.base + o.sill, rise, max_depth));
            let d_kind = o.attrs.get("door").map(String::as_str).unwrap_or("");
            f.anchors.push(Anchor { at: "doors", p, out, z: body.base + o.sill, floor: o.sill, width: o.width, opening: Some(first + i) });
            if matches!(d_kind, "front" | "shop" | "main" | "entrance" | "default" | "") {
                f.anchors.push(Anchor { at: "front_doors", p, out, z: body.base + o.sill, floor: o.sill, width: o.width, opening: Some(first + i) });
            }
        }
        for o in ops.iter().filter(|o| o.kind == "door" || o.kind == "garage_door") {
            let (p, _, out, _, _) = run.at(run_distance(run, o));
            f.elements.extend(elements::at_door(spec, b, p, out, o, ground_area));
        }
        if !fronts.is_empty() {
            for &(s0, s1, _) in &fronts {
                let (p, _, out, _, _) = run.at((s0 + s1) * 0.5);
                f.anchors.push(Anchor { at: "ground_street_run", p, out, z: body.base + st.floor, floor: st.floor, width: s1 - s0, opening: None });
            }
        }
        if !here.is_empty() {
            let (p, _, out, _, _) = run.at(run.len() / 2.0);
            for l in 0..st.levels {
                let floor = st.floor + l as f64 * st.h;
                f.anchors.push(Anchor { at: "street_run", p, out, z: body.base + floor, floor, width: run.len(), opening: None });
                if l == 0 && fronts.is_empty() {
                    f.anchors.push(Anchor { at: "ground_street_run", p, out, z: body.base + floor, floor, width: run.len(), opening: None });
                }
            }
        }
        let rd = run.dir();
        let gable = gabled && cross(rd, ridge_dir).abs() > dot(rd, ridge_dir).abs();
        let (mid, _, out, _, _) = run.at(run.len() / 2.0);
        let party = index.against(bi, body.part, add(mid, mul(out, spec.neighbour.party)), body.eave - spec.gutter.size, body.eave);
        let dress = ornament::Wall { spec, index, bi, body, st: &st, gable: pitched && gable, pitched };
        for o in &rows {
            dress.dress(o, run, &ops, &mut f.elements);
        }
        if pitched && !gable && !party {
            elements::gutters(spec, b, run, body.eave, f.overhang.unwrap_or(0.0), &mut f.elements);
            if roof_storeys && run.ring == 0 {
                elements::dormers(spec, run, body.rings, win, body.eave, pitch, ridge - eave, !gabled, &win.frame, &mut f.elements);
            }
        }
        f.openings.extend(ops);
    }
}

fn faces_street(at: &At, run: &Run) -> bool {
    let (_, reach) = at.spec.opening_share(&at.map.buildings[at.bi], 0.0);
    for s in [0.25, 0.5, 0.75].map(|q| q * run.len()) {
        let (p, _, out, _, _) = run.at(s);
        if at.lot.is_some_and(|l| l.frontage.iter().flat_map(|f| f.windows(2)).any(|seg| len(sub(walls::closest(p, seg[0], seg[1]).0, p)) <= reach + 2.0 && dot(sub(walls::closest(p, seg[0], seg[1]).0, p), out) > 0.0)) {
            return true;
        }
        for st in &at.map.streets {
            if st.context {
                continue;
            }
            let outer = (st.half[0] + st.verge[0] + st.sidewalk[0]).max(st.half[1] + st.verge[1] + st.sidewalk[1]);
            for w in st.line.windows(2) {
                let (q, _) = walls::closest(p, w[0], w[1]);
                let v = sub(q, p);
                let d = len(v);
                if d <= reach + outer + 6.0 && (d < 1e-4 || dot(mul(v, 1.0 / d), out) > 0.25) {
                    return true;
                }
            }
        }
    }
    false
}

fn clear_step_depth(map: &Map, p: Pt, out: Pt) -> f64 {
    let mut lim = 4.0f64;
    for st in &map.streets {
        if st.context {
            continue;
        }
        let hw = st.half[0].max(st.half[1]);
        for w in st.line.windows(2) {
            let (q, _) = walls::closest(p, w[0], w[1]);
            let v = sub(q, p);
            let d = len(v);
            if d > 0.0 && dot(v, out) > 0.0 {
                let clear = d - hw - 0.35;
                if clear < lim {
                    lim = clear;
                }
            }
        }
    }
    lim.max(0.0)
}

fn separation(at: &At, body: &Body, run: &Run, lo: f64, hi: f64, street_facing: bool) -> f64 {
    let (_, reach) = at.spec.opening_share(&at.map.buildings[at.bi], 0.0);
    let tol = at.spec.neighbour.party;
    let frontage = |a: Pt, c: Pt| {
        let m = mul(add(a, c), 0.5);
        at.lot.is_some_and(|l| l.frontage.iter().flat_map(|f| f.windows(2)).any(|s| len(sub(walls::closest(m, s[0], s[1]).0, m)) <= tol))
    };
    let mut least = reach;
    for s in [0.25, 0.5, 0.75].map(|q| q * run.len()) {
        let (p, _, out, _, _) = run.at(s);
        let q = add(p, mul(out, 2.0 * reach));
        if let Some(d) = at.index.hit(at.bi, body.part, p, q, body.base + lo, body.base + hi, &|o| at.lot.is_none_or(|l| l.buildings.contains(&o))) {
            least = least.min(d / 2.0);
        }
        if !street_facing && at.map.buildings[at.bi].class != "civic" {
            if let Some(l) = at.lot {
                if let Some(d) = walls::ray(&l.rings, p, add(p, mul(out, reach)), &|a, c| !frontage(a, c)) {
                    least = least.min(d);
                }
            }
        }
    }
    least
}

fn residential(b: &Building) -> bool {
    matches!(b.class.as_str(), "house" | "apartments") || b.use_ == "residential"
}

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

fn share_roll(b: &Building, kind: &str) -> f64 {
    let c = centroid(&b.rings);
    let mut h: u64 = (b.id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ ((c[0].to_bits()).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        ^ ((c[1].to_bits()).wrapping_mul(0x94D0_49BB_1331_11EB));
    for byte in kind.bytes() {
        h = h.wrapping_mul(31).wrapping_add(byte as u64);
    }
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    (h % 10_000) as f64 / 10_000.0
}

fn primary_facade_dir(map: &Map, bi: usize) -> Option<Pt> {
    let b = &map.buildings[bi];
    if let Some(d) = b.doors.iter().find(|d| matches!(d.kind.as_str(), "front" | "shop" | "main" | "entrance" | "default" | "")) {
        return Some(unit(d.dir));
    }
    let c = centroid(&b.rings);
    door_target(map, bi).map(|q| unit(sub(q, c)))
}

fn apply_shares(
    spec: &Spec,
    shares: &BTreeMap<(String, String), f64>,
    primary_dir: Option<Pt>,
    b: &Building,
    f: &mut Filled,
    window_phase: bool,
    lot_has_porch: bool,
    climate_biome: Option<&str>,
) -> bool {
    let era = spec.era(b.year);
    let mut done_kinds = std::collections::BTreeSet::<String>::new();
    let mut used_lot_porch = false;
    let is_shop = b.shop || !b.business.is_empty() || spec.shopfront.front_only.contains(&b.class) || matches!(b.kind.as_str(), "retail" | "commercial" | "shop" | "supermarket" | "kiosk");
    for sh in &spec.share {
        let is_win_share = sh.attr.is_some() || matches!(sh.anchor.as_str(), "windows" | "upper_windows" | "ground_windows");
        if is_win_share != window_phase {
            continue;
        }
        if done_kinds.contains(&sh.kind) || observed(b, &sh.kind, sh.attr.as_deref()) {
            continue;
        }
        if sh.shop_only && !is_shop {
            continue;
        }
        if !sh.when.matches(b, era, &b.wall_material, &b.roof, b.levels) {
            continue;
        }
        let obs = shares.get(&(sh.kind.clone(), b.class.clone())).copied().unwrap_or(0.0);
        let mut prob = if obs >= 0.25 { obs.max(sh.default_share) } else { sh.default_share };
        if sh.kind == "porch" && lot_has_porch {
            prob = 1.0;
        } else if matches!(sh.kind.as_str(), "shutters" | "awning" | "canopy") {
            match climate_biome {
                Some("mediterranean" | "arid") => prob = (prob * 1.25).clamp(0.0, 0.95),
                Some("polar") => prob *= 0.65,
                _ => {}
            }
        }
        if prob <= 0.0 {
            continue;
        }
        done_kinds.insert(sh.kind.clone());
        if !(sh.kind == "porch" && lot_has_porch) && share_roll(b, &sh.kind) >= prob {
            continue;
        }
        if sh.kind == "porch" && lot_has_porch {
            used_lot_porch = true;
        }
        if let Some(a) = &sh.attr {
            const SHUTTERS: &[&str] = &["#3e5b4c", "#46586e", "#383c42", "#5b4636", "#6e3934", "#5a6c5a"];
            let sc = SHUTTERS[(share_roll(b, "shutter_colour") * SHUTTERS.len() as f64) as usize % SHUTTERS.len()];
            for o in f.openings.iter_mut().filter(|o| matches!(o.kind.as_str(), "window" | "broken_window")) {
                o.attrs.insert(a.clone(), "yes".into());
                if a == "shutters" {
                    o.attrs.insert("shutter_colour".into(), sc.into());
                }
            }
            continue;
        }
        let mut count = 0usize;
        let wall_top = b.eave;
        for a in f.anchors.iter().filter(|x| x.at == sh.anchor) {
            if sh.kind == "balcony" && primary_dir.is_some_and(|pd| dot(a.out, pd).abs() < 0.5) {
                continue;
            }
            if sh.max_per_building > 0 && count >= sh.max_per_building {
                break;
            }
            let z = a.z + sh.z_offset;
            if z + 0.2 > wall_top || (sh.size[2] > 0.0 && z + sh.size[2] > wall_top + 0.25) {
                continue;
            }
            let mut h = if sh.size[2] > 0.0 { sh.size[2] } else { (wall_top - a.z).max(3.0) };
            let w = (a.width + sh.size[0]).max(0.3);
            if matches!(sh.kind.as_str(), "awning" | "canopy") {
                let ceiling = b
                    .elements
                    .iter()
                    .chain(f.elements.iter())
                    .filter(|e| e.kind == "sign" && dot(e.dir, a.out) > 0.5 && len(sub(e.p, a.p)) < (w + e.size[0]) * 0.55 + 0.5)
                    .map(|e| e.z)
                    .fold(f64::INFINITY, f64::min);
                if ceiling.is_finite() {
                    let cap_top = ceiling - 0.10;
                    if cap_top <= a.z + 2.05 {
                        continue;
                    }
                    h = h.min(cap_top - z);
                    if h < 0.15 {
                        continue;
                    }
                }
            }
            f.elements.push(elements::shared(&sh.kind, a.p, a.out, z, [w, sh.size[1], h]));
            count += 1;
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
    used_lot_porch
}

fn opening_roll(b: &Building, key: &str, s: f64, storey: usize) -> f64 {
    let mut h: u64 = (b.id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ s.to_bits().wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ (storey as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
    for byte in key.bytes() {
        h = h.wrapping_mul(31).wrapping_add(byte as u64);
    }
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    (h % 10_000) as f64 / 10_000.0
}

pub mod rooms {
    use super::*;

    pub const NAME: &str = "facade/rooms";

    pub fn run(map: &mut Map, ledger: &mut Ledger) -> Result<()> {
        let spec = Spec::load()?;
        let index = Index::new(&map.buildings);
        let shares = measure(&spec, &map.buildings);
        let climate = map.meta.fabric.climate_biome.clone();
        let mut lot_of = vec![None; map.buildings.len()];
        for (li, l) in map.lots.iter().enumerate() {
            for &b in &l.buildings {
                if let Some(x) = lot_of.get_mut(b) {
                    *x = Some(li);
                }
            }
        }
        let mut it_of = vec![None; map.buildings.len()];
        for (ii, it) in map.interiors.iter().enumerate() {
            if let Some(slot) = it_of.get_mut(it.building) {
                *slot = Some(ii);
            }
        }
        use rayon::prelude::*;
        let per_building: Vec<Filled> = (0..map.buildings.len())
            .into_par_iter()
            .map(|bi| {
                let b = &map.buildings[bi];
                let mut f = Filled::default();
                if b.open {
                    return f;
                }
                let at = At { spec: &spec, index: &index, map, bi, lot: lot_of[bi].map(|l| &map.lots[l]), back: 0.0 };
                let floor = b.floor.unwrap_or(0.0);
                let bs = bodies(b);
                let near = |body: &Body, p: Pt| body.rings.iter().flat_map(|r| r.windows(2)).map(|s| len(sub(walls::closest(p, s[0], s[1]).0, p))).fold(f64::INFINITY, f64::min);
                let door_body: Vec<Option<usize>> = b.doors.iter().map(|d| (0..bs.len()).filter(|&k| bs[k].grounded).min_by(|&x, &y| near(&bs[x], d.p).total_cmp(&near(&bs[y], d.p)))).collect();
                let it = it_of[bi].and_then(|ii| map.interiors.get(ii));
                let allow_broken = b.year.is_none_or(|y| y < 1975) || matches!(b.class.as_str(), "industrial" | "commercial" | "outbuilding");
                for (bk, body) in bs.iter().enumerate() {
                    let st = storeys(&spec, body, if body.grounded { floor } else { 0.0 });
                    let win = spec.window(b, body.material, st.levels as f64);
                    let wall = spec.wall(body.material);
                    let runs = walls::runs(body, spec.run_turn);
                    let mine: Vec<&Door> = b.doors.iter().zip(&door_body).filter(|(_, o)| **o == Some(bk)).map(|(d, _)| d).collect();
                    let mut on_run: Vec<Vec<DoorAt>> = runs.iter().map(|_| vec![]).collect();
                    for d in &mine {
                        if let Some((k, _, s)) = door_on(&runs, d.p) {
                            on_run[k].push(DoorAt { along: s, door: d });
                        }
                    }
                    let (eave, ridge) = (body.eave - body.base, body.ridge - body.base);
                    let pitched = ridge > eave && !spec.roof.no_eaves.iter().any(|r| r == body.roof);
                    let gabled = spec.roof.gable_forms.iter().any(|r| r == body.roof);
                    let roof_storeys = b.roof_levels.unwrap_or(0.0) >= 1.0 && pitched;
                    let ridge_dir = unit(body.roof_dir);
                    for (rk, run) in runs.iter().enumerate() {
                        let on = On { spec: &spec, index: &index, bi, part: body.part, run, st: &st, win, wall, base: body.base };
                        let here = &on_run[rk];
                        let on_wall = |o: &Opening| o.part == body.part && o.ring == run.ring
                            && run.edges.iter().any(|e| e % run.r.len() == o.edge);
                        let taken: Vec<(f64, f64, f64, f64)> = b
                            .openings
                            .iter()
                            .filter(|o| on_wall(o))
                            .map(|o| {
                                let s = run_distance(run, o);
                                (s - o.width * 0.5, s + o.width * 0.5, o.sill, o.sill + o.height)
                            })
                            .collect();
                        let has_shop = !residential(b) && b.openings.iter().any(|o| o.kind == "shopfront" && on_wall(o));
                        let street_facing = faces_street(&at, run);
                        let blank_ground = body.grounded && here.is_empty() && !street_facing && spec.shopfront.front_only.contains(&b.class);
                        let share = |lo: f64, hi: f64| spec.opening_share(b, separation(&at, body, run, lo, hi, street_facing)).0;
                        let roll = |key: &str, s: f64, lvl: usize| opening_roll(b, key, s + (rk as f64) * 97.0, lvl);
                        let mut ops = vec![];
                        on.windows(here, has_shop, blank_ground, &taken, it, allow_broken, &share, &roll, &mut ops);
                        let rd = run.dir();
                        let gable = gabled && cross(rd, ridge_dir).abs() > dot(rd, ridge_dir).abs();
                        let (mid, _, out, _, _) = run.at(run.len() / 2.0);
                        let party = index.against(bi, body.part, add(mid, mul(out, spec.neighbour.party)), body.eave - spec.gutter.size, body.eave);
                        if roof_storeys && gable && !party {
                            on.gable(eave, ridge, &mut ops);
                        }
                        if !party && eave >= 2.2 && run.len() >= 1.6 && matches!(b.class.as_str(), "house" | "apartments" | "commercial" | "industrial" | "outbuilding") {
                            if pitched && gable && opening_roll(b, "roof_vent", rk as f64, bk) < spec.rooms.roof_vent_share {
                                let vent_z = eave + (ridge - eave) * 0.65;
                                on.vent("roof_vent", run.len() * 0.5, vent_z, 0.36, 0.24, &mut ops);
                            } else if !gable && opening_roll(b, "roof_vent", rk as f64, bk) < spec.rooms.roof_vent_share * 0.35 {
                                on.vent("roof_vent", run.len() * 0.5, eave - 0.32, 0.36, 0.20, &mut ops);
                            } else if (!pitched || !gable) && opening_roll(b, "soffit_vent", rk as f64, bk) < spec.rooms.soffit_vent_share {
                                on.vent("soffit_vent", run.len() * 0.5, eave - 0.18, 0.36, 0.12, &mut ops);
                            }
                        }
                        let first = f.openings.len();
                        for (i, o) in ops.iter().enumerate().filter(|(_, o)| matches!(o.kind.as_str(), "window" | "broken_window")) {
                            let s = run_distance(run, o);
                            let (p, _, out, _, _) = run.at(s);
                            let level = ((o.sill - st.floor) / st.h).floor();
                            let lfloor = st.floor + level * st.h;
                            let a = |at_name| Anchor { at: at_name, p, out, z: body.base + lfloor, floor: lfloor, width: o.width, opening: Some(first + i) };
                            f.anchors.push(a("windows"));
                            if level >= 1.0 {
                                f.anchors.push(a("upper_windows"));
                            } else if !here.is_empty() {
                                f.anchors.push(a("ground_windows"));
                            }
                        }
                        f.openings.extend(ops);
                    }
                }
                f
            })
            .collect();
        let mut counts = BTreeMap::<String, usize>::new();
        for (bi, mut f) in per_building.into_iter().enumerate() {
            let primary_dir = primary_facade_dir(map, bi);
            let b = &mut map.buildings[bi];
            let open_doors: Vec<bool> = b
                .openings
                .iter()
                .enumerate()
                .map(|(oi, o)| {
                    if o.kind == "door" && !o.attrs.contains_key("state") {
                        let dk = o.attrs.get("door").map(String::as_str).unwrap_or("");
                        !matches!(dk, "front" | "main" | "entrance") && opening_roll(b, "open_door", o.along, oi) < spec.rooms.open_door_share
                    } else {
                        false
                    }
                })
                .collect();
            for (o, open) in b.openings.iter_mut().zip(open_doors) {
                if open {
                    o.attrs.insert("state".into(), "open".into());
                    *counts.entry("open_door".into()).or_default() += 1;
                }
            }
            apply_shares(&spec, &shares, primary_dir, b, &mut f, true, false, climate.as_deref());
            for o in &f.openings {
                *counts.entry(o.kind.clone()).or_default() += 1;
                if let Some(st) = o.attrs.get("state") {
                    *counts.entry(format!("{}_{st}", o.kind)).or_default() += 1;
                }
            }
            for e in &f.elements {
                *counts.entry(e.kind.clone()).or_default() += 1;
            }
            b.openings.extend(f.openings);
            b.elements.extend(f.elements);
        }
        for (k, n) in counts {
            crate::signals::record_provenance(ledger, "facade_rooms", &k, crate::signals::Tier::SiteObservedDist, n);
            ledger.infer(&format!("filled/facade/rooms/{k}"), n);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::{Door, Meta};

    #[test]
    fn terrace_shop_keeps_residential_windows_beyond_its_entrance() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map {
            meta: Meta { half_size: 50.0, ..Meta::default() },
            buildings: vec![Building {
                id: 1,
                shop: true,
                kind: "terrace".into(),
                class: "house".into(),
                rings: vec![vec![[0.0, 0.0], [37.0, 0.0], [37.0, 11.0], [0.0, 11.0], [0.0, 0.0]]],
                eave: 6.8,
                ridge: 8.0,
                levels: 2.0,
                roof: "gabled".into(),
                roof_dir: [1.0, 0.0],
                wall_material: "brick".into(),
                doors: vec![Door { p: [7.0, 0.0], dir: [0.0, -1.0], width: 1.8, height: 2.4, kind: "shop".into(), inferred: false, filled_by: String::new() }],
                ..Building::default()
            }],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        run(&mut map, &mut ledger, Some("GBR")).unwrap();
        rooms::run(&mut map, &mut ledger).unwrap();
        let ops = &map.buildings[0].openings;
        let shop: Vec<_> = ops.iter().filter(|o| o.kind == "shopfront").collect();
        assert!(!shop.is_empty());
        assert!(shop.iter().all(|o| o.edge == 0 && (o.along - 7.0).abs() < 6.0));
        assert!(ops.iter().any(|o| o.kind == "window" && o.edge == 0 && o.along > 16.0 && o.sill < 2.0));
        assert!(ops.iter().any(|o| o.kind == "window" && o.edge == 2 && o.sill < 2.0));
    }

    #[test]
    fn facade_and_fill_defs_load_and_synthesize_elements() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let _spec = Spec::load().expect("fill/facade.toml loads cleanly");
        let _: toml::Value = map::defs::load("fill/place").expect("fill/place.toml valid toml");
        let _: toml::Value = map::defs::load("fill/furnish").expect("fill/furnish.toml valid toml");
        let _: toml::Value = map::defs::load("fill/network").expect("fill/network.toml valid toml");
        let _: toml::Value = map::defs::load("fill/attribute").expect("fill/attribute.toml valid toml");
        let _: toml::Value = map::defs::load("render/wires").expect("render/wires.toml valid toml");
        let mut m = Map {
            meta: Meta { half_size: 50.0, ..Meta::default() },
            buildings: (0..20)
                .map(|i| {
                    let x = (i as f64) * 14.0 - 120.0;
                    Building {
                        id: i + 1,
                        kind: "house".into(),
                        class: "house".into(),
                        rings: vec![vec![[x, 0.0], [x + 8.0, 0.0], [x + 8.0, 8.0], [x, 8.0], [x, 0.0]]],
                        eave: 6.2,
                        ridge: 8.5,
                        levels: 2.0,
                        roof: "gabled".into(),
                        roof_dir: [1.0, 0.0],
                        wall_material: "brick".into(),
                        year: Some(if i % 2 == 0 { 1910 } else { 1995 }),
                        doors: vec![Door { p: [x + 4.0, 0.0], dir: [0.0, -1.0], width: 0.9, height: 2.0, kind: "front".into(), inferred: false, filled_by: String::new() }],
                        ..Building::default()
                    }
                })
                .collect(),
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        run(&mut m, &mut ledger, Some("GBR")).expect("facade run succeeds");
        rooms::run(&mut m, &mut ledger).expect("facade rooms run succeeds");
        let dps: Vec<_> = m.buildings.iter().flat_map(|b| b.elements.iter()).filter(|e| e.kind == "downpipe").collect();
        assert!(!dps.is_empty(), "expected downpipes");
        assert!(dps.iter().any(|e| e.attrs.get("material").map(String::as_str) == Some("cast_iron")));
        assert!(dps.iter().any(|e| e.attrs.get("material").map(String::as_str) == Some("pvc")));
        assert!(m.buildings.iter().flat_map(|b| b.elements.iter()).any(|e| e.kind == "porch"), "expected synthesized porches");
        assert!(m.buildings.iter().flat_map(|b| b.openings.iter()).any(|o| o.attrs.contains_key("curtains")), "expected synthesized curtains");
        assert!(m.buildings.iter().flat_map(|b| b.openings.iter()).any(|o| matches!(o.attrs.get("state").map(String::as_str), Some("ajar" | "open"))), "expected open/ajar animal openings");
        assert!(m.buildings.iter().flat_map(|b| b.openings.iter()).any(|o| matches!(o.kind.as_str(), "roof_vent" | "soffit_vent")), "expected roof or soffit vents");
        let mut church_m = Map {
            meta: Meta { half_size: 50.0, ..Meta::default() },
            buildings: vec![Building {
                id: 99,
                kind: "church".into(),
                class: "civic".into(),
                rings: vec![vec![[0.0, 0.0], [16.0, 0.0], [16.0, 10.0], [0.0, 10.0], [0.0, 0.0]]],
                eave: 8.5,
                ridge: 12.0,
                levels: 2.0,
                roof: "gabled".into(),
                roof_dir: [1.0, 0.0],
                wall_material: "stone".into(),
                ..Building::default()
            }],
            ..Map::default()
        };
        run(&mut church_m, &mut ledger, Some("FRA")).expect("church facade succeeds");
        rooms::run(&mut church_m, &mut ledger).expect("church facade rooms succeeds");
        assert!(church_m.buildings[0].openings.iter().any(|o| o.kind == "window"), "church must get windows");
        assert!(church_m.buildings[0].elements.iter().any(|e| e.kind == "pilaster"), "civic/church must get pilaster articulation");
    }

    #[test]
    fn commercial_strip_gets_multibay_storefronts_signs_and_awnings() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map {
            meta: Meta { half_size: 80.0, ..Meta::default() },
            streets: vec![map::schema::Street {
                line: vec![[-25.0, -6.0], [25.0, -6.0]],
                half: [3.5, 3.5],
                lanes: 2,
                class: "secondary".into(),
                ..Default::default()
            }],
            buildings: (0..4)
                .map(|i| {
                    let y = (i as f64) * 20.0;
                    Building {
                        id: i + 1,
                        class: "commercial".into(),
                        kind: "retail".into(),
                        rings: vec![vec![[-14.0, y], [14.0, y], [14.0, y + 10.0], [-14.0, y + 10.0], [-14.0, y]]],
                        eave: 4.0,
                        ridge: 4.0,
                        levels: 1.0,
                        roof: "flat".into(),
                        wall_material: "brick".into(),
                        ..Building::default()
                    }
                })
                .collect(),
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        run(&mut map, &mut ledger, None).unwrap();
        let b0 = &map.buildings[0];
        let shopfronts = b0.openings.iter().filter(|o| o.kind == "shopfront").count();
        let signs = b0.elements.iter().filter(|e| e.kind == "sign").count();
        assert!(shopfronts >= 4, "expected multi-bay shopfronts, got {shopfronts}");
        assert!(signs >= 2, "expected multiple fascia signs across wide strip, got {signs}");
        assert!(
            map.buildings.iter().flat_map(|b| b.elements.iter()).any(|e| e.kind == "awning"),
            "expected commercial awnings"
        );
    }

    #[test]
    fn narrow_multistorey_building_keeps_upper_floor_windows() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map {
            meta: Meta { half_size: 50.0, ..Meta::default() },
            streets: vec![map::schema::Street {
                line: vec![[-10.0, -4.0], [10.0, -4.0]],
                half: [2.0, 2.0],
                lanes: 1,
                class: "residential".into(),
                ..Default::default()
            }],
            buildings: vec![Building {
                id: 1,
                class: "commercial".into(),
                kind: "commercial".into(),
                rings: vec![vec![[0.0, 0.0], [2.1, 0.0], [2.1, 9.0], [0.0, 9.0], [0.0, 0.0]]],
                eave: 9.6,
                ridge: 9.6,
                levels: 3.0,
                roof: "flat".into(),
                wall_material: "stone".into(),
                ..Building::default()
            }],
            interiors: vec![map::layers::Interior {
                building: 0,
                levels: vec![
                    map::layers::Level { kind: "storey".into(), z: 0.15, height: 3.0, ..Default::default() },
                    map::layers::Level {
                        kind: "storey".into(),
                        z: 3.3,
                        height: 3.0,
                        rooms: vec![
                            map::layers::Room {
                                kind: "office".into(),
                                rings: vec![vec![[0.2, 0.2], [1.1, 0.2], [1.1, 4.5], [0.2, 4.5], [0.2, 0.2]]],
                                ..Default::default()
                            },
                            map::layers::Room {
                                kind: "office".into(),
                                rings: vec![vec![[1.1, 0.2], [1.9, 0.2], [1.9, 4.5], [1.1, 4.5], [1.1, 0.2]]],
                                ..Default::default()
                            },
                        ],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        run(&mut map, &mut ledger, None).unwrap();
        rooms::run(&mut map, &mut ledger).unwrap();
        assert!(
            map.buildings[0].openings.iter().any(|o| o.kind == "window" && o.edge == 0 && o.sill >= 3.0),
            "narrow commercial building lost upper-floor windows"
        );
    }

    #[test]
    fn dormers_stay_strictly_inside_roof_slopes_and_hips() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map {
            meta: Meta { half_size: 50.0, ..Meta::default() },
            buildings: vec![Building {
                id: 7,
                class: "house".into(),
                kind: "house".into(),
                rings: vec![vec![
                    [0.0, 0.0],
                    [14.0, 0.0],
                    [14.0, 12.0],
                    [9.0, 12.0],
                    [9.0, 3.2],
                    [0.0, 3.2],
                    [0.0, 0.0],
                ]],
                eave: 6.0,
                ridge: 9.0,
                levels: 2.0,
                roof: "hipped".into(),
                roof_dir: [1.0, 0.0],
                roof_levels: Some(1.0),
                wall_material: "brick".into(),
                ..Building::default()
            }],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        run(&mut map, &mut ledger, None).unwrap();
        let b = &map.buildings[0];
        for e in b.elements.iter().filter(|e| e.kind == "dormer") {
            assert!(walls::inside(&b.rings, e.p), "dormer back {:?} outside roof footprint", e.p);
            assert!((e.z - b.eave).abs() < 1e-6);
            assert!(e.z + e.size[2] <= b.ridge + 1e-6);
        }
    }
}
