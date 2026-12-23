use geo::{Contains, MultiPolygon};
use map::gx::{self, P};

pub(super) struct Access<'a> {
    walls: gx::SegIndex,
    bodies: gx::PolyBoxes<'a>,
    half: f64,
    clearance: f64,
}

impl<'a> Access<'a> {
    pub(super) fn new(polys: &'a [MultiPolygon], half: f64, clearance: f64) -> Self {
        let mut walls = gx::SegIndex::new();
        for (i, poly) in polys.iter().enumerate() {
            walls.add_mp(poly, i);
        }
        Self {
            walls,
            bodies: gx::PolyBoxes::from_iter(polys.iter().flat_map(|p| &p.0)),
            half,
            clearance,
        }
    }

    pub(super) fn choose(&self, house: &MultiPolygon, target: P, width: f64) -> Option<(P, P)> {
        let mut best = None;
        let mut cost = f64::INFINITY;
        for edge in house.0.iter().flat_map(|p| p.exterior().0.windows(2)) {
            let (a, b) = (edge[0], edge[1]);
            let length = gx::dist(a, b);
            if length < 0.01 {
                continue;
            }
            let axis = gx::norm(gx::sub(b, a));
            let margin = ((width * 0.5 + 0.22) / length).min(0.5);
            let projected = gx::seg_closest(target, a, b).1.clamp(margin, 1.0 - margin);
            for t in [
                0.5,
                projected,
                margin.max(0.22),
                (1.0 - margin).min(0.78),
                margin,
                1.0 - margin,
            ] {
                let door = gx::lerp(a, b, t);
                let mut out = gx::perp(axis);
                if house.contains(&geo::Point(gx::add(door, gx::mul(out, 0.04)))) {
                    out = gx::mul(out, -1.0);
                }
                let landing = gx::add(door, gx::mul(out, self.clearance));
                let blocked = [-0.5, 0.0, 0.5].into_iter().any(|f| {
                    let start =
                        gx::add(gx::add(door, gx::mul(axis, f * width)), gx::mul(out, 0.03));
                    self.bodies.contains_pt(start)
                        || self.walls.ray(start, out, self.clearance).is_some()
                });
                let outside = self.half > 0.0
                    && [door, landing]
                        .iter()
                        .any(|p| p.x.abs().max(p.y.abs()) >= self.half - 0.25);
                let to_front = gx::sub(target, landing);
                let distance = gx::dist(landing, target);
                let hidden = self
                    .walls
                    .ray(landing, gx::norm(to_front), distance)
                    .is_some();
                let facing = gx::dot(out, gx::norm(gx::sub(target, door)));
                let score = if blocked { 10000.0 } else { 0.0 }
                    + if outside { 1000.0 } else { 0.0 }
                    + if length < width + 0.24 { 200.0 } else { 0.0 }
                    + if hidden { 14.0 } else { 0.0 }
                    + distance
                    - 3.0 * facing
                    + (t - 0.5).abs() * 4.0;
                if score < cost {
                    cost = score;
                    best = Some((door, out));
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(x: f64, y: f64, right: f64, top: f64) -> MultiPolygon {
        map::defs::init(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap(),
        );
        gx::mp(gx::rect_poly(x, y, right, top))
    }

    #[test]
    fn avoids_a_party_wall_even_when_it_is_closest_to_the_street() {
        let row = [rectangle(0., 0., 8., 8.), rectangle(8., 0., 12., 8.)];
        let access = Access::new(&row, 50., 1.525);
        let (door, normal) = access.choose(&row[0], P { x: 13., y: 3. }, 0.95).unwrap();
        assert!(door.x < 8.);
        assert_eq!(normal, P { x: 0., y: -1. });
    }

    #[test]
    fn keeps_a_wide_shop_door_clear_of_a_recessed_wing() {
        let row = [rectangle(0., 0., 10., 8.), rectangle(3., -3., 7., 0.)];
        let access = Access::new(&row, 50., 1.525);
        let (door, normal) = access.choose(&row[0], P { x: 5., y: -10. }, 1.8).unwrap();
        assert_eq!(normal, P { x: 0., y: -1. });
        assert!(door.x < 2.1 || door.x > 7.9);
    }

    #[test]
    fn keeps_a_landing_inside_the_playable_area() {
        let row = [rectangle(-4., 3., 4., 9.)];
        let access = Access::new(&row, 10., 1.525);
        let (door, normal) = access.choose(&row[0], P { x: 0., y: 14. }, 0.95).unwrap();
        assert!(door.y + normal.y * 1.525 < 10.);
    }
}
