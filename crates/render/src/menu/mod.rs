pub mod def;
mod layout;
pub mod loading;
pub mod picker;
mod preview;
mod species;
pub mod tiles;
mod update;
#[cfg(test)]
mod tests;

use crate::assets::{LoadedSkinnedModel, ModelLibrary};
use crate::defs::Defs;
use crate::light::weather::Weather;
use crate::material::{look, Table, World as WorldMat};
use crate::play::figures::figure_model_key;
use crate::ui::{set_disp, spawn_icon, UiFonts, COL_DIVIDER, COL_MUTED};
use crate::{AppState, AssetRoot};
use bevy::camera::{ClearColorConfig, Exposure, Hdr, RenderTarget};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;
use bevy::render::view::Msaa;
use bevy::text::FontSource;
use bevy::window::PrimaryWindow;
use def::MenuDef;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

pub use layout::enter_menu;
pub use preview::{sync_wildlife_preview, WildlifePreview, WildlifePreviewCam};
pub use species::{default_name, local_wildlife, species_label};
pub use update::update_menu;

const MAX_SPECIES_CARDS: usize = 14;
const MAX_PREVIEW_WILDLIFE: usize = 6;

const COL_GOLD: Color = Color::srgb_u8(232, 198, 124);
const COL_PARCHMENT: Color = Color::srgb_u8(240, 236, 226);
const COL_TITLE: Color = Color::srgb_u8(238, 224, 188);
const COL_DARK_INK: Color = Color::srgb_u8(16, 20, 28);

#[derive(Resource, Clone)]
pub struct MenuAssets {
    pub title_backdrop: Handle<Image>,
    pub territory_backdrop: Handle<Image>,
}

fn load_backdrop_or_fallback(path: &Path) -> Image {
    if let Ok(bytes) = std::fs::read(path) {
        if let Ok(dyn_img) = image::load_from_memory(&bytes) {
            let rgba = dyn_img.to_rgba8();
            let (w, h) = rgba.dimensions();
            return Image::new(
                bevy::render::render_resource::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                bevy::render::render_resource::TextureDimension::D2,
                rgba.into_raw(),
                bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                bevy::asset::RenderAssetUsages::default(),
            );
        }
    }
    Image::new(
        bevy::render::render_resource::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        vec![10, 14, 22, 255],
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    )
}

pub fn load_menu_assets(root: &Path, images: &mut Assets<Image>) -> MenuAssets {
    MenuAssets {
        title_backdrop: images.add(load_backdrop_or_fallback(&root.join("assets/menu/title_backdrop.jpg"))),
        territory_backdrop: images.add(load_backdrop_or_fallback(&root.join("assets/menu/territory_backdrop.jpg"))),
    }
}

pub fn load_display_font(root: &Path, fonts: &mut Assets<Font>) -> Option<Handle<Font>> {
    let bytes = std::fs::read(root.join("assets/fonts/sign_serif.ttf")).ok()?;
    Some(fonts.add(Font::from_bytes(bytes)))
}

#[derive(Clone, Debug)]
pub struct Location {
    pub lat: f64,
    pub lon: f64,
    pub label: String,
    pub ready: bool,
}

#[derive(Clone, Debug)]
pub struct ResumableSave {
    pub dir: PathBuf,
    pub map_path: PathBuf,
    pub lat: f64,
    pub lon: f64,
    pub half: f64,
    pub place: String,
    pub species: String,
    pub name: String,
    pub slot: String,
    pub modified: std::time::SystemTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MenuScreen {
    #[default]
    Threshold,
    Territory,
    Wildlife,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MenuField {
    #[default]
    None,
    Address,
    Name,
}

#[derive(Resource)]
pub struct MenuState {
    pub root: PathBuf,
    pub screen: MenuScreen,
    pub address: String,
    pub location: Option<Location>,
    pub resumable: Option<ResumableSave>,
    pub species: Vec<String>,
    pub selected_idx: usize,
    pub name: String,
    pub name_custom: bool,
    pub name_seed: usize,
    pub female: bool,
    pub status: String,
    pub focused_field: MenuField,
    pub all_selected: bool,
    pub clipboard: String,
    pub pick: picker::Pick,
}

impl MenuState {
    pub fn new(root: PathBuf, d: &MenuDef) -> Self {
        let resumable = find_latest_save(&root, &d.builds, "saves");
        Self {
            root,
            screen: MenuScreen::Threshold,
            address: String::new(),
            location: None,
            resumable,
            species: Vec::new(),
            selected_idx: 0,
            name: String::new(),
            name_custom: false,
            name_seed: 0,
            female: true,
            status: String::new(),
            focused_field: MenuField::None,
            all_selected: false,
            clipboard: String::new(),
            pick: picker::Pick::new(d),
        }
    }

    pub fn selected_species(&self) -> &str {
        self.species.get(self.selected_idx).map(String::as_str).unwrap_or("red_fox")
    }

    pub fn gender_key(&self) -> &'static str {
        if self.female { "female" } else { "male" }
    }

    pub fn effective_name(&self) -> String {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            default_name(self.selected_species(), self.female, self.name_seed).to_string()
        } else {
            trimmed.to_string()
        }
    }

    pub fn sync_default_name(&mut self) {
        if !self.name_custom {
            self.name = default_name(self.selected_species(), self.female, self.name_seed).to_string();
        }
    }

    pub fn set_location(&mut self, d: &MenuDef, lat: f64, lon: f64, label: String) {
        let half = d.default_half();
        let (dir, ready) = build_dir(&self.root, &d.builds, lat, lon, half, &label);
        let prev = self.species.get(self.selected_idx).cloned();
        self.species = local_wildlife(lat, lon, ready.then_some(dir.as_path()));
        self.selected_idx = prev.and_then(|p| self.species.iter().position(|s| s == &p)).unwrap_or(0);
        self.sync_default_name();
        self.location = Some(Location { lat, lon, label, ready });
    }
}

fn read_map_header_label(map_path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(map_path).ok()?;
    let mut buf = [0u8; 768];
    let n = f.read(&mut buf).ok()?;
    let head = String::from_utf8_lossy(&buf[..n]);
    let marker = "\"label\":\"";
    let start = head.find(marker)? + marker.len();
    let rest = &head[start..];
    let end = rest.find('"')?;
    let raw = rest[..end].trim();
    (!raw.is_empty()).then(|| raw.to_string())
}

fn parse_save_identity(simlog_path: &Path) -> (String, String) {
    let fallback = ("red_fox".to_string(), "Vixen".to_string());
    let Ok(f) = std::fs::File::open(simlog_path) else { return fallback };
    let mut lines = BufReader::new(f).lines();
    let _ = lines.next();
    let Some(Ok(line)) = lines.next() else { return fallback };
    let Some(json_str) = line.strip_prefix("spec ") else { return fallback };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str) else { return fallback };
    let player = val.get("player");
    let kind = player
        .and_then(|p| p.get("kind"))
        .and_then(|v| v.as_str())
        .map(sim::skills::canonical_species)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "red_fox".to_string());
    let name = player
        .and_then(|p| p.get("name"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Vixen")
        .to_string();
    (kind, name)
}

fn parse_dir_coords(dir_name: &str) -> (f64, f64, f64) {
    let parts: Vec<&str> = dir_name.split('_').collect();
    if parts.len() >= 3 {
        if let (Ok(lat), Ok(lon), Ok(half)) = (parts[0].parse(), parts[1].parse(), parts[2].parse()) {
            return (lat, lon, half);
        }
    }
    (48.94455, 2.34099, 250.0)
}

pub fn find_latest_save(root: &Path, builds: &str, saves_dir: &str) -> Option<ResumableSave> {
    let base = root.join(builds);
    let Ok(entries) = std::fs::read_dir(&base) else { return None };
    let mut best: Option<ResumableSave> = None;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() || !is_built(&dir) {
            continue;
        }
        let Ok(slots) = sim::replay::log::slots(&dir.join(saves_dir)) else { continue };
        let Some((slot, slot_path, modified)) = slots.into_iter().next() else { continue };
        if best.as_ref().is_some_and(|b| b.modified >= modified) {
            continue;
        }
        let (species, name) = parse_save_identity(&slot_path);
        let dir_name = dir.file_name().and_then(|s| s.to_str()).unwrap_or_default();
        let (lat, lon, half) = parse_dir_coords(dir_name);
        let map_path = dir.join("map.json");
        let place = read_map_header_label(&map_path)
            .map(|l| short_place_label(&l))
            .unwrap_or_else(|| dir_name.to_string());
        best = Some(ResumableSave {
            dir,
            map_path,
            lat,
            lon,
            half,
            place,
            species,
            name,
            slot,
            modified,
        });
    }
    best
}

fn build_dir(root: &Path, builds: &str, lat: f64, lon: f64, half: f64, label: &str) -> (PathBuf, bool) {
    let base = root.join(builds);
    let name = format!("{lat:.4}_{lon:.4}_{half:.0}");
    let place = observe::world::Place { lat, lon, half, label: label.into() };
    let mut dir = base.join(&name);
    let mut generation = 1;
    loop {
        let ready = observe::build::is_build_fresh(&dir, &place);
        if ready || sim::replay::log::slots(&dir.join("saves")).is_ok_and(|slots| slots.is_empty()) {
            return (dir, ready);
        }
        generation += 1;
        dir = base.join(format!("{name}_{generation}"));
    }
}

pub fn is_built(dir: &Path) -> bool {
    dir.join("map.json").is_file() && dir.join("game.json").is_file()
}

fn is_street_number_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 6
        && !token.contains(' ')
        && !token.contains('.')
        && token.chars().next().is_some_and(|c| c.is_ascii_digit())
        && token.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/'))
}

fn merged_place_parts(raw: &str) -> Vec<String> {
    let parts: Vec<&str> = raw.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 && is_street_number_token(parts[0]) {
        let mut out = Vec::with_capacity(parts.len() - 1);
        out.push(format!("{} {}", parts[0], parts[1]));
        for p in &parts[2..] {
            out.push((*p).to_string());
        }
        return out;
    }
    parts.into_iter().map(str::to_string).collect()
}

pub fn short_place_label(raw: &str) -> String {
    let parts = merged_place_parts(raw);
    if parts.len() <= 3 {
        return parts.join(", ");
    }
    let mut picked = vec![parts[0].as_str(), parts[1].as_str()];
    if let Some(last) = parts.last() {
        if last != &parts[1] {
            picked.push(last.as_str());
        }
    }
    picked.join(", ")
}

pub fn place_head_and_sub(raw: &str) -> (String, String) {
    let short = short_place_label(raw);
    let parts = merged_place_parts(&short);
    if parts.len() == 2 && parts[0].parse::<f64>().is_ok() && parts[1].parse::<f64>().is_ok() {
        return (short, "Selected Neighbourhood".to_string());
    }
    let head = parts.first().cloned().unwrap_or_else(|| short.clone());
    let sub = if parts.len() > 1 { parts[1..].join(", ") } else { "Selected Neighbourhood".to_string() };
    (head, sub)
}


#[derive(Component)]
pub struct TerritoryUiBlocker;


#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum MenuBtn {
    Continue,
    NewTerritory,
    Settings,
    Quit,
    BackToThreshold,
    Search,
    AddressInput,
    ToWildlife,
    BackToTerritory,
    NameInput,
    RandomName,
    GenderFemale,
    GenderMale,
    Play,
}

#[derive(Component, Clone, Copy)]
pub struct SpeciesCardBtn(pub usize);

#[derive(Component)]
pub struct SpeciesScroll;

#[derive(Resource)]
pub struct MenuUiHandles {
    pub screen_threshold: Entity,
    pub screen_territory: Entity,
    pub screen_wildlife: Entity,
    pub continue_btn: Entity,
    pub continue_sub: Entity,
    pub nav_rows: [(MenuBtn, Entity, Entity, Entity); 4],
    pub back_threshold_btn: Entity,
    pub address_box: Entity,
    pub address_text: Entity,
    pub search_btn: Entity,
    pub territory_name: Entity,
    pub territory_sub: Entity,
    pub territory_char: Entity,
    pub territory_ready: Entity,
    pub preview_slots: [(Entity, Entity, Entity); MAX_PREVIEW_WILDLIFE],
    pub status_text: Entity,
    pub to_wildlife_btn: Entity,
    pub to_wildlife_label: Entity,
    pub back_territory_label: Entity,
    pub wildlife_count: Entity,
    pub species_cards: [(Entity, Entity, Entity, Entity); MAX_SPECIES_CARDS],
    pub name_box: Entity,
    pub name_text: Entity,
    pub random_btn: Entity,
    pub gender_f_btn: Entity,
    pub gender_f_text: Entity,
    pub gender_m_btn: Entity,
    pub gender_m_text: Entity,
    pub bio_line1: Entity,
    pub bio_line2: Entity,
    pub stage_preview: Entity,
    pub stage_medallion: Entity,
    pub stage_icon: Entity,
    pub stage_title: Entity,
    pub stage_meta: Entity,
    pub play_btn: Entity,
    pub play_label: Entity,
}


pub fn exit_menu(mut commands: Commands) {
    commands.remove_resource::<MenuUiHandles>();
    commands.remove_resource::<WildlifePreview>();
}
