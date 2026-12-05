
use crate::authority::SourceKind;
use crate::scene::{door_of, point_in_polygon, BuildingKind, Scene, Vec2, YardKind, YardObject};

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
                let (mut s0, mut s1, mut depth, mut n) = (f32::INFINITY, f32::NEG_INFINITY, 0.0f32, 0usize);
                let mut heights = Vec::new();
                let step = g.cell;
                let mut s = -half_wall + step * 0.5;
                while s < half_wall {
                    let mut o = 0.3;
                    let mut col = 0.0;
                    while o < 4.0 {
                        let p = at(s, o);
                        let h = g.cell_of(p.x, p.y).filter(|&c| (g.building[c] || !g.classified) && !g.veg[c] && (2.0..=4.5).contains(&g.ndsm[c])).map(|c| g.ndsm[c]);
                        let Some(h) = h else { break };
                        if point_in_polygon(p, &b.footprint) {
                            break;
                        }
                        col = o;
                        n += 1;
                        heights.push(h);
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
                (area >= 3.0 && s1 - s0 >= 1.5 && !heights.is_empty()).then(|| {
                    heights.sort_by(f32::total_cmp);
                    (s0 - step * 0.5, s1 + step * 0.5, depth + step * 0.5, heights[heights.len() / 2], SourceKind::Sensor)
                })
        };
        let Some((s0, s1, depth, height_m, source)) = porch else { continue };
        let (s0, s1) = (s0.max(-half_wall), s1.min(half_wall));
        let outline = vec![at(s0, 0.02), at(s1, 0.02), at(s1, depth), at(s0, depth)];
        let inb = |p: &Vec2| p.x > 0.5 && p.y > 0.5 && p.x < m.width - 0.5 && p.y < m.height - 0.5;
        if !outline.iter().all(inb) || outline.iter().any(|p| point_in_polygon(*p, &b.footprint) && crate::scene::dist_to_boundary(&b.footprint, *p) > 0.1) {
            continue;
        }
        let clash = (0..m.buildings.len()).any(|k| k != bi && outline.iter().any(|p| point_in_polygon(*p, &m.buildings[k].footprint)))
            || m.roads.iter().any(|w| outline.iter().any(|p| crate::scene::dist_to_way(*p, w) < w.width * 0.5 + 0.2));
        if clash {
            continue;
        }
        added.push(YardObject { kind: YardKind::Porch, outline, height_m, source, colour: None, surface: None });
    }
    let n = added.len();
    m.yard_objects.extend(added);
    n
}
