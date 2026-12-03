use std::f32::consts::TAU;
use std::num::NonZero;
use std::sync::mpsc::{self, Sender};

use bevy::prelude::*;
use rodio::buffer::SamplesBuffer;
use rodio::DeviceSinkBuilder;

const RATE: u32 = 22_050;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sfx {
    BinCrash,
    LidClank,
    Rummage,
    Eat,
    Chatter,
    CatHiss,
    CatYowl,
    DogBark,
    DogGrowl,
    DogYelp,
    DogPant,
    Swipe,
    Whiff,
    Toss,
    Spray,
    Quill,
    Impact,
    Purr,
}

#[derive(Resource)]
pub struct Audio {
    tx: Sender<Sfx>,
}

impl Audio {
    pub fn play(&self, sfx: Sfx) {
        let _ = self.tx.send(sfx);
    }
}

pub struct AudioPlugin;

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = mpsc::channel::<Sfx>();
        std::thread::spawn(move || {
            let Ok(sink) = DeviceSinkBuilder::open_default_sink() else {
                return;
            };
            while let Ok(sfx) = rx.recv() {
                let samples = synthesize(sfx);
                let buf = SamplesBuffer::new(NonZero::new(1).unwrap(), NonZero::new(RATE).unwrap(), samples);
                sink.mixer().add(buf);
            }
        });
        app.insert_resource(Audio { tx });
    }
}

fn noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    ((*seed >> 8) as f32 / 16_777_216.0) * 2.0 - 1.0
}

fn synthesize(sfx: Sfx) -> Vec<f32> {
    let (dur, vol) = match sfx {
        Sfx::BinCrash => (0.32, 0.18),
        Sfx::LidClank => (0.12, 0.12),
        Sfx::Rummage => (0.18, 0.10),
        Sfx::Eat => (0.14, 0.10),
        Sfx::Chatter => (0.20, 0.14),
        Sfx::CatHiss => (0.36, 0.16),
        Sfx::CatYowl => (0.34, 0.18),
        Sfx::DogBark => (0.18, 0.22),
        Sfx::DogGrowl => (0.38, 0.16),
        Sfx::DogYelp => (0.22, 0.18),
        Sfx::DogPant => (0.28, 0.12),
        Sfx::Swipe => (0.11, 0.14),
        Sfx::Whiff => (0.15, 0.11),
        Sfx::Toss => (0.13, 0.12),
        Sfx::Spray => (0.45, 0.19),
        Sfx::Quill => (0.16, 0.17),
        Sfx::Impact => (0.14, 0.22),
        Sfx::Purr => (0.42, 0.10),
    };
    let n = (RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = 0x51A7_1234u32 ^ (sfx as u32 * 0x9E37_79B9);
    let mut lp = 0.0f32;
    let mut hp_prev = 0.0f32;
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let u = i as f32 / n as f32;
        let env = (u * 18.0).min(1.0) * (1.0 - u).powf(1.6);
        let raw = match sfx {
            Sfx::BinCrash => {
                let nz = noise(&mut rng);
                lp += 0.22 * (nz - lp);
                let metal = (TAU * (110.0 + 35.0 * (1.0 - u)) * t).sin() * 0.45 + (TAU * 245.0 * t).sin() * 0.25;
                lp * 0.7 + metal * (1.0 - u)
            }
            Sfx::LidClank => (TAU * 320.0 * t).sin() * 0.55 + (TAU * 580.0 * t).sin() * 0.35 + noise(&mut rng) * 0.15,
            Sfx::Rummage => {
                let nz = noise(&mut rng);
                lp += 0.35 * (nz - lp);
                lp * (0.5 + 0.5 * (TAU * 14.0 * t).sin())
            }
            Sfx::Eat => {
                let nz = noise(&mut rng);
                lp += 0.45 * (nz - lp);
                lp * (0.4 + 0.6 * (TAU * 18.0 * t).sin().abs())
            }
            Sfx::Chatter => {
                let pulse = ((t * 28.0).sin() > 0.0) as u8 as f32;
                let f = 520.0 + 220.0 * (1.0 - u);
                (TAU * f * t).sin() * pulse * 0.7 + noise(&mut rng) * 0.18
            }
            Sfx::CatHiss => {
                let nz = noise(&mut rng);
                let hp = nz - hp_prev * 0.78;
                hp_prev = nz;
                lp += 0.55 * (hp - lp);
                let breath = 0.75 + 0.25 * (TAU * 11.0 * t).sin();
                lp * breath
            }
            Sfx::CatYowl => {
                let f = 780.0 - 340.0 * u + 35.0 * (TAU * 16.0 * t).sin();
                (TAU * f * t).sin() * 0.55 + (TAU * f * 2.0 * t).sin() * 0.25 + noise(&mut rng) * 0.12
            }
            Sfx::DogBark => {
                let f = 195.0 - 55.0 * u;
                let nz = noise(&mut rng);
                lp += 0.3 * (nz - lp);
                ((TAU * f * t).sin() * 0.6 + (TAU * f * 1.9 * t).sin() * 0.25 + lp * 0.35) * (1.0 - u * 0.5)
            }
            Sfx::DogGrowl => {
                let rumble = 0.55 + 0.45 * (TAU * 26.0 * t).sin();
                let nz = noise(&mut rng);
                lp += 0.18 * (nz - lp);
                ((TAU * 92.0 * t).sin() * 0.5 + (TAU * 138.0 * t).sin() * 0.25 + lp * 0.4) * rumble
            }
            Sfx::DogYelp => {
                let f = 420.0 + 260.0 * (u * 3.14).sin();
                (TAU * f * t).sin() * 0.65 + (TAU * f * 2.0 * t).sin() * 0.18
            }
            Sfx::DogPant => {
                let nz = noise(&mut rng);
                lp += 0.28 * (nz - lp);
                let pant = (TAU * 7.5 * t).sin().max(0.0);
                lp * pant * 0.9
            }
            Sfx::Swipe => {
                let nz = noise(&mut rng);
                let hp = nz - hp_prev * 0.6;
                hp_prev = nz;
                hp * (1.0 - u) * 0.85
            }
            Sfx::Whiff => {
                let nz = noise(&mut rng);
                lp += 0.22 * (nz - lp);
                lp * (u * 3.14).sin() * 0.85
            }
            Sfx::Toss => {
                let f = 260.0 + 180.0 * u;
                (TAU * f * t).sin() * 0.4 + noise(&mut rng) * 0.2 * (1.0 - u)
            }
            Sfx::Spray => {
                let nz = noise(&mut rng);
                let hp = nz - hp_prev * 0.82;
                hp_prev = nz;
                hp * (0.65 + 0.35 * (1.0 - u))
            }
            Sfx::Quill => {
                let snap = (TAU * (980.0 - 520.0 * u) * t).sin() * 0.55;
                let nz = noise(&mut rng);
                let hp = nz - hp_prev * 0.7;
                hp_prev = nz;
                snap + hp * 0.45 * (1.0 - u)
            }
            Sfx::Impact => {
                let thump = (TAU * (135.0 * (1.0 - 0.6 * u)) * t).sin() * 0.7;
                let nz = noise(&mut rng);
                lp += 0.4 * (nz - lp);
                thump + lp * 0.5 * (1.0 - u)
            }
            Sfx::Purr => {
                let beat = 0.5 + 0.5 * (TAU * 24.0 * t).sin();
                ((TAU * 52.0 * t).sin() * 0.65 + (TAU * 104.0 * t).sin() * 0.25) * beat
            }
        };
        out.push((raw * env * vol).clamp(-0.85, 0.85));
    }
    out
}
