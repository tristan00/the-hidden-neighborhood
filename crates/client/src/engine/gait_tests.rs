//! Gait tests: individual traits shape the cycle, planted paws do not slide, and every pose keeps its paws on the
//! surface they stand on (ground, wall, pipe, trunk, fence top) and never inside it.

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use sim::species::SpeciesDb;
use traverse::{roster, AgeStage, Individual, Traits};

use super::anim::LocoState;
use super::gait::*;

fn db() -> SpeciesDb {
    SpeciesDb::load(include_str!("../../../../assets/data/species.ron")).expect("species data")
}

pub(super) fn who(species: &str, age: AgeStage, bcs: u8, seed: u64, size: f32) -> Individual {
    Individual { name: "t".into(), species: species.into(), age, bcs, seed, size: Some(size) }
}

pub(super) fn make(w: &Individual) -> (Traits, Skeleton, GaitParams) {
    let t = Traits::derive(db().get(&w.species).unwrap(), w).unwrap();
    let (sk, gp) = individual_gait(w, &t);
    (t, sk, gp)
}

pub(super) fn named(n: &str) -> Individual {
    roster().into_iter().find(|i| i.name == n).unwrap()
}

#[test]
#[ignore]
fn print_numbers() {
    for w in roster().iter().cloned().chain([who("raccoon", AgeStage::Adult, 4, 7, 1.0), who("raccoon", AgeStage::Juvenile, 5, 7, 0.8)]) {
        let (t, sk, gp) = make(&w);
        let cw = gp.cycle(t.walk_ms, Kind::Ground);
        let cr = gp.cycle(t.run_ms, Kind::Ground);
        println!(
            "{} {:?} bcs{} len {:.2} leg {:.3} hip {:.3} walk {:.2} {:?} run {:.2} {:?} crouch {:.3} windup {:.3} fmax {:.1}",
            w.name, w.age, w.bcs, t.length_m(), sk.leg_len(), sk.hip_h(), t.walk_ms, cw, t.run_ms, cr, gp.jump_crouch(), gp.jump_windup_s(), gp.f_max
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------
// A harness: run a Motion frame by frame the way the sandbox does, the body travelling forward (-z in the root's
// frame, which is also what a +x heading is in the map).

pub(super) const DT: f32 = 1.0 / 60.0;

/// A surface in the root's frame at the start; the animal moves, the surface does not.
#[derive(Clone, Copy, Debug)]
pub(super) enum Stage {
    Ground,
    Plank(f32),
    Wall(f32),
    /// distance to the pipe's front line, radius
    Pipe(f32, f32),
}

impl Stage {
    fn surface(self) -> Surface {
        match self {
            Stage::Ground => Surface::Ground,
            Stage::Plank(w) => Surface::Plank { half_width: w },
            Stage::Wall(d) => Surface::Wall { dist: d },
            Stage::Pipe(d, r) => Surface::Pipe { dist: d, radius: r },
        }
    }
    /// Signed distance from `p` (the root frame, root at the origin) to the surface; negative inside the solid.
    pub(super) fn sdf(self, p: Vec3) -> f32 {
        match self {
            Stage::Ground => p.y,
            Stage::Plank(w) => {
                // A box: |x| <= w, y <= 0, any z.
                let dx = p.x.abs() - w;
                let dy = p.y;
                if dx <= 0.0 && dy <= 0.0 {
                    dx.max(dy)
                } else {
                    Vec2::new(dx.max(0.0), dy.max(0.0)).length()
                }
            }
            Stage::Wall(d) => p.z + d,
            Stage::Pipe(d, r) => Vec2::new(p.x, p.z + d + r).length() - r,
        }
    }
    pub(super) fn climbing(self) -> bool {
        matches!(self, Stage::Wall(_) | Stage::Pipe(..))
    }
}

pub(super) struct Run {
    pub(super) m: Motion,
    pub(super) sk: Skeleton,
    /// How far the root has travelled along the travel axis (up a wall, along the ground), metres.
    pub(super) travelled: f32,
    t: f32,
}

impl Run {
    pub(super) fn new(w: &Individual) -> Run {
        let (_, sk, gp) = make(w);
        Run { m: Motion::new(sk, gp, 3), sk, travelled: 0.0, t: 0.0 }
    }

    pub(super) fn step(&mut self, state: LocoState, speed: f32, world: Stage, vz: f32, vh: f32, progress: f32) -> Pose {
        let input = Input { state, speed, vz, vh, surface: world.surface(), progress, dt: DT, t: self.t };
        let pose = self.m.update(&input);
        self.t += DT;
        // The sim moves the body by `speed * dt` along the travel axis (ground and climb alike).
        if matches!(state, LocoState::Idle | LocoState::Anticipate | LocoState::Recovering) || speed > 0.0 {
            self.travelled += speed * DT;
        }
        pose
    }

    /// Paw positions in the world (root at `travelled` along the travel axis).
    pub(super) fn world_paws(&self, pose: &Pose, world: Stage) -> [Vec3; 4] {
        let along = if world.climbing() { Vec3::Y } else { Vec3::NEG_Z };
        pose.paws_root(&self.sk).map(|p| p + along * self.travelled)
    }
}

pub(super) fn states_for(world: Stage) -> Vec<(LocoState, f32)> {
    let w = |a: f32| a;
    match world {
        Stage::Ground => vec![(LocoState::Idle, 0.0), (LocoState::Walk, w(1.0)), (LocoState::Run, w(3.5)), (LocoState::Sneak, 0.4), (LocoState::Squeeze, 0.5)],
        Stage::Plank(_) => vec![(LocoState::Idle, 0.0), (LocoState::Balance, 0.5)],
        Stage::Wall(_) | Stage::Pipe(..) => vec![(LocoState::Climb, 0.5)],
    }
}

/// Settle into `state` (so smoothing is done), then run `secs` more, handing every frame to `each`.
pub(super) fn run_state(r: &mut Run, state: LocoState, speed: f32, world: Stage, settle_s: f32, secs: f32, mut each: impl FnMut(&Run, &Pose)) {
    for _ in 0..(settle_s / DT) as usize {
        r.step(state, speed, world, 0.0, 0.0, 0.0);
    }
    for _ in 0..(secs / DT) as usize {
        let pose = r.step(state, speed, world, 0.0, 0.0, 0.0);
        each(r, &pose);
    }
}

#[test]
fn gait_frequency_stride_and_jump_crouch_follow_age_and_body_condition() {
    // Same species, three bodies: a fat adult, a lean adult and a lean juvenile.
    let fat = make(&who("raccoon", AgeStage::Adult, 8, 5, 1.0));
    let lean = make(&who("raccoon", AgeStage::Adult, 4, 5, 1.0));
    let young = make(&who("raccoon", AgeStage::Juvenile, 4, 5, 0.8));
    let at = |b: &(Traits, Skeleton, GaitParams), v: f32| b.2.cycle(v, Kind::Ground);
    for v in [0.8_f32, 1.2] {
        // Heavy: shorter strides, more of the cycle on the ground, so a slower, more laboured gait.
        let (f, l, y) = (at(&fat, v), at(&lean, v), at(&young, v));
        assert!(f.stride < l.stride, "at {v} m/s a fat raccoon's stride ({:.3}) is shorter than a lean one's ({:.3})", f.stride, l.stride);
        assert!(f.duty > l.duty, "and it keeps more paws down ({:.2} vs {:.2})", f.duty, l.duty);
        assert!(f.freq > l.freq, "so at the same speed it has to step more often ({:.2} Hz vs {:.2} Hz)", f.freq, l.freq);
        // Young: shorter legs, so shorter strides and quicker steps.
        assert!(y.stride < l.stride, "a juvenile's stride {:.3} < adult's {:.3}", y.stride, l.stride);
        assert!(y.freq > l.freq, "a juvenile's cadence {:.2} Hz > adult's {:.2} Hz", y.freq, l.freq);
    }
    // At each one's own pace, the heavy adult is the slowest cycle of the three, the young one the quickest.
    let own = |b: &(Traits, Skeleton, GaitParams)| b.2.cycle(b.0.run_ms, Kind::Ground);
    assert!(own(&young).freq > own(&lean).freq, "young cadence at its own run {:.2} vs {:.2}", own(&young).freq, own(&lean).freq);
    // The leg-length ceiling on cadence: shorter legs, higher ceiling.
    assert!(young.2.f_max > lean.2.f_max && lean.2.f_max > fat.2.f_max, "{:.1} {:.1} {:.1}", young.2.f_max, lean.2.f_max, fat.2.f_max);
    // Jump crouch: the heavy one sinks deeper for its jump (relative to its legs) and takes longer to load; the
    // young one is quick.
    let rel = |b: &(Traits, Skeleton, GaitParams)| b.2.jump_crouch() / b.2.leg;
    assert!(rel(&fat) > rel(&lean), "fat crouch {:.2} of leg vs lean {:.2}", rel(&fat), rel(&lean));
    assert!(fat.2.jump_windup_s() > lean.2.jump_windup_s() + 0.02, "{} vs {}", fat.2.jump_windup_s(), lean.2.jump_windup_s());
    assert!(young.2.jump_windup_s() < fat.2.jump_windup_s(), "{} vs {}", young.2.jump_windup_s(), fat.2.jump_windup_s());
    assert!(young.2.jump_crouch() < lean.2.jump_crouch(), "a smaller animal crouches fewer centimetres");
    // Landing: the heavy animal squashes more and bounces back slower.
    let (pf, ff, _) = fat.2.landing(3.0);
    let (pl, fl, _) = lean.2.landing(3.0);
    assert!(pf > pl && ff < fl, "squash {pf:.3} at {ff:.1} Hz vs {pl:.3} at {fl:.1} Hz");
    // The roster's pair, in the species' own terms.
    let (b, p) = (make(&named("Biscuit")), make(&named("Pip")));
    assert!(p.2.f_max > b.2.f_max, "the young squirrel can cycle faster than the fat raccoon");
    assert!(p.2.jump_windup_s() < b.2.jump_windup_s(), "the squirrel springs, the raccoon loads");
}

/// The rig the renderer poses ends up with its paws where the pose says (so the surface tests measure what is drawn).
#[test]
fn the_rigs_paws_are_where_the_pose_puts_them() {
    use super::source::{individual_model_id, ModelRegistry};
    for name in ["Biscuit", "Pip"] {
        let w = named(name);
        let (t, _, _) = make(&w);
        let reg = ModelRegistry::default();
        let id = individual_model_id(&w);
        let source = reg.source_for_test(&id).unwrap();
        let (mut world, root) = super::source::spawn_in_scratch(source, &id, t.length_m()).unwrap();
        world.insert_resource(Time::<()>::default());
        world.entity_mut(root).insert(IndividualTraits(t.clone()));
        world.run_system_once(attach_gait).unwrap();
        world.flush();
        // A walking pose, then pose the rig from it.
        let mut g = world.entity_mut(root).take::<Gait>().expect("the gait attached");
        let mut pose = None;
        for k in 0..200 {
            pose = Some(g.motion.update(&Input { state: LocoState::Walk, speed: t.walk_ms, dt: 1.0 / 60.0, t: k as f32 / 60.0, ..Default::default() }));
        }
        let pose = pose.unwrap();
        g.pose = Some(pose);
        let sk = g.motion.sk;
        world.entity_mut(root).insert(g);
        world.run_system_once(crate::models::animate_creatures).unwrap();
        let want = pose.paws_root(&sk);
        let mut rigs = world.query::<(&crate::models::Rig, &Gait)>();
        let (rig, _) = rigs.single(&world).unwrap();
        let joints = rig.ankles();
        for (i, ankle) in joints.iter().enumerate() {
            let g = world.get::<GlobalTransform>(*ankle).map(|g| g.affine());
            let _ = g;
            // Transform chain by hand (no propagation system in a scratch world): ankle -> knee -> hip -> body -> root.
            let mut m = Mat4::IDENTITY;
            let mut e = *ankle;
            loop {
                m = world.get::<Transform>(e).unwrap().to_matrix() * m;
                if e == root {
                    break;
                }
                e = world.get::<ChildOf>(e).unwrap().parent();
            }
            // `m` maps ankle-local to the root's parent frame, root scale included; the sole is l3 below the ankle.
            let sole = m.transform_point3(Vec3::new(0.0, -rig.skeleton().unwrap().legs[i].l3, 0.0));
            let d = (sole - want[i]).length();
            assert!(d < 0.002, "{name} paw {i}: rig puts it at {sole:?}, pose at {:?} ({:.1} mm)", want[i], d * 1000.0);
        }
    }
}
