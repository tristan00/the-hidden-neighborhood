//! Bay windows on the fronts of British and Irish houses: the canted bay is what a Victorian or Edwardian terrace and a
//! 1930s semi are recognised by from the street. A bay is a [`YardKind::Bay`] yard object built out from the front wall
//! beside the door, so it is solid where it is drawn: an animal goes round it or climbs onto its lead or slate top.

use sim::core::rng::Rng;
use sim::map::{door_of, point_in_polygon, BuildingKind, MapData, Source, Vec2, YardKind, YardObject, STEP_HALF_ALONG};

const SALT: u64 = 0xBA75_0001;
/// How far a bay stands out from the wall, and how much narrower its front face is than its base (each side).
pub const BAY_DEPTH_M: f32 = 0.75;
const BAY_CANT_M: f32 = 0.45;
/// Height of a one-storey bay's top (a lead flat over the ground-floor window), and of a two-storey one's.
pub const BAY_ONE_M: f32 = 3.1;
pub const BAY_TWO_M: f32 = 5.6;

/// Share of homes with a bay, by region.
fn bay_share(region: &str) -> f32 {
    match region {
        "uk_ireland" => 0.8,
        _ => 0.0,
    }
}

/// Add bays to the fronts of homes where they are part of the local house (see [`bay_share`]). Narrow fronts (a
/// terrace) mostly get a one-storey bay, wider ones (a semi) mostly a two-storey bay under the eave. A bay keeps off the
/// door's step, out of the street side of the lot line, clear of fences and of other yard objects. Returns how many
/// were added.
pub fn add_bays(m: &mut MapData, seed: u64) -> usize {
    let share = bay_share(&m.region);
    if share <= 0.0 {
        return 0;
    }
    let mut rng = Rng::new(seed ^ SALT);
    let mut added: Vec<YardObject> = Vec::new();
    for bi in 0..m.buildings.len() {
        let b = &m.buildings[bi];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) {
            continue;
        }
        let roll = rng.unit_f32();
        let tall = rng.unit_f32();
        if roll >= share {
            continue;
        }
        let Some(d) = door_of(b, &m.roads) else { continue };
        let a = b.footprint[d.edge];
        let len = d.wall_len;
        // Door position along the wall from `a`.
        let sd = (d.at.x - a.x) * d.along.x + (d.at.y - a.y) * d.along.y;
        let keep = STEP_HALF_ALONG + 0.15;
        // The longer stretch of wall beside the door.
        let (lo, hi) = if sd > len - sd { (0.6, sd - keep) } else { (sd + keep, len - 0.6) };
        let w = (hi - lo).min(2.7);
        if w < 1.8 {
            continue;
        }
        let mid = (lo + hi) * 0.5;
        let (s0, s1) = (mid - w * 0.5, mid + w * 0.5);
        let at = |s: f32, out: f32| Vec2::new(a.x + d.along.x * s + d.out.x * out, a.y + d.along.y * s + d.out.y * out);
        let outline = vec![at(s0, 0.0), at(s1, 0.0), at(s1 - BAY_CANT_M, BAY_DEPTH_M), at(s0 + BAY_CANT_M, BAY_DEPTH_M)];
        // Room in front of it: not past the lot's front or into a way, fence, building or other object.
        let probe: Vec<Vec2> = [0.0, 0.5, 1.0].iter().flat_map(|&t| [at(s0 + BAY_CANT_M + (w - 2.0 * BAY_CANT_M) * t, BAY_DEPTH_M + 0.4), at(s0 + w * t, 0.3)]).collect();
        let pipe_near = m.drainpipes.iter().any(|dp| outline.iter().any(|q| (q.x - dp.pos.x).hypot(q.y - dp.pos.y) < 0.6));
        let clear = !pipe_near && probe.iter().all(|&p| {
            p.x > 0.5
                && p.y > 0.5
                && p.x < m.width - 0.5
                && p.y < m.height - 0.5
                && !m.roads.iter().chain(&m.paths).any(|wy| sim::map::dist_to_way(p, wy) < wy.width * 0.5 + 0.2)
                && !m.fences.iter().any(|f| f.points.windows(2).any(|s| sim::map::dist_seg(p, s[0], s[1]) < 0.3))
                && !m.buildings.iter().enumerate().any(|(j, o)| j != bi && point_in_polygon(p, &o.footprint))
                && !m.yard_objects.iter().chain(&added).any(|y| point_in_polygon(p, &y.outline))
        });
        if !clear {
            continue;
        }
        // A two-storey bay stops under the eave; a low house (a bungalow) only has the one storey.
        let narrow = len < 6.2;
        let two = b.height >= BAY_TWO_M + 0.3 && tall < if narrow { 0.3 } else { 0.65 };
        let height = if two { BAY_TWO_M } else { BAY_ONE_M.min(b.height - 0.3) };
        if height < 2.4 {
            continue;
        }
        added.push(YardObject { kind: YardKind::Bay, outline, height_m: height, source: Source::Generated });
    }
    let n = added.len();
    m.yard_objects.extend(added);
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{Building, Way};

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    /// A street with a terrace of six (5.5 m fronts) and a pair of semis (7.5 m fronts), 6 m back from the kerb.
    fn street(region: &str) -> MapData {
        let mut m = sim::map::test_map();
        m.buildings.clear();
        m.lots.clear();
        m.yard_objects.clear();
        m.fences.clear();
        m.props.clear();
        m.trees.clear();
        m.openings.clear();
        m.drainpipes.clear();
        m.roof_links.clear();
        m.interiors.clear();
        m.stores.clear();
        m.areas.clear();
        m.paths.clear();
        m.alleys.clear();
        m.region = region.into();
        m.roads = vec![Way { points: vec![Vec2::new(0.0, 10.0), Vec2::new(m.width, 10.0)], width: 7.0, verge_m: 0.0, walk_m: 2.0, walk_sides: sim::map::WalkSides::Both, service: false, unlit: false, lit: false, unpaved: false, deck_m: 0.0 }];
        for k in 0..6 {
            let x = 10.0 + k as f32 * 5.5;
            m.buildings.push(Building::new(BuildingKind::Terrace, rect(x, 20.0, x + 5.5, 30.0), 6.5));
        }
        for k in 0..2 {
            let x = 60.0 + k as f32 * 7.5;
            m.buildings.push(Building::new(BuildingKind::House, rect(x, 20.0, x + 7.5, 29.0), 6.5));
        }
        m.spawn = Vec2::new(5.0, 40.0);
        m
    }

    #[test]
    fn a_british_terrace_gets_bays_beside_its_doors_and_off_the_steps() {
        let mut m = street("uk_ireland");
        let n = add_bays(&mut m, 7);
        assert!(n > 0);
        for y in m.yard_objects.iter().filter(|y| y.kind == YardKind::Bay) {
            // Every bay touches a home's wall and none covers a door step.
            assert!(m.buildings.iter().any(|b| y.outline[..2].iter().all(|p| sim::map::dist_to_boundary(&b.footprint, *p) < 0.05)));
            for b in &m.buildings {
                if let Some(d) = door_of(b, &m.roads) {
                    assert!(!point_in_polygon(d.step_centre(), &y.outline));
                }
            }
        }
    }

    #[test]
    fn american_houses_get_none() {
        let mut m = street("na_east");
        assert_eq!(add_bays(&mut m, 7), 0);
    }
}
