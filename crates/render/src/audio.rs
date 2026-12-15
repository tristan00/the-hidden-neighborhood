//! Sound effects synthesised at start from the recipes in defs/render/audio.toml (no sound files):
//! each a sum of layers of a gliding wave or filtered noise under an attack and an exponential
//! decay. World sounds use equal-power stereo panning, distance attenuation, and indoor/outdoor
//! muffling; outdoor ambient beds include gusting wind, rain, and time-of-day birds/crickets.
//! Offline frames have no audio at all.

use crate::camera::controls::{smooth, View};
use crate::defs::Defs;
use crate::light::{Conditions, Lighting};
use crate::ui::settings::Settings;
use bevy::audio::{AddAudioSource, AudioPlayer, AudioSink, AudioSinkPlayback, ChannelCount, PlaybackSettings, SampleRate, Source, Volume};
use bevy::prelude::*;
use render_kit::plane::inside;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_4, TAU};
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
    pub gust_depth: f64,
    pub rain_hz: f32,
    pub rain_gain: f32,
    pub bird_interval_s: [f64; 2],
    pub bird_gain: f32,
    pub cricket_interval_s: [f64; 2],
    pub cricket_gain: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AudioDef {
    pub sample_rate: u32,
    pub volume: f32,
    pub ambient_volume: f32,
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

/// equal-power stereo gains `(left, right)` for pan in `-1.0..=1.0` (0 = centred)
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * FRAC_PI_4;
    (angle.cos(), angle.sin())
}

/// a synthesised sound: shared mono samples rendered to stereo with equal-power pan
#[derive(Asset, TypePath, Clone)]
pub struct Synth {
    pub samples: Arc<[f32]>,
    pub rate: u32,
    pub pan: f32,
}

pub struct Playing {
    samples: Arc<[f32]>,
    rate: u32,
    left: f32,
    right: f32,
    at: usize,
    chan: bool,
}

impl Iterator for Playing {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let s = *self.samples.get(self.at)?;
        if !self.chan {
            self.chan = true;
            Some(s * self.left)
        } else {
            self.chan = false;
            self.at += 1;
            Some(s * self.right)
        }
    }
}

impl Source for Playing {
    fn current_span_len(&self) -> Option<usize> {
        let frames = self.samples.len().saturating_sub(self.at);
        Some(frames * 2 - usize::from(self.chan && frames > 0))
    }
    fn channels(&self) -> ChannelCount {
        ChannelCount::new(2).unwrap_or(ChannelCount::MIN)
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
        let (left, right) = pan_gains(self.pan);
        Playing { samples: self.samples.clone(), rate: self.rate, left, right, at: 0, chan: false }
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

/// gentle organic wind gust multiplier around 1.0
pub fn wind_gust(t: f64, depth: f64) -> f64 {
    1.0 + depth.clamp(0.0, 0.5) * (0.6 * (t * 0.23).sin() + 0.4 * (t * 0.61 + 1.3).sin())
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

/// outdoor daytime birdsong or evening/night crickets: cue prefix, attenuated gain, and interval range
pub fn wildlife_ambient(sun_elev: f64, wet: f64, altitude_m: f64, indoor: bool, a: &AmbientDef) -> Option<(&'static str, f32, [f64; 2])> {
    let ceiling = (a.wind_alt_m * 0.6).max(1.0);
    if wet > 0.35 || altitude_m >= ceiling {
        return None;
    }
    let muffle = if indoor { a.indoor_gain } else { 1.0 };
    let alt_fade = (1.0 - altitude_m.max(0.0) / ceiling).clamp(0.0, 1.0) as f32;
    if sun_elev > -2.0 {
        Some(("bird", (a.bird_gain * muffle * alt_fade).clamp(0.0, 1.0), a.bird_interval_s))
    } else {
        Some(("cricket", (a.cricket_gain * muffle * alt_fade).clamp(0.0, 1.0), a.cricket_interval_s))
    }
}

/// stereo pan (-1 left .. +1 right) for a world sound relative to the camera eye and compass yaw (deg)
pub fn stereo_pan(source: [f64; 3], eye: [f64; 3], yaw_deg: f64) -> f32 {
    let dx = source[0] - eye[0];
    let dy = source[1] - eye[1];
    let dist = dx.hypot(dy);
    if dist < 0.25 {
        return 0.0;
    }
    let y = yaw_deg.to_radians();
    // compass bearing 0 = north [0, 1], 90 = east [1, 0], so right is [cos(yaw), -sin(yaw)]
    let dot_right = (dx * y.cos() - dy * y.sin()) / dist;
    let ramp = (dist / 1.5).min(1.0);
    (dot_right * ramp * 0.85).clamp(-1.0, 1.0) as f32
}

/// surface- and locomotion-aware footstep cue name for a moving body
pub fn step_cue(map: &map::schema::Map, p: [f64; 2], indoor: bool, mode: sim::body::Mode, wet: f64) -> &'static str {
    match mode {
        sim::body::Mode::Swim => return "splash",
        sim::body::Mode::Climb { .. } => return "climb",
        _ => {}
    }
    if indoor {
        return "step_indoor";
    }
    if wet > 0.25 {
        return "step_wet";
    }
    let soft = map.surfaces.iter().any(|s| {
        matches!(
            s.kind.as_str(),
            "grass" | "soil" | "park" | "garden" | "meadow" | "wood" | "forest" | "sand" | "mud" | "lawn" | "verge" | "shrub" | "turf" | "dirt"
        ) && inside(&s.rings, p)
    });
    if soft { "step_soft" } else { "step" }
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
    next_wildlife: f64,
    seq: u32,
}

/// synthesised sound sample buffers and lazily cached pan-bucketed Bevy handles
#[derive(Resource, Default)]
pub struct Sounds {
    pub rate: u32,
    pub buffers: BTreeMap<String, Arc<[f32]>>,
    pub handles: BTreeMap<(String, i8), Handle<Synth>>,
}

impl Sounds {
    fn handle(&mut self, name: &str, pan: f32, assets: &mut Assets<Synth>) -> Option<Handle<Synth>> {
        let bucket = (pan.clamp(-1.0, 1.0) * 4.0).round() as i8;
        let key = (name.to_string(), bucket);
        if let Some(h) = self.handles.get(&key) {
            return Some(h.clone());
        }
        let samples = self.buffers.get(name)?.clone();
        let h = assets.add(Synth { samples, rate: self.rate, pan: bucket as f32 / 4.0 });
        self.handles.insert(key, h.clone());
        Some(h)
    }
}

/// last play time per sound name, to prevent burst clipping, plus a counter for pitch variation
#[derive(Resource, Default)]
struct Cooldowns {
    last: BTreeMap<String, f64>,
    counter: u32,
}

/// play a sound by name with a relative gain (0..=1) and stereo pan (-1..=1)
#[derive(Message, Clone)]
pub struct Play {
    pub name: String,
    pub gain: f32,
    pub jitter: bool,
    pub pan: f32,
}

impl Play {
    pub fn ui(name: &str) -> Play {
        Play { name: name.into(), gain: 1.0, jitter: false, pan: 0.0 }
    }
    pub fn world(name: &str, gain: f32) -> Play {
        Play { name: name.into(), gain, jitter: true, pan: 0.0 }
    }
    pub fn world_panned(name: &str, gain: f32, pan: f32) -> Play {
        Play { name: name.into(), gain, jitter: true, pan: pan.clamp(-1.0, 1.0) }
    }
}

fn build(mut commands: Commands, defs: Res<Defs>, mut assets: ResMut<Assets<Synth>>, mut sounds: ResMut<Sounds>) {
    let a = &defs.audio;
    sounds.rate = a.sample_rate;
    for (name, r) in &a.sound {
        let samples: Arc<[f32]> = synth(r, a.sample_rate, a.fade_out_s).into();
        let h = assets.add(Synth { samples: samples.clone(), rate: a.sample_rate, pan: 0.0 });
        sounds.buffers.insert(name.clone(), samples);
        sounds.handles.insert((name.clone(), 0), h);
    }
    let amb = &a.ambient;
    let wind = assets.add(Synth { samples: synth_loop(amb.wind_hz, amb.length_s, amb.fade_s, a.sample_rate, 101).into(), rate: a.sample_rate, pan: 0.0 });
    let rain = assets.add(Synth { samples: synth_loop(amb.rain_hz, amb.length_s, amb.fade_s, a.sample_rate, 211).into(), rate: a.sample_rate, pan: 0.0 });
    commands.spawn((AudioPlayer(wind), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), AmbientBed::Wind));
    commands.spawn((AudioPlayer(rain), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), AmbientBed::Rain));
}

#[allow(clippy::too_many_arguments)]
fn play(
    mut msgs: MessageReader<Play>,
    mut sounds: ResMut<Sounds>,
    mut assets: ResMut<Assets<Synth>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    time: Res<Time<Real>>,
    mut cd: ResMut<Cooldowns>,
    mut commands: Commands,
) {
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
        match sounds.handle(&msg.name, msg.pan, &mut assets) {
            Some(h) => {
                cd.last.insert(msg.name.clone(), now);
                cd.counter = cd.counter.wrapping_add(1);
                let speed = if msg.jitter { pitch_speed(cd.counter, defs.audio.pitch_jitter) } else { 1.0 };
                commands.spawn((AudioPlayer(h), PlaybackSettings::DESPAWN.with_volume(Volume::Linear(vol)).with_speed(speed)));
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
    lighting: Res<Lighting>,
    view: Res<View>,
    play_res: Option<Res<crate::play::Play>>,
    time: Res<Time<Real>>,
    mut state: ResMut<AmbientState>,
    mut sinks: Query<(&AmbientBed, &mut AudioSink)>,
    mut sound: MessageWriter<Play>,
) {
    let master = settings.volume.clamp(0.0, 1.0) as f32;
    let amb_vol = settings.ambient_volume.clamp(0.0, 1.0) as f32;
    let level = master * amb_vol;
    let paused = play_res.as_ref().is_some_and(|p| p.paused);
    let indoor = play_res.as_ref().is_some_and(|p| p.indoor());
    let eye = view.cam.eye(defs.camera.top_height);
    let alt = (eye[2] - view.cam.ground).max(0.0);
    let now = time.elapsed_secs_f64();
    let (tw, tr) = if paused || level <= 0.0 {
        (0.0, 0.0)
    } else {
        let (w, r) = ambient_gains(conditions.weather.wind, conditions.weather.wet, alt, indoor, &defs.audio.ambient);
        let gust = wind_gust(now, defs.audio.ambient.gust_depth) as f32;
        ((w * gust * level).clamp(0.0, 1.0), (r * level).clamp(0.0, 1.0))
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
    // sparse outdoor wildlife ambience (daytime birds, evening/night crickets)
    if paused || level <= 0.0 {
        return;
    }
    if let Some((kind, gain, [lo, hi])) = wildlife_ambient(lighting.elevation, conditions.weather.wet, alt, indoor, &defs.audio.ambient) {
        if state.next_wildlife == 0.0 {
            state.next_wildlife = now + lo * 0.6;
        } else if now >= state.next_wildlife {
            state.seq = state.seq.wrapping_add(1);
            let u = crate::material::noise_sample(state.seq as i32, 3571) as f64;
            let pan = (crate::material::noise_sample(state.seq as i32, 6199) * 2.0 - 1.0) * 0.7;
            let cue = if kind == "bird" {
                if state.seq.is_multiple_of(2) { "bird_a" } else { "bird_b" }
            } else {
                "cricket"
            };
            sound.write(Play::world_panned(cue, (gain * amb_vol).clamp(0.0, 1.0), pan));
            state.next_wildlife = now + lo + (hi - lo).max(0.0) * u;
        }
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
        assert!(a.sound.len() >= 25);
        for (name, r) in &a.sound {
            let buf = synth(r, a.sample_rate, a.fade_out_s);
            assert!(!buf.is_empty(), "{name} empty");
            assert!(buf.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)), "{name} out of range");
        }
    }

    #[test]
    fn stereo_panning_and_equal_power_decoder() {
        // facing north (yaw = 0): east (+x) pans right (+), west (-x) pans left (-), straight ahead = 0
        let eye = [0.0, 0.0, 1.6];
        assert!(stereo_pan([10.0, 0.0, 1.6], eye, 0.0) > 0.7);
        assert!(stereo_pan([-10.0, 0.0, 1.6], eye, 0.0) < -0.7);
        assert!(stereo_pan([0.0, 10.0, 1.6], eye, 0.0).abs() < 1e-5);
        assert_eq!(stereo_pan([0.0, 0.0, 1.6], eye, 0.0), 0.0);
        // facing east (yaw = 90): south (-y) is to the right (+)
        assert!(stereo_pan([0.0, -10.0, 1.6], eye, 90.0) > 0.7);

        let (lc, rc) = pan_gains(0.0);
        assert!((lc - rc).abs() < 1e-5 && (lc * lc + rc * rc - 1.0).abs() < 1e-5);
        let (ll, rl) = pan_gains(-1.0);
        assert!((ll - 1.0).abs() < 1e-5 && rl.abs() < 1e-5);
        let s = Synth { samples: vec![1.0, -0.5].into(), rate: 44100, pan: 1.0 };
        let dec = bevy::audio::Decodable::decoder(&s);
        assert_eq!(dec.channels().get(), 2);
        let out: Vec<f32> = dec.collect();
        assert_eq!(out.len(), 4);
        assert!(out[0].abs() < 1e-5 && (out[1] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn surface_step_and_wildlife_ambience() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let a: AudioDef = map::defs::load("render/audio").expect("audio.toml loads");
        let mut m = map::schema::Map::default();
        m.surfaces.push(map::schema::Surface {
            kind: "grass".into(),
            rings: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]]],
            ..Default::default()
        });
        assert_eq!(step_cue(&m, [5.0, 5.0], false, sim::body::Mode::Ground, 0.0), "step_soft");
        assert_eq!(step_cue(&m, [20.0, 20.0], false, sim::body::Mode::Ground, 0.0), "step");
        assert_eq!(step_cue(&m, [20.0, 20.0], true, sim::body::Mode::Ground, 0.0), "step_indoor");
        assert_eq!(step_cue(&m, [20.0, 20.0], false, sim::body::Mode::Ground, 0.5), "step_wet");
        assert_eq!(step_cue(&m, [5.0, 5.0], false, sim::body::Mode::Swim, 0.0), "splash");
        assert_eq!(step_cue(&m, [5.0, 5.0], false, sim::body::Mode::Climb { solid: 0, normal: [1.0, 0.0], up: true }, 0.0), "climb");

        assert_eq!(wildlife_ambient(20.0, 0.0, 1.6, false, &a.ambient).map(|x| x.0), Some("bird"));
        assert_eq!(wildlife_ambient(-10.0, 0.0, 1.6, false, &a.ambient).map(|x| x.0), Some("cricket"));
        assert!(wildlife_ambient(20.0, 0.8, 1.6, false, &a.ambient).is_none());
        assert!(wildlife_ambient(20.0, 0.0, 100.0, false, &a.ambient).is_none());
        let g = wind_gust(3.0, a.ambient.gust_depth);
        assert!(g > 0.5 && g < 1.5);
    }
}
