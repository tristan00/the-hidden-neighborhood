
use crate::streets;
use sim::core::rng::Rng;
use sim::map::{dist_seg, dist_to_way, door_of, point_in_polygon, BuildingKind, MapData, Prop, PropKind, Vec2, Way};

const SALT: u64 = 0x57EE_7F00_0000_0013;
const SIGNED_M: f32 = 12.0;
const MAILBOX: f32 = 0.6;
const HYDRANT_GAP_M: f32 = 40.0;

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn footway(m: &MapData, p: Vec2) -> bool {
    m.roads.iter().any(|w| streets::in_walk(w, p)) || m.paths.iter().any(|w| dist_to_way(p, w) < w.width * 0.5 + 0.2)
}

pub(crate) fn free(m: &MapData, p: Vec2, placed: &[Prop]) -> bool {
    let inb = p.x > 1.0 && p.y > 1.0 && p.x < m.width - 1.0 && p.y < m.height - 1.0;
    inb && !m.is_blocked_scan(p) && !m.footing(p).cover.carriageway()
        && !m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) < w.width * 0.5 + 0.25)
        && !m.yard_objects.iter().any(|y| point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < 0.3)
        && !m.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.4))
        && !m.props.iter().chain(placed).any(|q| dist(q.pos, p) < 1.0)
        && (m.spawn.x - p.x).hypot(m.spawn.y - p.y) > 1.5
}

fn beside(w: &Way, s: f32, left: bool) -> Vec2 {
    let (q, u) = w.at(s);
    let off = streets::kit(w, left) * if left { 1.0 } else { -1.0 };
    Vec2::new(q.x - u.y * off, q.y + u.x * off)
}

fn along_from(w: &Way, p: Vec2, d: f32) -> Vec<Vec2> {
    let pts = &w.points;
    if pts.len() < 2 {
        return Vec::new();
    }
    let (mut best, mut k, mut t_best) = (f32::MAX, 0usize, 0.0f32);
    for i in 0..pts.len() - 1 {
        let (a, b) = (pts[i], pts[i + 1]);
        let l2 = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).max(1e-9);
        let t = (((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / l2).clamp(0.0, 1.0);
        let q = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        if dist(p, q) < best {
            best = dist(p, q);
            k = i;
            t_best = t;
        }
    }
    let seg_len: Vec<f32> = pts.windows(2).map(|w| dist(w[0], w[1])).collect();
    let s0: f32 = seg_len[..k].iter().sum::<f32>() + seg_len[k] * t_best;
    let total: f32 = seg_len.iter().sum();
    let at = |s: f32| {
        let mut acc = 0.0;
        for (i, l) in seg_len.iter().enumerate() {
            if acc + l >= s || i == seg_len.len() - 1 {
                let t = ((s - acc) / l.max(1e-6)).clamp(0.0, 1.0);
                return Vec2::new(pts[i].x + (pts[i + 1].x - pts[i].x) * t, pts[i].y + (pts[i + 1].y - pts[i].y) * t);
            }
            acc += l;
        }
        pts[pts.len() - 1]
    };
    let mut out = Vec::new();
    if s0 > 0.5 {
        out.push(at((s0 - d).max(0.0)));
    }
    if total - s0 > 0.5 {
        out.push(at((s0 + d).min(total)));
    }
    out
}

pub(crate) fn junctions(m: &MapData) -> Vec<(Vec2, Vec<(usize, Vec2)>)> {
    let mut out: Vec<(Vec2, Vec<(usize, Vec2)>)> = Vec::new();
    for (ri, r) in m.roads.iter().enumerate() {
        for (vi, &p) in r.points.iter().enumerate() {
            if !m.roads.iter().enumerate().any(|(rj, o)| rj != ri && dist_to_way(p, o) < 1.5) {
                continue;
            }
            if out.iter().any(|(q, _)| dist(*q, p) < 8.0) {
                continue;
            }
            let mut arms = Vec::new();
            for (rj, o) in m.roads.iter().enumerate() {
                if dist_to_way(p, o) > 1.5 {
                    continue;
                }
                for q in along_from(o, p, 8.0) {
                    let l = dist(q, p);
                    if l > 3.0 {
                        arms.push((rj, Vec2::new((q.x - p.x) / l, (q.y - p.y) / l)));
                    }
                }
            }
            let _ = vi;
            if arms.len() >= 3 {
                out.push((p, arms));
            }
        }
    }
    out
}

pub fn add_street_furniture(m: &mut MapData, seed: u64) {
    m.build_index();
    let mut rng = Rng::new(seed ^ SALT);
    let mut placed: Vec<Prop> = Vec::new();
    let region = m.region.clone();
    let na = matches!(region.as_str(), "na_east" | "na_west");
    let uk = region == "uk_ireland";
    let eu = region == "europe_central";
    let au = matches!(region.as_str(), "au_east" | "au_south" | "nz");
    let mut years: Vec<u16> = m.lots.iter().filter(|l| l.residential && l.year_built > 0).map(|l| l.year_built).collect();
    years.sort_unstable();
    let median_year = years.get(years.len() / 2).copied().unwrap_or(0);
    let put = |m: &MapData, placed: &mut Vec<Prop>, kind: PropKind, p: Vec2| -> bool {
        if free(m, p, placed) && !footway(m, p) {
            placed.push(Prop { kind, pos: p });
            true
        } else {
            false
        }
    };

    let mut post_box = m.props.iter().any(|p| p.kind == PropKind::PostBox);
    for (c, arms) in junctions(m) {
        let public_arms = arms.iter().filter(|(r, _)| !m.roads[*r].service).count();
        if public_arms < 2 {
            continue;
        }
        let widths: Vec<f32> = arms.iter().map(|(r, _)| m.roads[*r].width).collect();
        let widest = widths.iter().cloned().fold(0.0f32, f32::max);
        let (r0, _) = arms[0];
        let e = m.roads[r0].edges[0].max(m.roads[r0].edges[1]);
        let half = m.roads[r0].width * 0.5 + e.verge_m.max(0.6) * 0.6 + if uk { e.walk_m + 0.4 } else { 0.4 };
        let mut by_angle: Vec<Vec2> = arms.iter().map(|(_, d)| *d).collect();
        by_angle.sort_by(|a, b| a.y.atan2(a.x).total_cmp(&b.y.atan2(b.x)));
        let mut spots: Vec<Vec2> = Vec::new();
        for (r, d) in arms.iter().filter(|_| uk || eu) {
            let w = &m.roads[*r];
            for (ahead, side) in [(4.0, 1.0), (4.0, -1.0), (6.5, 1.0), (6.5, -1.0)] {
                let (s, off) = (widest * 0.5 + ahead, w.outer_half() + 0.3);
                spots.push(Vec2::new(c.x + d.x * s - d.y * off * side, c.y + d.y * s + d.x * off * side));
            }
        }
        for k in [1.6f32, 1.3, 2.0, 1.05, 2.5] {
            for i in 0..by_angle.len() {
                let (d0, d1) = (by_angle[i], by_angle[(i + 1) % by_angle.len()]);
                let (a0, a1) = (d0.y.atan2(d0.x), d1.y.atan2(d1.x));
                let gap = (a1 - a0).rem_euclid(std::f32::consts::TAU);
                if gap < 0.35 {
                    continue;
                }
                let mid = a0 + gap * 0.5;
                let r = ((half * k + 0.6) / (gap * 0.5).sin().max(0.35)).min(12.0);
                spots.push(Vec2::new(c.x + mid.cos() * r, c.y + mid.sin() * r));
            }
        }
        let named: std::collections::BTreeSet<&String> = arms.iter().filter_map(|(r, _)| m.roads[*r].name.as_ref().filter(|_| !m.roads[*r].service)).collect();
        if named.len() < 2 || m.props.iter().chain(&placed).any(|q| q.kind == PropKind::StreetSign && dist(q.pos, c) < SIGNED_M) { continue }
        for p in spots {
            if (na || uk || eu || au) && !m.lots.iter().any(|l| l.residential && point_in_polygon(p, &l.outline) && sim::map::dist_to_boundary(&l.outline, p) > 0.8) && put(m, &mut placed, PropKind::StreetSign, p) {
                let mut by_corner = arms.clone();
                by_corner.sort_by(|a, b| ((p.x - c.x) * b.1.x + (p.y - c.y) * b.1.y).total_cmp(&((p.x - c.x) * a.1.x + (p.y - c.y) * a.1.y)));
                for (r, d) in by_corner {
                    let Some(n) = m.roads[r].name.clone().filter(|_| !m.roads[r].service) else { continue };
                    if !m.sign_names.iter().any(|(q, o, _)| *q == p && *o == n) {
                        m.sign_names.push((p, n, d));
                    }
                }
                break;
            }
        }
        if na {
            for (i, (r, d)) in arms.iter().enumerate() {
                let w = &m.roads[*r];
                if w.service || arms.iter().all(|(q, _)| q == r || m.roads[*q].service) {
                    continue;
                }
                if w.width >= widest - 0.5 && widths.iter().filter(|x| **x >= widest - 0.5).count() < arms.len() {
                    continue;
                }
                if w.width > 10.0 || (i % 2 == 1 && arms.len() > 3 && rng.unit_f32() < 0.5) {
                    continue;
                }
                let back = w.width * 0.5 + 5.0;
                let heading = Vec2::new(-d.x, -d.y);
                let right = Vec2::new(heading.y, -heading.x);
                let off = streets::kit(w, true).max(streets::kit(w, false));
                let p = Vec2::new(c.x + d.x * back + right.x * off, c.y + d.y * back + right.y * off);
                if put(m, &mut placed, PropKind::StopSign, p) {
                    m.prop_facing.push((p, *d));
                }
            }
        }
        if !post_box {
            let (r1, d1) = arms[arms.len() - 1];
            let w = &m.roads[r1];
            let off = streets::kit(w, true);
            let right = Vec2::new(d1.y, -d1.x);
            let p = Vec2::new(c.x + d1.x * (off + 4.0) + right.x * off, c.y + d1.y * (off + 4.0) + right.y * off);
            post_box = put(m, &mut placed, PropKind::PostBox, p);
        }
    }

    if na {
        for w in m.roads.clone().iter().filter(|w| w.width <= 14.0 && !w.service && w.kerbed()) {
            let total = w.along_to(w.points.len() - 1);
            let (mut s, mut left) = (30.0 + rng.unit_f32() * 40.0, true);
            while s < total {
                let p = beside(w, s, left);
                let spaced = !placed.iter().chain(m.props.iter()).any(|q| q.kind == PropKind::Hydrant && dist(q.pos, p) < HYDRANT_GAP_M);
                if spaced && put(m, &mut placed, PropKind::Hydrant, p) {
                    left = !left;
                    s += 90.0;
                } else {
                    s += 4.0;
                }
            }
        }
        for bi in 0..m.buildings.len() {
            let b = &m.buildings[bi];
            if !matches!(b.kind, BuildingKind::House) {
                continue;
            }
            let Some(d) = door_of(b, &m.roads) else { continue };
            let year = m.lots.iter().find(|l| point_in_polygon(d.at, &l.outline)).map_or(0, |l| l.year_built);
            if (1..1950).contains(&year) || rng.unit_f32() >= MAILBOX {
                continue;
            }
            let Some((w, _)) = m.roads.iter().filter(|w| !w.service).map(|w| (w, dist_to_way(d.at, w))).min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
            let to_kerb = dist_to_way(d.at, w) - w.width * 0.5 - 0.35;
            if !(2.0..40.0).contains(&to_kerb) || w.edges.iter().any(|e| e.walk_m > 0.0) {
                continue;
            }
            for side in [1.4f32, -1.4, 2.6, -2.6] {
                let p = Vec2::new(d.at.x + d.out.x * to_kerb + d.along.x * side, d.at.y + d.out.y * to_kerb + d.along.y * side);
                if put(m, &mut placed, PropKind::Mailbox, p) {
                    break;
                }
            }
        }
    }

    let count = |k: &[BuildingKind]| m.buildings.iter().filter(|b| k.contains(&b.kind)).count();
    let (houses, attached) = (count(&[BuildingKind::House]), count(&[BuildingKind::Terrace, BuildingKind::Apartments]));
    let attached_share = attached as f32 / (houses + attached).max(1) as f32;
    let poles = match region.as_str() {
        _ if na || au => (median_year == 0 || median_year < 1975) && attached_share < 0.4,
        "europe_central" => m.country == "FR" && houses >= 15 && attached_share < 0.25,
        "uk_ireland" => houses > 0 && crate::priors::rural(m),
        _ => false,
    };
    let len = |w: &Way| w.along_to(w.points.len() - 1);
    let planned = median_year == 0 && m.roads.iter().filter(|w| !w.service).any(|w| w.turns() > 0.0);
    if poles && !planned {
        let total = |ws: &[Way]| ws.iter().map(len).sum::<f32>();
        let alley_share = total(&m.alleys) / total(&m.roads).max(1.0);
        let mut lines: Vec<Way> = m.alleys.clone();
        if alley_share < 0.35 { lines.extend(m.roads.iter().filter(|w| w.width <= 12.0 && !w.service).cloned()); }
        for w in &lines {
            let left = w.name.as_deref().map_or(rng.unit_f32() < 0.5, |n| n.len() % 2 == 0);
            let mut s = rng.unit_f32() * 20.0;
            while s < len(w) {
                let done = [0.0f32, 2.0, -2.0, 4.0].into_iter().any(|k| put(m, &mut placed, PropKind::UtilityPole, beside(w, (s + k).clamp(0.0, len(w)), left)));
                s += if done { 38.0 } else { 6.0 };
            }
        }
    }
    let spacing = match region.as_str() { "uk_ireland" => 30.0, "europe_central" => 32.0, _ => 38.0 };
    let mut facing = Vec::new();
    for (w, gap) in m.roads.iter().filter(|w| !w.service && !w.unlit && (w.lit || w.kerbed())).map(|w| (w, spacing)).chain(m.alleys.iter().filter(|w| !w.unlit).map(|w| (w, 45.0))).chain(m.paths.iter().filter(|w| w.lit).map(|w| (w, 40.0))) {
        let (mut s, mut left) = (4.0 + rng.unit_f32() * (gap - 8.0), rng.unit_f32() < 0.5);
        while s < len(w) {
            let back = { let (q, u) = w.at(s); let off = (w.width * 0.5 + w.edge(left).reach() - 0.05) * if left { 1.0 } else { -1.0 }; Vec2::new(q.x - u.y * off, q.y + u.x * off) };
            let spaced = !placed.iter().chain(m.props.iter()).any(|q| q.kind == PropKind::Streetlamp && dist(q.pos, back) < gap * 0.4);
            let lit = if uk && w.edge(left).walk_m > 0.0 { [back, beside(w, s, left)] } else { [beside(w, s, left); 2] }.into_iter().find(|p| spaced && put(m, &mut placed, PropKind::Streetlamp, *p));
            if let Some(p) = lit {
                let (q, _) = w.at(s);
                let l = dist(p, q).max(1e-3);
                facing.push((p, Vec2::new((q.y - p.y) / l, -(q.x - p.x) / l)));
                left = !left;
                s += gap;
            } else {
                s += 3.0;
            }
        }
    }
    m.prop_facing.extend(facing);
    benches(m, &mut rng, &mut placed);
    m.props.extend(placed);
}

fn benches(m: &mut MapData, rng: &mut Rng, placed: &mut Vec<Prop>) {
    let parks: Vec<Vec<Vec2>> = m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Park && sim::map::signed_area(&a.polygon).abs() >= 200.0).map(|a| a.polygon.clone()).collect();
    for w in m.paths.clone().iter().filter(|w| w.foot_access != Some(sim::map::FootAccess::Private) && !w.is_bridge()) {
        let total = w.along_to(w.points.len() - 1);
        let mut s = 6.0 + rng.unit_f32() * 25.0;
        while s < total {
            let (q, u) = w.at(s);
            let side = if rng.unit_f32() < 0.5 { 1.0 } else { -1.0 };
            let off = w.width * 0.5 + 0.55;
            let p = Vec2::new(q.x - u.y * off * side, q.y + u.x * off * side);
            let ok = parks.iter().any(|o| point_in_polygon(p, o)) && !m.roads.iter().any(|r| dist_to_way(p, r) < r.outer_half() + 2.0) && !placed.iter().any(|b| b.kind == PropKind::Bench && dist(b.pos, p) < 30.0);
            if ok && free(m, p, placed) {
                placed.push(Prop { kind: PropKind::Bench, pos: p });
                m.prop_facing.push((p, Vec2::new(u.y * side, -u.x * side)));
                let bin = Vec2::new(p.x + u.x * 1.6, p.y + u.y * 1.6);
                if rng.unit_f32() < 0.4 && free(m, bin, placed) { placed.push(Prop { kind: PropKind::Bin, pos: bin }); }
                s += 40.0;
            } else {
                s += 5.0;
            }
        }
    }
    let walked = |o: &[Vec2]| m.paths.iter().flat_map(|w| &w.points).any(|p| point_in_polygon(*p, o));
    let nested = |o: &[Vec2]| parks.iter().any(|q| q.as_slice() != o && point_in_polygon(crate::plots::centroid(o), q) && sim::map::signed_area(q).abs() > sim::map::signed_area(o).abs());
    let lone: Vec<&Vec<Vec2>> = parks.iter().filter(|o| !walked(o) && !nested(o)).collect();
    for o in lone {
        let area = sim::map::signed_area(o).abs();
        let here = placed.iter().filter(|b| b.kind == PropKind::Bench && point_in_polygon(b.pos, o)).count();
        let (c, n) = (crate::plots::centroid(o), o.len());
        for _ in here..((area / 1500.0).ceil() as usize).min(6) {
            let spot = (0..24).find_map(|_| {
                let (i, t) = (rng.unit_f32() * n as f32, 0.2 + 0.6 * rng.unit_f32());
                let (a, b) = (o[i as usize % n], o[(i as usize + 1) % n]);
                let q = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                let l = dist(c, q).max(1e-3);
                let f = Vec2::new((c.x - q.x) / l, (c.y - q.y) / l);
                let p = Vec2::new(q.x + f.x * 1.5, q.y + f.y * 1.5);
                (point_in_polygon(p, o) && free(m, p, placed) && !placed.iter().any(|b| b.kind == PropKind::Bench && dist(b.pos, p) < 12.0)).then_some((p, f))
            });
            if let Some((p, f)) = spot {
                placed.push(Prop { kind: PropKind::Bench, pos: p });
                m.prop_facing.push((p, f));
            }
        }
    }
}
