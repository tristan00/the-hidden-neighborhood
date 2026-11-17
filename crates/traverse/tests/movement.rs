//! The design's worked examples as movement: a young squirrel crosses the roof gap and squeezes the fence
//! hole; a fat raccoon does neither; both run along a fence top. Also climbing, hop-ups and error cases.

mod common;

use common::*;
use sim::map::Vec2;
use traverse::course::{course_map, Course, FENCE_HEIGHT};
use traverse::world::{point_in_polygon, World3D};
use traverse::{step_body, Body, Intent, Mode, Reason, Traits};

fn setup() -> (World3D, Course) {
    let (m, c) = course_map();
    m.validate().expect("course map is valid");
    (World3D::build(&m), c)
}

fn on_roof_b(w: &World3D, c: &Course, b: &Body) -> bool {
    point_in_polygon(b.pos.xy(), &w.map().buildings[c.garage_b as usize].footprint) && b.pos.z > 3.0
}

/// Run along garage A's ridge to its east edge and jump the gap towards garage B.
fn jump_the_gap(w: &World3D, c: &Course, t: &Traits, judged_possible: bool) -> Body {
    let mut b = Body::new(w, t, c.at(1.0, 2.5)).expect("start on roof A");
    assert!(b.pos.z > 3.0, "starts on the roof: {}", b.pos.z);
    let edge = c.at(8.0, 0.0).x;
    let mut n = 0;
    while b.pos.x < edge - 0.1 {
        step_body(w, t, &mut b, &run((1.0, 0.0)), 0.02).unwrap();
        n += 1;
        assert!(n < 2000, "never reached the edge");
    }
    assert!(b.on_ground() && b.pos.z > 3.0, "still on the roof at the edge");
    let jump = Intent { jump: true, ..run((1.0, 0.0)) };
    let rep = step_body(w, t, &mut b, &jump, 0.02).unwrap();
    let (_, verdict) = rep.verdict.expect("the jump is judged against the roof link");
    assert_eq!(verdict.allowed(), judged_possible, "{verdict:?}");
    for _ in 0..400 {
        if b.on_ground() {
            break;
        }
        step_body(w, t, &mut b, &run((1.0, 0.0)), 0.02).unwrap();
    }
    settle(w, t, &mut b);
    b
}

#[test]
fn young_squirrel_crosses_the_roof_gap_and_the_fat_raccoon_cannot() {
    let (w, c) = setup();
    let pip = traits_of("Pip");
    let b = jump_the_gap(&w, &c, &pip, true);
    assert!(on_roof_b(&w, &c, &b), "Pip lands on garage B's roof: {:?}", b.pos);

    let biscuit = traits_of("Biscuit");
    let b = jump_the_gap(&w, &c, &biscuit, false);
    assert!(!on_roof_b(&w, &c, &b), "Biscuit does not reach it: {:?}", b.pos);
    assert!(b.pos.z < 1.0, "he fell to the ground in the alley: {:?}", b.pos);
}

fn through_the_hole(who: &str) -> (f32, bool, Option<Reason>) {
    let (w, c) = setup();
    let t = traits_of(who);
    // The hole is 12 cm wide from 6.00 m along the fence; its middle is at 6.06 m, the fence starts at x = 4.
    let mut b = Body::new(&w, &t, c.at(4.0 + 6.06, 9.0)).unwrap();
    let mut why = None;
    let mut squeezed = false;
    for _ in 0..200 {
        let r = step_body(&w, &t, &mut b, &walk((0.0, 1.0)), 0.05).unwrap();
        why = why.or(r.blocked_by);
        squeezed |= r.squeezing;
        assert!(b.pos.z >= 0.0);
    }
    (b.pos.y - c.at(0.0, 10.0).y, squeezed, why)
}

#[test]
fn young_squirrel_squeezes_the_fence_hole_and_the_fat_raccoon_cannot() {
    let (past, squeezed, _) = through_the_hole("Pip");
    assert!(past > 1.0, "Pip is through, {past} m past the fence");
    assert!(squeezed, "the report says it squeezed");
    let (past, squeezed, why) = through_the_hole("Biscuit");
    assert!(past < 0.0, "Biscuit stays south of the fence: {past}");
    assert!(!squeezed);
    assert_eq!(why, Some(Reason::TooWide));
    // A rat and a hedgehog-sized hole: the lean ones fit, the fox does not (13.8 cm needed).
    assert!(through_the_hole("Tuck").0 > 1.0);
    assert!(through_the_hole("Ember").0 < 0.0);
}

#[test]
fn both_run_along_a_fence_top() {
    for who in ["Pip", "Biscuit"] {
        let (w, c) = setup();
        let t = traits_of(who);
        // Beside the fence, 15 cm south of it, then climb its side.
        let start = c.at(6.0, 9.85);
        let mut b = Body::new(&w, &t, start).unwrap();
        let rep = step_body(&w, &t, &mut b, &Intent { climb: true, ..Intent::default() }, 0.02).unwrap();
        assert!(matches!(b.mode, Mode::Climbing { .. }), "{who} starts to climb: {rep:?}");
        for _ in 0..200 {
            step_body(&w, &t, &mut b, &Intent::default(), 0.02).unwrap();
        }
        assert!(b.on_ground(), "{who} reached the top: {:?}", b.mode);
        assert_eq!(b.pos.z, FENCE_HEIGHT, "{who} stands on the fence top");
        let x0 = b.pos.x;
        // 1.5 s along the fence, over the hole (which only cuts the foot of the fence).
        for _ in 0..75 {
            step_body(&w, &t, &mut b, &run((1.0, 0.0)), 0.02).unwrap();
            assert_eq!(b.pos.z, FENCE_HEIGHT, "{who} stays on top");
        }
        assert!(b.pos.x - x0 > 6.0, "{who} ran {} m along the top", b.pos.x - x0);
        assert!((b.pos.y - c.at(0.0, 10.0).y).abs() < 0.06, "{who} stays on the rail");
    }
}

#[test]
fn drainpipe_takes_the_squirrel_to_the_roof_but_not_the_raccoon() {
    let (w, c) = setup();
    let climb = Intent { climb: true, ..Intent::default() };
    let at_pipe = c.at(4.0, -0.3);
    let pip = traits_of("Pip");
    let mut b = Body::new(&w, &pip, at_pipe).unwrap();
    step_body(&w, &pip, &mut b, &climb, 0.02).unwrap();
    for _ in 0..400 {
        step_body(&w, &pip, &mut b, &Intent::default(), 0.02).unwrap();
    }
    assert!(point_in_polygon(b.pos.xy(), &w.map().buildings[c.garage_a as usize].footprint) && b.pos.z > 3.0, "{:?}", b.pos);

    let biscuit = traits_of("Biscuit");
    let mut b = Body::new(&w, &biscuit, at_pipe).unwrap();
    let rep = step_body(&w, &biscuit, &mut b, &climb, 0.02).unwrap();
    assert_eq!(rep.blocked_by, Some(Reason::TooHeavy));
    assert!(b.on_ground());
}

#[test]
fn trunk_climb_reaches_the_canopy_and_falling_off_is_a_drop() {
    let (w, c) = setup();
    let t = traits_of("Biscuit");
    let tree = w.map().props[c.tree_prop as usize].pos;
    let mut b = Body::new(&w, &t, Vec2::new(tree.x, tree.y - 0.4)).unwrap();
    step_body(&w, &t, &mut b, &Intent { climb: true, ..Intent::default() }, 0.02).unwrap();
    for _ in 0..600 {
        step_body(&w, &t, &mut b, &Intent::default(), 0.02).unwrap();
    }
    assert!((b.pos.z - 0.6 * 9.0).abs() < 1e-4, "on the canopy: {:?}", b.pos);
    // Walk off the edge of the crown: a fall to the ground.
    for _ in 0..400 {
        step_body(&w, &t, &mut b, &walk((0.0, -1.0)), 0.02).unwrap();
    }
    settle(&w, &t, &mut b);
    assert!(b.pos.z < 0.5, "back on the ground: {:?}", b.pos);
}

#[test]
fn hop_up_is_limited_by_the_body() {
    let (w, c) = setup();
    // A fence 0.9 m high: the squirrel hops up (1.1 m + paws), the raccoon cannot (0.79 m).
    let mut m = w.map().clone();
    m.fences.push(sim::map::Fence::new(vec![Vec2::new(40.0, 5.0), Vec2::new(50.0, 5.0)], 0.9));
    let w = World3D::build(&m);
    let _ = c;
    let hop = |who: &str| {
        let t = traits_of(who);
        let mut b = Body::new(&w, &t, Vec2::new(45.0, 4.9)).unwrap();
        b.heading = std::f32::consts::FRAC_PI_2;
        step_body(&w, &t, &mut b, &Intent { jump: true, ..Intent::default() }, 0.02).unwrap();
        for _ in 0..200 {
            step_body(&w, &t, &mut b, &Intent::default(), 0.02).unwrap();
        }
        b.pos.z
    };
    assert!((hop("Pip") - 0.9).abs() < 1e-4, "Pip is on top");
    assert!(hop("Biscuit") < 0.1, "Biscuit is not");
}

#[test]
fn bad_input_is_an_error_not_a_silent_move() {
    let (w, c) = setup();
    let t = traits_of("Pip");
    let mut b = Body::new(&w, &t, c.at(1.0, 2.5)).unwrap();
    let before = b;
    for dt in [0.0, -0.1, f32::NAN, 5.0] {
        assert!(step_body(&w, &t, &mut b, &Intent::default(), dt).is_err(), "dt {dt}");
    }
    let nan = Intent { dir: Vec2::new(f32::NAN, 0.0), ..Intent::default() };
    assert!(step_body(&w, &t, &mut b, &nan, 0.02).is_err());
    assert_eq!(b, before, "a rejected step changes nothing");
    assert!(Body::new(&w, &t, Vec2::new(-5.0, 0.0)).is_err(), "off the map");
    assert!(Body::new(&w, &t, Vec2::new(f32::NAN, 0.0)).is_err());
}
