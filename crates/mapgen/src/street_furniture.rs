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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FurnitureReport {
    pub hydrants: usize,
    pub mailboxes: usize,
    pub post_boxes: usize,
    pub poles: usize,
    pub street_signs: usize,
    pub stop_signs: usize,
    /// Lamps and utility poles removed because a dense LiDAR cloud shows nothing tall where they stood.
    pub tall_unseen_dropped: usize,
    /// Street lights and hydrants placed from a city's records (replacing the generated ones of that kind).
    pub city_points: usize,
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// Where props may stand: open ground off the carriageway, clear of buildings, water, yard objects, fences, doors and
/// the props already there.
fn free(m: &MapData, p: Vec2, placed: &[Prop]) -> bool {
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
fn junctions(m: &MapData) -> Vec<(Vec2, Vec<(usize, Vec2)>)> {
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

pub fn add_street_furniture(m: &mut MapData, seed: u64) -> FurnitureReport {
    let mut rng = Rng::new(seed ^ SALT);
    let mut rep = FurnitureReport::default();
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
                rep.street_signs += 1;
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
                    rep.stop_signs += 1;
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
                rep.post_boxes += 1;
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
                            rep.hydrants += 1;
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
                    rep.mailboxes += 1;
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
                                rep.poles += 1;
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
    rep
}

/// Put the city's own street lights and hydrants on the map in place of every other of that kind. Returns how many.
pub fn use_city_points(m: &mut MapData, pts: &[(PropKind, crate::osm::LatLon)], proj: &crate::build::Projection) -> usize {
    let kinds: Vec<PropKind> = pts.iter().map(|p| p.0).fold(Vec::new(), |mut v, k| {
        if !v.contains(&k) {
            v.push(k);
        }
        v
    });
    m.props.retain(|p| !kinds.contains(&p.kind));
    let mut n = 0;
    for &(kind, ll) in pts {
        let (x, y) = proj.project(ll);
        let p = Vec2::new(x as f32, y as f32);
        if p.x > 0.5 && p.y > 0.5 && p.x < m.width - 0.5 && p.y < m.height - 0.5 && !m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint)) {
            m.props.push(Prop { kind, pos: p });
            n += 1;
        }
    }
    n
}

/// Street lamps and utility poles (generated or not) where a dense cloud (8+ returns per square metre, enough to hit a
/// 25 cm pole or its lamp head) shows no return over 3.5 m within 1.2 m: none stands there. Returns how many went.
pub fn drop_unseen_tall_props(m: &mut MapData, g: Option<&crate::lidar::Grids>) -> usize {
    let Some(g) = g else { return 0 };
    // A raster surface model's 0.5-1 m cells miss a 25 cm pole: no evidence either way.
    if g.density < 8.0 || g.raster {
        return 0;
    }
    let seen = |p: Vec2| -> bool {
        let steps = (1.2 / g.cell).ceil() as i32;
        for dj in -steps..=steps {
            for di in -steps..=steps {
                let q = Vec2::new(p.x + di as f32 * g.cell, p.y + dj as f32 * g.cell);
                if dist(q, p) > 1.2 {
                    continue;
                }
                match g.cell_of(q.x, q.y) {
                    Some(c) if g.ndsm[c] >= 3.5 => return true,
                    None => return true, // off the cloud: no evidence either way
                    _ => {}
                }
            }
        }
        false
    };
    let before = m.props.len();
    m.props.retain(|p| !matches!(p.kind, PropKind::Streetlamp | PropKind::UtilityPole) || seen(p.pos));
    before - m.props.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(region: &str) -> MapData {
        let mut m = sim::map::test_map();
        m.region = region.into();
        m.lots.clear();
        m
    }

    #[test]
    fn furniture_stands_on_open_ground_and_is_deterministic() {
        for region in ["na_east", "uk_ireland", "europe_central"] {
            let (mut a, mut b) = (grid(region), grid(region));
            let ra = add_street_furniture(&mut a, 5);
            let rb = add_street_furniture(&mut b, 5);
            assert_eq!(ra, rb);
            assert_eq!(a.props, b.props, "{region}");
            for p in a.props.iter().filter(|p| matches!(p.kind, PropKind::Hydrant | PropKind::Mailbox | PropKind::PostBox | PropKind::UtilityPole | PropKind::StreetSign | PropKind::StopSign)) {
                assert!(!a.is_blocked_scan(p.pos), "{region}: {:?} in a wall", p.kind);
                assert!(a.roads.iter().all(|w| dist_to_way(p.pos, w) >= w.width * 0.5 + 0.25), "{region}: {:?} on the road", p.kind);
            }
            a.validate().unwrap();
        }
    }

    #[test]
    fn north_american_streets_get_hydrants_and_british_ones_do_not() {
        let mut na = grid("na_east");
        let mut uk = grid("uk_ireland");
        let rn = add_street_furniture(&mut na, 5);
        let ru = add_street_furniture(&mut uk, 5);
        assert!(rn.hydrants > 0, "{rn:?}");
        assert_eq!(ru.hydrants + ru.stop_signs + ru.mailboxes + ru.poles, 0, "{ru:?}");
    }
}
