//! The sandbox course: plain `MapData` content that makes the roster's differences visible. Real maps rarely
//! put a 2.3 m roof gap next to a 12 cm hole. Everything sits in an 19 m x 11 m patch at `origin`:
//!
//! ```text
//!  y=10   ======== fence, 1.8 m, 9 cm cap, 12 cm x 20 cm hole at s = 6.0 ========
//!  y=7.4                                           tree (canopy 5.4 m)
//!  y=5    +-----------+  2.3 m  +-----------+
//!         | garage A  |<------->| garage B  |
//!  y=0    +-----pipe--+         +-----------+
//!        x=0         8        10.3         18.3
//! ```

use sim::map::{Building, BuildingKind, Drainpipe, Fence, MapData, Opening, OpeningKind, PipeMaterial, Prop, PropKind, Tree, Vec2};

pub const ROOF_GAP_M: f32 = 2.3;
pub const HOLE_W_CM: f32 = 12.0;
pub const HOLE_H_CM: f32 = 20.0;
/// Where the hole is along the fence, in metres from its west end.
pub const HOLE_S: f32 = 6.0;
pub const FENCE_HEIGHT: f32 = 1.8;
/// Size of the patch the course needs, metres.
pub const EXTENT: (f32, f32) = (19.0, 11.0);

/// Where the parts went, so tests and the sandbox can walk an animal to them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Course {
    pub origin: Vec2,
    pub garage_a: u32,
    pub garage_b: u32,
    pub fence: u32,
    pub pipe: u32,
    pub tree_prop: u32,
}

impl Course {
    /// A point of the course, `(dx, dy)` metres from its south-west corner.
    pub fn at(&self, dx: f32, dy: f32) -> Vec2 {
        Vec2::new(self.origin.x + dx, self.origin.y + dy)
    }
}

fn rect(o: Vec2, x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().map(|&(x, y)| Vec2::new(o.x + x, o.y + y)).collect()
}

/// Add the course to `map` with its south-west corner at `origin`. The caller keeps the whole patch inside
/// the map (`validate` rejects it otherwise).
pub fn add_course(map: &mut MapData, origin: Vec2) -> Course {
    let garage_a = map.buildings.len() as u32;
    map.buildings.push(Building::new(BuildingKind::Garage, rect(origin, 0.0, 0.0, 8.0, 5.0), 3.0));
    let garage_b = garage_a + 1;
    map.buildings.push(Building::new(BuildingKind::Garage, rect(origin, 8.0 + ROOF_GAP_M, 0.0, 16.3 + ROOF_GAP_M, 5.0), 3.0));

    let fence = map.fences.len() as u32;
    map.fences.push(Fence::new(vec![Vec2::new(origin.x + 4.0, origin.y + 10.0), Vec2::new(origin.x + 16.0, origin.y + 10.0)], FENCE_HEIGHT));
    map.openings.push(Opening {
        fence,
        s0: HOLE_S,
        s1: HOLE_S + HOLE_W_CM / 100.0,
        bottom_cm: 0.0,
        top_cm: HOLE_H_CM,
        kind: OpeningKind::Hole,
    });

    let pipe = map.drainpipes.len() as u32;
    map.drainpipes.push(Drainpipe {
        pos: Vec2::new(origin.x + 4.0, origin.y - 0.05),
        building: garage_a,
        top_m: 3.0,
        diameter_cm: 7.0,
        material: PipeMaterial::Pvc,
    });

    let tree_prop = map.props.len() as u32;
    map.props.push(Prop { kind: PropKind::Tree, pos: Vec2::new(origin.x + 14.0, origin.y + 7.4) });
    map.trees.push(Tree { prop: tree_prop, height_m: 9.0, trunk_radius_m: 0.15, crown_radius_m: 3.15, lowest_branch_m: 2.0, palm: false, source: sim::map::Source::Generated, height_measured: false });
    Course { origin, garage_a, garage_b, fence, pipe, tree_prop }
}

/// An empty 60 m x 40 m map with just the course: the cheapest world for movement tests.
pub fn course_map() -> (MapData, Course) {
    let mut m = sim::map::test_map();
    m.buildings.clear();
    m.roads.clear();
    m.paths.clear();
    m.areas.clear();
    m.fences.clear();
    m.props.clear();
    m.width = 60.0;
    m.height = 40.0;
    m.spawn = Vec2::new(2.0, 2.0);
    let c = add_course(&mut m, Vec2::new(10.0, 12.0));
    (m, c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_course_is_valid_and_hashed() {
        let (m, c) = course_map();
        m.validate().unwrap();
        let mut m2 = m.clone();
        m2.openings[0].s1 += 0.02;
        assert_ne!(m.content_hash(), m2.content_hash(), "openings are part of the map hash");
        assert_eq!(c.garage_b, c.garage_a + 1);
        let gap = m.buildings[1].footprint[0].x - m.buildings[0].footprint[1].x;
        assert!((gap - ROOF_GAP_M).abs() < 1e-4);
    }
}
