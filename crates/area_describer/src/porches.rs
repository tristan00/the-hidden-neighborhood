//! Front porches the point cloud shows: in front of the door wall, a low roof (2.0-4.5 m above the ground, roof
//! cells of the cloud, or where the work unit has no building class any return that is not vegetation) standing
//! outside the footprint is a porch roof; the porch is the rectangle those cells cover along the wall (at least 3 m²
//! and 1.5 m along it). A porch is a [`YardKind::Porch`] yard object: its outline is the deck.

use crate::scene::{door_of, point_in_polygon, BuildingKind, Scene, Source, Vec2, YardKind, YardObject};

/// Add the porches `g` shows; returns how many.
pub fn measure_porches(m: &mut Scene, g: &crate::lidar::Grids) -> usize {
    let mut added = Vec::new();
    for bi in 0..m.buildings.len() {
        let b = &m.buildings[bi];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) {
            continue;
        }
        let Some(d) = door_of(b, &m.roads) else { continue };
        let at = |s: f32, o: f32| Vec2::new(d.at.x + d.along.x * s + d.out.x * o, d.at.y + d.along.y * s + d.out.y * o);
        let half_wall = d.wall_len * 0.5;
        let porch = {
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
        };
        let Some((s0, s1, depth, source)) = porch else { continue };
        let (s0, s1) = (s0.max(-half_wall), s1.min(half_wall));
        let outline = vec![at(s0, 0.02), at(s1, 0.02), at(s1, depth), at(s0, depth)];
        let inb = |p: &Vec2| p.x > 0.5 && p.y > 0.5 && p.x < m.width - 0.5 && p.y < m.height - 0.5;
        if !outline.iter().all(inb) || outline.iter().any(|p| point_in_polygon(*p, &b.footprint) && crate::scene::dist_to_boundary(&b.footprint, *p) > 0.1) {
            continue;
        }
        // The deck may not sit on another building, a road or water.
        let clash = (0..m.buildings.len()).any(|k| k != bi && outline.iter().any(|p| point_in_polygon(*p, &m.buildings[k].footprint)))
            || m.roads.iter().any(|w| outline.iter().any(|p| crate::scene::dist_to_way(*p, w) < w.width * 0.5 + 0.2));
        if clash {
            continue;
        }
        added.push(YardObject { kind: YardKind::Porch, outline, height_m: YardKind::Porch.default_height_m(), source });
    }
    let n = added.len();
    m.yard_objects.extend(added);
    n
}
