use crate::coherence::Check;
use anyhow::Result;
use geo::{Contains, Distance, Euclidean, MultiPolygon, Point};
use map::defs;
use map::gx;
use map::layers::{Interior, Level};
use map::ledger::Ledger;
use map::schema::Map;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    unreached_ok: Vec<String>,
    stair_reach: f64,
    dead_end_share: f64,
    window_depth: f64,
    window_levels: Vec<String>,
    size_factor: f64,
    min_rooms: usize,
    lived_in: Vec<String>,
    fence_factor: f64,
    #[serde(default = "default_min_room_width")]
    min_room_width_m: f64,
}

fn default_min_room_width() -> f64 {
    0.58
}

#[derive(Deserialize)]
struct Corpus {
    room: BTreeMap<String, RoomStats>,
}

#[derive(Deserialize)]
struct RoomStats {
    area_p50: f64,
    one_door: f64,
    #[serde(default)]
    share: f64,
}

fn poly(r: &gx::Rings) -> MultiPolygon {
    gx::poly_of(r)
}

fn room_at(lvl: &Level, polys: &[MultiPolygon], p: [f64; 2], reach: f64) -> Option<usize> {
    let q = Point::new(p[0], p[1]);
    if let Some(i) = polys.iter().position(|m| m.contains(&q)) {
        return Some(i);
    }
    let (i, d) = polys.iter().enumerate().map(|(i, m)| (i, Euclidean.distance(m, &q))).min_by(|a, b| a.1.total_cmp(&b.1))?;
    (d <= reach && i < lvl.rooms.len()).then_some(i)
}

fn entrance(it: &Interior) -> Option<usize> {
    it.levels.iter().enumerate().filter(|(_, l)| l.kind == "storey").min_by(|a, b| a.1.z.total_cmp(&b.1.z)).map(|(i, _)| i)
}

fn reached(m: &Map, it: &Interior, polys: &[Vec<MultiPolygon>], d: &Def) -> BTreeSet<(usize, usize)> {
    let mut seen = BTreeSet::new();
    let Some(e) = entrance(it) else { return seen };
    let b = &m.buildings[it.building];
    let mut doors: Vec<[f64; 2]> = b.doors.iter().map(|x| x.p).collect();
    if doors.is_empty() {
        doors.extend(b.rings.first().and_then(|r| r.first().copied()));
    }
    let mut q = VecDeque::new();
    for p in doors {
        let pt = Point::new(p[0], p[1]);
        if let Some(root) = polys[e].iter().enumerate().map(|(i, m)| (i, Euclidean.distance(m, &pt))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0) {
            if seen.insert((e, root)) {
                q.push_back((e, root));
            }
        }
    }
    if q.is_empty() {
        return seen;
    }
    while let Some((li, ri)) = q.pop_front() {
        let lvl = &it.levels[li];
        let mut next = vec![];
        for dr in lvl.doors.iter().filter(|x| x.rooms.contains(&ri)) {
            next.extend(dr.rooms.iter().map(|r| (li, *r)));
        }
        for s in &lvl.stairs {
            if room_at(lvl, &polys[li], s.from, d.stair_reach) == Some(ri) {
                if let Some(t) = it.levels.get(s.to_level).and_then(|tl| room_at(tl, &polys[s.to_level], s.to, d.stair_reach)) {
                    next.push((s.to_level, t));
                }
            }
        }
        for (lj, l) in it.levels.iter().enumerate() {
            for s in l.stairs.iter().filter(|s| s.to_level == li) {
                if room_at(lvl, &polys[li], s.to, d.stair_reach) == Some(ri) {
                    if let Some(f) = room_at(l, &polys[lj], s.from, d.stair_reach) {
                        next.push((lj, f));
                    }
                }
            }
        }
        for n in next {
            if seen.insert(n) {
                q.push_back(n);
            }
        }
    }
    seen
}

pub fn check_map(m: &Map) -> Result<Vec<Check>> {
    let d: Def = defs::load("verify/fill")?;
    let corpus: Corpus = defs::load("fill/floor_plans")?;
    let mut reach = Check { name: "interior rooms reached from the door", tested: 0, failed: vec![], ..Default::default() };
    let mut levels = Check { name: "interior stairs reach every level", tested: 0, failed: vec![], ..Default::default() };
    let mut dead = Check { name: "interior dead-end rooms have one door", tested: 0, failed: vec![], ..Default::default() };
    let mut windows = Check { name: "windows open onto rooms", tested: 0, failed: vec![], ..Default::default() };
    let mut between = Check { name: "no door joins two dwellings", tested: 0, failed: vec![], ..Default::default() };
    let mut sizes = Check { name: "room sizes near the floor-plan corpus", tested: 0, failed: vec![], ..Default::default() };
    let dead_kinds: BTreeSet<&str> = corpus.room.iter().filter(|(_, s)| s.one_door >= d.dead_end_share).map(|(k, _)| k.as_str()).collect();
    let mut areas: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for it in &m.interiors {
        let b = &m.buildings[it.building];
        let polys: Vec<Vec<MultiPolygon>> = it.levels.iter().map(|l| l.rooms.iter().map(|r| poly(&r.rings)).collect()).collect();
        let got = reached(m, it, &polys, &d);
        let ok_level = |l: &Level| d.unreached_ok.contains(&l.kind);
        for (li, l) in it.levels.iter().enumerate() {
            for dr in l.doors.iter().filter(|x| x.rooms.len() == 2) {
                let (a, c) = (l.rooms.get(dr.rooms[0]).and_then(|r| r.unit), l.rooms.get(dr.rooms[1]).and_then(|r| r.unit));
                if a.is_none() && c.is_none() {
                    continue;
                }
                between.tested += 1;
                if a.is_some() && c.is_some() && a != c {
                    between.failed.push(format!("building {} level {li}: dwellings {} and {}", b.id, a.unwrap_or_default(), c.unwrap_or_default()));
                }
            }
        }
        for (li, l) in it.levels.iter().enumerate() {
            if ok_level(l) {
                continue;
            }
            levels.tested += 1;
            if !got.iter().any(|(x, _)| *x == li) {
                levels.failed.push(format!("building {} level {li} ({})", b.id, l.kind));
            }
            for (ri, r) in l.rooms.iter().enumerate() {
                reach.tested += 1;
                if !got.contains(&(li, ri)) {
                    reach.failed.push(format!("building {} level {li} room {ri} ({})", b.id, r.kind));
                }
                if dead_kinds.contains(r.kind.as_str()) && l.rooms.len() > 1 {
                    dead.tested += 1;
                    let n = l.doors.iter().filter(|x| x.rooms.contains(&ri)).count();
                    if n != 1 {
                        dead.failed.push(format!("building {} level {li} {} with {n} doors", b.id, r.kind));
                    }
                }
                if corpus.room.contains_key(&r.kind) && r.unit.is_some() {
                    areas.entry(r.kind.clone()).or_default().push(geo::Area::unsigned_area(&polys[li][ri]));
                }
            }
        }
        let ring = b.rings.first().cloned().unwrap_or_default();
        let ccw = ring.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>() > 0.0;
        for o in b.openings.iter().filter(|o| o.kind == "window" && o.part.is_none() && o.ring == 0) {
            let (Some(a), Some(c)) = (ring.get(o.edge), ring.get(o.edge + 1)) else { continue };
            let u = gx::norm(gx::sub(gx::P { x: c[0], y: c[1] }, gx::P { x: a[0], y: a[1] }));
            let n = if ccw { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
            let at = gx::add(gx::add(gx::P { x: a[0], y: a[1] }, gx::mul(u, o.along)), gx::mul(n, d.window_depth));
            let h = o.sill + o.height * 0.5;
            windows.tested += 1;
            let lvl = it.levels.iter().enumerate().find(|(_, l)| l.z <= h && h <= l.z + l.height);
            let ok = lvl.is_some_and(|(li, l)| d.window_levels.contains(&l.kind) && polys[li].iter().any(|m| m.contains(&Point::new(at.x, at.y))));
            if !ok {
                windows.failed.push(format!("building {} window on edge {} at {:.1} m: {}", b.id, o.edge, h, lvl.map(|(_, l)| l.kind.as_str()).unwrap_or("between levels")));
            }
        }
    }
    for (kind, mut v) in areas {
        if v.len() < d.min_rooms {
            continue;
        }
        sizes.tested += 1;
        v.sort_by(f64::total_cmp);
        let med = v[v.len() / 2];
        let want = corpus.room[&kind].area_p50;
        if med > want * d.size_factor || med * d.size_factor < want {
            sizes.failed.push(format!("{kind}: median {med:.1} m2 against the corpus's {want:.1} m2"));
        }
    }
    let mut out = vec![
        reach,
        levels,
        between,
        dead,
        windows,
        sizes,
        yards(m, &d)?,
        fences(m, &d),
        room_widths(m, &d),
        furniture_clearance(m),
        animal_entries(m),
    ];
    out.extend(corpus_distribution_checks(m, &corpus, &d));
    Ok(out)
}

fn room_min_span(mp: &MultiPolygon) -> f64 {
    let mut best = f64::INFINITY;
    for q in &mp.0 {
        let coords = &q.exterior().0;
        if coords.len() < 3 {
            continue;
        }
        let mut q_min = f64::INFINITY;
        for w in coords.windows(2) {
            let (dx, dy) = (w[1].x - w[0].x, w[1].y - w[0].y);
            let l = (dx * dx + dy * dy).sqrt();
            if l <= 1e-6 {
                continue;
            }
            let (nx, ny) = (-dy / l, dx / l);
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for p in coords {
                let v = p.x * nx + p.y * ny;
                lo = lo.min(v);
                hi = hi.max(v);
            }
            q_min = q_min.min(hi - lo);
        }
        best = best.min(q_min);
    }
    if best.is_finite() { best } else { 0.0 }
}

fn room_widths(m: &Map, d: &Def) -> Check {
    let mut c = Check { name: "interior rooms avoid narrow < 0.6 m pockets", tested: 0, failed: vec![], ..Default::default() };
    for it in &m.interiors {
        let b = &m.buildings[it.building];
        for (li, l) in it.levels.iter().enumerate() {
            if l.kind != "storey" || l.rooms.len() < 2 {
                continue;
            }
            for (ri, r) in l.rooms.iter().enumerate() {
                c.tested += 1;
                let span = room_min_span(&poly(&r.rings));
                if span > 0.0 && span < d.min_room_width_m {
                    c.failed.push(format!("building {} level {li} room {ri} ({}) min width {span:.2} m", b.id, r.kind));
                }
            }
        }
    }
    c
}

fn furniture_clearance(m: &Map) -> Check {
    let mut c = Check { name: "interior furniture clears walls, stairs, doors, and windows", tested: 0, failed: vec![], ..Default::default() };
    for it in &m.interiors {
        let b = &m.buildings[it.building];
        let win_pts: Vec<(gx::P, gx::P, f64, f64)> = b
            .openings
            .iter()
            .filter(|o| o.part.is_none() && matches!(o.kind.as_str(), "window" | "broken_window" | "open_window" | "ajar_window"))
            .filter_map(|o| {
                let ring = b.rings.get(o.ring)?;
                let (p0, p1) = (ring.get(o.edge)?, ring.get((o.edge + 1) % ring.len())?);
                let (a, c) = (gx::P { x: p0[0], y: p0[1] }, gx::P { x: p1[0], y: p1[1] });
                let u = gx::norm(gx::sub(c, a));
                Some((gx::add(a, gx::mul(u, o.along)), u, o.width, o.sill))
            })
            .collect();
        for (li, l) in it.levels.iter().enumerate() {
            if l.furniture.is_empty() {
                continue;
            }
            let rpolys: Vec<MultiPolygon> = l.rooms.iter().map(|r| poly(&r.rings)).collect();
            for fp in &l.furniture {
                c.tested += 1;
                let q = gx::P { x: fp.p[0], y: fp.p[1] };
                if !rpolys.iter().any(|rp| rp.contains(&Point::from(q))) {
                    c.failed.push(format!("building {} level {li}: {} at ({:.1}, {:.1}) outside rooms", b.id, fp.kind, q.x, q.y));
                    continue;
                }
                if fp.kind == "ceiling_light" || fp.kind == "rug" || fp.height <= 0.03 {
                    continue;
                }
                let fw = fp.attrs.get("width").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                let fd = fp.attrs.get("depth").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                if fw > 0.0 && fd > 0.0 {
                    let face = gx::P { x: fp.yaw.sin(), y: fp.yaw.cos() };
                    let lat = gx::perp(face);
                    let corners = [
                        gx::add(gx::add(q, gx::mul(lat, fw * 0.45)), gx::mul(face, fd * 0.45)),
                        gx::add(gx::sub(q, gx::mul(lat, fw * 0.45)), gx::mul(face, fd * 0.45)),
                        gx::sub(gx::add(q, gx::mul(lat, fw * 0.45)), gx::mul(face, fd * 0.45)),
                        gx::sub(gx::sub(q, gx::mul(lat, fw * 0.45)), gx::mul(face, fd * 0.45)),
                    ];
                    let hits_wall = l.walls.iter().any(|w| {
                        let pts: Vec<gx::P> = w.line.iter().map(|pt| gx::P { x: pt[0], y: pt[1] }).collect();
                        pts.windows(2).any(|s| corners.iter().any(|&cp| gx::seg_dist(cp, s[0], s[1]) < 0.01) && gx::line_dist(q, &pts) < fd * 0.45)
                    });
                    if hits_wall {
                        c.failed.push(format!("building {} level {li}: {} clips partition wall", b.id, fp.kind));
                        continue;
                    }
                    let hits_door = l.doors.iter().any(|dr| gx::dist(q, gx::P { x: dr.p[0], y: dr.p[1] }) < 0.35);
                    if hits_door {
                        c.failed.push(format!("building {} level {li}: {} blocks doorway", b.id, fp.kind));
                        continue;
                    }
                    let hits_stair = l.stairs.iter().any(|st| {
                        let mut pts = vec![st.from];
                        pts.extend(st.via.iter().copied());
                        pts.push(st.to);
                        let line_pts: Vec<gx::P> = pts.into_iter().map(|pt| gx::P { x: pt[0], y: pt[1] }).collect();
                        gx::line_dist(q, &line_pts) < st.width * 0.45
                    });
                    if hits_stair {
                        c.failed.push(format!("building {} level {li}: {} overlaps stair", b.id, fp.kind));
                        continue;
                    }
                    let hits_window = win_pts.iter().any(|&(wp, wu, ww, wsill)| {
                        let sill_rel = wsill - l.z;
                        if fp.height <= sill_rel - 0.05 || sill_rel < 0.0 || sill_rel > l.height {
                            return false;
                        }
                        let dvec = gx::sub(q, wp);
                        let along = gx::dot(dvec, wu).abs();
                        let perp = gx::cross(dvec, wu).abs();
                        along < ww * 0.45 + fw * 0.35 && perp < fd * 0.5 + 0.32
                    });
                    if hits_window {
                        c.failed.push(format!("building {} level {li}: tall {} overlaps window", b.id, fp.kind));
                    }
                }
            }
        }
    }
    c
}

fn animal_entries(m: &Map) -> Check {
    let mut c = Check { name: "filled buildings expose animal-reachable openings", tested: 0, failed: vec![], ..Default::default() };
    let filled = m.buildings.iter().any(|b| b.openings.iter().any(|o| !o.filled_by.is_empty()));
    if !filled {
        return c;
    }
    let mut breachable = 0usize;
    for b in m.buildings.iter().filter(|b| !b.open && !b.openings.is_empty()) {
        c.tested += 1;
        for o in &b.openings {
            let st = o.attrs.get("state").map(String::as_str);
            if matches!(o.kind.as_str(), "roof_vent" | "soffit_vent" | "soffit_gap" | "wall_vent" | "crawl_vent" | "cat_flap" | "air_brick" | "pipe_hole" | "broken_window" | "open_window" | "ajar_window")
                || matches!(st, Some("open" | "ajar"))
            {
                breachable += 1;
            }
        }
    }
    if c.tested > 0 && breachable == 0 {
        c.failed.push(format!("{} buildings with openings but zero animal-breachable entries", c.tested));
    }
    c
}

fn lived(m: &Map, l: &map::schema::Lot, d: &Def) -> bool {
    l.house.and_then(|h| m.buildings.get(h)).is_some_and(|b| d.lived_in.contains(&b.class))
}

fn yards(m: &Map, d: &Def) -> Result<Check> {
    let mut c = Check { name: "lived-in yards hold something", tested: 0, failed: vec![], ..Default::default() };
    let mut pts: Vec<Point> = m.props.iter().map(|p| Point::new(p.p[0], p.p[1])).collect();
    pts.extend(m.trees.iter().map(|t| Point::new(t.p[0], t.p[1])));
    pts.extend(m.shrubs.iter().filter_map(|s| s.rings.first().and_then(|r| r.first()).map(|q| Point::new(q[0], q[1]))));
    pts.extend(m.surfaces.iter().filter_map(|s| s.rings.first().and_then(|r| r.first()).map(|q| Point::new(q[0], q[1]))));
    pts.extend(m.barriers.iter().filter_map(|b| b.line.first().map(|q| Point::new(q[0], q[1]))));
    let filled = !m.interiors.is_empty() || m.props.iter().any(|p| !p.filled_by.is_empty()) || m.surfaces.iter().any(|s| !s.filled_by.is_empty());
    if !filled {
        return Ok(c);
    }
    for l in m.lots.iter().filter(|l| lived(m, l, d)) {
        c.tested += 1;
        let lot = poly(&l.rings);
        let built = gx::union_all(&l.buildings.iter().filter_map(|b| m.buildings.get(*b)).map(|b| poly(&b.rings)).collect::<Vec<_>>());
        let yard = gx::minus(&lot, &built);
        if !pts.iter().any(|p| yard.contains(p)) {
            c.failed.push(format!("lot {}", l.id));
        }
    }
    Ok(c)
}

fn fences(m: &Map, d: &Def) -> Check {
    let mut c = Check { name: "filled fences no commoner than observed ones", tested: 0, failed: vec![], ..Default::default() };
    let lived: Vec<&map::schema::Lot> = m.lots.iter().filter(|l| lived(m, l, d)).collect();
    if lived.is_empty() {
        return c;
    }
    let with = |filled: bool| lived.iter().filter(|l| l.barriers.iter().filter_map(|b| m.barriers.get(*b)).any(|b| b.filled_by.is_empty() != filled)).count() as f64 / lived.len() as f64;
    let (obs, fil) = (with(false), with(true));
    c.tested = 1;
    if obs > 0.0 && fil > obs * d.fence_factor {
        c.failed.push(format!("a share of {fil:.2} of lived-in lots have a filled barrier, {obs:.2} an observed one"));
    }
    c
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProvenanceReport {
    pub tiers: BTreeMap<String, usize>,
    pub total: usize,
    pub shares: BTreeMap<String, f64>,
    pub by_layer: BTreeMap<String, BTreeMap<String, usize>>,
    pub fill_stages_ms: BTreeMap<String, f64>,
}

#[derive(Clone, Copy)]
pub enum LedgerInput<'a> {
    Struct(&'a Ledger),
    Json(&'a Value),
}

fn ledger_stages_ms(input: Option<LedgerInput<'_>>) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    match input {
        Some(LedgerInput::Struct(l)) => {
            for (name, secs) in &l.stages {
                if name.starts_with("fill/") && secs.is_finite() {
                    out.insert(name.clone(), (*secs * 1000.0 * 100.0).round() / 100.0);
                }
            }
        }
        Some(LedgerInput::Json(v)) => {
            if let Some(arr) = v.get("stages").and_then(Value::as_array) {
                for item in arr {
                    if let Some(pair) = item.as_array() {
                        if pair.len() == 2 {
                            if let (Some(name), Some(secs)) = (pair[0].as_str(), pair[1].as_f64()) {
                                if name.starts_with("fill/") && secs.is_finite() {
                                    out.insert(name.into(), (secs * 1000.0 * 100.0).round() / 100.0);
                                }
                            }
                        }
                    }
                }
            }
        }
        None => {}
    }
    out
}

fn ledger_provenance_value<'a>(input: Option<LedgerInput<'a>>) -> Option<&'a Value> {
    match input {
        Some(LedgerInput::Struct(l)) => l.output.get("fill_provenance"),
        Some(LedgerInput::Json(v)) => v.get("output").and_then(|o| o.get("fill_provenance")),
        None => None,
    }
}

pub fn provenance_report(m: &Map, input: Option<LedgerInput<'_>>) -> ProvenanceReport {
    let fill_stages_ms = ledger_stages_ms(input);
    if let Some(val) = ledger_provenance_value(input) {
        let mut tiers = BTreeMap::new();
        if let Some(obj) = val.get("tiers").and_then(Value::as_object) {
            for (k, v) in obj {
                if let Some(n) = v.as_u64() {
                    tiers.insert(k.clone(), n as usize);
                }
            }
        }
        let mut shares = BTreeMap::new();
        if let Some(obj) = val.get("shares").and_then(Value::as_object) {
            for (k, v) in obj {
                if let Some(s) = v.as_f64() {
                    shares.insert(k.clone(), s);
                }
            }
        }
        let mut by_layer = BTreeMap::new();
        if let Some(obj) = val.get("by_layer").and_then(Value::as_object) {
            for (layer, lm) in obj {
                let mut sub = BTreeMap::new();
                if let Some(lobj) = lm.as_object() {
                    for (tk, tv) in lobj {
                        if let Some(n) = tv.as_u64() {
                            sub.insert(tk.clone(), n as usize);
                        }
                    }
                }
                by_layer.insert(layer.clone(), sub);
            }
        }
        let total = tiers.values().sum::<usize>();
        if shares.is_empty() && total > 0 {
            for t in ["local_neighbour", "site_observed_dist", "fabric_prior", "global_default"] {
                let n = match tiers.get(t) { Some(v) => *v, None => 0 };
                shares.insert(t.into(), (n as f64 / total as f64 * 10_000.0).round() / 10_000.0);
            }
        }
        return ProvenanceReport { tiers, total, shares, by_layer, fill_stages_ms };
    }

    let mut tiers = BTreeMap::new();
    let mut by_layer: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut bump = |layer: &str, tier: &str, n: usize| {
        if n == 0 {
            return;
        }
        *tiers.entry(tier.into()).or_default() += n;
        *by_layer.entry(layer.into()).or_default().entry(tier.into()).or_default() += n;
    };
    let n_b_fill = m.buildings.iter().filter(|b| !b.inferred.is_empty() || !b.filled.is_empty()).count();
    let n_p_fill = m.props.iter().filter(|p| !p.filled_by.is_empty()).count();
    let n_bar_fill = m.barriers.iter().filter(|b| !b.filled_by.is_empty()).count();
    let n_s_fill = m.surfaces.iter().filter(|s| !s.filled_by.is_empty()).count();
    let has_fabric = m.meta.fabric.frontage_enclosure.is_some()
        || m.meta.fabric.climate_biome.is_some()
        || m.meta.fabric.era_regime.is_some();
    let fallback_tier = if has_fabric { "fabric_prior" } else { "global_default" };
    bump("buildings", fallback_tier, n_b_fill);
    bump("props", fallback_tier, n_p_fill);
    bump("barriers", fallback_tier, n_bar_fill);
    bump("surfaces", fallback_tier, n_s_fill);
    let total = tiers.values().sum::<usize>();
    let mut shares = BTreeMap::new();
    for t in ["local_neighbour", "site_observed_dist", "fabric_prior", "global_default"] {
        let n = match tiers.get(t) { Some(v) => *v, None => 0 };
        let s = if total == 0 { 0.0 } else { (n as f64 / total as f64 * 10_000.0).round() / 10_000.0 };
        shares.insert(t.into(), s);
    }
    ProvenanceReport { tiers, total, shares, by_layer, fill_stages_ms }
}

pub fn write_provenance(dir: &Path, m: &Map, input: Option<LedgerInput<'_>>) -> Result<ProvenanceReport> {
    let report = provenance_report(m, input);
    std::fs::write(dir.join("fill_provenance.json"), serde_json::to_vec_pretty(&report)?)?;
    Ok(report)
}

pub fn provenance_check(m: &Map, input: Option<LedgerInput<'_>>) -> Check {
    let report = provenance_report(m, input);
    let mut c = Check {
        name: "stage2 fill provenance tracked",
        tested: 1,
        bounds: "soft: global_default share <= 0.65 when >= 20 inferred decisions exist".into(),
        ..Default::default()
    };
    let gd_share = match report.shares.get("global_default") { Some(v) => *v, None => 0.0 };
    let ln_share = match report.shares.get("local_neighbour") { Some(v) => *v, None => 0.0 };
    let so_share = match report.shares.get("site_observed_dist") { Some(v) => *v, None => 0.0 };
    let fp_share = match report.shares.get("fabric_prior") { Some(v) => *v, None => 0.0 };
    c.info.push(format!(
        "total={}, local_neighbour={ln_share:.2}, site_observed_dist={so_share:.2}, fabric_prior={fp_share:.2}, global_default={gd_share:.2}",
        report.total,
    ));
    if report.total >= 20 && gd_share > 0.65 {
        c.flagged.push(format!("global_default share {gd_share:.2} > 0.65 ({} decisions)", report.total));
    }
    c
}

pub fn timing_checks(input: Option<LedgerInput<'_>>) -> Check {
    let ms = ledger_stages_ms(input);
    let mut c = Check {
        name: "stage2 fill step timings",
        tested: ms.len(),
        bounds: "info: per-stage and total stage2 fill duration".into(),
        ..Default::default()
    };
    if ms.is_empty() {
        return c;
    }
    let mut total_ms = 0.0f64;
    for (stage, dur) in &ms {
        total_ms += *dur;
        c.info.push(format!("{stage}={dur:.1} ms"));
    }
    c.info.push(format!("total_fill_ms={total_ms:.1}, stages={}", ms.len()));
    c
}

fn corpus_distribution_checks(m: &Map, corpus: &Corpus, d: &Def) -> Vec<Check> {
    let mut room_dist = Check {
        name: "interior room-type share matches corpus",
        tested: 0,
        bounds: "soft: JSD <= 0.45 against floor_plans corpus when rooms >= min_rooms".into(),
        ..Default::default()
    };
    let mut obs_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_rooms = 0usize;
    for it in &m.interiors {
        for lv in &it.levels {
            for rm in &lv.rooms {
                if corpus.room.contains_key(&rm.kind) {
                    *obs_counts.entry(rm.kind.clone()).or_default() += 1;
                    total_rooms += 1;
                }
            }
        }
    }
    if total_rooms >= d.min_rooms {
        room_dist.tested = total_rooms;
        let mut ref_weights: BTreeMap<String, f64> = BTreeMap::new();
        for (k, st) in &corpus.room {
            let w = if st.share > 0.0 { st.share } else { 1.0 / (st.area_p50.max(2.0)) };
            ref_weights.insert(k.clone(), w);
        }
        let ref_sum: f64 = ref_weights.values().sum();
        if ref_sum > 0.0 {
            let mut jsd = 0.0f64;
            for k in corpus.room.keys() {
                let p = match obs_counts.get(k) { Some(n) => *n, None => 0 } as f64 / total_rooms as f64;
                let q = match ref_weights.get(k) { Some(w) => *w, None => 0.0 } / ref_sum;
                let mid = 0.5 * (p + q);
                if p > 0.0 && mid > 0.0 {
                    jsd += 0.5 * p * (p / mid).ln();
                }
                if q > 0.0 && mid > 0.0 {
                    jsd += 0.5 * q * (q / mid).ln();
                }
            }
            let jsd_bits = jsd / std::f64::consts::LN_2;
            room_dist.info.push(format!("JSD={jsd_bits:.3} ({total_rooms} rooms)"));
            if jsd_bits > 0.45 {
                room_dist.flagged.push(format!("room-type JSD {jsd_bits:.3} > 0.45"));
            }
        }
    }

    let mut wwr = Check {
        name: "facade window-to-wall ratio realistic by class",
        tested: 0,
        bounds: "soft: residential WWR 0.03..0.65; hard: WWR <= 0.92".into(),
        ..Default::default()
    };
    for b in &m.buildings {
        if b.openings.is_empty() || b.rings.is_empty() {
            continue;
        }
        let perim: f64 = b.rings.iter().map(|r| {
            r.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).sum::<f64>()
        }).sum();
        let wall_h = (b.eave - b.base).max(1.0);
        let wall_area = perim * wall_h;
        if wall_area < 4.0 {
            continue;
        }
        let win_area: f64 = b
            .openings
            .iter()
            .filter(|o| o.kind.contains("window"))
            .map(|o| o.width.max(0.0) * o.height.max(0.0))
            .sum();
        if win_area <= 0.0 {
            continue;
        }
        wwr.tested += 1;
        let ratio = win_area / wall_area;
        if ratio > 0.92 {
            wwr.failed.push(format!("building {} ({}) WWR={ratio:.2} > 0.92", b.id, b.class));
        } else if matches!(b.class.as_str(), "house" | "detached" | "semidetached_house" | "terrace" | "apartments")
            && !(0.03..=0.65).contains(&ratio)
        {
            wwr.flagged.push(format!("building {} ({}) WWR={ratio:.2} outside 0.03..0.65", b.id, b.class));
        }
    }

    let mut car_check = Check {
        name: "parked cars respect street parking_regime",
        tested: 0,
        bounds: "hard: filled parked car on carriageway must not sit on parking_regime=none street".into(),
        ..Default::default()
    };
    let no_park_streets: Vec<(Vec<gx::P>, f64)> = m
        .streets
        .iter()
        .filter(|s| !s.context && !s.bridge && s.parking_regime.as_deref() == Some("none") && s.line.len() >= 2)
        .map(|s| {
            let l: Vec<gx::P> = s.line.iter().map(|q| gx::P { x: q[0], y: q[1] }).collect();
            (l, s.half[0].max(s.half[1]))
        })
        .collect();
    for p in m.props.iter().filter(|p| p.kind == "car" && !p.filled_by.is_empty()) {
        car_check.tested += 1;
        let qp = gx::P { x: p.p[0], y: p.p[1] };
        if no_park_streets.iter().any(|(sl, hw)| gx::line_dist(qp, sl) < hw - 0.15) {
            car_check.failed.push(format!("car at ({:.1}, {:.1}) on parking_regime=none carriageway", qp.x, qp.y));
        }
    }

    let mut encl = Check {
        name: "frontage barriers align with fabric.frontage_enclosure",
        tested: 0,
        bounds: "soft: open enclosure <= 0.75 frontage barriers, walled >= 0.05".into(),
        ..Default::default()
    };
    if let Some(fe) = m.meta.fabric.frontage_enclosure.as_deref() {
        let front_lots: Vec<&map::schema::Lot> = m.lots.iter().filter(|l| !l.frontage.is_empty()).collect();
        if front_lots.len() >= 5 {
            encl.tested = front_lots.len();
            let with_front_bar = front_lots
                .iter()
                .filter(|l| {
                    let fl: Vec<gx::P> = l.frontage.iter().flatten().map(|q| gx::P { x: q[0], y: q[1] }).collect();
                    fl.len() >= 2 && l.barriers.iter().filter_map(|&bi| m.barriers.get(bi)).any(|b| {
                        b.line.first().is_some_and(|bp| gx::line_dist(gx::P { x: bp[0], y: bp[1] }, &fl) < 1.5)
                    })
                })
                .count();
            let share = with_front_bar as f64 / front_lots.len() as f64;
            encl.info.push(format!("enclosure={fe}, frontage_barrier_share={share:.2}"));
            if fe == "open" && share > 0.75 {
                encl.flagged.push(format!("open enclosure has {share:.2} frontage barriers"));
            } else if fe == "walled" && share < 0.05 {
                encl.flagged.push(format!("walled enclosure has {share:.2} frontage barriers"));
            }
        }
    }

    vec![room_dist, wwr, car_check, encl]
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::{Meta, Prop, Street};

    #[test]
    fn provenance_and_timing_checks_produce_diagnostic_report() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let m = Map {
            meta: Meta { half_size: 40.0, ..Meta::default() },
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        ledger.stages.push(("fill/complete".into(), 0.25));
        ledger.stages.push(("fill/terrain".into(), 1.10));
        ledger.output.insert(
            "fill_provenance".into(),
            serde_json::json!({
                "tiers": { "local_neighbour": 10, "site_observed_dist": 15, "fabric_prior": 5, "global_default": 2 },
                "total": 32,
                "shares": { "local_neighbour": 0.3125, "site_observed_dist": 0.4688, "fabric_prior": 0.1563, "global_default": 0.0625 },
                "by_layer": { "complete": { "local_neighbour": 10 } }
            }),
        );
        let report = provenance_report(&m, Some(LedgerInput::Struct(&ledger)));
        assert_eq!(report.total, 32);
        assert_eq!(report.tiers.get("site_observed_dist"), Some(&15));
        assert!(report.fill_stages_ms.get("fill/terrain").copied().unwrap_or(0.0) > 1000.0);

        let pc = provenance_check(&m, Some(LedgerInput::Struct(&ledger)));
        assert!(pc.failed.is_empty());
        assert!(pc.flagged.is_empty());

        let tc = timing_checks(Some(LedgerInput::Struct(&ledger)));
        assert!(tc.failed.is_empty());
        assert!(tc.flagged.is_empty());

        ledger.stages.push(("fill/network".into(), 30.0));
        let tc_slow = timing_checks(Some(LedgerInput::Struct(&ledger)));
        assert!(tc_slow.failed.is_empty());
        assert!(tc_slow.flagged.is_empty());
        assert!(!tc_slow.info.is_empty());

        let tmp = std::env::temp_dir().join("hk_verify_prov_test");
        let _ = std::fs::create_dir_all(&tmp);
        write_provenance(&tmp, &m, Some(LedgerInput::Struct(&ledger))).unwrap();
        let disk = std::fs::read_to_string(tmp.join("fill_provenance.json")).unwrap();
        assert!(disk.contains("site_observed_dist"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn corpus_checks_flag_car_on_no_parking_street() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let d: Def = defs::load("verify/fill").unwrap();
        let corpus: Corpus = defs::load("fill/floor_plans").unwrap();
        let m = Map {
            meta: Meta { half_size: 40.0, ..Meta::default() },
            streets: vec![Street {
                id: 1,
                lanes: 2,
                half: [3.5, 3.5],
                line: vec![[-20.0, 0.0], [20.0, 0.0]],
                parking_regime: Some("none".into()),
                ..Default::default()
            }],
            props: vec![Prop {
                kind: "car".into(),
                p: [0.0, 1.5],
                yaw: 0.0,
                height: 1.5,
                text: String::new(),
                source: "fill".into(),
                inferred: false,
                attrs: Default::default(),
                filled_by: "place".into(),
            }],
            ..Default::default()
        };
        let checks = corpus_distribution_checks(&m, &corpus, &d);
        let car_chk = checks.iter().find(|c| c.name == "parked cars respect street parking_regime").unwrap();
        assert!(!car_chk.failed.is_empty());
    }
}
