//! Sound effects synthesised at start from the recipes in defs/render/audio.toml (no sound files):
//! each a sum of layers of a gliding wave or filtered noise under an attack and an exponential
//! decay. The window plays them by name (a `Play` message); the game's events will too. Offline
//! frames have no audio at all.

use crate::defs::Defs;
use bevy::audio::{AddAudioSource, AudioPlayer, ChannelCount, PlaybackSettings, SampleRate, Source};
use bevy::prelude::*;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::Duration;

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Wave {
    Sine,
    Square,
    Saw,
    Noise,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub wave: Wave,
    pub freq: [f32; 2],
    pub length: f32,
    pub attack: f32,
    pub decay: f32,
    pub gain: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub layer: Vec<Layer>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AudioDef {
    pub sample_rate: u32,
    pub volume: f32,
    pub sound: BTreeMap<String, Recipe>,
}

/// a synthesised sound: mono samples at a rate
#[derive(Asset, TypePath, Clone)]
pub struct Synth {
    pub samples: Arc<[f32]>,
    pub rate: u32,
}

pub struct Playing {
    samples: Arc<[f32]>,
    rate: u32,
    at: usize,
}

impl Iterator for Playing {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let s = self.samples.get(self.at).copied();
        self.at += 1;
        s
    }
}

impl Source for Playing {
    fn current_span_len(&self) -> Option<usize> {
        Some(self.samples.len().saturating_sub(self.at))
    }
    fn channels(&self) -> ChannelCount {
        ChannelCount::MIN
    }
    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(self.rate).unwrap_or(SampleRate::MIN)
    }
    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(self.samples.len() as f64 / self.rate.max(1) as f64))
    }
}

impl bevy::audio::Decodable for Synth {
    type Decoder = Playing;
    fn decoder(&self) -> Playing {
        Playing { samples: self.samples.clone(), rate: self.rate, at: 0 }
    }
}

/// a sound's samples from its recipe
pub fn synth(r: &Recipe, rate: u32, volume: f32) -> Vec<f32> {
    let len = r.layer.iter().map(|l| l.length).fold(0.0, f32::max);
    let n = (len * rate as f32).ceil() as usize;
    let mut out = vec![0.0f32; n];
    for (k, l) in r.layer.iter().enumerate() {
        let (mut phase, mut low) = (0.0f32, 0.0f32);
        let steps = (l.length * rate as f32) as usize;
        for (i, o) in out.iter_mut().enumerate().take(steps.min(n)) {
            let t = i as f32 / rate as f32;
            let f = l.freq[0] + (l.freq[1] - l.freq[0]) * t / l.length.max(f32::EPSILON);
            phase = (phase + f / rate as f32).fract();
            let v = match l.wave {
                Wave::Sine => (TAU * phase).sin(),
                Wave::Square => {
                    if phase < 0.5 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                Wave::Saw => 2.0 * phase - 1.0,
                Wave::Noise => {
                    // white noise through a one-pole low-pass at f
                    let white = crate::material::noise_sample(i as i32, k as i32) * 2.0 - 1.0;
                    let a = 1.0 - (-TAU * f / rate as f32).exp();
                    low += a * (white - low);
                    low
                }
            };
            let env = (t / l.attack.max(f32::EPSILON)).min(1.0) * (-t / l.decay.max(f32::EPSILON)).exp();
            *o += v * env * l.gain * volume;
        }
    }
    for s in &mut out {
        *s = s.clamp(-1.0, 1.0);
    }
    out
}

/// the synthesised sounds, by name
#[derive(Resource, Default)]
pub struct Sounds(pub BTreeMap<String, Handle<Synth>>);

/// play a sound by name
#[derive(Message, Clone)]
pub struct Play(pub String);

fn build(defs: Res<Defs>, mut assets: ResMut<Assets<Synth>>, mut sounds: ResMut<Sounds>) {
    let a = &defs.audio;
    for (name, r) in &a.sound {
        let s = Synth { samples: synth(r, a.sample_rate, a.volume).into(), rate: a.sample_rate };
        sounds.0.insert(name.clone(), assets.add(s));
    }
}

fn play(mut msgs: MessageReader<Play>, sounds: Res<Sounds>, mut commands: Commands) {
    for Play(name) in msgs.read() {
        match sounds.0.get(name) {
            Some(h) => {
                commands.spawn((AudioPlayer(h.clone()), PlaybackSettings::DESPAWN));
            }
            None => eprintln!("no sound {name} in defs/render/audio.toml"),
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_audio_source::<Synth>().init_resource::<Sounds>().add_message::<Play>().add_systems(Startup, build).add_systems(Update, play);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_recipe_makes_a_bounded_sound() {
        map::defs::init(&map::defs::test_root());
        let d: AudioDef = map::defs::load("render/audio").unwrap();
        for (name, r) in &d.sound {
            let s = synth(r, d.sample_rate, d.volume);
            let len = r.layer.iter().map(|l| l.length).fold(0.0, f32::max);
            assert_eq!(s.len(), (len * d.sample_rate as f32).ceil() as usize, "{name}");
            assert!(s.iter().all(|v| v.abs() <= 1.0) && s.iter().any(|v| v.abs() > 0.01), "{name}");
        }
        let p = Synth { samples: vec![0.5; 10].into(), rate: d.sample_rate }.decoder();
        assert_eq!(p.count(), 10);
    }
}
