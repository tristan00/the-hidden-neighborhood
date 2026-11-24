//! Foundation planting: the shrubs and flower boxes along a house's walls.
//!
//! Most houses meet their lawn through a row of bushes under the front windows, a few more down the sides and the odd
//! one at the back, and (in North America and Britain) now and then a timber flower box. These used to be drawn by the
//! client as pure decoration, so an animal ran straight through them. They are map data now: a shrub is a
//! [`YardKind::Shrub`] and a flower box a low [`YardKind::RaisedBed`], both solid to the animal (it goes round or
//! climbs on), and the client draws exactly what is here.
//!
//! Planting never goes on a driveway, patio, porch or any other yard object, a road's verge or sidewalk, a fence line,
//! a drainpipe's foot, a tree's trunk, the door's way in, or a side passage too narrow to keep a way past it.

use sim::core::rng::Rng;
use sim::map::{dist_seg, dist_to_way, door_of, point_in_polygon, BuildingKind, MapData, Source, Vec2, YardKind, YardObject};

const SALT: u64 = 0x5A17_0E11_0000_0011;
/// Slot spacing along a wall, metres.
const SLOT_M: f32 = 1.6;
/// Shrub centres stand this far out from the wall.
const OUT_M: f32 = 0.75;
/// A passage of at least this much open ground must stay beyond a shrub (wall to the next obstacle).
const PASSAGE_M: f32 = 2.1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlantingReport {
    pub shrubs: usize,
    pub flower_boxes: usize,
    pub houses: usize,
}

/// Chance a slot is planted on the front, the street-facing sides, the other sides and the back, and the chance a
/// front slot is a flower box instead of a shrub.
struct Rates {
    front: f32,
    street_side: f32,
    side: f32,
    back: f32,
    flower_box: f32,
}

fn rates(region: &str) -> Rates {
    match region {
        "na_east" | "na_west" => Rates { front: 0.85, street_side: 0.6, side: 0.25, back: 0.1, flower_box: 0.1 },
        "uk_ireland" => Rates { front: 0.55, street_side: 0.35, side: 0.12, back: 0.08, flower_box: 0.12 },
        "europe_central" => Rates { front: 0.45, street_side: 0.3, side: 0.12, back: 0.08, flower_box: 0.06 },
        _ => Rates { front: 0.7, street_side: 0.45, side: 0.2, back: 0.1, flower_box: 0.08 },
    }
}

fn octagon(c: Vec2, r: f32) -> Vec<Vec2> {
    (0..8).map(|k| {
        let a = std::f32::consts::TAU * (k as f32 + 0.5) / 8.0;
        Vec2::new(c.x + r * a.cos(), c.y + r * a.sin())
    }).collect()
}

struct Obstacles<'a> {
    m: &'a MapData,
    /// Yard objects' bounding boxes, for a quick reject.
    boxes: Vec<(Vec2, Vec2)>,
    trunks: Vec<(Vec2, f32)>,
}

impl Obstacles<'_> {
    fn in_object(&self, p: Vec2, pad: f32) -> bool {
        self.boxes.iter().zip(&self.m.yard_objects).any(|((lo, hi), y)| {
            p.x >= lo.x - pad && p.x <= hi.x + pad && p.y >= lo.y - pad && p.y <= hi.y + pad && (point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < pad)
        })
    }
    fn near_fence(&self, p: Vec2, r: f32) -> bool {
        self.m.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < r))
    }
    fn near_way(&self, p: Vec2, pad: f32) -> bool {
        self.m.roads.iter().chain(&self.m.alleys).any(|w| dist_to_way(p, w) <= w.width * 0.5 + w.verge_m + w.walk_m + pad)
            || self.m.paths.iter().any(|w| dist_to_way(p, w) <= w.width * 0.5 + pad)
    }
    /// Whether a shrub of radius `r` at `c` fits: open ground all round, clear of everything listed in the module doc.
    fn fits(&self, c: Vec2, r: f32, own: usize) -> bool {
        let m = self.m;
        let ring = octagon(c, r + 0.1);
        let pts = std::iter::once(c).chain(ring.iter().copied());
        for p in pts {
            if m.is_blocked_scan(p) || self.in_object(p, 0.15) || self.near_way(p, 0.2) {
                return false;
            }
        }
        if (c.x - m.spawn.x).hypot(c.y - m.spawn.y) < 2.0 || self.near_fence(c, r + 0.45) {
            return false;
        }
        if m.drainpipes.iter().any(|d| (d.pos.x - c.x).hypot(d.pos.y - c.y) < r + 0.6) {
            return false;
        }
        if self.trunks.iter().any(|(t, tr)| (t.x - c.x).hypot(t.y - c.y) < r + tr + 0.3) {
            return false;
        }
        // Another building this close would be a shared side passage: leave it open.
        m.buildings.iter().enumerate().all(|(k, b)| k == own || sim::map::dist_to_boundary(&b.footprint, c) > r + 1.2)
    }
}

/// Add foundation planting round every house of `m`.
pub fn add_planting(m: &mut MapData, seed: u64) -> PlantingReport {
    let rates = rates(&m.region);
    let mut rng = Rng::new(seed ^ SALT);
    let mut rep = PlantingReport::default();
    let trunks: Vec<(Vec2, f32)> = m
        .trees
        .iter()
        .filter_map(|t| m.props.get(t.prop as usize).map(|p| (p.pos, t.trunk_radius_m)))
        .chain(m.props.iter().filter(|p| p.kind == sim::map::PropKind::Tree).map(|p| (p.pos, 0.3)))
        .collect();
    let mut added: Vec<YardObject> = Vec::new();
    for bi in 0..m.buildings.len() {
        let b = &m.buildings[bi];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) {
            continue;
        }
        let door = door_of(b, &m.roads);
        let poly = b.footprint.clone();
        let n = poly.len();
        let ccw = sim::map::signed_area(&poly) > 0.0;
        let mut planted = 0;
        for i in 0..n {
            let (a, e) = (poly[i], poly[(i + 1) % n]);
            let len = (e.x - a.x).hypot(e.y - a.y);
            if len < 3.5 {
                continue;
            }
            let u = Vec2::new((e.x - a.x) / len, (e.y - a.y) / len);
            let out = if ccw { Vec2::new(u.y, -u.x) } else { Vec2::new(-u.y, u.x) };
            let mid = Vec2::new((a.x + e.x) * 0.5, (a.y + e.y) * 0.5);
            let road_d = |p: Vec2| m.roads.iter().map(|w| dist_to_way(p, w) - w.width * 0.5).fold(f32::INFINITY, f32::min);
            let is_door = door.is_some_and(|d| d.edge == i);
            let faces_street = road_d(Vec2::new(mid.x + out.x * 8.0, mid.y + out.y * 8.0)) < road_d(mid) - 5.0;
            let back = door.is_some_and(|d| d.out.x * out.x + d.out.y * out.y < -0.5);
            let p_keep = if is_door {
                rates.front
            } else if faces_street {
                rates.street_side
            } else if back {
                rates.back
            } else {
                rates.side
            };
            // A wall is planted as a run or not at all, mostly: decide once, then thin.
            if rng.unit_f32() >= p_keep.min(0.95) + 0.05 {
                continue;
            }
            let slots = ((len - 1.2) / SLOT_M).floor().max(1.0) as usize;
            let obs = Obstacles { m, boxes: m.yard_objects.iter().chain(&added).map(|y| sim::map::bbox(&y.outline)).collect(), trunks: trunks.clone() };
            // `Obstacles` looks at `m.yard_objects` only; the ones added round this house are checked here.
            for k in 0..slots {
                let s = (len - (slots - 1) as f32 * SLOT_M) * 0.5 + k as f32 * SLOT_M;
                if let Some(d) = door.filter(|_| is_door) {
                    let ds = (a.x + u.x * s - d.at.x) * u.x + (a.y + u.y * s - d.at.y) * u.y;
                    if ds.abs() < 1.5 {
                        continue;
                    }
                }
                let roll = rng.unit_f32();
                if roll > 0.85 {
                    continue; // gaps, so it looks planted and not stamped
                }
                let flower_box = (is_door || faces_street) && rng.unit_f32() < rates.flower_box;
                let r = 0.4 + 0.22 * rng.unit_f32();
                let c = Vec2::new(a.x + u.x * s + out.x * (OUT_M + (r - 0.5).max(0.0)), a.y + u.y * s + out.y * (OUT_M + (r - 0.5).max(0.0)));
                // The ground beyond must stay open: a side passage keeps its way past.
                let beyond = Vec2::new(a.x + u.x * s + out.x * PASSAGE_M, a.y + u.y * s + out.y * PASSAGE_M);
                if m.is_blocked_scan(beyond) || obs.near_fence(beyond, 0.3) {
                    continue;
                }
                let clash_new = |p: Vec2, pad: f32| added.iter().any(|y| point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < pad);
                if flower_box {
                    let (hl, hw) = (0.7, 0.28);
                    let cb = Vec2::new(a.x + u.x * s + out.x * 0.55, a.y + u.y * s + out.y * 0.55);
                    let corner = |sa: f32, so: f32| Vec2::new(cb.x + u.x * sa + out.x * so, cb.y + u.y * sa + out.y * so);
                    let outline = vec![corner(-hl, -hw), corner(hl, -hw), corner(hl, hw), corner(-hl, hw)];
                    if outline.iter().all(|p| obs.fits(*p, 0.05, bi) && !clash_new(*p, 0.1)) && obs.fits(cb, 0.2, bi) {
                        added.push(YardObject { kind: YardKind::RaisedBed, outline, height_m: 0.3, source: Source::Generated });
                        rep.flower_boxes += 1;
                        planted += 1;
                    }
                    continue;
                }
                if !obs.fits(c, r, bi) || clash_new(c, r + 0.05) {
                    continue;
                }
                let h = 0.55 + 0.5 * rng.unit_f32();
                added.push(YardObject { kind: YardKind::Shrub, outline: octagon(c, r), height_m: h, source: Source::Generated });
                rep.shrubs += 1;
                planted += 1;
            }
        }
        if planted > 0 {
            rep.houses += 1;
        }
    }
    m.yard_objects.extend(added);
    rep
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{Building, Way};

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    fn street() -> MapData {
        let mut m = sim::map::test_map();
        m.buildings.clear();
        m.yard_objects.clear();
        m.fences.clear();
        m.drainpipes.clear();
        m.props.clear();
        m.trees.clear();
        m.openings.clear();
        m.roof_links.clear();
        m.interiors.clear();
        m.stores.clear();
        m.areas.clear();
        m.paths.clear();
        m.alleys.clear();
        m.railways.clear();
        m.region = "na_east".into();
        m.roads = vec![Way { points: vec![Vec2::new(0.0, 10.0), Vec2::new(m.width, 10.0)], width: 8.0, verge_m: 1.5, walk_m: 1.5, walk_sides: sim::map::WalkSides::Both, service: false, unlit: false, lit: false, unpaved: false, deck_m: 0.0 }];
        for k in 0..8 {
            let x = 10.0 + k as f32 * 18.0;
            m.buildings.push(Building::new(BuildingKind::House, rect(x, 22.0, x + 11.0, 32.0), 6.0));
        }
        m.spawn = Vec2::new(5.0, 60.0);
        m
    }

    #[test]
    fn houses_get_shrubs_that_stay_off_doors_ways_and_each_other() {
        let mut m = street();
        let rep = add_planting(&mut m, 7);
        assert!(rep.shrubs >= 12, "{rep:?}");
        assert!(rep.houses >= 6, "{rep:?}");
        let shrubs: Vec<&YardObject> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Shrub).collect();
        for (i, s) in shrubs.iter().enumerate() {
            let c = sim::map::bbox(&s.outline);
            let c = Vec2::new((c.0.x + c.1.x) * 0.5, (c.0.y + c.1.y) * 0.5);
            assert!(!m.buildings.iter().any(|b| point_in_polygon(c, &b.footprint)));
            assert!(m.roads.iter().all(|w| dist_to_way(c, w) > w.width * 0.5 + w.verge_m + w.walk_m));
            for b in &m.buildings {
                if let Some(d) = door_of(b, &m.roads) {
                    assert!(!s.outline.iter().any(|p| d.on_step(*p)), "shrub {i} on a door step");
                    assert!((c.x - d.step_centre().x).hypot(c.y - d.step_centre().y) > 1.0, "shrub {i} in the door's way");
                }
            }
            for t in shrubs.iter().skip(i + 1) {
                assert!(!t.outline.iter().any(|p| point_in_polygon(*p, &s.outline)), "shrubs overlap");
            }
        }
        m.validate().unwrap();
    }

    #[test]
    fn a_shrub_is_solid_to_a_walking_animal() {
        let mut m = street();
        add_planting(&mut m, 7);
        m.build_index();
        let s = m.yard_objects.iter().find(|y| y.kind == YardKind::Shrub).expect("a shrub");
        let (lo, hi) = sim::map::bbox(&s.outline);
        let c = Vec2::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5);
        assert!(sim::map::surface_height(&m, c) >= 0.5, "a shrub rises well above a step");
    }

    #[test]
    fn planting_is_deterministic() {
        let (mut a, mut b) = (street(), street());
        add_planting(&mut a, 3);
        add_planting(&mut b, 3);
        assert_eq!(a.yard_objects, b.yard_objects);
    }
}
