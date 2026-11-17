//! Individuals' models: built from traits through the registry. Body girth follows condition, length follows age,
//! feet rest on the surface, and a creature costs a bounded number of draw calls.

use bevy::prelude::*;
use sim::species::SpeciesDb;
use traverse::{roster, AgeStage, Individual, Traits};

use super::source::{bake_sized, individual_model_id, spawn_in_scratch, ModelRegistry, CREATURE_DRAW_CALLS};

fn db() -> SpeciesDb {
    SpeciesDb::load(include_str!("../../../../assets/data/species.ron")).expect("species data")
}

fn traits_of(who: &Individual) -> Traits {
    Traits::derive(db().get(&who.species).unwrap(), who).unwrap()
}

/// Min and max of every vertex of the model's rest pose, spawned at the individual's own length.
fn bounds(who: &Individual) -> (Vec3, Vec3) {
    let reg = ModelRegistry::default();
    let id = individual_model_id(who);
    let source = reg.source_for_test(&id).expect("a source has the individual");
    let mesh = bake_sized(source, &id, traits_of(who).length_m()).expect("bakes");
    let pos = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for p in pos {
        lo = lo.min(Vec3::from(*p));
        hi = hi.max(Vec3::from(*p));
    }
    (lo, hi)
}

fn who(species: &str, age: AgeStage, bcs: u8, seed: u64, size: Option<f32>) -> Individual {
    Individual { name: "t".into(), species: species.into(), age, bcs, seed, size }
}

#[test]
fn body_girth_grows_with_body_condition() {
    use crate::models::{torso_dims, Build};
    for species in ["raccoon", "grey_squirrel", "red_fox", "virginia_opossum", "brown_rat"] {
        // The torso itself grows in width and height with every step of condition.
        let mut last = (0.0, 0.0);
        // The whole model (head, ears, tail and legs do not change with condition) never gets narrower.
        let mut last_box = (0.0, 0.0);
        for bcs in 1..=9 {
            let (w, h, _) = torso_dims(species, Build::of(bcs, 0.0)).unwrap();
            assert!(w > last.0 && h > last.1, "{species}: torso did not grow from bcs {} to {bcs}", bcs - 1);
            last = (w, h);
            let (lo, hi) = bounds(&who(species, AgeStage::Adult, bcs, 1, Some(1.0)));
            assert!(hi.x - lo.x >= last_box.0 - 1e-5 && hi.y - lo.y >= last_box.1 - 1e-5, "{species} bcs {bcs}");
            last_box = (hi.x - lo.x, hi.y - lo.y);
        }
        let ideal = bounds(&who(species, AgeStage::Adult, 5, 1, Some(1.0)));
        let fat = bounds(&who(species, AgeStage::Adult, 9, 1, Some(1.0)));
        assert!(fat.1.x - fat.0.x > (ideal.1.x - ideal.0.x) * 1.05, "{species}: fat model not wider");
    }
    // The roster's fat raccoon is clearly rounder than an ideal one.
    let fat = roster().remove(0);
    let ideal = Individual { bcs: 5, ..fat.clone() };
    let (a, b) = bounds(&fat);
    let (c, d) = bounds(&ideal);
    assert!((b.y - a.y) > (d.y - c.y) * 1.1 && (b.x - a.x) > (d.x - c.x) * 1.1);
}

#[test]
fn body_length_grows_with_age() {
    for species in ["raccoon", "grey_squirrel", "red_fox"] {
        let mean = |age: AgeStage| -> (f32, f32) {
            let (mut l, mut z) = (0.0, 0.0);
            for seed in 0..20 {
                let w = who(species, age, 5, seed, None);
                l += traits_of(&w).length_m();
                let (lo, hi) = bounds(&w);
                z += hi.z - lo.z;
            }
            (l / 20.0, z / 20.0)
        };
        let stages = [AgeStage::Juvenile, AgeStage::Subadult, AgeStage::Adult].map(mean);
        for w in stages.windows(2) {
            assert!(w[1].0 > w[0].0, "{species}: trait length must grow with age: {stages:?}");
            assert!(w[1].1 > w[0].1, "{species}: model length must grow with age: {stages:?}");
        }
    }
    // The young squirrel is smaller than the adult one and leggier for its size.
    let pip = roster().remove(1);
    let adult = Individual { age: AgeStage::Adult, size: Some(1.0), ..pip.clone() };
    let (pl, ph) = bounds(&pip);
    let (al, ah) = bounds(&adult);
    assert!(ph.z - pl.z < ah.z - al.z);
}

#[test]
fn feet_rest_zero_to_two_centimetres_above_the_surface() {
    let species = db().species.iter().map(|s| s.id.clone()).filter(|s| crate::models::species_has_model(s)).collect::<Vec<_>>();
    let mut checked = 0;
    for sp in &species {
        for age in [AgeStage::Juvenile, AgeStage::Subadult, AgeStage::Adult, AgeStage::Old] {
            for bcs in [1, 5, 9] {
                let w = who(sp, age, bcs, 3, Some(1.0));
                let (lo, _) = bounds(&w);
                assert!(lo.y >= 0.0, "{sp} {age:?} bcs {bcs}: below the surface by {:.1} cm", -lo.y * 100.0);
                assert!(lo.y <= 0.02, "{sp} {age:?} bcs {bcs}: {:.1} cm above the surface", lo.y * 100.0);
                checked += 1;
            }
        }
    }
    assert!(checked > 100);
    for w in roster() {
        let (lo, _) = bounds(&w);
        assert!((0.0..=0.02).contains(&lo.y), "{}: feet at {:.2} cm", w.name, lo.y * 100.0);
    }
}

#[test]
fn a_creature_costs_a_bounded_number_of_draw_calls() {
    let reg = ModelRegistry::default();
    for w in roster() {
        let id = individual_model_id(&w);
        let source = reg.source_for_test(&id).unwrap();
        let (mut world, _) = spawn_in_scratch(source, &id, traits_of(&w).length_m()).unwrap();
        let calls = world.query::<&Mesh3d>().iter(&world).count();
        assert!(calls >= 2 && calls <= CREATURE_DRAW_CALLS, "{}: {calls} draw calls, budget {CREATURE_DRAW_CALLS}", w.name);
        // Even a full house of creatures leaves the scene budget alone.
        assert!(calls * 20 <= crate::scene::DRAW_CALL_BUDGET);
    }
}

#[test]
fn the_registry_resolves_individual_ids_and_rejects_bad_ones() {
    let reg = ModelRegistry::default();
    assert_eq!(reg.source_name("animal:raccoon:8:adult"), Some("individual"));
    assert_eq!(reg.source_name("raccoon"), Some("procedural"));
    for bad in ["animal:raccoon:0:adult", "animal:raccoon:10:adult", "animal:dodo:5:adult", "animal:raccoon:5:ancient", "animal:raccoon:5"] {
        assert!(!reg.has(bad), "{bad}");
    }
}
