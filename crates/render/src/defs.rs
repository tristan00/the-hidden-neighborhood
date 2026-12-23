use crate::audio::AudioDef;
use crate::light::weather::WeatherDef;
use crate::light::LightDef;
use crate::material::MaterialsDef;
use crate::stream::StreamDef;
use crate::ui::UiDef;
use anyhow::Result;
use bevy::prelude::Resource;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct WindowDef {
    pub size: [u32; 2],
    pub vsync: bool,
    pub settle_frames: u32,
    pub captures: String,
    pub video: Video,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Video {
    pub fps: f64,
    pub encoder: String,
    pub codec: String,
    pub crf: u32,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct CameraDef {
    pub fov: f64,
    pub near: f64,
    pub eye: f64,
    pub eye_ratio: f64,
    pub min_eye: f64,
    pub top_span: f64,
    pub top_span_range: [f64; 2],
    pub top_height: f64,
    pub body_radius: f64,
    pub follow: f64,
    pub third_lift: f64,
    pub clearance: f64,
    pub arm_recover_s: f64,
    pub min_arm: f64,
    pub swing_max_deg: f64,
    pub swing_steps: usize,
    pub swing_pitch_deg: Vec<f64>,
    pub swing_cost: f64,
    pub pitch_cost: f64,
    pub swing_hold: f64,
    pub swing_s: f64,
    pub frame_threat_m: f64,
    pub frame_threat_s: f64,
    pub frame_threat_deg: f64,
    pub frame_threat_pull: f64,
    pub foliage_fade_m: f64,
    pub foliage_lift_m: f64,
    pub foliage_clear_m: f64,
    pub foliage_lift_s: f64,
    pub self_fade_pad_m: f64,
    pub follow_smooth_s: f64,
    pub snap_m: f64,
    pub move_smooth_s: f64,
    pub turn_smooth_s: f64,
    pub glide_s: f64,
    pub run_fov_boost: f64,
    pub views: crate::camera::views::ViewsDef,
    pub zoom: crate::camera::zoom::ZoomDef,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ControlsDef {
    pub walk_speed: f64,
    pub run_speed: f64,
    pub fly_speed: f64,
    pub fly_run: f64,
    pub look: f64,
    pub max_pitch: f64,
    pub drag_px: f64,
    pub turn_speed: f64,
    pub keys: BTreeMap<String, String>,
}

#[derive(Resource, Clone)]
pub struct Defs {
    pub window: WindowDef,
    pub camera: CameraDef,
    pub controls: ControlsDef,
    pub light: LightDef,
    pub weather: WeatherDef,
    pub materials: MaterialsDef,
    pub stream: StreamDef,
    pub ui: UiDef,
    pub audio: AudioDef,
    pub play: crate::play::PlayDef,
    pub flora: crate::flora::FloraDef,
    pub below: crate::play::below::BelowDef,
}

impl Defs {
    pub fn load() -> Result<Defs> {
        let materials: MaterialsDef = map::defs::load("render/materials")?;
        materials.check()?;
        Ok(Defs {
            window: map::defs::load("render/window")?,
            camera: map::defs::load("render/camera")?,
            controls: map::defs::load("render/controls")?,
            light: LightDef::load()?,
            weather: WeatherDef::load()?,
            materials,
            stream: map::defs::load("render/stream")?,
            ui: map::defs::load("render/ui")?,
            audio: map::defs::load("render/audio")?,
            play: map::defs::load("render/play")?,
            flora: map::defs::load("render/flora")?,
            below: map::defs::load("render/below")?,
        })
    }
}
