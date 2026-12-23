pub mod grass;
pub mod models;

use crate::assets::{ChunkBatcher, ModelLibrary, ModelPart};
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::light::weather::Weather;
use crate::light::{self, Conditions};
use crate::material::{look, Table, World};
use crate::TheMap;
use bevy::camera::visibility::VisibilityRange;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use map::schema::Map;
use render_kit::plane::{bbox, inside};
use render_plants::Season;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct FloraDef {
    pub tree_far: f64,
    pub shrub_far: f64,
    pub fade: f64,
    pub hash_salt: f64,
    pub grass: grass::GrassDef,
}

#[derive(Resource, Clone, Copy)]
pub struct Planted(pub Season);

#[derive(Component)]
pub struct Growth;

fn foliage_stage(s: &Season) -> [i32; 3] {
    [(s.turn * 5.0).round() as i32, (s.leaf * 4.0).round() as i32, (s.bloom > 0.2) as i32]
}

#[derive(Component)]
pub struct DeciduousFoliage;

#[derive(Component)]
pub struct SeasonalBlossom;

fn is_deciduous_conifer_genus(genus: &str) -> bool {
    let g = genus.to_ascii_lowercase();
    matches!(g.as_str(), "larix" | "taxodium" | "metasequoia")
}

fn is_evergreen_key(key: &str) -> bool {
    matches!(
        key,
        "flora/tree_conical_0"
            | "flora/tree_conical_1"
            | "flora/tree_columnar_0"
            | "flora/tree_eucalyptus_0"
            | "flora/tree_casuarina_0"
            | "flora/tree_palm_0"
            | "flora/tree_fan_palm_0"
            | "flora/tree_agave_0"
            | "flora/tree_saguaro_0"
    )
}

fn tree_is_evergreen_conifer(t: &map::schema::Tree, key: &str) -> bool {
    if is_deciduous_conifer_genus(&t.genus) {
        return false;
    }
    let form = t.form.to_ascii_lowercase();
    let leaf = t.leaf.to_ascii_lowercase();
    let sp = format!("{} {}", t.genus, t.species).to_ascii_lowercase();
    matches!(key, "flora/tree_conical_0" | "flora/tree_conical_1")
        || matches!(form.as_str(), "conical" | "pyramidal")
        || matches!(leaf.as_str(), "needleleaved" | "needle")
        || sp.contains("cupressus")
        || sp.contains("cypress")
}

fn tree_is_deciduous(t: &map::schema::Tree, key: &str) -> bool {
    !tree_is_evergreen_conifer(t, key) && models::is_deciduous(t, key)
}

fn backdrop_foliage_tint(p: [f64; 2], key: &str, season: Season, salt: f64) -> Option<[u8; 3]> {
    let h = models::place_hash([p[0] + 11.3, p[1] - 5.9], salt);
    if !is_evergreen_key(key) {
        if season.turn > 0.10 {
            const AUTUMN: [[u8; 3]; 5] = [
                [220, 168, 62],
                [214, 128, 48],
                [192, 86, 44],
                [232, 192, 76],
                [172, 132, 56],
            ];
            let target = AUTUMN[(h * AUTUMN.len() as f64) as usize % AUTUMN.len()];
            let k = season.turn.clamp(0.0, 1.0);
            let blend = |b: u8| (255.0 * (1.0 - k) + b as f64 * k).round().clamp(0.0, 255.0) as u8;
            return Some([blend(target[0]), blend(target[1]), blend(target[2])]);
        }
        if season.leaf < 0.70 {
            return Some([216, 248, 178]);
        }
    }
    const TONES: [[u8; 3]; 4] = [
        [218, 228, 212],
        [236, 244, 230],
        [252, 255, 248],
        [230, 240, 210],
    ];
    Some(TONES[(h * TONES.len() as f64) as usize % TONES.len()])
}

const BUCKET_TREE: u8 = 0;
const BUCKET_SHRUB: u8 = 1;
const BUCKET_FLOWER: u8 = 2;
const BUCKET_TREE_DECIDUOUS: u8 = 3;
const NEAR_PLANT: u8 = 4;
const FAR_PLANT: u8 = 8;

#[derive(Default)]
struct PlantBatches {
    cells: HashMap<(i32, i32), ChunkBatcher>,
    simplified: HashMap<AssetId<Mesh>, Option<ModelPart>>,
}

impl PlantBatches {
    fn push(&mut self, part: &ModelPart, xf: Transform, tint: Option<[u8; 3]>, bucket: u8, fit: Option<&models::TreeFit>) {
        let p = xf.translation;
        let cell = ((p.x / 36.0).floor() as i32, (p.z / 36.0).floor() as i32);
        let batch = self.cells.entry(cell).or_insert_with(|| {
            ChunkBatcher::local(Vec3::new((cell.0 as f32 + 0.5) * 36.0, p.y, (cell.1 as f32 + 0.5) * 36.0))
        });
        let reduced = self.simplified.entry(part.mesh.id()).or_insert_with(|| {
            let full = part.geom.as_ref()?;
            if full.indices.len() < 1200 || (!part.is_foliage && part.mat_name != "bark") {
                return None;
            }
            let small = part.skyline(false);
            (small.geom.as_ref()?.indices.len() * 4 < full.indices.len() * 3).then_some(small)
        });
        if let Some(small) = reduced {
            batch.push_shaped(part, xf, tint, bucket | NEAR_PLANT, fit);
            batch.push_shaped(small, xf, tint, bucket | FAR_PLANT, fit);
        } else {
            batch.push_shaped(part, xf, tint, bucket, fit);
        }
    }
}

fn plant_range(bucket: u8, far: f32, fade: f32) -> VisibilityRange {
    let mut range = VisibilityRange { start_margin: 0.0..0.0, end_margin: (far - fade)..far, use_aabb: false };
    let distance = if bucket & 3 == BUCKET_SHRUB { 44.0_f32 } else { 62.0_f32 };
    let end = (distance + 12.0).min(far - fade);
    let band = (end - 12.0).max(0.0)..end;
    if bucket & NEAR_PLANT != 0 {
        range.end_margin = band;
    } else if bucket & FAR_PLANT != 0 {
        range.start_margin = band;
    }
    range
}

#[allow(clippy::too_many_arguments)]
fn batch_backdrop_trees(
    commands: &mut Commands,
    m: &Map,
    defs: &Defs,
    weather: &Weather,
    place: look::Place,
    season: Season,
    table: &Table,
    lib: &mut ModelLibrary,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<World>,
) {
    let Some(back) = &m.backdrop else {
        return;
    };
    if back.trees.is_empty() {
        return;
    }
    let salt = defs.flora.hash_salt;
    let main_ground = |p: [f64; 2]| m.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let evergreen_share = m
        .trees
        .iter()
        .filter(|t| {
            let key = models::tree_model_key(t, Season::SUMMER, salt);
            !tree_is_deciduous(t, key)
        })
        .count() as f64
        / m.trees.len().max(1) as f64;
    let surface = render_ground::backdrop_ground(m).ok().flatten();
    let back_ground = |p: [f64; 2]| surface.as_ref().map_or_else(|| main_ground(p), |g| g.at(p));
    let range = VisibilityRange { start_margin: 0.0..0.0, end_margin: 780.0..850.0, use_aabb: true };
    let mut batcher = ChunkBatcher::new(80.0);
    let mut models = std::collections::HashMap::new();

    for t in &back.trees {
        if t.height <= 0.0 || surface.as_ref().is_some_and(|g| g.water_level(t.p).is_some()) {
            continue;
        }
        let hk = models::place_hash(t.p, salt + 19.3);
        let key = if hk < evergreen_share {
            "flora/tree_conical_0"
        } else if t.crown > 0.85 * t.height {
            "flora/tree_spreading_0"
        } else if hk > 0.58 {
            "flora/tree_round_1"
        } else {
            "flora/tree_round_0"
        };
        let Some(model) = lib.get_or_load(key, table, defs, weather, place, images, meshes, materials) else {
            continue;
        };
        let z = back_ground(t.p)
            .min(back_ground([t.p[0] + 0.6, t.p[1]]))
            .min(back_ground([t.p[0] - 0.6, t.p[1]]))
            .min(back_ground([t.p[0], t.p[1] + 0.6]))
            .min(back_ground([t.p[0], t.p[1] - 0.6]));
        let z_here = back_ground(t.p);
        let yaw = models::place_hash([t.p[1], t.p[0]], salt) * std::f64::consts::TAU;
        let model_h = model.bounds_max.y.max(0.5);
        let model_w = (model.bounds_max.x - model.bounds_min.x).max(model.bounds_max.z - model.bounds_min.z).max(0.5);
        let target_h = t.height.max(2.5) as f32;
        let target_w = (if t.crown > 0.5 { t.crown } else { t.height * 0.65 }).max(1.2) as f32;
        let sy = target_h / model_h;
        let sxz = (target_w / model_w).clamp(sy * 0.45, sy * 1.65);
        let z_base = z_here.min(z - 0.08 - (model.bounds_min.y * sy) as f64);
        let xform = Transform::from_translation(to_bevy([t.p[0], t.p[1], z_base]))
            .with_rotation(Quat::from_rotation_y(yaw as f32))
            .with_scale(Vec3::new(sxz, sy, sxz));
        let far = t.p[0].abs().max(t.p[1].abs()) - m.meta.half_size > 105.0;
        let parts = models.entry((key, far)).or_insert_with(|| model.parts.iter().map(|p| p.skyline(far)).collect::<Vec<_>>());
        let tint = backdrop_foliage_tint(t.p, key, season, salt);
        for part in parts.iter() {
            let decid = !is_evergreen_key(key) && part.is_foliage;
            let bucket = u8::from(far) + if decid { 2 } else { 0 };
            let part_tint = if part.is_foliage { tint } else { None };
            batcher.push_part(part, xform, part_tint, bucket);
        }
    }
    let built = batcher.build();
    let bare_vis = if season.leaf < 0.05 { Visibility::Hidden } else { Visibility::Inherited };
    for chunk in built {
        let mut entity = commands.spawn((
            Mesh3d(meshes.add(chunk.mesh)),
            MeshMaterial3d(chunk.mat),
            Transform::from_translation(chunk.center),
            range.clone(),
            Growth,
            DespawnOnExit(crate::AppState::Playing),
        ));
        if chunk.bucket >= 2 {
            entity.insert((DeciduousFoliage, bare_vis));
        }
        if chunk.bucket % 2 != 0 {
            entity.insert(NotShadowCaster);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn batch_ground_flowers(
    batcher: &mut ChunkBatcher,
    m: &Map,
    defs: &Defs,
    weather: &Weather,
    place: look::Place,
    table: &Table,
    lib: &mut ModelLibrary,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<World>,
) {
    let salt = defs.flora.hash_salt;
    let ground = |p: [f64; 2]| m.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let mut flower_cells: HashSet<(i32, i32)> = HashSet::new();
    let mut weed_cells: HashSet<(i32, i32)> = HashSet::new();
    let mut flower_mods: [Option<crate::assets::LoadedModel>; 3] = [None, None, None];
    const LAWN_FLOWERS: [&str; 3] = ["flora/lawn_daisy", "flora/lawn_clover", "flora/lawn_buttercup"];
    let mut weed_mod = None;
    const FLOWER_TONES: [[u8; 3]; 4] = [[248, 252, 236], [238, 246, 224], [255, 250, 228], [232, 244, 218]];

    for p in &m.props {
        match p.kind.as_str() {
            "daisy" | "clover" => {
                let patch = models::place_hash([(p.p[0] / 14.0).floor(), (p.p[1] / 14.0).floor()], salt + 91.0);
                let slot = if p.kind == "clover" { 1 } else if patch < 0.24 { 2 } else { 0 };
                let cell = ((p.p[0] / 2.2).floor() as i32, (p.p[1] / 2.2).floor() as i32);
                if !flower_cells.insert(cell) {
                    continue;
                }
                if flower_mods[slot].is_none() {
                    flower_mods[slot] = lib.get_or_load(LAWN_FLOWERS[slot], table, defs, weather, place, images, meshes, materials);
                }
                let Some(model) = flower_mods[slot].as_ref() else {
                    continue;
                };
                let h0 = models::place_hash(p.p, salt + 41.3);
                let h1 = models::place_hash([p.p[1], p.p[0]], salt + 53.7);
                let sy = (1.15 + 0.45 * h0) as f32;
                let sxz = (1.25 + 0.75 * h1) as f32;
                let yaw = (h1 * std::f64::consts::TAU) as f32;
                let xform = Transform::from_translation(to_bevy([p.p[0], p.p[1], ground(p.p)]))
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(Vec3::new(sxz, sy, sxz));
                let tone = FLOWER_TONES[(h0 * FLOWER_TONES.len() as f64) as usize % FLOWER_TONES.len()];
                for part in &model.parts {
                    let part_tint = if part.is_foliage { Some(tone) } else { None };
                    batcher.push_part(part, xform, part_tint, BUCKET_FLOWER);
                }
            }
            "kerb_weed" => {
                let cell = ((p.p[0] / 10.0).floor() as i32, (p.p[1] / 10.0).floor() as i32);
                if !weed_cells.insert(cell) {
                    continue;
                }
                if weed_mod.is_none() {
                    weed_mod = lib.get_or_load("flora/fern", table, defs, weather, place, images, meshes, materials);
                }
                let Some(model) = weed_mod.as_ref() else {
                    continue;
                };
                let h0 = models::place_hash(p.p, salt + 67.1);
                let h1 = models::place_hash([p.p[1], p.p[0]], salt + 79.3);
                let model_h = (model.bounds_max.y - model.bounds_min.y).max(0.15);
                let target_h = (0.14 + 0.08 * h0) as f32;
                let sc = (target_h / model_h).clamp(0.16, 0.9);
                let xform = Transform::from_translation(to_bevy([p.p[0], p.p[1], ground(p.p)]))
                    .with_rotation(Quat::from_rotation_y((h1 * std::f64::consts::TAU) as f32))
                    .with_scale(Vec3::splat(sc));
                for part in &model.parts {
                    batcher.push_part(part, xform, None, BUCKET_FLOWER);
                }
            }
            _ => {}
        }
    }
}

fn lowest_ground_in_footprint(m: &Map, p: [f64; 2], radius: f64) -> f64 {
    let Some(t) = m.terrain.as_ref() else { return 0.0 };
    let mut z = t.at(p);
    if t.nx == 0 || t.ny == 0 || t.cell <= 0.0 {
        return z;
    }
    let r = radius.max(0.25);
    for o in [[r, 0.0], [-r, 0.0], [0.0, r], [0.0, -r]] {
        z = z.min(t.at([p[0] + o[0], p[1] + o[1]]));
    }
    let i0 = ((p[0] - r - t.x0) / t.cell).floor().max(0.0) as usize;
    let j0 = ((p[1] - r - t.y0) / t.cell).floor().max(0.0) as usize;
    let i1 = (((p[0] + r - t.x0) / t.cell).ceil().max(0.0) as usize).min(t.nx.saturating_sub(1));
    let j1 = (((p[1] + r - t.y0) / t.cell).ceil().max(0.0) as usize).min(t.ny.saturating_sub(1));
    for j in j0..=j1 {
        for i in i0..=i1 {
            let vx = t.x0 + i as f64 * t.cell;
            let vy = t.y0 + j as f64 * t.cell;
            if (vx - p[0]).hypot(vy - p[1]) <= r + t.cell * 0.75 {
                z = z.min(t.z[j * t.nx + i] as f64);
            }
        }
    }
    z
}

pub const HEDGE_JITTER: [f64; 2] = [0.92, 0.16];

pub fn hedge_size(br: &map::schema::Barrier) -> (f64, f64) {
    (if br.height > 0.2 { br.height } else { 1.2 }, br.thickness.unwrap_or(0.65).clamp(0.35, 1.8))
}

pub fn shrub_top(sh: &map::schema::Shrub) -> f64 {
    sh.height.clamp(SHRUB_HEIGHT[0], SHRUB_HEIGHT[1]) * (1.0 + SHRUB_SPREAD)
}

const SHRUB_HEIGHT: [f64; 2] = [0.35, 3.2];
const SHRUB_SPREAD: f64 = 0.15;

fn hedge_segment_placement(m: &Map, pt: [f64; 2], h_top: f64, thick: f64, step: f64, bounds_min_y: f32, model_h: f32) -> (f64, f32) {
    let z_c = m.terrain.as_ref().map_or(0.0, |t| t.at(pt));
    let r = (thick.max(step) * 0.65).max(0.55);
    let z_min = lowest_ground_in_footprint(m, pt, r);
    let z_bot = z_min - 0.12;
    let z_hi = z_c + h_top;
    let total_h = (z_hi - z_bot).max(h_top);
    let sy = (total_h as f32) / model_h.max(0.2);
    let z_origin = z_bot - (bounds_min_y * sy) as f64;
    (z_origin, sy)
}

fn shrub_sites(rings: &map::gx::Rings, h: f64, salt: f64, blocked: &map::gx::PolyBoxes, edges: &map::gx::SegIndex) -> Vec<([f64; 2], f64)> {
    let mut sites = Vec::new();
    if rings.iter().all(|r| r.len() < 3) {
        return sites;
    }
    let bb = bbox(rings);
    let step = (h * 0.95).clamp(0.75, 1.8);
    let nx = (((bb[2] - bb[0]) / step).ceil() as usize).clamp(1, 24);
    let ny = (((bb[3] - bb[1]) / step).ceil() as usize).clamp(1, 24);
    let dx = (bb[2] - bb[0]) / nx as f64;
    let dy = (bb[3] - bb[1]) / ny as f64;
    let site = |pt: [f64; 2]| {
        let p = map::gx::P { x: pt[0], y: pt[1] };
        if !inside(rings, pt) || blocked.contains_pt(p) {
            return None;
        }
        let clearance = edges.near(p, 6.0).map_or(6.0, |(_, d, _)| d - 0.04);
        (clearance >= 0.16).then_some((pt, clearance))
    };
    for j in 0..ny {
        for i in 0..nx {
            let cx = bb[0] + (i as f64 + 0.5) * dx;
            let cy = bb[1] + (j as f64 + 0.5) * dy;
            let jx = (models::place_hash([cx, cy], salt) - 0.5) * dx.min(step) * 0.35;
            let jy = (models::place_hash([cy, cx], salt + 3.1) - 0.5) * dy.min(step) * 0.35;
            if let Some(s) = site([cx + jx, cy + jy]).or_else(|| site([cx, cy])) {
                sites.push(s);
            }
        }
    }
    if sites.is_empty() {
        sites.extend(map::ground::shrub_interior(rings).and_then(site));
    }
    sites
}

#[allow(clippy::too_many_arguments)]
fn batch_shrubs_and_hedges(
    batcher: &mut PlantBatches,
    m: &Map,
    dens: &[map::game::Den],
    defs: &Defs,
    weather: &Weather,
    place: look::Place,
    table: &Table,
    lib: &mut ModelLibrary,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<World>,
) {
    let salt = defs.flora.hash_salt;
    let ground = |p: [f64; 2]| m.terrain.as_ref().map_or(0.0, |t| t.at(p));

    let mut den_clears: Vec<([f64; 2], f64)> = Vec::new();
    for den in dens {
        let g = ground(den.p);
        let ground_hosted = !den.z.is_finite() || den.z <= g + 0.5;
        if !ground_hosted || !matches!(den.kind.as_str(), "earth" | "sett" | "burrow" | "under") {
            continue;
        }
        let fl = den.facing[0].hypot(den.facing[1]);
        let f = if fl > 1e-4 { [den.facing[0] / fl, den.facing[1] / fl] } else { [0.0, 1.0] };
        den_clears.push((den.p, 1.05));
        den_clears.push(([den.p[0] + f[0] * 0.75, den.p[1] + f[1] * 0.75], 1.25));
        for &hp in &den.holes {
            den_clears.push((hp, 0.90));
        }
    }

    let exclusions = map::ground::shrub_exclusions(m);
    let blocked = map::gx::PolyBoxes::of(&exclusions);
    let mut edges = map::gx::SegIndex::new();
    edges.add_mp(&exclusions, 0);
    for sh in &m.shrubs {
        let h = sh.height.clamp(SHRUB_HEIGHT[0], SHRUB_HEIGHT[1]);
        for (pt, raw_clearance) in shrub_sites(&sh.rings, h, salt, &blocked, &edges) {
            let mut clearance = raw_clearance;
            let mut skip = false;
            for &(cp, cr) in &den_clears {
                let d = (pt[0] - cp[0]).hypot(pt[1] - cp[1]) - cr;
                if d < 0.25 {
                    skip = true;
                    break;
                }
                clearance = clearance.min(d);
            }
            if skip {
                continue;
            }
            let key = models::shrub_model_key(&sh.species, &sh.form, pt, salt);
            let Some(model) = lib.get_or_load(key, table, defs, weather, place, images, meshes, materials) else { continue };
            let extent = model.bounds_min.abs().max(model.bounds_max.abs());
            let radius = extent.x.hypot(extent.z).max(0.1) as f64;
            let model_h = (model.bounds_max.y - model.bounds_min.y).max(0.2) as f64;
            let h_s = (h * (1.0 - SHRUB_SPREAD + 2.0 * SHRUB_SPREAD * models::place_hash(pt, salt + 7.7))).min(2.6 * clearance);
            let sc_xz = (h_s / model_h).min(3.0).min(clearance / radius);
            let z_c = ground(pt);
            let z_min = lowest_ground_in_footprint(m, pt, (h_s * 0.45).clamp(0.25, 1.0).min(clearance));
            let z_bot = z_min - 0.08 - h_s * 0.18;
            let sc_y = ((z_c + h_s - z_bot) / model_h).min(4.5);
            let z_origin = z_bot - model.bounds_min.y as f64 * sc_y;
            let yaw = models::place_hash([pt[1], pt[0]], salt) * std::f64::consts::TAU;
            let xform = Transform::from_translation(to_bevy([pt[0], pt[1], z_origin]))
                .with_rotation(Quat::from_rotation_y(yaw as f32))
                .with_scale(Vec3::new(sc_xz as f32, sc_y as f32, sc_xz as f32));
            for part in &model.parts {
                batcher.push(part, xform, None, BUCKET_SHRUB, None);
            }
        }
    }

    const HEDGE_TONES: [[u8; 3]; 5] = [
        [214, 232, 204],
        [228, 242, 216],
        [244, 250, 234],
        [220, 238, 210],
        [236, 246, 222],
    ];
    let hedge_model = lib.get_or_load("flora/hedge_segment", table, defs, weather, place, images, meshes, materials);
    if let Some(hmod) = hedge_model {
        let mh = (hmod.bounds_max.y - hmod.bounds_min.y).max(0.2);
        let mx = (hmod.bounds_max.x - hmod.bounds_min.x).max(0.2);
        let mz = (hmod.bounds_max.z - hmod.bounds_min.z).max(0.2);
        for br in &m.barriers {
            if br.kind != "hedge" && br.form != "hedge" {
                continue;
            }
            let (h, thick) = hedge_size(br);
            let mut along_total = 0.0f64;
            for seg in br.line.windows(2) {
                let (a, c) = (seg[0], seg[1]);
                let dx = c[0] - a[0];
                let dy = c[1] - a[1];
                let len = dx.hypot(dy);
                if len < 0.2 {
                    continue;
                }
                let ux = dx / len;
                let uy = dy / len;
                let yaw = ux.atan2(uy);
                let n = (len / 0.78).ceil().max(1.0) as usize;
                let step = len / n as f64;
                for k in 0..n {
                    let s = (k as f64 + 0.5) * step;
                    let gpos = along_total + s;
                    if br.gates.iter().any(|g| gpos >= g.from && gpos <= g.to) {
                        continue;
                    }
                    let pt = [a[0] + ux * s, a[1] + uy * s];
                    let hj = HEDGE_JITTER[0] + HEDGE_JITTER[1] * models::place_hash(pt, salt + 13.7);
                    let wj = HEDGE_JITTER[0] + HEDGE_JITTER[1] * models::place_hash([pt[1], pt[0]], salt + 29.3);
                    let cj = models::place_hash([pt[0] + 5.3, pt[1] - 7.1], salt + 43.9);
                    let flip = if k % 2 == 1 { std::f32::consts::PI } else { 0.0 };
                    let (z_origin, sy) = hedge_segment_placement(m, pt, h * hj, thick * wj, step, hmod.bounds_min.y, mh);
                    let xform = Transform::from_translation(to_bevy([pt[0], pt[1], z_origin]))
                        .with_rotation(Quat::from_rotation_y(-yaw as f32 + flip))
                        .with_scale(Vec3::new(((thick * wj) as f32) / mx, sy, ((step * 1.28) as f32) / mz));
                    let tone = HEDGE_TONES[(cj * HEDGE_TONES.len() as f64) as usize % HEDGE_TONES.len()];
                    for part in &hmod.parts {
                        let part_tint = if part.is_foliage { Some(tone) } else { None };
                        batcher.push(part, xform, part_tint, BUCKET_SHRUB, None);
                    }
                }
                along_total += len;
            }
        }
    }
}

fn crown_floor(key: &str) -> f64 {
    if key.starts_with("flora/tree_round") || key.starts_with("flora/tree_spreading") || key.starts_with("flora/tree_vase") {
        0.52
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_world_flora(
    mut commands: Commands,
    map: Res<TheMap>,
    game_props: Option<Res<crate::stream::WorldGameProps>>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    planted: Res<Planted>,
    table: Res<Table>,
    mut lib: ResMut<ModelLibrary>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<World>>,
) {
    let m: &Map = &map.0;
    let season = light::season::at_meta(&conditions.time, &m.meta, m.season.as_ref(), &defs.light.season);
    let _ = planted;
    let weather = light::effective_weather(&conditions, m);
    let salt = defs.flora.hash_salt;
    let lighting = light::lighting(&conditions, &m.meta, &defs.light);
    let place = light::place(m, &lighting, &defs.light);
    let ground = |p: [f64; 2]| m.terrain.as_ref().map_or(0.0, |t| t.at(p));

    let fade = defs.flora.fade.max(1.0) as f32;
    let t_far = defs.flora.tree_far.max(fade as f64 + 10.0) as f32 + 32.0;
    let s_far = defs.flora.shrub_far.max(fade as f64 + 10.0) as f32 + 32.0;
    let mut plants = PlantBatches::default();
    let flower_range = VisibilityRange { start_margin: 0.0..0.0, end_margin: 58.0..70.0, use_aabb: true };

    let mut batcher = ChunkBatcher::new(64.0);

    for t in &m.trees {
        if t.height <= 0.0 {
            continue;
        }
        let key = models::tree_model_key(t, season, salt);
        let Some(model) = lib.get_or_load(key, &table, &defs, &weather, place, &mut images, &mut meshes, &mut materials) else {
            continue;
        };
        let z = [
            ground(t.p),
            ground([t.p[0] + 0.45, t.p[1]]),
            ground([t.p[0] - 0.45, t.p[1]]),
            ground([t.p[0], t.p[1] + 0.45]),
            ground([t.p[0], t.p[1] - 0.45]),
        ]
        .into_iter()
        .fold(f64::INFINITY, f64::min);
        let yaw = models::place_hash([t.p[1], t.p[0]], salt) * std::f64::consts::TAU;
        let model_h = model.bounds_max.y.max(0.5);
        let model_w = (model.bounds_max.x - model.bounds_min.x).max(model.bounds_max.z - model.bounds_min.z).max(0.5);
        let target_h = t.height.max(1.5) as f32;
        let target_w = (if t.crown > 0.5 { t.crown } else { t.height * 0.65 }).max(crown_floor(key) * t.height).max(0.8) as f32;
        let sy = target_h / model_h;
        let mut sxz = (target_w / model_w).clamp(sy * 0.45, sy * 1.65);
        let reach_r = (model_w * sxz * 0.5) as f64;
        let mut min_wall_d = f64::INFINITY;
        for b in &m.buildings {
            if b.eave < 2.2 {
                continue;
            }
            let Some(ring) = b.rings.first() else { continue };
            let bb = render_kit::plane::bbox(&b.rings);
            if t.p[0] + reach_r < bb[0] || t.p[0] - reach_r > bb[2] || t.p[1] + reach_r < bb[1] || t.p[1] - reach_r > bb[3] {
                continue;
            }
            for w in ring.windows(2) {
                let d = render_kit::plane::seg_dist(t.p, w[0], w[1]);
                if d < min_wall_d {
                    min_wall_d = d;
                }
            }
        }
        if min_wall_d.is_finite() && min_wall_d < reach_r {
            let max_sxz = (((min_wall_d - 0.12).max(0.45) * 2.0) as f32) / model_w;
            sxz = sxz.min(max_sxz).max(sy * 0.34);
        }
        let base = ground(t.p).min(z - 0.06 - (model.bounds_min.y * sy) as f64);
        let xform = Transform::from_translation(to_bevy([t.p[0], t.p[1], base]))
            .with_rotation(Quat::from_rotation_y(yaw as f32))
            .with_scale(Vec3::new(sxz, sy, sxz));
        let decid = tree_is_deciduous(t, key);
        let tree_season = if decid { season } else { Season::SUMMER };
        let mut fit = models::TreeFit::new(t, &model, key, xform.scale, tree_season, salt);
        if fit.leaf_share <= 0.0 {
            fit.leaf_share = 1.0;
        }
        let tint = models::foliage_tint(t, key, tree_season, salt);
        for part in &model.parts {
            let bucket = if decid && part.is_foliage { BUCKET_TREE_DECIDUOUS } else { BUCKET_TREE };
            let part_tint = if part.is_foliage { tint } else { None };
            plants.push(part, xform, part_tint, bucket, Some(&fit));
        }
    }

    let empty_dens: &[map::game::Den] = &[];
    let dens = game_props.as_deref().map_or(empty_dens, |gp| gp.dens.as_slice());
    batch_shrubs_and_hedges(
        &mut plants,
        m,
        dens,
        &defs,
        &weather,
        place,
        &table,
        &mut lib,
        &mut images,
        &mut meshes,
        &mut materials,
    );

    batch_ground_flowers(
        &mut batcher,
        m,
        &defs,
        &weather,
        place,
        &table,
        &mut lib,
        &mut images,
        &mut meshes,
        &mut materials,
    );

    let built = batcher.build();
    let decid_vis = if season.leaf < 0.05 { Visibility::Hidden } else { Visibility::Inherited };
    let flower_vis = if season.leaf < 0.05 || weather.snow > 0.35 { Visibility::Hidden } else { Visibility::Inherited };
    for chunk in built.into_iter().chain(plants.cells.into_values().flat_map(ChunkBatcher::build)) {
        let kind = chunk.bucket & 3;
        let range = match kind {
            BUCKET_TREE | BUCKET_TREE_DECIDUOUS => plant_range(chunk.bucket, t_far, fade),
            BUCKET_SHRUB => plant_range(chunk.bucket, s_far, fade),
            _ => flower_range.clone(),
        };
        let mut e = commands.spawn((
            Mesh3d(meshes.add(chunk.mesh)),
            MeshMaterial3d(chunk.mat),
            Transform::from_translation(chunk.center),
            range,
            Growth,
            DespawnOnExit(crate::AppState::Playing),
        ));
        if kind != BUCKET_FLOWER {
            e.insert(bevy::mesh::MeshTag::new(1));
        }
        if kind == BUCKET_TREE_DECIDUOUS {
            e.insert((DeciduousFoliage, decid_vis));
        }
        if chunk.bucket == BUCKET_FLOWER {
            e.insert((NotShadowCaster, SeasonalBlossom, flower_vis));
        }
    }

    batch_backdrop_trees(
        &mut commands,
        m,
        &defs,
        &weather,
        place,
        season,
        &table,
        &mut lib,
        &mut images,
        &mut meshes,
        &mut materials,
    );
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn sync_season(
    conditions: Res<Conditions>,
    defs: Res<Defs>,
    map: Res<TheMap>,
    mut planted: Option<ResMut<Planted>>,
    mut sets: ParamSet<(
        Query<&mut Visibility, With<DeciduousFoliage>>,
        Query<&mut Visibility, With<SeasonalBlossom>>,
    )>,
    mut last: Local<Option<(light::sky::RenderTime, f64)>>,
    mut stage: Local<Option<[i32; 3]>>,
    grown: Query<Entity, With<Growth>>,
    mut lib: ResMut<ModelLibrary>,
    mut commands: Commands,
) {
    let weather = light::effective_weather(&conditions, &map.0);
    let key = (conditions.time, weather.snow);
    if !conditions.is_changed() && *last == Some(key) {
        return;
    }
    *last = Some(key);
    let season = light::season::at_meta(&conditions.time, &map.0.meta, map.0.season.as_ref(), &defs.light.season);
    if let Some(p) = planted.as_mut() {
        p.0 = season;
    }
    let now = foliage_stage(&season);
    if grown.is_empty() {
        *stage = None;
    } else if stage.replace(now).is_some_and(|was| was != now) {
        for e in &grown {
            commands.entity(e).despawn();
        }
        lib.forget("flora/");
        commands.run_system_cached(spawn_world_flora);
        commands.run_system_cached(crate::stream::release_static_geom);
        return;
    }
    let tree_vis = if season.leaf < 0.05 { Visibility::Hidden } else { Visibility::Inherited };
    for mut v in &mut sets.p0() {
        if *v != tree_vis {
            *v = tree_vis;
        }
    }
    let flower_vis = if season.leaf < 0.05 || weather.snow > 0.35 { Visibility::Hidden } else { Visibility::Inherited };
    for mut v in &mut sets.p1() {
        if *v != flower_vis {
            *v = flower_vis;
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<grass::RootHeights>();
    app.add_systems(Update, grass::grow.before(crate::play::figures::draw).run_if(in_state(crate::AppState::Playing)).run_if(resource_exists::<Planted>));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_plant_ranges_share_one_transition_and_keep_the_outer_fade() {
        for quality in crate::quality::QualityPreset::ALL {
            let spec = quality.spec();
            for kind in [BUCKET_SHRUB, BUCKET_TREE, BUCKET_TREE_DECIDUOUS] {
                let far = if kind == BUCKET_SHRUB { spec.shrub_far } else { spec.tree_far } + 32.0;
                let near = plant_range(kind | NEAR_PLANT, far, 30.0);
                let reduced = plant_range(kind | FAR_PLANT, far, 30.0);
                assert_eq!(near.end_margin, reduced.start_margin);
                assert_eq!(reduced.end_margin, far - 30.0..far);
                assert!(near.end_margin.start >= 40.0 && near.end_margin.end <= reduced.end_margin.start);
                assert!(!near.use_aabb && !reduced.use_aabb);
            }
        }
    }

    #[test]
    fn shrub_roots_and_crown_radii_respect_road_edges_and_planting_holes() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let road = map::gx::mp(map::gx::rect_poly(-2.0, -10.0, 2.0, 10.0));
        let blocked = map::gx::PolyBoxes::of(&road);
        let mut edges = map::gx::SegIndex::new();
        edges.add_mp(&road, 0);
        let small = map::gx::rings_of(&map::gx::mp(map::gx::rect_poly(-0.2, -0.2, 0.2, 0.2)));
        assert!(shrub_sites(&small, 1.8, 1.0, &blocked, &edges).is_empty());
        let mut patch = map::gx::rings_of(&map::gx::mp(map::gx::rect_poly(1.0, -3.0, 5.0, 3.0)));
        patch.extend(map::gx::rings_of(&map::gx::mp(map::gx::rect_poly(2.6, -1.0, 4.7, 1.0))));
        for seed in 0..32 {
            let sites = shrub_sites(&patch, 1.8, seed as f64, &blocked, &edges);
            assert!(!sites.is_empty());
            for (p, radius) in sites {
                assert!(inside(&patch, p));
                assert!(p[0] - radius >= 2.0);
            }
        }
    }

    #[test]
    fn steep_slope_hedge_extends_below_lowest_local_dem_vertex() {
        let (nx, ny, cell) = (11, 11, 2.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            let y = -10.0 + j as f64 * cell;
            for i in 0..nx {
                z[j * nx + i] = (0.75 * y) as f32;
            }
        }
        let m = Map {
            terrain: Some(map::schema::Terrain { cell, x0: -10.0, y0: -10.0, nx, ny, datum: 0.0, z, filled: vec![] }),
            ..Default::default()
        };
        let (z_origin, sy) = hedge_segment_placement(&m, [0.0, 0.0], 1.2, 0.7, 0.8, 0.0, 1.0);
        let lo = lowest_ground_in_footprint(&m, [0.0, 0.0], 0.5);
        assert!(z_origin < lo - 0.05, "hedge base {z_origin} must extend below lowest local DEM {lo}");
        assert!(z_origin + sy as f64 >= 1.19, "hedge top must remain at full height above center");
    }

    #[test]
    fn evergreen_conifers_never_become_deciduous_even_when_tagged_deciduous() {
        let pine = map::schema::Tree {
            p: [0.0, 0.0],
            height: 10.0,
            crown: 4.0,
            crown_base: 2.0,
            leaf: "broadleaved".into(),
            species: String::new(),
            genus: String::new(),
            leaf_cycle: "deciduous".into(),
            trunk: 0.3,
            form: "conical".into(),
            form_from: "fill/complete".into(),
            profile: Vec::new(),
            source: "test".into(),
            inferred: false,
            filled_by: String::new(),
        };
        let key = models::tree_model_key(&pine, Season { leaf: 0.0, turn: 0.0, bloom: 0.0 }, 1.0);
        assert!(matches!(key, "flora/tree_conical_0" | "flora/tree_conical_1"));
        assert!(!tree_is_deciduous(&pine, key));

        let mut larch = pine.clone();
        larch.genus = "Larix".into();
        assert!(tree_is_deciduous(&larch, key));
    }
}
