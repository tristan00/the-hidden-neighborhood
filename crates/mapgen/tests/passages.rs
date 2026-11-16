//! Sealed courtyards and canal islands: mapgen cuts gates and footbridges so the food and ground of every
//! preset can be reached from the spawn's open ground.

use mapgen::passages::{open_passages, unreachable_food, Patches};
use mapgen::{load_bundled, presets};
use sim::map::{Building, BuildingKind, MapData, Vec2};

#[test]
fn at_most_ten_percent_of_food_is_unreachable_on_every_preset() {
    for p in presets::PRESETS {
        let m = load_bundled(p.name).unwrap();
        let (bad, total) = unreachable_food(&m);
        eprintln!("{}: {bad} of {total} food sources unreachable", p.name);
        assert!(total > 0, "{}: no food at all", p.name);
        assert!(bad * 10 <= total, "{}: {bad} of {total} food sources are walled off from the spawn", p.name);
    }
}

#[test]
fn spawn_is_in_the_largest_patch_after_cutting() {
    for p in presets::PRESETS {
        let mut m = load_bundled(p.name).unwrap();
        m.build_index();
        let patches = Patches::build(&m);
        let (x, y) = (m.spawn.x.floor() as i32, m.spawn.y.floor() as i32);
        assert_eq!(patches.cell(x, y), patches.largest(), "{}", p.name);
    }
}

fn ring_map() -> MapData {
    // A 60 m square: a solid 20 m block with a bin and a tree in a sealed 10 m courtyard in its middle.
    let mut m = sim::map::test_map();
    m.buildings.clear();
    m.areas.clear();
    m.props.clear();
    m.fences.clear();
    m.roads.clear();
    m.paths.clear();
    m.alleys.clear();
    let sq = |x0: f32, y0: f32, x1: f32, y1: f32| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
    // Four sides of the block around a courtyard 100..110.
    for r in [sq(90.0, 90.0, 120.0, 100.0), sq(90.0, 110.0, 120.0, 120.0), sq(90.0, 100.0, 100.0, 110.0), sq(110.0, 100.0, 120.0, 110.0)] {
        m.buildings.push(Building { kind: BuildingKind::Apartments, footprint: r, height: 12.0 });
    }
    m.spawn = Vec2::new(40.0, 40.0);
    m
}

#[test]
fn a_sealed_courtyard_gets_a_gate_and_the_walls_otherwise_stay() {
    let mut m = ring_map();
    m.build_index();
    assert_ne!(Patches::build(&m).cell(105, 105), Patches::build(&m).largest(), "courtyard starts sealed");
    m.props.push(sim::map::Prop { kind: sim::map::PropKind::Bin, pos: Vec2::new(105.0, 105.0) });
    let before = m.buildings.len();
    let rep = open_passages(&mut m);
    assert!(rep.gates >= 1 && rep.left_sealed == 0, "{rep:?}");
    let patches = Patches::build(&m);
    assert_eq!(patches.cell(105, 105), patches.largest(), "the courtyard is reachable now");
    assert!(m.buildings.len() >= before, "walls were cut, not deleted");
    // Most of the ring is still wall.
    assert!(m.is_blocked(Vec2::new(95.0, 95.0)) || m.is_blocked(Vec2::new(115.0, 115.0)));
    // And it is deterministic.
    let mut m2 = ring_map();
    m2.props.push(sim::map::Prop { kind: sim::map::PropKind::Bin, pos: Vec2::new(105.0, 105.0) });
    open_passages(&mut m2);
    assert_eq!(m.content_hash(), m2.content_hash());
}
