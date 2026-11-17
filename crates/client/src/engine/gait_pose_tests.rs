//! Pose tests: foot slide, paws on their surface in every pose, the jump's crouch, flight and squash.

use bevy::prelude::*;
use traverse::{roster, AgeStage, Individual};

use super::anim::LocoState;
use super::gait::*;
use super::gait_tests::*;

/// Longest path any paw drags while it is on the surface (one contact), metres, over a run in `state`; and the
/// stride the cycle had.
fn worst_slide(w: &Individual, state: LocoState, speed: f32, world: Stage, secs: f32) -> (f32, f32) {
    let mut r = Run::new(w);
    let mut prev: Option<([Vec3; 4], [bool; 4])> = None;
    let mut cur = [0.0_f32; 4];
    let mut worst = 0.0_f32;
    let mut contacts = 0;
    let mut stride = 0.0;
    run_state(&mut r, state, speed, world, 1.0, secs, |r, pose| {
        let paws = r.world_paws(pose, world);
        let planted = [0, 1, 2, 3].map(|i| pose.legs[i].planted);
        if let Some((pp, pl)) = prev {
            for i in 0..4 {
                if planted[i] && pl[i] {
                    cur[i] += (paws[i] - pp[i]).length();
                } else {
                    if pl[i] && !planted[i] {
                        worst = worst.max(cur[i]);
                        contacts += 1;
                    }
                    cur[i] = 0.0;
                }
            }
        }
        let kind = match state {
            LocoState::Climb => Kind::Climb,
            LocoState::Balance => Kind::Balance,
            _ => Kind::Ground,
        };
        stride = r.m.gp.cycle(speed, kind).stride;
        prev = Some((paws, planted));
    });
    assert!(contacts >= 6, "{state:?} {speed}: only {contacts} paw contacts in {secs} s");
    (worst, stride)
}

#[test]
fn planted_paws_do_not_slide_at_walk_and_run() {
    for name in ["Biscuit", "Pip", "Ember", "Moss", "Tuck"] {
        let w = named(name);
        let (t, _, _) = make(&w);
        for (state, v) in [(LocoState::Walk, t.walk_ms), (LocoState::Run, t.run_ms)] {
            let (slide, stride) = worst_slide(&w, state, v, Stage::Ground, 6.0);
            println!("{name} {state:?} {v:.2} m/s: worst slide {:.2} cm of a {:.1} cm stride = {:.1} %", slide * 100.0, stride * 100.0, 100.0 * slide / stride);
            assert!(slide < 0.1 * stride, "{name} {state:?}: a paw dragged {slide:.4} m of a {stride:.3} m stride");
        }
    }
}

#[test]
fn planted_paws_do_not_slide_while_climbing_or_balancing() {
    let w = named("Pip");
    let (slide, stride) = worst_slide(&w, LocoState::Climb, 0.5, Stage::Wall(0.2), 6.0);
    assert!(slide < 0.1 * stride, "climb: {slide:.4} of {stride:.3}");
    let (slide, stride) = worst_slide(&w, LocoState::Balance, 0.3, Stage::Plank(0.05), 6.0);
    assert!(slide < 0.1 * stride, "balance: {slide:.4} of {stride:.3}");
}

/// Every pose of every roster individual: paws never inside or below the surface; planted paws within 2 cm of it.
#[test]
fn every_pose_keeps_the_paws_on_their_surface_and_never_inside_it() {
    const TOUCH: f32 = 0.02;
    const EPS: f32 = 0.001;
    let worlds = [Stage::Ground, Stage::Plank(sim::map::FENCE_TOP_HALF_WIDTH), Stage::Wall(0.2), Stage::Pipe(0.1, 0.035), Stage::Pipe(0.12, 0.15)];
    let mut samples = 0;
    for w in roster() {
        for world in worlds {
            for (state, speed) in states_for(world) {
                let mut r = Run::new(&w);
                let name = w.name.clone();
                let (mut down, mut frames) = (0, 0);
                // Ten seconds, so every phase of the cycle is sampled.
                run_state(&mut r, state, speed, world, 1.5, 10.0, |r, pose| {
                    let paws = r.world_paws(pose, world);
                    let at = |p: Vec3| if world.climbing() { p - Vec3::Y * r.travelled } else { p + Vec3::Z * r.travelled };
                    for i in 0..4 {
                        let d = world.sdf(at(paws[i]));
                        assert!(d >= -EPS, "{name} {state:?} on {world:?}: paw {i} is inside the surface by {:.1} mm", -d * 1000.0);
                        if pose.legs[i].planted {
                            assert!(d <= TOUCH, "{name} {state:?} on {world:?}: planted paw {i} is {:.1} cm off the surface", d * 100.0);
                        } else if let Stage::Plank(hw) = world {
                            assert!(at(paws[i]).x.abs() <= hw, "{name} {state:?}: a swing paw left the plank");
                        }
                    }
                    if world.climbing() || matches!(world, Stage::Plank(_)) {
                        down += pose.legs.iter().filter(|l| l.planted).count();
                        frames += 1;
                    }
                    samples += 1;
                });
                if frames > 0 {
                    let avg = down as f32 / frames as f32;
                    assert!(avg >= 0.7, "{} {state:?} on {world:?}: on average only {avg:.2} paws down", w.name);
                }
            }
        }
    }
    println!("{samples} poses sampled");
}

/// The jump's own poses: a crouch with the paws planted, then the air, then the landing squash. Paws stay out of
/// the ground throughout, and the body sinks in the crouch.
#[test]
fn the_jump_crouches_flies_and_squashes_without_the_paws_entering_the_ground() {
    for name in ["Biscuit", "Pip", "Ember", "Moss", "Tuck"] {
        let w = named(name);
        let mut r = Run::new(&w);
        let v0 = r.m.gp.take_off_ms;
        let check = |r: &Run, pose: &Pose, what: &str, ground_root: f32| {
            for (i, p) in pose.paws_root(&r.sk).iter().enumerate() {
                assert!(p.y >= ground_root - 0.001, "{name} {what}: paw {i} at {:.3} below the ground at {ground_root:.3} (root frame)", p.y);
                if (what == "crouch" || what == "squash") && pose.legs[i].planted {
                    assert!(p.y <= 0.02, "{name} {what}: paw {i} is {:.3} m off the ground", p.y);
                }
            }
        };
        for _ in 0..60 {
            r.step(LocoState::Idle, 0.0, Stage::Ground, 0.0, 0.0, 0.0);
        }
        let standing = r.m.last.unwrap().body_pos.y;
        for k in 0..12 {
            let pose = r.step(LocoState::Anticipate, 0.0, Stage::Ground, 0.0, 0.0, (k as f32 / 11.0).min(1.0));
            check(&r, &pose, "crouch", 0.0);
        }
        let low = r.m.last.unwrap();
        assert!(standing - low.body_pos.y > 0.2 * r.m.gp.jump_crouch(), "{name}: the body sank {:.3} m for a {:.3} m crouch", standing - low.body_pos.y, r.m.gp.jump_crouch());
        // Up and over: a ballistic arc under the animal's take-off speed.
        let (mut z, mut vz) = (0.0_f32, v0);
        let mut landed_vz = 0.0;
        loop {
            let pose = r.step(LocoState::Airborne, 1.0, Stage::Ground, vz, 1.0, 0.0);
            check(&r, &pose, "air", -z);
            vz -= 9.81 * DT;
            z += vz * DT;
            landed_vz = vz;
            if z < 0.0 {
                break;
            }
        }
        assert!(landed_vz < -0.8 * v0, "{name}: lands at {landed_vz}");
        let mut deepest = 0.0_f32;
        for _ in 0..60 {
            let pose = r.step(LocoState::Idle, 0.0, Stage::Ground, 0.0, 0.0, 0.0);
            if name == "Ember" && deepest == 0.0 || std::env::var("DBG").is_ok() { println!("sq frame planted {:?} y {:?} pitch {:?} hb {:.3} body_y {:.3}", pose.legs.map(|l| l.planted), pose.paws_root(&r.sk).map(|p| (p.y * 1000.0).round()), r.m.last.map(|l| l.body_rot.to_euler(EulerRot::XYZ).0), pose.hip_height, pose.body_pos.y); }
            check(&r, &pose, "squash", 0.0);
            deepest = deepest.max(standing - pose.body_pos.y);
        }
        assert!(deepest > 0.0, "{name}: no landing squash");
    }
}

/// The squash on landing scales with how fast the animal arrives, and a heavy body goes deeper than a light one.
#[test]
fn landing_squash_follows_impact_speed_and_weight() {
    let squash = |w: &Individual, vi: f32| {
        let mut r = Run::new(w);
        for _ in 0..30 {
            r.step(LocoState::Idle, 0.0, Stage::Ground, 0.0, 0.0, 0.0);
        }
        let standing = r.m.last.unwrap().body_pos.y;
        r.step(LocoState::Airborne, 0.0, Stage::Ground, -vi, 0.0, 0.0);
        let mut drop = 0.0_f32;
        for _ in 0..40 {
            let p = r.step(LocoState::Idle, 0.0, Stage::Ground, 0.0, 0.0, 0.0);
            drop = drop.max(standing - p.body_pos.y);
        }
        drop
    };
    let lean = who("raccoon", AgeStage::Adult, 4, 5, 1.0);
    let fat = who("raccoon", AgeStage::Adult, 8, 5, 1.0);
    assert!(squash(&lean, 3.0) > 1.5 * squash(&lean, 1.5), "twice the impact, deeper squash");
    assert!(squash(&fat, 3.0) > squash(&lean, 3.0), "{:.3} vs {:.3}", squash(&fat, 3.0), squash(&lean, 3.0));
}
