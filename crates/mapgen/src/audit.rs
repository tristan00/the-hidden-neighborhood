//! `mapgen audit AREA.json... [--seeds N]`: checks mapgen against its own job, on stored descriptions.
//!
//! mapgen promises four things (see the crate docs), and each is measured:
//!
//! 1. **A valid, deterministic map.** Every seed gives a map `MapData::validate` accepts; the same seed twice gives
//!    the same `content_hash`; different seeds give different maps.
//! 2. **It keeps what the area says.** Every area building is on the map with its footprint, measured eave, storeys
//!    and roof shape; every lot; every barrier the area lists (by length, within 0.3 m); every yard feature by kind;
//!    every tree. And none of that moves with the seed: only invented things may.
//! 3. **It invents at the rates it claims.** On lot lines the area says nothing about, the share fenced against the
//!    regional odds `fill` draws from (`fill::lot_fence_odds`). On lines a dense cloud shows open, no generated fence.
//! 4. **The map is playable.** Every yard's open ground joins the spawn's (no yard sealed off by buildings or
//!    water), and every yard has `features::MIN_ENTRANCES` ways in.
//!
//! Hard checks fail the run (exit 1); the fence rates are reported with the range they should fall in.

mod coherence;

use crate::{features, fill, gamify_area};
use sim::map::{AreaKind, MapData, PropKind, RoofShape, Source, Vec2};

pub struct Check {
    pub name: String,
    pub value: String,
    pub pass: bool,
    /// Fails the run when it does not pass.
    pub hard: bool,
}

fn check(out: &mut Vec<Check>, name: &str, value: String, pass: bool, hard: bool) {
    out.push(Check { name: name.into(), value, pass, hard });
}

fn v(p: area::Vec2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f32;
    Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

fn area_of(poly: &[Vec2]) -> f32 {
    let mut s = 0.0;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        s += a.x * b.y - b.x * a.y;
    }
    (s / 2.0).abs()
}

fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}

fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    let mut c = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
        j = i;
    }
    c
}

/// Points every `step` metres along a polyline.
fn samples(line: &[Vec2], step: f32) -> Vec<Vec2> {
    let mut out = Vec::new();
    for w in line.windows(2) {
        let l = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
        let k = (l / step).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = (j as f32 + 0.5) / k as f32;
            out.push(Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t));
        }
    }
    out
}

/// Fence segments bucketed on a 10 m grid, for "is a fence within r of p".
struct FenceIndex {
    cell: f32,
    w: i32,
    buckets: std::collections::HashMap<(i32, i32), Vec<(Vec2, Vec2, bool)>>,
}

impl FenceIndex {
    fn new(m: &MapData, keep: impl Fn(&sim::map::Fence) -> bool) -> FenceIndex {
        let cell = 10.0;
        let mut buckets: std::collections::HashMap<(i32, i32), Vec<(Vec2, Vec2, bool)>> = std::collections::HashMap::new();
        for f in m.fences.iter().filter(|f| keep(f)) {
            let generated = f.source == Source::Generated;
            for s in f.points.windows(2) {
                let (x0, x1) = (s[0].x.min(s[1].x), s[0].x.max(s[1].x));
                let (y0, y1) = (s[0].y.min(s[1].y), s[0].y.max(s[1].y));
                for i in ((x0 - 1.0) / cell).floor() as i32..=((x1 + 1.0) / cell).floor() as i32 {
                    for j in ((y0 - 1.0) / cell).floor() as i32..=((y1 + 1.0) / cell).floor() as i32 {
                        buckets.entry((i, j)).or_default().push((s[0], s[1], generated));
                    }
                }
            }
        }
        FenceIndex { cell, w: 0, buckets }
    }
    /// Whether a fence lies within `r` of `p` (and whether the nearest such is generated).
    fn near(&self, p: Vec2, r: f32) -> Option<bool> {
        let _ = self.w;
        let k = ((p.x / self.cell).floor() as i32, (p.y / self.cell).floor() as i32);
        let mut best: Option<(f32, bool)> = None;
        for &(a, b, g) in self.buckets.get(&k).into_iter().flatten() {
            let d = dist_seg(p, a, b);
            if d <= r && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, g));
            }
        }
        best.map(|b| b.1)
    }
}

fn pct(n: usize, d: usize) -> String {
    if d == 0 {
        "n/a".into()
    } else {
        format!("{:.1} % ({n}/{d})", 100.0 * n as f64 / d as f64)
    }
}

/// Every check on one area, over seeds `seeds`.
pub fn audit(a: &area::Area, seeds: &[u64]) -> Vec<Check> {
    let mut out = Vec::new();
    // 1. Valid and deterministic.
    let mut maps = Vec::new();
    for &s in seeds {
        match gamify_area(a, s) {
            Ok(m) => maps.push(m),
            Err(e) => {
                check(&mut out, &format!("valid map, seed {s}"), e.to_string(), false, true);
                return out;
            }
        }
    }
    check(&mut out, "valid map (MapData::validate), every seed", format!("{} seeds", seeds.len()), true, true);
    let again = gamify_area(a, seeds[0]).map(|m| m.content_hash()).ok();
    let h0 = maps[0].content_hash();
    check(&mut out, "same seed twice, same hash", format!("{h0:016x} / {}", again.map_or("error".into(), |h| format!("{h:016x}"))), again == Some(h0), true);
    let hashes: std::collections::BTreeSet<u64> = maps.iter().map(|m| m.content_hash()).collect();
    check(&mut out, "different seeds, different maps", format!("{} distinct of {}", hashes.len(), maps.len()), hashes.len() == maps.len() || maps.len() < 2, true);
    let m = &maps[0];

    // 2. Kept from the area.
    let all_buildings: Vec<&area::Building> = a.properties.iter().flat_map(|p| p.buildings.iter()).chain(a.buildings.iter()).collect();
    let find = |mb: &[sim::map::Building], fp: &[Vec2]| -> Option<usize> {
        let c = centroid(fp);
        let ar = area_of(fp);
        mb.iter().position(|b| {
            let d = centroid(&b.footprint);
            (d.x - c.x).abs() < 0.5 && (d.y - c.y).abs() < 0.5 && (d.x - c.x).hypot(d.y - c.y) < 0.5 && (area_of(&b.footprint) - ar).abs() <= 0.05 * ar.max(1.0)
        })
    };
    let mut missing: Vec<String> = Vec::new();
    let mut carved = 0usize;
    let mut lost_out = 0usize;
    let (mut kept, mut eave_n, mut eave_ok, mut st_n, mut st_ok, mut roof_n, mut roof_ok) = (0, 0, 0, 0, 0, 0, 0);
    for b in &all_buildings {
        let fp: Vec<Vec2> = b.footprint.iter().map(|p| v(*p)).collect();
        let Some(i) = find(&m.buildings, &fp) else {
            // Cut by a passage (`passages`): its pieces lie inside the outline and are smaller.
            let ar = area_of(&fp);
            // (vertex mean, or most corners on or in the outline: an L-shaped piece's mean can fall outside it)
            let on = |q: Vec2| inside(q, &fp) || (0..fp.len()).any(|i| dist_seg(q, fp[i], fp[(i + 1) % fp.len()]) < 0.05);
            if m.buildings.iter().any(|mb| area_of(&mb.footprint) < ar && (inside(centroid(&mb.footprint), &fp) || mb.footprint.iter().filter(|q| on(**q)).count() * 4 >= mb.footprint.len() * 3)) {
                carved += 1;
                continue;
            }
            if b.kind.is_outbuilding() {
                lost_out += 1;
                continue;
            }
            if missing.len() < 4 {
                let c = centroid(&fp);
                let near = m.buildings.iter().map(|b| (centroid(&b.footprint), area_of(&b.footprint))).min_by(|x, y| ((x.0.x - c.x).hypot(x.0.y - c.y)).total_cmp(&(y.0.x - c.x).hypot(y.0.y - c.y)));
                missing.push(match near {
                    Some((d, ar)) => format!("{:?} {:.0} m2 at ({:.0},{:.0}): nearest {:.1} m off, {:.0} m2", b.kind, area_of(&fp), c.x, c.y, (d.x - c.x).hypot(d.y - c.y), ar),
                    None => "no buildings".into(),
                });
            }
            continue;
        };
        kept += 1;
        let mb = &m.buildings[i];
        if let Some(e) = b.eaves_m {
            eave_n += 1;
            eave_ok += ((mb.height - e).abs() <= 0.25) as usize;
        }
        if let Some(s) = b.storeys {
            st_n += 1;
            st_ok += (mb.storeys as f32 == s.round().clamp(1.0, 60.0)) as usize;
        }
        if let Some(r) = b.roof.shape {
            roof_n += 1;
            let want = match r {
                area::RoofShape::Flat => RoofShape::Flat,
                area::RoofShape::Gable => RoofShape::Gabled,
                area::RoofShape::Shed => RoofShape::Skillion,
                _ => RoofShape::Hipped,
            };
            roof_ok += (mb.roof.shape == want) as usize;
        }
    }
    let nb = all_buildings.len();
    check(&mut out, "area buildings carved for a passage", pct(carved, nb), true, false);
    check(&mut out, "area sheds and garages lost (passages take small ones whole)", pct(lost_out, nb), true, false);
    check(&mut out, "area main buildings lost (neither kept nor carved)", format!("{}{}", pct(nb - kept - carved - lost_out, nb), if missing.is_empty() { String::new() } else { format!("; e.g. {}", missing.join("; ")) }), kept + carved + lost_out == nb, true);
    check(&mut out, "measured eave kept (0.25 m)", pct(eave_ok, eave_n), eave_ok == eave_n, true);
    check(&mut out, "storeys kept", pct(st_ok, st_n), st_ok == st_n, true);
    check(&mut out, "roof shape kept", pct(roof_ok, roof_n), roof_ok == roof_n, true);
    let lots_ok = a.properties.iter().filter(|p| {
        let o: Vec<Vec2> = p.lot.boundary.iter().map(|q| v(*q)).collect();
        let (c, ar) = (centroid(&o), area_of(&o));
        m.lots.iter().any(|l| {
            let d = centroid(&l.outline);
            (d.x - c.x).hypot(d.y - c.y) < 0.5 && (area_of(&l.outline) - ar).abs() <= 0.01 * ar.max(1.0)
        })
    }).count();
    check(&mut out, "lots kept", pct(lots_ok, a.properties.len()), lots_ok == a.properties.len(), true);
    let fences_all = FenceIndex::new(m, |_| true);
    let drives: Vec<&Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway).map(|y| &y.outline).collect();
    let wall_or_drive = |p: Vec2| {
        m.buildings.iter().any(|b| {
            let (lo, hi) = sim::map::bbox(&b.footprint);
            p.x >= lo.x - 0.8 && p.y >= lo.y - 0.8 && p.x <= hi.x + 0.8 && p.y <= hi.y + 0.8 && (inside(p, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, p) < 0.7)
        }) || drives.iter().any(|d| inside(p, d))
            || m.roads.iter().chain(m.alleys.iter()).any(|w| sim::map::dist_to_way(p, w) <= (w.width * 0.5 - 0.3).max(0.8))
    };
    let listed: Vec<Vec<Vec2>> = a.properties.iter().flat_map(|p| p.yard.barriers.iter().map(|b| b.line.clone()))
        .chain(a.barriers.iter().map(|b| b.line.clone())).map(|l| l.into_iter().map(v).collect()).collect();
    let on_sides: Vec<Vec<Vec2>> = a.properties.iter().flat_map(|p| p.lot.sides.iter().filter(|s| s.barrier.is_some()).map(|s| s.line.clone()))
        .map(|l| l.into_iter().map(v).collect()).collect();
    for (name, lines) in [("yard and loose barriers on the map (by length, 0.3 m)", &listed), ("barriers on lot sides on the map (by length, 0.3 m)", &on_sides)] {
        let (mut bs, mut bk, mut by_road, mut ruled) = (0usize, 0usize, 0usize, 0usize);
        for l in lines {
            for p in samples(l, 1.0) {
                // fill takes fence out through and along walls (0.6 m), across driveways and on carriageways, by rule.
                if wall_or_drive(p) {
                    ruled += 1;
                    continue;
                }
                bs += 1;
                let hit = fences_all.near(p, 0.3).is_some();
                bk += hit as usize;
                by_road += (!hit && m.roads.iter().any(|w| w.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) <= w.width / 2.0 + 3.5))) as usize;
            }
        }
        // Fences are cut for gates, drives and buildings, so a little of a listed barrier may go.
        check(&mut out, name, format!("{}; of the missing, {} within 3.5 m of a road edge; {} m at walls, drives and carriageways left out", pct(bk, bs), pct(by_road, bs - bk), ruled), bs == 0 || bk as f64 >= 0.9 * bs as f64, true);
    }
    let kinds = |k: area::FeatureKind| a.properties.iter().flat_map(|p| p.yard.features.iter()).filter(|f| f.kind == k).count();
    let mut feat_lost = Vec::new();
    for (ak, mk) in [(area::FeatureKind::Pool, sim::map::YardKind::Pool), (area::FeatureKind::Patio, sim::map::YardKind::Patio),
                     (area::FeatureKind::Driveway, sim::map::YardKind::Driveway), (area::FeatureKind::Trampoline, sim::map::YardKind::Trampoline),
                     (area::FeatureKind::GardenBed, sim::map::YardKind::GardenBed), (area::FeatureKind::Deck, sim::map::YardKind::Deck)] {
        let want = kinds(ak);
        let have = m.yard_objects.iter().filter(|y| y.kind == mk && y.source != Source::Generated).count();
        if have < want {
            feat_lost.push(format!("{ak:?} {have}/{want}"));
        }
    }
    check(&mut out, "yard features kept by kind", if feat_lost.is_empty() { "all".into() } else { feat_lost.join(", ") }, feat_lost.is_empty(), true);
    let tree_pos: Vec<Vec2> = a.properties.iter().flat_map(|p| p.yard.trees.iter()).chain(a.trees.iter()).map(|t| v(t.position)).collect();
    let map_trees: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::Tree).map(|p| p.pos).collect();
    let mut tidx: std::collections::HashMap<(i32, i32), Vec<Vec2>> = std::collections::HashMap::new();
    for p in &map_trees {
        tidx.entry(((p.x / 4.0).floor() as i32, (p.y / 4.0).floor() as i32)).or_default().push(*p);
    }
    let trees_ok = tree_pos.iter().filter(|t| {
        let (ci, cj) = ((t.x / 4.0).floor() as i32, (t.y / 4.0).floor() as i32);
        (ci - 1..=ci + 1).any(|i| (cj - 1..=cj + 1).any(|j| tidx.get(&(i, j)).into_iter().flatten().any(|q| (q.x - t.x).hypot(q.y - t.y) < 0.5)))
    }).count();
    // A tree inside a building or on a road is dropped as a data error; allow 1 %.
    check(&mut out, "area trees on the map (0.5 m)", pct(trees_ok, tree_pos.len()), trees_ok as f64 >= 0.99 * tree_pos.len() as f64, true);
    // The real parts do not move with the seed.
    let real = |mm: &MapData| -> (usize, usize, Vec<u64>) {
        let fh: Vec<u64> = mm.fences.iter().filter(|f| f.source != Source::Generated).map(|f| f.points.iter().fold(0u64, |h, p| h.wrapping_mul(31).wrapping_add((p.x * 100.0) as i64 as u64 ^ ((p.y * 100.0) as i64 as u64) << 1))).collect();
        (mm.lots.len(), all_buildings.iter().filter(|b| find(&mm.buildings, &b.footprint.iter().map(|p| v(*p)).collect::<Vec<_>>()).is_some()).count(), fh)
    };
    let r0 = real(m);
    let diff: Vec<String> = maps.iter().zip(seeds).skip(1).filter_map(|(mm, sd)| {
        let r = real(mm);
        (r != r0).then(|| {
            let len = |x: &MapData| -> f32 { x.fences.iter().filter(|f| f.source != Source::Generated).map(|f| f.points.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum::<f32>()).sum() };
            format!("seed {sd}: lots {} vs {}, buildings {} vs {}, measured fences {} ({:.0} m) vs {} ({:.0} m)", r.0, r0.0, r.1, r0.1, r.2.len(), len(mm), r0.2.len(), len(m))
        })
    }).collect();
    // Generated sheds decide which courtyards are sealed, so passages may carve different real buildings per seed.
    let lots_same = maps.iter().all(|mm| mm.lots.len() == m.lots.len() && mm.lots.iter().zip(&m.lots).all(|(x, y)| x.outline == y.outline));
    check(&mut out, "lots identical across seeds", if lots_same { "yes".into() } else { "no".into() }, lots_same, true);
    check(&mut out, "real buildings and measured fences identical across seeds", if diff.is_empty() { "yes".into() } else { diff.join("; ") }, diff.is_empty(), false);

    // 3. Invented at the rates claimed: lot lines the area says nothing about.
    let (lat, lon) = (a.place.lat, a.place.lon);
    let dense = a.known.barriers_seen();
    let surveyed = a.known.elevation.is_some();
    let (back, side, silent) = fill::lot_fence_odds(&m.region, fill::privacy_fenced_at(lat, lon), dense);
    let street_near = |p: Vec2| m.roads.iter().any(|w| w.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) <= w.width / 2.0 + 3.5));
    let (mut un, mut uf, mut ug) = (0usize, 0usize, 0usize);
    for p in &a.properties {
        for s in p.lot.sides.iter().filter(|s| s.barrier.is_none()) {
            let line: Vec<Vec2> = s.line.iter().map(|q| v(*q)).collect();
            for q in samples(&line, 1.0) {
                if street_near(q) {
                    continue;
                }
                un += 1;
                match fences_all.near(q, 0.3) {
                    Some(true) => {
                        uf += 1;
                        ug += 1;
                    }
                    Some(false) => uf += 1,
                    None => {}
                }
            }
        }
    }
    if dense {
        // The dense cloud saw these lines open: fill puts only measured runs on lot lines there.
        // `front_boundaries_with` walls a whole front where the cloud saw a barrier along half of it.
        check(&mut out, "lines a dense cloud shows open: generated fence (front walls)", pct(ug, un), un == 0 || (ug as f64) <= 0.03 * un as f64, false);
    } else {
        let k = if surveyed { silent } else { 1.0 };
        let (lo, hi) = (side.min(back) * k, side.max(back) * k);
        let r = if un > 0 { uf as f64 / un as f64 } else { 0.0 };
        // Woodland edges, walls just inside the line and cut-outs for drives and gates only lower the rate.
        let ok = un == 0 || (r >= lo - 0.25 && r <= hi + 0.05);
        // Indicative: the fill fences only lines behind the house front on house lots, so the rate over all lines is lower.
        check(&mut out, &format!("unlisted lot lines fenced, all lots (odds behind houses {:.0}-{:.0} %{})", lo * 100.0, hi * 100.0, if surveyed { ", cloud silent" } else { "" }), pct(uf, un), ok, false);
    }

    // 4. Playable: yards reachable on open ground from the spawn, with their entrances.
    let mut mm = m.clone();
    mm.build_index();
    let (w, h) = (mm.width.floor() as i32, mm.height.floor() as i32);
    let id = |x: i32, y: i32| (y * w + x) as usize;
    let mut reach = vec![false; (w * h).max(0) as usize];
    let s0 = (mm.spawn.x.floor() as i32, mm.spawn.y.floor() as i32);
    let mut stack = vec![s0];
    if s0.0 >= 0 && s0.1 >= 0 && s0.0 < w && s0.1 < h {
        reach[id(s0.0, s0.1)] = true;
    }
    while let Some((x, y)) = stack.pop() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w || ny >= h || reach[id(nx, ny)] || mm.is_blocked(Vec2::new(nx as f32 + 0.5, ny as f32 + 0.5)) {
                continue;
            }
            reach[id(nx, ny)] = true;
            stack.push((nx, ny));
        }
    }
    let yards: Vec<usize> = (0..mm.areas.len()).filter(|&i| mm.areas[i].kind == AreaKind::Yard).collect();
    let (mut with_ground, mut reached, mut entr_ok, mut entr_none, mut no_ground, mut courtyards) = (0, 0, 0, 0, 0, 0);
    let mut sealed = Vec::new();
    let mut closed: Vec<String> = Vec::new();
    for &yi in &yards {
        let poly = &mm.areas[yi].polygon;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in poly {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        let (mut free, mut hit) = (false, false);
        'cells: for y in (y0.floor().max(0.0) as i32)..(y1.ceil() as i32).min(h) {
            for x in (x0.floor().max(0.0) as i32)..(x1.ceil() as i32).min(w) {
                let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                if !inside(c, poly) || mm.is_blocked(c) {
                    continue;
                }
                free = true;
                if reach[id(x, y)] {
                    hit = true;
                    break 'cells;
                }
            }
        }
        if free {
            with_ground += 1;
            reached += hit as usize;
            if !hit && sealed.len() < 3 {
                let c = centroid(poly);
                sealed.push(format!("({:.0}, {:.0})", c.x, c.y));
            }
        }
        // A lot its building covers whole has no ground to enter: not a garden.
        if !free {
            no_ground += 1;
            continue;
        }
        let e = features::yard_entrances(&mm, yi);
        entr_ok += (e >= features::MIN_ENTRANCES) as usize;
        // No way in: fenced (a fence runs along its edge, and nobody hung a gate) or a courtyard boxed in by buildings
        // (entered through the house; nothing to hang a gate on).
        // Fenced shut means a gate in a fence along its edge would lead somewhere: open ground outside it. A wall with a
        // building behind it is a courtyard's wall.
        let fenced = !features::gate_runs(&mm, poly).is_empty();
        if e == 0 && !fenced {
            courtyards += 1;
        }
        entr_none += (e == 0 && fenced) as usize;
        if e == 0 && fenced && closed.len() < 3 {
            let c = centroid(poly);
            closed.push(format!("({:.0}, {:.0})", c.x, c.y));
        }
    }
    check(&mut out, "yards whose open ground joins the spawn's", format!("{}{}", pct(reached, with_ground), if sealed.is_empty() { String::new() } else { format!("; e.g. {}", sealed.join(" ")) }), reached == with_ground, true);
    check(&mut out, "lots their building covers whole (no garden; left out below)", pct(no_ground, yards.len()), true, false);
    check(&mut out, "gardens boxed in by buildings (courtyards, entered through the house)", pct(courtyards, with_ground), true, false);
    check(&mut out, "gardens with no way in (fenced all round, no opening)", format!("{}{}", pct(entr_none, with_ground), if closed.is_empty() { String::new() } else { format!("; e.g. {}", closed.join(" ")) }), entr_none == 0, true);
    check(&mut out, &format!("gardens with {}+ ways in (features promises it where a fence can be cut)", features::MIN_ENTRANCES), pct(entr_ok, with_ground), entr_ok == with_ground, false);

    // 5. Coherent: households, cars, garages, paths, fences and yards (`coherence.rs`).
    coherence::coherence(a, m, seeds[0], &mut out);
    out
}
