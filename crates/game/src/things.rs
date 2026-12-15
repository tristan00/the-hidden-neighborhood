//! Interactable things: one table (`defs/game/things.toml`), one maker. Each kind names the map
//! objects it is made from - props, surfaces, fruit trees, shrubs, doors, gates, facade elements,
//! furniture, rooms, drain nodes, water edges, stores - or is made per home or per pet in the game
//! layer. A thing from the map refers to its object (`from`) and never changes it. Stores come
//! from the businesses the map places in buildings, their hours stated or filled from the
//! category's default. Doors and gates carry their starting state.

use crate::hours;
use crate::rng::Rng;
use crate::route::{centroid, inside};
use crate::{def, Ctx};
use anyhow::Result;
use map::game::{Store, Thing};
use map::gx::{self, P};
use map::schema::Pt;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields, default)]
pub struct KindDef {
    pub props: Vec<String>,
    pub surfaces: Vec<String>,
    pub trees: String,
    pub shrubs: bool,
    pub doors: Vec<String>,
    pub gates: bool,
    pub inner_doors: bool,
    pub elements: Vec<String>,
    pub furniture: Vec<String>,
    pub rooms: Vec<String>,
    pub nodes: Vec<String>,
    pub water_edge: bool,
    pub stores: bool,
    pub per_home: u32,
    pub per_pet: Vec<String>,
    pub food: f64,
    pub water: f64,
    pub refill_days: f64,
    pub flags: Vec<String>,
    pub states: Vec<String>,
    pub open_share: f64,
    pub room_open: BTreeMap<String, f64>,
    pub open_s: f64,
    pub radius: f64,
    pub height: f64,
    /// a camera's reach (m) and half field of view (deg); a camera with no stated direction faces
    /// away from a wall within `wall_reach` m, else toward the nearest street (STR196)
    pub range: f64,
    pub cone: f64,
    pub wall_reach: f64,
    /// its stock grows with the month's warmth (a bed's crop, GAM160)
    pub grows: bool,
    /// a body uses it from a spot beside it on its home's side (a bed's tend spot, a play set's
    /// approach point)
    pub approach: bool,
}

/// a camera's facing: its stated compass direction (deg clockwise from north), else away from the
/// nearest wall within reach, else toward the nearest street; None with nothing to face
fn camera_facing(map: &map::schema::Map, o: &map::schema::Prop, wall_reach: f64) -> Option<Pt> {
    if let Some(deg) = o.attrs.get("direction").and_then(|v| v.parse::<f64>().ok()) {
        let r = deg.to_radians();
        return Some([r.sin(), r.cos()]);
    }
    let q = P { x: o.p[0], y: o.p[1] };
    let mut wall: Option<(f64, P)> = None;
    for b in &map.buildings {
        for ring in &b.rings {
            let l: Vec<P> = ring.iter().map(|c| P { x: c[0], y: c[1] }).collect();
            if l.len() < 2 {
                continue;
            }
            let (c, _, _) = gx::line_closest(q, &l);
            let d = gx::dist(q, c);
            if d <= wall_reach && wall.is_none_or(|(e, _)| d < e) {
                wall = Some((d, c));
            }
        }
    }
    let toward = match wall {
        Some((d, c)) if d > 0.0 => gx::sub(q, c),
        _ => {
            let s = map.streets.iter().filter(|s| s.line.len() >= 2).map(|s| gx::line_closest(q, &s.line.iter().map(|c| P { x: c[0], y: c[1] }).collect::<Vec<_>>()).0).min_by(|a, b| gx::dist(q, *a).total_cmp(&gx::dist(q, *b)))?;
            gx::sub(s, q)
        }
    };
    let n = gx::norm(toward);
    Some([n.x, n.y])
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct StoreDef {
    pub name: String,
    pub words: Vec<String>,
    pub sells_food: bool,
    pub hours: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ThingsDef {
    pub fruit_genera: Vec<String>,
    pub water_every_m: f64,
    pub reach_m: f64,
    pub kind: BTreeMap<String, KindDef>,
    pub store: Vec<StoreDef>,
    /// a growing thing's stock is nil at a month mean of grow_c[0] (C) and full at grow_c[1]
    pub grow_c: [f64; 2],
}

pub fn td() -> Result<ThingsDef> {
    def("things")
}

/// the kinds that hold food
pub fn food_kinds() -> Result<Vec<String>> {
    Ok(td()?.kind.into_iter().filter(|(_, k)| k.food > 0.0).map(|(n, _)| n).collect())
}

/// a store category for a business category: the first group one of whose words it contains
pub fn store_category<'a>(d: &'a ThingsDef, category: &str) -> Option<&'a StoreDef> {
    let c = category.to_lowercase();
    d.store.iter().find(|s| s.words.iter().any(|w| c.contains(w.as_str())))
}

/// the things within reach of a point (nearest first)
pub fn in_reach(things: &[Thing], p: Pt, reach: f64) -> Vec<usize> {
    let mut v: Vec<(f64, usize)> = things.iter().enumerate().map(|(i, t)| ((t.p[0] - p[0]).hypot(t.p[1] - p[1]), i)).filter(|(d, _)| *d <= reach).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|x| x.1).collect()
}

fn state(k: &KindDef, rng: &mut Rng, share: f64) -> String {
    match k.states.as_slice() {
        [] => String::new(),
        [shut, open, ..] => if rng.chance(share) { open.clone() } else { shut.clone() },
        [one] => one.clone(),
    }
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d = td()?;
    let map = c.map;
    let ground = |q: Pt| map.terrain.as_ref().map(|t| t.at(q)).unwrap_or(0.0);
    let mut rng = Rng::new(c.layer.seed, "things");
    // stores first: shop stock and shop doors read them
    let mut stores = vec![];
    let mut filled_hours = 0;
    for (bi, b) in map.buildings.iter().enumerate() {
        for bz in &b.business {
            let Some(cat) = store_category(&d, &bz.category) else { continue };
            let door = b.doors.iter().find(|x| x.kind == "shop").or(b.doors.first()).map(|x| x.p).unwrap_or_else(|| centroid(&b.rings));
            filled_hours += 1;
            stores.push(Store { building: bi, name: bz.name.clone(), category: cat.name.clone(), hours: cat.hours.clone(), hours_from: "filled".into(), door });
        }
    }
    if filled_hours > 0 {
        c.note("things", "opening hours", format!("the map carries no opening hours: {filled_hours} stores take their category's default (defs/game/things.toml), marked filled"));
    }
    let mut out: Vec<Thing> = vec![];
    let mk = |kind: &str, k: &KindDef, p: Pt, z: f64, from: String, home: Option<usize>, facing: Option<Pt>, st: String| Thing { kind: kind.into(), p, z, facing, home, from, state: st, stock: k.food.max(k.water), range: k.range, cone: k.cone, at: None };
    let mut unknown_genus = 0;
    c.grid()?;
    let g = c.grid.as_ref().expect("checked above");
    let cal = crate::plan::calendar(map, c.layer.seed)?;
    for (name, k) in &d.kind {
        for (i, p) in map.props.iter().enumerate().filter(|(_, p)| k.props.contains(&p.kind)) {
            let facing = if k.flags.iter().any(|f| f == "camera") { camera_facing(map, p, k.wall_reach).or(Some([p.yaw.cos(), p.yaw.sin()])) } else { None };
            out.push(mk(name, k, p.p, ground(p.p), format!("prop:{i}"), None, facing, String::new()));
        }
        for (i, s) in map.surfaces.iter().enumerate().filter(|(_, s)| k.surfaces.contains(&s.kind)) {
            let q = centroid(&s.rings);
            out.push(mk(name, k, q, ground(q), format!("surface:{i}"), None, None, String::new()));
        }
        if k.trees == "fruit" {
            for (i, t) in map.trees.iter().enumerate() {
                if t.genus.is_empty() {
                    unknown_genus += 1;
                } else if d.fruit_genera.contains(&t.genus) {
                    out.push(mk(name, k, t.p, ground(t.p), format!("tree:{i}"), None, None, String::new()));
                }
            }
        }
        if k.shrubs {
            for (i, s) in map.shrubs.iter().enumerate() {
                let q = centroid(&s.rings);
                let q = if inside(q, &s.rings) { q } else { s.rings.first().and_then(|r| r.first()).copied().unwrap_or(q) };
                out.push(mk(name, k, q, ground(q), format!("shrub:{i}"), None, None, String::new()));
            }
        }
        for (bi, b) in map.buildings.iter().enumerate() {
            for (di, dr) in b.doors.iter().enumerate().filter(|(_, dr)| k.doors.contains(&dr.kind)) {
                let st = if dr.kind == "shop" {
                    // a shop door stands open while the shop is open at the start
                    let open = stores.iter().find(|s| s.building == bi).and_then(|s| hours::parse(&s.hours)).is_some_and(|w| hours::open_at(&w, cal.day, cal.hour));
                    state(k, &mut rng, if open { 1.0 } else { 0.0 })
                } else {
                    state(k, &mut rng, k.open_share)
                };
                out.push(mk(name, k, dr.p, ground(dr.p), format!("building:{bi}/door:{di}"), None, Some(dr.dir), st));
            }
            for (ei, e) in b.elements.iter().enumerate().filter(|(_, e)| k.elements.contains(&e.kind)) {
                out.push(mk(name, k, e.p, ground(e.p) + e.z, format!("building:{bi}/element:{ei}"), None, Some(e.dir), String::new()));
            }
        }
        if k.gates {
            for (bi, b) in map.barriers.iter().enumerate() {
                let line: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
                for (gi, gt) in b.gates.iter().enumerate() {
                    let (q, _) = gx::along(&line, (gt.from + gt.to) * 0.5);
                    let st = state(k, &mut rng, k.open_share);
                    out.push(mk(name, k, [q.x, q.y], ground([q.x, q.y]), format!("barrier:{bi}/gate:{gi}"), None, None, st));
                }
            }
        }
        for (ii, int) in map.interiors.iter().enumerate() {
            let base = map.buildings.get(int.building).map(|b| ground(centroid(&b.rings))).unwrap_or(0.0);
            for (li, lv) in int.levels.iter().enumerate() {
                if k.inner_doors {
                    for (di, dr) in lv.doors.iter().enumerate() {
                        let behind = lv.rooms.iter().find(|r| inside([dr.p[0] - dr.dir[0] * k.radius, dr.p[1] - dr.dir[1] * k.radius], &r.rings)).map(|r| r.kind.as_str()).unwrap_or("");
                        let share = k.room_open.get(behind).copied().unwrap_or(k.open_share);
                        let st = state(k, &mut rng, share);
                        out.push(mk(name, k, dr.p, base + lv.z, format!("interior:{ii}/{li}/door:{di}"), None, Some(dr.dir), st));
                    }
                }
                for (fi, f) in lv.furniture.iter().enumerate().filter(|(_, f)| k.furniture.contains(&f.kind)) {
                    out.push(mk(name, k, f.p, base + lv.z, format!("interior:{ii}/{li}/furniture:{fi}"), None, None, String::new()));
                }
                for (ri, r) in lv.rooms.iter().enumerate().filter(|(_, r)| k.rooms.contains(&r.kind)) {
                    let q = centroid(&r.rings);
                    out.push(mk(name, k, q, base + lv.z, format!("interior:{ii}/{li}/room:{ri}"), None, None, String::new()));
                }
            }
        }
        for (ni, net) in map.networks.iter().enumerate() {
            for (k2, n) in net.nodes.iter().enumerate().filter(|(_, n)| k.nodes.contains(&n.kind)) {
                out.push(mk(name, k, n.p, ground(n.p) + n.z, format!("network:{ni}/node:{k2}"), None, None, String::new()));
            }
        }
        if k.water_edge {
            let water = crate::grid::gd()?.surface;
            for (si, s) in map.surfaces.iter().enumerate().filter(|(_, s)| water.get(&s.kind).is_some_and(|c| c == "water")) {
                for r in &s.rings {
                    let line: Vec<P> = r.iter().map(|q| P { x: q[0], y: q[1] }).collect();
                    let n = (gx::length(&line) / d.water_every_m).floor() as usize;
                    for i in 0..n {
                        let (q, _) = gx::along(&line, (i as f64 + 0.5) * d.water_every_m);
                        // not where the water runs under a building
                        if g.f.at([q.x, q.y]).is_none_or(|k| g.bld[k] != 0) {
                            continue;
                        }
                        out.push(mk(name, k, [q.x, q.y], ground([q.x, q.y]), format!("surface:{si}"), None, None, String::new()));
                    }
                }
            }
        }
        if k.stores {
            for s in &stores {
                if !d.store.iter().any(|x| x.name == s.category && x.sells_food) {
                    continue;
                }
                let b = &map.buildings[s.building];
                let q = centroid(&b.rings);
                out.push(mk(name, k, q, ground(q) + b.floor.unwrap_or(0.0), format!("building:{}", s.building), None, None, String::new()));
            }
        }
        // made per home or per pet: in the home's garden (else beside its door)
        if k.per_home > 0 || !k.per_pet.is_empty() {
            for (hi, h) in c.layer.homes.iter().enumerate() {
                let n = k.per_home as usize + h.residents.iter().filter(|r| k.per_pet.contains(&r.role)).count();
                if n == 0 {
                    continue;
                }
                let open = |cell: usize| g.bld[cell] == 0 && g.water[cell] == 0.0 && g.bar[cell] == 0;
                let aim = if h.garden.is_empty() { h.path.first().copied().unwrap_or(h.door) } else { centroid(&h.garden) };
                let mut spots: Vec<Pt> = vec![];
                if !h.garden.is_empty() {
                    crate::grid::raster::cells_in(&g.f, &h.garden, |cell| {
                        if open(cell) {
                            spots.push(g.f.centre(cell));
                        }
                    });
                }
                if spots.is_empty() {
                    if let Some(c0) = g.f.at(aim) {
                        let (ci, cj) = g.f.ij(c0);
                        for dj in -4i64..=4 {
                            for di in -4i64..=4 {
                                if let Some(m) = g.f.k(ci + di, cj + dj) {
                                    if open(m) {
                                        spots.push(g.f.centre(m));
                                    }
                                }
                            }
                        }
                    }
                }
                spots.sort_by(|a, b| (a[0] - aim[0]).hypot(a[1] - aim[1]).total_cmp(&(b[0] - aim[0]).hypot(b[1] - aim[1])));
                let base = spots.first().copied().unwrap_or(aim);
                for j in 0..n {
                    let cand = [base[0] + j as f64 * k.radius * 2.0, base[1]];
                    let q = if g.f.at(cand).is_some_and(open) { cand } else { spots.get(j).copied().unwrap_or(base) };
                    let st = k.states.first().cloned().unwrap_or_default();
                    out.push(mk(name, k, q, ground(q), String::new(), Some(hi), None, st));
                }
            }
        }
    }
    if unknown_genus > 0 {
        c.note("things", "fruit trees", format!("{unknown_genus} trees have no genus: none of them bears fruit in the game"));
    }
    // a thing on a home's share belongs to that home
    for t in out.iter_mut().filter(|t| t.home.is_none()) {
        t.home = c.layer.homes.iter().position(|h| inside(t.p, &h.share));
    }
    // yard objects as things (GAM160): beds grow with the month's warmth (the place's monthly
    // normals), beds and play sets are used from a spot beside them on their home's side
    // the month field of the ISO 8601 date (YYYY-MM-DD)
    let month = cal.start.split('-').nth(1).and_then(|m| m.parse::<usize>().ok());
    let warmth = month.and_then(|m| map.season.as_ref()?.temp_c.get(m.checked_sub(1)?).copied());
    for t in out.iter_mut() {
        let Some(k) = d.kind.get(&t.kind) else { continue };
        if k.grows {
            match warmth {
                Some(tc) => t.stock *= ((tc - d.grow_c[0]) / (d.grow_c[1] - d.grow_c[0])).clamp(0.0, 1.0),
                None => t.stock = 0.0,
            }
        }
        if k.approach {
            if let Some(h) = t.home {
                let pt = |q: Pt| P { x: q[0], y: q[1] };
                let to = gx::sub(pt(c.layer.homes[h].door), pt(t.p));
                if gx::dist(P { x: 0.0, y: 0.0 }, to) > 0.0 {
                    let q = gx::add(pt(t.p), gx::mul(gx::norm(to), k.radius + d.reach_m));
                    t.at = Some([q.x, q.y]);
                }
            }
        }
    }
    // each home's yard inventory: its things in the back (its garden) and the front, and the
    // street's things within reach of its kerb point
    for (hi, h) in c.layer.homes.iter_mut().enumerate() {
        let mut yard: BTreeMap<String, usize> = BTreeMap::new();
        for t in out.iter().filter(|t| t.home == Some(hi)) {
            let side = if inside(t.p, &h.garden) { "back" } else { "front" };
            *yard.entry(format!("{side}:{}", t.kind)).or_default() += 1;
        }
        for i in in_reach(&out, h.kerb, d.reach_m) {
            if out[i].home.is_none() {
                *yard.entry(format!("street:{}", out[i].kind)).or_default() += 1;
            }
        }
        h.yard = yard;
    }
    c.layer.things = out;
    c.layer.stores = stores;
    Ok(())
}
