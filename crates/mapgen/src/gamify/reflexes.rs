use sim::humans::defence::{Defence, Place};
use sim::humans::{Chases, DefenceStep, PetKind, Reflexes, Tendencies, REACH_Z_M};

const LADDERS: [(Place, &[Defence]); 4] = [
    (Place::Bin, &[Defence::BinBungee, Defence::BinBrick]),
    (Place::Garden, &[Defence::MotionLight, Defence::FenceMesh, Defence::Trap]),
    (Place::PetDoor, &[Defence::PetDoorClosed]),
    (Place::Den, &[Defence::PestControl, Defence::DenCleared]),
];

fn base(t: &Tendencies) -> Reflexes {
    Reflexes {
        alert_gain: 0.6 + 0.8 * t.watchful,
        look_s: 3.0,
        rise_s: 0.8,
        investigates: t.curious >= 0.3,
        investigates_from_indoors: false,
        investigate_m: 30.0,
        investigate_s: 3.5,
        chases: Chases::Never,
        reach_z_m: REACH_Z_M,
        chase_lost_s: 3.0,
        chase_max_s: 14.0,
        chase_max_m: 28.0,
        shoo_s: 2.5,
        shooed_calm_s: 15.0,
        caught_calm_s: 30.0,
        vigilant_s: 90.0,
        vigilant_gain: 1.5,
    }
}

pub fn person(t: &Tendencies) -> Reflexes {
    Reflexes {
        investigates_from_indoors: t.curious >= 0.3,
        chases: if t.territorial >= 0.35 { Chases::Always } else { Chases::Never },
        ..base(t)
    }
}

pub fn pet(kind: PetKind, length_m: f32, t: &Tendencies) -> Reflexes {
    match kind {
        PetKind::Dog => Reflexes { investigates: true, chases: Chases::Always, reach_z_m: 0.8, ..base(t) },
        PetKind::Cat => Reflexes { chases: Chases::UpTo { length_m: length_m * 1.1 }, reach_z_m: 2.5, ..base(t) },
    }
}

pub fn resolve(territorial: &[f32]) -> u32 {
    let mean = if territorial.is_empty() { 0.5 } else { territorial.iter().sum::<f32>() / territorial.len() as f32 };
    if mean > 0.55 {
        1
    } else {
        2
    }
}

pub fn defences(resolve: u32) -> Vec<DefenceStep> {
    LADDERS
        .iter()
        .flat_map(|(place, ladder)| ladder.iter().enumerate().map(move |(step, d)| DefenceStep { place: *place, after: 1 + step as u32 * resolve, defence: *d }))
        .collect()
}
