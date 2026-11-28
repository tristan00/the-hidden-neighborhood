
use sim::humans::Tell;
use sim::EntityId;

use super::humans::FigureKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Habit {
    Stomper,
    Statue,
    Hopper,
    Shaker,
    Swayer,
    Sweeper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Persona {
    pub name: &'static str,
    pub habit: Habit,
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

pub fn temperament(id: EntityId) -> u8 {
    ((id.0.wrapping_mul(0xC2B2_AE35) >> 9) % 3) as u8
}

pub fn voice(id: EntityId, kind: FigureKind) -> u8 {
    match kind {
        FigureKind::Human => persona(id).voice,
        _ => temperament(id),
    }
}

pub fn body_motion(id: EntityId, tell: Tell, t: f32) -> (f32, f32, f32) {
    let p = persona(id);
    let ph = (id.0 % 7) as f32;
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
