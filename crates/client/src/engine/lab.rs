use std::io::Write;
use std::process::ExitCode;

use bevy::prelude::*;

use super::anim::{LocoIntent, LocoState};
use super::gait::{Gait, GaitParams, IndividualTraits, Input, Motion, Skeleton, Surface};
use crate::models::{self, Build, Pet};

struct Run {
    name: &'static str,
    state: LocoState,
    speed: f32,
    slope: f32,
    cross: f32,
}

struct Subject {
    id: String,
    bcs: u8,
    sk: Skeleton,
    gp: GaitParams,
}

fn subjects() -> Vec<Subject> {
    let mut out = Vec::new();
    for def in models::species_db().species.iter() {
        for bcs in [1, 5, 9] {
            let who = sim::motion::Individual { name: def.id.clone(), species: def.id.clone(), age: sim::motion::AgeStage::Adult, bcs, seed: 1, size: Some(1.0) };
            let Ok(t) = sim::motion::Traits::derive(def, &who) else { continue };
            let Some(sk) = crate::creature::skeleton(&def.id, Build::of(bcs, 0.0)) else { continue };
            out.push(Subject { id: def.id.clone(), bcs, sk: sk.scaled(t.length_m()), gp: GaitParams::from_traits(&t) });
        }
    }
    for pet in Pet::ALL {
        let id = pet.label();
        let Some(sk) = crate::creature::skeleton(id, Build::ADULT) else { continue };
        let long = models::model_size_m(models::ModelKind::Pet(pet), None);
        let dog = long > 0.46;
        let gp = GaitParams { length: long, walk_ms: if dog { 1.3 } else { 0.9 }, run_ms: if dog { 6.0 } else { 4.5 }, heavy: 0.0, power: 1.0, take_off_ms: 3.0, beat: 4.44 * (60.0 * long.powi(3)).powf(-0.16) };
        out.push(Subject { id: id.replace(' ', "_"), bcs: 5, sk: sk.scaled(long), gp });
    }
    out
}

#[derive(Default)]
struct Beats {
    down: Option<f32>,
    up: Option<f32>,
    period: Vec<f32>,
    stance: Vec<f32>,
    ahead: Vec<f32>,
    behind: Vec<f32>,
    pushed: Vec<f32>,
    lands: Vec<f32>,
}

fn stats(v: &[f32]) -> (f32, f32) {
    if v.is_empty() {
        return (f32::NAN, f32::NAN);
    }
    let m = v.iter().sum::<f32>() / v.len() as f32;
    (m, (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt())
}

fn measure(s: &Subject, r: &Run, fps: f32) -> Vec<(&'static str, f32)> {
    let mut m = Motion::new(s.sk, s.gp, 7);
    let dt = 1.0 / fps;
    let (warm, long) = (3.0, if r.speed > 0.0 { 9.0 } else { 23.0 });
    let hip = s.sk.hip_h();
    let height = |p: Vec3| r.slope * -p.z + r.cross * p.x;
    let mut feet: [Beats; 4] = default();
    let (mut pitch, mut roll, mut rise, mut nose, mut head, mut tail, mut flex, mut belly) = (vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
    let (mut inside, mut aloft, mut gap, mut longest, mut frames, mut least) = (0u32, 0u32, 0.0f32, 0.0f32, 0u32, f32::MAX);
    let (mut duty, mut freq) = (0.0, 0.0);
    let (mut sway, mut settle) = (vec![], (f32::MAX, f32::MIN));
    let mut t = 0.0;
    let mut feet_err = 0.0f32;
    while t < warm + long {
        t += dt;
        let vel = Vec3::new(0.0, r.slope * r.speed, -r.speed);
        let at = Vec3::new(0.0, height(Vec3::new(0.0, 0.0, -r.speed * t)), -r.speed * t);
        let ground = |p: Vec3| height(p);
        let pose = m.update(&Input { state: r.state, at, yaw: 0.0, vel: vel * Vec3::new(1.0, 0.0, 1.0), look: 0.0, surface: Surface::Ground, progress: 0.0, water: None, vault: None, dt, t, ground: &ground });
        if t < warm {
            continue;
        }
        if r.speed == 0.0 && !m.resting() {
            continue;
        }
        frames += 1;
        let (body, rot) = pose.body_in_root();
        let (_, bp, br) = rot.to_euler(EulerRot::YXZ);
        pitch.push(bp);
        roll.push(br);
        let mid = body + rot * (0.5 * (s.sk.legs[0].hip + s.sk.legs[2].hip) * Vec3::new(0.0, 1.0, 1.0));
        rise.push(mid.y);
        sway.push(mid.x);
        settle = (settle.0.min(mid.y), settle.1.max(mid.y));
        let hrot = rot * Quat::from_euler(EulerRot::YXZ, pose.head.x, pose.head.y, pose.head.z);
        let chest = body + rot * Vec3::new(0.0, s.sk.trunk[1][1], s.sk.trunk[1][0]);
        let nose_at = body + rot * s.sk.head + hrot * (s.sk.nose - s.sk.head);
        nose.push((nose_at.y - chest.y) / hip);
        head.push(hrot.to_euler(EulerRot::YXZ).1);
        flex.push(pose.spine.y);
        belly.push(m.audit.belly / hip);
        inside += (m.audit.inside > 0) as u32;
        least = least.min(m.audit.reach.iter().copied().fold(f32::MAX, f32::min));
        let (mut up, mut tip) = (-(bp + 0.7 * pose.spine.y), Vec2::ZERO);
        for (k, bend) in pose.tail.iter().enumerate() {
            up += bend.y;
            let d = s.sk.tail[k + 1] - s.sk.tail[k];
            let e = d.y.atan2(d.z) + up;
            tip += d.length() * Vec2::new(e.cos(), e.sin());
        }
        tail.push(tip.y.atan2(tip.x));
        (duty, freq) = (pose.cycle.duty, pose.cycle.freq);
        let mut held = 0;
        for k in 0..4 {
            let leg = &pose.legs[k];
            held += leg.planted as u32;
            let g = &s.sk.legs[k];
            let hip_at = body + rot * (g.hip + leg.root);
            let contact = body + rot * leg.paw;
            if leg.planted {
                feet_err = feet_err.max((contact.y + at.y - height(contact + at)).abs());
            }
            let b = &mut feet[k];
            match (leg.planted, b.down, b.up) {
                (true, None, _) => {
                    if let Some(u) = b.lands.last().copied() {
                        b.period.push(t - pose.beats[k] / pose.cycle.freq - u);
                    }
                    let t = t - pose.beats[k] / pose.cycle.freq;
                    b.lands.push(t);
                    b.down = Some(t);
                    b.ahead.push(hip_at.z - contact.z);
                }
                (false, Some(d), _) => {
                    let t = t - (pose.beats[k] - pose.cycle.duty).max(0.0) / pose.cycle.freq;
                    b.stance.push(t - d);
                    b.down = None;
                    b.up = Some(t);
                    b.behind.push(contact.z - hip_at.z);
                    b.pushed.push(m.audit.reach[k]);
                }
                _ => {}
            }
        }
        if held == 0 {
            aloft += 1;
            gap += dt;
            longest = longest.max(gap);
        } else {
            gap = 0.0;
        }
    }
    let cat = |f: &dyn Fn(&Beats) -> Vec<f32>| feet.iter().flat_map(|b| f(b)).collect::<Vec<f32>>();
    let trim = |v: &[f32]| v.get(1..).unwrap_or(&[]).to_vec();
    let (period, period_sd) = stats(&cat(&|b| trim(&b.period)));
    let (stance, stance_sd) = stats(&cat(&|b| trim(&b.stance)));
    let hind = |f: &dyn Fn(&Beats) -> Vec<f32>| feet[2..].iter().flat_map(|b| f(b)).collect::<Vec<f32>>();
    let deg = |v: &[f32]| v.iter().map(|x| x.to_degrees()).collect::<Vec<f32>>();
    let span = |v: &[f32]| v.iter().copied().fold(f32::MIN, f32::max) - v.iter().copied().fold(f32::MAX, f32::min);
    let order = |k: usize| feet[k].lands.iter().find(|t| **t > warm + 1.0).map_or(f32::NAN, |x| *x);
    let lh = order(2);
    let after = |k: usize| ((feet[k].lands.iter().find(|t| **t >= lh - 0.25 * dt).map_or(f32::NAN, |x| *x) - lh) / period).rem_euclid(1.0);
    vec![
        ("pitch", stats(&deg(&pitch)).0),
        ("pitch_sd", stats(&deg(&pitch)).1),
        ("roll_sd", stats(&deg(&roll)).1),
        ("rise_cm", 100.0 * span(&rise)),
        ("sway_cm", 100.0 * span(&sway)),
        ("period_ms", 1000.0 * period),
        ("period_cv", 100.0 * period_sd / period),
        ("stance_ms", 1000.0 * stance),
        ("stance_cv", 100.0 * stance_sd / stance),
        ("duty", stance / period),
        ("duty_asked", duty),
        ("freq", freq),
        ("stride_l", r.speed * period / s.gp.length),

        ("aloft", 100.0 * aloft as f32 / frames as f32),
        ("longest_ms", 1000.0 * longest),
        ("ahead_l", stats(&hind(&|b| trim(&b.ahead))).0 / s.gp.length),
        ("behind_l", stats(&hind(&|b| trim(&b.behind))).0 / s.gp.length),
        ("push_ext", stats(&hind(&|b| trim(&b.pushed))).0),
        ("min_ext", least),
        ("belly_hip", belly.iter().copied().fold(f32::MAX, f32::min)),
        ("inside", 100.0 * inside as f32 / frames as f32),
        ("nose", stats(&nose).0),
        ("head_sd", stats(&deg(&head)).1),
        ("tail", stats(&deg(&tail)).0),
        ("flex", span(&deg(&flex))),
        ("foot_mm", 1000.0 * feet_err),
        ("lf_after", after(0)),
        ("rh_after", after(3)),
        ("rf_after", after(1)),
    ]
}

pub fn run(out: &std::path::Path) -> ExitCode {
    let mut f = std::io::BufWriter::new(std::fs::File::create(out).expect("--gaitlab file"));
    let mut head = false;
    for s in subjects() {
        let (w, r) = (s.gp.walk_ms, s.gp.run_ms);
        let runs = [
            Run { name: "idle", state: LocoState::Idle, speed: 0.0, slope: 0.0, cross: 0.0 },
            Run { name: "walk", state: LocoState::Walk, speed: w, slope: 0.0, cross: 0.0 },
            Run { name: "trot", state: LocoState::Run, speed: (1.7 * w).min(0.75 * r), slope: 0.0, cross: 0.0 },
            Run { name: "run", state: LocoState::Run, speed: r, slope: 0.0, cross: 0.0 },
            Run { name: "sneak", state: LocoState::Sneak, speed: 0.4 * w, slope: 0.0, cross: 0.0 },
            Run { name: "up", state: LocoState::Walk, speed: w, slope: 0.27, cross: 0.0 },
            Run { name: "down", state: LocoState::Walk, speed: w, slope: -0.27, cross: 0.0 },
            Run { name: "cross", state: LocoState::Walk, speed: w, slope: 0.0, cross: 0.27 },
        ];
        for run in &runs {
            let rates: &[f32] = if s.bcs == 5 && matches!(run.name, "walk" | "run" | "sneak") { &[30.0, 60.0, 75.0, 144.0, 240.0] } else { &[75.0] };
            for fps in rates {
                let m = measure(&s, run, *fps);
                if !head {
                    head = true;
                    writeln!(f, "id,bcs,run,speed,fps,{}", m.iter().map(|x| x.0).collect::<Vec<_>>().join(",")).expect("gaitlab");
                }
                writeln!(f, "{},{},{},{:.3},{fps},{}", s.id, s.bcs, run.name, run.speed, m.iter().map(|x| format!("{:.4}", x.1)).collect::<Vec<_>>().join(",")).expect("gaitlab");
            }
        }
    }
    cost();
    ExitCode::SUCCESS
}

fn cost() {
    let mut map = sim::map::test_map();
    map.build_index();
    let driver = crate::drive::Driver::new(&map, map.spawn, None, "raccoon").expect("a driver");
    let traits = driver.traits().clone();
    let mut app = App::new();
    app.init_resource::<Time>().insert_resource(driver).add_systems(Update, super::gait::drive_gait);
    let world = app.world_mut();
    let start = crate::geom::to_bevy(map.spawn, 0.0);
    world.spawn((Transform::from_translation(start + Vec3::Y), crate::camera::FollowCamera));
    let sk = crate::creature::skeleton("raccoon", Build::ADULT).expect("a raccoon").scaled(traits.length_m());
    let vel = Vec3::NEG_Z * 1.2;
    for k in 0..60 {
        let at = start + Vec3::new((k % 10) as f32 - 5.0, 0.0, (k / 10) as f32 - 3.0);
        let motion = Motion::new(sk, GaitParams::from_traits(&traits), k);
        world.spawn((Transform::from_translation(at), Visibility::Inherited, LocoIntent { state: LocoState::Walk, speed: 1.2, vel, ..default() }, IndividualTraits(traits.clone()), Gait { motion, pose: None, scale: traits.length_m() }));
    }
    const FRAMES: u32 = 300;
    let mut spent = std::time::Duration::ZERO;
    for _ in 0..FRAMES {
        let world = app.world_mut();
        world.resource_mut::<Time>().advance_by(std::time::Duration::from_secs_f32(1.0 / 75.0));
        for mut t in world.query_filtered::<&mut Transform, With<Gait>>().iter_mut(world) {
            t.translation += vel / 75.0;
        }
        let began = std::time::Instant::now();
        app.update();
        spent += began.elapsed();
    }
    println!("gaitlab: 60 moving animals on real ground, 8 with full probes: {:.3} ms a frame", spent.as_secs_f64() * 1000.0 / FRAMES as f64);
}
