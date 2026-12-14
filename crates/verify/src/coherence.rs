//! Coherence: what a built map must hold together, read from map.json alone. Each check counts its
//! failures and names a few, so a failing map points at its faults. Tolerances are in
//! `defs/coherence.toml`.

use map::claims::matches;
use map::defs;
use map::gx::{self, P};
use map::schema::Map;
use anyhow::{Context, Result};
use geo::{Area, BooleanOps, Contains, Distance, Euclidean, Intersects, MultiPolygon};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// surface kinds a carriageway is drawn with
    carriageway_surfaces: String,
    /// spacing of samples along street centrelines and marking lines (m)
    sample: f64,
    /// a street's centreline may run off its carriageway surface for at most this (m), at junctions and the edge
    max_gap: f64,
    /// a lot must come this close (m) to a street's outer edge (property line)
    lot_reach: f64,
    /// cell of the walk from the carriageway to the lots (m)
    flood_cell: f64,
    /// surfaces the walk may take across a built lot (shared drives)
    drive_through: String,
    /// surface kinds a vehicle drives on, and how close (m) two of them must be to connect
    drivable_surfaces: String,
    drive_reach: f64,
    /// building footprint over a carriageway, and barrier length on one, tolerated (m², m)
    overlap_area: f64,
    overlap_len: f64,
    /// prop kinds that may stand on a carriageway
    props_on_carriageway: String,
    /// a standing thing (prop, trunk, barrier) may stand this far (m) inside a carriageway's edge
    stand_slack: f64,
    /// a marking may leave the carriageway by this much (m)
    marking_slack: f64,
    /// things within this distance (m) of the map's edge may be reached from beyond it
    edge_m: f64,
    /// failures named per check
    examples: usize,
}

pub struct Check {
    pub name: &'static str,
    pub tested: usize,
    pub failed: Vec<String>,
}

/// every check on a map, with the tolerances of `defs/coherence.toml`
pub fn check_map(map: &Map) -> Result<Vec<Check>> {
    let d: Def = defs::load("coherence")?;
    let mut out = check(map, &d);
    // what fill made: interiors and yards (crates/verify/src/fill.rs)
    out.extend(crate::fill::check_map(map)?);
    Ok(out)
}

pub fn run(dir: &Path) -> Result<()> {
    let d: Def = defs::load("coherence")?;
    let path = dir.join("map.json");
    let map: Map = serde_json::from_slice(&std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?)?;
    let t = std::time::Instant::now();
    let checks = check_map(&map)?;
    let mut out = serde_json::Map::new();
    let mut failing = 0;
    for c in &checks {
        println!("{:<40} {:>5} tested {:>5} failed  {}", c.name, c.tested, c.failed.len(), c.failed.iter().take(d.examples).cloned().collect::<Vec<_>>().join("; "));
        failing += (!c.failed.is_empty()) as usize;
        out.insert(c.name.into(), json!({"tested": c.tested, "failed": c.failed.len(), "failures": c.failed}));
    }
    out.insert("seconds".into(), Value::from(t.elapsed().as_secs_f64()));
    std::fs::write(dir.join("check.json"), serde_json::to_vec_pretty(&Value::Object(out))?)?;
    println!("{} of {} checks fail ({:.1}s) -> {}", failing, checks.len(), t.elapsed().as_secs_f64(), dir.join("check.json").display());
    Ok(())
}

fn pts(l: &[[f64; 2]]) -> Vec<P> {
    l.iter().map(|q| P { x: q[0], y: q[1] }).collect()
}

fn check(map: &Map, d: &Def) -> Vec<Check> {
    let half = map.meta.half_size;
    let inside = |p: P| p.x.abs() <= half && p.y.abs() <= half;
    // a thing crossing the map's edge may be reached from beyond it
    let whole = |m: &MultiPolygon| m.0.iter().all(|p| p.exterior().0.iter().all(|q| q.x.abs() < half - d.edge_m && q.y.abs() < half - d.edge_m));
    // every street's ground (lots reach it; buildings stay off it), and the carriageways of streets
    // with traffic lanes (a pedestrian street is walking surface: things may stand on it)
    let ground: Vec<MultiPolygon> = map.streets.iter().filter(|s| !s.bridge).map(|s| gx::strip(&pts(&s.line), s.half[0], s.half[1])).collect();
    let street_ground = gx::union_all(&ground);
    let carriage = gx::union_all(&map.streets.iter().filter(|s| !s.bridge && s.lanes > 0).map(|s| gx::strip(&pts(&s.line), s.half[0], s.half[1])).collect::<Vec<_>>());
    let outer = gx::union_all(&map.streets.iter().map(|s| gx::strip(&pts(&s.line), s.half[0] + s.verge[0] + s.sidewalk[0], s.half[1] + s.verge[1] + s.sidewalk[1])).collect::<Vec<_>>());
    let road_surf = gx::union_all(&map.surfaces.iter().filter(|s| matches(Some(&s.kind), &d.carriageway_surfaces)).map(|s| gx::poly_of(&s.rings)).collect::<Vec<_>>());
    let decks = gx::union_all(&map.bridges.iter().map(|b| gx::poly_of(&b.rings)).collect::<Vec<_>>());
    let mut out = vec![];

    // one street gives one road: its centreline runs on carriageway surface, short gaps aside
    let mut c = Check { name: "streets run on their carriageway", tested: 0, failed: vec![] };
    for s in &map.streets {
        let l = pts(&s.line);
        let len = gx::length(&l);
        let n = (len / d.sample).ceil().max(1.0) as usize;
        let (mut gap, mut worst) = (0.0f64, 0.0f64);
        let mut any = false;
        for k in 0..=n {
            let (p, _) = gx::along(&l, len * k as f64 / n as f64);
            if !inside(p) {
                gap = 0.0;
                continue;
            }
            any = true;
            let on = road_surf.contains(&geo::Point(p)) || decks.contains(&geo::Point(p));
            gap = if on { 0.0 } else { gap + len / n as f64 };
            worst = worst.max(gap);
        }
        if any {
            c.tested += 1;
            if worst > d.max_gap {
                c.failed.push(format!("street {} {} off its surface for {:.0} m", s.id, s.name, worst));
            }
        }
    }
    out.push(c);

    // every lot reaches a street: it meets the street's property line, or one can walk to it from a
    // carriageway without crossing a building or another built lot (common land, a parent parcel
    // around its lots, and verges are open), or a building standing on it also stands on land one
    // walks to (one structure over several parcels is entered from that land)
    let mut c = Check { name: "lots reach a street", tested: 0, failed: vec![] };
    let cell = d.flood_cell;
    let n = (2.0 * half / cell).ceil() as usize;
    let ni = n as i64;
    let px = |p: &[f64; 2]| ((p[0] + half) / cell, (half - p[1]) / cell);
    let rings_px = |r: &Vec<Vec<[f64; 2]>>| -> Vec<Vec<(f64, f64)>> { r.iter().map(|ring| ring.iter().map(px).collect()).collect() };
    // owner of each cell: a built lot's index, BLD for a building, FREE otherwise
    const FREE: usize = usize::MAX;
    const BLD: usize = usize::MAX - 1;
    let mut owner = vec![FREE; n * n];
    let lot_polys: Vec<MultiPolygon> = map.lots.iter().map(|l| gx::poly_of(&l.rings)).collect();
    // a lot whose holes hold other lots is their parent parcel (common land): it is how they are reached
    let inner: Vec<Option<P>> = lot_polys.iter().map(|m| geo::InteriorPoint::interior_point(m).map(|q| q.0)).collect();
    let parent = |j: usize| {
        lot_polys[j].0.iter().flat_map(|p| p.interiors()).any(|h| {
            let hole = geo::Polygon::new(h.clone(), vec![]);
            inner.iter().enumerate().any(|(k, q)| k != j && q.is_some_and(|q| hole.contains(&geo::Point(q))))
        })
    };
    for (j, l) in map.lots.iter().enumerate() {
        if !l.buildings.is_empty() && !parent(j) {
            map::scan::scan_fill(&rings_px(&l.rings), ni, ni, |x, y| owner[y as usize * n + x as usize] = j);
        }
    }
    let mut bld_at = vec![usize::MAX; n * n];
    for (bi, b) in map.buildings.iter().enumerate() {
        map::scan::scan_fill(&rings_px(&b.rings), ni, ni, |x, y| {
            owner[y as usize * n + x as usize] = BLD;
            bld_at[y as usize * n + x as usize] = bi;
        });
    }
    // drives cross lots: a shared drive over a neighbour's lot is how a rear lot is reached
    let mut drive = vec![false; n * n];
    for s in map.surfaces.iter().filter(|s| matches(Some(&s.kind), &d.drive_through)) {
        map::scan::scan_fill(&rings_px(&s.rings), ni, ni, |x, y| {
            let k = y as usize * n + x as usize;
            drive[k] = owner[k] != BLD;
        });
    }
    let mut road = vec![false; n * n];
    let carriage_rings = gx::rings_of(&street_ground);
    map::scan::scan_fill(&rings_px(&carriage_rings), ni, ni, |x, y| road[y as usize * n + x as usize] = true);
    let mut open = vec![false; n * n];
    let mut stack: Vec<usize> = (0..n * n).filter(|&i| road[i] && owner[i] != BLD).collect();
    for &i in &stack {
        open[i] = true;
    }
    while let Some(i) = stack.pop() {
        let (x, y) = ((i % n) as i64, (i / n) as i64);
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (u, v) = (x + dx, y + dy);
            if u < 0 || v < 0 || u >= ni || v >= ni {
                continue;
            }
            let k = v as usize * n + u as usize;
            if !open[k] && (owner[k] == FREE || road[k] || drive[k]) {
                open[k] = true;
                stack.push(k);
            }
        }
    }
    let beside_open = |i: usize| {
        let (x, y) = ((i % n) as i64, (i / n) as i64);
        [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
            let (u, v) = (x + dx, y + dy);
            u >= 0 && v >= 0 && u < ni && v < ni && open[v as usize * n + u as usize]
        })
    };
    let mut entered = vec![false; map.buildings.len()];
    for i in 0..n * n {
        if bld_at[i] != usize::MAX && !entered[bld_at[i]] && beside_open(i) {
            entered[bld_at[i]] = true;
        }
    }
    let mut cells_of: Vec<Vec<usize>> = vec![vec![]; map.lots.len()];
    for (j, l) in map.lots.iter().enumerate() {
        map::scan::scan_fill(&rings_px(&l.rings), ni, ni, |x, y| cells_of[j].push(y as usize * n + x as usize));
    }
    // a lot is reached at its street's property line, by open land in or beside it, or through an
    // entered building on it; a building on a reached lot is entered (repeated until nothing changes)
    let tested: Vec<usize> = (0..map.lots.len()).filter(|&li| !lot_polys[li].0.is_empty() && whole(&lot_polys[li])).collect();
    let mut reached = vec![false; map.lots.len()];
    for &li in &tested {
        reached[li] = Euclidean.distance(&lot_polys[li], &outer) <= d.lot_reach || cells_of[li].iter().any(|&i| open[i] || beside_open(i));
    }
    loop {
        for li in 0..map.lots.len() {
            if reached[li] {
                for &i in &cells_of[li] {
                    if bld_at[i] != usize::MAX {
                        entered[bld_at[i]] = true;
                    }
                }
            }
        }
        let mut changed = false;
        for &li in &tested {
            if !reached[li] && cells_of[li].iter().any(|&i| bld_at[i] != usize::MAX && entered[bld_at[i]]) {
                reached[li] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for &li in &tested {
        c.tested += 1;
        if !reached[li] {
            let l = &map.lots[li];
            c.failed.push(format!("lot {} ({}) at {:.0} m", l.id, l.land_use, Euclidean.distance(&lot_polys[li], &outer)));
        }
    }
    out.push(c);

    // driveways reach the carriageway, directly or through other drivable surfaces
    let mut c = Check { name: "driveways reach the carriageway", tested: 0, failed: vec![] };
    let drivable: Vec<(usize, MultiPolygon)> = map.surfaces.iter().enumerate().filter(|(_, s)| matches(Some(&s.kind), &d.drivable_surfaces)).map(|(i, s)| (i, gx::poly_of(&s.rings))).collect();
    let mut reach = vec![false; drivable.len()];
    let mut queue: Vec<usize> = vec![];
    for (k, (_, m)) in drivable.iter().enumerate() {
        if Euclidean.distance(m, &carriage) <= d.drive_reach || m.intersects(&carriage) {
            reach[k] = true;
            queue.push(k);
        }
    }
    while let Some(k) = queue.pop() {
        for j in 0..drivable.len() {
            if !reach[j] && Euclidean.distance(&drivable[k].1, &drivable[j].1) <= d.drive_reach {
                reach[j] = true;
                queue.push(j);
            }
        }
    }
    for (k, (i, m)) in drivable.iter().enumerate() {
        if map.surfaces[*i].kind != "driveway" {
            continue;
        }
        if !whole(m) {
            continue;
        }
        c.tested += 1;
        if !reach[k] {
            let a = geo::InteriorPoint::interior_point(m).map(|p| format!("({:.0}, {:.0})", p.x(), p.y())).unwrap_or_default();
            c.failed.push(format!("driveway {i} at {a}"));
        }
    }
    out.push(c);

    // buildings clear of carriageways
    let mut c = Check { name: "buildings clear of carriageways", tested: 0, failed: vec![] };
    for b in &map.buildings {
        let poly = gx::poly_of(&b.rings);
        c.tested += 1;
        let over = poly.intersection(&gx::parts_near(&carriage, &poly)).unsigned_area();
        if over > d.overlap_area {
            // the street whose carriageway covers most of it, and how its width was set
            let by = map.streets.iter().filter(|s| !s.bridge && s.lanes > 0).map(|s| (poly.intersection(&gx::strip(&pts(&s.line), s.half[0], s.half[1])).unsigned_area(), s)).max_by(|a, b| a.0.total_cmp(&b.0));
            let st = by.map(|(_, s)| format!(" (street {} {} '{}', carriageway {:.1}+{:.1} m, {})", s.id, s.class, s.name, s.half[0], s.half[1], if s.inferred.iter().any(|x| x == "width") { "width inferred" } else { "width stated" })).unwrap_or_default();
            c.failed.push(format!("building {} ({}) {:.1} m² on a carriageway{st}", b.id, b.class, over));
        }
    }
    out.push(c);

    // a thing standing right at the kerb is within the error of both positions: only one deeper in fails
    let deep = gx::union_all(&map.streets.iter().filter(|s| !s.bridge && s.lanes > 0).map(|s| geo::Buffer::buffer(&gx::strip(&pts(&s.line), s.half[0], s.half[1]), -d.stand_slack)).collect::<Vec<_>>());
    // barriers off carriageways, gates and bridge decks aside
    let mut c = Check { name: "barriers off carriageways", tested: 0, failed: vec![] };
    for (i, b) in map.barriers.iter().enumerate() {
        let l = pts(&b.line);
        let len = gx::length(&l);
        let n = (len / d.sample).ceil().max(1.0) as usize;
        let mut on = 0.0;
        for k in 0..n {
            let at = len * (k as f64 + 0.5) / n as f64;
            if b.gates.iter().any(|g| at >= g.from && at <= g.to) {
                continue;
            }
            let (p, _) = gx::along(&l, at);
            if deep.contains(&geo::Point(p)) && !decks.contains(&geo::Point(p)) {
                on += len / n as f64;
            }
        }
        c.tested += 1;
        if on > d.overlap_len {
            c.failed.push(format!("{} {i} ({}) {:.1} m on a carriageway", b.kind, b.source, on));
        }
    }
    out.push(c);

    // footprints never overlap: one building per spot
    let mut c = Check { name: "buildings do not overlap", tested: 0, failed: vec![] };
    let bpolys: Vec<MultiPolygon> = map.buildings.iter().map(|b| gx::poly_of(&b.rings)).collect();
    for i in 0..bpolys.len() {
        c.tested += 1;
        let bi = geo::BoundingRect::bounding_rect(&bpolys[i]);
        for j in i + 1..bpolys.len() {
            let (Some(a), Some(b)) = (bi, geo::BoundingRect::bounding_rect(&bpolys[j])) else { continue };
            if a.max().x < b.min().x || b.max().x < a.min().x || a.max().y < b.min().y || b.max().y < a.min().y {
                continue;
            }
            let o = bpolys[i].intersection(&bpolys[j]).unsigned_area();
            if o > d.overlap_area {
                c.failed.push(format!("buildings {} and {} share {:.1} m²", map.buildings[i].id, map.buildings[j].id, o));
            }
        }
    }
    out.push(c);

    // standing things: props, tree trunks and shrubs off carriageways and out of buildings
    let blds = gx::union_all(&map.buildings.iter().map(|b| gx::poly_of(&b.rings)).collect::<Vec<_>>());
    let mut c = Check { name: "props off carriageways and buildings", tested: 0, failed: vec![] };
    for p in &map.props {
        let q = geo::Point(P { x: p.p[0], y: p.p[1] });
        c.tested += 1;
        if (deep.contains(&q) && !matches(Some(&p.kind), &d.props_on_carriageway)) || blds.contains(&q) {
            c.failed.push(format!("{} ({}) at ({:.0}, {:.0})", p.kind, p.source, p.p[0], p.p[1]));
        }
    }
    out.push(c);
    let mut c = Check { name: "tree trunks off carriageways and buildings", tested: 0, failed: vec![] };
    for t in &map.trees {
        let q = geo::Point(P { x: t.p[0], y: t.p[1] });
        c.tested += 1;
        if deep.contains(&q) || blds.contains(&q) {
            c.failed.push(format!("tree ({}) at ({:.0}, {:.0})", t.source, t.p[0], t.p[1]));
        }
    }
    out.push(c);
    let mut c = Check { name: "shrubs off carriageways and buildings", tested: 0, failed: vec![] };
    let solid = gx::union_all(&[carriage.clone(), blds.clone()]);
    for (i, s) in map.shrubs.iter().enumerate() {
        let poly = gx::poly_of(&s.rings);
        c.tested += 1;
        let over = poly.intersection(&gx::parts_near(&solid, &poly)).unsigned_area();
        if over > d.overlap_area {
            c.failed.push(format!("shrub {i} {:.1} m² on a carriageway or building", over));
        }
    }
    out.push(c);

    // markings lie on the carriageway
    let mut c = Check { name: "markings on the carriageway", tested: 0, failed: vec![] };
    let slack = gx::union_all(&ground.iter().map(|g| geo::Buffer::buffer(g, d.marking_slack)).collect::<Vec<_>>());
    for (i, m) in map.markings.iter().enumerate() {
        let l = pts(&m.line);
        let len = gx::length(&l);
        let n = (len / d.sample).ceil().max(1.0) as usize;
        let off = (0..=n).filter(|k| !slack.contains(&geo::Point(gx::along(&l, len * *k as f64 / n as f64).0))).count();
        c.tested += 1;
        if off > 0 {
            c.failed.push(format!("{} marking {i} ({}) leaves the carriageway at {off} of {} samples", m.kind, m.color, n + 1));
        }
    }
    out.push(c);
    out
}
