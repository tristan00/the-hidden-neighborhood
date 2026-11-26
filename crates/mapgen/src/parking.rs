//! Parked cars along the streets: a carriageway at least [`PARK_BOTH_M`] wide has a parking lane each side, at least
//! [`PARK_ONE_M`] one; cars are put in those lanes (about one slot in three, never across a driveway or within
//! [`JUNCTION_M`] of a junction). Cars the photo shows on the street are kept and their slots not filled again.

use sim::core::rng::Rng;
use sim::map::{dist_seg, dist_to_way, point_in_polygon, MapData, Source, Vec2, YardKind, YardObject};

/// Carriageways this wide park cars both sides, one side, metres.
pub const PARK_BOTH_M: f32 = 9.5;
pub const PARK_ONE_M: f32 = 7.2;
/// No parking this close to another road's centreline.
pub const JUNCTION_M: f32 = 9.0;
const CAR_LEN_M: f32 = 4.6;
const CAR_W_M: f32 = 1.85;
const SALT: u64 = 0x57EE_7000_0000_0005;

/// Parking lanes and generated parked cars along every road wide enough (see the module doc). Cars already on the
/// road (from a photo) are kept and their slots are not filled again.
pub fn park(m: &mut MapData, seed: u64) {
    let mut rng = Rng::new(seed ^ SALT);
    let roads = m.roads.clone();
    let drives: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| y.outline.clone()).collect();
    let mut cars: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Car).map(|y| y.outline.clone()).collect();
    for (wi, w) in roads.iter().enumerate() {
        let sides: &[f32] = if w.width >= PARK_BOTH_M {
            &[1.0, -1.0]
        } else if w.width >= PARK_ONE_M {
            &[1.0]
        } else {
            &[]
        };
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            if len < CAR_LEN_M + 2.0 {
                continue;
            }
            let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
            let n = Vec2::new(-u.y, u.x);
            for &side in sides {
                let off = w.width * 0.5 - CAR_W_M * 0.5 - 0.25;
                let mut s = 1.0 + CAR_LEN_M * 0.5;
                while s + CAR_LEN_M * 0.5 < len - 1.0 {
                    let c = Vec2::new(seg[0].x + u.x * s + n.x * side * off, seg[0].y + u.y * s + n.y * side * off);
                    s += CAR_LEN_M + 1.4;
                    let take = rng.unit_f32() < 0.35;
                    if !take {
                        continue;
                    }
                    let junction = roads.iter().enumerate().any(|(k, o)| k != wi && dist_to_way(c, o) < JUNCTION_M);
                    let kerb = Vec2::new(c.x + n.x * side * (CAR_W_M * 0.5 + 1.0), c.y + n.y * side * (CAR_W_M * 0.5 + 1.0));
                    let across_drive = drives.iter().any(|d| point_in_polygon(kerb, d) || point_in_polygon(c, d));
                    let taken = cars.iter().any(|o| {
                        let oc = Vec2::new(o.iter().map(|p| p.x).sum::<f32>() / o.len() as f32, o.iter().map(|p| p.y).sum::<f32>() / o.len() as f32);
                        (oc.x - c.x).hypot(oc.y - c.y) < CAR_LEN_M
                    });
                    let inb = |p: Vec2| p.x > 1.0 && p.y > 1.0 && p.x < m.width - 1.0 && p.y < m.height - 1.0;
                    if junction || across_drive || taken || !inb(c) || dist_seg(m.spawn, c, c) < 4.0 {
                        continue;
                    }
                    let hl = CAR_LEN_M * 0.5;
                    let hw = CAR_W_M * 0.5;
                    let at = |a: f32, b: f32| Vec2::new(c.x + u.x * a + n.x * b, c.y + u.y * a + n.y * b);
                    let outline = vec![at(-hl, -hw), at(hl, -hw), at(hl, hw), at(-hl, hw)];
                    if !outline.iter().all(|p| inb(*p)) {
                        continue;
                    }
                    cars.push(outline.clone());
                    m.yard_objects.push(YardObject { kind: YardKind::Car, outline, height_m: YardKind::Car.default_height_m(), source: Source::Generated });
                }
            }
        }
    }
}
