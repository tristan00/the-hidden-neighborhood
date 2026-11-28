
use sim::core::rng::Rng;
use sim::map::{dist_seg, dist_to_way, door_of, point_in_polygon, BuildingKind, MapData, Prop, PropKind, Vec2, Way};

const SALT: u64 = 0x57EE_7F00_0000_0013;
const HYDRANT_GAP_M: f32 = 40.0;

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub(crate) fn free(m: &MapData, p: Vec2, placed: &[Prop]) -> bool {
    let inb = p.x > 1.0 && p.y > 1.0 && p.x < m.width - 1.0 && p.y < m.height - 1.0;
    inb && !m.is_blocked_scan(p)
        && !m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) < w.width * 0.5 + 0.25)
        && !m.yard_objects.iter().any(|y| point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < 0.3)
        && !m.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.4))
        && !m.props.iter().chain(placed).any(|q| dist(q.pos, p) < 1.0)
        && (m.spawn.x - p.x).hypot(m.spawn.y - p.y) > 1.5
}

fn beside(w: &Way, seg: usize, s: f32, side: f32, off: f32) -> Option<(Vec2, Vec2)> {
    let (a, b) = (w.points[seg], w.points[seg + 1]);
    let len = dist(a, b);
    if len < 1e-3 {
        return None;
    }
    let u = Vec2::new((b.x - a.x) / len, (b.y - a.y) / len);
    let n = Vec2::new(-u.y * side, u.x * side);
    Some((Vec2::new(a.x + u.x * s + n.x * off, a.y + u.y * s + n.y * off), u))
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
        if free(m, p, placed) {
            placed.push(Prop { kind, pos: p });
            true
        } else {
            false
        }
    };

    let all_junctions = junctions(m);
    if std::env::var_os("MAPGEN_DEBUG").is_some() {
        let roads_meeting = (0..m.roads.len()).filter(|&ri| m.roads[ri].points.iter().any(|&p| m.roads.iter().enumerate().any(|(rj, o)| rj != ri && dist_to_way(p, o) < 1.5))).count();
        let public2 = all_junctions.iter().filter(|(_, arms)| arms.iter().filter(|(r, _)| !m.roads[*r].service).count() >= 2).count();
        eprintln!("street furniture: {} roads ({} meet another), {} junctions, {} with 2+ public arms", m.roads.len(), roads_meeting, all_junctions.len(), public2);
    }
    let mut sign_misses = 0;
    for (k, (c, arms)) in all_junctions.into_iter().enumerate() {
        let public_arms = arms.iter().filter(|(r, _)| !m.roads[*r].service).count();
        if public_arms < 2 {
            continue;
        }
        let widths: Vec<f32> = arms.iter().map(|(r, _)| m.roads[*r].width).collect();
        let widest = widths.iter().cloned().fold(0.0f32, f32::max);
        let (r0, _) = arms[0];
        let half = m.roads[r0].width * 0.5 + m.roads[r0].verge_m.max(0.6) * 0.6 + if uk { m.roads[r0].walk_m.max(0.0) + 0.4 } else { 0.4 };
        let mut by_angle: Vec<Vec2> = arms.iter().map(|(_, d)| *d).collect();
        by_angle.sort_by(|a, b| a.y.atan2(a.x).total_cmp(&b.y.atan2(b.x)));
        let mut spots: Vec<Vec2> = Vec::new();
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
        for p in spots {
            if (na || uk || eu || au) && put(m, &mut placed, PropKind::StreetSign, p) {
                let mut by_corner = arms.clone();
                by_corner.sort_by(|a, b| ((p.x - c.x) * b.1.x + (p.y - c.y) * b.1.y).total_cmp(&((p.x - c.x) * a.1.x + (p.y - c.y) * a.1.y)));
                for (r, d) in by_corner {
                    let Some(n) = m.roads[r].name.clone().filter(|_| !m.roads[r].service) else { continue };
                    if !m.sign_names.iter().any(|(q, o, _)| *q == p && *o == n) {
                        m.sign_names.push((p, n, d));
                    }
                }
                sign_misses -= 1;
                break;
            }
        }
        sign_misses += 1;
        if na {
            for (i, (r, d)) in arms.iter().enumerate() {
                let w = &m.roads[*r];
                if w.service {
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
                let off = w.width * 0.5 + (w.verge_m * 0.5).max(0.5);
                let p = Vec2::new(c.x + d.x * back + right.x * off, c.y + d.y * back + right.y * off);
                if put(m, &mut placed, PropKind::StopSign, p) {
                    m.prop_facing.push((p, *d));
                }
            }
        }
        let post_every = if uk { 3 } else if eu { 6 } else { 7 };
        if k % post_every == post_every / 2 {
            let (r1, d1) = arms[arms.len() - 1];
            let w = &m.roads[r1];
            let off = w.width * 0.5 + w.verge_m + w.walk_m * 0.5 + 0.3;
            let right = Vec2::new(d1.y, -d1.x);
            let p = Vec2::new(c.x + d1.x * (off + 4.0) + right.x * off, c.y + d1.y * (off + 4.0) + right.y * off);
            if put(m, &mut placed, PropKind::PostBox, p) {
            }
        }
    }

    if std::env::var_os("MAPGEN_DEBUG").is_some() {
        eprintln!("street furniture: {sign_misses} junctions with 2+ public arms got no name sign (no free corner)");
    }
    if na {
        for w in m.roads.clone().iter() {
            if w.width > 14.0 || w.service {
                continue;
            }
            let mut run = 30.0 + rng.unit_f32() * 40.0;
            let mut side = 1.0;
            for seg in 0..w.points.len().saturating_sub(1) {
                let len = dist(w.points[seg], w.points[seg + 1]);
                let mut s = run;
                while s < len {
                    let off = w.width * 0.5 + (w.verge_m * 0.5).clamp(0.45, 1.2);
                    let spaced = |p: Vec2| !placed.iter().chain(m.props.iter()).any(|q| q.kind == PropKind::Hydrant && dist(q.pos, p) < HYDRANT_GAP_M);
                    if let Some((p, _)) = beside(w, seg, s, side, off).filter(|(p, _)| spaced(*p)) {
                        if put(m, &mut placed, PropKind::Hydrant, p) {
                            side = -side;
                            s += 90.0;
                            continue;
                        }
                    }
                    s += 4.0;
                }
                run = (s - len).max(0.0);
            }
        }
        for bi in 0..m.buildings.len() {
            let b = &m.buildings[bi];
            if !matches!(b.kind, BuildingKind::House) {
                continue;
            }
            let Some(d) = door_of(b, &m.roads) else { continue };
            let year = m.lots.iter().find(|l| point_in_polygon(d.at, &l.outline)).map_or(0, |l| l.year_built);
            let p_box = if year >= 1950 { 0.7 } else if year > 0 { 0.08 } else { 0.35 };
            if rng.unit_f32() >= p_box {
                continue;
            }
            let Some((w, _)) = m.roads.iter().filter(|w| !w.service).map(|w| (w, dist_to_way(d.at, w))).min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
            let to_kerb = dist_to_way(d.at, w) - w.width * 0.5 - 0.4;
            if !(2.0..40.0).contains(&to_kerb) {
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
    if poles {
        let way_len = |ws: &[Way]| ws.iter().map(|w| w.points.windows(2).map(|s| dist(s[0], s[1])).sum::<f32>()).sum::<f32>();
        let alley_share = way_len(&m.alleys) / way_len(&m.roads).max(1.0);
        let mut lines: Vec<Way> = m.alleys.clone();
        if alley_share < 0.35 {
            lines.extend(m.roads.iter().filter(|w| w.width <= 12.0 && !w.service).cloned());
        }
        for w in &lines {
            let side = if w.name.as_deref().map_or(rng.unit_f32() < 0.5, |n| n.len() % 2 == 0) { 1.0 } else { -1.0 };
            let mut carry = rng.unit_f32() * 20.0;
            for seg in 0..w.points.len().saturating_sub(1) {
                let len = dist(w.points[seg], w.points[seg + 1]);
                let mut s = carry;
                while s < len {
                    let off = w.width * 0.5 + if w.verge_m > 0.0 { (w.verge_m * 0.5).max(0.5) } else { 0.5 };
                    let mut done = false;
                    for nudge in [0.0f32, 2.0, -2.0, 4.0] {
                        if let Some((p, _)) = beside(w, seg, (s + nudge).clamp(0.0, len), side, off) {
                            if put(m, &mut placed, PropKind::UtilityPole, p) {
                                done = true;
                                break;
                            }
                        }
                    }
                    s += if done { 38.0 } else { 6.0 };
                }
                carry = (s - len).max(0.0);
            }
        }
    }
    m.props.extend(placed);
}
