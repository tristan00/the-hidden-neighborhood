use super::def::MenuDef;
use super::{build_dir, load_display_font, short_place_label, species_label, MenuAssets};
use crate::camera::collide::Solids;
use crate::camera::controls::{View, Walls};
use crate::camera::Cam;
use crate::defs::Defs;
use crate::light::{self, Conditions};
use crate::play;
use crate::play::boot::Boot;
use crate::shots::args::When;
use crate::stream::{self, stats::Stats, Chunk, Chunks, Detail, WorldGameProps};
use crate::ui::settings::node_hovered;
use crate::ui::{
    set_bc, set_bg, set_disp, set_tc, set_text, spawn_icon, UiFonts, COL_DANGER, COL_DIVIDER,
    COL_MUTED, COL_WARN, RADIUS_CARD, RADIUS_PILL,
};
use crate::{AppState, AssetRoot, Lens, TheMap, WorldGen};
use anyhow::Result;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::text::FontSource;
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;
use map::ledger::{Ledger, ProgressEvent, Status};
use observe::world::Place;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const COL_GOLD: Color = Color::srgb_u8(232, 198, 124);
const ROTARY_POLE_M: f64 = 0.08;
const HEDGE_CAMERA_MIN_M: f64 = 0.6;
const SHRUB_CAMERA_MIN_M: f64 = 0.6;
const ROTARY_REACH_M: f64 = 1.0;
const ROTARY_TOP_M: f64 = 1.83;
const ROTARY_DROP_M: f64 = 0.4;

#[derive(Clone, Debug)]
pub struct PendingLaunch {
    pub lat: f64,
    pub lon: f64,
    pub half: f64,
    pub label: String,
    pub dir: PathBuf,
    pub map_path: PathBuf,
    pub species: Option<String>,
    pub name: Option<String>,
    pub boot: Option<Boot>,
    pub when: When,
    pub fov: Option<f64>,
    pub cam_override: Option<Cam>,
    pub top: Option<f64>,
    pub abs: bool,
    pub explicit_cam: bool,
    pub explicit_time: bool,
    pub sheet: bool,
    pub headless: bool,
    pub skip_build: bool,
}

impl PendingLaunch {
    pub fn from_menu(root: &Path, d: &MenuDef, lat: f64, lon: f64, label: String, species: String, name: String, gender: String) -> Self {
        let half = d.default_half();
        let (dir, _) = build_dir(root, &d.builds, lat, lon, half, &label);
        let map_path = dir.join("map.json");
        let boot = Boot {
            kind: Some(species.clone()),
            name: Some(name.clone()),
            gender: Some(gender),
            ..Default::default()
        };
        Self {
            lat,
            lon,
            half,
            label,
            dir,
            map_path,
            species: Some(species),
            name: Some(name),
            boot: Some(boot),
            when: When::default(),
            fov: None,
            cam_override: None,
            top: None,
            abs: false,
            explicit_cam: false,
            explicit_time: false,
            sheet: false,
            headless: false,
            skip_build: false,
        }
    }
}

#[derive(Resource, Clone)]
pub struct LaunchTarget(pub PendingLaunch);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadPhase {
    Starting,
    Sources,
    Observe,
    Fill,
    Game,
    Writing,
    WorldLoad,
    Done,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldStep {
    ReadingMap = 0,
    PopulatingWildlife = 1,
    BuildingGeometry = 2,
    BuildingCollisions = 3,
    BuildingChunks = 4,
    StartingSimulation = 5,
    Ready = 6,
}

impl WorldStep {
    pub fn label(self) -> &'static str {
        match self {
            WorldStep::ReadingMap => "Reading neighbourhood map",
            WorldStep::PopulatingWildlife => "Settling local wildlife & dens",
            WorldStep::BuildingGeometry => "Shaping streets, yards & architecture",
            WorldStep::BuildingCollisions => "Tracing traversal & cover paths",
            WorldStep::BuildingChunks => "Preparing 3D terrain chunks",
            WorldStep::StartingSimulation => "Waking the nocturnal neighbourhood",
            WorldStep::Ready => "Stepping into the night",
        }
    }
}

pub fn source_display_name(id: &str) -> String {
    match id {
        "osm" | "osm_evidence" => "OpenStreetMap streets & places".into(),
        "detect_owl" => "Aerial yard & roof features".into(),
        "roof_class_owl" => "Aerial roof shapes".into(),
        "land_cover_flair" => "Aerial land cover".into(),
        "tcd_trees" => "Aerial tree canopy".into(),
        "seg_segformer" => "Aerial ground surfaces".into(),
        "cama_us" => "Regional property & building records".into(),
        "gbif_fauna" | "wildlife_gbif" => "Local wildlife records".into(),
        "gbif_plants" => "Local tree & plant species".into(),
        "overture_buildings" => "Building footprints".into(),
        "overture_building_parts" => "Building shapes & wings".into(),
        "overture_places" => "Local shops & landmarks".into(),
        "overture_transportation" => "Streets & footpaths".into(),
        "phenology_viirs_ndvi" => "Seasonal greenery".into(),
        "meta_canopy" => "Tree canopy heights".into(),
        "atp_places" => "Local shops & businesses".into(),
        "brands_wikidata" => "Storefront details".into(),
        "buildings_wikidata" => "Historic building details".into(),
        "naip" | "naip_fpac" => "US aerial imagery".into(),
        "ortho" => "Local aerial imagery".into(),
        "lidar_us" | "lidar_3dep" => "US 3D elevation scan".into(),
        "street_photos" | "street_photos_mapillary" | "street_photos_kartaview" => "Street-level photography".into(),
        "nightlights" => "Nighttime lighting".into(),
        "climate" => "Local climate".into(),
        "soil" => "Soil & ground cover".into(),
        "horizon" => "Surrounding terrain horizon".into(),
        "terrain" => "Terrain elevation".into(),
        "businesses" => "Local businesses".into(),
        "ms_buildings" => "Regional building footprints".into(),
        _ if id.starts_with("parcels_") => "Property & lot boundaries".into(),
        _ if id.starts_with("buildings_") => "Regional building footprints".into(),
        _ if id.starts_with("lod2_") => "3D building shapes".into(),
        _ if id.starts_with("addresses_") => "Local street addresses".into(),
        _ if id.starts_with("lidar_") => "Regional 3D elevation scan".into(),
        _ if id.starts_with("dem_") => "Terrain elevation model".into(),
        _ if id.starts_with("ortho_") => "Regional aerial imagery".into(),
        _ if id.starts_with("nir_") => "Vegetation imagery".into(),
        _ if id.starts_with("trees_") => "Street & park trees".into(),
        _ if id.starts_with("wood_") => "Woodland & forest cover".into(),
        _ if id.starts_with("barriers_")
            || id.starts_with("fences_")
            || id.starts_with("walls_")
            || id.starts_with("guardrails_")
            || id.starts_with("retaining_") =>
        {
            "Fences, walls & hedges".into()
        }
        _ if id.starts_with("roads_")
            || id.starts_with("carriageways_")
            || id.starts_with("sidewalks_")
            || id.starts_with("crossings_")
            || id.starts_with("markings_") =>
        {
            "Streets & footpaths".into()
        }
        _ if id.starts_with("water") || id.starts_with("wetlands") => "Rivers, lakes & wetlands".into(),
        _ if id.starts_with("drains")
            || id.starts_with("drainage")
            || id.starts_with("storm")
            || id.starts_with("manholes") =>
        {
            "Storm drains & waterways".into()
        }
        _ if id.starts_with("street_photos") => "Street-level photography".into(),
        _ if id.starts_with("census_") => "Neighbourhood demographics".into(),
        _ if id.starts_with("zoning_") || id.starts_with("landuse_") || id.starts_with("land_cover_") => {
            "Land use & zoning".into()
        }
        _ if id.starts_with("transit") || id.starts_with("gtfs") || id.starts_with("bus_") || id.starts_with("rail_") => {
            "Public transit".into()
        }
        _ if id.starts_with("lights_") => "Street lighting".into(),
        _ if id.starts_with("poles_") || id.starts_with("power_") => "Utility poles & lines".into(),
        _ if id.starts_with("signs_") || id.starts_with("signals_") => "Street signs & signals".into(),
        _ if id.starts_with("benches_")
            || id.starts_with("waste_")
            || id.starts_with("furniture_")
            || id.starts_with("bicycle_")
            || id.starts_with("bollards_")
            || id.starts_with("post_") =>
        {
            "Street furniture & bins".into()
        }
        _ if id.starts_with("parks_") || id.starts_with("playground") || id.starts_with("pools_") => {
            "Parks & yards".into()
        }
        _ if id.starts_with("traffic_") => "Road traffic patterns".into(),
        _ if id.starts_with("prior_") => "Regional architecture styles".into(),
        _ if id.starts_with("heritage_") => "Historic buildings".into(),
        _ if id.starts_with("hydrants_") => "Street hydrants".into(),
        _ if id.starts_with("parking_") => "Parking areas".into(),
        _ if id.starts_with("hardscape_") => "Paved surfaces".into(),
        _ if id.starts_with("roof_") => "Roof details".into(),
        _ if id.starts_with("solar_") => "Solar panels".into(),
        _ if id.starts_with("wildlife_") => "Local wildlife records".into(),
        other => crate::ui::title_case(other),
    }
}

pub fn is_major_source(id: &str) -> bool {
    matches!(
        id,
        "osm"
            | "overture_buildings"
            | "overture_transportation"
            | "gbif_fauna"
            | "wildlife_gbif"
            | "naip"
            | "naip_fpac"
            | "ortho"
            | "cama_us"
            | "detect_owl"
            | "roof_class_owl"
            | "land_cover_flair"
            | "tcd_trees"
            | "ms_buildings"
    ) || id.starts_with("lidar_")
        || id.starts_with("dem_")
        || id.starts_with("ortho_")
        || id.starts_with("buildings_")
        || id.starts_with("lod2_")
        || id.starts_with("parcels_")
        || id.starts_with("roads_")
        || id.starts_with("trees_")
        || id.starts_with("street_photos")
        || id.starts_with("census_")
        || id.starts_with("addresses_")
        || id.starts_with("water")
}

fn stage_display_name(raw: &str) -> String {
    match raw {
        "aerial_cover" => "Aerial ground cover".into(),
        "roof_lidar" => "Roof shapes & heights".into(),
        "roof_imagery" => "Roof materials & colours".into(),
        "building_elements" => "Doors, windows & trim".into(),
        "building_check" => "Verifying buildings".into(),
        "building_seen" => "Visible building fronts".into(),
        "building_units" => "Dwellings & units".into(),
        "building_height" => "Building heights".into(),
        "building_attach" => "Attached structures".into(),
        "building_part" => "Building wings".into(),
        "roof_parts" => "Roof sections".into(),
        "roof_wings" => "Wing roofs".into(),
        "roof_colour" => "Roof colours".into(),
        "street_profile" => "Street widths & kerbs".into(),
        "street_zone" => "Street zones".into(),
        "street_surface" => "Street paving".into(),
        "barrier_photos" => "Fences & hedges".into(),
        "tree_photos" => "Tree sizes & species".into(),
        "mapped_area" => "Neighbourhood bounds".into(),
        "detected" => "Aerial object cues".into(),
        "culvert" => "Culverts & drains".into(),
        "backdrop" => "Surrounding skyline".into(),
        "interior/levels" => "Building floors".into(),
        "interior/rooms" => "Interior rooms".into(),
        "facade/rooms" => "Interior windows".into(),
        "interior/connect" => "Stairs & doorways".into(),
        "interior/furnish" => "Room furnishings".into(),
        "grid" => "Navigation terrain".into(),
        "route" => "Animal traversal routes".into(),
        "roads" => "Street traffic network".into(),
        "homes" => "Households & residents".into(),
        "things" => "Food sources & street clutter".into(),
        "schedule" => "Daily schedules".into(),
        "traffic" => "Vehicles & pedestrians".into(),
        "wildlife" => "Local wildlife & dens".into(),
        "plan" => "Neighbourhood layout".into(),
        other => crate::ui::title_case(&other.replace(['_', '/'], " ")),
    }
}

#[derive(Resource, Clone, Debug)]
pub struct LoadingTracker {
    pub title: String,
    pub subtitle: String,
    pub started: Instant,
    pub phase: LoadPhase,
    pub planned_sources: usize,
    pub completed_sources: usize,
    pub failed_major: Vec<String>,
    pub stage_name: String,
    pub stage_index: usize,
    pub stage_total: usize,
    pub world_step: WorldStep,
    pub high_water_pct: f32,
}

impl LoadingTracker {
    pub fn new(title: String, subtitle: String, world_only: bool) -> Self {
        Self {
            title,
            subtitle,
            started: Instant::now(),
            phase: if world_only { LoadPhase::WorldLoad } else { LoadPhase::Starting },
            planned_sources: 0,
            completed_sources: 0,
            failed_major: Vec::new(),
            stage_name: String::new(),
            stage_index: 0,
            stage_total: 0,
            world_step: WorldStep::ReadingMap,
            high_water_pct: if world_only { 92.0 } else { 0.0 },
        }
    }

    pub fn apply_event(&mut self, ev: ProgressEvent) {
        match ev {
            ProgressEvent::SourcesPlanned { total } => {
                self.phase = LoadPhase::Sources;
                self.planned_sources = total;
            }
            ProgressEvent::SourceStarted { .. } => {
                if self.phase == LoadPhase::Starting {
                    self.phase = LoadPhase::Sources;
                }
            }
            ProgressEvent::SourceDone { id, status, .. } => {
                if self.phase == LoadPhase::Starting {
                    self.phase = LoadPhase::Sources;
                }
                if status == Status::Failed && is_major_source(&id) {
                    let label = source_display_name(&id);
                    if !self.failed_major.contains(&label) {
                        self.failed_major.push(label);
                    }
                }
                self.completed_sources = self.completed_sources.saturating_add(1);
            }
            ProgressEvent::StageStarted { phase, name, index, total } => {
                self.phase = match phase.as_str() {
                    "observe" => LoadPhase::Observe,
                    "fill" => LoadPhase::Fill,
                    "game" => LoadPhase::Game,
                    _ => self.phase.clone(),
                };
                self.stage_name = name;
                self.stage_index = index;
                self.stage_total = total;
            }
            ProgressEvent::StageDone { phase, name, index, total, .. } => {
                self.phase = match phase.as_str() {
                    "observe" => LoadPhase::Observe,
                    "fill" => LoadPhase::Fill,
                    "game" => LoadPhase::Game,
                    _ => self.phase.clone(),
                };
                self.stage_name = name;
                self.stage_index = (index + 1).min(total);
                self.stage_total = total;
            }
        }
        let next = self.raw_progress_pct();
        if next > self.high_water_pct {
            self.high_water_pct = next;
        }
    }

    pub fn set_writing(&mut self) {
        self.phase = LoadPhase::Writing;
        let next = self.raw_progress_pct();
        if next > self.high_water_pct {
            self.high_water_pct = next;
        }
    }

    pub fn set_world_step(&mut self, step: WorldStep) {
        self.phase = LoadPhase::WorldLoad;
        self.world_step = step;
        let next = self.raw_progress_pct();
        if next > self.high_water_pct {
            self.high_water_pct = next;
        }
    }

    pub fn set_done(&mut self) {
        self.phase = LoadPhase::Done;
        self.high_water_pct = 100.0;
    }

    pub fn set_failed(&mut self, msg: String) {
        self.phase = LoadPhase::Failed(msg);
    }

    fn raw_progress_pct(&self) -> f32 {
        match &self.phase {
            LoadPhase::Starting => 2.0,
            LoadPhase::Sources => {
                if self.planned_sources == 0 {
                    4.0
                } else {
                    let frac = (self.completed_sources as f32 / self.planned_sources as f32).clamp(0.0, 1.0);
                    45.0 * frac
                }
            }
            LoadPhase::Observe => {
                let frac = if self.stage_total > 0 {
                    (self.stage_index as f32 / self.stage_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                45.0 + 25.0 * frac
            }
            LoadPhase::Fill => {
                let frac = if self.stage_total > 0 {
                    (self.stage_index as f32 / self.stage_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                70.0 + 12.0 * frac
            }
            LoadPhase::Game => {
                let frac = if self.stage_total > 0 {
                    (self.stage_index as f32 / self.stage_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                82.0 + 10.0 * frac
            }
            LoadPhase::Writing => 92.0,
            LoadPhase::WorldLoad => {
                let step = (self.world_step as usize).min(6) as f32;
                92.0 + 8.0 * (step / 6.0)
            }
            LoadPhase::Done => 100.0,
            LoadPhase::Failed(_) => self.high_water_pct,
        }
    }

    pub fn progress_pct(&self) -> f32 {
        self.high_water_pct.clamp(0.0, 100.0)
    }

    pub fn stage_headline(&self) -> &'static str {
        match &self.phase {
            LoadPhase::Starting | LoadPhase::Sources => "Scouting Neighbourhood",
            LoadPhase::Observe => "Reading Streets, Roofs & Cover",
            LoadPhase::Fill => "Synthesising Gardens & Openings",
            LoadPhase::Game => "Settling Wildlife & Dens",
            LoadPhase::Writing => "Preserving Neighbourhood",
            LoadPhase::WorldLoad => "Preparing the Night",
            LoadPhase::Done => "Stepping Into the Night",
            LoadPhase::Failed(_) => "Neighbourhood Unavailable",
        }
    }

    pub fn stage_detail(&self) -> String {
        match &self.phase {
            LoadPhase::Starting => "Surveying neighbourhood landmarks…".into(),
            LoadPhase::Sources => "Gathering terrain, street & canopy cues…".into(),
            LoadPhase::Observe | LoadPhase::Fill | LoadPhase::Game => {
                if self.stage_name.is_empty() {
                    "Shaping alleys, rooftops, and cover…".into()
                } else {
                    stage_display_name(&self.stage_name)
                }
            }
            LoadPhase::Writing => "Finalising neighbourhood layout…".into(),
            LoadPhase::WorldLoad => self.world_step.label().into(),
            LoadPhase::Done => "Ready".into(),
            LoadPhase::Failed(e) => e.clone(),
        }
    }

    pub fn failed_major_warning(&self) -> Option<String> {
        match self.failed_major.len() {
            0 => None,
            1 => Some(format!("{} unavailable — continuing with fallback data", self.failed_major[0])),
            2 => Some(format!("{} and {} unavailable — continuing with fallback data", self.failed_major[0], self.failed_major[1])),
            n => Some(format!("{n} regional sources unavailable ({}, {}, …) — continuing with fallback data", self.failed_major[0], self.failed_major[1])),
        }
    }
}

pub struct PreparedWorld {
    pub map: Arc<map::schema::Map>,
    pub chunks: Vec<Chunk>,
    pub walls: Solids,
    pub lens: Lens,
    pub stats: Stats,
    pub conditions: Conditions,
    pub season: render_plants::Season,
    pub game_props: WorldGameProps,
    pub views: Vec<crate::camera::views::Viewpoint>,
    pub view: View,
    pub map_dir: PathBuf,
    pub play_ready: Option<(play::Play, play::explore::Explored)>,
    pub detail_tiers: bool,
    pub window_title: String,
}

#[derive(Resource)]
pub struct BuildJob {
    pub cancel: Arc<AtomicBool>,
    pub events: Mutex<Receiver<ProgressEvent>>,
    pub done: Mutex<Receiver<Result<()>>>,
}

#[derive(Resource)]
pub struct WorldLoadJob {
    pub cancel: Arc<AtomicBool>,
    pub steps: Mutex<Receiver<WorldStep>>,
    pub done: Mutex<Receiver<Result<PreparedWorld>>>,
}

#[derive(Component)]
pub struct CancelBuildButton;

#[derive(Resource)]
pub struct LoadingUiHandles {
    pub headline: Entity,
    pub detail: Entity,
    pub pct_text: Entity,
    pub elapsed_text: Entity,
    pub bar_fill: Entity,
    pub warn_box: Entity,
    pub warn_text: Entity,
    pub error_box: Entity,
    pub error_text: Entity,
    pub cancel_btn: Entity,
    pub cancel_label: Entity,
}

pub fn spawn_loading_ui(
    commands: &mut Commands,
    d: &MenuDef,
    fonts: &UiFonts,
    display_font: Option<Handle<Font>>,
    backdrop: Handle<Image>,
    tracker: &LoadingTracker,
    state: AppState,
) -> LoadingUiHandles {
    let mut headline = Entity::PLACEHOLDER;
    let mut detail = Entity::PLACEHOLDER;
    let mut pct_text = Entity::PLACEHOLDER;
    let mut elapsed_text = Entity::PLACEHOLDER;
    let mut bar_fill = Entity::PLACEHOLDER;
    let mut warn_box = Entity::PLACEHOLDER;
    let mut warn_text = Entity::PLACEHOLDER;
    let mut error_box = Entity::PLACEHOLDER;
    let mut error_text = Entity::PLACEHOLDER;
    let mut cancel_btn = Entity::PLACEHOLDER;
    let mut cancel_label = Entity::PLACEHOLDER;

    let fs = d.font_size as f32;
    let text_col = Color::srgb_u8(d.text[0], d.text[1], d.text[2]);
    let panel_col = Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 234);
    let border_col = Color::srgba_u8(d.panel_border[0], d.panel_border[1], d.panel_border[2], 125);
    let title_font = match display_font {
        Some(h) => TextFont { font: FontSource::Handle(h), font_size: FontSize::Px(fs + 12.0), ..default() },
        None => fonts.font_bold(fs + 10.0),
    };

    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            ImageNode::new(backdrop).with_mode(NodeImageMode::Stretch),
            DespawnOnExit(state),
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    right: Val::Px(0.0),
                    top: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    ..default()
                },
                BackgroundColor(Color::srgba_u8(6, 10, 18, 125)),
            ));

            root.spawn((
                Node {
                    width: Val::Px(520.0),
                    max_width: Val::Percent(92.0),
                    margin: UiRect::all(Val::Px(24.0)),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(16.0),
                    padding: UiRect::axes(Val::Px(30.0), Val::Px(26.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    ..default()
                },
                BackgroundColor(panel_col),
                BorderColor::all(border_col),
                ZIndex(1),
            ))
            .with_children(|card| {
                card.spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(5.0),
                        padding: UiRect::bottom(Val::Px(14.0)),
                        border: UiRect::bottom(Val::Px(1.0)),
                        ..default()
                    },
                    BorderColor::all(COL_DIVIDER),
                ))
                .with_children(|hdr| {
                    hdr.spawn((
                        Node {
                            width: Val::Px(46.0),
                            height: Val::Px(2.0),
                            margin: UiRect::bottom(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(COL_GOLD),
                    ));
                    hdr.spawn((
                        Text::new(tracker.title.clone()),
                        title_font,
                        TextColor(Color::srgb_u8(238, 224, 188)),
                    ));
                    hdr.spawn((
                        Text::new(tracker.subtitle.clone()),
                        fonts.font_regular(fs - 1.0),
                        TextColor(COL_MUTED),
                    ));
                });

                card.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(9.0),
                    ..default()
                })
                .with_children(|prog| {
                    prog.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Baseline,
                        column_gap: Val::Px(12.0),
                        ..default()
                    })
                    .with_children(|row| {
                        headline = row
                            .spawn((
                                Text::new(tracker.stage_headline()),
                                fonts.font_bold(fs + 0.5),
                                TextColor(text_col),
                            ))
                            .id();
                        pct_text = row
                            .spawn((
                                Text::new(format!("{:.0}%", tracker.progress_pct())),
                                fonts.font_mono(fs + 0.5),
                                TextColor(COL_GOLD),
                            ))
                            .id();
                    });

                    prog.spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Px(6.0),
                            border_radius: BorderRadius::MAX,
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(24, 32, 46, 235)),
                    ))
                    .with_children(|track| {
                        bar_fill = track
                            .spawn((
                                Node {
                                    width: Val::Percent(tracker.progress_pct()),
                                    height: Val::Percent(100.0),
                                    border_radius: BorderRadius::MAX,
                                    ..default()
                                },
                                BackgroundColor(COL_GOLD),
                            ))
                            .id();
                    });

                    prog.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|meta| {
                        detail = meta
                            .spawn((
                                Text::new(tracker.stage_detail()),
                                fonts.font_regular(fs - 1.5),
                                TextColor(COL_MUTED),
                            ))
                            .id();
                        elapsed_text = meta
                            .spawn((
                                Text::new("0:00"),
                                fonts.font_mono(fs - 2.0),
                                TextColor(COL_MUTED),
                            ))
                            .id();
                    });
                });

                warn_box = card
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            padding: UiRect::axes(Val::Px(12.0), Val::Px(9.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(42, 32, 14, 232)),
                        BorderColor::all(Color::srgba_u8(242, 186, 82, 140)),
                    ))
                    .with_children(|wb| {
                        warn_text = wb
                            .spawn((
                                Text::new(""),
                                fonts.font_regular((fs - 2.0).max(11.5)),
                                TextColor(COL_WARN),
                            ))
                            .id();
                    })
                    .id();

                error_box = card
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(RADIUS_CARD)),
                            display: Display::None,
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(36, 14, 18, 232)),
                        BorderColor::all(Color::srgba_u8(200, 76, 78, 130)),
                    ))
                    .with_children(|eb| {
                        error_text = eb
                            .spawn((
                                Text::new(""),
                                fonts.font_regular((fs - 2.0).max(11.5)),
                                TextColor(Color::srgb_u8(244, 170, 166)),
                            ))
                            .id();
                    })
                    .id();

                card.spawn(Node {
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::FlexEnd,
                    margin: UiRect::top(Val::Px(2.0)),
                    ..default()
                })
                .with_children(|footer| {
                    cancel_btn = footer
                        .spawn((
                            Node {
                                flex_direction: FlexDirection::Row,
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(8.0),
                                padding: UiRect::axes(Val::Px(16.0), Val::Px(8.0)),
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(RADIUS_PILL + 3.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb_u8(d.button[0], d.button[1], d.button[2])),
                            BorderColor::all(Color::srgba_u8(d.panel_border[0], d.panel_border[1], d.panel_border[2], 120)),
                            CancelBuildButton,
                        ))
                        .with_children(|btn| {
                            spawn_icon(btn, fonts, "back", 13.0, COL_MUTED);
                            cancel_label = btn
                                .spawn((
                                    Text::new("Cancel (Esc)"),
                                    fonts.font_regular(fs - 1.0),
                                    TextColor(text_col),
                                ))
                                .id();
                        })
                        .id();
                });
            });
        });

    LoadingUiHandles {
        headline,
        detail,
        pct_text,
        elapsed_text,
        bar_fill,
        warn_box,
        warn_text,
        error_box,
        error_text,
        cancel_btn,
        cancel_label,
    }
}

fn sync_loading_ui(
    tracker: &LoadingTracker,
    handles: &LoadingUiHandles,
    d: &MenuDef,
    cursor: Option<Vec2>,
    btn_geo: &Query<(&ComputedNode, &UiGlobalTransform), With<CancelBuildButton>>,
    nodes: &mut Query<&mut Node>,
    texts: &mut Query<&mut Text>,
    text_colors: &mut Query<&mut TextColor>,
    bgs: &mut Query<&mut BackgroundColor>,
    borders: &mut Query<&mut BorderColor>,
) {
    set_text(texts, handles.headline, tracker.stage_headline());
    let pct = tracker.progress_pct();
    set_text(texts, handles.pct_text, &format!("{pct:.0}%"));
    set_text(texts, handles.detail, &tracker.stage_detail());
    let secs = tracker.started.elapsed().as_secs();
    set_text(texts, handles.elapsed_text, &format!("{}:{:02}", secs / 60, secs % 60));

    if let Ok(mut n) = nodes.get_mut(handles.bar_fill) {
        let w = Val::Percent(pct.clamp(1.0, 100.0));
        if n.width != w {
            n.width = w;
        }
    }
    let failed = matches!(tracker.phase, LoadPhase::Failed(_));
    set_bg(bgs, handles.bar_fill, if failed { COL_DANGER } else { COL_GOLD });
    set_tc(text_colors, handles.pct_text, if failed { COL_DANGER } else { COL_GOLD });

    if let LoadPhase::Failed(err) = &tracker.phase {
        set_disp(nodes, handles.warn_box, Display::None);
        set_disp(nodes, handles.error_box, Display::Flex);
        set_text(texts, handles.error_text, err);
        set_text(texts, handles.cancel_label, "Back to Menu (Esc)");
    } else {
        set_disp(nodes, handles.error_box, Display::None);
        if let Some(warn) = tracker.failed_major_warning() {
            set_disp(nodes, handles.warn_box, Display::Flex);
            set_text(texts, handles.warn_text, &warn);
        } else {
            set_disp(nodes, handles.warn_box, Display::None);
        }
        set_text(texts, handles.cancel_label, "Cancel (Esc)");
    }

    let hovered = btn_geo.single().ok().is_some_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
    let bg = if hovered {
        Color::srgb_u8(d.button_hover[0], d.button_hover[1], d.button_hover[2])
    } else {
        Color::srgb_u8(d.button[0], d.button[1], d.button[2])
    };
    let rim = if hovered {
        Color::srgb_u8(d.border_focus[0], d.border_focus[1], d.border_focus[2])
    } else {
        Color::srgba_u8(d.panel_border[0], d.panel_border[1], d.panel_border[2], 120)
    };
    set_bg(bgs, handles.cancel_btn, bg);
    set_bc(borders, handles.cancel_btn, rim);
}

fn run_build_pipeline(req: PendingLaunch, tx: mpsc::Sender<ProgressEvent>, cancel: Arc<AtomicBool>) -> Result<()> {
    let place = Place { lat: req.lat, lon: req.lon, half: req.half, label: req.label.clone() };
    let ledger = Ledger::default()
        .with_progress(Arc::new(move |ev| {
            let _ = tx.send(ev);
        }))
        .with_cancel(cancel);
    observe::build::run_pipeline(place, &req.dir, ledger, observe::build::BuildMode::IfStale, &concepts::run, &fill::complete, &game::build)?;
    Ok(())
}

pub fn prepare_world_job(
    req: PendingLaunch,
    defs: Defs,
    step_tx: mpsc::Sender<WorldStep>,
    cancel: Arc<AtomicBool>,
) -> Result<PreparedWorld> {
    let check_cancel = || -> Result<()> {
        if cancel.load(Ordering::Acquire) {
            anyhow::bail!("cancelled");
        }
        Ok(())
    };
    let _ = step_tx.send(WorldStep::ReadingMap);
    check_cancel()?;
    let (map, map_text) = crate::shots::args::read_map_file(&req.map_path, true)?;
    let game_loaded = crate::shots::args::read_game_file(&req.map_path, false)?;
    let files_hash = match (map_text.as_deref(), game_loaded.as_ref().and_then(|(_, gt)| gt.as_deref())) {
        (Some(mt), Some(gt)) => Some(sim::replay::log::files(mt, gt)),
        _ => None,
    };
    drop(map_text);
    let mut layer = game_loaded.map(|(g, _)| g);

    let _ = step_tx.send(WorldStep::PopulatingWildlife);
    check_cancel()?;
    if let Some(l) = layer.as_mut() {
        map::wildlife::ensure_populated(&map, l);
        if map::kingdoms::needs_rebalance(l) {
            let kd = sim::kingdom::def();
            map::kingdoms::partition(&map, l, kd.ha_per_kingdom, kd.cluster_rounds);
        }
    }
    let map = Arc::new(map);
    let mut when = req.when.clone();
    let mut cam = req.cam_override.clone().unwrap_or_else(|| {
        let mut k = Cam::start(&map, defs.camera.eye);
        k.absolute = req.abs;
        if let Some(sp) = req.top {
            k.yaw = 0.0;
            k.top = Some(sp);
        }
        k
    });
    let mut start_third = false;
    if let (Some(b), Some(l)) = (req.boot.as_ref(), layer.as_ref()) {
        let kind = b.kind.as_deref().unwrap_or(defs.play.player_kind.as_str());
        if kind != sim::mind::traits::PERSON {
            if !req.explicit_time {
                if let Ok(tr) = sim::mind::traits::Traits::of(kind, defs.play.player_animal_age, 1.0) {
                    when.hour = Some(if tr.is_diurnal() { 10.5 } else { 22.5 });
                }
            }
            if !req.explicit_cam {
                if let Some((p, yaw)) = play::wild_spawn_spot(&map, l, kind) {
                    cam.x = p[0];
                    cam.y = p[1];
                    cam.yaw = yaw;
                    cam.pitch = -14.0;
                    start_third = true;
                }
            }
        }
    }
    cam.ground = map.terrain.as_ref().map_or(0.0, |t| t.at([cam.x, cam.y]));
    let fov = req.fov.unwrap_or(defs.camera.fov);
    let conditions = light::conditions(&defs, &map.meta, when.day, when.hour, when.utc.as_deref(), when.weather.as_deref())?;
    let season = light::season::at(&conditions.time, map.season.as_ref(), &defs.light.season);
    let dry = light::season::dry(&conditions.time, map.season.as_ref());
    let skip_props: BTreeSet<usize> = layer
        .as_ref()
        .map(|l| l.things.iter().filter_map(|t| render_things::prop_of(&t.from)).collect())
        .unwrap_or_default();
    let game_props = WorldGameProps {
        cars: layer.as_ref().map_or_else(Vec::new, |l| l.cars.clone()),
        dens: layer.as_ref().map_or_else(Vec::new, sim::body::solids::shown_dens),
        skip_props,
        offline_interiors: None,
        wet: conditions.weather.wet > 0.0,
        sheet: req.sheet,
    };

    let _ = step_tx.send(WorldStep::BuildingGeometry);
    check_cancel()?;
    let pieces = if req.sheet {
        crate::shots::sheet::pieces(&defs.materials, &defs.materials.sheet)
    } else {
        let draw = stream::Draw { dry, wet: conditions.weather.wet > 0.0, year: conditions.time.year, live: true, interior_filter: None };
        stream::pieces(&map, layer.as_ref(), &defs, &draw)?
    };
    if req.sheet && !req.explicit_cam {
        let mut c = crate::shots::sheet::camera(&defs.materials, &defs.materials.sheet, fov, defs.camera.eye);
        c.absolute = true;
        cam = c;
    }
    let lens = Lens { fov, far: stream::reach(&pieces) };

    let _ = step_tx.send(WorldStep::BuildingCollisions);
    check_cancel()?;
    let walls = {
        let mut extra = render_kit::Mesh::default();
        let g = |p: [f64; 2]| map.terrain.as_ref().map_or(0.0, |t| t.at(p));
        let push_quad = |m: &mut render_kit::Mesh, a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
            m.positions.extend_from_slice(&[a, b, c, a, c, d]);
        };
        let push_box = |m: &mut render_kit::Mesh, c: [f64; 2], u: [f64; 2], hx: f64, hy: f64, z0: f64, z1: f64| {
            let l = (u[0] * u[0] + u[1] * u[1]).sqrt();
            let ux = if l > 1e-4 { u[0] / l } else { 1.0 };
            let uy = if l > 1e-4 { u[1] / l } else { 0.0 };
            let px = -uy;
            let py = ux;
            let cs = [
                [c[0] - ux * hx - px * hy, c[1] - uy * hx - py * hy],
                [c[0] + ux * hx - px * hy, c[1] + uy * hx - py * hy],
                [c[0] + ux * hx + px * hy, c[1] + uy * hx + py * hy],
                [c[0] - ux * hx + px * hy, c[1] - uy * hx + py * hy],
            ];
            let (z0f, z1f) = (z0 as f32, z1 as f32);
            for k in 0..4 {
                let a = cs[k];
                let b = cs[(k + 1) % 4];
                push_quad(m, [a[0] as f32, a[1] as f32, z0f], [b[0] as f32, b[1] as f32, z0f], [b[0] as f32, b[1] as f32, z1f], [a[0] as f32, a[1] as f32, z1f]);
            }
            push_quad(
                m,
                [cs[0][0] as f32, cs[0][1] as f32, z1f],
                [cs[1][0] as f32, cs[1][1] as f32, z1f],
                [cs[2][0] as f32, cs[2][1] as f32, z1f],
                [cs[3][0] as f32, cs[3][1] as f32, z1f],
            );
        };
        for p in &map.props {
            if p.kind == "washing_line" {
                let z0 = g(p.p);
                let f = [p.yaw.cos(), -p.yaw.sin()];
                push_box(&mut extra, p.p, f, ROTARY_POLE_M, ROTARY_POLE_M, z0, z0 + ROTARY_TOP_M);
                push_box(&mut extra, p.p, f, ROTARY_REACH_M, ROTARY_REACH_M, z0 + ROTARY_TOP_M - ROTARY_DROP_M, z0 + ROTARY_TOP_M);
                continue;
            }
            if p.kind == "garden_table" {
                let z0 = g(p.p);
                let ht = if p.height > 0.3 { p.height.max(0.78) } else { 0.78 };
                push_box(&mut extra, p.p, [p.yaw.cos(), -p.yaw.sin()], 0.62, 0.42, z0 + 0.64, z0 + ht);
                continue;
            }
            let (hx, hy, h) = match p.kind.as_str() {
                "wheelie_bin" | "wheelie_bin_open" | "recycling" => (0.36, 0.36, 1.05),
                "trash_can" | "waste_basket" => (0.32, 0.32, 0.92),
                "dumpster" | "dumpster_open" => (1.05, 0.65, 1.35),
                "condenser" => (0.48, 0.38, 0.85),
                "cabinet" | "street_cabinet" | "electrical_box" | "transformer" => (0.55, 0.35, 1.25),
                "vending_machine" | "parcel_locker" => (0.62, 0.45, 1.85),
                "planter" | "compost" | "bbq" => (0.55, 0.45, 0.85),
                "woodpile" => (1.12, 0.44, 1.30),
                "kennel" => (0.6, 0.6, 1.0),
                "coop" => (0.78, 0.52, 1.45),
                "raised_bed" => (1.25, 0.64, 0.5),
                "play_set" => (1.2, 0.9, 2.2),
                "shed" => (1.45, 1.45, 2.45),
                "greenhouse" => (1.6, 1.6, 2.4),
                "trampoline" => (1.85, 1.85, 2.6),
                "hot_tub" => (1.1, 1.1, 0.95),
                "atm" | "post_box" => (0.36, 0.36, 1.35),
                _ => continue,
            };
            let z0 = g(p.p);
            let ht = if p.height > 0.3 { p.height.max(h) } else { h };
            push_box(&mut extra, p.p, [p.yaw.cos(), -p.yaw.sin()], hx, hy, z0, z0 + ht);
        }
        for b in &map.buildings {
            for e in &b.elements {
                let l = (e.dir[0] * e.dir[0] + e.dir[1] * e.dir[1]).sqrt();
                let eu = if l > 1e-4 { [e.dir[0] / l, e.dir[1] / l] } else { [1.0, 0.0] };
                let ep = [-eu[1], eu[0]];
                let bg = b.ground.unwrap_or_else(|| g(e.p));
                let z0 = bg + e.z.max(0.0);
                match e.kind.as_str() {
                    "condenser" => {
                        let depth_h = (e.size[1] * 0.5).max(0.24);
                        let cc = [e.p[0] + eu[0] * depth_h, e.p[1] + eu[1] * depth_h];
                        push_box(&mut extra, cc, ep, (e.size[0] * 0.5).max(0.36), depth_h.max(0.32), z0, z0 + e.size[2].max(0.76));
                    }
                    "meter_box" | "hose_reel" if e.z <= 1.2 => {
                        push_box(&mut extra, e.p, ep, (e.size[0] * 0.5).max(0.18), (e.size[1] * 0.5).max(0.16), z0, z0 + e.size[2].max(0.45));
                    }
                    "downspout" | "drainpipe" | "pipe" => {
                        let pc = [e.p[0] + eu[0] * 0.06, e.p[1] + eu[1] * 0.06];
                        push_box(&mut extra, pc, ep, 0.14, 0.14, bg, bg + b.eave.max(2.4));
                    }
                    _ => {}
                }
            }
        }
        let mut soft = Vec::new();
        let reach = crate::flora::HEDGE_JITTER[0] + crate::flora::HEDGE_JITTER[1];
        for br in &map.barriers {
            if (br.kind != "hedge" && br.form != "hedge") || br.line.len() < 2 {
                continue;
            }
            let (h, thick) = crate::flora::hedge_size(br);
            let ht = h * reach;
            let half = (thick * reach).max(HEDGE_CAMERA_MIN_M) * 0.5;
            let mut along = 0.0;
            for w in br.line.windows(2) {
                let (a, b) = (w[0], w[1]);
                let dx = b[0] - a[0];
                let dy = b[1] - a[1];
                let len = dx.hypot(dy);
                if len < 0.2 {
                    continue;
                }
                let u = [dx / len, dy / len];
                let mut runs = vec![(0.0, len)];
                for gate in &br.gates {
                    let (g0, g1) = (gate.from - along, gate.to - along);
                    runs = runs.into_iter().flat_map(|(s0, s1): (f64, f64)| [(s0, s1.min(g0)), (s0.max(g1), s1)]).filter(|(s0, s1)| s1 - s0 > 1e-6).collect();
                }
                along += len;
                for (s0, s1) in runs {
                    if s1 - s0 < 0.25 {
                        continue;
                    }
                    let (p0, p1) = ([a[0] + u[0] * s0, a[1] + u[1] * s0], [a[0] + u[0] * s1, a[1] + u[1] * s1]);
                    let mid = [(p0[0] + p1[0]) * 0.5, (p0[1] + p1[1]) * 0.5];
                    let (z0, z1) = (g(p0).min(g(p1)) - 0.1, g(p0).max(g(p1)) + ht);
                    soft.push(crate::camera::collide::Soft::slab(mid, u, (s1 - s0) * 0.5, half, z0, z1));
                }
            }
        }
        for sh in map.shrubs.iter().filter(|sh| sh.height >= SHRUB_CAMERA_MIN_M) {
            let ground: Vec<f64> = sh.rings.iter().flatten().map(|&p| g(p)).collect();
            let (lo, hi) = ground.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &z| (lo.min(z), hi.max(z)));
            if let Some(s) = crate::camera::collide::Soft::rings(sh.rings.clone(), lo - 0.1, hi + crate::flora::shrub_top(sh)) {
                soft.push(s);
            }
        }
        for t in map.trees.iter().filter(|t| t.height > 1.5) {
            let dia = if t.trunk > 0.0 { t.trunk } else { 0.14 + 0.012 * t.height };
            let r = (dia * 0.5).clamp(0.08, 0.6);
            let top = if t.crown_base > 0.8 { t.crown_base } else { t.height * 0.4 }.clamp(1.2, t.height);
            let gz = g(t.p);
            push_box(&mut extra, t.p, [1.0, 0.0], r * 0.9, r * 0.9, gz - 0.1, gz + top);
        }
        let car_surfaces = stream::SurfaceIndex::build(&map);
        let car_h = sim::traffic::def().kind.get("car").map_or(1.5, |k| k.size[2]);
        let mut parked_cam: Vec<map::gx::Footprint> = Vec::new();
        for car in &game_props.cars {
            if car.spot == "garage" || car.length < 2.3 {
                continue;
            }
            let fp = map::gx::Footprint::new(car.p, car.dir, car.length, car.width);
            if parked_cam.iter().any(|old| old.overlaps(fp, 0.0)) {
                continue;
            }
            parked_cam.push(fp);
            let z0 = g(car.p) + car_surfaces.at(car.p);
            push_box(&mut extra, car.p, car.dir, car.length * 0.5, car.width * 0.5, z0 - 0.1, z0 + car_h);
        }
        let mut solid: Vec<&render_kit::Mesh> = pieces
            .iter()
            .filter(|p| defs.materials.row(&p.material).is_ok_and(|(_, r)| r.solid))
            .map(|p| &p.mesh)
            .collect();
        if !extra.positions.is_empty() {
            solid.push(&extra);
        }
        let bound = (map.meta.half_size > 0.0).then_some(map.meta.half_size + 32.0);
        Solids::new(&solid, 8.0, bound).with_soft(soft, 8.0)
    };

    let _ = step_tx.send(WorldStep::BuildingChunks);
    check_cancel()?;
    let started = Instant::now();
    let chunks = stream::chunks(pieces, &defs, true, Some(map.meta.half_size))?;
    let stats = Stats { build_s: started.elapsed().as_secs_f64(), ..default() };
    let views = crate::camera::views::find(&map, layer.as_ref(), &defs.camera.views);

    let _ = step_tx.send(WorldStep::StartingSimulation);
    check_cancel()?;
    let map_dir = req.map_path.parent().map(PathBuf::from).unwrap_or_else(|| req.dir.clone());
    let mut view = View::new(cam.clone(), &defs.camera);
    let play_ready = if let (Some(layer), Some(files), Some(boot)) = (layer, files_hash, req.boot.as_ref()) {
        let saves = map_dir.join(&defs.play.saves);
        let align = boot.preset.is_some() && !req.explicit_cam;
        let (mut p, exp) = play::prepare(Arc::clone(&map), layer, files, &saves, boot, &conditions, &cam, &defs.play)?;
        if boot.load.is_none() && !req.headless && !req.sheet && !p.is_observer() {
            let _ = play::save_session_start(&mut p, &exp, &saves, &defs.play);
        }
        if align {
            if let Some((pos, z, yaw)) = play::player_camera_pose(&map, &p) {
                view.cam.x = pos[0];
                view.cam.y = pos[1];
                view.cam.z = z;
                view.cam.ground = map.terrain.as_ref().map_or(0.0, |t| t.at(pos));
                view.cam.absolute = true;
                view.cam.yaw = yaw;
                view.cam.pitch = -14.0;
                view.snapped = true;
            }
        }
        Some((p, exp))
    } else {
        None
    };
    if play_ready.is_some() && view.cam.top.is_none() {
        view.captured = true;
        view.ignore_motion = true;
        if !req.explicit_cam {
            view.mode = crate::camera::Mode::Third;
            if view.cam.pitch.abs() < 1e-3 {
                view.cam.pitch = -12.0;
            }
            view.snapped = true;
        }
    } else if start_third {
        view.mode = crate::camera::Mode::Third;
        view.snapped = true;
    }

    let _ = step_tx.send(WorldStep::Ready);
    let window_title = if map.meta.label.is_empty() { req.label } else { map.meta.label.clone() };
    Ok(PreparedWorld {
        map,
        chunks,
        walls,
        lens,
        stats,
        conditions,
        season,
        game_props,
        views,
        view,
        map_dir,
        play_ready,
        detail_tiers: true,
        window_title,
    })
}

pub fn enter_building(
    mut commands: Commands,
    d: Res<MenuDef>,
    fonts: Res<UiFonts>,
    assets: Res<MenuAssets>,
    root_res: Option<Res<AssetRoot>>,
    mut font_assets: Option<ResMut<Assets<Font>>>,
    target: Option<Res<LaunchTarget>>,
    mut next_state: ResMut<NextState<AppState>>,
) {
    let Some(target) = target else {
        next_state.set(AppState::Menu);
        return;
    };
    let req = target.0.clone();
    if req.skip_build {
        let subtitle = match (&req.name, &req.species) {
            (Some(n), Some(s)) => format!("{n} · {}", species_label(s)),
            (_, Some(s)) => species_label(s),
            _ => "Entering neighbourhood".into(),
        };
        commands.insert_resource(LoadingTracker::new(short_place_label(&req.label), subtitle, true));
        next_state.set(AppState::LoadingWorld);
        return;
    }
    let subtitle = match (&req.name, &req.species) {
        (Some(n), Some(s)) => format!("{n} · {}", species_label(s)),
        (_, Some(s)) => species_label(s),
        _ => "Preparing nocturnal neighbourhood".into(),
    };
    let display_font = root_res.as_ref().and_then(|r| font_assets.as_deref_mut().and_then(|fa| load_display_font(&r.0, fa)));
    let tracker = LoadingTracker::new(short_place_label(&req.label), subtitle, false);
    let handles = spawn_loading_ui(&mut commands, &d, &fonts, display_font, assets.title_backdrop.clone(), &tracker, AppState::Building);
    commands.insert_resource(tracker);
    commands.insert_resource(handles);

    let cancel = Arc::new(AtomicBool::new(false));
    let (ev_tx, ev_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let c_clone = cancel.clone();
    std::thread::spawn(move || {
        let res = run_build_pipeline(req, ev_tx, c_clone);
        let _ = done_tx.send(res);
    });
    commands.insert_resource(BuildJob {
        cancel,
        events: Mutex::new(ev_rx),
        done: Mutex::new(done_rx),
    });
}

#[derive(SystemParam)]
pub struct LoadingUiMut<'w, 's> {
    nodes: Query<'w, 's, &'static mut Node>,
    texts: Query<'w, 's, &'static mut Text>,
    text_colors: Query<'w, 's, &'static mut TextColor>,
    bgs: Query<'w, 's, &'static mut BackgroundColor>,
    borders: Query<'w, 's, &'static mut BorderColor>,
}

#[allow(clippy::too_many_arguments)]
pub fn update_building(
    d: Res<MenuDef>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    btn_geo: Query<(&ComputedNode, &UiGlobalTransform), With<CancelBuildButton>>,
    job: Option<Res<BuildJob>>,
    mut tracker: Option<ResMut<LoadingTracker>>,
    handles: Option<Res<LoadingUiHandles>>,
    mut next_state: ResMut<NextState<AppState>>,
    mut ui: LoadingUiMut,
) {
    let (Some(job), Some(tracker), Some(handles)) = (job, tracker.as_mut(), handles) else {
        return;
    };
    let cursor = windows.single().ok().and_then(|w| w.physical_cursor_position());
    let clicked_cancel = buttons.just_pressed(MouseButton::Left)
        && btn_geo.single().ok().is_some_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
    if keys.just_pressed(KeyCode::Escape) || clicked_cancel {
        job.cancel.store(true, Ordering::Release);
        next_state.set(AppState::Menu);
        return;
    }

    if let Ok(rx) = job.events.lock() {
        for ev in rx.try_iter() {
            tracker.apply_event(ev);
        }
    }
    if let Ok(rx) = job.done.lock() {
        if let Ok(res) = rx.try_recv() {
            match res {
                Ok(()) => {
                    tracker.set_writing();
                    next_state.set(AppState::LoadingWorld);
                    return;
                }
                Err(e) => {
                    if job.cancel.load(Ordering::Acquire) {
                        next_state.set(AppState::Menu);
                        return;
                    }
                    tracker.set_failed(format!("{e:#}"));
                }
            }
        }
    }

    sync_loading_ui(
        tracker,
        &handles,
        &d,
        cursor,
        &btn_geo,
        &mut ui.nodes,
        &mut ui.texts,
        &mut ui.text_colors,
        &mut ui.bgs,
        &mut ui.borders,
    );
}

pub fn exit_building(mut commands: Commands, job: Option<Res<BuildJob>>) {
    if let Some(j) = job {
        j.cancel.store(true, Ordering::Release);
    }
    commands.remove_resource::<BuildJob>();
    commands.remove_resource::<LoadingUiHandles>();
}

#[allow(clippy::too_many_arguments)]
pub fn enter_loading_world(
    mut commands: Commands,
    d: Res<MenuDef>,
    defs: Res<Defs>,
    fonts: Res<UiFonts>,
    assets: Res<MenuAssets>,
    root_res: Option<Res<AssetRoot>>,
    mut font_assets: Option<ResMut<Assets<Font>>>,
    target: Option<Res<LaunchTarget>>,
    existing_tracker: Option<Res<LoadingTracker>>,
    mut next_state: ResMut<NextState<AppState>>,
) {
    let Some(target) = target else {
        next_state.set(AppState::Menu);
        return;
    };
    let req = target.0.clone();
    let mut tracker = match existing_tracker {
        Some(t) => t.clone(),
        None => {
            let subtitle = match (&req.name, &req.species) {
                (Some(n), Some(s)) => format!("{n} · {}", species_label(s)),
                (_, Some(s)) => species_label(s),
                _ => "Loading neighbourhood".into(),
            };
            LoadingTracker::new(short_place_label(&req.label), subtitle, true)
        }
    };
    tracker.set_world_step(WorldStep::ReadingMap);

    if !req.headless {
        let display_font = root_res.as_ref().and_then(|r| font_assets.as_deref_mut().and_then(|fa| load_display_font(&r.0, fa)));
        let handles = spawn_loading_ui(&mut commands, &d, &fonts, display_font, assets.title_backdrop.clone(), &tracker, AppState::LoadingWorld);
        commands.insert_resource(handles);
    }
    commands.insert_resource(tracker);

    let cancel = Arc::new(AtomicBool::new(false));
    let (step_tx, step_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let c_clone = cancel.clone();
    let defs_clone = defs.clone();
    std::thread::spawn(move || {
        let res = prepare_world_job(req, defs_clone, step_tx, c_clone);
        let _ = done_tx.send(res);
    });
    commands.insert_resource(WorldLoadJob {
        cancel,
        steps: Mutex::new(step_rx),
        done: Mutex::new(done_rx),
    });
}

#[allow(clippy::too_many_arguments)]
pub fn update_loading_world(
    mut commands: Commands,
    d: Res<MenuDef>,
    time: Res<Time<Real>>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    btn_geo: Query<(&ComputedNode, &UiGlobalTransform), With<CancelBuildButton>>,
    target: Option<Res<LaunchTarget>>,
    job: Option<Res<WorldLoadJob>>,
    mut tracker: Option<ResMut<LoadingTracker>>,
    handles: Option<Res<LoadingUiHandles>>,
    mut world_gen: ResMut<WorldGen>,
    mut next_state: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
    mut ui: LoadingUiMut,
) {
    let (Some(job), Some(tracker)) = (job, tracker.as_mut()) else {
        return;
    };
    let headless = target.as_ref().is_some_and(|t| t.0.headless);
    let cursor = windows.single().ok().and_then(|w| w.physical_cursor_position());
    if !headless {
        let clicked_cancel = buttons.just_pressed(MouseButton::Left)
            && btn_geo.single().ok().is_some_and(|(cn, at)| cn.size.y > 0.0 && node_hovered(cursor, cn, at));
        if keys.just_pressed(KeyCode::Escape) || clicked_cancel {
            job.cancel.store(true, Ordering::Release);
            next_state.set(AppState::Menu);
            return;
        }
    }

    if let Ok(rx) = job.steps.lock() {
        for step in rx.try_iter() {
            tracker.set_world_step(step);
        }
    }
    let finished = job.done.lock().ok().and_then(|rx| rx.try_recv().ok());
    if let Some(res) = finished {
        match res {
            Ok(world) => {
                tracker.set_done();
                world_gen.0 = world_gen.0.wrapping_add(1);
                if let Ok(mut win) = windows.single_mut() {
                    win.title = world.window_title.clone();
                }
                commands.insert_resource(TheMap(world.map));
                commands.insert_resource(Chunks(world.chunks));
                commands.insert_resource(Walls(world.walls));
                commands.insert_resource(world.view);
                commands.insert_resource(world.lens);
                commands.insert_resource(world.stats);
                commands.insert_resource(world.conditions);
                commands.insert_resource(world.game_props);
                commands.insert_resource(Detail { tiers: world.detail_tiers });
                commands.insert_resource(crate::flora::Planted(world.season));
                commands.insert_resource(crate::camera::views::Views::new(world.views));
                commands.insert_resource(crate::camera::zoom::Zoom::default());
                commands.insert_resource(crate::ui::marks::MapDir(world.map_dir));
                commands.insert_resource(crate::play::figures::Shown::default());
                commands.insert_resource(crate::play::reach::Overlay::default());
                if let Some((play_res, explored)) = world.play_ready {
                    commands.insert_resource(play_res);
                    commands.insert_resource(explored);
                } else {
                    commands.remove_resource::<play::Play>();
                    commands.remove_resource::<play::explore::Explored>();
                }
                if let Some(warn) = tracker.failed_major_warning() {
                    commands.insert_resource(crate::ui::hud::Notice::warn(warn, time.elapsed_secs_f64() + 7.0));
                }
                next_state.set(AppState::Playing);
                return;
            }
            Err(e) => {
                if headless {
                    eprintln!("world load failed: {e:#}");
                    exit.write(AppExit::error());
                    return;
                }
                if job.cancel.load(Ordering::Acquire) {
                    next_state.set(AppState::Menu);
                    return;
                }
                tracker.set_failed(format!("{e:#}"));
            }
        }
    } else if headless {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    if let Some(handles) = handles {
        sync_loading_ui(
            tracker,
            &handles,
            &d,
            cursor,
            &btn_geo,
            &mut ui.nodes,
            &mut ui.texts,
            &mut ui.text_colors,
            &mut ui.bgs,
            &mut ui.borders,
        );
    }
}

pub fn exit_loading_world(mut commands: Commands, job: Option<Res<WorldLoadJob>>) {
    if let Some(j) = job {
        j.cancel.store(true, Ordering::Release);
    }
    commands.remove_resource::<WorldLoadJob>();
    commands.remove_resource::<LoadingUiHandles>();
    commands.remove_resource::<LoadingTracker>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weighted_progress_advances_monotonically_from_0_to_100() {
        let mut t = LoadingTracker::new("Test".into(), "Raccoon".into(), false);
        let mut prev = t.progress_pct();
        assert!(prev >= 0.0 && prev <= 5.0);

        t.apply_event(ProgressEvent::SourcesPlanned { total: 4 });
        for i in 0..4 {
            let id = format!("src_{i}");
            t.apply_event(ProgressEvent::SourceStarted { id: id.clone() });
            t.apply_event(ProgressEvent::SourceDone { id, status: Status::Fetched, claims: 10, secs: 0.2 });
            let p = t.progress_pct();
            assert!(p >= prev, "progress regressed from {prev} to {p}");
            prev = p;
        }
        assert!((t.progress_pct() - 45.0).abs() < 0.01);

        for i in 0..5 {
            t.apply_event(ProgressEvent::StageStarted { phase: "observe".into(), name: format!("s{i}"), index: i, total: 5 });
            t.apply_event(ProgressEvent::StageDone { phase: "observe".into(), name: format!("s{i}"), secs: 0.1, index: i, total: 5 });
            let p = t.progress_pct();
            assert!(p >= prev);
            prev = p;
        }
        assert!((t.progress_pct() - 70.0).abs() < 0.01);

        for i in 0..4 {
            t.apply_event(ProgressEvent::StageStarted { phase: "fill".into(), name: format!("f{i}"), index: i, total: 4 });
            t.apply_event(ProgressEvent::StageDone { phase: "fill".into(), name: format!("f{i}"), secs: 0.1, index: i, total: 4 });
            let p = t.progress_pct();
            assert!(p >= prev);
            prev = p;
        }
        assert!((t.progress_pct() - 82.0).abs() < 0.01);

        for i in 0..3 {
            t.apply_event(ProgressEvent::StageStarted { phase: "game".into(), name: format!("g{i}"), index: i, total: 3 });
            t.apply_event(ProgressEvent::StageDone { phase: "game".into(), name: format!("g{i}"), secs: 0.1, index: i, total: 3 });
            let p = t.progress_pct();
            assert!(p >= prev);
            prev = p;
        }
        assert!((t.progress_pct() - 92.0).abs() < 0.01);

        for step in [
            WorldStep::ReadingMap,
            WorldStep::PopulatingWildlife,
            WorldStep::BuildingGeometry,
            WorldStep::BuildingCollisions,
            WorldStep::BuildingChunks,
            WorldStep::StartingSimulation,
            WorldStep::Ready,
        ] {
            t.set_world_step(step);
            let p = t.progress_pct();
            assert!(p >= prev && p <= 100.0);
            prev = p;
        }
        assert!((t.progress_pct() - 100.0).abs() < 0.01);
    }

    #[test]
    fn loading_screen_spawns_exactly_one_cancel_button() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let d = super::super::def::load().expect("menu def");
        let mut world = World::new();
        let fonts = UiFonts::default();
        let tracker = LoadingTracker::new("Portland".into(), "Bandit · Raccoon".into(), false);
        let mut cmd_q = bevy::ecs::world::CommandQueue::default();
        {
            let mut commands = Commands::new(&mut cmd_q, &world);
            spawn_loading_ui(&mut commands, &d, &fonts, None, Handle::default(), &tracker, AppState::Building);
        }
        cmd_q.apply(&mut world);
        let cancel_count = world.query::<&CancelBuildButton>().iter(&world).count();
        assert_eq!(cancel_count, 1);
    }

    #[test]
    fn source_display_names_avoid_gis_ml_jargon_and_warn_on_major_failures() {
        for id in [
            "detect_owl",
            "roof_class_owl",
            "land_cover_flair",
            "cama_us",
            "tcd_trees",
            "gbif_fauna",
            "parcels_us_ny_nyc_pluto",
            "lidar_us",
            "osm",
        ] {
            let label = source_display_name(id);
            for jargon in ["OWL", "FLAIR", "CAMA", "SegFormer", "ResNet", "GBIF", "WFS", "COG", "STAC", "LAZ", "OAM-TCD"] {
                assert!(!label.contains(jargon), "{id} label {label:?} leaked jargon {jargon}");
            }
        }

        let mut t = LoadingTracker::new("Test".into(), "Raccoon".into(), false);
        assert!(t.failed_major_warning().is_none());
        t.apply_event(ProgressEvent::SourceDone { id: "nightlights".into(), status: Status::Failed, claims: 0, secs: 0.1 });
        assert!(t.failed_major_warning().is_none());
        t.apply_event(ProgressEvent::SourceDone { id: "osm".into(), status: Status::Failed, claims: 0, secs: 0.2 });
        let warn = t.failed_major_warning().expect("major warning");
        assert!(warn.contains("OpenStreetMap"));
        assert!(warn.contains("fallback"));
    }
}
