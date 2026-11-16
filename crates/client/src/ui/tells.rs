//! Per-person tells. The sim says *that* somebody is startled, searching or chasing; this file decides
//! *how that particular person shows it*, and it is a pure function of the entity id, so the same
//! person reacts the same way every time, every run: the grumpy neighbour always grumbles, the
//! dramatic one always hops. That consistency is the joke.
//!
//! Each person has a [`Persona`]: the wording of their handwritten note for each tell, a body habit
//! (how the figure moves while alerted) and a voice (which shout sound they make).

use sim::humans::Tell;
use sim::EntityId;

use super::humans::FigureKind;

/// How a person's body shows an alert (applied to the figure's transform by `humans.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Habit {
    /// Hands-on-hips lean back, stamps when chasing.
    Stomper,
    /// Freezes dead still, then pivots.
    Statue,
    /// Leaps into the air when startled.
    Hopper,
    /// Trembles.
    Shaker,
    /// Slow sway, as if still half asleep.
    Swayer,
    /// Sweeps the torch: swings left and right while searching.
    Sweeper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Persona {
    pub name: &'static str,
    pub habit: Habit,
    /// Which shout voice (0..3).
    pub voice: u8,
    startled: &'static str,
    looking: &'static str,
    shouting: &'static str,
}

const PEOPLE: [Persona; 6] = [
    Persona { name: "grump", habit: Habit::Stomper, voice: 0, startled: "not again.", looking: "I KNOW something's out here", shouting: "RIGHT. THAT'S IT." },
    Persona { name: "polite", habit: Habit::Sweeper, voice: 1, startled: "hello? anyone there?", looking: "sorry, who's there? (torch)", shouting: "EXCUSE ME, that's MY bin!" },
    Persona { name: "dramatic", habit: Habit::Hopper, voice: 1, startled: "was that... a RACCOON?!", looking: "I can hear you breathing", shouting: "INTRUDER!! (a small one)" },
    Persona { name: "deadpan", habit: Habit::Statue, voice: 2, startled: "huh.", looking: "torch. checking. again.", shouting: "oi. you. bin. now." },
    Persona { name: "nervous", habit: Habit::Shaker, voice: 1, startled: "oh! oh no.", looking: "please be a cat, please be a cat", shouting: "AAH! HELP! BRIAN!" },
    Persona { name: "sleepy", habit: Habit::Swayer, voice: 0, startled: "mm? what?", looking: "five more minutes, then torch", shouting: "oi! bed! ...no, YOU bed!" },
];

pub fn persona(id: EntityId) -> Persona {
    let h = id.0.wrapping_mul(0x9E37_79B9).rotate_left(11) ^ 0x5bd1_e995;
    PEOPLE[(h.wrapping_mul(0x85EB_CA6B) >> 12) as usize % PEOPLE.len()]
}

/// The handwritten note for this figure's tell. People use their own words; pets have a temperament
/// (calm / yappy / grumbly) that picks how it is written.
pub fn note(id: EntityId, kind: FigureKind, tell: Tell) -> String {
    match kind {
        FigureKind::Human => {
            let p = persona(id);
            match tell {
                Tell::Startled => p.startled,
                Tell::Looking => p.looking,
                Tell::Shouting => p.shouting,
                other => other.note(),
            }
            .to_string()
        }
        FigureKind::Dog => {
            let t = temperament(id);
            match (tell, t) {
                (Tell::Barking, 0) => "WOOF. WOOF. (on duty)",
                (Tell::Barking, 1) => "yap yap yap yap yap!",
                (Tell::Barking, _) => "grrr... WOOF. (told you so)",
                (Tell::EarsUp, 0) => "ears up",
                (Tell::EarsUp, 1) => "ears up, tail wagging, WHAT IS IT",
                (Tell::EarsUp, _) => "one ear up. suspicious.",
                (Tell::Sniffing, 0) => "nose down, sniffing",
                (Tell::Sniffing, 1) => "sniff sniff sniff sniff",
                (Tell::Sniffing, _) => "sniffing, grumbling",
                (other, _) => other.note(),
            }
            .to_string()
        }
        FigureKind::Cat => match tell {
            Tell::Hissing => "hisssss. (offended)".to_string(),
            Tell::EarsUp => "ears flat. judging you".to_string(),
            Tell::Sniffing => "slow blink. sniffing".to_string(),
            other => other.note().to_string(),
        },
    }
}

/// 0 calm, 1 yappy, 2 grumbly.
pub fn temperament(id: EntityId) -> u8 {
    ((id.0.wrapping_mul(0xC2B2_AE35) >> 9) % 3) as u8
}

/// Shout or bark voice index for the audio (0..3): people use their persona's voice, dogs their temperament's.
pub fn voice(id: EntityId, kind: FigureKind) -> u8 {
    match kind {
        FigureKind::Human => persona(id).voice,
        _ => temperament(id),
    }
}

/// Body motion for an alerted figure: `(hop height m, roll radians, yaw wobble radians)` at time `t` seconds.
pub fn body_motion(id: EntityId, tell: Tell, t: f32) -> (f32, f32, f32) {
    let p = persona(id);
    let ph = (id.0 % 7) as f32; // each person has their own phase, so a crowd does not move in step
    match (p.habit, tell) {
        (_, Tell::None) => (0.0, 0.0, 0.0),
        (Habit::Hopper, Tell::Startled) => ((t * 6.0 + ph).sin().abs() * 0.22, 0.0, 0.0),
        (Habit::Hopper, Tell::Looking) => ((t * 3.0 + ph).sin().abs() * 0.08, 0.0, 0.0),
        (Habit::Hopper, _) => ((t * 9.0 + ph).sin().abs() * 0.1, 0.0, 0.0),
        (Habit::Statue, Tell::Startled | Tell::Looking) => (0.0, 0.0, 0.0),
        (Habit::Statue, _) => (0.0, 0.0, (t * 2.0 + ph).sin() * 0.1),
        (Habit::Shaker, _) => (0.0, (t * 40.0 + ph).sin() * 0.05, (t * 33.0 + ph).sin() * 0.04),
        (Habit::Swayer, _) => (0.0, (t * 1.6 + ph).sin() * 0.14, 0.0),
        (Habit::Sweeper, Tell::Looking) => (0.0, 0.0, (t * 1.8 + ph).sin() * 0.7),
        (Habit::Sweeper, _) => (0.0, 0.0, (t * 2.5 + ph).sin() * 0.15),
        (Habit::Stomper, Tell::Shouting) => ((t * 9.0 + ph).sin().max(0.0) * 0.07, 0.0, 0.0),
        (Habit::Stomper, _) => (0.0, -0.12, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_always_reacts_the_same_way() {
        for id in 0..200u32 {
            let id = EntityId(id);
            for tell in [Tell::Startled, Tell::Looking, Tell::Shouting] {
                assert_eq!(note(id, FigureKind::Human, tell), note(id, FigureKind::Human, tell));
                assert_eq!(body_motion(id, tell, 1.3), body_motion(id, tell, 1.3));
            }
            assert_eq!(persona(id), persona(id));
        }
    }

    #[test]
    fn people_differ_from_each_other_but_every_tell_has_words() {
        let mut names = std::collections::BTreeSet::new();
        for id in 0..60u32 {
            let id = EntityId(id);
            names.insert(persona(id).name);
            for tell in [Tell::Startled, Tell::Looking, Tell::Shouting] {
                assert!(!note(id, FigureKind::Human, tell).is_empty());
            }
            for (kind, tell) in [
                (FigureKind::Dog, Tell::Barking),
                (FigureKind::Dog, Tell::EarsUp),
                (FigureKind::Dog, Tell::Sniffing),
                (FigureKind::Cat, Tell::Hissing),
                (FigureKind::Cat, Tell::EarsUp),
                (FigureKind::Cat, Tell::Sniffing),
            ] {
                assert!(!note(id, kind, tell).is_empty(), "{kind:?} {tell:?}");
            }
        }
        assert!(names.len() >= 4, "only {names:?} among 60 people");
    }

    #[test]
    fn one_persona_uses_one_voice_and_unalerted_people_do_not_move() {
        for id in 0..40u32 {
            let id = EntityId(id);
            assert_eq!(voice(id, FigureKind::Human), persona(id).voice);
            assert_eq!(body_motion(id, Tell::None, 5.0), (0.0, 0.0, 0.0));
        }
    }
}
