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
    Drink,
    Chatter,
    Bite,
    Alert,
    Trick,
    Success,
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
        Sfx::BinCrash => (0.38, 0.26),
        Sfx::LidClank => (0.14, 0.18),
        Sfx::Rummage => (0.22, 0.14),
        Sfx::Eat => (0.15, 0.15),
        Sfx::Drink => (0.18, 0.14),
        Sfx::Chatter => (0.20, 0.20),
        Sfx::Bite => (0.13, 0.22),
        Sfx::Alert => (0.24, 0.22),
        Sfx::Trick => (0.30, 0.18),
        Sfx::Success => (0.34, 0.18),
    };
    let n = (RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = 0x51A7_1234u32 ^ (sfx as u32 * 0x9E37_79B9);
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let u = i as f32 / n as f32;
        let env = (u * 18.0).min(1.0) * (1.0 - u).powf(1.6);
        let raw = match sfx {
            Sfx::BinCrash => {
                let nz = noise(&mut rng);
                lp += 0.22 * (nz - lp);
                let metal = (TAU * (110.0 + 35.0 * (1.0 - u)) * t).sin() * 0.5 + (TAU * 245.0 * t).sin() * 0.3;
                lp * 0.7 + metal * (1.0 - u)
            }
            Sfx::LidClank => (TAU * 320.0 * t).sin() * 0.6 + (TAU * 580.0 * t).sin() * 0.4 + noise(&mut rng) * 0.15,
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
            Sfx::Drink => {
                let f = 380.0 + 220.0 * (TAU * 9.0 * t).sin().abs();
                (TAU * f * t).sin() * 0.6 + noise(&mut rng) * 0.12
            }
            Sfx::Chatter => {
                let pulse = ((t * 28.0).sin() > 0.0) as u8 as f32;
                let f = 620.0 + 260.0 * (1.0 - u);
                (TAU * f * t).sin() * pulse
            }
            Sfx::Bite => {
                let f = 180.0 * (1.0 - 0.5 * u);
                (TAU * f * t).sin() * 0.65 + noise(&mut rng) * 0.35
            }
            Sfx::Alert => {
                let f = if u < 0.45 { 520.0 } else { 780.0 };
                (TAU * f * t).sin()
            }
            Sfx::Trick => {
                let f = if u < 0.33 { 523.25 } else if u < 0.66 { 659.25 } else { 783.99 };
                (TAU * f * t).sin()
            }
            Sfx::Success => {
                let f = if u < 0.5 { 440.0 } else { 659.25 };
                (TAU * f * t).sin() * 0.7 + (TAU * f * 1.5 * t).sin() * 0.3
            }
        };
        out.push((raw * env * vol).clamp(-0.9, 0.9));
    }
    out
}
