//! The 3D view's settings, one file per module in defs/render/: window.toml, camera.toml,
//! controls.toml, light.toml, materials.toml.

use anyhow::Result;
use bevy::prelude::Resource;
use serde::Deserialize;
use std::collections::BTreeMap;

pub type Rgb = [u8; 3];

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct WindowDef {
    pub size: [u32; 2],
    pub msaa: u32,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct CameraDef {
    pub fov: f64,
    pub near: f64,
    pub eye: f64,
    pub top_span: f64,
    pub top_height: f64,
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
    pub double_click: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct LightDef {
    pub sky: Rgb,
    pub fog_start: f64,
    pub fog_end: f64,
    pub sun: [f64; 3],
    pub ambient: f64,
    pub diffuse: f64,
    pub shadow_map: u32,
    pub shadow_offset: f64,
    pub cascades: usize,
    pub first_cascade: f64,
    pub ambient_response: f64,
    pub settle_frames: u32,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub roughness: f32,
    pub metallic: f32,
    pub reflectance: f32,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct MaterialsDef {
    pub material: BTreeMap<String, Material>,
}

/// every setting of the 3D view
#[derive(Resource, Clone)]
pub struct Defs {
    pub window: WindowDef,
    pub camera: CameraDef,
    pub controls: ControlsDef,
    pub light: LightDef,
    pub materials: MaterialsDef,
}

impl Defs {
    pub fn load() -> Result<Defs> {
        let l = |n: &str| map::defs::raw(&format!("render/{n}"));
        Ok(Defs {
            window: map::defs::typed(l("window")?, "render/window")?,
            camera: map::defs::typed(l("camera")?, "render/camera")?,
            controls: map::defs::typed(l("controls")?, "render/controls")?,
            light: map::defs::typed(l("light")?, "render/light")?,
            materials: map::defs::typed(l("materials")?, "render/materials")?,
        })
    }
}
