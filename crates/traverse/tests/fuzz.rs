//! Seeded fuzz: every roster individual takes 10 000 random steps on each of two bundled city presets (with the
//! sandbox course placed beside the spawn). After every step the body must be on or above its surface and
//! not inside a wall.

mod common;

use common::traits_of;
use sim::map::{surface_height, MapData, Vec2};
use sim::Rng;
use traverse::course::{add_course, EXTENT};
use traverse::{roster, step_body, Body, Intent, Mode, World3D};

const STEPS: usize = 10_000;
const EPISODES: usize = 3;
const EPS: f32 = 1e-3;

fn preset(name: &str) -> (MapData, Vec2) {
    let mut m = mapgen::load_bundled(name).unwrap_or_else(|e| panic!("{name}: {e}"));
    let c = Vec2::new((m.spawn.x + 5.0).min(m.width - EXTENT.0 - 1.0), (m.spawn.y + 5.0).min(m.height - EXTENT.1 - 1.0));
    add_course(&mut m, c);
    m.validate().unwrap_or_else(|e| panic!("{name} with the course: {e:?}"));
    (m, c)
}

/// A random intent from `rng`; direction held for a while so the walks go somewhere.
struct Walker {
    rng: Rng,
    dir: Vec2,
    hold: u32,
}

impl Walker {
    fn next(&mut self) -> (Intent, f32) {
        if self.hold == 0 {
            self.hold = 10 + self.rng.below(40);
            let a = self.rng.unit_f32() * std::f32::consts::TAU;
            self.dir = if self.rng.below(100) < 15 { Vec2::new(0.0, 0.0) } else { Vec2::new(a.cos(), a.sin()) };
        }
        self.hold -= 1;
        let intent = Intent {
            dir: self.dir,
            run: self.rng.below(100) < 50,
            sneak: self.rng.below(100) < 10,
            jump: self.rng.below(100) < 4,
            climb: self.rng.below(100) < 6,
        };
        (intent, 0.01 + 0.09 * self.rng.unit_f32())
    }
}

fn assert_valid(w: &World3D, b: &Body, who: &str, step: usize) {
    let p = b.pos;
    assert!(p.is_finite(), "{who} step {step}: {p:?}");
    let surface = surface_height(w.map(), p.xy());
    let in_cut = w.opening_at(p.xy()).is_some();
    assert!(p.z >= surface - EPS || in_cut, "{who} step {step}: below its surface at {p:?} (surface {surface}, {:?})", b.mode);
    assert!(!w.inside_wall(p), "{who} step {step}: inside a wall at {p:?} ({:?})", b.mode);
}

#[derive(Default, Debug)]
struct Seen {
    airborne: usize,
    climbing: usize,
    high: usize,
}

fn fuzz(name: &str, seed: u64, seen: &mut Seen) {
    let (map, course_at) = preset(name);
    let w = World3D::build(&map);
    for (k, who) in roster().iter().enumerate() {
        let t = traits_of(&who.name);
        let mut walker = Walker { rng: Rng::new(seed ^ (k as u64 + 1) * 0x9E37_79B9), dir: Vec2::new(0.0, 0.0), hold: 0 };
        let starts = [Vec2::new(course_at.x + 6.0, course_at.y + 9.0), map.spawn, Vec2::new(course_at.x + 4.0, course_at.y - 0.3)];
        let mut step = 0;
        for e in 0..EPISODES {
            let mut b = Body::new(&w, &t, starts[e]).unwrap_or_else(|er| panic!("{} start {e}: {er}", who.name));
            assert_valid(&w, &b, &who.name, step);
            let n = if e == EPISODES - 1 { STEPS - 2 * (STEPS / EPISODES) } else { STEPS / EPISODES };
            for _ in 0..n {
                let (intent, dt) = walker.next();
                let before = b;
                let rep = step_body(&w, &t, &mut b, &intent, dt).unwrap_or_else(|er| panic!("{}: {er}", who.name));
                step += 1;
                // Walking never teleports: on the ground a step changes height by at most a step-up per sub-step.
                if before.on_ground() && b.on_ground() && !rep.landed && !rep.mantled {
                    let allowed = t.step_up_m() * (1.0 + rep.moved_m / traverse::body::SUB_M);
                    assert!((b.pos.z - before.pos.z).abs() <= allowed + EPS, "{} step {step}: jumped {} m on foot", who.name, b.pos.z - before.pos.z);
                }
                assert_valid(&w, &b, &who.name, step);
                match b.mode {
                    Mode::Airborne { .. } => seen.airborne += 1,
                    Mode::Climbing { .. } => seen.climbing += 1,
                    _ => {}
                }
                seen.high += (b.pos.z > 2.0) as usize;
            }
        }
        assert_eq!(step, STEPS);
    }
}

#[test]
fn nobody_is_below_a_surface_or_inside_a_wall_on_two_presets() {
    let mut seen = Seen::default();
    fuzz("london-hackney", 0xC0FFEE, &mut seen);
    fuzz("newyork-parkslope", 0xBADCAFE, &mut seen);
    eprintln!("coverage: {seen:?}");
    // The walks must actually have jumped, climbed and got up high, or the check proves little.
    assert!(seen.airborne > 100 && seen.climbing > 10 && seen.high > 100, "{seen:?}");
}

#[test]
fn the_fuzz_is_deterministic() {
    let (map, c) = preset("london-hackney");
    let w = World3D::build(&map);
    let t = traits_of("Pip");
    let end = |seed: u64| {
        let mut walker = Walker { rng: Rng::new(seed), dir: Vec2::new(0.0, 0.0), hold: 0 };
        let mut b = Body::new(&w, &t, Vec2::new(c.x + 6.0, c.y + 9.0)).unwrap();
        for _ in 0..2000 {
            let (i, dt) = walker.next();
            step_body(&w, &t, &mut b, &i, dt).unwrap();
        }
        b
    };
    assert_eq!(end(7), end(7));
    assert_ne!(end(7), end(8));
}
