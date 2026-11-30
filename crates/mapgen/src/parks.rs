use crate::fixtures;
use crate::street_furniture::free;
use area::FixtureKind;
use sim::core::rng::Rng;
use sim::map::{bbox, dist_to_boundary, dist_to_way, longest_edge_dir, point_in_polygon, signed_area, Area, AreaKind, Fence, FenceMaterial, MapData, Prop, PropKind, StreetSurface, Vec2};

const SALT: u64 = 0x9A4C_5000_0000_0021;
const ITEM_M2: f32 = 70.0;
const COURTS_M: f32 = 12.0;
const RUN_OFF_M: f32 = 3.0;
const LINK_M: f32 = 25.0;
const LINK_W_M: f32 = 1.8;
const PAD_M: f32 = 1.8;
const FENCE_NEAR_M: f32 = 2.5;

fn ring(a: &Area) -> Vec<Vec2> {
    let mut r = a.polygon.clone();
    r.push(r[0]);
    r
}

fn fenced(m: &MapData, a: &Area) -> bool {
    let r = ring(a);
    let spots: Vec<Vec2> = r.windows(2).flat_map(|s| (0..4).map(move |k| Vec2::new(s[0].x + (s[1].x - s[0].x) * k as f32 / 4.0, s[0].y + (s[1].y - s[0].y) * k as f32 / 4.0))).collect();
    spots.iter().filter(|p| m.fences.iter().any(|f| f.points.windows(2).any(|s| sim::map::dist_seg(**p, s[0], s[1]) < FENCE_NEAR_M))).count() * 3 > spots.len()
}

pub fn enclose(m: &mut MapData, a: &Area, height: f32, material: FenceMaterial) {
    let outline = sim::map::outset(&a.polygon, 0.4);
    let n = outline.len();
    let spots: Vec<Vec2> = (0..n).flat_map(|i| {
        let (p, q) = (outline[i], outline[(i + 1) % n]);
        let k = ((q.x - p.x).hypot(q.y - p.y) / 0.5).ceil().max(1.0) as usize;
        (0..k).map(move |j| Vec2::new(p.x + (q.x - p.x) * j as f32 / k as f32, p.y + (q.y - p.y) * j as f32 / k as f32))
    }).collect();
    let free: Vec<bool> = spots.iter().map(|p| m.in_bounds(*p) && !m.is_blocked_scan(*p) && !m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, *p) < 0.3)
        && !m.fences.iter().any(|f| f.points.windows(2).any(|s| sim::map::dist_seg(*p, s[0], s[1]) < 1.2)) && !m.roads.iter().any(|w| dist_to_way(*p, w) < w.outer_half())
        && !m.areas.iter().any(|b| b.kind == AreaKind::Water && b.edge_distance(*p) < 0.5)).collect();
    let start = free.iter().position(|f| !f).unwrap_or(0);
    let mut runs: Vec<Vec<Vec2>> = vec![Vec::new()];
    for k in 0..=spots.len() {
        let i = (start + k) % spots.len();
        if free[i] && (k < spots.len() || free[start]) { runs.last_mut().unwrap().push(spots[i]); } else { runs.push(Vec::new()); }
    }
    for r in runs.into_iter().filter(|r| r.len() > 4) {
        let near = |p: Vec2| m.fences.iter().flat_map(|f| f.points.windows(2)).map(|s| { let l2 = ((s[1].x - s[0].x).powi(2) + (s[1].y - s[0].y).powi(2)).max(1e-9); let t = (((p.x - s[0].x) * (s[1].x - s[0].x) + (p.y - s[0].y) * (s[1].y - s[0].y)) / l2).clamp(0.0, 1.0); Vec2::new(s[0].x + (s[1].x - s[0].x) * t, s[0].y + (s[1].y - s[0].y) * t) }).min_by(|a, b| (a.x - p.x).hypot(a.y - p.y).total_cmp(&(b.x - p.x).hypot(b.y - p.y))).filter(|q| (q.x - p.x).hypot(q.y - p.y) < FENCE_NEAR_M);
        let mut r = r;
        if r[0] != r[r.len() - 1] {
            if let Some(q) = near(r[0]) { r.insert(0, q); }
            if let Some(q) = near(r[r.len() - 1]) { r.push(q); }
        }
        let half = r.len() / 2;
        for part in [&r[..=half], &r[half..]] { m.fences.push(Fence::of(crate::streets::simplify(part.to_vec(), 0.03), height, material)); }
    }
    let first = m.fences.len();
    crate::enclosure::path_gates(m);
    if m.openings.iter().any(|o| { let f = &m.fences[o.fence as usize]; o.human_passable(f.height) && f.points.iter().any(|p| a.edge_distance(*p) < 1.5) }) { return }
    let near = |p: Vec2| m.paths.iter().chain(&m.roads).map(|w| dist_to_way(p, w) - w.width * 0.5).fold(f32::MAX, f32::min);
    let gate = (0..first).filter(|&i| m.fences[i].material == material && m.fences[i].length() > 4.0).flat_map(|i| {
        let mut s = 0.0;
        m.fences[i].points.windows(2).map(|w| { let l = (w[1].x - w[0].x).hypot(w[1].y - w[0].y); let at = (i, s + l * 0.5, Vec2::new((w[0].x + w[1].x) * 0.5, (w[0].y + w[1].y) * 0.5)); s += l; at }).collect::<Vec<_>>()
    }).filter(|g| a.edge_distance(g.2) < 1.5).min_by(|x, y| near(x.2).total_cmp(&near(y.2)));
    let Some((fi, s, at)) = gate else { return };
    crate::access::open_gate(m, fi, s);
    let onto = m.paths.iter().chain(&m.roads).flat_map(|w| w.points.windows(2)).map(|s| sim::map::nearest_on_boundary(&[s[0], s[1], s[0]], at).0).min_by(|a, b| (a.x - at.x).hypot(a.y - at.y).total_cmp(&(b.x - at.x).hypot(b.y - at.y)));
    let Some(end) = onto.filter(|e| (1.5..LINK_M).contains(&(e.x - at.x).hypot(e.y - at.y))) else { return };
    let spot = |t: f32| Vec2::new(at.x + (end.x - at.x) * t, at.y + (end.y - at.y) * t);
    if (1..20).any(|k| m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, spot(k as f32 / 20.0)) < 0.8 || point_in_polygon(spot(k as f32 / 20.0), &b.footprint))) || m.fences.iter().any(|f| f.points.windows(2).any(|w| crate::gamify::drivable::seg_cross(spot(0.1), end, w[0], w[1]).is_some())) { return }
    let mut w = sim::map::Way::new(vec![at, end], LINK_W_M);
    w.edges = Default::default();
    m.paths.push(w);
}

fn items(country: &str) -> &'static [&'static str] {
    match country {
        "US" | "CA" | "AU" => &["climbing_frame", "swing", "slide", "springer", "swing", "roundabout", "seesaw"],
        "NL" | "DE" | "AT" => &["sandpit", "swing", "slide", "climbing_frame", "springer", "basket_swing", "seesaw"],
        _ => &["swing", "slide", "climbing_frame", "springer", "roundabout", "seesaw", "basket_swing"],
    }
}

fn play(m: &mut MapData, a: &Area, rng: &mut Rng) {
    let area = signed_area(&a.polygon).abs();
    let seen = m.props.iter().filter(|p| p.kind == PropKind::Fixture(FixtureKind::PlayEquipment) && a.contains(p.pos)).count();
    let want = ((area / ITEM_M2) as usize).clamp(2, 7);
    let list = items(&m.country);
    let (lo, hi) = bbox(&a.polygon);
    let u = longest_edge_dir(&a.polygon);
    let mut spots: Vec<Vec2> = m.props.iter().filter(|p| a.contains(p.pos) && matches!(p.kind, PropKind::Fixture(_))).map(|p| p.pos).collect();
    for k in seen..want {
        let model = list[k % list.len()];
        let reach = sim::map::fixture_size(FixtureKind::PlayEquipment, Some(&sim::map::FixtureDetail { model: Some(model.to_owned()), ..Default::default() })).map_or(1.5, |s| s.0.max(s.1) * 0.5) + 1.2;
        let spot = (0..60).map(|_| Vec2::new(lo.x + (hi.x - lo.x) * rng.unit_f32(), lo.y + (hi.y - lo.y) * rng.unit_f32())).find(|p| {
            a.contains(*p) && a.edge_distance(*p) > reach && spots.iter().all(|q| (q.x - p.x).hypot(q.y - p.y) > reach + 2.4)
                && !m.buildings.iter().any(|b| point_in_polygon(*p, &b.footprint) || dist_to_boundary(&b.footprint, *p) < reach)
                && !m.props.iter().any(|t| t.kind == PropKind::Tree && (t.pos.x - p.x).hypot(t.pos.y - p.y) < reach)
                && !m.paths.iter().any(|w| dist_to_way(*p, w) < w.width * 0.5 + reach)
        });
        if let Some(p) = spot {
            spots.push(p);
            fixtures::place(m, FixtureKind::PlayEquipment, p, u, Some(model), None);
        }
    }
    if a.play_lawn() {
        let surface = match m.country.as_str() { "US" | "CA" => StreetSurface::Woodchips, "DE" | "AT" | "NL" => StreetSurface::Sand, _ => StreetSurface::Rubber };
        let pads: Vec<Area> = m.props.iter().enumerate().filter(|(_, p)| p.kind == PropKind::Fixture(FixtureKind::PlayEquipment) && a.contains(p.pos)).map(|(i, p)| {
            let r = m.prop_size(i).map_or(1.5, |s| s.0.max(s.1) * 0.5) + PAD_M;
            let ring = (0..16).map(|k| { let t = k as f32 * std::f32::consts::TAU / 16.0; Vec2::new((p.pos.x + t.cos() * r).clamp(0.0, m.width), (p.pos.y + t.sin() * r).clamp(0.0, m.height)) }).collect();
            Area { surface: Some(surface), ..Area::new(AreaKind::Playground, ring) }
        }).collect();
        m.areas.extend(pads);
    }
    let c = crate::plots::centroid(&a.polygon);
    let n = a.polygon.len();
    let mut placed = Vec::new();
    for i in 0..n {
        if placed.len() >= 3 { break }
        let (p, q) = (a.polygon[i], a.polygon[(i + 1) % n]);
        let l = (q.x - p.x).hypot(q.y - p.y);
        if l < 5.0 { continue }
        let mid = Vec2::new((p.x + q.x) * 0.5, (p.y + q.y) * 0.5);
        let mut inward = Vec2::new(-(q.y - p.y) / l, (q.x - p.x) / l);
        if (c.x - mid.x) * inward.x + (c.y - mid.y) * inward.y < 0.0 { inward = Vec2::new(-inward.x, -inward.y); }
        let spot = Vec2::new(mid.x + inward.x * 0.8, mid.y + inward.y * 0.8);
        if !free(m, spot, &placed) { continue }
        placed.push(Prop { kind: PropKind::Bench, pos: spot });
        m.prop_facing.push((spot, inward));
    }
    m.props.extend(placed);
    if matches!(m.country.as_str(), "GB" | "IE" | "FR") && !fenced(m, a) { enclose(m, a, 1.0, FenceMaterial::Metal); }
}

fn pitch(m: &mut MapData, a: &Area) {
    let sport = a.sport.clone().unwrap_or_default();
    let u = longest_edge_dir(&a.polygon);
    let n = Vec2::new(-u.y, u.x);
    let span = |d: Vec2| a.polygon.iter().map(|p| p.x * d.x + p.y * d.y).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let ((s0, s1), (t0, t1)) = (span(u), span(n));
    let at = |s: f32, t: f32| Vec2::new(u.x * s + n.x * t, u.y * s + n.y * t);
    let ct = (t0 + t1) * 0.5;
    let wide = t1 - t0;
    let ends = |inset: f32| [(at(s0 + inset, ct), u), (at(s1 - inset, ct), Vec2::new(-u.x, -u.y))];
    let put = |m: &mut MapData, pos: Vec2, facing: Vec2, model: &str, size: Option<Vec2>| if m.in_bounds(pos) && !m.is_blocked_scan(pos) { fixtures::place(m, FixtureKind::PlayEquipment, pos, facing, Some(model), size) };
    let has = |m: &MapData| m.props.iter().enumerate().any(|(i, p)| p.kind == PropKind::Fixture(FixtureKind::PlayEquipment) && a.contains(p.pos) && m.detail_of(i).and_then(|d| d.model.as_deref()).is_some_and(|k| k.contains("goal") || k.contains("hoop") || k.contains("ramp")));
    if has(m) { return }
    match sport.as_str() {
        s if s.contains("basketball") => for (p, f) in ends(1.2) { put(m, p, f, "basketball_hoop", None) },
        s if s.contains("soccer") || s.contains("football") || s.contains("multi") => {
            let goal = if wide > 40.0 { Vec2::new(7.3, 2.0) } else if wide > 25.0 { Vec2::new(5.0, 1.5) } else { Vec2::new(3.0, 1.0) };
            for (p, f) in ends(if wide > 30.0 { 2.0 } else { 0.8 }) { put(m, p, f, "goal", Some(goal)) }
        }
        "skateboard" => for (k, (p, f)) in ends(4.0).into_iter().enumerate() {
            put(m, p, f, "skate_ramp", None);
            put(m, at(s0 + (s1 - s0) * (0.4 + 0.2 * k as f32), ct + wide * (0.2 - 0.4 * k as f32)), u, "skate_ramp", Some(Vec2::new(2.4, 1.2)));
        },
        "table_tennis" => {
            let (c, l) = (at((s0 + s1) * 0.5, ct), s1 - s0);
            for k in 0..((l / 5.0) as usize).clamp(1, 4) { put(m, Vec2::new(c.x + u.x * (k as f32 * 4.5 - l * 0.25), c.y + u.y * (k as f32 * 4.5 - l * 0.25)), u, "table_tennis", None) }
        }
        _ => {}
    }
    if (sport == "tennis" || sport.contains("multi") || sport == "basketball" && m.country != "US") && !fenced(m, a) && !crowded(m, a) && !m.areas.iter().any(|b| b.kind == AreaKind::Pitch && signed_area(&b.polygon).abs() > 1.2 * signed_area(&a.polygon).abs() && b.contains(crate::plots::centroid(&a.polygon))) { enclose(m, a, if sport == "tennis" { 2.75 } else { 3.0 }, FenceMaterial::ChainLink); }
}

fn crowded(m: &MapData, a: &Area) -> bool {
    m.areas.iter().any(|b| b.kind == AreaKind::Pitch && b.polygon != a.polygon && b.polygon.iter().any(|p| a.edge_distance(*p) < 1.5))
}

fn run_off(m: &mut MapData) {
    let mut courts: Vec<Area> = m.areas.iter().filter(|a| a.kind == AreaKind::Pitch && a.sport.as_deref() == Some("tennis")).cloned().collect();
    while let Some(a) = courts.pop() {
        let mut corners = a.polygon.clone();
        while let Some(i) = courts.iter().position(|c| c.polygon.iter().any(|p| corners.iter().any(|q| (p.x - q.x).hypot(p.y - q.y) < COURTS_M))) { corners.extend(courts.remove(i).polygon); }
        let slab = sim::map::outset(&crate::paving::hull(&mut corners), RUN_OFF_M);
        let edge: Vec<Vec2> = (0..slab.len()).flat_map(|i| { let (p, q) = (slab[i], slab[(i + 1) % slab.len()]); (0..8).map(move |k| Vec2::new(p.x + (q.x - p.x) * k as f32 / 8.0, p.y + (q.y - p.y) * k as f32 / 8.0)) }).collect();
        let free = edge.iter().all(|p| m.in_bounds(*p) && !m.buildings.iter().any(|b| point_in_polygon(*p, &b.footprint)) && !m.roads.iter().chain(&m.paths).any(|w| dist_to_way(*p, w) < w.outer_half()) && !m.lots.iter().any(|l| l.residential && point_in_polygon(*p, &l.outline)));
        if !free { continue }
        let slab = Area { surface: a.surface, ..Area::new(AreaKind::Pitch, slab) };
        if !fenced(m, &slab) { enclose(m, &slab, 2.75, FenceMaterial::ChainLink); }
        m.areas.insert(0, slab);
    }
}

pub fn furnish(m: &mut MapData, seed: u64) {
    let mut rng = Rng::new(seed ^ SALT);
    run_off(m);
    for a in m.areas.clone().iter().filter(|a| signed_area(&a.polygon).abs() > 20.0) {
        match a.kind {
            AreaKind::Playground => play(m, a, &mut rng),
            AreaKind::Pitch => pitch(m, a),
            _ => {}
        }
    }
}
