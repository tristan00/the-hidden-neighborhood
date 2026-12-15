//! Homes: every dwelling of the map (a building whose kind, stated use, stated dwelling count or
//! lot says people live there), one home per dwelling. A home's share is its building's part of
//! the lot (the lot cut by the bisectors toward the lot's other dwelling buildings); its door is the
//! mapped one, else the wall point nearest the street (marked filled); its kerb point is on the
//! nearest street beside the carriageway, and its path the walk from door to kerb; its garden the
//! share behind the building; its garage bay and driveway axis where the map has them. The
//! households in them are drawn by `households`. Values: `defs/game/homes.toml`.

use crate::grid::pass::Walker;
use crate::route::{centroid, inside};
use crate::{access, body, def, households, path, Ctx};
use anyhow::Result;
use map::game::{Home, Link, Node};
use map::gx::{self, P};
use map::schema::{Building, Map, Pt};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct HomesDef {
    pub dwelling_kinds: Vec<String>,
    pub single_kinds: Vec<String>,
    pub non_dwelling_kinds: Vec<String>,
    pub residential_words: Vec<String>,
    pub min_footprint_m2: f64,
    pub usable_share: f64,
    pub door_kinds: Vec<String>,
    pub garage_kinds: Vec<String>,
    pub kerb_out: f64,
    pub kerb_classes: Vec<String>,
    pub drive_inset: f64,
}

fn p(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

pub fn ring_area(r: &[Pt]) -> f64 {
    (r.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>() * 0.5).abs()
}

/// the part of a ring on the side of the line through `o` that `n` points to (Sutherland-Hodgman)
pub fn clip(ring: &[Pt], o: Pt, n: Pt) -> Vec<Pt> {
    let side = |q: Pt| (q[0] - o[0]) * n[0] + (q[1] - o[1]) * n[1];
    let mut out: Vec<Pt> = vec![];
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa >= 0.0) != (sb >= 0.0) {
            let t = sa / (sa - sb);
            out.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
        }
    }
    if let Some(f) = out.first().copied() {
        out.push(f);
    }
    if out.len() < 4 {
        return vec![];
    }
    out
}

fn words_in(text: &str, words: &[String]) -> bool {
    let t = text.to_lowercase();
    !t.is_empty() && words.iter().any(|w| t.contains(w.as_str()))
}

/// the lot each building stands in (its mapped lot, else the lot holding its centre)
fn lot_of(map: &Map) -> Vec<Option<usize>> {
    let mut out = vec![None; map.buildings.len()];
    for (li, l) in map.lots.iter().enumerate() {
        for b in l.buildings.iter().chain(l.house.iter()) {
            if let Some(x) = out.get_mut(*b) {
                x.get_or_insert(li);
            }
        }
    }
    for (bi, b) in map.buildings.iter().enumerate() {
        if out[bi].is_none() && !b.rings.is_empty() {
            let c = centroid(&b.rings);
            out[bi] = map.lots.iter().position(|l| inside(c, &l.rings));
        }
    }
    out
}

/// dwellings in a building: stated, else one in a one-household kind or a lot's house, else its
/// usable floor area over a dwelling's mean area
fn dwellings(map: &Map, d: &HomesDef, bi: usize, b: &Building, lot: Option<usize>, apartment_m2: Option<f64>) -> u32 {
    if d.non_dwelling_kinds.contains(&b.kind) || b.rings.first().is_none_or(|r| ring_area(r) < d.min_footprint_m2) {
        return 0;
    }
    let lot_use = lot.map(|l| map.lots[l].land_use.as_str()).unwrap_or("");
    let is_house = lot.is_some_and(|l| map.lots[l].house == Some(bi));
    // a residential lot's use speaks for its buildings only when the lot names no house: where it
    // does, the other buildings on it are its garage and sheds
    let lot_speaks = lot.is_some_and(|l| map.lots[l].house.is_none()) && b.use_.is_empty() && words_in(lot_use, &d.residential_words);
    let lives = d.dwelling_kinds.contains(&b.kind) || words_in(&b.use_, &d.residential_words) || b.units.is_some_and(|u| u > 0) || is_house || lot_speaks;
    if !lives {
        return 0;
    }
    if let Some(u) = b.units.filter(|u| *u > 0) {
        return u;
    }
    if d.single_kinds.contains(&b.kind) || is_house {
        return 1;
    }
    match apartment_m2 {
        Some(a) => ((b.levels.max(1.0) * ring_area(&b.rings[0]) * d.usable_share / a).round() as u32).max(1),
        None => 1,
    }
}

/// precomputed kerb street geometry for fast repeated nearest-kerb lookups
struct KerbStreet<'a> {
    idx: usize,
    street: &'a map::schema::Street,
    line: Vec<P>,
    bb: [f64; 4],
}

fn kerb_streets<'a>(map: &'a Map, d: &HomesDef) -> Vec<KerbStreet<'a>> {
    map.streets
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.context && d.kerb_classes.contains(&s.class) && s.line.len() >= 2)
        .map(|(idx, street)| {
            let line: Vec<P> = street.line.iter().map(|x| p(*x)).collect();
            let bb = line.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
                [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
            });
            KerbStreet { idx, street, line, bb }
        })
        .collect()
}

/// the nearest point on a kerb street's carriageway edge (plus kerb_out) to a point: (point,
/// street index)
fn kerb(streets: &[KerbStreet<'_>], half_size: f64, d: &HomesDef, q: Pt) -> Option<(Pt, usize)> {
    let qp = p(q);
    let mut best: Option<(f64, Pt, usize)> = None;
    for ks in streets {
        if let Some((bd, _, _)) = best {
            let dx = (ks.bb[0] - q[0]).max(0.0).max(q[0] - ks.bb[2]);
            let dy = (ks.bb[1] - q[1]).max(0.0).max(q[1] - ks.bb[3]);
            if dx * dx + dy * dy >= bd * bd {
                continue;
            }
        }
        let s = ks.street;
        let (c, _, seg) = gx::line_closest(qp, &ks.line);
        let dist = gx::dist(c, qp);
        if best.as_ref().is_some_and(|b| b.0 <= dist) {
            continue;
        }
        let dir = gx::norm(gx::sub(ks.line[seg + 1], ks.line[seg]));
        let left = gx::cross(dir, gx::sub(qp, c)) > 0.0;
        let side = if left { 0 } else { 1 };
        let n = if left { gx::perp(dir) } else { gx::mul(gx::perp(dir), -1.0) };
        // land on the sidewalk when the side has one, else just inside the carriageway edge
        let off = if s.sidewalk[side] > 0.0 {
            s.half[side] + s.verge[side] + (s.sidewalk[side] * 0.5).min(d.kerb_out)
        } else {
            (s.half[side] - d.kerb_out.min(s.half[side] * 0.5)).max(0.0)
        };
        let k = gx::add(c, gx::mul(n, off));
        if k.x.abs().max(k.y.abs()) > half_size {
            continue;
        }
        best = Some((dist, [k.x, k.y], ks.idx));
    }
    best.map(|b| (b.1, b.2))
}

/// points along a building's outer walls a cell apart, each with the wall's outward normal
fn wall_points(b: &Building, step: f64) -> Vec<(Pt, Pt)> {
    let Some(r) = b.rings.first() else { return vec![] };
    let area: f64 = r.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum();
    let mut out = vec![];
    for w in r.windows(2) {
        let (a, z) = (p(w[0]), p(w[1]));
        let len = gx::dist(a, z);
        let dir = gx::norm(gx::sub(z, a));
        let n = if area > 0.0 { gx::mul(gx::perp(dir), -1.0) } else { gx::perp(dir) };
        let k = (len / step).floor() as usize;
        for i in 0..k {
            let q = gx::lerp(a, z, (i as f64 + 0.5) / k as f64);
            out.push(([q.x, q.y], [n.x, n.y]));
        }
    }
    out
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: HomesDef = def("homes")?;
    let map = c.map;
    let census = households::census(map)?;
    let lots = lot_of(map);
    // where the map's interior divides a dwelling building into units, those are its homes
    let mut inner: BTreeMap<usize, std::collections::BTreeSet<usize>> = BTreeMap::new();
    for int in &map.interiors {
        for r in int.levels.iter().flat_map(|l| l.rooms.iter()) {
            if let Some(u) = r.unit {
                inner.entry(int.building).or_default().insert(u);
            }
        }
    }
    let units: Vec<u32> = map
        .buildings
        .iter()
        .enumerate()
        .map(|(bi, b)| {
            let n = dwellings(map, &d, bi, b, lots[bi], census.as_ref().map(|x| x.apartment_m2));
            match inner.get(&bi) {
                Some(us) if n > 0 => us.len() as u32,
                _ => n,
            }
        })
        .collect();
    let g = c.grid()?;
    let private = access::private_lots(map)?;
    let person = body::all()?.remove("person").expect("the person body");
    let pd = path::pd()?;
    let reach = crate::route::rd()?.entry_reach;
    let mut homes = vec![];
    let mut new_doors: Vec<(usize, Pt, Pt)> = vec![];
    let (mut no_lot, mut no_path, mut filled_doors, mut back_doors) = (0, 0, 0, 0);
    let w0 = Walker::new(g, &person, map, &private);
    let parts = path::parts(&w0);
    // kerbside targets: sidewalk/walk cells beside an actual street carriageway, or the street
    // carriageway edge itself where no sidewalk runs beside it (never unrelated asphalt parking
    // lots or private lot paving off streets/walks)
    let mut street_carr = vec![false; g.f.len()];
    let mut walk_surf = vec![false; g.f.len()];
    for s in map.streets.iter().filter(|s| !s.bridge && !s.context && s.line.len() >= 2) {
        let l: Vec<P> = s.line.iter().map(|q| p(*q)).collect();
        if s.lanes > 0 {
            // inset by half a cell so edge cells never land right on the carriageway boundary
            let inset = g.f.cell * 0.5;
            let poly = gx::strip(&l, (s.half[0] - inset).max(0.25), (s.half[1] - inset).max(0.25));
            crate::grid::raster::cells_in(&g.f, &gx::rings_of(&poly), |k| street_carr[k] = true);
        }
        for side in 0..2 {
            if s.sidewalk[side] > 0.0 {
                let from = s.half[side] + s.verge[side];
                let to = from + s.sidewalk[side];
                let poly = if side == 0 { gx::strip(&l, to, -from) } else { gx::strip(&l, -from, to) };
                crate::grid::raster::cells_in(&g.f, &gx::rings_of(&poly), |k| walk_surf[k] = true);
            }
        }
    }
    let mut kerbside = vec![false; g.f.len()];
    let r = (d.kerb_out / g.f.cell).ceil() as i64;
    for k in (0..g.f.len()).filter(|k| street_carr[*k]) {
        let (i, j) = g.f.ij(k);
        if w0.stand(k) {
            let edge = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|(di, dj)| g.f.k(i + di, j + dj).is_some_and(|m| !street_carr[m]));
            if edge {
                kerbside[k] = true;
            }
        }
        for dj in -r..=r {
            for di in -r..=r {
                if let Some(m) = g.f.k(i + di, j + dj) {
                    if !street_carr[m] && !g.drive[m] && w0.stand(m) && walk_surf[m] {
                        kerbside[m] = true;
                    }
                }
            }
        }
    }
    use rayon::prelude::*;
    let k_streets = kerb_streets(map, &d);
    let car_half = crate::traffic::td()?.car[0] * 0.5;
    let bld_centroids: Vec<Pt> = map.buildings.iter().map(|b| centroid(&b.rings)).collect();
    let garages: Vec<(usize, Pt)> = map
        .buildings
        .iter()
        .enumerate()
        .filter(|(_, o)| d.garage_kinds.contains(&o.kind))
        .map(|(oi, _)| (oi, bld_centroids[oi]))
        .collect();
    let driveways: Vec<(usize, Pt)> = map
        .surfaces
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == "driveway")
        .map(|(si, s)| (si, centroid(&s.rings)))
        .collect();
    let lot_dwellings: BTreeMap<usize, Vec<usize>> = {
        let mut m: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for bi in 0..map.buildings.len() {
            if units[bi] > 0 {
                if let Some(li) = lots[bi] {
                    m.entry(li).or_default().push(bi);
                }
            }
        }
        m
    };
    struct BuiltHome {
        homes: Vec<Home>,
        new_doors: Vec<(usize, Pt, Pt)>,
        no_lot: usize,
        filled_doors: usize,
        back_doors: usize,
        no_path: usize,
    }
    let dwelling_blds: Vec<usize> = (0..map.buildings.len()).filter(|&bi| units[bi] > 0).collect();
    let results: Vec<BuiltHome> = dwelling_blds
        .par_iter()
        .map(|&bi| {
            let b = &map.buildings[bi];
            let bc = bld_centroids[bi];
            let mut no_lot_i = 0usize;
            let mut filled_doors_i = 0usize;
            let mut back_doors_i = 0usize;
            let mut no_path_i = 0usize;
            let mut doors_i = vec![];
            // the share: the lot cut by the bisectors toward the lot's other dwellings
            let share: Vec<Pt> = match lots[bi] {
                Some(li) => {
                    let mut ring = map.lots[li].rings.first().cloned().unwrap_or_default();
                    if let Some(siblings) = lot_dwellings.get(&li) {
                        for &oi in siblings {
                            if oi == bi {
                                continue;
                            }
                            let oc = bld_centroids[oi];
                            let mid = [(bc[0] + oc[0]) * 0.5, (bc[1] + oc[1]) * 0.5];
                            ring = clip(&ring, mid, [bc[0] - oc[0], bc[1] - oc[1]]);
                        }
                    }
                    ring
                }
                None => {
                    no_lot_i += 1;
                    vec![]
                }
            };
            let mapped = b.doors.iter().enumerate().find(|(_, dr)| d.door_kinds.contains(&dr.kind));
            let street = kerb(&k_streets, map.meta.half_size, &d, bc);
            // a wall point whose outside a person stands on, in the map, nearest a target; on the
            // ground of `part` when one is
            let walls = wall_points(b, g.f.cell);
            let out_cell = |q: Pt, n: Pt| g.f.at([q[0] + n[0] * reach, q[1] + n[1] * reach]).filter(|k| parts[*k] != u32::MAX);
            let wall_near = |to: Pt, part: Option<u32>| {
                let open: Vec<(Pt, Pt, usize)> = walls.iter().filter_map(|(q, n)| out_cell(*q, *n).map(|k| (*q, *n, k))).collect();
                let on: Vec<&(Pt, Pt, usize)> = open.iter().filter(|x| part.is_none_or(|pt| parts[x.2] == pt)).collect();
                let pool = if on.is_empty() { open.iter().collect() } else { on };
                pool.into_iter().min_by(|x, y| gx::dist(p(x.0), p(to)).total_cmp(&gx::dist(p(y.0), p(to)))).map(|x| (x.0, x.1))
            };
            let kerb_part = street.and_then(|s| path::nearest(&w0, s.0, pd.snap)).map(|k| parts[k]);
            let (door, dir, door_from) = match mapped {
                Some((di, dr)) => (dr.p, dr.dir, format!("building:{bi}/door:{di}")),
                None => {
                    let toward = street.map(|s| s.0).unwrap_or(bc);
                    let Some((q, n)) = wall_near(toward, kerb_part) else {
                        return BuiltHome { homes: vec![], new_doors: doors_i, no_lot: no_lot_i, filled_doors: filled_doors_i, back_doors: back_doors_i, no_path: no_path_i };
                    };
                    filled_doors_i += 1;
                    doors_i.push((bi, q, n));
                    (q, n, String::new())
                }
            };
            let outside = [door[0] + dir[0] * reach, door[1] + dir[1] * reach];
            // the kerb point: the nearest standing room beside a carriageway by walking (not by
            // straight distance), and the walk to it
            let mut walker = Walker::new(g, &person, map, &private);
            walker.own = lots[bi].map(|l| l as u32 + 1).unwrap_or(0);
            let cells = path::nearest(&walker, outside, pd.snap).and_then(|k| path::to_nearest(&walker, &pd, k, |m| kerbside[m]));
            let path = cells.map(|cs| path::pull(&walker, &cs)).unwrap_or_default();
            if path.is_empty() {
                no_path_i += 1;
            }
            let kp = path.last().copied().unwrap_or_else(|| kerb(&k_streets, map.meta.half_size, &d, outside).map(|k| k.0).unwrap_or(outside));
            // the garden: the share behind the building, away from the kerb
            let away = [bc[0] - kp[0], bc[1] - kp[1]];
            let garden = if share.is_empty() { vec![] } else { clip(&share, bc, away) };
            let garden_rings = if garden.is_empty() { vec![] } else { gx::rings_of(&gx::minus(&gx::poly_of(&vec![garden]), &gx::poly_of(&b.rings))) };
            // a back door where the garden is ground the front door does not reach (a courtyard or a
            // fenced back garden): on the wall nearest the garden's largest such piece, marked filled
            let front = path::nearest(&w0, outside, pd.snap).map(|k| parts[k]);
            let mut pieces: BTreeMap<u32, (usize, f64, f64)> = BTreeMap::new();
            crate::grid::raster::cells_in(&g.f, &garden_rings, |k| {
                if parts[k] != u32::MAX && Some(parts[k]) != front {
                    let c = g.f.centre(k);
                    let e = pieces.entry(parts[k]).or_default();
                    *e = (e.0 + 1, e.1 + c[0], e.2 + c[1]);
                }
            });
            let back = pieces.iter().max_by(|a, b| a.1 .0.cmp(&b.1 .0).then(b.0.cmp(a.0))).and_then(|(pt, (n, x, y))| wall_near([x / *n as f64, y / *n as f64], Some(*pt)).filter(|(q, nn)| out_cell(*q, *nn).is_some_and(|k| parts[k] == *pt)));
            if let Some((q, n)) = back {
                back_doors_i += 1;
                doors_i.push((bi, q, n));
            }
            // the garage bay: half a car inside a garage door of the building, else in a garage on
            // the share
            let bay = |bb: &Building| bb.doors.iter().find(|x| x.kind == "garage").map(|x| [x.p[0] - x.dir[0] * car_half, x.p[1] - x.dir[1] * car_half]);
            let garage = bay(b).or_else(|| {
                if share.is_empty() {
                    return None;
                }
                garages
                    .iter()
                    .filter(|&&(_, oc)| inside(oc, std::slice::from_ref(&share)))
                    .find_map(|&(oi, oc)| bay(&map.buildings[oi]).or(Some(oc)))
            });
            // the driveway's axis, street end first
            let drive = if share.is_empty() {
                None
            } else {
                driveways
                    .iter()
                    .filter(|&&(_, dc)| inside(dc, std::slice::from_ref(&share)))
                    .find_map(|&(si, _)| {
                        let s = &map.surfaces[si];
                        let (ctr, ax, hl, _) = gx::obb(&gx::poly_of(&s.rings))?;
                        let r = (hl - d.drive_inset).max(0.0);
                        let (a, z) = (gx::add(ctr, gx::mul(ax, r)), gx::sub(ctr, gx::mul(ax, r)));
                        let (a, z) = if gx::dist(a, p(kp)) <= gx::dist(z, p(kp)) { (a, z) } else { (z, a) };
                        Some([[a.x, a.y], [z.x, z.y]])
                    })
            };
            let mut bhomes = Vec::with_capacity(units[bi] as usize);
            for u in 0..units[bi] {
                let mut filled = vec![];
                if door_from.is_empty() {
                    filled.push("door".to_string());
                }
                if back.is_some() {
                    filled.push("back_door".to_string());
                }
                bhomes.push(Home {
                    building: bi,
                    unit: u,
                    lot: lots[bi],
                    share: if share.is_empty() { vec![] } else { vec![share.clone()] },
                    door,
                    door_from: door_from.clone(),
                    kerb: gx::round_pt(p(kp)),
                    path: path.clone(),
                    garden: garden_rings.clone(),
                    back_door: back.map(|b| b.0),
                    garage,
                    drive,
                    yard: Default::default(),
                    residents: vec![],
                    cars: 0,
                    owner: None,
                    filled,
                });
            }
            BuiltHome { homes: bhomes, new_doors: doors_i, no_lot: no_lot_i, filled_doors: filled_doors_i, back_doors: back_doors_i, no_path: no_path_i }
        })
        .collect();
    for r in results {
        homes.extend(r.homes);
        new_doors.extend(r.new_doors);
        no_lot += r.no_lot;
        filled_doors += r.filled_doors;
        back_doors += r.back_doors;
        no_path += r.no_path;
    }
    // a door chosen here is a way in like a mapped one
    let indoor = |r: &map::game::Route, bi: usize| r.nodes.iter().position(|n| n.kind == "indoor" && n.from == format!("building:{bi}"));
    for (bi, q, n) in new_doors {
        let out = [q[0] + n[0] * reach, q[1] + n[1] * reach];
        let z = map.terrain.as_ref().map(|t| t.at(out)).unwrap_or(0.0);
        let Some(ind) = indoor(&c.layer.route, bi) else { continue };
        c.layer.route.nodes.push(Node { kind: "door".into(), p: gx::round_pt(p(out)), z, slope: 0.0, from: format!("building:{bi}") });
        let a = c.layer.route.nodes.len() - 1;
        let rise = c.layer.route.nodes[ind].z - z;
        c.layer.route.links.push(Link { a, b: ind, kind: "enter".into(), length: reach, rise, width: 0.0, both: true });
    }
    if no_lot > 0 {
        c.note("homes", "shares", format!("{no_lot} dwelling buildings stand in no mapped lot: their homes have no share and no garden"));
    }
    if filled_doors > 0 {
        c.note("homes", "doors", format!("{filled_doors} dwelling buildings have no mapped door: the wall point nearest the street with standing room outside it, marked filled"));
    }
    if back_doors > 0 {
        c.note("homes", "back doors", format!("{back_doors} dwelling buildings have garden ground the front door does not reach and no mapped door to it: a back door on the wall nearest it, marked filled"));
    }
    if no_path > 0 {
        c.note("homes", "front paths", format!("{no_path} dwelling buildings have no walk from the door to the kerb on the walk grid (left empty, not drawn straight)"));
    }
    c.layer.homes = homes;
    households::run(c, census)?;
    Ok(())
}
