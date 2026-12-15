//! Sound effects synthesised at start from the recipes in defs/render/audio.toml (no sound files):
//! each a sum of layers of a gliding wave or filtered noise under an attack and an exponential
//! decay. World sounds use equal-power stereo panning, distance attenuation, and indoor/outdoor
//! muffling; outdoor ambient beds include gusting wind, rain, and time-of-day birds/crickets.
//! Offline frames have no audio at all.

use crate::camera::controls::{smooth, View};
use crate::defs::Defs;
use crate::light::{Conditions, Lighting};
use crate::ui::settings::Settings;
use crate::TheMap;
use bevy::audio::{AddAudioSource, AudioPlayer, AudioSink, AudioSinkPlayback, ChannelCount, PlaybackSettings, SampleRate, Source, Volume};
use bevy::prelude::*;
use render_kit::plane::{inside, line_near};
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
    #[serde(default)]
    pub delay: f32,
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
    pub city_hz: f32,
    pub city_gain: f32,
    pub city_dist_m: f64,
    pub water_hz: f32,
    pub water_gain: f32,
    pub water_dist_m: f64,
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

/// a synthesised sound: either mono samples panned with equal-power gains (`right: None`),
/// or decorrelated stereo channels (`right: Some(...)`) for wide ambient beds
#[derive(Asset, TypePath, Clone)]
pub struct Synth {
    pub samples: Arc<[f32]>,
    pub right: Option<Arc<[f32]>>,
    pub rate: u32,
    pub pan: f32,
}

pub struct Playing {
    samples: Arc<[f32]>,
    right_samples: Option<Arc<[f32]>>,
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
            let r = self.right_samples.as_ref().and_then(|b| b.get(self.at).copied()).unwrap_or(s);
            self.at += 1;
            Some(r * self.right)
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
        let (left, right) = if self.right.is_some() { (1.0, 1.0) } else { pan_gains(self.pan) };
        Playing {
            samples: self.samples.clone(),
            right_samples: self.right.clone(),
            rate: self.rate,
            left,
            right,
            at: 0,
            chan: false,
        }
    }
}

/// a sound's samples from its recipe at unit master gain, supporting per-layer onset delays
/// and a short fade-out to avoid end pops
pub fn synth(r: &Recipe, rate: u32, fade_out_s: f32) -> Vec<f32> {
    let len = r.layer.iter().map(|l| l.delay.max(0.0) + l.length.max(0.0)).fold(0.0, f32::max);
    let n = (len * rate as f32).ceil() as usize;
    let mut out = vec![0.0f32; n];
    let inv_rate = 1.0 / rate.max(1) as f32;
    for (k, l) in r.layer.iter().enumerate() {
        let (mut phase, mut low) = (0.0f32, 0.0f32);
        let start = (l.delay.max(0.0) * rate as f32).round() as usize;
        let steps = (l.length.max(0.0) * rate as f32) as usize;
        let inv_len = 1.0 / l.length.max(f32::EPSILON);
        let inv_attack = 1.0 / l.attack.max(f32::EPSILON);
        let inv_decay = 1.0 / l.decay.max(f32::EPSILON);
        let inv_fade = if fade_out_s > 0.0 { 1.0 / fade_out_s } else { 0.0 };
        let const_freq = l.freq[0] == l.freq[1];
        let const_a = if const_freq && l.wave == Wave::Noise { 1.0 - (-TAU * l.freq[0] * inv_rate).exp() } else { 0.0 };
        let soft_a = 1.0 - (-TAU * 2800.0 * inv_rate).exp();
        for i in 0..steps {
            let idx = start + i;
            if idx >= n {
                break;
            }
            let t = i as f32 * inv_rate;
            let f = if const_freq { l.freq[0] } else { l.freq[0] + (l.freq[1] - l.freq[0]) * t * inv_len };
            phase = (phase + f * inv_rate).fract();
            let v = match l.wave {
                Wave::Sine => (TAU * phase).sin(),
                Wave::Square => {
                    // soften raw step discontinuities with a warm 2.8 kHz one-pole filter
                    let raw = if phase < 0.5 { 1.0 } else { -1.0 };
                    low += soft_a * (raw - low);
                    low
                }
                Wave::Saw => {
                    let raw = 2.0 * phase - 1.0;
                    low += soft_a * (raw - low);
                    low
                }
                Wave::Noise => {
                    // white noise through a one-pole low-pass at f
                    let white = crate::material::noise_sample(i as i32, k as i32) * 2.0 - 1.0;
                    let a = if const_freq { const_a } else { 1.0 - (-TAU * f * inv_rate).exp() };
                    low += a * (white - low);
                    low
                }
            };
            let tail = if inv_fade > 0.0 { ((l.length - t) * inv_fade).clamp(0.0, 1.0) } else { 1.0 };
            let env = (t * inv_attack).min(1.0) * (-t * inv_decay).exp() * tail;
            out[idx] += v * env * l.gain;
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
    for i in 0..fade {
        let ang = (i as f32 / fade.max(1) as f32) * std::f32::consts::FRAC_PI_2;
        raw[i] = raw[i] * ang.sin() + raw[n + i] * ang.cos();
    }
    raw.truncate(n);
    let peak = raw.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    if peak > 1e-4 {
        let norm = 0.8 / peak;
        for s in &mut raw {
            *s = (*s * norm).clamp(-1.0, 1.0);
        }
    }
    raw
}

/// gentle organic wind gust multiplier around 1.0
pub fn wind_gust(t: f64, depth: f64) -> f64 {
    1.0 + depth.clamp(0.0, 0.5) * (0.6 * (t * 0.23).sin() + 0.4 * (t * 0.61 + 1.3).sin())
}

/// effective listener altitude above ground (m): orthographic top view uses a calm overview height
/// instead of the 600 m render plane so toggling top view never blasts howling high-altitude wind
pub fn listener_altitude(cam: &crate::camera::Cam, eye_z: f64) -> f64 {
    if cam.top.is_some() {
        15.0
    } else {
        (eye_z - cam.ground).max(0.0)
    }
}

/// apparent wind speed (m/s) contributed by camera airspeed in free-flight mode
pub fn airspeed_wind(vel: [f64; 3], mode: crate::camera::Mode, top: bool) -> f64 {
    if mode != crate::camera::Mode::Fly || top {
        return 0.0;
    }
    let speed = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
    (speed * 0.28).clamp(0.0, 12.0)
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

/// outdoor daytime birdsong or evening/night crickets: cue prefix, attenuated gain, and interval range,
/// subtly boosted near mapped trees/green cover
pub fn wildlife_ambient(sun_elev: f64, wet: f64, altitude_m: f64, indoor: bool, tree_dist_m: f64, a: &AmbientDef) -> Option<(&'static str, f32, [f64; 2])> {
    let ceiling = (a.wind_alt_m * 0.6).max(1.0);
    if wet > 0.35 || altitude_m >= ceiling {
        return None;
    }
    let muffle = if indoor { a.indoor_gain } else { 1.0 };
    let alt_fade = (1.0 - altitude_m.max(0.0) / ceiling).clamp(0.0, 1.0) as f32;
    let canopy = if tree_dist_m.is_finite() {
        (1.0 - (tree_dist_m.max(0.0) / 50.0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if sun_elev > -2.0 {
        // dawn/early morning chorus and nearby trees/parks are subtly livelier than bare midday avenues
        let chorus = if sun_elev < 25.0 { 0.78 } else { 1.0 };
        let pace = chorus * (1.15 - 0.35 * canopy);
        let gain_k = (0.70 + 0.45 * canopy) as f32;
        let interval = [a.bird_interval_s[0] * pace, a.bird_interval_s[1] * pace];
        Some(("bird", (a.bird_gain * gain_k * muffle * alt_fade).clamp(0.0, 1.0), interval))
    } else {
        let gain_k = (0.85 + 0.25 * canopy) as f32;
        Some(("cricket", (a.cricket_gain * gain_k * muffle * alt_fade).clamp(0.0, 1.0), a.cricket_interval_s))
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

/// surface- and locomotion-aware footstep cue name for a moving body (surface from `sim.senses.surfaces.at`)
pub fn step_cue(surface: &str, indoor: bool, mode: sim::body::Mode, wet: f64) -> &'static str {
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
    let soft = matches!(
        surface,
        "grass" | "soil" | "park" | "garden" | "meadow" | "wood" | "forest" | "sand" | "mud" | "lawn" | "verge" | "shrub" | "turf" | "dirt"
    );
    if soft { "step_soft" } else { "step" }
}

/// urban street / traffic hum gain from nearest street distance, nearby live vehicles, solar
/// elevation (quieter at night), height, and indoor state
pub fn city_ambient(street_dist_m: f64, near_vehicles: usize, sun_elev: f64, altitude_m: f64, indoor: bool, a: &AmbientDef) -> f32 {
    if a.city_gain <= 0.0 || a.city_dist_m <= 0.0 {
        return 0.0;
    }
    let prox = (1.0 - street_dist_m.max(0.0) / a.city_dist_m).clamp(0.0, 1.0);
    let traffic_boost = (near_vehicles as f64 * 0.25).min(0.8);
    let ceiling = (a.wind_alt_m * 0.85).max(1.0);
    let alt_fade = (1.0 - altitude_m.max(0.0) / ceiling).clamp(0.0, 1.0);
    let diurnal = 0.45 + 0.55 * ((sun_elev + 6.0) / 16.0).clamp(0.0, 1.0);
    let muffle = if indoor { a.indoor_gain as f64 } else { 1.0 };
    ((0.35 * prox * diurnal + traffic_boost * (0.35 + 0.65 * prox)) * alt_fade * muffle * a.city_gain as f64).clamp(0.0, 1.0) as f32
}

/// distance (m) from map point `p` to the nearest mapped tree trunk
pub fn nearest_tree_dist(map: &map::schema::Map, p: [f64; 2]) -> f64 {
    map.trees
        .iter()
        .map(|t| (t.p[0] - p[0]).hypot(t.p[1] - p[1]))
        .fold(f64::INFINITY, f64::min)
}

/// waterfront / river / harbor lapping ambience gain from nearest water distance, height, and indoor state
pub fn water_ambient(water_dist_m: f64, altitude_m: f64, indoor: bool, a: &AmbientDef) -> f32 {
    if a.water_gain <= 0.0 || a.water_dist_m <= 0.0 || !water_dist_m.is_finite() {
        return 0.0;
    }
    let prox = (1.0 - water_dist_m.max(0.0) / a.water_dist_m).clamp(0.0, 1.0).powf(1.3);
    let ceiling = (a.wind_alt_m * 0.7).max(1.0);
    let alt_fade = (1.0 - altitude_m.max(0.0) / ceiling).clamp(0.0, 1.0);
    let muffle = if indoor { a.indoor_gain as f64 } else { 1.0 };
    (prox * alt_fade * muffle * a.water_gain as f64).clamp(0.0, 1.0) as f32
}

/// distance (m) from map point `p` to the nearest mapped water body (0 when over/inside water)
pub fn nearest_water_dist(map: &map::schema::Map, p: [f64; 2]) -> f64 {
    let mut best = f64::INFINITY;
    for w in &map.water {
        if inside(&w.rings, p) {
            return 0.0;
        }
        for ring in &w.rings {
            if let Some((d, _, _)) = line_near(ring, p) {
                best = best.min(d);
            }
        }
    }
    best
}

/// gentle low-pass filter used to spectrally muffle sounds across indoor/outdoor boundaries or distance
pub fn low_pass(samples: &[f32], cutoff_hz: f32, rate: u32) -> Vec<f32> {
    let a = (1.0 - (-TAU * cutoff_hz / rate.max(1) as f32).exp()).clamp(0.0, 1.0);
    let mut low = 0.0f32;
    samples
        .iter()
        .map(|&s| {
            low += a * (s - low);
            low.clamp(-1.0, 1.0)
        })
        .collect()
}

/// advances a footstep cadence clock over `dt` (s) while moving; returns true whenever a step falls due
pub fn step_cadence(clock: &mut f64, dt: f64, interval: f64, active: bool) -> bool {
    if !active || interval <= 0.0 {
        *clock = 0.0;
        return false;
    }
    *clock += dt.clamp(0.0, 0.1);
    if *clock >= interval {
        *clock %= interval;
        true
    } else {
        false
    }
}

/// index of the building envelope containing a 3D camera eye point, if any
pub fn building_at(map: &map::schema::Map, eye: [f64; 3]) -> Option<usize> {
    let p = [eye[0], eye[1]];
    map.buildings.iter().position(|b| eye[2] >= b.base - 0.5 && eye[2] <= b.base + b.eave + 0.5 && inside(&b.rings, p))
}

/// whether a 3D camera eye point sits inside a building envelope (used in viewer mode where sim indoor state is absent)
pub fn is_indoor(map: &map::schema::Map, eye: [f64; 3]) -> bool {
    building_at(map, eye).is_some()
}

/// loudness scaling factor relative to a 65 dB reference sound (used to scale hearing range and gain from sim `noise.db`)
pub fn db_scale(db: f64) -> f64 {
    if !db.is_finite() {
        return 1.0;
    }
    10.0f64.powf((db - 65.0) / 40.0).clamp(0.35, 1.65)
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

/// natural playback pitch multiplier from a body's height (m) and urgency (`alarm`),
/// giving smaller wildlife crisper higher voices/steps and larger bodies deeper tones
pub fn species_pitch(height_m: f64, alarm: bool) -> f32 {
    let base = (0.52 / height_m.clamp(0.15, 1.8)).powf(0.26) as f32;
    let urgency = if alarm { 1.12 } else { 1.0 };
    (base * urgency).clamp(0.75, 1.55)
}

#[derive(Component, Clone, Copy)]
enum AmbientBed {
    Wind,
    Rain,
    RainIndoor,
    City,
    Water,
}

#[derive(Resource, Default)]
struct AmbientState {
    wind: f64,
    rain: f64,
    rain_indoor: f64,
    city: f64,
    water: f64,
    next_wildlife: f64,
    seq: u32,
    cached_pos: Option<[f64; 2]>,
    cached_street_dist: f64,
    cached_water_dist: f64,
    cached_tree_dist: f64,
    cached_indoor_eye: Option<[f64; 3]>,
    cached_indoor: bool,
}

/// low-pass cutoff (Hz) applied to sounds muffled through walls or at long distance
const MUFFLE_HZ: f32 = 650.0;

/// synthesised sound sample buffers and lazily cached pan/muffle-bucketed Bevy handles
#[derive(Resource, Default)]
pub struct Sounds {
    pub rate: u32,
    pub buffers: BTreeMap<String, Arc<[f32]>>,
    pub muffled: BTreeMap<String, Arc<[f32]>>,
    pub handles: BTreeMap<(String, i8, bool), Handle<Synth>>,
}

impl Sounds {
    fn handle(&mut self, name: &str, pan: f32, muffled: bool, assets: &mut Assets<Synth>) -> Option<Handle<Synth>> {
        let bucket = (pan.clamp(-1.0, 1.0) * 8.0).round() as i8;
        let key = (name.to_string(), bucket, muffled);
        if let Some(h) = self.handles.get(&key) {
            return Some(h.clone());
        }
        let samples = if muffled {
            if let Some(m) = self.muffled.get(name) {
                m.clone()
            } else {
                let raw = self.buffers.get(name)?;
                let m: Arc<[f32]> = low_pass(raw, MUFFLE_HZ, self.rate).into();
                self.muffled.insert(name.to_string(), m.clone());
                m
            }
        } else {
            self.buffers.get(name)?.clone()
        };
        let h = assets.add(Synth { samples, right: None, rate: self.rate, pan: bucket as f32 / 8.0 });
        self.handles.insert(key, h.clone());
        Some(h)
    }
}

/// last play time per `(sound name, is_ui)`, to prevent burst clipping, plus a counter for pitch variation
#[derive(Resource, Default)]
struct Cooldowns {
    last: BTreeMap<(String, bool), f64>,
    counter: u32,
}

/// play a sound by name with a relative gain (0..=1), stereo pan (-1..=1), optional muffling, and pitch multiplier
#[derive(Message, Clone, Debug)]
pub struct Play {
    pub name: String,
    pub gain: f32,
    pub jitter: bool,
    pub pan: f32,
    pub muffled: bool,
    pub pitch: f32,
}

impl Play {
    pub fn ui(name: &str) -> Play {
        Play { name: name.into(), gain: 1.0, jitter: false, pan: 0.0, muffled: false, pitch: 1.0 }
    }
    pub fn ui_soft(name: &str, gain: f32) -> Play {
        Play { name: name.into(), gain: gain.clamp(0.0, 1.0), jitter: false, pan: 0.0, muffled: false, pitch: 1.0 }
    }
    pub fn world(name: &str, gain: f32) -> Play {
        Play { name: name.into(), gain, jitter: true, pan: 0.0, muffled: false, pitch: 1.0 }
    }
    pub fn world_spatial(name: &str, gain: f32, pan: f32, muffled: bool) -> Play {
        Play { name: name.into(), gain, jitter: true, pan: pan.clamp(-1.0, 1.0), muffled, pitch: 1.0 }
    }
    pub fn with_pitch(mut self, pitch: f32) -> Play {
        if pitch.is_finite() {
            self.pitch = pitch.clamp(0.5, 2.0);
        }
        self
    }
}

/// marker for active one-shot world sound entities so simultaneous voices stay bounded
#[derive(Component)]
struct WorldVoice;

const MAX_WORLD_VOICES: usize = 14;

/// coalesces same-frame sound triggers by `(name, is_ui)`, keeping the loudest instance and sorting
/// loudest-first so quiet distant sounds never starve loud nearby cues under the voice cap
pub fn coalesce_plays(msgs: impl IntoIterator<Item = Play>) -> Vec<Play> {
    let mut best: BTreeMap<(String, bool), Play> = BTreeMap::new();
    for msg in msgs {
        let key = (msg.name.clone(), !msg.jitter);
        match best.get_mut(&key) {
            Some(prev) if msg.gain > prev.gain => *prev = msg,
            None => {
                best.insert(key, msg);
            }
            _ => {}
        }
    }
    let mut out: Vec<Play> = best.into_values().collect();
    out.sort_by(|a, b| b.gain.total_cmp(&a.gain));
    out
}

fn build(mut commands: Commands, defs: Res<Defs>, mut assets: ResMut<Assets<Synth>>, mut sounds: ResMut<Sounds>) {
    let a = &defs.audio;
    sounds.rate = a.sample_rate;
    for (name, r) in &a.sound {
        let samples: Arc<[f32]> = synth(r, a.sample_rate, a.fade_out_s).into();
        let h = assets.add(Synth { samples: samples.clone(), right: None, rate: a.sample_rate, pan: 0.0 });
        sounds.buffers.insert(name.clone(), samples);
        sounds.handles.insert((name.clone(), 0, false), h);
    }
    let amb = &a.ambient;
    let mut stereo_bed = |hz: f32, s1: i32, s2: i32| {
        assets.add(Synth {
            samples: synth_loop(hz, amb.length_s, amb.fade_s, a.sample_rate, s1).into(),
            right: Some(synth_loop(hz, amb.length_s, amb.fade_s, a.sample_rate, s2).into()),
            rate: a.sample_rate,
            pan: 0.0,
        })
    };
    let wind = stereo_bed(amb.wind_hz, 101, 103);
    let rain = stereo_bed(amb.rain_hz, 211, 223);
    let rain_indoor = stereo_bed(MUFFLE_HZ.min(amb.rain_hz), 227, 229);
    let city = stereo_bed(amb.city_hz, 307, 311);
    let water = stereo_bed(amb.water_hz, 401, 409);
    commands.spawn((AudioPlayer(wind), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), AmbientBed::Wind));
    commands.spawn((AudioPlayer(rain), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), AmbientBed::Rain));
    commands.spawn((AudioPlayer(rain_indoor), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), AmbientBed::RainIndoor));
    commands.spawn((AudioPlayer(city), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), AmbientBed::City));
    commands.spawn((AudioPlayer(water), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), AmbientBed::Water));
}

#[allow(clippy::too_many_arguments)]
fn play(
    mut msgs: MessageReader<Play>,
    mut sounds: ResMut<Sounds>,
    mut assets: ResMut<Assets<Synth>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    time: Res<Time<Real>>,
    voices: Query<(), With<WorldVoice>>,
    mut cd: ResMut<Cooldowns>,
    mut commands: Commands,
) {
    let master = settings.volume.clamp(0.0, 1.0) as f32;
    let now = time.elapsed_secs_f64();
    let batch = coalesce_plays(msgs.read().cloned());
    let mut active_world = voices.iter().count();
    for msg in batch {
        let vol = (master * msg.gain).clamp(0.0, 1.0);
        if vol <= 0.0 {
            continue;
        }
        let is_ui = !msg.jitter;
        if !is_ui && active_world >= MAX_WORLD_VOICES {
            continue;
        }
        // UI feedback uses a tighter cooldown so held-key navigation repeat never stutters
        let gap = if is_ui { defs.audio.cooldown_s * 0.5 } else { defs.audio.cooldown_s };
        let cd_key = (msg.name.clone(), is_ui);
        if cd.last.get(&cd_key).is_some_and(|t| now - *t < gap) {
            continue;
        }
        match sounds.handle(&msg.name, msg.pan, msg.muffled, &mut assets) {
            Some(h) => {
                cd.last.insert(cd_key, now);
                cd.counter = cd.counter.wrapping_add(1);
                let base_pitch = if msg.pitch.is_finite() { msg.pitch.clamp(0.5, 2.0) } else { 1.0 };
                let speed = if msg.jitter { (base_pitch * pitch_speed(cd.counter, defs.audio.pitch_jitter)).clamp(0.5, 2.0) } else { base_pitch };
                let mut e = commands.spawn((AudioPlayer(h), PlaybackSettings::DESPAWN.with_volume(Volume::Linear(vol)).with_speed(speed)));
                if !is_ui {
                    e.insert(WorldVoice);
                    active_world += 1;
                }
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
    map: Res<TheMap>,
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
    // keep ambient audible while Settings is open so tuning the ambient slider gives live feedback
    let stopped = play_res.as_ref().is_some_and(|p| p.is_stopped()) && !settings.open;
    let eye = view.cam.eye(defs.camera.top_height);
    let wet = play_res.as_ref().map_or(conditions.weather.wet, |p| p.wet(conditions.weather.wet));
    let indoor = match play_res.as_ref().filter(|_| view.mode != crate::camera::Mode::Fly && view.cam.top.is_none()) {
        Some(p) => p.indoor(),
        None => {
            if state.cached_indoor_eye.is_none_or(|p| {
                let (dx, dy, dz) = (eye[0] - p[0], eye[1] - p[1], eye[2] - p[2]);
                dx * dx + dy * dy + dz * dz >= 0.25
            }) {
                state.cached_indoor_eye = Some(eye);
                state.cached_indoor = is_indoor(&map.0, eye);
            }
            state.cached_indoor
        }
    };
    let alt = listener_altitude(&view.cam, eye[2]);
    let now = time.elapsed_secs_f64();
    // duck ambient beds smoothly while paused/stopped instead of cutting to jarring dead silence
    let duck = if stopped { 0.25f32 } else { 1.0 };
    let eff_level = level * duck;
    let sun_elev = play_res.as_ref().map_or(lighting.elevation, |p| p.sim_sun());
    let (tw, tr_out, tr_in, tc, twater) = if eff_level <= 0.0 {
        (0.0, 0.0, 0.0, 0.0, 0.0)
    } else {
        if state.cached_pos.is_none_or(|p| (eye[0] - p[0]).hypot(eye[1] - p[1]) >= 1.5) {
            state.cached_pos = Some([eye[0], eye[1]]);
            state.cached_street_dist = map
                .0
                .streets
                .iter()
                .filter_map(|s| line_near(&s.line, [eye[0], eye[1]]).map(|(d, _, _)| d))
                .fold(f64::INFINITY, f64::min);
            state.cached_water_dist = nearest_water_dist(&map.0, [eye[0], eye[1]]);
            state.cached_tree_dist = nearest_tree_dist(&map.0, [eye[0], eye[1]]);
        }
        let near_vehicles = play_res
            .as_ref()
            .map_or(0, |p| p.nearby_vehicles([eye[0], eye[1]], defs.audio.ambient.city_dist_m));
        let eff_wind = conditions.weather.wind + airspeed_wind(view.vel, view.mode, view.cam.top.is_some());
        let (w, r) = ambient_gains(eff_wind, wet, alt, indoor, &defs.audio.ambient);
        let c = city_ambient(state.cached_street_dist, near_vehicles, sun_elev, alt, indoor, &defs.audio.ambient);
        let wat = water_ambient(state.cached_water_dist, alt, indoor, &defs.audio.ambient);
        let gust = wind_gust(now, defs.audio.ambient.gust_depth) as f32;
        let swell = (1.0 + 0.18 * (now * 0.45).sin()) as f32;
        let rain_v = (r * eff_level).clamp(0.0, 1.0);
        let (ro, ri) = if indoor { (0.0, rain_v) } else { (rain_v, 0.0) };
        (
            (w * gust * eff_level).clamp(0.0, 1.0),
            ro,
            ri,
            (c * eff_level).clamp(0.0, 1.0),
            (wat * swell * eff_level).clamp(0.0, 1.0),
        )
    };
    let dt = time.delta_secs_f64().min(0.1);
    state.wind = smooth(state.wind, tw as f64, 0.25, dt);
    state.rain = smooth(state.rain, tr_out as f64, 0.25, dt);
    state.rain_indoor = smooth(state.rain_indoor, tr_in as f64, 0.25, dt);
    state.city = smooth(state.city, tc as f64, 0.35, dt);
    state.water = smooth(state.water, twater as f64, 0.35, dt);
    for (bed, mut sink) in &mut sinks {
        let v = match bed {
            AmbientBed::Wind => state.wind as f32,
            AmbientBed::Rain => state.rain as f32,
            AmbientBed::RainIndoor => state.rain_indoor as f32,
            AmbientBed::City => state.city as f32,
            AmbientBed::Water => state.water as f32,
        };
        sink.set_volume(Volume::Linear(v.clamp(0.0, 1.0)));
    }
    // sparse outdoor wildlife ambience (daytime birds, evening/night crickets)
    if stopped || level <= 0.0 {
        return;
    }
    if let Some((kind, gain, [lo, hi])) = wildlife_ambient(
        sun_elev,
        wet,
        alt,
        indoor,
        state.cached_tree_dist,
        &defs.audio.ambient,
    ) {
        if state.next_wildlife == 0.0 {
            state.next_wildlife = now + lo * 0.6;
        } else if now >= state.next_wildlife {
            state.seq = state.seq.wrapping_add(1);
            let u = crate::material::noise_sample(state.seq as i32, 3571) as f64;
            let pan = (crate::material::noise_sample(state.seq as i32, 6199) * 2.0 - 1.0) * 0.7;
            let (cue, cue_gain) = if kind == "bird" {
                let c = match state.seq % 3 {
                    0 => "bird_a",
                    1 => "bird_b",
                    _ => "bird_c",
                };
                (c, gain)
            } else if state.seq % 6 == 0 {
                ("owl", gain * 0.9)
            } else {
                ("cricket", gain)
            };
            sound.write(Play::world_spatial(cue, (cue_gain * amb_vol).clamp(0.0, 1.0), pan, indoor));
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
        let r = Recipe { layer: vec![Layer { wave: Wave::Sine, freq: [440.0, 440.0], delay: 0.0, length: 0.1, attack: 0.005, decay: 1.0, gain: 0.8 }] };
        let s = synth(&r, 44100, 0.008);
        assert_eq!(s.len(), 4410);
        assert!(s.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)));
        assert!(s.last().copied().unwrap().abs() < 0.02);
        // delayed layer stays silent until its onset and reaches full amplitude afterward
        let delayed = Recipe { layer: vec![Layer { wave: Wave::Sine, freq: [440.0, 440.0], delay: 0.05, length: 0.05, attack: 0.002, decay: 0.1, gain: 0.8 }] };
        let ds = synth(&delayed, 44100, 0.005);
        assert_eq!(ds.len(), 4410);
        assert!(ds[..2000].iter().all(|&v| v == 0.0));
        assert!(ds[2300..3000].iter().map(|v| v.abs()).fold(0.0f32, f32::max) > 0.5);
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
        assert!(a.sound.contains_key("ui_tick"));
        let mut cam_top = crate::camera::Cam::at(0.0, 0.0, 0.0, 0.0, 1.6);
        cam_top.top = Some(220.0);
        assert_eq!(listener_altitude(&cam_top, 600.0), 15.0);
        cam_top.top = None;
        assert!((listener_altitude(&cam_top, 11.6) - 11.6).abs() < 1e-6);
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
        let s = Synth { samples: vec![1.0, -0.5].into(), right: None, rate: 44100, pan: 1.0 };
        let dec = bevy::audio::Decodable::decoder(&s);
        assert_eq!(dec.channels().get(), 2);
        let out: Vec<f32> = dec.collect();
        assert_eq!(out.len(), 4);
        assert!(out[0].abs() < 1e-5 && (out[1] - 1.0).abs() < 1e-5);
        // decorrelated stereo ambient bed outputs independent L/R channels
        let st = Synth { samples: vec![0.25, -0.75].into(), right: Some(vec![-0.5, 0.5].into()), rate: 44100, pan: 0.0 };
        let st_out: Vec<f32> = bevy::audio::Decodable::decoder(&st).collect();
        assert_eq!(st_out, vec![0.25, -0.5, -0.75, 0.5]);
    }

    #[test]
    fn city_ambient_indoor_detection_and_db_scaling() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let a: AudioDef = map::defs::load("render/audio").expect("audio.toml loads");
        let near = city_ambient(2.0, 0, 35.0, 1.6, false, &a.ambient);
        let night = city_ambient(2.0, 0, -15.0, 1.6, false, &a.ambient);
        let busy = city_ambient(2.0, 3, 35.0, 1.6, false, &a.ambient);
        let indoors = city_ambient(2.0, 3, 35.0, 1.6, true, &a.ambient);
        let far = city_ambient(100.0, 0, 35.0, 1.6, false, &a.ambient);
        assert!(near > 0.0 && night > 0.0 && night < near && busy > near && indoors < busy && far == 0.0);

        let mut m = map::schema::Map::default();
        m.buildings.push(map::schema::Building {
            rings: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]]],
            base: 0.0,
            eave: 8.0,
            ..Default::default()
        });
        assert_eq!(building_at(&m, [5.0, 5.0, 2.0]), Some(0));
        assert!(is_indoor(&m, [5.0, 5.0, 2.0]));
        assert!(!is_indoor(&m, [5.0, 5.0, 15.0]));
        assert!(!is_indoor(&m, [20.0, 20.0, 2.0]));

        // spectral low-pass attenuates high-frequency energy far more than low-frequency energy
        let hi_tone: Vec<f32> = (0..4410).map(|i| (TAU * 5000.0 * i as f32 / 44100.0).sin()).collect();
        let lo_tone: Vec<f32> = (0..4410).map(|i| (TAU * 120.0 * i as f32 / 44100.0).sin()).collect();
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt();
        assert!(rms(&low_pass(&hi_tone, MUFFLE_HZ, 44100)) < rms(&hi_tone) * 0.25);
        assert!(rms(&low_pass(&lo_tone, MUFFLE_HZ, 44100)) > rms(&lo_tone) * 0.85);

        // step cadence fires reliably at 60+ FPS (small dt frames) and resets cleanly when idle
        let mut clock = 0.0;
        let mut fires = 0;
        for _ in 0..60 {
            if step_cadence(&mut clock, 1.0 / 60.0, 0.45, true) {
                fires += 1;
            }
        }
        assert_eq!(fires, 2);
        assert!(!step_cadence(&mut clock, 1.0 / 60.0, 0.45, false));
        assert_eq!(clock, 0.0);

        assert!(db_scale(85.0) > db_scale(65.0));
        assert!(db_scale(45.0) < db_scale(65.0));
        assert!((db_scale(65.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn surface_step_and_wildlife_ambience() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let a: AudioDef = map::defs::load("render/audio").expect("audio.toml loads");
        assert_eq!(step_cue("grass", false, sim::body::Mode::Ground, 0.0), "step_soft");
        assert_eq!(step_cue("asphalt", false, sim::body::Mode::Ground, 0.0), "step");
        assert_eq!(step_cue("", false, sim::body::Mode::Ground, 0.0), "step");
        assert_eq!(step_cue("asphalt", true, sim::body::Mode::Ground, 0.0), "step_indoor");
        assert_eq!(step_cue("asphalt", false, sim::body::Mode::Ground, 0.5), "step_wet");
        assert_eq!(step_cue("grass", false, sim::body::Mode::Swim, 0.0), "splash");
        assert_eq!(step_cue("grass", false, sim::body::Mode::Climb { solid: 0, normal: [1.0, 0.0], up: true }, 0.0), "climb");

        assert!(a.sound.contains_key("land"));
        assert!(a.sound.contains_key("drink"));
        assert!(a.sound.contains_key("bird_c"));
        assert!(a.sound.contains_key("owl"));
        assert!(species_pitch(0.20, false) > species_pitch(0.55, false));
        assert!(species_pitch(0.55, true) > species_pitch(0.55, false));
        assert!(species_pitch(1.70, false) >= 0.75);
        let w_shore = water_ambient(0.0, 1.6, false, &a.ambient);
        let w_mid = water_ambient(20.0, 1.6, false, &a.ambient);
        let w_in = water_ambient(0.0, 1.6, true, &a.ambient);
        let w_far = water_ambient(120.0, 1.6, false, &a.ambient);
        assert!(w_shore > w_mid && w_mid > 0.0 && w_in < w_shore && w_far == 0.0);
        let mut wmap = map::schema::Map::default();
        wmap.water.push(map::land::Water {
            rings: vec![vec![[10.0, 0.0], [20.0, 0.0], [20.0, 10.0], [10.0, 10.0], [10.0, 0.0]]],
            kind: "sea".into(),
            level: 0.0,
            level_from: "datum".into(),
            source: "test".into(),
            inferred: false,
        });
        assert_eq!(nearest_water_dist(&wmap, [15.0, 5.0]), 0.0);
        assert!((nearest_water_dist(&wmap, [5.0, 5.0]) - 5.0).abs() < 1e-6);
        let dawn = wildlife_ambient(10.0, 0.0, 1.6, false, 10.0, &a.ambient).expect("dawn bird");
        let noon = wildlife_ambient(45.0, 0.0, 1.6, false, 10.0, &a.ambient).expect("noon bird");
        let bare = wildlife_ambient(45.0, 0.0, 1.6, false, 200.0, &a.ambient).expect("bare plaza bird");
        assert_eq!(dawn.0, "bird");
        assert!(dawn.2[0] < noon.2[0], "dawn chorus should sing more frequently than midday");
        assert!(noon.1 > bare.1 && noon.2[0] < bare.2[0], "nearby trees should boost birdsong gain and cadence");
        assert_eq!(wildlife_ambient(-10.0, 0.0, 1.6, false, 10.0, &a.ambient).map(|x| x.0), Some("cricket"));
        assert!(wildlife_ambient(20.0, 0.8, 1.6, false, 10.0, &a.ambient).is_none());
        assert!(wildlife_ambient(20.0, 0.0, 100.0, false, 10.0, &a.ambient).is_none());
        let g = wind_gust(3.0, a.ambient.gust_depth);
        assert!(g > 0.5 && g < 1.5);
    }

    #[test]
    fn coalesce_keeps_loudest_world_and_preserves_ui_channel() {
        let out = coalesce_plays([
            Play::world_spatial("bark", 0.05, -0.8, true),
            Play::world_spatial("bark", 0.85, 0.3, false),
            Play::world_spatial("bark", 0.25, 0.1, false),
            Play::world("click", 0.4),
            Play::ui("click"),
        ]);
        assert_eq!(out.len(), 3);
        // loudest-first ordering ensures loud cues are never starved under the active voice cap
        assert!(out[0].gain >= out[1].gain && out[1].gain >= out[2].gain);
        let bark = out.iter().find(|p| p.name == "bark").unwrap();
        assert!((bark.gain - 0.85).abs() < 1e-6);
        assert!(!bark.muffled);
        assert!(out.iter().any(|p| p.name == "click" && !p.jitter && (p.gain - 1.0).abs() < 1e-6));
        assert!(out.iter().any(|p| p.name == "click" && p.jitter && (p.gain - 0.4).abs() < 1e-6));
        // fly airspeed wind rush activates only in free flight
        assert_eq!(airspeed_wind([40.0, 0.0, 0.0], crate::camera::Mode::Walk, false), 0.0);
        assert_eq!(airspeed_wind([40.0, 0.0, 0.0], crate::camera::Mode::Fly, true), 0.0);
        assert!(airspeed_wind([40.0, 0.0, 0.0], crate::camera::Mode::Fly, false) > 8.0);
    }
}
