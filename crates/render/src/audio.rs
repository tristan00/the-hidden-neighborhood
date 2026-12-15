//! Sound effects synthesised at start from the recipes in defs/render/audio.toml (no sound files):
//! each a sum of layers of a gliding wave or filtered noise under an attack and an exponential
//! decay. The window plays them by name (a `Play` message); the game's events will too. Offline
//! frames have no audio at all.

use crate::defs::Defs;
use crate::ui::settings::Settings;
use bevy::audio::{AddAudioSource, AudioPlayer, ChannelCount, PlaybackSettings, SampleRate, Source, Volume};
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
    pub fade_out_s: f32,
    pub ref_dist_m: f64,
    pub hearing_m: f64,
    pub cooldown_s: f64,
    pub step_interval_s: BTreeMap<String, f64>,
    pub step_gain: BTreeMap<String, f32>,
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

/// a sound's samples from its recipe at unit master gain, with a short fade-out to avoid end pops
pub fn synth(r: &Recipe, rate: u32, fade_out_s: f32) -> Vec<f32> {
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
            let tail = if fade_out_s > 0.0 { ((l.length - t) / fade_out_s).clamp(0.0, 1.0) } else { 1.0 };
            let env = (t / l.attack.max(f32::EPSILON)).min(1.0) * (-t / l.decay.max(f32::EPSILON)).exp() * tail;
            *o += v * env * l.gain;
        }
    }
    for s in &mut out {
        *s = s.clamp(-1.0, 1.0);
    }
    out
}

/// distance attenuation (0..=1) for a world sound `dist` m from the camera
pub fn attenuation(dist: f64, ref_dist: f64, hearing: f64) -> f32 {
    if dist >= hearing || hearing <= 0.0 {
        return 0.0;
    }
    let ref_d = ref_dist.max(f64::EPSILON);
    ((ref_d / dist.max(ref_d)) * (1.0 - dist / hearing)).clamp(0.0, 1.0) as f32
}

/// the synthesised sounds, by name
#[derive(Resource, Default)]
pub struct Sounds(pub BTreeMap<String, Handle<Synth>>);

/// last play time per sound name, to prevent burst clipping
#[derive(Resource, Default)]
struct Cooldowns(BTreeMap<String, f64>);

/// play a sound by name with a relative gain (0..=1)
#[derive(Message, Clone)]
pub struct Play {
    pub name: String,
    pub gain: f32,
}

impl Play {
    pub fn ui(name: &str) -> Play {
        Play { name: name.into(), gain: 1.0 }
    }
    pub fn world(name: &str, gain: f32) -> Play {
        Play { name: name.into(), gain }
    }
}

fn build(defs: Res<Defs>, mut assets: ResMut<Assets<Synth>>, mut sounds: ResMut<Sounds>) {
    let a = &defs.audio;
    for (name, r) in &a.sound {
        let s = Synth { samples: synth(r, a.sample_rate, a.fade_out_s).into(), rate: a.sample_rate };
        sounds.0.insert(name.clone(), assets.add(s));
    }
}

fn play(mut msgs: MessageReader<Play>, sounds: Res<Sounds>, defs: Res<Defs>, settings: Res<Settings>, time: Res<Time<Real>>, mut cd: ResMut<Cooldowns>, mut commands: Commands) {
    let master = settings.volume.clamp(0.0, 1.0) as f32;
    let now = time.elapsed_secs_f64();
    for msg in msgs.read() {
        let vol = (master * msg.gain).clamp(0.0, 1.0);
        if vol <= 0.0 {
            continue;
        }
        if cd.0.get(&msg.name).is_some_and(|t| now - *t < defs.audio.cooldown_s) {
            continue;
        }
        match sounds.0.get(&msg.name) {
            Some(h) => {
                cd.0.insert(msg.name.clone(), now);
                commands.spawn((AudioPlayer(h.clone()), PlaybackSettings::DESPAWN.with_volume(Volume::Linear(vol))));
            }
            None => eprintln!("no sound {} in defs/render/audio.toml", msg.name),
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_audio_source::<Synth>().init_resource::<Sounds>().init_resource::<Cooldowns>().add_message::<Play>().add_systems(Startup, build).add_systems(Update, play);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synth_fades_out_cleanly_and_stays_bounded() {
        let r = Recipe { layer: vec![Layer { wave: Wave::Sine, freq: [440.0, 440.0], length: 0.1, attack: 0.005, decay: 1.0, gain: 0.8 }] };
        let s = synth(&r, 44100, 0.008);
        assert_eq!(s.len(), 4410);
        assert!(s.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)));
        assert!(s.last().copied().unwrap().abs() < 0.02);
    }

    #[test]
    fn attenuation_behaves_monotonically() {
        assert!((attenuation(0.0, 3.0, 45.0) - 1.0).abs() < 1e-6);
        assert!(attenuation(10.0, 3.0, 45.0) > attenuation(25.0, 3.0, 45.0));
        assert_eq!(attenuation(45.0, 3.0, 45.0), 0.0);
        assert_eq!(attenuation(80.0, 3.0, 45.0), 0.0);
    }

    #[test]
    fn all_audio_recipes_load_and_synthesise() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let a: AudioDef = map::defs::load("render/audio").expect("audio.toml loads");
        assert!(a.sound.len() >= 12);
        for (name, r) in &a.sound {
            let buf = synth(r, a.sample_rate, a.fade_out_s);
            assert!(!buf.is_empty(), "{name} empty");
            assert!(buf.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)), "{name} out of range");
        }
    }
}
