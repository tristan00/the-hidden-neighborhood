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
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

fn default_gain() -> f32 {
    1.0
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ClipDef {
    pub file: String,
    #[serde(default = "default_gain")]
    pub gain: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AmbientDef {
    pub indoor_gain: f32,
    pub wind_ref_ms: f64,
    pub wind_alt_m: f64,
    pub wind_gain: f32,
    pub gust_depth: f64,
    pub rain_gain: f32,
    pub city_gain: f32,
    pub city_dist_m: f64,
    pub water_gain: f32,
    pub water_dist_m: f64,
    pub birds_bed_gain: f32,
    pub crickets_bed_gain: f32,
    pub drain_gain: f32,
    pub indoor_bed_gain: f32,
    pub cricket_interval_s: [f64; 2],
    pub cricket_gain: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AudioDef {
    pub volume: f32,
    pub ambient_volume: f32,
    pub ref_dist_m: f64,
    pub hearing_m: f64,
    pub cooldown_s: f64,
    pub pitch_jitter: f32,
    pub step_interval_s: BTreeMap<String, f64>,
    pub step_gain: BTreeMap<String, f32>,
    pub ambient: AmbientDef,
    pub foley: BTreeMap<String, FoleyDef>,
    pub clip: BTreeMap<String, ClipDef>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct FoleyDef {
    pub cue: String,
    pub every_s: f64,
}

pub fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * FRAC_PI_4;
    (angle.cos(), angle.sin())
}

#[derive(Clone)]
pub struct RawClip {
    pub left: Arc<[f32]>,
    pub right: Option<Arc<[f32]>>,
    pub rate: u32,
}

pub fn decode_wav(bytes: &[u8]) -> Result<RawClip, String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid wav header".into());
    }
    let (mut fmt_tag, mut channels, mut rate, mut bits) = (0u16, 0u16, 0u32, 0u16);
    let mut data: Option<&[u8]> = None;
    let mut off = 12;
    while off + 8 <= bytes.len() {
        let id = &bytes[off..off + 4];
        let size = u32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]) as usize;
        let start = off + 8;
        let end = start.saturating_add(size).min(bytes.len());
        if id == b"fmt " && end - start >= 16 {
            fmt_tag = u16::from_le_bytes([bytes[start], bytes[start + 1]]);
            channels = u16::from_le_bytes([bytes[start + 2], bytes[start + 3]]);
            rate = u32::from_le_bytes([bytes[start + 4], bytes[start + 5], bytes[start + 6], bytes[start + 7]]);
            bits = u16::from_le_bytes([bytes[start + 14], bytes[start + 15]]);
        } else if id == b"data" {
            data = Some(&bytes[start..end]);
        }
        off = start + size + (size & 1);
    }
    let raw = data.ok_or_else(|| "wav missing data chunk".to_string())?;
    if channels == 0 || rate == 0 {
        return Err("wav missing fmt chunk".into());
    }
    let samples: Vec<f32> = match (fmt_tag, bits) {
        (1, 16) => raw.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(),
        (1, 8) => raw.iter().map(|&b| (b as f32 - 128.0) / 128.0).collect(),
        (3, 32) => raw.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]).clamp(-1.0, 1.0)).collect(),
        _ => return Err(format!("unsupported wav format {fmt_tag} {bits}-bit")),
    };
    if channels == 1 {
        Ok(RawClip { left: samples.into(), right: None, rate })
    } else {
        let ch = channels as usize;
        let frames = samples.len() / ch;
        let mut left = Vec::with_capacity(frames);
        let mut right = Vec::with_capacity(frames);
        for f in 0..frames {
            left.push(samples[f * ch]);
            right.push(samples[f * ch + 1]);
        }
        Ok(RawClip { left: left.into(), right: Some(right.into()), rate })
    }
}

fn load_wav_file(root: &Path, stem: &str) -> Result<RawClip, String> {
    let path = root.join("assets/audio").join(format!("{stem}.wav"));
    let bytes = std::fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    decode_wav(&bytes)
}

#[derive(Asset, TypePath, Clone)]
pub struct WavClip {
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

impl bevy::audio::Decodable for WavClip {
    type Decoder = Playing;
    fn decoder(&self) -> Playing {
        let (left, right) = if self.right.is_some() {
            if self.pan.abs() < 1e-4 {
                (1.0, 1.0)
            } else {
                let (l, r) = pan_gains(self.pan);
                (l * std::f32::consts::SQRT_2, r * std::f32::consts::SQRT_2)
            }
        } else {
            pan_gains(self.pan)
        };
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

pub fn wind_gust(t: f64, depth: f64) -> f64 {
    1.0 + depth.clamp(0.0, 0.5) * (0.6 * (t * 0.23).sin() + 0.4 * (t * 0.61 + 1.3).sin())
}

pub fn wind_pitch(gust: f64, airspeed: f64, altitude_m: f64) -> f32 {
    let g = (gust - 1.0) * 0.28;
    let air = (airspeed / 12.0).clamp(0.0, 1.0) * 0.24;
    let alt = (altitude_m / 60.0).clamp(0.0, 1.0) * 0.10;
    (1.0 + g + air + alt).clamp(0.84, 1.38) as f32
}

pub fn listener_altitude(cam: &crate::camera::Cam, eye_z: f64) -> f64 {
    if cam.top.is_some() {
        15.0
    } else {
        (eye_z - cam.ground).max(0.0)
    }
}

pub fn airspeed_wind(vel: [f64; 3], mode: crate::camera::Mode, top: bool) -> f64 {
    if mode != crate::camera::Mode::Fly || top {
        return 0.0;
    }
    let speed = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
    (speed * 0.28).clamp(0.0, 12.0)
}

pub fn ambient_gains(wind_ms: f64, wet: f64, altitude_m: f64, indoor: bool, a: &AmbientDef) -> (f32, f32) {
    let wind_share = (wind_ms.max(0.0) / a.wind_ref_ms.max(f64::EPSILON)).clamp(0.0, 1.0);
    let alt_boost = (altitude_m.max(0.0) / a.wind_alt_m.max(f64::EPSILON)).clamp(0.0, 1.0) * 0.45;
    let wind_level = (0.15 + 0.85 * wind_share + alt_boost).clamp(0.0, 1.0) as f32 * a.wind_gain;
    let rain_level = wet.clamp(0.0, 1.0) as f32 * a.rain_gain;
    let muffle = if indoor { a.indoor_gain } else { 1.0 };
    ((wind_level * muffle).clamp(0.0, 1.0), (rain_level * muffle).clamp(0.0, 1.0))
}

pub fn stereo_pan(source: [f64; 3], eye: [f64; 3], yaw_deg: f64) -> f32 {
    let dx = source[0] - eye[0];
    let dy = source[1] - eye[1];
    let dist = dx.hypot(dy);
    if dist < 0.25 {
        return 0.0;
    }
    let y = yaw_deg.to_radians();
    let dot_right = (dx * y.cos() - dy * y.sin()) / dist;
    let ramp = (dist / 1.5).min(1.0);
    (dot_right * ramp * 0.85).clamp(-1.0, 1.0) as f32
}

pub fn step_cue(surface: &str, indoor: bool, mode: sim::body::Mode, wet: f64) -> &'static str {
    match mode {
        sim::body::Mode::Swim => return "swim",
        sim::body::Mode::Climb { .. } => return "climb",
        _ => {}
    }
    if indoor {
        return "step_indoor";
    }
    if wet > 0.25 {
        return "step_wet";
    }
    if matches!(surface, "metal" | "grate" | "iron" | "steel") {
        return "step_metal";
    }
    if matches!(surface, "snow" | "ice") {
        return "step_snow";
    }
    if matches!(surface, "gravel" | "pebble" | "cobble" | "crushed_stone") {
        return "step_gravel";
    }
    if matches!(surface, "deck" | "plank" | "boardwalk" | "roof" | "timber") {
        return "step_wood";
    }
    let soft = matches!(
        surface,
        "grass" | "soil" | "park" | "garden" | "meadow" | "wood" | "forest" | "sand" | "mud" | "lawn" | "verge" | "shrub" | "turf" | "dirt" | "bare" | "earth" | "mulch" | "forest_floor" | "scrub"
    );
    if soft { "step_soft" } else { "step" }
}

pub fn bird_chirp_cue(seq: u32) -> &'static str {
    match seq % 3 {
        0 => "bird_a",
        1 => "bird_b",
        _ => "bird_c",
    }
}

pub fn species_threat_cue(kind: &str) -> &'static str {
    if kind == "person" {
        "human_hey"
    } else if kind.contains("dog") || kind.contains("coyote") || kind.contains("jackal") {
        "bark"
    } else if kind.contains("cat") {
        "cat_hiss"
    } else if kind.contains("skunk") {
        "skunk_stomp"
    } else if kind.contains("badger") {
        "badger_grunt"
    } else if kind.contains("crow") || kind.contains("magpie") {
        "crow_caw"
    } else if kind.contains("pigeon") {
        "pigeon_coo"
    } else if kind.contains("sparrow") || kind.contains("bird") {
        "bird_c"
    } else {
        "growl"
    }
}

pub fn species_vocal_cue(kind: &str, base_cue: &'static str) -> &'static str {
    if kind == "person" {
        return "human_hey";
    }
    if base_cue == "hiss" {
        return species_threat_cue(kind);
    }
    if base_cue != "chatter" {
        return base_cue;
    }
    if kind.contains("pigeon") {
        "pigeon_coo"
    } else if kind.contains("crow") || kind.contains("magpie") {
        "crow_caw"
    } else if kind.contains("sparrow") || kind.contains("bird") || kind.contains("gull") {
        "bird_a"
    } else if kind.contains("squirrel") || kind.contains("chipmunk") || kind.contains("rat") || kind.contains("mouse") {
        "chitter"
    } else if kind.contains("fox") {
        "fox_yip"
    } else if kind.contains("coyote") || kind.contains("jackal") || kind.contains("dog") {
        "bark"
    } else if kind.contains("badger") || kind.contains("hedgehog") || kind.contains("skunk") || kind.contains("opossum") {
        "grunt"
    } else if kind.contains("cat") {
        "meow"
    } else {
        base_cue
    }
}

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

pub fn nearest_tree_dist(map: &map::schema::Map, p: [f64; 2]) -> f64 {
    map.trees
        .iter()
        .map(|t| (t.p[0] - p[0]).hypot(t.p[1] - p[1]))
        .fold(f64::INFINITY, f64::min)
}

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

pub fn building_at(map: &map::schema::Map, eye: [f64; 3]) -> Option<usize> {
    let p = [eye[0], eye[1]];
    map.buildings.iter().position(|b| eye[2] >= b.base - 0.5 && eye[2] <= b.base + b.eave + 0.5 && inside(&b.rings, p))
}

pub fn is_indoor(map: &map::schema::Map, eye: [f64; 3]) -> bool {
    building_at(map, eye).is_some()
}

pub fn db_scale(db: f64) -> f64 {
    if !db.is_finite() {
        return 1.0;
    }
    10.0f64.powf((db - 65.0) / 40.0).clamp(0.35, 1.65)
}

pub fn attenuation(dist: f64, ref_dist: f64, hearing: f64) -> f32 {
    if dist >= hearing || hearing <= 0.0 {
        return 0.0;
    }
    let ref_d = ref_dist.max(f64::EPSILON);
    ((ref_d / dist.max(ref_d)) * (1.0 - dist / hearing)).clamp(0.0, 1.0) as f32
}

pub fn pitch_speed(step: u32, jitter: f32) -> f32 {
    if jitter <= 0.0 {
        return 1.0;
    }
    let u = crate::material::noise_sample(step as i32, 7919) * 2.0 - 1.0;
    (1.0 + u * jitter).clamp(0.5, 2.0)
}

pub fn threat_pitch(kind: &str, height_m: f64) -> f32 {
    if kind.contains("badger") {
        THREAT_GRUNT_PITCH
    } else {
        species_pitch(height_m, true)
    }
}

const THREAT_GRUNT_PITCH: f32 = 0.82;
const DUCK_DEPTH: f32 = 0.5;
const DUCK_ATTACK_S: f64 = 0.05;
const DUCK_RELEASE_S: f64 = 0.15;

pub fn duck_gain(now: f64, from: f64, until: f64) -> f32 {
    if now < from || now >= until {
        return 1.0;
    }
    let k = ((now - from) / DUCK_ATTACK_S).min((until - now) / DUCK_RELEASE_S).clamp(0.0, 1.0) as f32;
    1.0 - DUCK_DEPTH * k
}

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
    BirdsDay,
    CricketsNight,
    Drain,
    Indoor,
}

#[derive(Resource, Default)]
struct AmbientState {
    wind: f64,
    rain: f64,
    rain_indoor: f64,
    city: f64,
    water: f64,
    birds_day: f64,
    crickets_night: f64,
    drain: f64,
    indoor_bed: f64,
    next_wildlife: f64,
    next_whoosh: f64,
    next_thunder: f64,
    next_rustle: f64,
    seq: u32,
    cached_pos: Option<[f64; 2]>,
    cached_street_dist: f64,
    cached_water_dist: f64,
    cached_tree_dist: f64,
    cached_indoor_eye: Option<[f64; 3]>,
    cached_indoor: bool,
    duck: (f64, f64),
}

const MUFFLE_HZ: f32 = 650.0;

#[derive(Resource, Default)]
pub struct AudioBank {
    raw: BTreeMap<String, RawClip>,
    muffled: BTreeMap<String, RawClip>,
    handles: BTreeMap<(String, i8, bool), Handle<WavClip>>,
}

impl AudioBank {
    fn clip(&mut self, stem: &str) -> Option<RawClip> {
        if let Some(c) = self.raw.get(stem) {
            return Some(c.clone());
        }
        let loaded = load_wav_file(map::defs::root(), stem).ok()?;
        self.raw.insert(stem.to_string(), loaded.clone());
        Some(loaded)
    }

    fn handle(&mut self, cue: &str, defs: &AudioDef, pan: f32, muffled: bool, assets: &mut Assets<WavClip>) -> Option<(Handle<WavClip>, f32)> {
        let (stem, base_gain) = match defs.clip.get(cue) {
            Some(c) => (c.file.as_str(), c.gain),
            None => (cue, 1.0),
        };
        let bucket = (pan.clamp(-1.0, 1.0) * 8.0).round() as i8;
        let key = (stem.to_string(), bucket, muffled);
        if let Some(h) = self.handles.get(&key) {
            return Some((h.clone(), base_gain));
        }
        let clip = if muffled {
            if let Some(m) = self.muffled.get(stem) {
                m.clone()
            } else {
                let raw = self.clip(stem)?;
                let left: Arc<[f32]> = low_pass(&raw.left, MUFFLE_HZ, raw.rate).into();
                let right = raw.right.as_ref().map(|r| low_pass(r, MUFFLE_HZ, raw.rate).into());
                let m = RawClip { left, right, rate: raw.rate };
                self.muffled.insert(stem.to_string(), m.clone());
                m
            }
        } else {
            self.clip(stem)?
        };
        let h = assets.add(WavClip {
            samples: clip.left,
            right: clip.right,
            rate: clip.rate,
            pan: bucket as f32 / 8.0,
        });
        self.handles.insert(key, h.clone());
        Some((h, base_gain))
    }
}

#[derive(Resource, Default)]
struct Cooldowns {
    last: BTreeMap<(String, bool), f64>,
    counter: u32,
}

#[derive(Message, Clone, Debug)]
pub struct Play {
    pub name: String,
    pub gain: f32,
    pub jitter: bool,
    pub pan: f32,
    pub muffled: bool,
    pub pitch: f32,
    pub duck_s: f32,
}

impl Play {
    pub fn ui(name: &str) -> Play {
        Play { name: name.into(), gain: 1.0, jitter: false, pan: 0.0, muffled: false, pitch: 1.0, duck_s: 0.0 }
    }
    pub fn ui_soft(name: &str, gain: f32) -> Play {
        Play { name: name.into(), gain: gain.clamp(0.0, 1.0), jitter: false, pan: 0.0, muffled: false, pitch: 1.0, duck_s: 0.0 }
    }
    pub fn world(name: &str, gain: f32) -> Play {
        Play { name: name.into(), gain, jitter: true, pan: 0.0, muffled: false, pitch: 1.0, duck_s: 0.0 }
    }
    pub fn world_spatial(name: &str, gain: f32, pan: f32, muffled: bool) -> Play {
        Play { name: name.into(), gain, jitter: true, pan: pan.clamp(-1.0, 1.0), muffled, pitch: 1.0, duck_s: 0.0 }
    }
    pub fn with_pitch(mut self, pitch: f32) -> Play {
        if pitch.is_finite() {
            self.pitch = pitch.clamp(0.5, 2.0);
        }
        self
    }
    pub fn with_duck(mut self, secs: f32) -> Play {
        self.duck_s = secs.max(0.0);
        self
    }
}

#[derive(Component)]
struct WorldVoice;

const MAX_WORLD_VOICES: usize = 14;

pub fn clip_cooldown_s(name: &str, is_ui: bool, base: f64) -> f64 {
    if is_ui {
        return base * 0.5;
    }
    match name {
        "human_hey" => 16.0,
        "grunt" | "raccoon_chitter" | "chitter" | "squirrel_chatter" | "crow_caw" | "pigeon_coo" | "owl" | "fox_yip" => 5.0,
        "bark" => 4.2,
        "growl" => 3.2,
        "cat_hiss" | "meow" => 2.6,
        "hurt" => 1.6,
        "swipe_hit" => 0.95,
        _ => base,
    }
}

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

fn spawn_bed(commands: &mut Commands, assets: &mut Assets<WavClip>, root: &Path, stem: &str, bed: AmbientBed) {
    if let Ok(raw) = load_wav_file(root, stem) {
        let h = assets.add(WavClip { samples: raw.left, right: raw.right, rate: raw.rate, pan: 0.0 });
        commands.spawn((AudioPlayer(h), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), bed));
    }
}

fn build(mut commands: Commands, mut assets: ResMut<Assets<WavClip>>) {
    let root = map::defs::root();
    spawn_bed(&mut commands, &mut assets, root, "amb_wind", AmbientBed::Wind);
    spawn_bed(&mut commands, &mut assets, root, "amb_rain", AmbientBed::Rain);
    spawn_bed(&mut commands, &mut assets, root, "amb_rain_indoor", AmbientBed::RainIndoor);
    spawn_bed(&mut commands, &mut assets, root, "amb_city", AmbientBed::City);
    spawn_bed(&mut commands, &mut assets, root, "amb_water", AmbientBed::Water);
    spawn_bed(&mut commands, &mut assets, root, "amb_birds_day", AmbientBed::BirdsDay);
    spawn_bed(&mut commands, &mut assets, root, "amb_crickets_night", AmbientBed::CricketsNight);
    spawn_bed(&mut commands, &mut assets, root, "amb_drain", AmbientBed::Drain);
    spawn_bed(&mut commands, &mut assets, root, "amb_indoor", AmbientBed::Indoor);
}

#[allow(clippy::too_many_arguments)]
fn play(
    mut msgs: MessageReader<Play>,
    mut bank: ResMut<AudioBank>,
    mut assets: ResMut<Assets<WavClip>>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    time: Res<Time<Real>>,
    voices: Query<(), With<WorldVoice>>,
    mut cd: ResMut<Cooldowns>,
    mut ambient: ResMut<AmbientState>,
    mut commands: Commands,
) {
    let master = settings.volume.clamp(0.0, 1.0) as f32;
    let now = time.elapsed_secs_f64();
    let batch = coalesce_plays(msgs.read().cloned());
    let mut active_world = voices.iter().count();
    for msg in batch {
        if msg.duck_s > 0.0 {
            ambient.duck = (now, now + msg.duck_s as f64);
        }
        let is_ui = !msg.jitter;
        if !is_ui && active_world >= MAX_WORLD_VOICES {
            continue;
        }
        let gap = clip_cooldown_s(&msg.name, is_ui, defs.audio.cooldown_s);
        let cd_key = (msg.name.clone(), is_ui);
        if cd.last.get(&cd_key).is_some_and(|t| now - *t < gap) {
            continue;
        }
        let Some((h, clip_gain)) = bank.handle(&msg.name, &defs.audio, msg.pan, msg.muffled, &mut assets) else {
            continue;
        };
        let vol = (master * msg.gain * clip_gain).clamp(0.0, 1.0);
        if vol <= 0.0 {
            continue;
        }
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
    let stopped = play_res.as_ref().is_some_and(|p| p.is_stopped()) && !settings.open;
    let eye = view.cam.eye(defs.camera.top_height);
    let wet = play_res.as_ref().map_or(conditions.weather.wet, |p| p.wet(conditions.weather.wet));
    let underground = view.cam.top.is_none() && eye[2] < view.cam.ground - 0.6;
    let indoor = !underground
        && match play_res.as_ref().filter(|_| view.mode != crate::camera::Mode::Fly && view.cam.top.is_none()) {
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
    let duck = if stopped { 0.25f32 } else { 1.0 };
    let eff_level = level * duck;
    let sun_elev = play_res.as_ref().map_or(lighting.elevation, |p| p.sim_sun());
    let air = airspeed_wind(view.vel, view.mode, view.cam.top.is_some());
    let gust_f = wind_gust(now, defs.audio.ambient.gust_depth);
    let a = &defs.audio.ambient;

    let (tw, tr_out, tr_in, tc, twater, tbirds, tcrickets, tdrain, tindoor) = if eff_level <= 0.0 {
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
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
        let (near_vehicles, nearest_v_dist, nearest_v_pos) = play_res
            .as_ref()
            .map_or((0, f64::INFINITY, None), |p| p.nearby_vehicle_presence([eye[0], eye[1]], a.city_dist_m));
        if !stopped && !indoor && !underground && alt < 12.0 && nearest_v_dist < 8.5 && now >= state.next_whoosh {
            if let Some(vp) = nearest_v_pos {
                let pan = stereo_pan([vp[0], vp[1], eye[2]], eye, view.cam.yaw);
                let prox = (1.0 - nearest_v_dist / 8.5).clamp(0.0, 1.0) as f32;
                let gain = ((0.22 + 0.48 * prox * prox) * amb_vol).clamp(0.0, 0.85);
                let cue = if wet > 0.25 { "whoosh_wet" } else { "car_pass" };
                sound.write(Play::world_spatial(cue, gain, pan, false).with_pitch(0.92 + prox * 0.22));
                state.next_whoosh = now + 2.2;
            }
        }
        let surface_k = if underground { 0.12f32 } else { 1.0 };
        let eff_wind = conditions.weather.wind + air;
        let (w, r) = ambient_gains(eff_wind, wet, alt, indoor, a);
        let pass_boost = if nearest_v_dist < 18.0 {
            ((1.0 - nearest_v_dist / 18.0).powi(2) * a.city_gain as f64 * 1.45 * if indoor { a.indoor_gain as f64 } else { 1.0 }) as f32
        } else {
            0.0
        };
        let c = (city_ambient(state.cached_street_dist, near_vehicles, sun_elev, alt, indoor, a) + pass_boost).clamp(0.0, 1.0);
        let wat = water_ambient(state.cached_water_dist, alt, indoor, a);
        let gust = gust_f as f32;
        let swell = (1.0 + 0.18 * (now * 0.45).sin()) as f32;
        let rain_v = (r * eff_level * surface_k).clamp(0.0, 1.0);
        let (ro, ri) = if indoor || underground { (0.0, rain_v) } else { (rain_v, 0.0) };
        let dry_k = (1.0 - (wet / 0.45).clamp(0.0, 1.0)) as f32;
        let ceiling = (a.wind_alt_m * 0.65).max(1.0);
        let alt_k = (1.0 - alt.max(0.0) / ceiling).clamp(0.0, 1.0) as f32;
        let muffle_k = if indoor { a.indoor_gain } else { 1.0 };
        let tree_k = if state.cached_tree_dist.is_finite() {
            (0.45 + 0.55 * (1.0 - (state.cached_tree_dist / 50.0).clamp(0.0, 1.0))) as f32
        } else {
            0.45
        };
        let day_k = ((sun_elev + 4.0) / 10.0).clamp(0.0, 1.0) as f32;
        let night_k = (1.0 - day_k).clamp(0.0, 1.0);
        let birds_v = (a.birds_bed_gain * day_k * dry_k * alt_k * tree_k * muffle_k * surface_k * eff_level).clamp(0.0, 1.0);
        let crickets_v = (a.crickets_bed_gain * night_k * dry_k * alt_k * muffle_k * surface_k * eff_level).clamp(0.0, 1.0);
        let in_den = play_res.as_ref().is_some_and(|pl| pl.player_in_den(underground));
        let drain_v = if underground && !in_den { (a.drain_gain * eff_level).clamp(0.0, 1.0) } else { 0.0 };
        let indoor_v = if indoor || in_den { (a.indoor_bed_gain * eff_level).clamp(0.0, 1.0) } else { 0.0 };
        (
            (w * gust * eff_level * surface_k).clamp(0.0, 1.0),
            ro,
            ri,
            (c * eff_level * surface_k).clamp(0.0, 1.0),
            (wat * swell * eff_level * surface_k).clamp(0.0, 1.0),
            birds_v,
            crickets_v,
            drain_v,
            indoor_v,
        )
    };
    let dt = time.delta_secs_f64().min(0.1);
    state.wind = smooth(state.wind, tw as f64, 0.25, dt);
    state.rain = smooth(state.rain, tr_out as f64, 0.25, dt);
    state.rain_indoor = smooth(state.rain_indoor, tr_in as f64, 0.25, dt);
    state.city = smooth(state.city, tc as f64, 0.35, dt);
    state.water = smooth(state.water, twater as f64, 0.35, dt);
    state.birds_day = smooth(state.birds_day, tbirds as f64, 0.45, dt);
    state.crickets_night = smooth(state.crickets_night, tcrickets as f64, 0.45, dt);
    state.drain = smooth(state.drain, tdrain as f64, 0.30, dt);
    state.indoor_bed = smooth(state.indoor_bed, tindoor as f64, 0.30, dt);
    let wind_spd = wind_pitch(gust_f, air, alt);
    for (bed, mut sink) in &mut sinks {
        let v = match bed {
            AmbientBed::Wind => {
                sink.set_speed(wind_spd);
                state.wind as f32
            }
            AmbientBed::Rain => state.rain as f32,
            AmbientBed::RainIndoor => state.rain_indoor as f32,
            AmbientBed::City => state.city as f32,
            AmbientBed::Water => state.water as f32,
            AmbientBed::BirdsDay => state.birds_day as f32,
            AmbientBed::CricketsNight => state.crickets_night as f32,
            AmbientBed::Drain => state.drain as f32,
            AmbientBed::Indoor => state.indoor_bed as f32,
        };
        sink.set_volume(Volume::Linear((v * duck_gain(now, state.duck.0, state.duck.1)).clamp(0.0, 1.0)));
    }
    if stopped || level <= 0.0 || underground {
        return;
    }
    if wet > 0.65 {
        if state.next_thunder == 0.0 {
            state.next_thunder = now + 9.0;
        } else if now >= state.next_thunder {
            state.seq = state.seq.wrapping_add(1);
            let u = crate::material::noise_sample(state.seq as i32, 4219) as f64;
            let pan = (crate::material::noise_sample(state.seq as i32, 8111) * 2.0 - 1.0) * 0.65;
            let gain = ((0.32 + 0.30 * u as f32) * amb_vol * if indoor { a.indoor_gain } else { 1.0 }).clamp(0.0, 0.85);
            sound.write(Play::world_spatial("thunder", gain, pan, indoor).with_pitch(0.84 + u as f32 * 0.24));
            state.next_thunder = now + 15.0 + 16.0 * u;
        }
    }
    if !indoor && alt < 18.0 && state.cached_tree_dist < 18.0 && conditions.weather.wind > 3.2 {
        if state.next_rustle == 0.0 {
            state.next_rustle = now + 3.2;
        } else if now >= state.next_rustle {
            state.seq = state.seq.wrapping_add(1);
            let u = crate::material::noise_sample(state.seq as i32, 5107) as f64;
            let pan = (crate::material::noise_sample(state.seq as i32, 7309) * 2.0 - 1.0) * 0.75;
            let prox = (1.0 - state.cached_tree_dist / 18.0).clamp(0.0, 1.0) as f32;
            let wind_k = ((conditions.weather.wind - 3.0) / 8.0).clamp(0.25, 1.0) as f32;
            let gain = (0.14 + 0.24 * prox * wind_k) * amb_vol;
            sound.write(Play::world_spatial("rustle", gain.clamp(0.0, 0.5), pan, false));
            state.next_rustle = now + 3.8 + 5.2 * u;
        }
    }
    schedule_wildlife_ambience(
        &mut state,
        play_res.as_deref(),
        a,
        &defs.audio,
        eye,
        view.cam.yaw,
        sun_elev,
        wet,
        alt,
        indoor,
        amb_vol,
        now,
        &mut sound,
    );
}

#[allow(clippy::too_many_arguments)]
fn schedule_wildlife_ambience(
    state: &mut AmbientState,
    play_res: Option<&crate::play::Play>,
    a: &AmbientDef,
    audio_def: &AudioDef,
    eye: [f64; 3],
    yaw: f64,
    sun_elev: f64,
    wet: f64,
    alt: f64,
    indoor: bool,
    amb_vol: f32,
    now: f64,
    sound: &mut MessageWriter<Play>,
) {
    if let Some(p) = play_res {
        if state.next_wildlife == 0.0 {
            state.next_wildlife = now + 5.0;
        } else if now >= state.next_wildlife {
            state.seq = state.seq.wrapping_add(1);
            let u = crate::material::noise_sample(state.seq as i32, 3571) as f64;
            let night_quiet = sun_elev <= -2.0 && wet <= 0.35 && !indoor && alt < (a.wind_alt_m * 0.6).max(1.0);
            if night_quiet && state.seq.is_multiple_of(4) {
                let pan = (crate::material::noise_sample(state.seq as i32, 6199) * 2.0 - 1.0) * 0.7;
                let gain = ((0.16 + 0.10 * u as f32) * amb_vol).clamp(0.0, 0.32);
                sound.write(Play::world_spatial("owl", gain, pan, true).with_pitch(0.92 + u as f32 * 0.14));
                state.next_wildlife = now + 14.0 + 16.0 * u;
            } else if let Some((cue, pos, gain_k, pitch, src_indoor)) = p.sample_real_wildlife_sound(eye, state.seq) {
                let dx = pos[0] - eye[0];
                let dy = pos[1] - eye[1];
                let dz = pos[2] - eye[2];
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                let muffled = src_indoor != indoor || dist > 22.0;
                let muffle_k = if src_indoor != indoor { a.indoor_gain } else { 1.0 };
                let gain = (attenuation(dist, audio_def.ref_dist_m, 38.0) * gain_k * muffle_k * amb_vol).clamp(0.0, 0.72);
                if gain > 0.015 {
                    let pan = stereo_pan(pos, eye, yaw);
                    sound.write(Play::world_spatial(cue, gain, pan, muffled).with_pitch(pitch));
                }
                state.next_wildlife = now + 6.5 + 9.5 * u;
            } else if sun_elev <= -2.0 && wet <= 0.35 && alt < (a.wind_alt_m * 0.6).max(1.0) {
                let pan = (crate::material::noise_sample(state.seq as i32, 6199) * 2.0 - 1.0) * 0.65;
                let muffle = if indoor { a.indoor_gain } else { 1.0 };
                let gain = (a.cricket_gain * muffle * amb_vol).clamp(0.0, 0.4);
                if gain > 0.01 {
                    sound.write(Play::world_spatial("cricket", gain, pan, indoor));
                }
                state.next_wildlife = now + 6.5 + 9.5 * u;
            } else {
                state.next_wildlife = now + 6.5 + 9.5 * u;
            }
        }
    } else if sun_elev <= -2.0 && wet <= 0.35 && alt < (a.wind_alt_m * 0.6).max(1.0) {
        if state.next_wildlife == 0.0 {
            state.next_wildlife = now + a.cricket_interval_s[0];
        } else if now >= state.next_wildlife {
            state.seq = state.seq.wrapping_add(1);
            let u = crate::material::noise_sample(state.seq as i32, 3571) as f64;
            let pan = (crate::material::noise_sample(state.seq as i32, 6199) * 2.0 - 1.0) * 0.7;
            let muffle = if indoor { a.indoor_gain } else { 1.0 };
            sound.write(Play::world_spatial("cricket", (a.cricket_gain * muffle * amb_vol).clamp(0.0, 1.0), pan, indoor));
            state.next_wildlife = now + a.cricket_interval_s[0] + (a.cricket_interval_s[1] - a.cricket_interval_s[0]).max(0.0) * u;
        }
    }
}

fn silence_ambient(mut state: ResMut<AmbientState>, mut sinks: Query<&mut AudioSink, With<AmbientBed>>) {
    *state = AmbientState::default();
    for mut sink in &mut sinks {
        sink.set_volume(Volume::Linear(0.0));
    }
}

#[derive(Resource)]
pub struct AudioRecorder {
    path: std::path::PathBuf,
    rate: u32,
    left: Vec<f32>,
    right: Vec<f32>,
    elapsed_s: f64,
    beds: BTreeMap<&'static str, RawClip>,
    raw_cache: BTreeMap<String, RawClip>,
    muffled_cache: BTreeMap<String, RawClip>,
    cd_last: BTreeMap<(String, bool), f64>,
    cd_counter: u32,
    duck: (f64, f64),
}

impl AudioRecorder {
    pub fn new(path: std::path::PathBuf) -> Self {
        let root = map::defs::root();
        let mut beds = BTreeMap::new();
        for name in ["amb_wind", "amb_city", "amb_birds_day", "amb_crickets_night", "amb_indoor"] {
            if let Ok(clip) = load_wav_file(root, name) {
                beds.insert(name, clip);
            }
        }
        Self {
            path,
            rate: 44_100,
            left: Vec::new(),
            right: Vec::new(),
            elapsed_s: 0.0,
            beds,
            raw_cache: BTreeMap::new(),
            muffled_cache: BTreeMap::new(),
            cd_last: BTreeMap::new(),
            cd_counter: 0,
            duck: (0.0, 0.0),
        }
    }

    fn ensure_len(&mut self, len: usize) {
        if self.left.len() < len {
            self.left.resize(len, 0.0);
            self.right.resize(len, 0.0);
        }
    }

    fn clip(&mut self, stem: &str, muffled: bool) -> Option<RawClip> {
        if muffled {
            if let Some(c) = self.muffled_cache.get(stem) {
                return Some(c.clone());
            }
            let raw = self.clip(stem, false)?;
            let left: Arc<[f32]> = low_pass(&raw.left, MUFFLE_HZ, raw.rate).into();
            let right = raw.right.as_ref().map(|r| low_pass(r, MUFFLE_HZ, raw.rate).into());
            let m = RawClip { left, right, rate: raw.rate };
            self.muffled_cache.insert(stem.to_string(), m.clone());
            return Some(m);
        }
        if let Some(c) = self.raw_cache.get(stem) {
            return Some(c.clone());
        }
        let loaded = load_wav_file(map::defs::root(), stem).ok()?;
        self.raw_cache.insert(stem.to_string(), loaded.clone());
        Some(loaded)
    }

    fn mix_clip(&mut self, clip: &RawClip, start_s: f64, gain: f32, pan: f32, speed: f32) {
        if gain <= 1e-4 || clip.left.is_empty() {
            return;
        }
        let src_rate = clip.rate as f64;
        let out_rate = self.rate as f64;
        let ratio = (src_rate * speed.max(0.25) as f64) / out_rate;
        let start = (start_s.max(0.0) * out_rate) as usize;
        let out_len = ((clip.left.len() as f64) / ratio.max(1e-4)).ceil() as usize;
        if out_len == 0 {
            return;
        }
        self.ensure_len(start + out_len);
        let (gl, gr) = if clip.right.is_some() {
            if pan.abs() < 1e-4 {
                (1.0, 1.0)
            } else {
                let (l, r) = pan_gains(pan);
                (l * std::f32::consts::SQRT_2, r * std::f32::consts::SQRT_2)
            }
        } else {
            pan_gains(pan)
        };
        let lsrc = &clip.left;
        let rsrc = clip.right.as_deref().unwrap_or(lsrc);
        let max_i = lsrc.len().saturating_sub(1);
        for k in 0..out_len {
            let pos = k as f64 * ratio;
            let i0 = (pos as usize).min(max_i);
            let i1 = (i0 + 1).min(max_i);
            let frac = (pos - i0 as f64) as f32;
            let sl = lsrc[i0] + (lsrc[i1] - lsrc[i0]) * frac;
            let sr = rsrc[i0] + (rsrc[i1] - rsrc[i0]) * frac;
            self.left[start + k] += sl * gain * gl;
            self.right[start + k] += sr * gain * gr;
        }
    }

    fn mix_ambient_slice(&mut self, from_s: f64, dt_s: f64, state: &AmbientState) {
        if dt_s <= 0.0 || dt_s > 0.5 {
            return;
        }
        let start = (from_s.max(0.0) * self.rate as f64) as usize;
        let n = (dt_s * self.rate as f64).round() as usize;
        if n == 0 {
            return;
        }
        self.ensure_len(start + n);
        let entries = [
            ("amb_wind", state.wind as f32),
            ("amb_city", state.city as f32),
            ("amb_birds_day", state.birds_day as f32),
            ("amb_crickets_night", state.crickets_night as f32),
            ("amb_indoor", state.indoor_bed as f32),
        ];
        let rate = self.rate as f64;
        let (duck_from, duck_until) = self.duck;
        for (name, g) in entries {
            if g <= 1e-4 {
                continue;
            }
            let Some(clip) = self.beds.get(name) else { continue };
            let len = clip.left.len();
            if len == 0 {
                continue;
            }
            let lsrc = &clip.left;
            let rsrc = clip.right.as_deref().unwrap_or(lsrc);
            for k in 0..n {
                let idx = (start + k) % len;
                let gk = g * duck_gain((start + k) as f64 / rate, duck_from, duck_until);
                self.left[start + k] += lsrc[idx] * gk;
                self.right[start + k] += rsrc[idx] * gk;
            }
        }
    }

    pub fn flush(&self) -> std::io::Result<()> {
        use std::io::Write;
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let samples = self.left.len().min(self.right.len());
        let data_bytes = (samples as u32).saturating_mul(4);
        let mut f = std::fs::File::create(&self.path)?;
        f.write_all(b"RIFF")?;
        f.write_all(&(36u32.saturating_add(data_bytes)).to_le_bytes())?;
        f.write_all(b"WAVEfmt ")?;
        f.write_all(&16u32.to_le_bytes())?;
        f.write_all(&1u16.to_le_bytes())?;
        f.write_all(&2u16.to_le_bytes())?;
        f.write_all(&self.rate.to_le_bytes())?;
        f.write_all(&(self.rate * 4).to_le_bytes())?;
        f.write_all(&4u16.to_le_bytes())?;
        f.write_all(&16u16.to_le_bytes())?;
        f.write_all(b"data")?;
        f.write_all(&data_bytes.to_le_bytes())?;
        let mut buf = Vec::with_capacity(samples * 4);
        for k in 0..samples {
            let l = (self.left[k].tanh().clamp(-1.0, 1.0) * 32767.0) as i16;
            let r = (self.right[k].tanh().clamp(-1.0, 1.0) * 32767.0) as i16;
            buf.extend_from_slice(&l.to_le_bytes());
            buf.extend_from_slice(&r.to_le_bytes());
        }
        f.write_all(&buf)?;
        Ok(())
    }
}

impl Drop for AudioRecorder {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

fn record_plays(
    mut msgs: MessageReader<Play>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    time: Res<Time<Real>>,
    mut rec: ResMut<AudioRecorder>,
) {
    let master = settings.volume.clamp(0.0, 1.0) as f32;
    let now = time.elapsed_secs_f64();
    let batch = coalesce_plays(msgs.read().cloned());
    for msg in batch {
        if msg.duck_s > 0.0 {
            rec.duck = (rec.elapsed_s, rec.elapsed_s + msg.duck_s as f64);
        }
        let is_ui = !msg.jitter;
        let gap = clip_cooldown_s(&msg.name, is_ui, defs.audio.cooldown_s);
        let cd_key = (msg.name.clone(), is_ui);
        if rec.cd_last.get(&cd_key).is_some_and(|t| now - *t < gap) {
            continue;
        }
        let (stem, clip_gain) = match defs.audio.clip.get(&msg.name) {
            Some(c) => (c.file.clone(), c.gain),
            None => (msg.name.clone(), 1.0),
        };
        let vol = (master * msg.gain * clip_gain).clamp(0.0, 1.0);
        if vol <= 0.0 {
            continue;
        }
        rec.cd_last.insert(cd_key, now);
        rec.cd_counter = rec.cd_counter.wrapping_add(1);
        let base_pitch = if msg.pitch.is_finite() { msg.pitch.clamp(0.5, 2.0) } else { 1.0 };
        let speed = if msg.jitter { (base_pitch * pitch_speed(rec.cd_counter, defs.audio.pitch_jitter)).clamp(0.5, 2.0) } else { base_pitch };
        if let Some(clip) = rec.clip(&stem, msg.muffled) {
            let start_s = rec.elapsed_s;
            rec.mix_clip(&clip, start_s, vol, msg.pan, speed);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn record_ambient(
    defs: Res<Defs>,
    settings: Res<Settings>,
    conditions: Res<Conditions>,
    lighting: Res<Lighting>,
    map: Res<TheMap>,
    view: Res<View>,
    play_res: Option<Res<crate::play::Play>>,
    time: Res<Time<Real>>,
    mut state: ResMut<AmbientState>,
    mut rec: ResMut<AudioRecorder>,
    mut sound: MessageWriter<Play>,
) {
    let raw_dt = time.delta_secs_f64().min(0.5);
    let dt = raw_dt.min(0.1);
    let master = settings.volume.clamp(0.0, 1.0) as f32;
    let amb_vol = settings.ambient_volume.clamp(0.0, 1.0) as f32;
    let level = master * amb_vol;
    let stopped = play_res.as_ref().is_some_and(|p| p.is_stopped()) && !settings.open;
    let a = &defs.audio.ambient;
    let now = rec.elapsed_s;
    let eye = [view.cam.x, view.cam.y, view.cam.z];
    let wet = if conditions.weather.wet > 0.05 { conditions.weather.wet } else { 0.0 };
    let alt = listener_altitude(&view.cam, eye[2]);
    let underground = eye[2] < view.cam.ground - defs.below.under.min(0.25);
    let indoor = !underground && is_indoor(&map.0, eye);
    let sun_elev = lighting.elevation;
    let in_den = play_res.as_ref().is_some_and(|pl| pl.player_in_den(underground));
    let (tw, tc, tbirds, tcrickets, tindoor) = if stopped || level <= 0.0 {
        (0.0, 0.0, 0.0, 0.0, 0.0)
    } else {
        let surface_k = if underground { 0.14f32 } else { 1.0 };
        let (w, _) = ambient_gains(conditions.weather.wind, wet, alt, indoor, a);
        let c = city_ambient(state.cached_street_dist, 0, sun_elev, alt, indoor, a);
        let day_k = ((sun_elev + 4.0) / 10.0).clamp(0.0, 1.0) as f32;
        let night_k = (1.0f32 - day_k).clamp(0.0, 1.0);
        let dry_k = (1.0 - (wet / 0.45).clamp(0.0, 1.0)) as f32;
        let muffle_k = if indoor { a.indoor_gain } else { 1.0 };
        (
            (w * level * surface_k).clamp(0.0, 1.0),
            (c * level * surface_k).clamp(0.0, 1.0),
            (a.birds_bed_gain * day_k * dry_k * muffle_k * surface_k * level).clamp(0.0, 1.0),
            (a.crickets_bed_gain * night_k * dry_k * muffle_k * surface_k * level).clamp(0.0, 1.0),
            if indoor || in_den { (a.indoor_bed_gain * level).clamp(0.0, 1.0) } else { 0.0 },
        )
    };
    state.wind = smooth(state.wind, tw as f64, 0.25, dt);
    state.city = smooth(state.city, tc as f64, 0.35, dt);
    state.birds_day = smooth(state.birds_day, tbirds as f64, 0.45, dt);
    state.crickets_night = smooth(state.crickets_night, tcrickets as f64, 0.45, dt);
    state.indoor_bed = smooth(state.indoor_bed, tindoor as f64, 0.30, dt);
    rec.mix_ambient_slice(now, raw_dt, &state);
    rec.elapsed_s += raw_dt;
    if !stopped && level > 0.0 && !underground {
        schedule_wildlife_ambience(
            &mut state,
            play_res.as_deref(),
            a,
            &defs.audio,
            eye,
            view.cam.yaw,
            sun_elev,
            wet,
            alt,
            indoor,
            amb_vol,
            now,
            &mut sound,
        );
    }
}

pub fn add_record_systems(app: &mut App, path: std::path::PathBuf) {
    app.insert_resource(AudioRecorder::new(path))
        .add_systems(Update, (record_plays, record_ambient.run_if(in_state(crate::AppState::Playing))));
}

pub fn plugin_record(app: &mut App, path: std::path::PathBuf) {
    app.init_resource::<AmbientState>()
        .add_message::<Play>();
    add_record_systems(app, path);
}

pub fn plugin(app: &mut App) {
    app.add_audio_source::<WavClip>()
        .init_resource::<AudioBank>()
        .init_resource::<Cooldowns>()
        .init_resource::<AmbientState>()
        .add_message::<Play>()
        .add_systems(Startup, build)
        .add_systems(OnExit(crate::AppState::Playing), silence_ambient)
        .add_systems(Update, (play, update_ambient.run_if(in_state(crate::AppState::Playing))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_configured_wav_clips_and_ambient_beds_decode_cleanly() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let a: AudioDef = map::defs::load("render/audio").expect("audio.toml loads");
        assert!(a.clip.len() >= 60);
        for (name, c) in &a.clip {
            let clip = load_wav_file(&root, &c.file).unwrap_or_else(|e| panic!("clip {name} ({}) failed: {e}", c.file));
            assert!(!clip.left.is_empty(), "{name} empty");
            assert!(clip.rate >= 22050);
            assert!(clip.left.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)));
        }
        for bed in ["amb_wind", "amb_rain", "amb_rain_indoor", "amb_city", "amb_water", "amb_birds_day", "amb_crickets_night", "amb_drain", "amb_indoor"] {
            let clip = load_wav_file(&root, bed).unwrap_or_else(|e| panic!("bed {bed} failed: {e}"));
            assert!(!clip.left.is_empty(), "{bed} empty");
            assert!(clip.right.is_some(), "{bed} should be stereo");
        }
    }

    #[test]
    fn ambient_gains_and_spatial_helpers() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let a: AudioDef = map::defs::load("render/audio").expect("audio.toml loads");
        let (w_calm, r_dry) = ambient_gains(0.0, 0.0, 1.6, false, &a.ambient);
        let (w_windy, r_rain) = ambient_gains(12.0, 1.0, 1.6, false, &a.ambient);
        let (w_in, r_in) = ambient_gains(12.0, 1.0, 1.6, true, &a.ambient);
        assert!(w_calm > 0.0 && w_windy > w_calm && r_dry == 0.0 && r_rain > 0.0 && w_in < w_windy && r_in < r_rain);
        assert!((attenuation(0.0, 3.0, 45.0) - 1.0).abs() < 1e-6);
        assert!(attenuation(10.0, 3.0, 45.0) > attenuation(25.0, 3.0, 45.0));
        assert_eq!(attenuation(45.0, 3.0, 45.0), 0.0);
        let s = WavClip { samples: vec![1.0, -0.5].into(), right: None, rate: 44100, pan: 1.0 };
        let out: Vec<f32> = bevy::audio::Decodable::decoder(&s).collect();
        assert_eq!(out.len(), 4);
        assert!(out[0].abs() < 1e-5 && (out[1] - 1.0).abs() < 1e-5);
        assert_eq!(step_cue("metal", false, sim::body::Mode::Ground, 0.0), "step_metal");
        assert_eq!(step_cue("snow", false, sim::body::Mode::Ground, 0.0), "step_snow");
        assert_eq!(step_cue("grass", false, sim::body::Mode::Ground, 0.0), "step_soft");
        assert_eq!(step_cue("asphalt", false, sim::body::Mode::Ground, 0.0), "step");
        assert_eq!(step_cue("water", false, sim::body::Mode::Swim, 0.0), "swim");
        assert_eq!(species_vocal_cue("person", "chatter"), "human_hey");
        assert_eq!(species_vocal_cue("feral_pigeon", "chatter"), "pigeon_coo");
        assert_eq!(species_vocal_cue("carrion_crow", "chatter"), "crow_caw");
        assert_eq!(species_vocal_cue("house_sparrow", "chatter"), "bird_a");
        assert_eq!(species_vocal_cue("skunk", "hiss"), "skunk_stomp");
        assert_eq!(species_vocal_cue("fox", "hiss"), "growl");
        assert_eq!(species_vocal_cue("cat", "hiss"), "cat_hiss");
        assert!(clip_cooldown_s("human_hey", false, 0.08) >= 4.0);
        assert!(clip_cooldown_s("bark", false, 0.08) >= 1.5);
        assert!(clip_cooldown_s("owl", false, 0.08) >= 1.5);
        assert!((clip_cooldown_s("ui_click", true, 0.08) - 0.04).abs() < 1e-6);
        assert!((clip_cooldown_s("step", false, 0.08) - 0.08).abs() < 1e-6);
    }
}
