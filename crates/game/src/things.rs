use crate::hours;
use crate::rng::Rng;
use crate::route::{centroid, inside};
use crate::{def, Ctx};
use anyhow::Result;
use map::game::{Store, Thing};
use map::gx::{self, GridMap as FastMap, P};
use map::schema::Pt;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

fn rings_bb(rings: &[Vec<Pt>]) -> Option<[f64; 4]> {
    let mut bb = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut any = false;
    for r in rings {
        for &[x, y] in r {
            bb[0] = bb[0].min(x);
            bb[1] = bb[1].min(y);
            bb[2] = bb[2].max(x);
            bb[3] = bb[3].max(y);
            any = true;
        }
    }
    any.then_some(bb)
}

#[inline]
fn in_bb(p: Pt, bb: [f64; 4]) -> bool {
    p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3]
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields, default)]
pub struct KindDef {
    pub props: Vec<String>,
    pub surfaces: Vec<String>,
    pub yard_objects: Vec<String>,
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
    pub range: f64,
    pub cone: f64,
    pub wall_reach: f64,
    pub grows: bool,
    pub approach: bool,
}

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
    pub grow_c: [f64; 2],
}

pub fn td() -> Result<ThingsDef> {
    def("things")
}

pub fn food_kinds() -> Result<Vec<String>> {
    Ok(td()?.kind.into_iter().filter(|(_, k)| k.food > 0.0).map(|(n, _)| n).collect())
}

pub fn store_category<'a>(d: &'a ThingsDef, category: &str) -> Option<&'a StoreDef> {
    let c = category.to_lowercase();
    d.store.iter().find(|s| s.words.iter().any(|w| c.contains(w.as_str())))
}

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
    let mut stores = vec![];
    let (mut observed_hours, mut filled_hours) = (0, 0);
    for (bi, b) in map.buildings.iter().enumerate() {
        for bz in &b.business {
            let Some(cat) = store_category(&d, &bz.category) else { continue };
            let door = b.doors.iter().find(|x| x.kind == "shop").or(b.doors.first()).map(|x| x.p).unwrap_or_else(|| centroid(&b.rings));
            let (hours_str, from) = match bz.attrs.get("opening_hours").filter(|s| hours::parse(s).is_some()) {
                Some(s) => {
                    observed_hours += 1;
                    (s.clone(), "observed")
                }
                None => {
                    filled_hours += 1;
                    (cat.hours.clone(), "filled")
                }
            };
            stores.push(Store { building: bi, name: bz.name.clone(), category: cat.name.clone(), hours: hours_str, hours_from: from.into(), door });
        }
    }
    if filled_hours > 0 {
        c.note("things", "opening hours", format!("{observed_hours} stores carry stated opening hours; {filled_hours} stores with none take their category's default (defs/game/things.toml), marked filled"));
    }
    let mut out: Vec<Thing> = vec![];
    let mk = |kind: &str, k: &KindDef, p: Pt, z: f64, from: String, home: Option<usize>, facing: Option<Pt>, st: String| Thing { kind: kind.into(), p, z, facing, home, from, state: st, stock: k.food.max(k.water), range: k.range, cone: k.cone, at: None };
    let mut placed_grid: FastMap<(i64, i64), Vec<usize>> = FastMap::default();
    let placed_cell = |p: Pt| ((p[0] * 0.5).floor() as i64, (p[1] * 0.5).floor() as i64);
    let mut unknown_genus = 0;
    c.grid()?;
    let g = c.grid.as_ref().expect("checked above");
    let cal = crate::plan::calendar(map, c.layer.seed)?;
    let interior_bases: Vec<f64> = map.interiors.iter().map(|int| map.buildings.get(int.building).map(|b| ground(centroid(&b.rings))).unwrap_or(0.0)).collect();
    for (name, k) in &d.kind {
        if !k.props.is_empty() {
            let is_cam = k.flags.iter().any(|f| f == "camera");
            for (i, p) in map.props.iter().enumerate().filter(|(_, p)| k.props.contains(&p.kind)) {
                let facing = if is_cam { camera_facing(map, p, k.wall_reach).or(Some([p.yaw.cos(), p.yaw.sin()])) } else { None };
                out.push(mk(name, k, p.p, ground(p.p), format!("prop:{i}"), None, facing, String::new()));
            }
        }
        if !k.surfaces.is_empty() {
            for (i, s) in map.surfaces.iter().enumerate().filter(|(_, s)| k.surfaces.contains(&s.kind)) {
                let q = centroid(&s.rings);
                out.push(mk(name, k, q, ground(q), format!("surface:{i}"), None, None, String::new()));
            }
        }
        if !k.yard_objects.is_empty() {
            for (i, y) in map.yard_objects.iter().enumerate().filter(|(_, y)| k.yard_objects.contains(&y.kind)) {
                let q = centroid(&y.rings);
                out.push(mk(name, k, q, ground(q), format!("yard_object:{i}"), None, None, String::new()));
            }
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
                let Some(q) = (if inside(q, &s.rings) { Some(q) } else { map::ground::shrub_interior(&s.rings) }) else { continue };
                out.push(mk(name, k, q, ground(q), format!("shrub:{i}"), None, None, String::new()));
            }
        }
        if !k.doors.is_empty() || !k.elements.is_empty() {
            for (bi, b) in map.buildings.iter().enumerate() {
                if !k.doors.is_empty() {
                    for (di, dr) in b.doors.iter().enumerate().filter(|(_, dr)| k.doors.contains(&dr.kind)) {
                        let st = if dr.kind == "shop" {
                            let open = stores.iter().find(|s| s.building == bi).and_then(|s| hours::parse(&s.hours)).is_some_and(|w| hours::open_at(&w, cal.day, cal.hour));
                            state(k, &mut rng, if open { 1.0 } else { 0.0 })
                        } else {
                            state(k, &mut rng, k.open_share)
                        };
                        out.push(mk(name, k, dr.p, ground(dr.p), format!("building:{bi}/door:{di}"), None, Some(dr.dir), st));
                    }
                }
                if !k.elements.is_empty() {
                    for (ei, e) in b.elements.iter().enumerate().filter(|(_, e)| k.elements.contains(&e.kind)) {
                        out.push(mk(name, k, e.p, ground(e.p) + e.z, format!("building:{bi}/element:{ei}"), None, Some(e.dir), String::new()));
                    }
                }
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
        if k.inner_doors || !k.furniture.is_empty() || !k.rooms.is_empty() {
            for (ii, int) in map.interiors.iter().enumerate() {
                let base = interior_bases[ii];
                for (li, lv) in int.levels.iter().enumerate() {
                    if k.inner_doors && !lv.doors.is_empty() {
                        let room_bbs: Vec<Option<[f64; 4]>> = lv.rooms.iter().map(|r| rings_bb(&r.rings)).collect();
                        for (di, dr) in lv.doors.iter().enumerate() {
                            let pt = [dr.p[0] - dr.dir[0] * k.radius, dr.p[1] - dr.dir[1] * k.radius];
                            let behind = lv
                                .rooms
                                .iter()
                                .zip(&room_bbs)
                                .find(|(r, bb)| bb.is_some_and(|b| in_bb(pt, b)) && inside(pt, &r.rings))
                                .map(|(r, _)| r.kind.as_str())
                                .unwrap_or("");
                            let share = k.room_open.get(behind).copied().unwrap_or(k.open_share);
                            let st = state(k, &mut rng, share);
                            out.push(mk(name, k, dr.p, base + lv.z, format!("interior:{ii}/{li}/door:{di}"), None, Some(dr.dir), st));
                        }
                    }
                    if !k.furniture.is_empty() {
                        for (fi, f) in lv.furniture.iter().enumerate().filter(|(_, f)| k.furniture.contains(&f.kind)) {
                            out.push(mk(name, k, f.p, base + lv.z, format!("interior:{ii}/{li}/furniture:{fi}"), None, None, String::new()));
                        }
                    }
                    if !k.rooms.is_empty() {
                        for (ri, r) in lv.rooms.iter().enumerate().filter(|(_, r)| k.rooms.contains(&r.kind)) {
                            let q = centroid(&r.rings);
                            out.push(mk(name, k, q, base + lv.z, format!("interior:{ii}/{li}/room:{ri}"), None, None, String::new()));
                        }
                    }
                }
            }
        }
        if !k.nodes.is_empty() {
            for (ni, net) in map.networks.iter().enumerate() {
                for (k2, n) in net.nodes.iter().enumerate().filter(|(_, n)| k.nodes.contains(&n.kind)) {
                    out.push(mk(name, k, n.p, ground(n.p) + n.z, format!("network:{ni}/node:{k2}"), None, None, String::new()));
                }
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
                let anchored = map.interiors.iter().enumerate().find(|(_, it)| it.building == s.building).and_then(|(ii, it)| {
                    let base = interior_bases[ii];
                    let (li, lv) = it.levels.iter().enumerate().filter(|(_, l)| l.z >= 0.0).min_by(|(_, a), (_, c)| a.z.total_cmp(&c.z))?;
                    let shelf = lv.furniture.iter().enumerate().find(|(_, f)| matches!(f.kind.as_str(), "shop_shelf" | "shop_counter" | "service_counter" | "counter" | "shelving"))?;
                    Some((shelf.1.p, base + lv.z, format!("interior:{ii}/{li}/furniture:{}", shelf.0)))
                });
                let (q, z, from) = anchored.unwrap_or_else(|| {
                    let q = centroid(&b.rings);
                    (q, ground(q) + b.floor.unwrap_or(0.0), format!("building:{}", s.building))
                });
                out.push(mk(name, k, q, z, from, None, None, String::new()));
            }
        }
        if k.per_home > 0 || !k.per_pet.is_empty() {
            placed_grid.clear();
            for (idx, t) in out.iter().enumerate() {
                if !t.from.starts_with("interior:") {
                    placed_grid.entry(placed_cell(t.p)).or_default().push(idx);
                }
            }
            let open = |cell: usize| g.bld[cell] == 0 && g.water[cell] == 0.0 && g.bar[cell] == 0;
            let spot_clear = |grid: &FastMap<(i64, i64), Vec<usize>>, out: &[Thing], q: Pt, qz: f64, my_r: f64, min_sep: f64| -> bool {
                let (cx, cy) = placed_cell(q);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if let Some(bucket) = grid.get(&(cx + dx, cy + dy)) {
                            for &oi in bucket {
                                let o = &out[oi];
                                if (o.z - qz).abs() > 1.2 {
                                    continue;
                                }
                                let orad = d.kind.get(&o.kind).map_or(0.2, |ok| ok.radius);
                                let req = (orad + my_r + 0.15).max(min_sep);
                                if (o.p[0] - q[0]).hypot(o.p[1] - q[1]) < req {
                                    return false;
                                }
                            }
                        }
                    }
                }
                true
            };
            let mut last_key: Option<(usize, bool, [u64; 2])> = None;
            let mut cached_spots: Vec<Pt> = vec![];
            for (hi, h) in c.layer.homes.iter().enumerate() {
                let n = k.per_home as usize + h.residents.iter().filter(|r| k.per_pet.contains(&r.role)).count();
                if n == 0 {
                    continue;
                }
                let aim = if h.garden.is_empty() { h.path.first().copied().unwrap_or(h.door) } else { centroid(&h.garden) };
                let cache_key = (h.building, h.garden.is_empty(), [aim[0].to_bits(), aim[1].to_bits()]);
                let same = last_key == Some(cache_key) && hi > 0 && c.layer.homes[hi - 1].garden == h.garden;
                if !same {
                    cached_spots.clear();
                    if !h.garden.is_empty() {
                        crate::grid::raster::cells_in(&g.f, &h.garden, |cell| {
                            if open(cell) {
                                cached_spots.push(g.f.centre(cell));
                            }
                        });
                    }
                    if cached_spots.is_empty() {
                        if let Some(c0) = g.f.at(aim) {
                            let (ci, cj) = g.f.ij(c0);
                            for dj in -4i64..=4 {
                                for di in -4i64..=4 {
                                    if let Some(m) = g.f.k(ci + di, cj + dj) {
                                        if open(m) {
                                            cached_spots.push(g.f.centre(m));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    cached_spots.sort_by(|a, b| (a[0] - aim[0]).hypot(a[1] - aim[1]).total_cmp(&(b[0] - aim[0]).hypot(b[1] - aim[1])));
                    last_key = Some(cache_key);
                }
                let base = cached_spots.first().copied().unwrap_or(aim);
                let mut ring_spots: Vec<Pt> = Vec::new();
                for r in [1.35, 1.85, 2.45, 3.1] {
                    for s in 0..12 {
                        let ang = std::f64::consts::TAU * s as f64 / 12.0;
                        let cand = [base[0] + ang.cos() * r, base[1] + ang.sin() * r];
                        if g.f.at(cand).is_some_and(open) {
                            ring_spots.push(cand);
                        }
                    }
                }
                let strict_sep = (k.radius + 0.55).max(1.2);
                for j in 0..n {
                    let q = cached_spots
                        .iter()
                        .chain(ring_spots.iter())
                        .copied()
                        .find(|&pt| spot_clear(&placed_grid, &out, pt, ground(pt), k.radius, strict_sep))
                        .or_else(|| {
                            cached_spots
                                .iter()
                                .chain(ring_spots.iter())
                                .copied()
                                .find(|&pt| spot_clear(&placed_grid, &out, pt, ground(pt), k.radius, 0.0))
                        })
                        .unwrap_or_else(|| [base[0] + (j + 1) as f64 * (k.radius * 2.0 + 1.25), base[1]]);
                    let st = k.states.first().cloned().unwrap_or_default();
                    let qz = ground(q);
                    let idx = out.len();
                    out.push(mk(name, k, q, qz, String::new(), Some(hi), None, st));
                    placed_grid.entry(placed_cell(q)).or_default().push(idx);
                }
                if name == "pet_bowl" {
                    if let Some((ii, it)) = map.interiors.iter().enumerate().find(|(_, it)| it.building == h.building) {
                        if let Some((li, lv)) = it.levels.iter().enumerate().filter(|(_, l)| l.z >= 0.0).min_by(|(_, a), (_, c)| a.z.total_cmp(&c.z)) {
                            if let Some((ri, rm)) = lv.rooms.iter().enumerate().find(|(_, r)| matches!(r.kind.as_str(), "kitchen" | "utility" | "hall")) {
                                let q = centroid(&rm.rings);
                                out.push(mk(name, k, q, interior_bases[ii] + lv.z, format!("interior:{ii}/{li}/room:{ri}"), Some(hi), None, String::new()));
                            }
                        }
                    }
                }
            }
        }
    }
    if unknown_genus > 0 {
        c.note("things", "fruit trees", format!("{unknown_genus} trees have no genus: none of them bears fruit in the game"));
    }
    let mut added_urban_water = 0usize;
    {
        let g = c.grid.as_ref().expect("checked above");
        let open = |cell: usize| g.bld[cell] == 0 && g.water[cell] == 0.0 && g.bar[cell] == 0;
        let mut water_pts: Vec<Pt> = out
            .iter()
            .filter(|t| d.kind.get(&t.kind).is_some_and(|k| k.water > 0.0))
            .map(|t| t.p)
            .collect();
        let far_enough = |pts: &[Pt], q: Pt, min_m: f64| {
            let m2 = min_m * min_m;
            pts.iter().all(|p| {
                let dx = p[0] - q[0];
                let dy = p[1] - q[1];
                dx * dx + dy * dy >= m2
            })
        };
        let lim = (map.meta.half_size - 8.0).max(8.0);
        if let Some(bb_def) = d.kind.get("bird_bath") {
            let yard_spacing = 75.0;
            for (hi, h) in c.layer.homes.iter().enumerate() {
                let cand = if h.garden.is_empty() { h.path.first().copied().unwrap_or(h.door) } else { centroid(&h.garden) };
                if cand[0].abs() > lim || cand[1].abs() > lim || !far_enough(&water_pts, cand, yard_spacing) {
                    continue;
                }
                let q = if g.f.at(cand).is_some_and(open) {
                    cand
                } else {
                    let mut found = None;
                    if let Some(c0) = g.f.at(cand) {
                        let (ci, cj) = g.f.ij(c0);
                        'ring: for dj in -4i64..=4 {
                            for di in -4i64..=4 {
                                if let Some(m) = g.f.k(ci + di, cj + dj) {
                                    if open(m) {
                                        found = Some(g.f.centre(m));
                                        break 'ring;
                                    }
                                }
                            }
                        }
                    }
                    let Some(pt) = found else { continue };
                    pt
                };
                out.push(mk("bird_bath", bb_def, q, ground(q), "urban_water:garden".into(), Some(hi), None, String::new()));
                water_pts.push(q);
                added_urban_water += 1;
            }
        }
        if let Some(dr_def) = d.kind.get("drain_inlet") {
            let street_spacing = 95.0;
            let mut cands: Vec<Pt> = c
                .layer
                .roads
                .walkways
                .iter()
                .filter_map(|w| w.line.get(w.line.len() / 2).copied())
                .collect();
            for s in &map.streets {
                if let Some(&mid) = s.line.get(s.line.len() / 2) {
                    cands.push(mid);
                }
            }
            for b in &map.buildings {
                if let Some(dr) = b.doors.first() {
                    cands.push([dr.p[0] + dr.dir[0] * 1.5, dr.p[1] + dr.dir[1] * 1.5]);
                }
            }
            for cand in cands {
                if cand[0].abs() > lim || cand[1].abs() > lim || !far_enough(&water_pts, cand, street_spacing) {
                    continue;
                }
                if g.f.at(cand).is_some_and(open) {
                    out.push(mk("drain_inlet", dr_def, cand, ground(cand), "urban_water:drain".into(), None, None, String::new()));
                    water_pts.push(cand);
                    added_urban_water += 1;
                }
            }
            if water_pts.is_empty() {
                let mut best: Option<(f64, Pt)> = None;
                for cell in 0..g.bld.len() {
                    if open(cell) {
                        let p = g.f.centre(cell);
                        let d2 = p[0] * p[0] + p[1] * p[1];
                        if best.is_none_or(|(bd, _)| d2 < bd) {
                            best = Some((d2, p));
                        }
                    }
                }
                if let Some((_, q)) = best {
                    out.push(mk("drain_inlet", dr_def, q, ground(q), "urban_water:drain".into(), None, None, String::new()));
                    added_urban_water += 1;
                }
            }
        }
    }
    if added_urban_water > 0 {
        c.note("things", "urban water", format!("added {added_urban_water} yard birdbaths and street drainage water points where natural water was scarce"));
    }
    let home_cell = 16.0;
    let inv_home_cell = 1.0 / home_cell;
    let mut home_bbs: Vec<Option<[f64; 4]>> = Vec::with_capacity(c.layer.homes.len());
    let mut home_grid: FastMap<(i64, i64), Vec<usize>> = FastMap::default();
    let mut seen_share: HashMap<(usize, u64), Vec<usize>> = HashMap::new();
    for (hi, h) in c.layer.homes.iter().enumerate() {
        let bb = rings_bb(&h.share);
        let mut duplicate = false;
        if let Some(b) = bb {
            let mut sh: u64 = 0xcbf2_9ce4_8422_2325;
            for r in &h.share {
                sh = (sh ^ r.len() as u64).wrapping_mul(0x0100_0000_01b3);
                for &[x, y] in r {
                    sh = (sh ^ x.to_bits()).wrapping_mul(0x0100_0000_01b3);
                    sh = (sh ^ y.to_bits()).wrapping_mul(0x0100_0000_01b3);
                }
            }
            let entry = seen_share.entry((h.share.len(), sh)).or_default();
            if entry.iter().any(|&prev| c.layer.homes[prev].share == h.share) {
                duplicate = true;
            } else {
                entry.push(hi);
                let x0 = (b[0] * inv_home_cell).floor() as i64;
                let x1 = (b[2] * inv_home_cell).floor() as i64;
                let y0 = (b[1] * inv_home_cell).floor() as i64;
                let y1 = (b[3] * inv_home_cell).floor() as i64;
                for gy in y0..=y1 {
                    for gx in x0..=x1 {
                        home_grid.entry((gx, gy)).or_default().push(hi);
                    }
                }
            }
        }
        home_bbs.push(if duplicate { None } else { bb });
    }
    for t in out.iter_mut().filter(|t| t.home.is_none()) {
        let key = ((t.p[0] * inv_home_cell).floor() as i64, (t.p[1] * inv_home_cell).floor() as i64);
        if let Some(cands) = home_grid.get(&key) {
            t.home = cands
                .iter()
                .copied()
                .find(|&hi| home_bbs[hi].is_some_and(|b| in_bb(t.p, b)) && inside(t.p, &c.layer.homes[hi].share));
        }
    }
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
    let mut owned: Vec<Vec<usize>> = vec![vec![]; c.layer.homes.len()];
    let reach = d.reach_m;
    let reach_cell = reach.max(1.0);
    let inv_reach_cell = 1.0 / reach_cell;
    let mut unowned_grid: FastMap<(i64, i64), Vec<usize>> = FastMap::default();
    for (i, t) in out.iter().enumerate() {
        match t.home {
            Some(hi) if hi < owned.len() => owned[hi].push(i),
            None => {
                let key = ((t.p[0] * inv_reach_cell).floor() as i64, (t.p[1] * inv_reach_cell).floor() as i64);
                unowned_grid.entry(key).or_default().push(i);
            }
            _ => {}
        }
    }
    let mut kerb_cache: HashMap<[u64; 2], Vec<(String, usize)>> = HashMap::new();
    for (hi, h) in c.layer.homes.iter_mut().enumerate() {
        let mut yard: BTreeMap<String, usize> = BTreeMap::new();
        if !owned[hi].is_empty() {
            let garden_bb = rings_bb(&h.garden);
            for &ti in &owned[hi] {
                let t = &out[ti];
                let side = if garden_bb.is_some_and(|b| in_bb(t.p, b)) && inside(t.p, &h.garden) { "back" } else { "front" };
                *yard.entry(format!("{side}:{}", t.kind)).or_default() += 1;
            }
        }
        let kkey = [h.kerb[0].to_bits(), h.kerb[1].to_bits()];
        let street_counts = kerb_cache.entry(kkey).or_insert_with(|| {
            let mut m: BTreeMap<String, usize> = BTreeMap::new();
            let cx = (h.kerb[0] * inv_reach_cell).floor() as i64;
            let cy = (h.kerb[1] * inv_reach_cell).floor() as i64;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if let Some(bucket) = unowned_grid.get(&(cx + dx, cy + dy)) {
                        for &i in bucket {
                            let t = &out[i];
                            if (t.p[0] - h.kerb[0]).hypot(t.p[1] - h.kerb[1]) <= reach {
                                *m.entry(format!("street:{}", t.kind)).or_default() += 1;
                            }
                        }
                    }
                }
            }
            m.into_iter().collect()
        });
        for (k, v) in street_counts.iter() {
            *yard.entry(k.clone()).or_default() += *v;
        }
        h.yard = yard;
    }
    c.layer.things = out;
    c.layer.stores = stores;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::game::{GameLayer, Home};
    use map::ledger::Ledger;
    use map::schema::{Map, Meta};
    use std::path::PathBuf;

    #[test]
    fn dry_residential_map_gets_urban_water_access() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let map = Map {
            meta: Meta { lat: 52.0, lon: 5.9, half_size: 80.0, label: "dry_test".into(), ..Meta::default() },
            ..Map::default()
        };
        let mut layer = GameLayer {
            homes: vec![Home {
                building: 0,
                door: [10.0, 10.0],
                kerb: [10.0, 15.0],
                garden: vec![vec![[5.0, 2.0], [15.0, 2.0], [15.0, 8.0], [5.0, 8.0], [5.0, 2.0]]],
                share: vec![vec![[0.0, 0.0], [20.0, 0.0], [20.0, 15.0], [0.0, 15.0], [0.0, 0.0]]],
                ..Home::default()
            }],
            ..GameLayer::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &map, layer: &mut layer, ledger: &mut ledger, grid: None };
        crate::grid::run(&mut ctx).expect("grid");
        run(&mut ctx).expect("things");
        let td = td().expect("things def");
        let water_count = ctx.layer.things.iter().filter(|t| td.kind.get(&t.kind).is_some_and(|k| k.water > 0.0)).count();
        assert!(water_count > 0, "dry residential map must synthesize realistic urban water access");
        assert!(ctx.layer.things.iter().any(|t| t.kind == "bird_bath" || t.kind == "drain_inlet"));
    }

    #[test]
    fn home_bin_and_pet_bowl_are_spatially_separated_and_outside_footprints() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let map = Map {
            meta: Meta { lat: 52.0, lon: 5.9, half_size: 40.0, label: "sep_test".into(), ..Meta::default() },
            ..Map::default()
        };
        let mut layer = GameLayer {
            homes: vec![Home {
                building: 0,
                door: [10.0, 10.0],
                kerb: [10.0, 15.0],
                garden: vec![vec![[5.0, 2.0], [15.0, 2.0], [15.0, 8.0], [5.0, 8.0], [5.0, 2.0]]],
                share: vec![vec![[0.0, 0.0], [20.0, 0.0], [20.0, 15.0], [0.0, 15.0], [0.0, 0.0]]],
                residents: vec![map::game::Resident { role: "dog".into(), age: 4, ..map::game::Resident::default() }],
                ..Home::default()
            }],
            ..GameLayer::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &map, layer: &mut layer, ledger: &mut ledger, grid: None };
        crate::grid::run(&mut ctx).expect("grid");
        run(&mut ctx).expect("things");
        let td = td().expect("things def");
        let bins: Vec<_> = ctx.layer.things.iter().filter(|t| t.kind == "home_bin").collect();
        let bowls: Vec<_> = ctx.layer.things.iter().filter(|t| t.kind == "pet_bowl" && !t.from.starts_with("interior:")).collect();
        assert!(!bins.is_empty());
        assert!(!bowls.is_empty());
        let bowl_r = td.kind["pet_bowl"].radius;
        for b in &bins {
            for p in &bowls {
                let d = (b.p[0] - p.p[0]).hypot(b.p[1] - p.p[1]);
                assert!(d >= 1.2, "home_bin and pet_bowl too close: {d}m at {:?} vs {:?}", b.p, p.p);
            }
        }
        for p in &bowls {
            for other in &ctx.layer.things {
                if other.from.starts_with("interior:") || std::ptr::eq(*p, other) {
                    continue;
                }
                let orad = td.kind.get(&other.kind).map_or(0.2, |k| k.radius);
                let d = (other.p[0] - p.p[0]).hypot(other.p[1] - p.p[1]);
                assert!(d >= orad + bowl_r, "pet_bowl inside {} footprint: d={d}, min={}", other.kind, orad + bowl_r);
            }
        }
    }
}
