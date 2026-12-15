//! Sound effects synthesised at start from the recipes in defs/render/audio.toml (no sound files):
//! each a sum of layers of a gliding wave or filtered noise under an attack and an exponential
//! decay. The window plays them by name (a `Play` message); the game's events will too. Offline
//! frames have no audio at all.

use crate::camera::controls::{smooth, View};
use crate::defs::Defs;
use crate::light::Conditions;
use crate::ui::settings::Settings;
use bevy::audio::{AddAudioSource, AudioPlayer, AudioSink, AudioSinkPlayback, ChannelCount, PlaybackSettings, SampleRate, Source, Volume};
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
pub struct AmbientDef {
    pub length_s: f32,
    pub fade_s: f32,
    pub indoor_gain: f32,
    pub wind_hz: f32,
    pub wind_ref_ms: f64,
    pub wind_alt_m: f64,
    pub wind_gain: f32,
    pub rain_hz: f32,
    pub rain_gain: f32,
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
    pub pitch_jitter: f32,
    pub step_interval_s: BTreeMap<String, f64>,
    pub step_gain: BTreeMap<String, f32>,
    pub ambient: AmbientDef,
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

/// a seamless loopable low-pass filtered noise bed: two-pole smoothed white noise cross-faded
/// across the loop boundary so repeating it produces no clicks
pub fn synth_loop(cutoff_hz: f32, length_s: f32, fade_s: f32, rate: u32, seed: i32) -> Vec<f32> {
    let n = (length_s * rate as f32).ceil().max(1.0) as usize;
    let fade = ((fade_s * rate as f32).round() as usize).min(n / 2);
    let total = n + fade;
    let a = 1.0 - (-TAU * cutoff_hz / rate.max(1) as f32).exp();
    let (mut l1, mut l2) = (0.0f32, 0.0f32);
    let mut raw = vec![0.0f32; total];
    for (i, slot) in raw.iter_mut().enumerate() {
        let white = crate::material::noise_sample(i as i32, seed) * 2.0 - 1.0;
        l1 += a * (white - l1);
        l2 += a * (l1 - l2);
        *slot = l2;
    }
    let mut out = raw[..n].to_vec();
    for i in 0..fade {
        let t = i as f32 / fade.max(1) as f32;
        out[i] = out[i] * t + raw[n + i] * (1.0 - t);
    }
    let peak = out.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    if peak > 1e-4 {
        let norm = 0.8 / peak;
        for s in &mut out {
            *s = (*s * norm).clamp(-1.0, 1.0);
        }
    }
    out
}

/// target (wind, rain) ambient bed gains (0..=1) from weather, height over ground, and indoor state
pub fn ambient_gains(wind_ms: f64, wet: f64, altitude_m: f64, indoor: bool, a: &AmbientDef) -> (f32, f32) {
    let wind_share = (wind_ms.max(0.0) / a.wind_ref_ms.max(f64::EPSILON)).clamp(0.0, 1.0);
    let alt_boost = (altitude_m.max(0.0) / a.wind_alt_m.max(f64::EPSILON)).clamp(0.0, 1.0) * 0.45;
    let wind_level = (0.15 + 0.85 * wind_share + alt_boost).clamp(0.0, 1.0) as f32 * a.wind_gain;
    let rain_level = wet.clamp(0.0, 1.0) as f32 * a.rain_gain;
    let muffle = if indoor { a.indoor_gain } else { 1.0 };
    ((wind_level * muffle).clamp(0.0, 1.0), (rain_level * muffle).clamp(0.0, 1.0))
}

/// distance attenuation (0..=1) for a world sound `dist` m from the camera
pub fn attenuation(dist: f64, ref_dist: f64, hearing: f64) -> f32 {
    if dist >= hearing || hearing <= 0.0 {
        return 0.0;
    }
    let ref_d = ref_dist.max(f64::EPSILON);
    ((ref_d / dist.max(ref_d)) * (1.0 - dist / hearing)).clamp(0.0, 1.0) as f32
}

/// deterministic slight playback speed variation for world sounds
pub fn pitch_speed(step: u32, jitter: f32) -> f32 {
    if jitter <= 0.0 {
        return 1.0;
    }
    let u = crate::material::noise_sample(step as i32, 7919) * 2.0 - 1.0;
    (1.0 + u * jitter).clamp(0.5, 2.0)
}

#[derive(Component, Clone, Copy)]
enum AmbientBed {
    Wind,
    Rain,
}

#[derive(Resource, Default)]
struct AmbientState {
    wind: f64,
    rain: f64,
}

/// the synthesised sounds, by name
#[derive(Resource, Default)]
pub struct Sounds(pub BTreeMap<String, Handle<Synth>>);

/// last play time per sound name, to prevent burst clipping, plus a counter for pitch variation
#[derive(Resource, Default)]
struct Cooldowns {
    last: BTreeMap<String, f64>,
    counter: u32,
}

/// play a sound by name with a relative gain (0..=1)
#[derive(Message, Clone)]
pub struct Play {
    pub name: String,
    pub gain: f32,
    pub jitter: bool,
}

impl Play {
    pub fn ui(name: &str) -> Play {
        Play { name: name.into(), gain: 1.0, jitter: false }
    }
    pub fn world(name: &str, gain: f32) -> Play {
        Play { name: name.into(), gain, jitter: true }
    }
}

fn build(mut commands: Commands, defs: Res<Defs>, mut assets: ResMut<Assets<Synth>>, mut sounds: ResMut<Sounds>) {
    let a = &defs.audio;
    for (name, r) in &a.sound {
        let s = Synth { samples: synth(r, a.sample_rate, a.fade_out_s).into(), rate: a.sample_rate };
        sounds.0.insert(name.clone(), assets.add(s));
    }
    let amb = &a.ambient;
    let wind = assets.add(Synth { samples: synth_loop(amb.wind_hz, amb.length_s, amb.fade_s, a.sample_rate, 101).into(), rate: a.sample_rate });
    let rain = assets.add(Synth { samples: synth_loop(amb.rain_hz, amb.length_s, amb.fade_s, a.sample_rate, 211).into(), rate: a.sample_rate });
    commands.spawn((AudioPlayer(wind), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), AmbientBed::Wind));
    commands.spawn((AudioPlayer(rain), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), AmbientBed::Rain));
}

fn play(mut msgs: MessageReader<Play>, sounds: Res<Sounds>, defs: Res<Defs>, settings: Res<Settings>, time: Res<Time<Real>>, mut cd: ResMut<Cooldowns>, mut commands: Commands) {
    let master = settings.volume.clamp(0.0, 1.0) as f32;
    let now = time.elapsed_secs_f64();
    for msg in msgs.read() {
        let vol = (master * msg.gain).clamp(0.0, 1.0);
        if vol <= 0.0 {
            continue;
        }
        if cd.last.get(&msg.name).is_some_and(|t| now - *t < defs.audio.cooldown_s) {
            continue;
        }
        match sounds.0.get(&msg.name) {
            Some(h) => {
                cd.last.insert(msg.name.clone(), now);
                cd.counter = cd.counter.wrapping_add(1);
                let speed = if msg.jitter { pitch_speed(cd.counter, defs.audio.pitch_jitter) } else { 1.0 };
                commands.spawn((AudioPlayer(h.clone()), PlaybackSettings::DESPAWN.with_volume(Volume::Linear(vol)).with_speed(speed)));
            }
            None => eprintln!("no sound {} in defs/render/audio.toml", msg.name),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn update_ambient(
    defs: Res<Defs>,
    settings: Res<Settings>,
    conditions: Res<Conditions>,
    view: Res<View>,
    play_res: Option<Res<crate::play::Play>>,
    time: Res<Time<Real>>,
    mut state: ResMut<AmbientState>,
    mut sinks: Query<(&AmbientBed, &mut AudioSink)>,
) {
    let master = settings.volume.clamp(0.0, 1.0) as f32;
    let paused = play_res.as_ref().is_some_and(|p| p.paused);
    let indoor = play_res.as_ref().is_some_and(|p| p.indoor());
    let eye = view.cam.eye(defs.camera.top_height);
    let alt = (eye[2] - view.cam.ground).max(0.0);
    let (tw, tr) = if paused || master <= 0.0 {
        (0.0, 0.0)
    } else {
        let (w, r) = ambient_gains(conditions.weather.wind, conditions.weather.wet, alt, indoor, &defs.audio.ambient);
        (w * master, r * master)
    };
    let dt = time.delta_secs_f64();
    state.wind = smooth(state.wind, tw as f64, 0.25, dt);
    state.rain = smooth(state.rain, tr as f64, 0.25, dt);
    for (bed, mut sink) in &mut sinks {
        let v = match bed {
            AmbientBed::Wind => state.wind as f32,
            AmbientBed::Rain => state.rain as f32,
        };
        sink.set_volume(Volume::Linear(v.clamp(0.0, 1.0)));
    }
}

pub fn plugin(app: &mut App) {
    app.add_audio_source::<Synth>()
        .init_resource::<Sounds>()
        .init_resource::<Cooldowns>()
        .init_resource::<AmbientState>()
        .add_message::<Play>()
        .add_systems(Startup, build)
        .add_systems(Update, (play, update_ambient));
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
    fn synth_loop_is_bounded_and_seamless() {
        let s = synth_loop(320.0, 1.0, 0.1, 44100, 101);
        assert_eq!(s.len(), 44100);
        assert!(s.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)));
        let seam = (s[0] - s[s.len() - 1]).abs();
        assert!(seam < 0.15, "loop seam jump too large: {seam}");
    }

    #[test]
    fn ambient_gains_respond_to_weather_altitude_and_indoor() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let a: AudioDef = map::defs::load("render/audio").expect("audio.toml loads");
        let (w_calm, r_dry) = ambient_gains(0.0, 0.0, 1.6, false, &a.ambient);
        let (w_windy, r_rain) = ambient_gains(12.0, 1.0, 1.6, false, &a.ambient);
        let (w_high, _) = ambient_gains(2.0, 0.0, 60.0, false, &a.ambient);
        let (w_in, r_in) = ambient_gains(12.0, 1.0, 1.6, true, &a.ambient);
        assert!(w_calm > 0.0 && w_windy > w_calm);
        assert!(w_high > w_calm);
        assert_eq!(r_dry, 0.0);
        assert!(r_rain > 0.0);
        assert!(w_in < w_windy && r_in < r_rain);
    }

    #[test]
    fn attenuation_behaves_monotonically() {
        assert!((attenuation(0.0, 3.0, 45.0) - 1.0).abs() < 1e-6);
        assert!(attenuation(10.0, 3.0, 45.0) > attenuation(25.0, 3.0, 45.0));
        assert_eq!(attenuation(45.0, 3.0, 45.0), 0.0);
        assert_eq!(attenuation(80.0, 3.0, 45.0), 0.0);
    }

    #[test]
    fn pitch_variation_stays_near_unity() {
        assert_eq!(pitch_speed(1, 0.0), 1.0);
        for k in 0..20 {
            let s = pitch_speed(k, 0.08);
            assert!((0.92..=1.08).contains(&s), "speed {s} out of expected jitter range");
        }
    }

    #[test]
    fn all_audio_recipes_load_and_synthesise() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let a: AudioDef = map::defs::load("render/audio").expect("audio.toml loads");
        assert!(a.sound.len() >= 14);
        for (name, r) in &a.sound {
            let buf = synth(r, a.sample_rate, a.fade_out_s);
            assert!(!buf.is_empty(), "{name} empty");
            assert!(buf.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)), "{name} out of range");
        }
    }
}
