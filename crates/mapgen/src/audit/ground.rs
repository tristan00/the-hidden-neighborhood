use super::{check, pct, Check};
use crate::{paving, plots, streets};
use sim::map::{dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, AreaKind, Cover, FenceMaterial, MapData, Vec2, YardKind};

const HELD_M: f32 = 0.6;
const LONE_M: f32 = 14.0;
const FLUSH_M: f32 = 0.03;
const MAX_KERB_M: f32 = 0.16;
const MAX_CAMBER: f32 = 0.12;
const BURIED_M: f32 = 0.5;
const CLEAR_M: f32 = 0.7;

pub fn limit(out: &mut Vec<Check>, name: &str, bad: Vec<(Vec2, String)>, of: usize, share: f32) {
    let eg: String = bad.iter().take(4).map(|(p, w)| format!(" {w}({:.0},{:.0})", p.x, p.y)).collect();
    check(out, name, format!("{}{}", pct(bad.len(), of), if eg.is_empty() { eg } else { format!("; e.g.{eg}") }), bad.len() as f32 <= of as f32 * share, true);
}

fn at(v: Vec<Vec2>) -> Vec<(Vec2, String)> {
    v.into_iter().map(|p| (p, String::new())).collect()
}

pub fn ground(a: &area::Area, m: &MapData, out: &mut Vec<Check>) {
    fences(m, out);
    ways(m, out);
    plots_and_drives(a, m, out);
    super::objects::objects(m, out);
}

fn fences(m: &MapData, out: &mut Vec<Check>) {
    let held = |i: usize, p: Vec2| {
        p.x < 1.0 || p.y < 1.0 || p.x > m.width - 1.0 || p.y > m.height - 1.0
            || m.fences.iter().enumerate().any(|(j, g)| j != i && g.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < HELD_M))
            || m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < HELD_M)
            || m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && (point_in_polygon(p, &y.outline) || dist_to_boundary(&y.outline, p) < 1.2))
            || m.roads.iter().chain(&m.alleys).chain(&m.paths).any(|w| dist_to_way(p, w) < w.outer_half() + 1.5)
            || m.areas.iter().any(|a| (a.kind.street() || a.kind == AreaKind::Water) && (a.contains(p) || a.edge_distance(p) < 1.2))
            || m.lots.iter().any(|l| l.outline.iter().any(|q| q.dist(p) < 1.0))
    };
    let (mut lone, mut free) = (Vec::new(), Vec::new());
    for (i, f) in m.fences.iter().enumerate() {
        let loose: Vec<Vec2> = [f.points[0], f.points[f.points.len() - 1]].into_iter().filter(|p| !held(i, *p)).collect();
        if loose.len() == 2 && f.length() < LONE_M && f.material != FenceMaterial::Hedge { lone.push(f.points[0]); }
        free.extend(loose);
    }
    limit(out, "fences standing alone in open ground (short, both ends free)", at(lone), m.fences.len(), 0.005);
    limit(out, "fences that stop at nothing (fence, wall, drive, way or plot corner)", at(free), m.fences.len() * 2, 0.02);
    let mut blocked_garages = Vec::new();
    let mut garages = 0;
    for it in &m.interiors {
        let Some(b) = m.buildings.get(it.building as usize) else { continue };
        for d in it.passages.iter().filter(|q| q.kind == sim::map::PassageKind::GarageDoorGap) {
            garages += 1;
            let (outp, inn) = if !point_in_polygon(d.a, &b.footprint) { (d.a, d.b) } else { (d.b, d.a) };
            let front = outp + (outp - inn) * (2.2 / outp.dist(inn).max(1e-3));
            let cut = m.fences.iter().enumerate().any(|(fi, f)| {
                let mut s = 0.0;
                f.points.windows(2).any(|seg| {
                    let sl = seg[0].dist(seg[1]);
                    let hit = area::geom::seg_intersect(outp, front, seg[0], seg[1]).map(|(_, u)| u);
                    let bad = hit.is_some_and(|h| {
                        let at = s + h * sl;
                        !m.openings.iter().any(|o| o.fence as usize == fi && o.kind != sim::map::OpeningKind::Hole && o.s0 - 0.3 < at && o.s1 + 0.3 > at)
                    });
                    s += sl;
                    bad
                })
            });
            if cut { blocked_garages.push(outp); }
        }
    }
    limit(out, "fences cutting across a garage door apron", at(blocked_garages), garages, 0.0);
}

fn ways(m: &MapData, out: &mut Vec<Check>) {
    let (mut kerbs, mut across, mut sections) = (0, 0, 0);
    let (mut steps, mut lips, mut tilted) = (Vec::new(), Vec::new(), Vec::new());
    for w in m.roads.iter().chain(&m.alleys).filter(|w| !w.is_bridge()) {
        let total = w.along_to(w.points.len() - 1);
        let half = w.width * 0.5;
        let mut s = 1.0;
        while s < total {
            let (q, u) = w.at(s);
            s += 2.0;
            let at = |d: f32| Vec2::new(q.x - u.y * d, q.y + u.x * d);
            if !m.in_bounds(at(half + 1.0)) || !m.in_bounds(at(-half - 1.0)) { continue }
            sections += 1;
            if (m.terrain_height(at(half)) - m.terrain_height(at(-half))).abs() > MAX_CAMBER * w.width { tilted.push(q); }
            for side in [half, -half] {
                let (a, b) = (m.footing(at(side - side.signum() * 0.06)), m.footing(at(side + side.signum() * 0.06)));
                if !a.cover.carriageway() || b.cover.carriageway() { continue }
                let rise = b.lift - a.lift;
                if b.cover == Cover::Drive || m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && point_in_polygon(at(side + side.signum() * 0.06), &y.outline)) {
                    across += 1;
                    if rise.abs() > FLUSH_M { lips.push(at(side)); }
                } else {
                    kerbs += 1;
                    if !(-0.005..=MAX_KERB_M).contains(&rise) { steps.push(at(side)); }
                }
            }
        }
    }
    limit(out, "carriageway above its verge, or a kerb over 16 cm", at(steps), kerbs, 0.0);
    limit(out, "drives that meet the carriageway over a kerb", at(lips), across, 0.0);
    limit(out, "streets tilted more than 12 % across", at(tilted), sections, 0.02);
    let blots: Vec<Vec2> = m.areas.iter().filter(|a| a.kind == AreaKind::Paved && paving::ragged(&a.polygon)).map(|a| plots::centroid(&a.polygon)).collect();
    limit(out, "paving with the photo's pixel outline", at(blots), m.areas.len(), 0.0);
    let dead = |w: &sim::map::Way, p: Vec2, turn: f32| {
        turn <= 0.0 && !streets::at_edge(m, p) && w.points.iter().filter(|q| streets::same(**q, p)).count() == 1
            && !m.roads.iter().chain(&m.alleys).any(|o| !std::ptr::eq(o, w) && dist_to_way(p, o) < o.width * 0.5 + 1.0)
    };
    let n = m.roads.iter().filter(|w| !w.service && !w.unpaved).map(|w| usize::from(dead(w, w.points[0], w.turn_start_m)) + usize::from(dead(w, w.points[w.points.len() - 1], w.turn_end_m))).sum();
    check(out, "dead ends without a turning head (no room, or under 3 homes)", pct(n, m.roads.len()), true, false);
}

fn plots_and_drives(a: &area::Area, m: &MapData, out: &mut Vec<Check>) {
    use sim::map::BuildingKind::{House, Terrace};
    let sites = plots::sites(m);
    let estate = |c: &Vec2| m.lots.iter().any(|l| !l.residential && point_in_polygon(*c, &l.outline));
    let homes: Vec<Vec2> = m.buildings.iter().filter(|b| matches!(b.kind, House | Terrace) && sim::map::signed_area(&b.footprint).abs() >= 30.0).map(|b| plots::centroid(&b.footprint)).collect();
    let bare: Vec<Vec2> = homes.iter().filter(|c| !estate(c) && !m.lots.iter().any(|l| l.residential && point_in_polygon(**c, &l.outline))).copied().collect();
    limit(out, "homes with no plot (nor the grounds of an estate)", at(bare), homes.len(), 0.0);
    let real = plots::cadastral(a);
    let crossed: Vec<Vec2> = m.lots.iter().filter(|l| l.residential && !real && m.roads.iter().flat_map(|w| &w.points).any(|p| point_in_polygon(*p, &l.outline))).map(|l| plots::centroid(&l.outline)).collect();
    limit(out, "plots drawn over a street (where no register gives them)", at(crossed), m.lots.len(), 0.0);
    let drives: Vec<&Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| &y.outline).collect();
    let joined = crate::lots::joined(m, &drives);
    let cut: Vec<Vec2> = (0..drives.len()).filter(|&i| !joined[i]).map(|i| plots::centroid(drives[i])).collect();
    limit(out, "drives that reach no street", at(cut), drives.len(), 0.0);
    let led = |s: &plots::Site| [0.7, 1.2, 1.8, 2.4].iter().flat_map(|v| [-0.9, 0.0, 0.9].map(|u| s.frame.p(u, *v))).any(|p| {
        let c = m.footing(p).cover;
        c.walkway() || c.carriageway() || matches!(c, Cover::Drive | Cover::Paved | Cover::Patio)
    });
    let lost: Vec<Vec2> = sites.iter().filter(|s| s.has_door() && !led(s)).map(|s| s.frame.at).collect();
    limit(out, "front doors with no walk, drive or pavement before them", at(lost), sites.iter().filter(|s| s.has_door()).count(), 0.02);
    let mut walls = 0;
    let mut off = Vec::new();
    let mut clear = Vec::new();
    for b in m.buildings.iter().filter(|b| plots::is_home(b)) {
        for i in 0..b.footprint.len() {
            let (p, q) = (b.footprint[i], b.footprint[(i + 1) % b.footprint.len()]);
            let c = p.lerp(q, 0.5);
            walls += 1;
            let out = c - (q - p).perp() * (sim::map::signed_area(&b.footprint).signum() * 0.6 / p.dist(q).max(1e-3));
            if m.is_blocked(out) { continue }
            let rise = m.terrain_height(out) - b.base_m;
            if rise > BURIED_M { off.push(c); }
            if rise < -CLEAR_M { clear.push(c); }
        }
    }
    limit(out, "home walls buried by over 50 cm", at(off), walls, 0.02);
    limit(out, "home walls clear of the ground by over 70 cm", at(clear), walls, 0.05);
}
