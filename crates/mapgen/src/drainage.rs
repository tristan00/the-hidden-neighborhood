use crate::fixtures;
use area::{Area, FixtureKind, WatercourseKind};
use sim::map::{AreaKind, Area as MapArea, MapData, Prop, PropKind, Vec2};

const GUTTER_M: f32 = 0.22;
const FAR_M: f32 = 70.0;
const MANHOLE_M: f32 = 55.0;
const BRIDGE_M: f32 = 1.2;

struct Kerb {
    line: Vec<Vec2>,
    out: Vec<Vec2>,
}

pub fn watercourses(m: &mut MapData, a: &Area) {
    for w in a.watercourses.iter().filter(|w| !w.culvert) {
        let half = w.width_m.unwrap_or(match w.kind { WatercourseKind::River => 6.0, WatercourseKind::Canal => 8.0, WatercourseKind::Stream => 2.0, WatercourseKind::Ditch => 1.2 }) * 0.5;
        let (mut runs, mut run): (Vec<Vec<(Vec2, Vec2)>>, Vec<(Vec2, Vec2)>) = (Vec::new(), Vec::new());
        for s in w.line.windows(2) {
            let l = s[0].dist(s[1]);
            let n = (l / 2.0).ceil().max(1.0) as usize;
            let u = (s[1] - s[0]) / l.max(1e-3);
            for k in 0..=n {
                let p = s[0].lerp(s[1], k as f32 / n as f32);
                let banked = [1.0, -1.0].iter().all(|&k| m.in_bounds(p + u.perp() * (half * k)));
                let crossed = m.roads.iter().chain(&m.alleys).chain(&m.paths).any(|o| !o.is_bridge() && sim::map::dist_to_way(p, o) < o.outer_half() + half + BRIDGE_M);
                let wet = m.areas.iter().any(|a| a.kind == AreaKind::Water && a.contains(p));
                if !banked || crossed || wet || m.buildings.iter().any(|b| sim::map::dist_to_boundary(&b.footprint, p) < half) { runs.push(std::mem::take(&mut run)); } else { run.push((p, u)); }
            }
        }
        runs.push(run);
        for r in runs.into_iter().filter(|r| r.len() > 2) {
            let side = |k: f32| r.iter().map(move |&(p, u)| p + u.perp() * (half * k));
            let mut polygon: Vec<Vec2> = side(1.0).collect();
            polygon.extend(side(-1.0).collect::<Vec<_>>().into_iter().rev());
            let mut area = MapArea::new(AreaKind::Water, polygon);
            area.name = w.name.clone();
            m.areas.push(area);
        }
    }
    for w in a.watercourses.iter().filter(|w| w.culvert && w.line.len() >= 2) {
        for &p in &[w.line[0], w.line[w.line.len() - 1]] {
            if m.in_bounds(p) && !m.props.iter().any(|q| q.kind == PropKind::Drain && q.pos.dist(p) < 4.0) {
                let prop = m.props.len() as u32;
                m.props.push(Prop { kind: PropKind::Drain, pos: p });
                m.fixture_details.push(sim::map::FixtureDetail { prop, recorded: true, ..Default::default() });
            }
        }
    }
}

fn kerbs(m: &MapData) -> Vec<Kerb> {
    let mut out = Vec::new();
    for w in m.roads.iter().filter(|w| w.drawn && !w.is_bridge()) {
        let total = w.along_to(w.points.len() - 1);
        for (left, sign) in [(true, 1.0), (false, -1.0)] {
            if w.edge(left).kerb_m <= 0.0 { continue }
            let spots: Vec<(Vec2, Vec2)> = (0..=(total as usize)).map(|s| w.at(s as f32)).map(|(p, u)| { let o = u.perp() * sign; (p + o * (w.width * 0.5 - GUTTER_M), o) }).collect();
            out.push(Kerb { line: spots.iter().map(|s| s.0).collect(), out: spots.iter().map(|s| s.1).collect() });
        }
    }
    for a in m.areas.iter().filter(|a| a.kind.carriage()) {
        for ring in a.holes.iter().chain([&a.polygon]) {
            let mut k = Kerb { line: Vec::new(), out: Vec::new() };
            for i in 0..ring.len() {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                let l = p.dist(q);
                if l < 0.5 { continue }
                let n = -((q - p) / l).perp();
                let o = if a.contains(p.lerp(q, 0.5) + n * 0.1) { -n } else { n };
                for s in 0..(l as usize) {
                    let c = p.lerp(q, s as f32 / l);
                    if m.footing(c + o * 0.3).cover.carriageway() { continue }
                    k.line.push(c - o * GUTTER_M);
                    k.out.push(o);
                }
            }
            out.push(k);
        }
    }
    out
}

pub fn drains(m: &mut MapData, a: &Area) {
    m.build_index();
    let known = |k: FixtureKind| a.known.fixtures.contains(&k);
    let recorded: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::Drain).map(|p| p.pos).collect();
    let gap = match m.country.as_str() { "US" | "CA" => 70.0, "NL" | "BE" => 24.0, "GB" | "IE" => 32.0, _ => 40.0 };
    let clear = |m: &MapData, p: Vec2| m.in_bounds(p) && m.footing(p).cover.carriageway() && m.footing(p).lift < -0.04 && m.kerb_edge(p) > -0.45
        && !m.yard_objects.iter().any(|y| y.kind == sim::map::YardKind::Driveway && (sim::map::point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < 1.0))
        && !m.crossings.iter().any(|c| c.at.dist(p) < 2.5);
    let mut placed: Vec<(Vec2, Vec2)> = Vec::new();
    for k in kerbs(m) {
        let z: Vec<f32> = k.line.iter().map(|p| m.terrain_height(*p)).collect();
        let mut spots: Vec<usize> = (3..z.len().saturating_sub(3)).filter(|&i| (i - 3..=i + 3).all(|j| z[j] >= z[i]) && z[i.saturating_sub(12)].min(z[(i + 12).min(z.len() - 1)]) > z[i] + 0.03).collect();
        spots.extend((0..z.len()).skip((gap * 0.4) as usize).step_by(gap as usize));
        for i in spots {
            let Some(j) = (0..24).flat_map(|d| [i + d, i.saturating_sub(d)]).find(|&j| j < k.line.len() && clear(m, k.line[j])) else { continue };
            if placed.iter().any(|(p, _)| p.dist(k.line[j]) < gap * 0.45) || recorded.iter().any(|p| p.dist(k.line[j]) < if known(FixtureKind::Drain) { gap } else { gap * 0.45 }) { continue }
            placed.push((k.line[j], k.out[j]));
        }
    }
    for w in m.roads.iter().filter(|w| w.drawn && !w.service && w.kerbed() && !w.is_bridge()) {
        let total = w.along_to(w.points.len() - 1);
        let mut s = 10.0;
        while s < total - 10.0 {
            let (q, _) = w.at(s);
            s += 20.0;
            if recorded.iter().any(|p| p.dist(q) < FAR_M) || placed.iter().any(|(p, _)| p.dist(q) < FAR_M) || crate::streets::at_edge(m, q) { continue }
            let spot = (0..60).flat_map(|d| [s - 20.0 + d as f32, s - 20.0 - d as f32]).filter(|s| (0.0..total).contains(s)).flat_map(|s| { let (q, u) = w.at(s); [1.0, -1.0].map(|k| (q + u.perp() * (k * (w.width * 0.5 - GUTTER_M)), u.perp() * k)) }).find(|(p, _)| m.in_bounds(*p) && m.footing(*p).cover.carriageway() && m.kerb_edge(*p) > -0.5);
            placed.extend(spot);
        }
    }
    for (pos, out) in placed {
        m.props.push(Prop { kind: PropKind::Drain, pos });
        m.prop_facing.push((pos, out));
    }
    if !known(FixtureKind::Manhole) {
        let mut holes: Vec<Vec2> = Vec::new();
        for w in m.roads.iter().filter(|w| !w.service && w.kerbed()) {
            let total = w.along_to(w.points.len() - 1);
            let mut s = 8.0;
            while s < total {
                let (p, u) = w.at(s);
                let q = p + u.perp() * (w.width * 0.12);
                if m.in_bounds(q) && m.footing(q).cover.carriageway() && holes.iter().all(|h| h.dist(q) > MANHOLE_M * 0.6) { holes.push(q); }
                s += MANHOLE_M;
            }
        }
        for p in holes { fixtures::place(m, FixtureKind::Manhole, p, Vec2::new(0.0, 1.0), None, None); }
    }
}
