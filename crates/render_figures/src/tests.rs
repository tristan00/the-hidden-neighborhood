//! Tests of the crate (compiled for tests only; the attribute below marks where the rules scanner
//! stops reading).
#[cfg(test)]
use super::*;
use crate::defs::{kinds, poses};
use crate::math::{len, sub};

fn init() {
    map::defs::init(&map::defs::test_root());
}

fn mild() -> Weather {
    Weather { air_c: 15.0, rain: false }
}

fn motion(kind: &str, seed: u64) -> Motion {
    Motion { kind: kind.into(), seed, age_years: 35.0, gait: "walk".into(), mode: "ground".into(), ..Default::default() }
}

fn flat(_: [f64; 2]) -> f64 {
    0.0
}

#[test]
fn every_kind_builds_finite_and_within_budget_at_every_level() {
    init();
    for kind in kinds().kind.keys() {
        for lv in &crate::defs::motion().lod {
            let f = Figure::new(&motion(kind, 7).spec(), &mild(), lv).unwrap();
            assert!(f.triangles() > 0, "{kind}");
            // the old client's creature budget was 28k triangles near; keep every figure under it
            assert!(f.triangles() < 28_000, "{kind}: {} triangles at {:?}", f.triangles(), lv.distance);
            for p in &f.pieces {
                for (i, w) in p.weights.iter().enumerate() {
                    let s: f32 = w.iter().sum();
                    assert!((s - 1.0).abs() < 1e-5, "{kind}: weights sum {s}");
                    assert!(p.positions[i].iter().all(|v| v.is_finite()), "{kind}: a vertex is not finite");
                    assert!(p.joints[i].iter().all(|j| (*j as usize) < f.skeleton.bones.len()));
                }
            }
            let pieces = f.draw(&pose_at(&f, &motion(kind, 7), &flat).unwrap()).unwrap();
            for p in &pieces {
                let (lo, hi) = p.mesh.bounds().unwrap();
                assert!(lo.iter().chain(hi.iter()).all(|v| v.is_finite()));
            }
        }
    }
}

#[test]
fn bodies_have_their_size() {
    init();
    let lv = lod::level(0.0);
    let height = |age: f64, h: f64| {
        let m = Motion { age_years: age, height_m: h, ..motion("person", 3) };
        let f = Figure::new(&m.spec(), &mild(), lv).unwrap();
        let pieces = f.draw(&pose_at(&f, &m, &flat).unwrap()).unwrap();
        let top = pieces.iter().filter_map(|p| p.mesh.bounds()).map(|b| b.1[2]).fold(f32::MIN, f32::max);
        let low = pieces.iter().filter_map(|p| p.mesh.bounds()).map(|b| b.0[2]).fold(f32::MAX, f32::min);
        (top as f64, low as f64)
    };
    let (top, low) = height(35.0, 1.8);
    assert!((top - 1.8).abs() < 0.08, "an adult of 1.8 m stands {top} m tall");
    assert!(low.abs() < 0.04, "and on the ground: lowest point {low}");
    let (child, _) = height(4.0, 0.0);
    assert!(child > 0.85 && child < 1.25, "a four-year-old {child} m");
    // a fox stands about 0.38 m at the shoulder
    let f = Figure::new(&motion("red_fox", 1).spec(), &mild(), lv).unwrap();
    let chest = f.skeleton.bones[f.skeleton.index("chest").unwrap()].head[2];
    assert!(chest > 0.2 && chest < 0.4, "fox chest at {chest}");
}

#[test]
fn planted_feet_do_not_slide() {
    init();
    let lv = lod::level(0.0);
    for (kind, speed) in [("person", 1.3), ("person", 3.5), ("red_fox", 1.0), ("red_fox", 3.0), ("cat", 0.8), ("feral_pigeon", 0.4)] {
        let base = motion(kind, 11);
        let f = Figure::new(&base.spec(), &mild(), lv).unwrap();
        let dt = 0.004;
        for leg in &f.legs {
            let bf = &f.skeleton.bones[leg.foot];
            let toe = crate::math::add(bf.head, bf.tail);
            let heel = [bf.head[0], bf.head[1], toe[2]];
            let mut last: Option<([f64; 3], [f64; 3])> = None;
            let mut worst: f64 = 0.0;
            let mut stance_steps = 0;
            for k in 0..800 {
                let t = k as f64 * dt;
                let m = Motion { speed, time: t, position: [speed * t, 0.0, 0.0], ..base.clone() };
                let p = pose_at(&f, &m, &flat).unwrap();
                let s = p.stride.clone().unwrap();
                let g = gait::gait_def(&s.gait).unwrap();
                let phase = gait::frac(t * s.freq + gait::offset(g, &leg.key));
                let ends = (f.carried(&p, leg.foot, toe), f.carried(&p, leg.foot, heel));
                // well inside the stance (not at touch-down or lift-off)
                if phase > 0.05 * s.duty && phase < 0.95 * s.duty {
                    if let Some(l) = last {
                        // a planted foot keeps its heel or its toe where it was
                        worst = worst.max(len(sub(ends.0, l.0)).min(len(sub(ends.1, l.1))));
                        stance_steps += 1;
                    }
                    last = Some(ends);
                } else {
                    last = None;
                }
            }
            assert!(stance_steps > 10, "{kind}: no stance seen");
            // the planted end moves less than a quarter of what the body moves in a step
            assert!(worst < 0.25 * speed * dt, "{kind} at {speed} m/s, leg {}: a planted foot slid {worst} m in a step", leg.key);
        }
    }
}

#[test]
fn gaits_follow_body_size_and_speed() {
    init();
    let lv = lod::level(0.0);
    let fox = Figure::new(&motion("red_fox", 1).spec(), &mild(), lv).unwrap();
    let g = |f: &Figure, v: f64| gait::stride(f, v, 0.0).unwrap().unwrap().gait;
    assert_eq!(g(&fox, 0.8), "walk");
    assert_eq!(g(&fox, 2.5), "trot");
    assert_eq!(g(&fox, 7.0), "gallop");
    let rat = Figure::new(&motion("brown_rat", 1).spec(), &mild(), lv).unwrap();
    // the same speed is a faster gait for a smaller body
    assert_eq!(g(&rat, 1.6), "gallop");
    assert_eq!(g(&fox, 1.6), "trot");
    let person = Figure::new(&motion("person", 1).spec(), &mild(), lv).unwrap();
    assert_eq!(g(&person, 1.3), "walk");
    assert_eq!(g(&person, 3.5), "run");
    let sparrow = Figure::new(&motion("house_sparrow", 1).spec(), &mild(), lv).unwrap();
    assert_eq!(g(&sparrow, 0.5), "hop");
    assert!(gait::stride(&person, 0.0, 0.0).unwrap().is_none());
}

#[test]
fn every_pose_and_prop_the_game_names_is_in_the_tables() {
    init();
    let sim_poses = ["stand", "sit", "lie", "sleep", "chat", "phone", "water", "rake", "mow", "shoo", "eat", "drink", "rear", "hiss", "flee", "play_dead", "curl", "dig", "sniff", "groom", "look"];
    let modes = ["climb", "air", "swim", "squeeze"];
    for t in ["biped", "quadruped"] {
        for k in sim_poses.iter().chain(modes.iter()) {
            assert!(poses().pose[t].contains_key(*k), "{t} has no pose {k}");
        }
    }
    let lv = lod::level(0.0);
    let person = Figure::new(&motion("person", 2).spec(), &mild(), lv).unwrap();
    for p in ["phone", "watering_can", "rake", "mower", "tote", "cane", "umbrella"] {
        assert!(!person.prop(p).unwrap().is_empty(), "prop {p}");
    }
    // every pose of every mode draws, for people and animals
    for kind in ["person", "raccoon", "european_hedgehog", "feral_pigeon"] {
        let f = Figure::new(&motion(kind, 2).spec(), &mild(), lv).unwrap();
        for k in sim_poses {
            let m = Motion { pose: k.into(), time: 1.0, ..motion(kind, 2) };
            assert!(!f.draw(&pose_at(&f, &m, &flat).unwrap()).unwrap().is_empty(), "{kind} {k}");
        }
        for md in modes {
            let m = Motion { mode: md.into(), speed: 1.0, time: 1.0, ..motion(kind, 2) };
            assert!(!f.draw(&pose_at(&f, &m, &flat).unwrap()).unwrap().is_empty(), "{kind} {md}");
        }
    }
}

#[test]
fn clothing_follows_the_weather() {
    init();
    let names = |w: Weather, seed: u64| clothing::dress(seed, 35.0, &w).unwrap().garments.into_iter().map(|g| g.0).collect::<Vec<_>>();
    for seed in 0..20 {
        let cold = names(Weather { air_c: -10.0, rain: false }, seed);
        assert!(cold.iter().any(|g| g == "coat"), "{cold:?} at -10 C");
        let hot = names(Weather { air_c: 32.0, rain: false }, seed);
        assert!(!hot.iter().any(|g| g == "coat" || g == "sweater" || g == "jacket"), "{hot:?} at 32 C");
        let insulation = |v: &Vec<String>| clothing::ensemble(v).unwrap();
        assert!(insulation(&cold) > insulation(&hot) + 0.8);
        let wet = clothing::dress(seed, 35.0, &Weather { air_c: 12.0, rain: true }).unwrap();
        assert!(wet.carry == "umbrella" || wet.garments.iter().any(|g| g.0 == "raincoat"));
    }
}

#[test]
fn the_same_seed_is_the_same_figure() {
    init();
    let lv = lod::level(0.0);
    let a = Figure::new(&motion("person", 42).spec(), &mild(), lv).unwrap();
    let b = Figure::new(&motion("person", 42).spec(), &mild(), lv).unwrap();
    assert_eq!(a.look.colours, b.look.colours);
    assert_eq!(a.scale, b.scale);
    let looks: std::collections::BTreeSet<String> = (0..40).map(|s| format!("{:?}", Figure::new(&motion("person", s).spec(), &mild(), lv).unwrap().look.colours)).collect();
    assert!(looks.len() > 20, "seeds give varied looks: {}", looks.len());
}

#[test]
fn smoothing_cuts_on_teleport_and_follows_otherwise() {
    init();
    let mut t = Track::default();
    assert_eq!(t.follow([0.0, 0.0, 0.0], 0.0, 0.02).0, [0.0, 0.0, 0.0]);
    let (p, _) = t.follow([0.5, 0.0, 0.0], 0.0, 0.02);
    assert!(p[0] > 0.0 && p[0] < 0.5, "eases toward a near target: {p:?}");
    let (p, _) = t.follow([50.0, 0.0, 0.0], 0.0, 0.02);
    assert_eq!(p[0], 50.0, "cuts to a far one");
    let (_, yaw) = t.follow([50.0, 0.0, 0.0], 3.0, 0.02);
    assert!(yaw > 0.0 && yaw < 3.0);
}

#[test]
fn animator_blends_and_keeps_the_stride() {
    init();
    let f = Figure::new(&motion("person", 5).spec(), &mild(), lod::level(0.0)).unwrap();
    let mut a = Animator::default();
    for k in 0..50 {
        let t = k as f64 * 0.02;
        let pose = if k < 25 { "" } else { "phone" };
        let m = Motion { speed: 1.2, time: t, position: [1.2 * t, 0.0, 0.0], pose: pose.into(), ..motion("person", 5) };
        a.step(&f, &m, &flat).unwrap();
    }
    let mix = &a.state.mix;
    assert!(mix.iter().any(|(k, w)| k == "phone" && *w > 0.9), "{mix:?}");
    assert!(a.state.phase >= 0.0 && a.state.phase < 1.0);
}

#[test]
fn rings_spread_and_fade() {
    init();
    let r = splash::rings(0.0, 1.0);
    assert!(!r.is_empty());
    assert!(r.windows(2).all(|w| w[0].radius < w[1].radius), "newest first, smallest");
    assert!(r.iter().all(|x| x.strength > 0.0 && x.strength <= 1.0));
    assert!(splash::rings(5.0, 1.0).is_empty());
}

#[test]
fn levels_by_distance() {
    init();
    assert!(lod::level(1.0).ring > lod::level(60.0).ring);
    assert_eq!(lod::level(1.0e6).gait, "frozen");
    assert!(lod::due(lod::level(1.0), 0.0, 0.5));
}
