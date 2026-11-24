//! The town's rules on a hand-made garden: a person sitting in a chair facing north, pots in front of, beside and
//! behind them, and animals moved by simple straight-line steering (the client uses the full traversal controller).

use super::*;
use crate::map::Vec2;

const SEAT: Vec2 = Vec2 { x: 20.0, y: 20.0 };

fn pot(x: f32, y: f32) -> Thing {
    Thing { kind: ThingKind::Pot, pos: Vec2::new(x, y), facing: Vec2::new(0.0, 1.0), radius_m: 0.18, height_m: 0.3, property: Some(0), seeds: 5, growing: Growing::Nothing, from_prop: None, from_yard: None, look: 0 }
}

/// Things: 0 the chair; 1-3 in front; 4-5 beside; 6-8 behind.
fn garden(acts: Vec<Act>, posture: StartPosture) -> TownPlan {
    let mut things = vec![Thing { kind: ThingKind::GardenChair, pos: SEAT, facing: Vec2::new(0.0, 1.0), radius_m: 0.35, height_m: 0.9, property: Some(0), seeds: 0, growing: Growing::Nothing, from_prop: None, from_yard: None, look: 0 }];
    for (x, y) in [(20.0, 21.6), (19.2, 21.4), (20.8, 21.4), (18.4, 20.0), (21.6, 20.0), (20.0, 18.4), (19.3, 18.5), (20.7, 18.5)] {
        things.push(pot(x, y));
    }
    let mut grid = WalkGrid::open(60.0, 60.0);
    // A fence along the east side with its top at 1.8 m, and a house to the south-west (walls block walking and sight).
    for y in 0..120 {
        grid.set_blocked((100, y), true);
        grid.raise_cover((100, y), 1.8);
    }
    for x in 0..20 {
        for y in 0..12 {
            grid.set_blocked((x, y), true);
            grid.raise_cover((x, y), 6.0);
        }
    }
    TownPlan {
        calendar: Calendar { year: 2026, day_of_year: 130, weekday: 6, start_s: 14 * 3600, season: Season::Spring },
        latitude: 45.0,
        longitude: 0.0,
        daylight: vec![Daylight { sunrise_s: 6 * 3600, sunset_s: 20 * 3600 }],
        properties: vec![Property { lot: None, outline: vec![Vec2::new(5.0, 5.0), Vec2::new(55.0, 5.0), Vec2::new(55.0, 55.0), Vec2::new(5.0, 55.0)], home: 0, front_door: Vec2::new(5.0, 3.0), back_door: None, kerb: Vec2::new(5.0, 1.0), garage: None, driveway: None, things: (0..9).collect(), yard_objects: vec![], front_objects: 0, back_objects: 0, score: 1.0, added: vec![] }],
        things,
        residents: vec![Resident {
            name: "Pat".into(),
            property: 0,
            role: Role::Retiree,
            car: None,
            senses: Senses::adult(),
            height_m: 1.72,
            walk_mps: 1.3,
            run_mps: 4.2,
            look: 1,
            plan: acts,
            start_act: 0,
            start_pos: SEAT,
            start_facing: Vec2::new(0.0, 1.0),
            start_posture: posture,
            start_inside: None,
        }],
        cars: vec![],
        garage_doors: vec![],
        lamps: vec![],
        grid,
        notes: vec![],
    }
}

fn sitting() -> TownPlan {
    let glances = vec![Glance { after_s: 5.0, yaw_deg: 55.0, hold_s: 2.0 }, Glance { after_s: 12.0, yaw_deg: -55.0, hold_s: 2.0 }];
    garden(vec![Act { at_s: 0, kind: ActKind::Sit { seat: 0, glances }, why: "reading in the garden".into() }], StartPosture::Sitting { seat: 0 })
}

/// An animal steered in straight lines (squirrel-sized).
#[derive(Clone, Copy)]
struct Body {
    id: u8,
    pos: Vec2,
    z: f32,
    motion: Motion,
}

impl Body {
    fn critter(&self) -> Critter {
        Critter { id: self.id, pos: self.pos, z_ground: self.z, length_m: 0.26, height_m: 0.16, motion: self.motion }
    }
    /// Step toward `to` at `v` m/s; true once there.
    fn go(&mut self, to: Vec2, v: f32, motion: Motion) -> bool {
        let (dx, dy) = (to.x - self.pos.x, to.y - self.pos.y);
        let d = dx.hypot(dy);
        let s = v * DT;
        if d <= s {
            self.pos = to;
            self.motion = Motion::Still;
            true
        } else {
            self.pos = Vec2::new(self.pos.x + dx / d * s, self.pos.y + dy / d * s);
            self.motion = motion;
            false
        }
    }
}

fn spotted(t: &Town, critter: u8) -> bool {
    t.journal.iter().any(|(_, e)| matches!(e, TownEvent::Spotted { critter: c, .. } if *c == critter))
}

fn caught(t: &Town, critter: u8) -> bool {
    t.journal.iter().any(|(_, e)| matches!(e, TownEvent::Caught { critter: c, .. } if *c == critter))
}

/// Walk `b` along `route` (sneaking), then eat each pot in `pots`, then leave by `out`; returns the town.
fn raid(plan: TownPlan, start: Vec2, route: &[Vec2], pots: &[(u32, Vec2)], motion: Motion, v: f32) -> (Town, u32) {
    let mut t = Town::new(plan);
    let mut b = Body { id: 0, pos: start, z: 0.0, motion: Motion::Still };
    let mut eaten = 0;
    for &w in route {
        while !b.go(w, v, motion) {
            t.step(&[b.critter()], &[]);
            if caught(&t, 0) {
                return (t, eaten);
            }
        }
    }
    for &(thing, at) in pots {
        while !b.go(at, v, motion) {
            t.step(&[b.critter()], &[]);
        }
        t.step(&[b.critter()], &[TownCommand::Eat { critter: 0, thing }]);
        for _ in 0..(20 * 5) {
            t.step(&[b.critter()], &[]);
            if caught(&t, 0) {
                return (t, eaten);
            }
            if t.eating(0).is_none() {
                break;
            }
        }
        eaten += 5 - t.things[thing as usize].seeds as u32;
    }
    (t, eaten)
}

#[test]
fn sneaking_up_behind_and_eating_the_pots_behind_goes_unseen() {
    let route = [Vec2::new(20.0, 14.0), Vec2::new(20.0, 17.6)];
    let pots = [(6, Vec2::new(20.0, 17.75)), (7, Vec2::new(19.2, 17.9)), (8, Vec2::new(20.8, 17.9))];
    let (t, eaten) = raid(sitting(), Vec2::new(22.0, 13.0), &route, &pots, Motion::Sneak, 0.8);
    assert!(!spotted(&t, 0), "spotted: {:?}", t.journal);
    assert_eq!(eaten, 15, "every seed behind them eaten");
    assert!(t.residents[0].awareness[0] < NOTICE, "awareness {}", t.residents[0].awareness[0]);
    assert!(matches!(t.residents[0].posture, Posture::Sitting { .. }));
}

#[test]
fn eating_the_pots_in_front_gets_the_animal_seen_chased_and_caught() {
    // In from the north-east, round to the front pots, then sitting there eating.
    let route = [Vec2::new(26.0, 27.0), Vec2::new(20.2, 22.0)];
    let pots = [(1, Vec2::new(20.0, 21.95))];
    let (t, _) = raid(sitting(), Vec2::new(30.0, 34.0), &route, &pots, Motion::Sneak, 0.8);
    assert!(spotted(&t, 0), "never spotted: {:?}", t.journal);
    assert!(t.journal.iter().any(|(_, e)| matches!(e, TownEvent::ChaseStarted { critter: 0, .. })));
    assert!(caught(&t, 0), "not caught: {:?}", t.journal);
}

#[test]
fn a_walk_through_the_far_periphery_is_noticed_but_not_a_still_animal() {
    let mut t = Town::new(sitting());
    // Due east, 6 m off: 90 degrees, the far periphery, which sees only movement.
    let mut b = Body { id: 0, pos: Vec2::new(26.0, 20.0), z: 0.0, motion: Motion::Still };
    for _ in 0..60 {
        t.step(&[b.critter()], &[]);
    }
    assert!(t.residents[0].awareness[0] == 0.0, "a still animal in the far periphery is not seen");
    // Long enough to outlast the glance away at 5-7 s.
    for _ in 0..200 {
        let to = Vec2::new(b.pos.x, b.pos.y + 1.0);
        b.go(to, 1.0, Motion::Walk);
        t.step(&[b.critter()], &[]);
    }
    assert!(t.journal.iter().any(|(_, e)| matches!(e, TownEvent::Noticed { .. })), "walking in the periphery is noticed");
}

#[test]
fn the_fence_hides_what_is_behind_it() {
    let mut t = Town::new(sitting());
    // East of the fence at x = 50 m, right in front of them.
    let b = Body { id: 0, pos: Vec2::new(52.0, 40.0), z: 0.0, motion: Motion::Run };
    let open = Body { id: 1, pos: Vec2::new(30.0, 40.0), z: 0.0, motion: Motion::Run };
    for _ in 0..10 {
        t.step(&[b.critter(), open.critter()], &[]);
    }
    assert_eq!(t.residents[0].awareness[0], 0.0, "behind the fence");
    assert!(t.residents[0].awareness[1] > 0.0, "in the open");
}

#[test]
fn a_pot_knocked_over_is_heard_and_investigated() {
    let mut t = Town::new(sitting());
    let b = Body { id: 0, pos: Vec2::new(20.0, 17.9), z: 0.0, motion: Motion::Still };
    t.step(&[b.critter()], &[TownCommand::Knock { critter: 0, thing: 6 }]);
    t.step(&[b.critter()], &[]);
    assert!(t.things[6].knocked);
    assert!(t.journal.iter().any(|(_, e)| matches!(e, TownEvent::Investigating { .. })), "{:?}", t.journal);
}

#[test]
fn eating_from_too_far_is_refused_with_the_reason() {
    let mut t = Town::new(sitting());
    let b = Body { id: 0, pos: Vec2::new(10.0, 40.0), z: 0.0, motion: Motion::Still };
    t.step(&[b.critter()], &[TownCommand::Eat { critter: 0, thing: 1 }]);
    assert!(t.journal.iter().any(|(_, e)| matches!(e, TownEvent::Refused { critter: 0, .. })));
    assert_eq!(t.eating(0), None);
}

#[test]
fn a_decoy_draws_the_sitter_off_and_the_player_eats_the_front_pots_unseen() {
    let mut t = Town::new(sitting());
    t.add_mate(1);
    let mut me = Body { id: 0, pos: Vec2::new(26.0, 14.0), z: 0.0, motion: Motion::Still };
    let mut mate = Body { id: 1, pos: Vec2::new(27.0, 13.0), z: 0.0, motion: Motion::Still };
    let lure = Vec2::new(24.0, 26.0);
    let flee = Vec2::new(40.0, 40.0);
    let mut orders = vec![TownCommand::Order { mate: 1, order: Order::Decoy { lure_at: lure, flee_to: flee } }];
    let mut stage = 0;
    let mut eat_left = vec![(1u32, Vec2::new(20.0, 21.95)), (2, Vec2::new(19.2, 21.75)), (3, Vec2::new(20.8, 21.75))];
    let mut ticks = 0;
    while ticks < 20 * 90 {
        ticks += 1;
        // The squad member's body follows its goal (it climbs onto something 2 m up at the flee point).
        if let Some(g) = t.mate_goal(1) {
            if g.still {
                mate.motion = Motion::Still;
            } else {
                mate.go(g.to, if g.run { 5.0 } else { 1.0 }, if g.run { Motion::Run } else { Motion::Walk });
            }
            mate.z = if (mate.pos.x - flee.x).hypot(mate.pos.y - flee.y) < 0.7 { 2.0 } else { 0.0 };
        }
        let mut cmds = std::mem::take(&mut orders);
        match stage {
            // Wait out of sight until the sitter is chasing the decoy.
            0 => {
                me.motion = Motion::Still;
                if t.chased_by(1).is_some() {
                    stage = 1;
                }
            }
            // Round the west side to the front pots and eat them.
            1 => {
                if let Some(&(thing, at)) = eat_left.first() {
                    let to = if me.pos.y < 19.0 { Vec2::new(17.5, 20.0) } else { at };
                    if me.go(to, 4.0, Motion::Run) && to.x == at.x && to.y == at.y {
                        cmds.push(TownCommand::Eat { critter: 0, thing });
                        stage = 2;
                    }
                } else {
                    stage = 3;
                }
            }
            2 => {
                me.motion = Motion::Still;
                if t.eating(0).is_none() {
                    eat_left.remove(0);
                    stage = 1;
                }
            }
            // Away the way it came.
            _ => {
                if me.go(Vec2::new(17.5, 12.5), 4.5, Motion::Run) {
                    break;
                }
            }
        }
        t.step(&[me.critter(), mate.critter()], &cmds);
        assert!(!caught(&t, 1), "the decoy was caught: {:?}", t.journal);
    }
    assert!(t.journal.iter().any(|(_, e)| matches!(e, TownEvent::ChaseStarted { critter: 1, .. })), "the decoy drew a chase");
    assert!(!spotted(&t, 0), "the player was seen: {:?}", t.journal.iter().filter(|(_, e)| !matches!(e, TownEvent::AteSeed { .. })).collect::<Vec<_>>());
    assert!(eat_left.is_empty(), "front pots left: {eat_left:?}");
    assert_eq!(t.things[1].seeds + t.things[2].seeds + t.things[3].seeds, 0);
}

#[test]
fn walks_and_drives_follow_the_plan_and_garages_open() {
    let mut plan = garden(vec![], StartPosture::Standing);
    plan.garage_doors.push(GarageDoor { building: 0, a: Vec2::new(30.0, 10.0), b: Vec2::new(33.0, 10.0), height_m: 2.1, open_s: 2.0 });
    let park = Parking::Garage { door: 0, pos: Vec2::new(31.5, 7.0), heading: Vec2::new(0.0, 1.0) };
    plan.cars.push(Car { property: 0, parking: park, length_m: 4.5, width_m: 1.8, look: 3, from_yard: None });
    plan.residents[0].car = Some(0);
    plan.residents[0].start_pos = Vec2::new(25.0, 12.0);
    plan.residents[0].plan = vec![
        Act { at_s: 0, kind: ActKind::Walk { path: vec![Vec2::new(30.0, 12.0)], inside: None }, why: "to the garage".into() },
        Act { at_s: 0, kind: ActKind::OpenGarage { door: 0 }, why: "".into() },
        Act { at_s: 0, kind: ActKind::EnterCar { car: 0 }, why: "".into() },
        Act { at_s: 0, kind: ActKind::Drive { car: 0, route: vec![RoutePoint { p: Vec2::new(31.5, 14.0), v_max: 2.0 }, RoutePoint { p: Vec2::new(31.5, 59.0), v_max: 9.0 }], end: DriveEnd::Away }, why: "off to work".into() },
        Act { at_s: 3600, kind: ActKind::Away, why: "at work".into() },
    ];
    let mut t = Town::new(plan);
    for _ in 0..20 * 60 {
        t.step(&[], &[]);
    }
    let ev = |f: fn(&TownEvent) -> bool| t.journal.iter().any(|(_, e)| f(e));
    assert!(ev(|e| matches!(e, TownEvent::GarageOpened { .. })));
    assert!(ev(|e| matches!(e, TownEvent::CarLeft { .. })));
    assert_eq!(t.residents[0].posture, Posture::Away);
    assert!(t.car_shown(0).is_none());
}

#[test]
fn the_path_finder_goes_round_the_fence() {
    let g = sitting().grid;
    // Across the fence at x = 50 m: no way round inside the grid (it runs the whole height).
    assert!(g.find_path(Vec2::new(45.0, 30.0), Vec2::new(55.0, 30.0), 10.0, 50_000).is_none());
    let p = g.find_path(Vec2::new(5.0, 8.0), Vec2::new(12.0, 3.0), 10.0, 50_000).expect("round the house");
    assert!(p.iter().all(|q| g.walkable(*q)));
    assert!(p.len() >= 2, "it bends round the house: {p:?}");
}

#[test]
fn light_falls_at_night_and_lamps_light_their_pools() {
    let dl = Daylight { sunrise_s: 6 * 3600, sunset_s: 20 * 3600 };
    let lamp = [Vec2::new(0.0, 0.0)];
    assert_eq!(senses::light_at(dl, 12 * 3600, &lamp, Vec2::new(50.0, 0.0)), 1.0);
    let dark = senses::light_at(dl, 23 * 3600, &lamp, Vec2::new(50.0, 0.0));
    let lit = senses::light_at(dl, 23 * 3600, &lamp, Vec2::new(1.0, 0.0));
    assert!(dark < 0.2 && lit > dark + 0.3, "{dark} {lit}");
}

#[test]
fn a_caught_animal_is_not_caught_again_and_again() {
    let mut t = Town::new(sitting());
    let b = Body { id: 0, pos: Vec2::new(20.0, 21.95), z: 0.0, motion: Motion::Walk };
    for _ in 0..20 * 25 {
        t.step(&[b.critter()], &[]);
    }
    let n = t.journal.iter().filter(|(_, e)| matches!(e, TownEvent::Caught { .. })).count();
    assert_eq!(n, 1, "{:?}", t.journal);
}
