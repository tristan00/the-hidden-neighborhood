//! Front porches: the raised, roofed platform in front of a North American house's door.
//!
//! * **Measured** (LiDAR): in front of the door wall, a low roof (2.0-4.5 m above the ground, roof cells of the
//!   cloud, or where the work unit has no building class any return that is not vegetation) standing outside the footprint is a porch roof; the porch is the rectangle those cells
//!   cover along the wall (at least 3 m^2 and 1 m deep).
//! * **Generated** where no cloud covers the map, in North America only: older houses (built before 1950, or of
//!   unknown age) more often than newer ones, centred on the door, as deep as the free ground in front allows.
//!
//! A porch is a [`YardKind::Porch`] yard object: its outline is the deck (an animal stands on it at its height) and
//! the client draws posts, a rail and the roof over it.

use sim::core::rng::Rng;
use sim::map::{door_of, point_in_polygon, BuildingKind, MapData, Source, Vec2, YardKind, YardObject};

const SALT: u64 = 0x9012_C400_0000_0007;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PorchReport {
    pub measured: usize,
    pub generated: usize,
}

fn free_ground(m: &MapData, p: Vec2) -> bool {
    !m.is_blocked_scan(p)
        && !m.roads.iter().chain(&m.alleys).any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5 + w.verge_m + w.walk_m + 0.3)
        && !m.yard_objects.iter().any(|y| point_in_polygon(p, &y.outline))
        && !m.fences.iter().any(|f| f.points.windows(2).any(|s| sim::map::dist_seg(p, s[0], s[1]) < 0.3))
}

/// Add porches to the houses of `m`: measured from `grids` where given, else generated (North America only).
pub fn add_porches(m: &mut MapData, grids: Option<&crate::lidar::Grids>, seed: u64, rep: &mut PorchReport) {
    let na = matches!(m.region.as_str(), "na_east" | "na_west");
    let mut rng = Rng::new(seed ^ SALT);
    let mut added = Vec::new();
    for bi in 0..m.buildings.len() {
        let b = &m.buildings[bi];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) {
            continue;
        }
        let Some(d) = door_of(b, &m.roads) else { continue };
        let roll = rng.unit_f32();
        let at = |s: f32, o: f32| Vec2::new(d.at.x + d.along.x * s + d.out.x * o, d.at.y + d.along.y * s + d.out.y * o);
        let half_wall = d.wall_len * 0.5;
        let porch = match grids {
            Some(g) => {
                // Porch-roof cells in front of the wall: within the wall's length, 0.3-4 m out.
                let (mut s0, mut s1, mut depth, mut n) = (f32::INFINITY, f32::NEG_INFINITY, 0.0f32, 0usize);
                let step = g.cell;
                let mut s = -half_wall + step * 0.5;
                while s < half_wall {
                    let mut o = 0.3;
                    let mut col = 0.0;
                    while o < 4.0 {
                        let p = at(s, o);
                        let hit = g.cell_of(p.x, p.y).is_some_and(|c| (g.building[c] || !g.classified) && !g.veg[c] && (2.0..=4.5).contains(&g.ndsm[c]));
                        if !hit || point_in_polygon(p, &b.footprint) {
                            break;
                        }
                        col = o;
                        n += 1;
                        o += step;
                    }
                    if col >= 1.0 {
                        s0 = s0.min(s);
                        s1 = s1.max(s);
                        depth = depth.max(col);
                    }
                    s += step;
                }
                let area = n as f32 * g.cell * g.cell;
                (area >= 3.0 && s1 - s0 >= 1.5).then(|| (s0 - step * 0.5, s1 + step * 0.5, depth + step * 0.5, Source::Lidar))
            }
            None if na => {
                let year = {
                    let c = d.at;
                    m.lots.iter().find(|l| point_in_polygon(c, &l.outline)).map_or(0, |l| l.year_built)
                };
                let p = if year > 0 && year >= 1950 { 0.25 } else { 0.55 };
                if roll >= p {
                    None
                } else {
                    let w = (d.wall_len * (0.45 + 0.5 * rng.unit_f32())).clamp(2.4, d.wall_len.max(2.4));
                    let mut depth: f32 = 2.4;
                    while depth >= 1.5 && !(0..=4).all(|k| free_ground(m, at(-w * 0.5 + w * k as f32 / 4.0, depth + 0.3))) {
                        depth -= 0.3;
                    }
                    (depth >= 1.5).then(|| (-w * 0.5, w * 0.5, depth, Source::Generated))
                }
            }
            None => None,
        };
        let Some((s0, s1, depth, source)) = porch else { continue };
        let (s0, s1) = (s0.max(-half_wall), s1.min(half_wall));
        let outline = vec![at(s0, 0.02), at(s1, 0.02), at(s1, depth), at(s0, depth)];
        let inb = |p: &Vec2| p.x > 0.5 && p.y > 0.5 && p.x < m.width - 0.5 && p.y < m.height - 0.5;
        if !outline.iter().all(inb) || point_in_polygon(m.spawn, &outline) || outline.iter().any(|p| point_in_polygon(*p, &b.footprint) && sim::map::dist_to_boundary(&b.footprint, *p) > 0.1) {
            continue;
        }
        // The deck may not sit on another building, a road or water.
        let clash = (0..m.buildings.len()).any(|k| k != bi && outline.iter().any(|p| point_in_polygon(*p, &m.buildings[k].footprint)))
            || m.roads.iter().any(|w| outline.iter().any(|p| sim::map::dist_to_way(*p, w) < w.width * 0.5 + 0.2));
        if clash {
            continue;
        }
        added.push(YardObject { kind: YardKind::Porch, outline, height_m: YardKind::Porch.default_height_m(), source });
        match source {
            Source::Lidar => rep.measured += 1,
            _ => rep.generated += 1,
        }
    }
    m.yard_objects.extend(added);
}
