use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use bevy::asset::{embedded_asset, embedded_path, AssetPath};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, PipelineCache, ShaderType};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::shader::ShaderRef;
use serde::Deserialize;

use crate::tex::{rows, Textures, KINDS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[repr(u8)]
#[allow(dead_code)]
pub enum Surface {
    Plain = 0,
    Brick = 1,
    Render = 2,
    Weatherboard = 3,
    Stone = 4,
    Concrete = 5,
    Shingle = 6,
    Slate = 7,
    ClayTile = 8,
    Metal = 9,
    Membrane = 10,
    Asphalt = 11,
    Flags = 12,
    Sidewalk = 13,
    Tiles = 14,
    Setts = 15,
    Mosaic = 16,
    BrickPaving = 17,
    Grass = 18,
    Soil = 19,
    Boards = 20,
    Gravel = 21,
    Foliage = 22,
    Bark = 23,
    Kerb = 24,
    Floorboards = 25,
    Carpet = 26,
    Ceramic = 27,
    Glow = 28,
    Sky = 29,
    Timber = 30,
    Paint = 31,
    Chrome = 32,
    Galvanised = 33,
    Rubber = 34,
    Plastic = 35,
    Fabric = 36,
    Chips = 37,
    Sand = 38,
    Safety = 39,
    Litter = 40,
    Glass = 41,
    Petal = 42,
    Enamel = 43,
}

pub fn along(dx: f32, dy: f32) -> f32 {
    (dy.atan2(dx).rem_euclid(std::f32::consts::PI)) / std::f32::consts::PI
}

pub const LAMPS: usize = 32;
pub const DRAIN_WELLS: usize = 16;

#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default)]
pub struct Lamp {
    pub at: Vec4,
    pub colour: Vec4,
    pub room: Vec4,
    pub doors: [Vec4; 3],
    pub beyond: Vec4,
}

#[derive(Clone, Copy, Debug)]
struct Site {
    site: Vec4,
    wear: f32,
    ground_y: f32,
}

static SITE: RwLock<Site> = RwLock::new(Site {
    site: Vec4::new(0.45, 0.25, 0.45, 0.25),
    wear: 0.35,
    ground_y: 0.0,
});

pub fn road_wear(w: &sim::map::Way) -> f32 {
    let smooth_w = match w.smoothness {
        Some(sim::map::Smoothness::Good) => 0.12,
        Some(sim::map::Smoothness::Intermediate) => 0.45,
        Some(sim::map::Smoothness::Bad) => 0.85,
        None => 0.30,
    };
    let traffic_w = w.aadt.map_or(0.28, |a| (a as f32 / 12000.0).sqrt().clamp(0.05, 1.0));
    (smooth_w * 0.62 + traffic_w * 0.38).clamp(0.05, 0.99)
}

pub fn site_weather() -> Vec4 {
    SITE.read().unwrap().site
}

pub fn set_site(map: &sim::map::MapData) {
    let (damp, frost) = map.climate.as_ref().map_or((0.45, 0.25), |c| {
        let p = (c.precip_mm_yr / 1400.0).clamp(0.0, 1.0);
        let h = ((c.humidity_pct - 30.0) / 60.0).clamp(0.0, 1.0);
        ((p * 0.6 + h * 0.4).clamp(0.0, 1.0), (c.frost_months as f32 / 6.0).clamp(0.0, 1.0))
    });
    let mut years: Vec<f32> = map.buildings.iter().filter_map(|b| b.year.map(f32::from)).collect();
    if years.is_empty() {
        years = map.lots.iter().filter(|l| l.year_built > 0).map(|l| l.year_built as f32).collect();
    }
    let median_year = if years.is_empty() {
        map.demographics.as_ref().and_then(|d| d.median_year_built).map_or(1975.0, f32::from)
    } else {
        years.sort_by(f32::total_cmp);
        years[years.len() / 2]
    };
    let age = ((2020.0 - median_year) / 90.0).clamp(0.0, 1.0);
    let mut aadts: Vec<f32> = map.roads.iter().filter_map(|r| r.aadt.map(|v| v as f32)).collect();
    let traffic = if aadts.is_empty() {
        0.25
    } else {
        aadts.sort_by(f32::total_cmp);
        (aadts[aadts.len() / 2] / 14000.0).sqrt().clamp(0.05, 1.0)
    };
    let mut wears: Vec<f32> = map.roads.iter().map(road_wear).collect();
    let wear = if wears.is_empty() {
        0.35
    } else {
        wears.sort_by(f32::total_cmp);
        wears[wears.len() / 2]
    };
    let ground_y = map.terrain.as_ref().map_or(0.0, |_| {
        map.ground_height(sim::map::Vec2::new(map.width * 0.5, map.height * 0.5))
    });
    *SITE.write().unwrap() = Site { site: Vec4::new(damp, frost, age, traffic), wear, ground_y };
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SurfaceExt {
    #[uniform(100)]
    pub weather: Vec4,
    #[uniform(101)]
    pub lamps: [Lamp; LAMPS],
    #[uniform(102)]
    pub well: [Vec4; 2],
    #[uniform(103)]
    pub cut: Vec4,
    #[uniform(104)]
    pub kinds: [[Vec4; 2]; KINDS],
    #[texture(105, dimension = "2d_array")]
    #[sampler(106)]
    pub tone: Handle<Image>,
    #[texture(107, dimension = "2d_array")]
    pub detail: Handle<Image>,
    #[uniform(108)]
    pub drain_cut: Vec4,
    #[uniform(109)]
    pub drain_wells: [[Vec4; 2]; DRAIN_WELLS],
    #[uniform(110)]
    pub site: Vec4,
    #[uniform(111)]
    pub env: Vec4,
}

impl MaterialExtension for SurfaceExt {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("surface.wesl")).with_source("embedded"))
    }

    fn prepass_fragment_shader() -> ShaderRef {
        Self::fragment_shader()
    }
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct WaterExt {}

impl MaterialExtension for WaterExt {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("water.wesl")).with_source("embedded"))
    }
}

pub type WaterMaterial = ExtendedMaterial<StandardMaterial, WaterExt>;

pub type SurfaceMaterial = ExtendedMaterial<StandardMaterial, SurfaceExt>;

#[derive(Resource, Clone)]
pub struct PipelinesReady(Arc<AtomicBool>);

impl PipelinesReady {
    pub fn ready(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

fn track_pipelines(cache: Res<PipelineCache>, ready: Res<PipelinesReady>) {
    ready.0.store(cache.waiting_pipelines().next().is_none(), Ordering::Relaxed);
}

pub struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        let ready = PipelinesReady(Arc::new(AtomicBool::new(false)));
        embedded_asset!(app, "surface.wesl");
        embedded_asset!(app, "water.wesl");
        app.insert_resource(ready.clone())
            .add_plugins((MaterialPlugin::<SurfaceMaterial>::default(), MaterialPlugin::<WaterMaterial>::default()))
            .init_resource::<Textures>()
            .add_plugins((crate::flora::leaves::LeafPlugin, crate::flora::grass::GrassPlugin));
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(ready).add_systems(Render, track_pipelines.in_set(RenderSystems::Prepare));
        }
    }
}

pub fn world_material(textures: &Textures) -> SurfaceMaterial {
    let s = *SITE.read().unwrap();
    ExtendedMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.9, reflectance: 0.25, ..default() },
        extension: SurfaceExt {
            weather: Vec4::new(crate::season::now().snow, 0.0, 0.0, crate::season::now().wet()),
            lamps: default(),
            well: default(),
            cut: Vec4::ZERO,
            kinds: rows(),
            tone: textures.tone.clone(),
            detail: textures.detail.clone(),
            drain_cut: Vec4::ZERO,
            drain_wells: default(),
            site: s.site,
            env: Vec4::new(1.0, s.wear, s.ground_y, 0.0),
        },
    }
}

pub fn indoor_material(textures: &Textures) -> SurfaceMaterial {
    let mut m = world_material(textures);
    m.extension.weather = Vec4::new(0.0, INDOOR_SHADE, 0.0, 1.0);
    m
}

const INDOOR_SHADE: f32 = 0.7;
