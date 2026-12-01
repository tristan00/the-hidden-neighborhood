use super::ground::limit;
use super::Check;
use crate::placing::{self, Fault, Site, Solid};
use crate::{plots, streets};
use sim::map::{dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, signed_area, AreaKind, Cover, MapData, OpeningKind, PropKind, Source, StreetClass, Vec2, YardKind};

const PASS_M: f32 = 2.5;
const DRAIN_REACH_M: f32 = 75.0;
const BANK: f32 = 1.2;

pub fn objects(m: &MapData, out: &mut Vec<Check>) {
    let all = placing::solids(m);
    let mut site = Site::new(m);
    for s in &all { site.stand(s); }
    let made: Vec<&Solid> = all.iter().filter(|s| s.made).collect();
    let faults: Vec<(Fault, &Solid)> = made.iter().filter_map(|s| Some((site.fault(s)?, *s))).collect();
    for (fault, name) in [
        (Fault::Building, "made objects standing in a building"),
        (Fault::Carriageway, "made objects in a carriageway (but cars, gates and bollards)"),
        (Fault::WalkingLine, "made objects in the walking line of a sidewalk or path"),
        (Fault::Door, "made objects before a front door"),
        (Fault::Fence, "made objects with a fence through them"),
        (Fault::Object, "made objects standing in one another"),
        (Fault::Slope, "made garden objects on ground that falls over 35 cm under them"),
    ] {
        limit(out, name, faults.iter().filter(|f| f.0 == fault).map(|(_, s)| (s.at, s.what.clone())).collect(), made.len(), 0.0);
    }

    let beds: Vec<(Vec2, String)> = m.yard_objects.iter().filter(|y| y.source == Source::Generated && matches!(y.kind, YardKind::GardenBed | YardKind::Patio | YardKind::Deck | YardKind::Porch)).filter(|y| {
        y.outline.iter().any(|p| matches!(m.footing(*p).cover, Cover::Sidewalk | Cover::Footway) || m.footing(*p).cover.carriageway())
    }).map(|y| (plots::centroid(&y.outline), format!("{:?}", y.kind))).collect();
    limit(out, "made beds, patios and porches over a street", beds, m.yard_objects.len(), 0.0);

    cars(m, &all, out);
    drains(m, out);
    sidewalks(m, out);
    slopes(m, out);
    gates(m, out);
}

fn cars(m: &MapData, all: &[Solid], out: &mut Vec<Check>) {
    let drives: Vec<&Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| &y.outline).collect();
    let parked: Vec<&Solid> = all.iter().filter(|s| s.car && s.made).collect();
    let mut bad = Vec::new();
    for s in &parked {
        let cover = m.footing(s.at).cover;
        let on_drive = drives.iter().any(|d| point_in_polygon(s.at, d));
        let why = if on_drive || matches!(cover, Cover::Paved | Cover::Bay | Cover::Drive) { None }
            else if !cover.carriageway() { Some("off the road") }
            else if m.crossings.iter().any(|c| c.marks.is_some() && s.outline.iter().any(|p| { let (dx, dy) = (p.x - c.at.x, p.y - c.at.y); (dx * c.along.x + dy * c.along.y).abs() < 3.0 && (dy * c.along.x - dx * c.along.y).abs() < c.width * 0.5 })) { Some("on a crossing") }
            else if drives.iter().any(|d| s.outline.iter().any(|p| point_in_polygon(*p, d) || dist_to_boundary(d, *p) < 0.2)) { Some("across a drive") }
            else if m.props.iter().any(|p| p.kind == PropKind::Hydrant && (p.pos.x - s.at.x).hypot(p.pos.y - s.at.y) < 4.5) { Some("at a hydrant") }
            else if m.roads.iter().filter(|w| !w.service && w.drawn).filter(|w| s.outline.iter().any(|p| dist_to_way(*p, w) < w.width * 0.5 - 0.1)).count() > 1 { Some("in a junction") }
            else if m.roads.iter().any(|w| w.class == Some(StreetClass::Motorway) && dist_to_way(s.at, w) < w.width * 0.5) { Some("on a motorway") }
            else { None };
        if let Some(w) = why { bad.push((s.at, w.to_owned())); }
    }
    limit(out, "cars parked where no one may", bad, parked.len(), 0.0);
    let full = tight(m).into_iter().map(|q| (q, String::new())).collect();
    let n = sections(m).count();
    limit(out, "streets parked too full for a car to pass", full, n, 0.0);
}

fn sections(m: &MapData) -> impl Iterator<Item = (&sim::map::Way, Vec2, Vec2)> {
    m.roads.iter().filter(|w| w.drawn && !w.service && !w.is_bridge()).flat_map(|w| {
        let total = w.along_to(w.points.len() - 1);
        (1..).map(|k| k as f32 * 3.0).take_while(move |s| *s < total).map(move |s| { let (q, u) = w.at(s); (w, q, u) })
    })
}

pub fn tight(m: &MapData) -> Vec<Vec2> {
    let all: Vec<Solid> = placing::solids(m);
    sections(m).filter(|(w, q, u)| {
        let near: Vec<&Solid> = all.iter().filter(|c| (c.at.x - q.x).hypot(c.at.y - q.y) < 12.0).collect();
        let (mut free, mut best, mut d) = (0.0_f32, 0.0_f32, -w.width * 0.5);
        while d <= w.width * 0.5 {
            let p = Vec2::new(q.x - u.y * d, q.y + u.x * d);
            if near.iter().any(|c| point_in_polygon(p, &c.outline)) { free = 0.0 } else { free += 0.2; best = best.max(free) }
            d += 0.2;
        }
        best < PASS_M.min(w.width - 0.3)
    }).map(|s| s.1).collect()
}

fn drains(m: &MapData, out: &mut Vec<Check>) {
    let drains: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::Drain).map(|p| p.pos).collect();
    let mut dry = Vec::new();
    let mut n = 0;
    for w in m.roads.iter().filter(|w| w.drawn && !w.service && w.kerbed() && !w.is_bridge()) {
        let total = w.along_to(w.points.len() - 1);
        let mut s = 10.0;
        while s < total - 10.0 {
            let (q, _) = w.at(s);
            s += 20.0;
            if streets::at_edge(m, q) { continue }
            n += 1;
            if !drains.iter().any(|d| (d.x - q.x).hypot(d.y - q.y) < DRAIN_REACH_M) { dry.push((q, String::new())); }
        }
    }
    limit(out, "kerbed streets with no inlet within 75 m", dry, n, 0.0);
    let stray: Vec<(Vec2, String)> = m.props.iter().enumerate().filter(|(i, p)| p.kind == PropKind::Drain && m.detail_of(*i).is_none()).filter(|(_, p)| !m.footing(p.pos).cover.carriageway() || m.kerb_edge(p.pos) < -0.6).map(|(_, p)| (p.pos, String::new())).collect();
    limit(out, "made inlets out of the gutter", stray, drains.len(), 0.0);
}

fn sidewalks(m: &MapData, out: &mut Vec<Check>) {
    let na = streets::america(m);
    let walks = na && m.roads.iter().filter(|w| w.walked()).count() * 3 > m.roads.iter().filter(|w| !w.service && w.class != Some(StreetClass::Motorway)).count();
    let (mut missing, mut n) = (Vec::new(), 0);
    for w in m.roads.iter().filter(|w| w.drawn && !w.service && !w.unpaved && !matches!(w.class, Some(StreetClass::Motorway | StreetClass::LivingStreet | StreetClass::Track))) {
        for left in [true, false] {
            let fronts = streets::fronting(m, w, left);
            if fronts < if na && !walks { streets::ROW_HOMES } else { 4.0 } { continue }
            if w.sidewalk_modelled && fronts < streets::ROW_HOMES { continue }
            n += 1;
            let (q, u) = w.at(w.along_to(w.points.len() - 1) * 0.5);
            let k = if left { 1.0 } else { -1.0 };
            let footway = (1..8).any(|d| { let d = k * (w.width * 0.5 + d as f32); m.footing(Vec2::new(q.x - u.y * d, q.y + u.x * d)).cover.walkway() });
            if w.edge(left).walk_m < 0.9 && !footway { missing.push((q, w.name.clone().unwrap_or_default())); }
        }
    }
    limit(out, "town street sides fronted by homes with no sidewalk", missing, n, 0.0);
}

fn slopes(m: &MapData, out: &mut Vec<Check>) {
    let (mut steep, mut n) = (Vec::new(), 0);
    for l in m.lots.iter().filter(|l| l.residential && signed_area(&l.outline).abs() < 3000.0) {
        let (lo, hi) = sim::map::bbox(&l.outline);
        let mut y = lo.y;
        while y < hi.y {
            let mut x = lo.x;
            while x < hi.x {
                let p = Vec2::new(x, y);
                x += 1.5;
                if !point_in_polygon(p, &l.outline) || m.is_blocked(p) { continue }
                n += 1;
                let h = |dx: f32, dy: f32| m.terrain_height(Vec2::new(p.x + dx, p.y + dy));
                let g = (h(0.6, 0.0) - h(-0.6, 0.0)).hypot(h(0.0, 0.6) - h(0.0, -0.6)) / 1.2;
                let held = m.fences.iter().map(|f| &f.points).chain(&m.walls).any(|f| f.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 1.2)) || m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, p) < 1.2) || m.footing(p).cover == Cover::Stair;
                if g > BANK && !held { steep.push((p, String::new())); }
            }
            y += 1.5;
        }
    }
    limit(out, "garden ground steeper than 50 degrees with no wall", steep, n, 0.003);
}

fn gates(m: &MapData, out: &mut Vec<Check>) {
    let ways: Vec<_> = m.paths.iter().filter(|w| !w.is_bridge()).collect();
    let mut shut = Vec::new();
    let mut n = 0;
    for (fi, f) in m.fences.iter().enumerate() {
        let mut s = 0.0;
        for seg in f.points.windows(2) {
            let l = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            for w in &ways {
                for q in w.points.windows(2) {
                    let Some(hit) = crate::gamify::drivable::seg_cross(q[0], q[1], seg[0], seg[1]) else { continue };
                    n += 1;
                    let at = s + hit * l;
                    if !m.openings.iter().any(|o| o.fence as usize == fi && o.kind != OpeningKind::Hole && o.s0 - 0.3 < at && o.s1 + 0.3 > at) { shut.push((Vec2::new(seg[0].x + (seg[1].x - seg[0].x) * hit, seg[0].y + (seg[1].y - seg[0].y) * hit), String::new())); }
                }
            }
            s += l;
        }
    }
    limit(out, "paths that run into a fence with no gate", shut, n, 0.0);
    let over: Vec<(Vec2, String)> = m.fences.iter().flat_map(|f| f.points.windows(2)).filter_map(|s| {
        let c = Vec2::new((s[0].x + s[1].x) * 0.5, (s[0].y + s[1].y) * 0.5);
        let cover = m.footing(c).cover;
        (!m.on_bridge(c) && (cover.carriageway() && m.kerb_edge(c) < -0.3 || cover == Cover::Sidewalk && m.roads.iter().any(|w| streets::in_walk(w, c)) || m.areas.iter().any(|a| a.kind == AreaKind::Water && a.contains(c) && a.edge_distance(c) > 0.5))).then_some((c, String::new()))
    }).collect();
    limit(out, "fences over a street, sidewalk or water", over, m.fences.len(), 0.0);
}
