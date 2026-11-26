//! Street furniture that says where you are: what stands at a junction and along a kerb differs from country to
//! country as much as the houses do.
//!
//! * **North America**: fire hydrants along the kerb, a green street-name sign and stop signs at junctions of
//!   residential streets, kerbside mailboxes in front of post-war houses, and timber utility poles (with overhead wires,
//!   drawn by the client) down the alleys, or along one side of the street, where the neighbourhood predates buried lines.
//! * **Britain and Ireland**: street-name plates on low posts at junction corners and a red pillar box every few streets.
//! * **The Continent**: blue enamel name blades at junctions and a yellow post box near the shops.
//!
//! Each is a [`PropKind`] prop, solid to an animal ([`PropKind::solid_box`]). Nothing is placed on a carriageway, a
//! building, water, a yard object, a fence line, or in the way of a door.

use sim::core::rng::Rng;
use sim::map::{dist_seg, dist_to_way, door_of, point_in_polygon, BuildingKind, MapData, Prop, PropKind, Vec2, Way};

const SALT: u64 = 0x57EE_7F00_0000_0013;

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// Where props may stand: open ground off the carriageway, clear of buildings, water, yard objects, fences, doors and
/// the props already there.
pub(crate) fn free(m: &MapData, p: Vec2, placed: &[Prop]) -> bool {
    let inb = p.x > 1.0 && p.y > 1.0 && p.x < m.width - 1.0 && p.y < m.height - 1.0;
    inb && !m.is_blocked_scan(p)
        && !m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) < w.width * 0.5 + 0.25)
        && !m.yard_objects.iter().any(|y| point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < 0.3)
        && !m.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.4))
        && !m.props.iter().chain(placed).any(|q| dist(q.pos, p) < 1.0)
        && (m.spawn.x - p.x).hypot(m.spawn.y - p.y) > 1.5
}

/// The kerb-side spot `off` metres from the centre line of `w` on side `side` (+1 left of its direction), `s` metres
/// along segment `seg`.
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

/// Road junctions: a road vertex lying on (within 1.5 m of) another road, with the direction each arm leaves in.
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
                // The arms of road rj: from its nearest vertex to the neighbours either side.
                let (k, _) = o.points.iter().enumerate().map(|(k, q)| (k, dist(*q, p))).fold((0, f32::MAX), |a, b| if b.1 < a.1 { b } else { a });
                for nb in [k.wrapping_sub(1), k + 1] {
                    if let Some(q) = o.points.get(nb) {
                        let l = dist(*q, p);
                        if l > 4.0 {
                            arms.push((rj, Vec2::new((q.x - p.x) / l, (q.y - p.y) / l)));
                        }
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
    // How old the homes are (the assessor's year where there is one): poles stay overhead in older neighbourhoods.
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

    // Junctions: name signs everywhere; stop signs on the narrower arms in North America; a post box at some.
    for (k, (c, arms)) in junctions(m).into_iter().enumerate() {
        // Signs and post boxes belong to public streets: a parking aisle or a private drive meeting a street gets none,
        // and its own arm no stop sign.
        let public_arms = arms.iter().filter(|(r, _)| !m.roads[*r].service).count();
        if public_arms < 2 {
            continue;
        }
        let widths: Vec<f32> = arms.iter().map(|(r, _)| m.roads[*r].width).collect();
        let widest = widths.iter().cloned().fold(0.0f32, f32::max);
        // The corner between the first two arms, set back from both kerbs.
        let (r0, d0) = arms[0];
        let half = m.roads[r0].width * 0.5 + m.roads[r0].verge_m.max(0.6) * 0.6 + if uk { m.roads[r0].walk_m.max(0.0) + 0.4 } else { 0.4 };
        for (_, d1) in arms.iter().skip(1) {
            let bis = Vec2::new(d0.x + d1.x, d0.y + d1.y);
            let l = bis.x.hypot(bis.y);
            if l < 0.3 {
                continue;
            }
            let p = Vec2::new(c.x + bis.x / l * (half * 1.6 + 1.0), c.y + bis.y / l * (half * 1.6 + 1.0));
            if (na || uk || eu || au) && put(m, &mut placed, PropKind::StreetSign, p) {
                // The names of the public streets that meet here, as the map source gives them (none: no plate).
                let mut names: Vec<String> = Vec::new();
                for (r, _) in &arms {
                    if let Some(n) = m.roads[*r].name.as_ref().filter(|_| !m.roads[*r].service) {
                        if !names.contains(n) {
                            names.push(n.clone());
                        }
                    }
                }
                if !names.is_empty() {
                    m.sign_names.push((p, names.join(" / ")));
                }
                break;
            }
        }
        if na {
            for (i, (r, d)) in arms.iter().enumerate() {
                let w = &m.roads[*r];
                if w.service {
                    continue;
                }
                if w.width >= widest - 0.5 && widths.iter().filter(|x| **x >= widest - 0.5).count() < arms.len() {
                    continue; // the through road does not stop
                }
                if w.width > 10.0 || (i % 2 == 1 && arms.len() > 3 && rng.unit_f32() < 0.5) {
                    continue;
                }
                // On the right of traffic coming in along this arm, a few metres back from the junction.
                let back = w.width * 0.5 + 5.0;
                let heading = Vec2::new(-d.x, -d.y);
                let right = Vec2::new(heading.y, -heading.x);
                let off = w.width * 0.5 + (w.verge_m * 0.5).max(0.5);
                let p = Vec2::new(c.x + d.x * back + right.x * off, c.y + d.y * back + right.y * off);
                if put(m, &mut placed, PropKind::StopSign, p) {
                    // Facing the cars coming up to it.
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

    if na {
        // Hydrants: about every 90 m along each residential street, alternating sides, in the verge by the kerb.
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
                    if let Some((p, _)) = beside(w, seg, s, side, off) {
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
        // Kerbside mailboxes in front of post-war houses (older streets have a box or slot by the door).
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
            // Straight out from the door to the kerb, then a little to one side of the front path.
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

    if (na || au) && (median_year == 0 || median_year < 1975) {
        // Utility poles every ~38 m: down one side of every alley where there are alleys, else along one side of
        // each residential street.
        // Where alleys run behind most lots they carry the lines; where there are few, the streets do.
        let way_len = |ws: &[Way]| ws.iter().map(|w| w.points.windows(2).map(|s| dist(s[0], s[1])).sum::<f32>()).sum::<f32>();
        let alley_share = way_len(&m.alleys) / way_len(&m.roads).max(1.0);
        let mut lines: Vec<Way> = m.alleys.clone();
        if alley_share < 0.35 {
            lines.extend(m.roads.iter().filter(|w| w.width <= 12.0 && !w.service).cloned());
        }
        for w in &lines {
            let side = if rng.unit_f32() < 0.5 { 1.0 } else { -1.0 };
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
