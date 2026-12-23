use super::solids::{Form, Owner, Solid};
use crate::geom::{self, Pt};
use crate::world::{Sim, Spawn, Spec};
use anyhow::Result;
use map::game::GameLayer;
use map::schema::Map;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub per_kind: usize,
    pub stand_off: f64,
    pub directions: usize,
    pub gaits: Vec<String>,
    pub kind: String,
    pub age: f64,
    pub run_s: f64,
    pub stuck_m: f64,
    pub probe_m: f64,
    pub below_m: f64,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/audit")
}

pub fn owner_kind(o: &Owner) -> &'static str {
    match o {
        Owner::Building(_) => "building",
        Owner::Barrier(_) => "barrier",
        Owner::Gate(_) => "gate",
        Owner::Tree(_) => "tree",
        Owner::Prop(_) => "prop",
        Owner::Element(_) => "element",
        Owner::Thing(_) => "thing",
        Owner::Vehicle(_) => "vehicle",
        Owner::Furniture(..) => "furniture",
        Owner::Parked(_) => "parked",
        Owner::Wire(_) => "wire",
        Owner::InnerWall(..) => "inner_wall",
        Owner::Stair(..) => "stair",
        Owner::FloorSlab(..) => "floor_slab",
        Owner::Drain(_) => "drain",
        Owner::Underpass(_) => "underpass",
        Owner::Bridge(_) => "bridge",
        Owner::Tunnel(_) => "tunnel",
        Owner::Steps(_) => "steps",
        Owner::Porch(_) => "porch",
    }
}

fn extent(s: &Solid) -> (Pt, f64) {
    match &s.form {
        Form::Disc { c, r } => (*c, *r),
        Form::Line { a, b, half } => (geom::lerp(*a, *b, 0.5), (geom::dist(*a, *b) / 2.0).max(*half)),
        Form::Rect { c, half, .. } => (*c, half[0].hypot(half[1])),
        Form::Ring { ring, .. } => {
            let n = ring.len().max(1) as f64;
            let c = ring.iter().fold([0.0, 0.0], |a, p| geom::add(a, geom::mul(*p, 1.0 / n)));
            (c, ring.iter().map(|p| geom::dist(*p, c)).fold(0.0, f64::max))
        }
    }
}

fn inside(s: &Solid, p: Pt) -> bool {
    match &s.form {
        Form::Disc { c, r } => geom::dist(p, *c) < *r,
        Form::Ring { ring, .. } => geom::inside(p, ring),
        Form::Line { a, b, half } => geom::dist(p, geom::seg_closest(p, *a, *b).0) < *half,
        Form::Rect { c, u, half } => {
            let rel = geom::sub(p, *c);
            let v = geom::perp(*u);
            geom::dot(rel, *u).abs() < half[0] && geom::dot(rel, v).abs() < half[1]
        }
    }
}

fn passable(s: &Solid, r: f64) -> bool {
    matches!(s.owner, Owner::Gate(_) | Owner::Wire(_)) || (s.gap > 0.0 && r * 2.0 < s.gap)
}

pub fn collisions(map: &Map, layer: &GameLayer, start: &str) -> Result<String> {
    let d = def();
    let sim0 = Sim::new(map.clone(), layer.clone(), Spec { start: start.into(), seed: 1, bare: true, ..Spec::default() })?;
    let mut out = String::from("kind\tsolid\tdeg\tgait\tfault\tx\ty\tz\n");
    let mut per: BTreeMap<&str, usize> = BTreeMap::new();
    for (si, s) in sim0.solids.list.iter().enumerate() {
        let kind = owner_kind(&s.owner);
        let n = per.entry(kind).or_default();
        if *n >= d.per_kind {
            continue;
        }
        *n += 1;
        let (c, reach) = extent(s);
        for k in 0..d.directions {
            let a = std::f64::consts::TAU * k as f64 / d.directions as f64;
            let u = [a.cos(), a.sin()];
            let from = geom::add(c, geom::mul(u, reach + d.stand_off));
            let to = geom::add(c, geom::mul(u, -(reach + d.stand_off)));
            for g in &d.gaits {
                let fault = one_run(map, layer, start, s, from, to, g)?;
                let (p, z, f) = fault;
                let _ = writeln!(out, "{kind}\t{si}\t{:.0}\t{g}\t{f}\t{:.2}\t{:.2}\t{:.2}", a.to_degrees(), p[0], p[1], z);
            }
        }
    }
    Ok(out)
}

fn one_run(map: &Map, layer: &GameLayer, start: &str, s: &Solid, from: Pt, to: Pt, gait: &str) -> Result<(Pt, f64, &'static str)> {
    let d = def();
    let spawn = Spawn { kind: d.kind.clone(), at: from, age: d.age, name: "audit".into(), goal: Some(to), gait: Some(gait.to_string()) };
    let mut sim = Sim::new(map.clone(), layer.clone(), Spec { start: start.into(), seed: 1, spawns: vec![spawn], bare: true, ..Spec::default() })?;
    let Some(i) = sim.by_name("audit") else { return Ok((from, 0.0, "no body")) };
    let mut last = vec![];
    let ticks_per_s = (1.0 / sim.clock.dt).round() as usize;
    let end = sim.now() + d.run_s;
    while sim.now() < end {
        sim.step(&[]);
        last.push(sim.agents[i].body.p);
        if last.len() > ticks_per_s {
            last.remove(0);
        }
    }
    let b = &sim.agents[i].body;
    let r = b.t.radius;
    let below = b.z < s.top;
    let far = geom::dot(geom::sub(b.p, from), geom::sub(to, from)) > geom::dist(from, to).powi(2) * 0.5;
    let fault = if below && inside(s, b.p) {
        "deep"
    } else if far && below && !passable(s, r) && b.on.is_none() {
        "through"
    } else if geom::dist(b.p, to) > d.stuck_m && last.first().is_some_and(|q| geom::dist(*q, b.p) < d.stuck_m) && matches!(b.mode, crate::body::Mode::Ground) {
        "stuck"
    } else {
        "ok"
    };
    Ok((b.p, b.z, fault))
}

fn tilt(sim: &Sim, p: Pt, u: Pt, probe: f64) -> (f64, f64) {
    let z = |q: Pt| sim.solids.ground(q);
    let v = geom::perp(u);
    let pitch = ((z(geom::add(p, geom::mul(u, probe))) - z(geom::sub(p, geom::mul(u, probe)))) / (2.0 * probe)).atan().to_degrees();
    let roll = ((z(geom::add(p, geom::mul(v, probe))) - z(geom::sub(p, geom::mul(v, probe)))) / (2.0 * probe)).atan().to_degrees();
    (pitch, roll)
}

pub fn trace(sim: &Sim, out: &mut String) {
    let d = def();
    for a in &sim.agents {
        if !a.present {
            continue;
        }
        let b = &a.body;
        let (floor, _) = sim.solids.floor(b.p, b.t.radius, b.z + d.below_m, b.indoor);
        let (pitch, roll) = tilt(sim, b.p, geom::heading(b.yaw), d.probe_m);
        let warn = if b.z < floor - d.below_m { "feet_below" } else { "" };
        let _ = writeln!(out, "{:.2}\t{}\t{:.2}\t{:.2}\t{:.3}\t{:.3}\t{:.1}\t{:.1}\t{:?}\t{warn}", sim.now(), a.id, b.p[0], b.p[1], b.z, floor, pitch, roll, b.mode);
    }
}

pub const TRACE_HEADER: &str = "t\tid\tx\ty\tfeet_z\tground_z\tpitch_deg\troll_deg\tmode\twarning\n";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::act::Command;
    use crate::body::{self, Body, Gait, Intent, Mode};
    use crate::mind::traits::Traits;
    use crate::world::{CombatEventKind, Sim, Spawn, Spec};
    use map::game::GameLayer;
    use map::schema::{Barrier, Building, Map, Meta, Surface, Tree, Wire, YardObject};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn init_defs() {
        map::defs::init(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    }

    #[test]
    fn audit_raised_sidewalk_ground_and_curb_stepping() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "sidewalk_audit".into(), ..Meta::default() },
            ..Map::default()
        };
        map.surfaces.push(Surface {
            kind: "road".into(),
            rings: vec![vec![[-10.0, -5.0], [0.0, -5.0], [0.0, 5.0], [-10.0, 5.0], [-10.0, -5.0]]],
            lift: 0.0,
            ..Surface::default()
        });
        map.surfaces.push(Surface {
            kind: "sidewalk".into(),
            rings: vec![vec![[0.0, -5.0], [10.0, -5.0], [10.0, 5.0], [0.0, 5.0], [0.0, -5.0]]],
            lift: 0.15,
            ..Surface::default()
        });
        let sim = Sim::new(map, GameLayer::default(), Spec { start: "2026-06-15 12:00:00".into(), seed: 1, bare: true, ..Spec::default() }).expect("sim");
        assert!((sim.solids.ground([-3.0, 0.0]) - 0.004).abs() < 1e-4);
        assert!((sim.solids.ground([3.0, 0.0]) - 0.15).abs() < 1e-4);

        let rt = Traits::of("raccoon", 2.0, 1.0).unwrap();
        assert!(rt.step_up >= 0.18, "raccoon step_up should clear 0.15m curbs, got {}", rt.step_up);
        let mut rac = Body::new(rt, [-1.5, 0.0], sim.solids.ground([-1.5, 0.0]));
        for _ in 0..80 {
            let _ = body::step(&mut rac, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(rac.p[0] > 1.0, "raccoon should walk effortlessly up onto 0.15m sidewalk, got x={}", rac.p[0]);
        assert!((rac.z - 0.15).abs() < 0.01, "raccoon should stand flush on raised sidewalk, got z={}", rac.z);
        assert_eq!(rac.mode, Mode::Ground);

        for _ in 0..100 {
            let _ = body::step(&mut rac, &Intent { dir: [-1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(rac.p[0] < -1.0, "raccoon should step back down onto road, got x={}", rac.p[0]);
        assert!((rac.z - 0.004).abs() < 0.01, "raccoon should stand flush on tarmac road, got z={}", rac.z);
    }

    #[test]
    fn audit_walking_over_storm_drain_never_melts_through_tarmac() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "drain_audit".into(), ..Meta::default() },
            ..Map::default()
        };
        map.surfaces.push(Surface {
            kind: "road".into(),
            rings: vec![vec![[-10.0, -5.0], [10.0, -5.0], [10.0, 5.0], [-10.0, 5.0], [-10.0, -5.0]]],
            lift: 0.0,
            ..Surface::default()
        });
        map.networks.push(map::layers::Network {
            kind: "storm_drain".into(),
            nodes: vec![
                map::layers::Node {
                    p: [0.0, 0.0],
                    kind: "curb_inlet".into(),
                    z: -1.2,
                    radius: 0.45,
                    aperture_w: 0.50,
                    aperture_h: 0.25,
                    sump: 0.25,
                    barred: false,
                    facing: [-1.0, 0.0],
                },
                map::layers::Node {
                    p: [4.0, 0.0],
                    kind: "grate_inlet".into(),
                    z: -1.2,
                    radius: 0.45,
                    aperture_w: 0.25,
                    aperture_h: 0.25,
                    sump: 0.25,
                    barred: false,
                    facing: [1.0, 0.0],
                },
            ],
            links: vec![map::layers::Link { a: 0, b: 1, kind: "trunk".into(), size: 0.65, from_z: -1.2, to_z: -1.2 }],
            ..map::layers::Network::default()
        });
        let sim = Sim::new(map, GameLayer::default(), Spec { start: "2026-06-15 12:00:00".into(), seed: 2, bare: true, ..Spec::default() }).expect("sim");
        let rt = Traits::of("raccoon", 2.0, 1.0).unwrap();
        let mut rac = Body::new(rt.clone(), [-2.0, 0.0], sim.solids.ground([-2.0, 0.0]));
        for _ in 0..140 {
            let _ = body::step(&mut rac, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
            assert!(rac.z >= -0.02, "raccoon melted through tarmac into storm drain at x={}, z={}", rac.p[0], rac.z);
            assert!(!sim.solids.in_drain(rac.p, rac.z));
        }
        assert!(rac.p[0] > 5.0, "raccoon should walk cleanly past both drain inlets");

        let mut drop_rac = Body::new(rt, [0.3, 0.0], sim.solids.ground([0.3, 0.0]));
        for _ in 0..30 {
            let _ = body::step(&mut drop_rac, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: true, enter: false }, &sim.solids, 0.05);
        }
        assert!(sim.solids.in_drain(drop_rac.p, drop_rac.z) && drop_rac.z < -0.5, "explicit drop at open inlet should enter drain");
    }

    #[test]
    fn audit_walls_acute_corners_fences_vegetable_beds_and_free_jump() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "collision_audit".into(), ..Meta::default() },
            ..Map::default()
        };
        map.barriers.push(Barrier { line: vec![[2.0, -6.0], [2.0, 0.0], [-4.0, 6.0]], height: 2.0, form: "wall".into(), ..Barrier::default() });
        map.barriers.push(Barrier { line: vec![[8.0, -4.0], [8.0, 4.0]], height: 1.8, form: "panel".into(), ..Barrier::default() });
        map.yard_objects.push(YardObject {
            kind: "raised_bed".into(),
            rings: vec![vec![[-8.0, -1.0], [-6.0, -1.0], [-6.0, 0.0], [-8.0, 0.0], [-8.0, -1.0]]],
            height: 0.36,
            ..YardObject::default()
        });
        let mut layer = GameLayer::default();
        layer.things.push(map::game::Thing { kind: "garden_bed".into(), p: [-7.0, -0.5], from: "test".into(), ..map::game::Thing::default() });

        let spec = Spec {
            start: "2026-06-15 12:00:00".into(),
            seed: 3,
            bare: true,
            player: Some(Spawn { kind: "raccoon".into(), at: [7.2, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");

        let has_bed_disc = sim.solids.list.iter().any(|s| matches!(s.owner, Owner::Thing(_)) && matches!(s.form, Form::Disc { r, .. } if r >= 0.9));
        assert!(!has_bed_disc, "garden_bed must not spawn a 2.0m invisible disc collider");

        let rt = Traits::of("raccoon", 2.0, 1.0).unwrap();
        let mut corner = Body::new(rt.clone(), [0.5, -1.0], 0.0);
        let probe_of = |b: &Body| crate::body::solids::Probe {
            r: b.t.radius,
            z0: b.z + b.t.step_up,
            z1: b.z + b.t.height,
            squeeze: b.t.squeeze,
            opens: false,
            enter: false,
            indoor: None,
        };
        for _ in 0..80 {
            let _ = body::step(&mut corner, &Intent { dir: geom::norm([1.0, 0.9]), gait: Some(Gait::Run), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
            assert!(sim.solids.hit(corner.p, &probe_of(&corner)).is_none(), "must never penetrate acute wall corner at {:?}", corner.p);
        }

        let mut jumper = Body::new(rt.clone(), [0.0, -12.0], 0.0);
        let _ = body::step(&mut jumper, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: true, drop: false, enter: false }, &sim.solids, 0.05);
        assert_eq!(jumper.mode, Mode::Air, "Space on open ground should trigger free jump");
        assert!(jumper.vz > 2.0);

        let mut bed_rac = Body::new(rt.clone(), [-7.0, -1.6], 0.0);
        let mut stood_on_bed = false;
        for _ in 0..50 {
            let jump = bed_rac.mode == Mode::Ground && bed_rac.z < 0.1;
            let _ = body::step(&mut bed_rac, &Intent { dir: [0.0, 1.0], gait: Some(Gait::Walk), jump, drop: false, enter: false }, &sim.solids, 0.05);
            if bed_rac.mode == Mode::Ground && bed_rac.z >= 0.30 {
                stood_on_bed = true;
                break;
            }
        }
        assert!(stood_on_bed, "raccoon should jump onto raised vegetable bed top soil, got p={:?} z={}", bed_rac.p, bed_rac.z);

        let p_idx = sim.player.unwrap();
        sim.step(&[Command::Steer { dir: [1.0, 0.0], gait: Gait::Walk }]);
        for _ in 0..30 {
            sim.step(&[]);
            assert_eq!(sim.agents[p_idx].body.mode, Mode::Ground, "walking into wall must not trigger involuntary auto-mount jump spam");
        }
    }

    #[test]
    fn audit_drainpipe_climbing_contact_controls_and_wire_reach() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "pipe_audit".into(), ..Meta::default() },
            ..Map::default()
        };
        let mut iron = BTreeMap::new();
        iron.insert("material".into(), "cast_iron".into());
        map.buildings.push(Building {
            rings: vec![vec![[-10.0, -5.0], [0.0, -5.0], [0.0, 5.0], [-10.0, 5.0], [-10.0, -5.0]]],
            eave: 4.5,
            ridge: 4.5,
            roof: "flat".into(),
            elements: vec![map::layers::Element {
                kind: "downpipe".into(),
                p: [0.0, 0.0],
                dir: [1.0, 0.0],
                z: 0.0,
                size: [0.07, 0.10, 4.5],
                attrs: iron,
                ..map::layers::Element::default()
            }],
            ..Building::default()
        });
        map.wires.push(Wire {
            line: vec![[0.9, 0.0], [10.0, 0.0]],
            height: 4.2,
            heights: vec![4.2, 4.2],
            kind: "service_drop".into(),
            ..Wire::default()
        });
        let sim = Sim::new(map, GameLayer::default(), Spec { start: "2026-06-15 12:00:00".into(), seed: 4, bare: true, ..Spec::default() }).expect("sim");

        let pipe = sim.solids.list.iter().find(|s| s.grip == "pipe" && matches!(s.owner, Owner::Element(0))).expect("downpipe solid");
        let Form::Disc { c: pipe_c, r: pipe_r } = pipe.form else { panic!("downpipe should be Disc") };
        assert!((pipe_c[0] - 0.05).abs() < 1e-4, "downpipe should be offset outward 0.05m from wall, got {pipe_c:?}");
        assert!((pipe_r - 0.045).abs() < 1e-4, "downpipe radius should be 0.045m, got {pipe_r}");
        assert!(pipe.top < 4.45, "downpipe top should clamp below eave, got {}", pipe.top);
        assert!(sim.solids.wire_attach_near(pipe_c, 4.2, 0.45).is_none(), "wire >0.5m away must not attach");

        let rt = Traits::of("raccoon", 2.0, 1.0).unwrap();
        let expected_d = pipe_r + rt.radius * 0.45;
        let mut rac = Body::new(rt, [0.45, 0.0], 0.0);
        for _ in 0..30 {
            let _ = body::step(&mut rac, &Intent { dir: [-1.0, 0.0], gait: Some(Gait::Walk), jump: true, drop: false, enter: false }, &sim.solids, 0.05);
            if matches!(rac.mode, Mode::Climb { .. }) {
                break;
            }
        }
        assert!(matches!(rac.mode, Mode::Climb { .. }), "raccoon should attach to downpipe");
        for _ in 0..20 {
            let _ = body::step(&mut rac, &Intent { dir: [-1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
            if let Mode::Climb { normal, .. } = rac.mode {
                let d_pipe = geom::dist(rac.p, pipe_c);
                assert!((d_pipe - expected_d).abs() < 0.01, "climber must stay glued to pipe surface: d={d_pipe} expected={expected_d}");
                let want_yaw = geom::yaw_of(geom::mul(normal, -1.0));
                assert!(geom::angle_gap(rac.yaw, want_yaw).abs() < 0.05, "climber must face -normal");
            }
        }
        let z_high = rac.z;
        assert!(z_high > 0.8, "climber should climb upward smoothly, got z={z_high}");

        let _ = body::step(&mut rac, &Intent { dir: [0.0, 0.0], gait: Some(Gait::Still), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        assert!((rac.z - z_high).abs() < 1e-6 && matches!(rac.mode, Mode::Climb { .. }), "neutral input should hold still on pipe");

        for _ in 0..8 {
            let _ = body::step(&mut rac, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
        }
        assert!(rac.z < z_high - 0.2 && matches!(rac.mode, Mode::Climb { .. }), "pressing away should climb down smoothly");

        let _ = body::step(&mut rac, &Intent { dir: [0.0, 0.0], gait: Some(Gait::Still), jump: true, drop: false, enter: false }, &sim.solids, 0.05);
        assert_eq!(rac.mode, Mode::Air, "Space on pipe should kick off cleanly into Air");
        assert!(rac.vz > 1.5);
    }

    #[test]
    fn audit_tree_proximity_jump_no_air_disc_and_clean_dropoff() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "tree_audit".into(), ..Meta::default() },
            ..Map::default()
        };
        map.trees.push(Tree {
            p: [0.0, 0.0],
            height: 8.0,
            crown: 6.0,
            crown_base: 1.0,
            leaf: "broadleaf".into(),
            species: String::new(),
            genus: String::new(),
            leaf_cycle: String::new(),
            trunk: 0.4,
            form: String::new(),
            form_from: String::new(),
            profile: vec![],
            source: String::new(),
            inferred: false,
            filled_by: String::new(),
        });
        let sim = Sim::new(map, GameLayer::default(), Spec { start: "2026-06-15 12:00:00".into(), seed: 5, bare: true, ..Spec::default() }).expect("sim");
        let rt = Traits::of("raccoon", 2.0, 1.0).unwrap();
        let mut rac = Body::new(rt.clone(), [1.2, 0.0], 0.0);
        for k in 0..40 {
            let _ = body::step(&mut rac, &Intent { dir: [0.0, 1.0], gait: Some(Gait::Walk), jump: k == 0, drop: false, enter: false }, &sim.solids, 0.05);
            assert!(rac.on.is_none(), "jumping 1.2m from tree trunk must never catch an invisible air perch, got on={:?} z={}", rac.on, rac.z);
        }
        assert!(rac.z < 0.05 && rac.mode == Mode::Ground, "raccoon should land cleanly on ground");

        let tree_si = sim.solids.list.iter().position(|s| matches!(s.owner, Owner::Tree(0))).expect("tree solid");
        let mut perched = Body::new(rt, [0.5, 0.0], 1.0);
        perched.on = Some(tree_si);
        for _ in 0..25 {
            let _ = body::step(&mut perched, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
            assert!(!matches!(perched.mode, Mode::Climb { .. }), "stepping off tree branch must drop in Air, never Climb in mid-air");
        }
        assert!(perched.z < 0.05, "stepping off tree branch should fall cleanly to ground, got z={}", perched.z);
    }

    #[test]
    fn audit_combat_cat_ai_and_player_swipe() {
        init_defs();
        let mut map = Map {
            meta: Meta { lat: 51.5, lon: -0.1, half_size: 30.0, label: "combat_audit".into(), ..Meta::default() },
            ..Map::default()
        };
        map.barriers.push(Barrier { line: vec![[0.0, 4.0], [0.0, 12.0]], height: 2.5, form: "wall".into(), ..Barrier::default() });
        let spec = Spec {
            start: "2026-06-15 12:00:00".into(),
            seed: 6,
            bare: true,
            player: Some(Spawn { kind: "raccoon".into(), at: [4.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [0.0, 0.0], age: 3.0, name: "Milo".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");
        let cat = 0;
        let player = sim.player.unwrap();
        let player_id = sim.agents[player].id;
        sim.agents[cat].role = "cat".into();
        sim.agents[cat].body.p = [0.0, 0.0];
        sim.agents[cat].body.yaw = 0.0;
        sim.agents[player].body.p = [4.0, 0.0];
        sim.agents[player].body.yaw = std::f64::consts::PI;
        sim.agents[cat].mind.aware.insert(player_id, 2.0);
        sim.agents[cat].mind.next_think = 0.0;

        sim.step(&[]);
        assert_eq!(sim.agents[cat].mind.react.as_ref().map(|r| r.does.as_str()), Some("warn"), "cat at 4m should warn");
        assert_eq!(sim.agents[cat].pose(sim.now()).0, "hiss", "warning cat must pose hiss, not attack");
        assert!(sim.combat_events.iter().any(|e| e.attacker == cat && e.kind == CombatEventKind::Warn));

        sim.agents[player].body.p = [2.0, 8.0];
        sim.agents[cat].body.p = [-2.0, 8.0];
        sim.step(&[]);
        assert!(sim.agents[cat].mind.react.is_none(), "cat must break warn immediately when LOS is blocked");

        sim.agents[cat].body.p = [0.0, 0.0];
        sim.agents[player].body.p = [1.8, 0.0];
        sim.agents[cat].mind.aware.insert(player_id, 2.0);
        sim.agents[cat].mind.next_think = 0.0;
        let mut saw_cat_hit = false;
        let mut saw_cat_attack_pose = false;
        for _ in 0..80 {
            sim.step(&[]);
            if sim.agents[cat].pose(sim.now()).0 == "attack" {
                saw_cat_attack_pose = true;
            }
            if sim.combat_events.iter().any(|e| e.attacker == cat && e.target == Some(player) && e.kind == CombatEventKind::Hit) {
                saw_cat_hit = true;
                break;
            }
        }
        assert!(saw_cat_hit && saw_cat_attack_pose, "cat at 1.8m should close in, warn, and escalate to melee strike with attack pose and Hit event");
        assert!(sim.agents[cat].mind.aware.contains_key(&sim.agents[player].id), "cat must not suffer combat amnesia after landing a hit");
        assert!(sim.agents[cat].mind.react.is_some(), "cat must stay engaged after landing 1 hit");
        assert_eq!(sim.agents[player].pose(sim.now()).0, "hit", "struck player should briefly enter hit pose");
        assert!(geom::len(sim.agents[player].body.vel) > 0.5, "strike should apply directional knockback");

        sim.agents[player].body.p = [10.0, 10.0];
        sim.agents[player].body.yaw = 0.0;
        sim.agents[player].next_contact = 0.0;
        sim.step(&[Command::Swipe]);
        assert_eq!(sim.agents[player].pose(sim.now()).0, "attack", "player swipe should set attack pose even on whiff");
        assert!(sim.combat_events.iter().any(|e| e.attacker == player && e.kind == CombatEventKind::Whiff));

        sim.agents[cat].body.p = [10.5, 10.0];
        sim.agents[cat].body.vel = [0.0, 0.0];
        sim.agents[cat].vitals.health = 1.0;
        sim.agents[cat].mind.nerve = 1.0;
        sim.agents[cat].mind.aware.clear();
        sim.agents[cat].mind.react = None;
        sim.agents[player].next_contact = 0.0;
        sim.step(&[Command::Swipe]);
        assert!(sim.combat_events.iter().any(|e| e.attacker == player && e.target == Some(cat) && e.kind == CombatEventKind::Hit), "player melee swipe should hit cat");
        assert!(geom::len(sim.agents[cat].body.vel) > 0.5, "player swipe should knock cat back");
        assert!(sim.agents[cat].mind.aware.contains_key(&sim.agents[player].id), "struck target must gain immediate awareness");
        assert!(sim.agents[cat].mind.react.is_some() || sim.agents[cat].mind.threat.is_some(), "struck target must immediately react");
    }

    #[test]
    fn lidar_pole_auto_latch_and_mid_pole_wire_transfer() {
        let mut map = map::schema::Map::default();
        map.meta.half_size = 30.0;
        map.props.push(map::schema::Prop {
            kind: "pole".into(),
            p: [0.0, 0.0],
            yaw: 0.0,
            height: 16.0,
            text: String::new(),
            source: "lidar".into(),
            inferred: false,
            attrs: Default::default(),
            filled_by: String::new(),
        });
        map.wires.push(map::schema::Wire {
            kind: "service_drop".into(),
            line: vec![[0.0, 0.0], [14.0, 0.0]],
            height: 9.5,
            heights: vec![9.5, 6.5],
            ..map::schema::Wire::default()
        });
        map.wires.push(map::schema::Wire {
            kind: "power".into(),
            line: vec![[0.0, 0.0], [18.0, 0.0]],
            height: 15.6,
            heights: vec![15.6, 15.6],
            ..map::schema::Wire::default()
        });
        let sim = Sim::new(map.clone(), GameLayer::default(), Spec { start: "2026-09-18 09:30:00".into(), seed: 7, bare: true, ..Spec::default() }).expect("sim");
        let sq_t = Traits::of("red_squirrel", 2.0, 1.0).unwrap();
        let mut sq = Body::new(sq_t.clone(), [-0.6, 0.0], 0.0);
        for _ in 0..40 {
            let _ = body::step(&mut sq, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
            if matches!(sq.mode, Mode::Climb { .. }) {
                break;
            }
        }
        assert!(matches!(sq.mode, Mode::Climb { .. }), "red_squirrel walking head-on into 16m pole must auto-latch");
        let mut landed_drop = false;
        for _ in 0..600 {
            let _ = body::step(&mut sq, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim.solids, 0.05);
            if sq.on.is_some_and(|si| matches!(sim.solids.get(si).owner, Owner::Wire(0))) {
                landed_drop = true;
                break;
            }
        }
        assert!(landed_drop && (sq.z - 9.5).abs() < 0.6, "red_squirrel must transfer onto mid-pole service_drop at 9.5m, z={}", sq.z);

        let mut map_top = map::schema::Map::default();
        map_top.meta.half_size = 30.0;
        map_top.props.push(map.props[0].clone());
        map_top.wires.push(map.wires[1].clone());
        let sim_top = Sim::new(map_top, GameLayer::default(), Spec { start: "2026-09-18 09:30:00".into(), seed: 8, bare: true, ..Spec::default() }).expect("sim_top");
        let mut sq2 = Body::new(sq_t, [-0.6, 0.0], 0.0);
        let mut landed_power = false;
        for _ in 0..900 {
            let _ = body::step(&mut sq2, &Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: false, drop: false, enter: false }, &sim_top.solids, 0.05);
            if sq2.on.is_some_and(|si| matches!(sim_top.solids.get(si).owner, Owner::Wire(0))) {
                landed_power = true;
                break;
            }
        }
        assert!(landed_power && (sq2.z - 15.16).abs() < 0.6, "red_squirrel must transfer onto top power wire at 15.16m, z={}", sq2.z);
    }
}
