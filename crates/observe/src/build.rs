use map::defs;
use crate::fuse;
use map::ledger::{Ledger, ProgressEvent};
use map::proj::Proj;
use crate::world::{Place, World};
use sources;
use anyhow::{anyhow, bail, Result};
use geo::{Area, BooleanOps};
use serde::Deserialize;
use std::path::Path;
use std::time::Instant;

const BUILD_META_VERSION: u32 = 3;
const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

pub type FillFn = dyn Fn(&map::area::ObservedArea, &mut Ledger) -> Result<map::schema::Map>;
pub type GameFn = dyn Fn(&map::schema::Map, &mut Ledger) -> Result<map::game::GameLayer>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildMode {
    Always,
    IfStale,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildFingerprint {
    pub version: u32,
    pub pipeline_hash: String,
    pub defs_hash: String,
    pub sources_hash: String,
    pub fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BuildMeta {
    pub version: u32,
    pub lat: f64,
    pub lon: f64,
    pub half: f64,
    pub label: String,
    pub pipeline_hash: String,
    pub defs_hash: String,
    pub sources_hash: String,
    pub fingerprint: String,
    pub area_hash: String,
    pub map_hash: String,
    pub game_hash: String,
    pub streets: usize,
    pub lots: usize,
    pub buildings: usize,
    pub barriers: usize,
    pub trees: usize,
    pub surfaces: usize,
}

#[derive(Clone, Debug)]
pub struct BuildStats {
    pub cached: bool,
    pub elapsed_s: f64,
    pub label: String,
    pub streets: usize,
    pub lots: usize,
    pub buildings: usize,
    pub barriers: usize,
    pub trees: usize,
    pub surfaces: usize,
    pub fingerprint: String,
}

fn fnv_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

fn collect_files(root: &Path, dir: &Path, ext: &str, skip_dirs: &[&str], out: &mut Vec<(String, std::path::PathBuf)>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_dir() {
            let name = entry.file_name();
            if skip_dirs.iter().any(|s| name == *s) {
                continue;
            }
            collect_files(root, &p, ext, skip_dirs, out)?;
        } else if p.extension().and_then(|e| e.to_str()) == Some(ext) {
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            out.push((rel, p));
        }
    }
    Ok(())
}

fn hash_tree(dir: &Path, ext: &str, skip_dirs: &[&str]) -> Result<String> {
    let mut files = vec![];
    collect_files(dir, dir, ext, skip_dirs, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut h = FNV_OFFSET;
    for (rel, path) in files {
        h = fnv_update(h, rel.as_bytes());
        h = fnv_update(h, &[0]);
        let bytes = std::fs::read(&path)?;
        h = fnv_update(h, &bytes.len().to_le_bytes());
        h = fnv_update(h, &bytes);
    }
    Ok(format!("{h:016x}"))
}

pub fn pipeline_fingerprint(place: &Place) -> Result<BuildFingerprint> {
    let root = defs::root();
    let pipeline_toml = std::fs::read(root.join("defs").join("pipeline.toml")).unwrap_or_default();
    let mut ph = FNV_OFFSET;
    ph = fnv_update(ph, &BUILD_META_VERSION.to_le_bytes());
    ph = fnv_update(ph, env!("CARGO_PKG_VERSION").as_bytes());
    ph = fnv_update(ph, &pipeline_toml);
    let pipeline_hash = format!("{ph:016x}");
    let defs_hash = hash_tree(&root.join("defs"), "toml", &[])?;
    let models_hash = hash_tree(&root.join("defs").join("models"), "json", &[])?;
    let sources_only = hash_tree(&root.join("sources"), "json", &["blocked"])?;
    let sources_hash = sources::hash_bytes(format!("{sources_only}:{models_hash}").as_bytes());
    let fp_input = format!(
        "{BUILD_META_VERSION}:{pipeline_hash}:{defs_hash}:{sources_hash}:{:.7}:{:.7}:{:.3}:{}",
        place.lat, place.lon, place.half, place.label
    );
    let fingerprint = sources::hash_bytes(fp_input.as_bytes());
    Ok(BuildFingerprint { version: BUILD_META_VERSION, pipeline_hash, defs_hash, sources_hash, fingerprint })
}

pub fn is_build_fresh(dir: &Path, place: &Place) -> bool {
    if sources::cache::bypass_cache() {
        return false;
    }
    if !dir.join("area.json").is_file() || !dir.join("map.json").is_file() || !dir.join("game.json").is_file() {
        return false;
    }
    let Ok(bytes) = std::fs::read(dir.join("build_meta.json")) else {
        return false;
    };
    let Ok(meta) = serde_json::from_slice::<BuildMeta>(&bytes) else {
        return false;
    };
    let Ok(fp) = pipeline_fingerprint(place) else {
        return false;
    };
    meta.version == BUILD_META_VERSION && meta.fingerprint == fp.fingerprint && meta.label == place.label
        && (meta.lat - place.lat).abs() < 1e-7 && (meta.lon - place.lon).abs() < 1e-7 && (meta.half - place.half).abs() < 0.001
        && [("area.json", meta.area_hash), ("map.json", meta.map_hash), ("game.json", meta.game_hash)]
            .iter().all(|(name, hash)| std::fs::read(dir.join(name)).is_ok_and(|bytes| sources::hash_bytes(&bytes) == *hash))
}

pub fn is_dir_fresh(dir: &Path) -> bool {
    let Ok(bytes) = std::fs::read(dir.join("build_meta.json")) else {
        return false;
    };
    let Ok(meta) = serde_json::from_slice::<BuildMeta>(&bytes) else {
        return false;
    };
    let place = Place { lat: meta.lat, lon: meta.lon, half: meta.half, label: meta.label };
    is_build_fresh(dir, &place)
}

pub fn invalidate_stale(dir: &Path, place: &Place) -> Result<bool> {
    let any = dir.join("area.json").exists() || dir.join("map.json").exists() || dir.join("game.json").exists() || dir.join("build_meta.json").exists();
    if !any || is_build_fresh(dir, place) {
        return Ok(false);
    }
    for name in ["build_meta.json", "area.json", "map.json", "game.json"] {
        let p = dir.join(name);
        if p.exists() {
            std::fs::remove_file(&p)?;
        }
    }
    Ok(true)
}

pub fn run_pipeline(place: Place, out: &Path, ledger: Ledger, mode: BuildMode, concepts: &Concepts, fill: &FillFn, game: &GameFn) -> Result<BuildStats> {
    std::fs::create_dir_all(out)?;
    let _lock = sources::cache::FileLock::acquire(&out.join("build"))?;
    let t = Instant::now();
    if mode == BuildMode::IfStale && is_build_fresh(out, &place) {
        let meta: BuildMeta = serde_json::from_slice(&std::fs::read(out.join("build_meta.json"))?)?;
        return Ok(BuildStats {
            cached: true,
            elapsed_s: t.elapsed().as_secs_f64(),
            label: place.label,
            streets: meta.streets,
            lots: meta.lots,
            buildings: meta.buildings,
            barriers: meta.barriers,
            trees: meta.trees,
            surfaces: meta.surfaces,
            fingerprint: meta.fingerprint,
        });
    }
    let fp = pipeline_fingerprint(&place)?;
    let (area_res, mut ledger) = build_area(place.clone(), ledger, concepts);
    let area = match area_res {
        Ok(a) => a,
        Err(e) => {
            let _ = sources::cache::write_atomic(&out.join("ledger.json"), &serde_json::to_vec_pretty(&ledger)?);
            return Err(e);
        }
    };
    if ledger.is_cancelled() {
        let _ = sources::cache::write_atomic(&out.join("ledger.json"), &serde_json::to_vec_pretty(&ledger)?);
        bail!("cancelled");
    }
    let area_bytes = serde_json::to_vec(&area)?;
    let area_hash = sources::hash_bytes(&area_bytes);
    let made = {
        let filled = {
            let _span = tracing::info_span!("pipeline_fill").entered();
            fill(&area, &mut ledger)
        };
        filled.and_then(|m| {
            if ledger.is_cancelled() {
                bail!("cancelled");
            }
            let _span = tracing::info_span!("pipeline_game").entered();
            game(&m, &mut ledger).map(|g| (m, g))
        })
    };
    sources::cache::write_atomic(&out.join("ledger.json"), &serde_json::to_vec_pretty(&ledger)?)?;
    let (map, layer) = made?;
    if ledger.is_cancelled() {
        bail!("cancelled");
    }
    let faults = map::integrity::check(&map);
    anyhow::ensure!(faults.is_empty(), "the map fails its integrity check and is not written:\n{}", faults.join("\n"));
    let map_bytes = serde_json::to_vec(&map)?;
    let game_bytes = serde_json::to_vec(&layer)?;
    let map_hash = sources::hash_bytes(&map_bytes);
    let game_hash = sources::hash_bytes(&game_bytes);
    let meta = BuildMeta {
        version: BUILD_META_VERSION,
        lat: place.lat,
        lon: place.lon,
        half: place.half,
        label: place.label.clone(),
        pipeline_hash: fp.pipeline_hash,
        defs_hash: fp.defs_hash,
        sources_hash: fp.sources_hash,
        fingerprint: fp.fingerprint.clone(),
        area_hash: area_hash.clone(),
        map_hash: map_hash.clone(),
        game_hash,
        streets: map.streets.len(),
        lots: map.lots.len(),
        buildings: map.buildings.len(),
        barriers: map.barriers.len(),
        trees: map.trees.len(),
        surfaces: map.surfaces.len(),
    };
    ledger.output.insert("area_hash".into(), serde_json::json!(area_hash));
    ledger.output.insert("map_hash".into(), serde_json::json!(map_hash));
    ledger.output.insert("build_fingerprint".into(), serde_json::json!(fp.fingerprint));
    for (k, n) in [
        ("streets", map.streets.len()),
        ("lots", map.lots.len()),
        ("buildings", map.buildings.len()),
        ("barriers", map.barriers.len()),
        ("trees", map.trees.len()),
        ("surfaces", map.surfaces.len()),
        ("props", map.props.len()),
        ("shrubs", map.shrubs.len()),
    ] {
        ledger.output.insert(k.into(), serde_json::json!(n));
    }
    sources::cache::write_atomic(&out.join("area.json"), &area_bytes)?;
    sources::cache::write_atomic(&out.join("map.json"), &map_bytes)?;
    sources::cache::write_atomic(&out.join("game.json"), &game_bytes)?;
    sources::cache::write_atomic(&out.join("ledger.json"), &serde_json::to_vec_pretty(&ledger)?)?;
    sources::cache::write_atomic(&out.join("build_meta.json"), &serde_json::to_vec_pretty(&meta)?)?;
    Ok(BuildStats {
        cached: false,
        elapsed_s: t.elapsed().as_secs_f64(),
        label: map.meta.label,
        streets: map.streets.len(),
        lots: map.lots.len(),
        buildings: map.buildings.len(),
        barriers: map.barriers.len(),
        trees: map.trees.len(),
        surfaces: map.surfaces.len(),
        fingerprint: fp.fingerprint,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildDef {
    pub half: f64,
    pub margin: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pipeline {
    pub build: Vec<String>,
    #[serde(default)]
    pub fill: Vec<String>,
    #[serde(default)]
    pub game: Vec<String>,
}

pub type Concepts = dyn Fn(&str, &mut World) -> Option<Result<()>> + Sync;

pub fn build_area(place: Place, ledger: Ledger, concepts: &Concepts) -> (Result<map::area::ObservedArea>, Ledger) {
    build_area_with(place, ledger, concepts, |_| {})
}

pub fn build_area_with(place: Place, ledger: Ledger, concepts: &Concepts, adjust: impl FnOnce(&mut sources::Fetched)) -> (Result<map::area::ObservedArea>, Ledger) {
    let mut ledger = ledger;
    let res = (|| -> Result<World> {
        let d: BuildDef = defs::load("build")?;
        let t = Instant::now();
        let proj = Proj::new(place.lat, place.lon);
        let mut fetched = {
            let _span = tracing::info_span!("sources_fetch_all").entered();
            sources::fetch_all(&defs::root().join("sources"), &proj, place.half + d.margin, &mut ledger)?
        };
        adjust(&mut fetched);
        ledger.stage("sources", t);
        assemble(place, fetched, std::mem::take(&mut ledger), concepts)
    })();
    match res {
        Ok(mut w) => {
            let area = std::mem::take(&mut w.area);
            (Ok(area), std::mem::take(&mut w.ledger))
        }
        Err(e) => (Err(e), ledger),
    }
}

pub fn build(place: Place, ledger: Ledger, concepts: &Concepts) -> (Result<map::schema::Map>, Ledger) {
    let (res, ledger) = build_area(place, ledger, concepts);
    (res.map(|a| a.to_unfilled_map()), ledger)
}

pub fn build_with(place: Place, ledger: Ledger, concepts: &Concepts, adjust: impl FnOnce(&mut sources::Fetched)) -> (Result<map::schema::Map>, Ledger) {
    let (res, ledger) = build_area_with(place, ledger, concepts, adjust);
    (res.map(|a| a.to_unfilled_map()), ledger)
}

pub fn assemble(place: Place, fetched: sources::Fetched, ledger: Ledger, concepts: &Concepts) -> Result<World> {
    assemble_until(place, fetched, ledger, None, concepts)
}

pub fn assemble_until(place: Place, mut fetched: sources::Fetched, mut ledger: Ledger, until: Option<&str>, concepts: &Concepts) -> Result<World> {
    let p: Pipeline = defs::load("pipeline")?;
    if let Some(u) = until.filter(|u| !p.build.iter().any(|n| n == u)) {
        bail!("no concept {u} in defs/pipeline.toml");
    }
    let total = p.build.len() + 2;
    if ledger.is_cancelled() {
        bail!("cancelled");
    }
    let half = place.half;
    let mut kept_rasters = Vec::with_capacity(fetched.rasters.len());
    for r in fetched.rasters {
        let valid_dims = r.w > 0 && r.h > 0 && !r.data.is_empty() && r.data.iter().all(|b| b.len() == r.w * r.h);
        let overlaps = valid_dims
            && r.px_x(-half) < r.w as f64
            && r.px_x(half) > 0.0
            && r.px_y(half) < r.h as f64
            && r.px_y(-half) > 0.0;
        let has_finite = valid_dims && r.data.iter().any(|b| (0..b.len()).any(|i| b.get(i).is_finite()));
        if overlaps && has_finite {
            kept_rasters.push(r);
        } else {
            ledger.gap(&r.source, "raster empty or outside area bounds");
        }
    }
    fetched.rasters = kept_rasters;
    ledger.emit(ProgressEvent::StageStarted { phase: "observe".into(), name: "registration".into(), index: 0, total });
    let t = Instant::now();
    {
        let _span = tracing::info_span!("observe_registration").entered();
        crate::register::run(&mut fetched.rasters, place.half, &mut ledger)?;
        crate::register_vector::run(&mut fetched.facts, &fetched.rasters, place.half, &mut ledger)?;
    }
    let reg_s = t.elapsed().as_secs_f64();
    ledger.stage("registration", t);
    ledger.emit(ProgressEvent::StageDone { phase: "observe".into(), name: "registration".into(), secs: reg_s, index: 0, total });
    if ledger.is_cancelled() {
        bail!("cancelled");
    }
    ledger.emit(ProgressEvent::StageStarted { phase: "observe".into(), name: "fusion".into(), index: 1, total });
    let t = Instant::now();
    let facts = {
        let _span = tracing::info_span!("observe_fuse").entered();
        fuse::fuse(fetched.facts, &fetched.authority, &mut ledger)
    };
    let fuse_s = t.elapsed().as_secs_f64();
    ledger.stage("fusion", t);
    ledger.emit(ProgressEvent::StageDone { phase: "observe".into(), name: "fusion".into(), secs: fuse_s, index: 1, total });
    let mut w = World::new(place, facts, fetched.evidence, ledger);
    if !fetched.ml_stats.is_empty() {
        let ml_val = serde_json::json!(&fetched.ml_stats);
        w.ledger.output.entry("ml_stats".into()).or_insert_with(|| ml_val.clone());
        w.ledger.param("ml.stats", ml_val, true, fetched.ml_stats.len());
    }
    w.rasters = fetched.rasters;
    w.area.meta.attribution = fetched.attribution;
    w.area.meta.known = fetched.complete;
    transit(&mut w)?;
    for c in w.facts.get("site_rate") {
        for (k, v) in c.attrs.iter().filter(|(k, _)| !k.ends_with(":inferred")) {
            if let Some(x) = v.as_f64() {
                let by = c.attrs.get(&format!("{k}:inferred")).and_then(|b| b.as_str()).unwrap_or(&c.source).to_string();
                w.area.meta.rates.insert(k.clone(), (x, by));
            }
        }
    }
    census_rates(&mut w);
    raster_rates(&mut w);
    if let Some(dir) = std::env::var_os("MAPMAKER_DUMP_RASTERS") {
        std::fs::create_dir_all(&dir)?;
        for r in &w.rasters {
            r.dump(std::path::Path::new(&dir))?;
        }
    }
    for (idx, name) in p.build.iter().enumerate() {
        if w.ledger.is_cancelled() {
            bail!("cancelled");
        }
        let stage_idx = idx + 2;
        w.ledger.emit(ProgressEvent::StageStarted { phase: "observe".into(), name: name.clone(), index: stage_idx, total });
        let t = Instant::now();
        {
            let _span = tracing::info_span!("observe_concept", concept = name.as_str()).entered();
            concepts(name, &mut w).unwrap_or_else(|| Err(anyhow!("pipeline names concept {name:?}, which does not exist")))?;
        }
        let secs = t.elapsed().as_secs_f64();
        w.ledger.stage(name, t);
        w.ledger.emit(ProgressEvent::StageDone { phase: "observe".into(), name: name.clone(), secs, index: stage_idx, total });
        if until == Some(name.as_str()) {
            break;
        }
    }
    if w.ledger.is_cancelled() {
        bail!("cancelled");
    }
    crate::features::dump(&w)?;
    finish(&mut w);
    if until.is_none() {
        let _span = tracing::info_span!("observe_survival").entered();
        crate::survival::run(&mut w)?;
    }
    Ok(w)
}

fn census_rates(w: &mut World) {
    let cells: Vec<(bool, &map::claims::Claim)> = w
        .facts
        .get("census_cell")
        .iter()
        .chain(w.evidence.get("census_cell"))
        .map(|c| (true, c))
        .chain(w.facts.get("census_area").iter().chain(w.evidence.get("census_area")).map(|c| (false, c)))
        .collect();
    if cells.is_empty() {
        return;
    }
    let wmean = |pick: &dyn Fn(&map::claims::Claim) -> Option<(f64, f64)>| -> Option<(f64, String)> {
        let mut best_rank: Option<(bool, i64)> = None;
        let (mut num, mut den) = (0.0, 0.0);
        let mut src = String::new();
        for &(is_cell, c) in &cells {
            if let Some((v, wt)) = pick(c) {
                if v.is_finite() && wt.is_finite() && wt > 0.0 {
                    let rank = (is_cell, c.priority);
                    if best_rank.is_none_or(|b| rank > b) {
                        best_rank = Some(rank);
                        num = v * wt;
                        den = wt;
                        src = c.source.clone();
                    } else if best_rank == Some(rank) {
                        num += v * wt;
                        den += wt;
                        if src.is_empty() {
                            src = c.source.clone();
                        }
                    }
                }
            }
        }
        (den > 0.0).then(|| (num / den, src))
    };
    let pos = |c: &map::claims::Claim, k: &str| c.f(k).filter(|x| *x >= 0.0);
    let pop = |c: &map::claims::Claim| c.f("population").filter(|x| *x > 0.0);
    let hh = |c: &map::claims::Claim| c.f("households").filter(|x| *x > 0.0).or_else(|| pop(c));
    let hh_from_buckets = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        const BUCKETS: &[(&str, f64)] = &[
            ("households_1_person", 1.0),
            ("households_2_persons", 2.0),
            ("households_3_persons", 3.0),
            ("households_4_persons", 4.0),
            ("households_5_persons", 5.0),
            ("households_5_plus_persons", 5.4),
            ("households_6_persons", 6.0),
            ("households_6_plus_persons", 6.3),
            ("households_6_10_persons", 6.8),
            ("households_7_persons", 7.0),
            ("households_7_plus_persons", 7.3),
            ("households_8_plus_persons", 8.5),
            ("households_11_plus_persons", 12.0),
        ];
        let (mut people, mut total, mut hits) = (0.0, 0.0, 0usize);
        for (k, mult) in BUCKETS {
            if let Some(n) = pos(c, k) {
                people += n * mult;
                total += n;
                hits += 1;
            }
        }
        (hits >= 3 && total > 0.0).then(|| (people / total, total))
    };
    let owner_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let own = pos(c, "households_owner").or_else(|| Some(pos(c, "households_owned_outright")? + pos(c, "households_owned_mortgage")?))?;
        let tot = c
            .f("households")
            .filter(|x| *x > 0.0)
            .or_else(|| {
                let rent = pos(c, "households_rented").unwrap_or(0.0) + pos(c, "households_social_rented").unwrap_or(0.0) + pos(c, "households_private_rented").unwrap_or(0.0);
                (own + rent > 0.0).then_some(own + rent)
            })?;
        Some(((own / tot).clamp(0.0, 1.0), tot))
    };
    let no_car_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let z = pos(c, "households_0_vehicles")?;
        let tot = c.f("households").filter(|x| *x > 0.0)?;
        Some(((z / tot).clamp(0.0, 1.0), tot))
    };
    let two_cars_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let tot = c.f("households").filter(|x| *x > 0.0)?;
        if let (Some(z), Some(one)) = (pos(c, "households_0_vehicles"), pos(c, "households_1_vehicle")) {
            let unstated = pos(c, "households_vehicles_not_stated").unwrap_or(0.0);
            let stated = tot - unstated;
            if stated > 0.0 && stated >= z + one {
                return Some((((stated - z - one) / stated).clamp(0.0, 1.0), stated));
            }
        }
        let two_plus = pos(c, "households_2_plus_vehicles").or_else(|| {
            Some(pos(c, "households_2_vehicles")? + pos(c, "households_3_vehicles").unwrap_or(0.0) + pos(c, "households_3_plus_vehicles").unwrap_or(0.0) + pos(c, "households_4_plus_vehicles").unwrap_or(0.0))
        })?;
        Some(((two_plus / tot).clamp(0.0, 1.0), tot))
    };
    let children_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let tot = pop(c)?;
        if let Some(u18) = pos(c, "persons_0_17") {
            return Some(((u18 / tot).clamp(0.0, 1.0), tot));
        }
        if let Some(u14) = pos(c, "persons_0_14") {
            return Some((((u14 * 1.2) / tot).clamp(0.0, 1.0), tot));
        }
        if let (Some(a), Some(b)) = (pos(c, "persons_0_9"), pos(c, "persons_10_19")) {
            return Some((((a + 0.8 * b) / tot).clamp(0.0, 1.0), tot));
        }
        let u18 = pos(c, "persons_0_4")? + pos(c, "persons_5_9")? + pos(c, "persons_10_14")? + 0.6 * pos(c, "persons_15_19")?;
        Some(((u18 / tot).clamp(0.0, 1.0), tot))
    };
    let seniors_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let tot = pop(c)?;
        if let Some(s65) = pos(c, "persons_65_plus") {
            return Some(((s65 / tot).clamp(0.0, 1.0), tot));
        }
        if let Some(s70) = pos(c, "persons_70_79") {
            let s65 = 0.5 * pos(c, "persons_60_69").unwrap_or(0.0)
                + s70
                + pos(c, "persons_80_89").unwrap_or(0.0)
                + pos(c, "persons_90_99").unwrap_or(0.0)
                + pos(c, "persons_100_plus").unwrap_or(0.0);
            return Some(((s65 / tot).clamp(0.0, 1.0), tot));
        }
        let s65 = pos(c, "persons_65_69")? + pos(c, "persons_70_74")? + pos(c, "persons_75_79")? + pos(c, "persons_80_84")? + pos(c, "persons_85_plus")?;
        Some(((s65 / tot).clamp(0.0, 1.0), tot))
    };
    let area_from_buckets = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        const BUCKETS: &[(&str, f64)] = &[
            ("dwellings_lt_30", 24.0),
            ("dwellings_30_39", 35.0),
            ("dwellings_40_49", 45.0),
            ("dwellings_50_59", 55.0),
            ("dwellings_60_79", 70.0),
            ("dwellings_80_99", 90.0),
            ("dwellings_100_119", 110.0),
            ("dwellings_120_139", 130.0),
            ("dwellings_140_159", 150.0),
            ("dwellings_160_179", 170.0),
            ("dwellings_180_199", 190.0),
            ("dwellings_200_249", 225.0),
            ("dwellings_250_299", 275.0),
            ("dwellings_300_plus", 330.0),
        ];
        let (mut area, mut total, mut hits) = (0.0, 0.0, 0usize);
        for (k, mid) in BUCKETS {
            if let Some(n) = pos(c, k) {
                area += n * mid;
                total += n;
                hits += 1;
            }
        }
        (hits >= 3 && total > 0.0).then(|| (area / total, total))
    };
    let multi_unit_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let sf = pos(c, "units_detached_house").unwrap_or(0.0)
            + pos(c, "units_attached_house").unwrap_or(0.0)
            + pos(c, "units_mobile_home").unwrap_or(0.0)
            + pos(c, "dwellings_house").unwrap_or(0.0);
        let mf = pos(c, "units_in_2_unit").unwrap_or(0.0)
            + pos(c, "units_in_3_4_unit").unwrap_or(0.0)
            + pos(c, "units_in_5_9_unit").unwrap_or(0.0)
            + pos(c, "units_in_10_19_unit").unwrap_or(0.0)
            + pos(c, "units_in_20_49_unit").unwrap_or(0.0)
            + pos(c, "units_in_50_plus_unit").unwrap_or(0.0)
            + pos(c, "dwellings_apartment").unwrap_or(0.0);
        let tot = c.f("housing_units").or_else(|| c.f("households")).filter(|x| *x > 0.0).unwrap_or(sf + mf);
        (tot > 0.0 && (sf + mf) > 0.0).then(|| ((mf / tot).clamp(0.0, 1.0), tot))
    };
    let era_shares = |c: &map::claims::Claim| -> Option<([f64; 3], f64)> {
        let pre40 = pos(c, "units_built_before_1940").unwrap_or(0.0) + pos(c, "dwellings_pre_1919").unwrap_or(0.0) + pos(c, "dwellings_pre_1940").unwrap_or(0.0);
        let mid = pos(c, "units_built_1940_1949").unwrap_or(0.0)
            + pos(c, "units_built_1950_1959").unwrap_or(0.0)
            + pos(c, "units_built_1960_1969").unwrap_or(0.0)
            + pos(c, "units_built_1970_1979").unwrap_or(0.0)
            + pos(c, "dwellings_1919_1945").unwrap_or(0.0)
            + pos(c, "dwellings_1946_1970").unwrap_or(0.0)
            + pos(c, "dwellings_1940_1959").unwrap_or(0.0)
            + pos(c, "dwellings_1960_1979").unwrap_or(0.0);
        let post80 = pos(c, "units_built_1980_1989").unwrap_or(0.0)
            + pos(c, "units_built_1990_1999").unwrap_or(0.0)
            + pos(c, "units_built_2000_2009").unwrap_or(0.0)
            + pos(c, "units_built_2010_2019").unwrap_or(0.0)
            + pos(c, "units_built_2020_on").unwrap_or(0.0)
            + pos(c, "dwellings_1971_1990").unwrap_or(0.0)
            + pos(c, "dwellings_1991_2010").unwrap_or(0.0)
            + pos(c, "dwellings_2011_plus").unwrap_or(0.0);
        let sum = pre40 + mid + post80;
        let tot = c.f("housing_units").or_else(|| c.f("households")).filter(|x| *x >= sum && *x > 0.0).unwrap_or(sum);
        (sum > 0.0 && tot > 0.0).then_some(([pre40 / tot, mid / tot, post80 / tot], tot))
    };
    let cars_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let tot = c.f("households").filter(|x| *x > 0.0)?;
        let z = pos(c, "households_0_vehicles")?;
        let one = pos(c, "households_1_vehicle")?;
        let unstated = pos(c, "households_vehicles_not_stated").unwrap_or(0.0);
        let stated = (tot - unstated).max(0.0);
        if stated <= 0.0 {
            return None;
        }
        let cars = if let Some(two) = pos(c, "households_2_vehicles") {
            let three = pos(c, "households_3_vehicles").unwrap_or(0.0) + pos(c, "households_3_plus_vehicles").unwrap_or(0.0);
            let four = pos(c, "households_4_plus_vehicles").unwrap_or(0.0);
            one + 2.0 * two + 3.2 * three + 4.2 * four
        } else if let Some(two_plus) = pos(c, "households_2_plus_vehicles") {
            one + 2.2 * two_plus
        } else {
            let two_plus = (stated - z - one).max(0.0);
            one + 2.2 * two_plus
        };
        Some(((cars / stated).max(0.0), stated))
    };
    let social_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        if let Some(s) = pos(c, "households_social_rented") {
            let tot = c
                .f("households")
                .filter(|x| *x > 0.0)
                .or_else(|| {
                    let rest = pos(c, "households_owner").unwrap_or(0.0)
                        + pos(c, "households_owned_outright").unwrap_or(0.0)
                        + pos(c, "households_owned_mortgage").unwrap_or(0.0)
                        + pos(c, "households_private_rented").unwrap_or(0.0);
                    (s + rest > 0.0).then_some(s + rest)
                })?;
            return Some(((s / tot).clamp(0.0, 1.0), tot));
        }
        let s = pos(c, "dwellings_social")?;
        let tot = c.f("dwellings").or_else(|| c.f("housing_units")).or_else(|| hh(c)).filter(|x| *x > 0.0)?;
        Some(((s / tot).clamp(0.0, 1.0), tot))
    };
    let vacancy_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let u = pos(c, "dwellings_unoccupied")?;
        let tot = c.f("dwellings").or_else(|| c.f("housing_units")).or_else(|| hh(c)).filter(|x| *x > 0.0)?;
        Some(((u / tot).clamp(0.0, 1.0), tot))
    };
    let mut added = 0usize;
    for (key, val) in [
        (
            "household_size",
            wmean(&|c| {
                c.f("household_size")
                    .filter(|x| *x > 0.0)
                    .map(|v| (v, hh(c).unwrap_or(1.0)))
                    .or_else(|| Some((pop(c)? / c.f("households").filter(|x| *x > 0.0)?, c.f("households")?)))
                    .or_else(|| hh_from_buckets(c))
            }),
        ),
        (
            "children_share",
            wmean(&|c| {
                c.f("share_age_0_17")
                    .map(|v| (v.clamp(0.0, 1.0), pop(c).unwrap_or(1.0)))
                    .or_else(|| c.f("share_age_0_14").map(|v| ((v * 1.2).clamp(0.0, 1.0), pop(c).unwrap_or(1.0))))
                    .or_else(|| children_from_counts(c))
            }),
        ),
        ("seniors_share", wmean(&|c| c.f("share_age_65_plus").map(|v| (v.clamp(0.0, 1.0), pop(c).unwrap_or(1.0))).or_else(|| seniors_from_counts(c)))),
        (
            "owner_share",
            wmean(&|c| {
                c.f("owner_share")
                    .map(|v| (v.clamp(0.0, 1.0), hh(c).unwrap_or(1.0)))
                    .or_else(|| c.f("owner_pct").map(|v| ((v / 100.0).clamp(0.0, 1.0), hh(c).unwrap_or(1.0))))
                    .or_else(|| owner_from_counts(c))
            }),
        ),
        ("dwelling_m2", wmean(&|c| c.f("dwelling_m2").filter(|x| *x > 0.0).map(|v| (v, hh(c).unwrap_or(1.0))).or_else(|| area_from_buckets(c)))),
        ("no_car_share", wmean(&|c| c.f("no_car_share").map(|v| (v.clamp(0.0, 1.0), hh(c).unwrap_or(1.0))).or_else(|| no_car_from_counts(c)))),
        ("two_cars_share", wmean(&|c| c.f("two_cars_share").map(|v| (v.clamp(0.0, 1.0), hh(c).unwrap_or(1.0))).or_else(|| two_cars_from_counts(c)))),
        ("cars_per_household", wmean(&|c| c.f("cars_per_household").filter(|x| *x >= 0.0).map(|v| (v, hh(c).unwrap_or(1.0))).or_else(|| cars_from_counts(c)))),
        ("rent_m2", wmean(&|c| c.f("rent_m2").filter(|x| *x > 0.0).map(|v| (v, hh(c).unwrap_or(1.0))))),
        ("social_share", wmean(&social_from_counts)),
        ("vacancy_share", wmean(&|c| c.f("vacancy_pct").filter(|x| *x >= 0.0).map(|v| ((v / 100.0).clamp(0.0, 1.0), hh(c).unwrap_or(1.0))).or_else(|| vacancy_from_counts(c)))),
        ("mean_age", wmean(&|c| c.f("mean_age").or_else(|| c.f("median_age")).filter(|x| *x > 0.0).map(|v| (v, pop(c).unwrap_or(1.0))))),
        ("multi_unit_share", wmean(&multi_unit_from_counts)),
        ("median_year_built", wmean(&|c| c.f("median_year_built").filter(|x| *x >= 1600.0 && *x <= 2030.0).map(|v| (v, c.f("housing_units").unwrap_or(1.0))))),
        ("era_pre_1940_share", wmean(&|c| era_shares(c).map(|(s, t)| (s[0], t)))),
        ("era_1940_1979_share", wmean(&|c| era_shares(c).map(|(s, t)| (s[1], t)))),
        ("era_1980_plus_share", wmean(&|c| era_shares(c).map(|(s, t)| (s[2], t)))),
    ] {
        if let Some((v, src)) = val {
            w.area.meta.rates.insert(key.to_string(), (v, src));
            added += 1;
        }
    }
    w.ledger.observe("census claims aggregated into local demographic rates", cells.len());
    w.ledger.observe("local demographic rates from census claims", added);
}

fn band_mean(r: &map::raster::Raster, band: usize) -> Option<f64> {
    let n = r.w * r.h;
    let (mut sum, mut count) = (0.0, 0usize);
    for i in 0..n {
        let v = r.data[band].get(i) as f64;
        if v.is_finite() {
            sum += v;
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f64)
}

fn raster_rates(w: &mut World) {
    let mut added = 0usize;
    let mut kvs: Vec<(String, f64, String)> = vec![];
    if let Some(r) = w.raster("soil") {
        for (bi, band) in r.bands.iter().enumerate() {
            if let Some(mean) = band_mean(r, bi) {
                kvs.push((format!("soil_{band}"), mean, r.source.clone()));
            }
        }
    }
    for src in ["nightlights", "phenology"] {
        if let Some(r) = w.raster(src) {
            if let (Some(ri), Some(gi), Some(bi)) = (r.band("red"), r.band("green"), r.band("blue")) {
                if let (Some(rm), Some(gm), Some(bm)) = (band_mean(r, ri), band_mean(r, gi), band_mean(r, bi)) {
                    kvs.push((format!("{src}_luma"), (rm + gm + bm) / 3.0, r.source.clone()));
                    if src == "phenology" && (gm + rm) > 0.0 {
                        kvs.push(("phenology_green".into(), (gm - rm) / (gm + rm), r.source.clone()));
                    }
                }
            }
        }
    }
    for (k, v, src) in kvs {
        w.area.meta.rates.entry(k).or_insert((v, src));
        added += 1;
    }
    if added > 0 {
        w.ledger.observe("global raster environmental rates summarized", added);
    }
}

fn finish(w: &mut World) {
    let mut remap = vec![usize::MAX; w.bld.len()];
    for (i, b) in w.bld.iter().enumerate() {
        if b.poly.intersection(&w.bounds).unsigned_area() > map::gx::gd().sliver_area {
            remap[i] = w.area.buildings.len();
            let mut rec = b.b.clone();
            rec.id = w.area.buildings.len();
            w.area.buildings.push(rec);
        }
    }
    let keep = |i: &usize| (remap[*i] != usize::MAX).then(|| remap[*i]);
    w.area.lots = w
        .lots
        .iter()
        .map(|l| {
            let mut r = l.rec.clone();
            r.buildings = r.buildings.iter().filter_map(keep).collect();
            r
        })
        .collect();
    w.area.blocks = map::gx::rings_of(&w.blocks);
    w.area.landuse = w
        .facts
        .get("landuse")
        .iter()
        .filter_map(|c| {
            let a = c.area()?;
            let u = c.s("use")?.trim();
            if u.is_empty() {
                return None;
            }
            let clipped = map::gx::inter(a, &w.bounds);
            (!clipped.0.is_empty()).then(|| map::area::ObservedLanduse {
                use_: u.to_string(),
                rings: map::gx::rings_of(&clipped),
                source: c.source.clone(),
                priority: c.priority,
                far_pct: c.f("far_pct").filter(|x| *x >= 0.0),
                bcr_pct: c.f("bcr_pct").filter(|x| *x >= 0.0),
                zoning_code: c.s("zoning_code").map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
            })
        })
        .collect();
    let (mut far_sum, mut far_n, mut bcr_sum, mut bcr_n) = (0.0, 0usize, 0.0, 0usize);
    let mut zoning_src = String::new();
    for lu in &w.area.landuse {
        if let Some(v) = lu.far_pct {
            far_sum += v;
            far_n += 1;
            if zoning_src.is_empty() {
                zoning_src = lu.source.clone();
            }
        }
        if let Some(v) = lu.bcr_pct {
            bcr_sum += v;
            bcr_n += 1;
            if zoning_src.is_empty() {
                zoning_src = lu.source.clone();
            }
        }
    }
    if far_n > 0 {
        w.area.meta.rates.insert("zoning_far_pct".into(), (far_sum / far_n as f64, zoning_src.clone()));
    }
    if bcr_n > 0 {
        w.area.meta.rates.insert("zoning_bcr_pct".into(), (bcr_sum / bcr_n as f64, zoning_src));
    }
    spatialize_rates(w);
    let m = &mut w.area.meta;
    m.lat = w.place.lat;
    m.lon = w.place.lon;
    m.half_size = w.half;
    m.label = w.place.label.clone();
    m.generated_by = format!("mapmaker {}", env!("CARGO_PKG_VERSION"));
    m.gaps = w.ledger.gaps.clone();
    m.params = w.ledger.params.iter().map(|(k, v)| (k.clone(), v.value.clone())).collect();
    wildlife(w);
    compute_fabric(w);
}

fn spatialize_rates(w: &mut World) {
    use geo::Centroid;
    let ring_pt = |rings: &map::gx::Rings| -> Option<map::gx::P> {
        map::gx::poly_of(rings).centroid().map(|c| c.0)
    };
    if let Some(r) = w.raster("phenology").cloned() {
        if let (Some(ri), Some(gi)) = (r.band("red"), r.band("green")) {
            let green_at = |p: map::gx::P| -> Option<f64> {
                let rv = r.at(ri, p)? as f64;
                let gv = r.at(gi, p)? as f64;
                (gv + rv > 0.0).then(|| (gv - rv) / (gv + rv))
            };
            let (mut built_s, mut built_n, mut veg_s, mut veg_n) = (0.0, 0usize, 0.0, 0usize);
            for b in &w.area.buildings {
                if let Some(p) = ring_pt(&b.rings) {
                    if let Some(g) = green_at(p) {
                        built_s += g;
                        built_n += 1;
                    }
                }
            }
            for lot in &mut w.area.lots {
                if let Some(p) = ring_pt(&lot.rings) {
                    if let Some(g) = green_at(p) {
                        lot.attrs.insert("phenology_green".into(), format!("{g:.4}"));
                        if lot.buildings.is_empty() {
                            veg_s += g;
                            veg_n += 1;
                        }
                    }
                }
            }
            for wd in &w.area.woods {
                if let Some(p) = ring_pt(&wd.rings) {
                    if let Some(g) = green_at(p) {
                        veg_s += g;
                        veg_n += 1;
                    }
                }
            }
            if built_n > 0 {
                w.area.meta.rates.insert("phenology_green_built".into(), (built_s / built_n as f64, r.source.clone()));
            }
            if veg_n > 0 {
                w.area.meta.rates.insert("phenology_green_vegetated".into(), (veg_s / veg_n as f64, r.source.clone()));
            }
        }
    }
    if let Some(r) = w.raster("nightlights").cloned() {
        if let (Some(ri), Some(gi), Some(bi)) = (r.band("red"), r.band("green"), r.band("blue")) {
            let luma_at = |p: map::gx::P| -> Option<f64> {
                let rv = r.at(ri, p)? as f64;
                let gv = r.at(gi, p)? as f64;
                let bv = r.at(bi, p)? as f64;
                Some((rv + gv + bv) / 3.0)
            };
            let (mut built_s, mut built_n, mut open_s, mut open_n) = (0.0, 0usize, 0.0, 0usize);
            for b in &mut w.area.buildings {
                if let Some(p) = ring_pt(&b.rings) {
                    if let Some(l) = luma_at(p) {
                        b.attrs.insert("nightlights_luma".into(), format!("{l:.2}"));
                        built_s += l;
                        built_n += 1;
                    }
                }
            }
            for st in &mut w.area.streets {
                if let Some(pt) = st.line.get(st.line.len() / 2) {
                    if let Some(l) = luma_at(map::gx::P { x: pt[0], y: pt[1] }) {
                        st.attrs.insert("nightlights_luma".into(), format!("{l:.2}"));
                    }
                }
            }
            for lot in &w.area.lots {
                if lot.buildings.is_empty() {
                    if let Some(p) = ring_pt(&lot.rings) {
                        if let Some(l) = luma_at(p) {
                            open_s += l;
                            open_n += 1;
                        }
                    }
                }
            }
            if built_n > 0 {
                w.area.meta.rates.insert("nightlights_luma_built".into(), (built_s / built_n as f64, r.source.clone()));
            }
            if open_n > 0 {
                w.area.meta.rates.insert("nightlights_luma_open".into(), (open_s / open_n as f64, r.source.clone()));
            }
        }
    }
}

fn wildlife(w: &mut World) {
    struct WAcc {
        observations: u64,
        class_name: Option<String>,
        order: Option<String>,
        family: Option<String>,
        group: Option<String>,
        taxon_key: Option<u64>,
    }
    let mut by_species: std::collections::BTreeMap<String, WAcc> = std::collections::BTreeMap::new();
    for c in w.evidence.get("wildlife").iter().chain(w.facts.get("wildlife")) {
        let Some(sp) = c.s("species").map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let count = c.f("count").map(|x| x.max(1.0).round() as u64).unwrap_or(1);
        let e = by_species.entry(sp.to_string()).or_insert(WAcc {
            observations: 0,
            class_name: None,
            order: None,
            family: None,
            group: None,
            taxon_key: None,
        });
        e.observations += count;
        if e.class_name.is_none() {
            e.class_name = c.s("class").map(str::to_string);
        }
        if e.order.is_none() {
            e.order = c.s("order").map(str::to_string);
        }
        if e.family.is_none() {
            e.family = c.s("family").map(str::to_string);
        }
        if e.group.is_none() {
            e.group = c.s("group").map(str::to_string);
        }
        if e.taxon_key.is_none() {
            e.taxon_key = c.f("taxon_key").map(|x| x as u64);
        }
    }
    let mut list: Vec<map::area::ObservedWildlife> = by_species
        .into_iter()
        .map(|(species, acc)| map::area::ObservedWildlife {
            species,
            observations: acc.observations,
            class_name: acc.class_name,
            order: acc.order,
            family: acc.family,
            group: acc.group,
            taxon_key: acc.taxon_key,
        })
        .collect();
    list.sort_by(|a, b| b.observations.cmp(&a.observations).then(a.species.cmp(&b.species)));
    if !list.is_empty() {
        w.ledger.observe("wildlife species observed around the place", list.len());
    }
    w.area.wildlife = list;
}

fn compute_fabric(w: &mut World) {
    let mut f = map::schema::Fabric::default();
    let mode = |vals: Vec<String>| -> Option<String> {
        if vals.len() < 3 {
            return None;
        }
        let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for v in vals {
            *counts.entry(v).or_default() += 1;
        }
        let tot: usize = counts.values().sum();
        let (best, n) = counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?;
        if (n as f64) >= 0.4 * (tot as f64) { Some(best) } else { Some("mixed".into()) }
    };
    f.wall_regime = mode(w.area.buildings.iter().filter_map(|b| b.wall_material.clone()).collect());
    f.roof_regime = mode(w.area.buildings.iter().filter_map(|b| b.roof_material.clone()).collect());
    if f.wall_regime.is_none() || f.roof_regime.is_none() {
        let facade_claims: Vec<&map::claims::Claim> = w.facts.get("facade").iter().chain(w.evidence.get("facade")).collect();
        if f.wall_regime.is_none() {
            let walls: Vec<String> = facade_claims
                .iter()
                .filter_map(|c| c.s("wall_material"))
                .filter_map(|m| match m.to_ascii_lowercase().as_str() {
                    "render" | "stucco" => Some("plaster".to_string()),
                    v @ ("brick" | "plaster" | "siding" | "wood" | "stone" | "concrete" | "metal" | "glass" | "masonry" | "adobe") => Some(v.to_string()),
                    _ => None,
                })
                .collect();
            f.wall_regime = mode(walls);
        }
        if f.roof_regime.is_none() {
            let roofs: Vec<String> = facade_claims
                .iter()
                .filter_map(|c| c.s("roof_material"))
                .filter_map(|r| match r.to_ascii_lowercase().as_str() {
                    "shingle" => Some("asphalt".to_string()),
                    v @ ("tile" | "asphalt" | "slate" | "metal" | "concrete" | "gravel" | "thatch") => Some(v.to_string()),
                    _ => None,
                })
                .collect();
            f.roof_regime = mode(roofs);
        }
    }

    let rates = &w.area.meta.rates;
    let rate = |k: &str| rates.get(k).map(|(v, _)| *v);
    if rate("household_size").is_some()
        || rate("children_share").is_some()
        || rate("seniors_share").is_some()
        || rate("owner_share").is_some()
        || rate("no_car_share").is_some()
        || rate("multi_unit_share").is_some()
    {
        let hh = rate("household_size").unwrap_or(2.4);
        let ch = rate("children_share").unwrap_or(0.18);
        let sr = rate("seniors_share").unwrap_or(0.16);
        let nc = rate("no_car_share").unwrap_or(0.25);
        let own = rate("owner_share").unwrap_or(0.55);
        let mu = rate("multi_unit_share").unwrap_or(0.35);
        f.demographic_regime = Some(
            if hh < 2.15 && (nc >= 0.45 || mu >= 0.65) {
                "dense_urban_singles"
            } else if sr >= 0.22 {
                "aging_town"
            } else if hh >= 2.9 && sr >= 0.14 {
                "multi_gen_dense"
            } else if ch >= 0.20 || own >= 0.65 || hh >= 2.6 {
                "family_suburban"
            } else {
                "mixed_residential"
            }
            .into(),
        );
    }

    let photos: Vec<&map::claims::Claim> = w.evidence.get("street_photo").iter().chain(w.facts.get("street_photo")).collect();
    if !photos.is_empty() {
        let (mut wall_s, mut fence_s, mut hedge_s, mut open_s, mut n_enc) = (0.0, 0.0, 0.0, 0.0, 0usize);
        for c in &photos {
            if let (Some(wa), Some(fe), Some(he), Some(op)) = (c.f("wall"), c.f("fence"), c.f("hedge"), c.f("open")) {
                wall_s += wa;
                fence_s += fe;
                hedge_s += he;
                open_s += op;
                n_enc += 1;
            }
        }
        if n_enc >= 3 {
            let n_f = n_enc as f64;
            let (wa, fe, he, op) = (wall_s / n_f, fence_s / n_f, hedge_s / n_f, open_s / n_f);
            f.frontage_enclosure = Some(
                if wa >= 0.45 && wa >= he && wa >= fe {
                    "walled"
                } else if he >= 0.45 && he >= wa && he >= fe {
                    "hedged"
                } else if op >= 0.55 {
                    "open"
                } else {
                    "mixed"
                }
                .into(),
            );
        }
    }
    if f.frontage_enclosure.is_none() && w.area.lots.len() >= 10 {
        let lot_barriers: Vec<&map::area::ObservedBarrier> = w.area.barriers.iter().filter(|b| b.lot.is_some()).collect();
        if !lot_barriers.is_empty() {
            let walls = lot_barriers.iter().filter(|b| b.kind == "wall").count();
            let hedges = lot_barriers.iter().filter(|b| b.kind == "hedge").count();
            let ratio = lot_barriers.len() as f64 / w.area.lots.len() as f64;
            f.frontage_enclosure = Some(
                if ratio < 0.15 {
                    "open"
                } else if walls * 2 > lot_barriers.len() {
                    "walled"
                } else if hedges * 2 > lot_barriers.len() {
                    "hedged"
                } else {
                    "mixed"
                }
                .into(),
            );
        }
    }

    let mut years: Vec<i32> = w.area.buildings.iter().filter_map(|b| b.year).collect();
    if years.len() >= 3 {
        years.sort_unstable();
        let med = years[years.len() / 2];
        f.era_regime = Some(if med < 1940 { "pre_1940" } else if med < 1980 { "1940_1979" } else { "1980_plus" }.into());
    } else if let Some(med_y) = rate("median_year_built") {
        f.era_regime = Some(if med_y < 1940.0 { "pre_1940" } else if med_y < 1980.0 { "1940_1979" } else { "1980_plus" }.into());
    } else if let (Some(a), Some(b), Some(c)) = (rate("era_pre_1940_share"), rate("era_1940_1979_share"), rate("era_1980_plus_share")) {
        if a >= b && a >= c {
            f.era_regime = Some("pre_1940".into());
        } else if b >= a && b >= c {
            f.era_regime = Some("1940_1979".into());
        } else {
            f.era_regime = Some("1980_plus".into());
        }
    } else if photos.len() >= 3 {
        let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for p in &photos {
            if let Some(er) = p.s("era_regime") {
                *counts.entry(er).or_default() += 1;
            }
        }
        if counts.values().sum::<usize>() >= 3 {
            if let Some((best, _)) = counts.into_iter().max_by_key(|x| x.1) {
                f.era_regime = Some(best.into());
            }
        }
    }

    if let Some(k) = w.facts.get("climate").iter().chain(w.evidence.get("climate")).find_map(|c| c.s("koppen")) {
        let head = k.chars().next().unwrap_or_default().to_ascii_uppercase();
        f.climate_biome = match head {
            'A' => Some("tropical".into()),
            'B' => Some("arid".into()),
            'C' => Some(if k.starts_with("Cs") { "mediterranean" } else { "temperate" }.into()),
            'D' => Some("continental".into()),
            'E' => Some("polar".into()),
            _ => None,
        };
    } else if photos.len() >= 5 {
        let (mut palm, mut conifer, mut broadleaf, mut arid, mut n) = (0.0, 0.0, 0.0, 0.0, 0usize);
        for p in &photos {
            if let Some(obj) = p.attrs.get("vegetation").and_then(|v| v.as_object()) {
                palm += obj.get("palm").and_then(|v| v.as_f64()).unwrap_or(0.0);
                conifer += obj.get("conifer").and_then(|v| v.as_f64()).unwrap_or(0.0);
                broadleaf += obj.get("broadleaf").and_then(|v| v.as_f64()).unwrap_or(0.0);
                arid += obj.get("arid").and_then(|v| v.as_f64()).unwrap_or(0.0);
                n += 1;
            }
        }
        if n >= 5 {
            let nf = n as f64;
            if palm / nf >= 0.45 {
                f.climate_biome = Some("tropical".into());
            } else if arid / nf >= 0.45 {
                f.climate_biome = Some("arid".into());
            } else if conifer / nf >= 0.45 {
                f.climate_biome = Some("continental".into());
            } else if broadleaf / nf >= 0.45 {
                f.climate_biome = Some("temperate".into());
            }
        }
    }
    if f.climate_biome.is_none() {
        if let Some(s) = &w.area.season {
            if s.temp_c.len() == 12 {
                let t_min = s.temp_c.iter().copied().fold(f64::INFINITY, f64::min);
                let t_max = s.temp_c.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                f.climate_biome = Some(
                    if t_max < 10.0 {
                        "polar"
                    } else if t_min >= 18.0 && s.precip_mm.is_none_or(|p| p >= 600.0) {
                        "tropical"
                    } else if s.precip_mm.is_some_and(|p| p < 400.0) {
                        "arid"
                    } else if s.freezing_months.len() >= 3 || t_min <= -3.0 {
                        "continental"
                    } else if s.dry_months.len() >= 3 && s.precip_mm.is_none_or(|p| p < 900.0) {
                        "mediterranean"
                    } else {
                        "temperate"
                    }
                    .into(),
                );
            }
        }
    }

    if w.area.meta.driving_side.is_none() {
        if let Some(s) = w.facts.get("place").iter().find_map(|c| c.s("driving_side")).filter(|s| *s == "left" || *s == "right") {
            w.area.meta.driving_side = Some(s.to_string());
        }
    }

    let (mut yellow_centre, mut white_centre) = (0usize, 0usize);
    for m in &w.area.markings {
        if m.kind == "centre" || m.kind == "center" {
            match m.color.as_deref() {
                Some("yellow") => yellow_centre += 1,
                Some("white") => white_centre += 1,
                _ => {}
            }
        }
    }
    if yellow_centre + white_centre >= 1 {
        f.marking_convention = Some(if yellow_centre >= white_centre { "yellow_centre" } else { "white_centre" }.into());
    } else if !photos.is_empty() {
        let (mut py, mut pw) = (0usize, 0usize);
        for p in &photos {
            match p.s("lane_marking_colour") {
                Some("yellow") => py += 1,
                Some("white") => pw += 1,
                _ => {}
            }
        }
        let tot = py + pw;
        if tot >= 3 {
            if py >= 2 && (py as f64 / tot as f64) >= 0.35 {
                f.marking_convention = Some("yellow_centre".into());
            } else if pw >= 3 && (py as f64 / tot as f64) < 0.15 {
                f.marking_convention = Some("white_centre".into());
            }
        }
    }

    let to_pts = |v: &[[f64; 2]]| -> Vec<map::gx::P> { v.iter().map(|&[x, y]| map::gx::P { x, y }).collect() };
    let elig_streets: Vec<(Vec<map::gx::P>, f64, f64)> = w
        .area
        .streets
        .iter()
        .filter(|st| {
            !st.context
                && !st.bridge
                && st.line.len() >= 2
                && matches!(
                    st.class.as_str(),
                    "primary" | "secondary" | "tertiary" | "unclassified" | "residential" | "service" | "living_street"
                )
        })
        .map(|st| {
            let line = to_pts(&st.line);
            let len = map::gx::length(&line);
            let hw = st.half[0].or(st.half[1]).unwrap_or(4.0).max(st.half[1].unwrap_or(4.0));
            (line, len, hw + 8.0)
        })
        .collect();
    let dist_poles: Vec<map::gx::P> = w
        .area
        .props
        .iter()
        .filter(|p| {
            (p.kind == "power_pole" || p.kind == "utility_pole")
                && p.attrs.get("type").map(String::as_str) != Some("portal")
        })
        .map(|p| map::gx::P { x: p.p[0], y: p.p[1] })
        .collect();
    let dist_wires: Vec<Vec<map::gx::P>> = w
        .area
        .wires
        .iter()
        .filter(|wr| matches!(wr.kind.as_str(), "line" | "drop" | "power_line") && !wr.line.is_empty())
        .map(|wr| to_pts(&wr.line))
        .collect();
    let (mut overhead_streets, mut overhead_len, mut total_len) = (0usize, 0.0, 0.0);
    for (line, len, reach) in &elig_streets {
        total_len += *len;
        let poles_near = dist_poles.iter().filter(|&&p| map::gx::line_dist(p, line) <= *reach).count();
        let has_wire = dist_wires.iter().any(|wl| wl.iter().any(|&q| map::gx::line_dist(q, line) <= *reach));
        if poles_near >= 2 || has_wire {
            overhead_streets += 1;
            overhead_len += *len;
        }
    }
    let underground_lines = w.facts.get("power_line").iter().filter(|c| c.s("location") == Some("underground")).count();
    if overhead_streets >= 3 && total_len > 0.0 && (overhead_len / total_len) >= 0.15 {
        f.utility_overhead = Some("present".into());
    } else if underground_lines >= 2 {
        f.utility_overhead = Some("none".into());
    }

    w.area.fabric = f;
}

#[derive(serde::Deserialize)]
struct Periods {
    period: Vec<Period>,
}

#[derive(serde::Deserialize)]
struct Period {
    name: String,
    from_h: f64,
    to_h: f64,
}

fn transit(w: &mut World) -> anyhow::Result<()> {
    let d: Periods = map::defs::load("transit")?;
    let mut out = vec![];
    for c in w.facts.get("transit_stop") {
        let Some(p) = c.point() else { continue };
        if !w.in_bounds(p) {
            continue;
        }
        let hw = c.attrs.get("headway_s").and_then(|v| v.as_object());
        let mut headways: Vec<[f64; 3]> = d.period.iter().filter_map(|q| hw.and_then(|h| h.get(&q.name)).and_then(|v| v.as_f64()).map(|s| [q.from_h, q.to_h, s])).collect();
        if headways.is_empty() {
            if let Some(deps) = c.f("departures_per_day").filter(|x| *x > 0.0) {
                headways.push([7.0, 19.0, 12.0 * 3600.0 / deps]);
            }
        }
        out.push(map::schema::TransitStop { p: [p.x, p.y], name: c.s("name").unwrap_or("").into(), mode: c.s("mode").unwrap_or("").into(), routes: c.s("routes").unwrap_or("").into(), headways, source: c.source.clone() });
    }
    w.ledger.observe("transit stops with a timetable", out.len());
    w.area.transit = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::{ByKind, Claim, Geom};
    use serde_json::json;

    #[test]
    fn census_rates_aggregates_age_bands_and_dwelling_area_buckets() {
        let place = Place { lat: 59.89, lon: 10.76, half: 250.0, label: "test".into() };
        let claim = |src: &str, attrs: &[(&str, f64)]| Claim {
            source: src.into(),
            unit: src.into(),
            fid: "1".into(),
            kind: "census_area".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: attrs.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect(),
            priority: 0,
            attrs_only: false,
        };
        let ev = vec![
            claim("age_src", &[("population", 1000.0), ("persons_0_4", 50.0), ("persons_5_9", 60.0), ("persons_10_14", 60.0), ("persons_15_19", 50.0), ("persons_65_69", 50.0), ("persons_70_74", 40.0), ("persons_75_79", 30.0), ("persons_80_84", 20.0), ("persons_85_plus", 10.0)]),
            claim("area_src", &[("dwellings_30_39", 100.0), ("dwellings_60_79", 200.0), ("dwellings_80_99", 100.0)]),
        ];
        let mut w = World::new(place, ByKind::new(vec![]), ev, Ledger::default());
        census_rates(&mut w);
        raster_rates(&mut w);
        let (ch, _) = w.area.meta.rates["children_share"];
        let (sr, _) = w.area.meta.rates["seniors_share"];
        let (m2, _) = w.area.meta.rates["dwelling_m2"];
        assert!((ch - 0.20).abs() < 1e-6, "expected 0.20 got {ch}");
        assert!((sr - 0.15).abs() < 1e-6, "expected 0.15 got {sr}");
        assert!((m2 - 66.25).abs() < 1e-6, "expected 66.25 got {m2}");
    }

    #[test]
    fn census_rates_prefers_higher_priority_and_reads_eurostat_and_owner_pct() {
        let place = Place { lat: 51.09, lon: 4.52, half: 250.0, label: "test".into() };
        let claim = |src: &str, prio: i64, attrs: &[(&str, f64)]| Claim {
            source: src.into(),
            unit: src.into(),
            fid: "1".into(),
            kind: "census_area".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: attrs.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect(),
            priority: prio,
            attrs_only: false,
        };
        let ev = vec![
            claim("eurostat_nuts3", -10, &[
                ("households", 100000.0),
                ("households_1_person", 30000.0),
                ("households_2_persons", 40000.0),
                ("households_3_persons", 15000.0),
                ("households_4_persons", 10000.0),
                ("households_5_persons", 3000.0),
                ("households_6_10_persons", 1900.0),
                ("households_11_plus_persons", 100.0),
                ("owner_pct", 68.0),
            ]),
            claim("local_muni", 0, &[("households", 5000.0), ("household_size", 2.8)]),
        ];
        let mut w = World::new(place, ByKind::new(vec![]), ev, Ledger::default());
        census_rates(&mut w);
        raster_rates(&mut w);
        let (hh, src) = &w.area.meta.rates["household_size"];
        assert_eq!(src, "local_muni");
        assert!((*hh - 2.8).abs() < 1e-6);
        let (own, osrc) = &w.area.meta.rates["owner_share"];
        assert_eq!(osrc, "eurostat_nuts3");
        assert!((*own - 0.68).abs() < 1e-6);
    }

    #[test]
    fn census_cell_wins_shared_metrics_while_census_area_fills_missing_vehicles() {
        let place = Place { lat: 48.94, lon: 2.34, half: 250.0, label: "test".into() };
        let claim = |kind: &str, src: &str, attrs: &[(&str, f64)]| Claim {
            source: src.into(),
            unit: src.into(),
            fid: "1".into(),
            kind: kind.into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: attrs.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect(),
            priority: 0,
            attrs_only: false,
        };
        let ev = vec![
            claim("census_cell", "filosofi_200m", &[("population", 250.0), ("households", 100.0), ("households_owner", 30.0)]),
            claim("census_area", "insee_rp_vehicles", &[("households", 1000.0), ("households_0_vehicles", 530.0), ("households_1_vehicle", 380.0), ("households_2_plus_vehicles", 90.0)]),
        ];
        let mut w = World::new(place, ByKind::new(vec![]), ev, Ledger::default());
        census_rates(&mut w);
        raster_rates(&mut w);
        assert_eq!(w.area.meta.rates["household_size"].1, "filosofi_200m");
        assert!((w.area.meta.rates["household_size"].0 - 2.5).abs() < 1e-6);
        assert_eq!(w.area.meta.rates["no_car_share"].1, "insee_rp_vehicles");
        assert!((w.area.meta.rates["no_car_share"].0 - 0.53).abs() < 1e-6);
        assert!((w.area.meta.rates["two_cars_share"].0 - 0.09).abs() < 1e-6);
    }

    #[test]
    fn census_rates_reads_kr_10yr_and_nl_0_14_bands() {
        let place = Place { lat: 37.58, lon: 127.05, half: 250.0, label: "test".into() };
        let claim = |src: &str, attrs: &[(&str, f64)]| Claim {
            source: src.into(),
            unit: src.into(),
            fid: "1".into(),
            kind: "census_area".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: attrs.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect(),
            priority: 0,
            attrs_only: false,
        };
        let mut w_kr = World::new(
            place.clone(),
            ByKind::new(vec![]),
            vec![claim("census_kr_demographics", &[("population", 1000.0), ("persons_0_9", 80.0), ("persons_10_19", 100.0), ("persons_60_69", 120.0), ("persons_70_79", 70.0), ("persons_80_89", 25.0), ("persons_90_99", 5.0)])],
            Ledger::default(),
        );
        census_rates(&mut w_kr);
        assert!((w_kr.area.meta.rates["children_share"].0 - 0.16).abs() < 1e-6);
        assert!((w_kr.area.meta.rates["seniors_share"].0 - 0.16).abs() < 1e-6);

        let mut w_nl = World::new(
            place,
            ByKind::new(vec![]),
            vec![claim("census_nl_cbs_buurten", &[("population", 500.0), ("share_age_0_14", 0.15), ("share_age_65_plus", 0.20), ("owner_share", 0.55)])],
            Ledger::default(),
        );
        census_rates(&mut w_nl);
        assert!((w_nl.area.meta.rates["children_share"].0 - 0.18).abs() < 1e-6);
        assert!((w_nl.area.meta.rates["seniors_share"].0 - 0.20).abs() < 1e-6);
        assert!((w_nl.area.meta.rates["owner_share"].0 - 0.55).abs() < 1e-6);
    }

    #[test]
    fn build_meta_fingerprint_is_deterministic_and_invalidates_stale() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let place = Place { lat: 48.8566, lon: 2.3522, half: 250.0, label: "Paris".into() };
        let fp1 = pipeline_fingerprint(&place).unwrap();
        let fp2 = pipeline_fingerprint(&place).unwrap();
        assert_eq!(fp1, fp2);
        let other = Place { lat: 48.8566, lon: 2.3522, half: 300.0, label: "Paris".into() };
        assert_ne!(fp1.fingerprint, pipeline_fingerprint(&other).unwrap().fingerprint);

        let dir = std::env::temp_dir().join(format!("hk_meta_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("area.json"), b"{}").unwrap();
        std::fs::write(dir.join("map.json"), b"{}").unwrap();
        std::fs::write(dir.join("game.json"), b"{}").unwrap();
        let stale_meta = BuildMeta {
            version: BUILD_META_VERSION,
            lat: place.lat,
            lon: place.lon,
            half: place.half,
            label: place.label.clone(),
            pipeline_hash: fp1.pipeline_hash.clone(),
            defs_hash: fp1.defs_hash.clone(),
            sources_hash: "0000000000000000".into(),
            fingerprint: "deadbeef".into(),
            area_hash: sources::hash_bytes(b"{}"),
            map_hash: sources::hash_bytes(b"{}"),
            game_hash: sources::hash_bytes(b"{}"),
            streets: 1,
            lots: 1,
            buildings: 1,
            barriers: 0,
            trees: 0,
            surfaces: 0,
        };
        std::fs::write(dir.join("build_meta.json"), serde_json::to_vec(&stale_meta).unwrap()).unwrap();
        assert!(!is_build_fresh(&dir, &place));
        assert!(!is_dir_fresh(&dir));
        assert!(invalidate_stale(&dir, &place).unwrap());
        assert!(!dir.join("area.json").exists());
        assert!(!dir.join("map.json").exists());
        assert!(!dir.join("game.json").exists());
        assert!(!dir.join("build_meta.json").exists());

        std::fs::write(dir.join("area.json"), b"{}").unwrap();
        std::fs::write(dir.join("map.json"), b"{}").unwrap();
        std::fs::write(dir.join("game.json"), b"{}").unwrap();
        let fresh_meta = BuildMeta { sources_hash: fp1.sources_hash, fingerprint: fp1.fingerprint, ..stale_meta };
        std::fs::write(dir.join("build_meta.json"), serde_json::to_vec(&fresh_meta).unwrap()).unwrap();
        assert!(is_build_fresh(&dir, &place));
        assert!(is_dir_fresh(&dir));
        assert!(!invalidate_stale(&dir, &place).unwrap());
        let relabelled = Place { label: "Different address".into(), ..place.clone() };
        assert!(!is_build_fresh(&dir, &relabelled));
        for name in ["map.json", "game.json", "area.json"] {
            std::fs::write(dir.join(name), b"corrupt").unwrap();
            assert!(!is_build_fresh(&dir, &place));
            std::fs::write(dir.join(name), b"{}").unwrap();
        }
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                sources::cache::set_bypass(false);
            }
        }
        {
            let _reset = Reset;
            sources::cache::set_bypass(true);
            assert!(!is_build_fresh(&dir, &place));
            assert!(!is_dir_fresh(&dir));
        }
        assert!(is_build_fresh(&dir, &place));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn census_social_vacancy_and_cars_rates_plus_wildlife_and_spatial_rasters() {
        let place = Place { lat: 48.85, lon: 2.35, half: 100.0, label: "test".into() };
        let mut census_attrs = std::collections::BTreeMap::new();
        for (k, v) in [
            ("households", 100.0),
            ("households_social_rented", 25.0),
            ("dwellings", 120.0),
            ("dwellings_unoccupied", 12.0),
            ("households_0_vehicles", 30.0),
            ("households_1_vehicle", 50.0),
            ("households_2_vehicles", 20.0),
        ] {
            census_attrs.insert(k.into(), json!(v));
        }
        let mut wild_attrs = std::collections::BTreeMap::new();
        wild_attrs.insert("species".into(), json!("Vulpes vulpes"));
        wild_attrs.insert("class".into(), json!("Mammalia"));
        wild_attrs.insert("order".into(), json!("Carnivora"));
        wild_attrs.insert("family".into(), json!("Canidae"));
        wild_attrs.insert("group".into(), json!("mammals"));
        wild_attrs.insert("taxon_key".into(), json!(5219243));
        wild_attrs.insert("count".into(), json!(7));

        let ev = vec![
            Claim {
                source: "census_test".into(),
                unit: "census_test".into(),
                fid: "c1".into(),
                kind: "census_area".into(),
                geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
                attrs: census_attrs,
                priority: 0,
                attrs_only: false,
            },
            Claim {
                source: "wildlife_gbif".into(),
                unit: "wildlife_gbif".into(),
                fid: "w1".into(),
                kind: "wildlife".into(),
                geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
                attrs: wild_attrs,
                priority: 0,
                attrs_only: false,
            },
        ];
        let mut w = World::new(place, ByKind::new(vec![]), ev, Ledger::default());
        let proj = Proj::new(48.85, 2.35);
        let (mx, my) = map::proj::merc(48.85, 2.35);
        w.rasters.push(map::raster::Raster {
            source: "phenology".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: 2,
            h: 2,
            data: vec![
                map::raster::Band::U8(vec![50, 50, 50, 50]),
                map::raster::Band::U8(vec![150, 150, 150, 150]),
                map::raster::Band::U8(vec![50, 50, 50, 50]),
            ],
            merc: [mx - 100.0, my - 100.0, mx + 100.0, my + 100.0],
            proj,
            shift: map::gx::P { x: 0.0, y: 0.0 },
        });
        w.rasters.push(map::raster::Raster {
            source: "nightlights".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: 2,
            h: 2,
            data: vec![
                map::raster::Band::U8(vec![60, 60, 60, 60]),
                map::raster::Band::U8(vec![60, 60, 60, 60]),
                map::raster::Band::U8(vec![60, 60, 60, 60]),
            ],
            merc: [mx - 100.0, my - 100.0, mx + 100.0, my + 100.0],
            proj,
            shift: map::gx::P { x: 0.0, y: 0.0 },
        });
        w.area.buildings.push(map::area::ObservedBuilding {
            id: 0,
            rings: map::gx::rings_of(&map::gx::mp(map::gx::rect_poly(-5.0, -5.0, 5.0, 5.0))),
            ..Default::default()
        });
        w.area.lots.push(map::area::ObservedLot {
            id: 0,
            rings: map::gx::rings_of(&map::gx::mp(map::gx::rect_poly(-20.0, -20.0, 20.0, 20.0))),
            ..Default::default()
        });
        census_rates(&mut w);
        raster_rates(&mut w);
        spatialize_rates(&mut w);
        wildlife(&mut w);
        assert!((w.area.meta.rates["social_share"].0 - 0.25).abs() < 1e-6);
        assert!((w.area.meta.rates["vacancy_share"].0 - 0.10).abs() < 1e-6);
        assert!((w.area.meta.rates["cars_per_household"].0 - 0.90).abs() < 1e-6);
        assert!(w.area.meta.rates.contains_key("phenology_green_built"));
        assert!(w.area.meta.rates.contains_key("nightlights_luma_built"));
        assert!(w.area.lots[0].attrs.contains_key("phenology_green"));
        assert!(w.area.buildings[0].attrs.contains_key("nightlights_luma"));
        assert_eq!(w.area.wildlife.len(), 1);
        assert_eq!(w.area.wildlife[0].order.as_deref(), Some("Carnivora"));
        assert_eq!(w.area.wildlife[0].family.as_deref(), Some("Canidae"));
        assert_eq!(w.area.wildlife[0].group.as_deref(), Some("mammals"));
        assert_eq!(w.area.wildlife[0].taxon_key, Some(5219243));
        assert_eq!(w.area.wildlife[0].observations, 7);
    }

    #[test]
    fn compute_fabric_emits_low_cardinality_stage1_attributes() {
        let place = Place { lat: 1.35, lon: 103.82, half: 250.0, label: "sg".into() };
        let facts = vec![
            Claim {
                source: "place_facts".into(),
                unit: "place_facts".into(),
                fid: "place".into(),
                kind: "place".into(),
                geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
                attrs: [("driving_side".into(), json!("left"))].into_iter().collect(),
                priority: 50,
                attrs_only: false,
            },
            Claim {
                source: "osm".into(),
                unit: "osm".into(),
                fid: "1".into(),
                kind: "power_line".into(),
                geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
                attrs: [("location".into(), json!("underground"))].into_iter().collect(),
                priority: 50,
                attrs_only: false,
            },
            Claim {
                source: "osm".into(),
                unit: "osm".into(),
                fid: "2".into(),
                kind: "power_line".into(),
                geom: Geom::Point(geo::Coord { x: 1.0, y: 1.0 }),
                attrs: [("location".into(), json!("underground"))].into_iter().collect(),
                priority: 50,
                attrs_only: false,
            },
        ];
        let mut w = World::new(place, ByKind::new(facts), vec![], Ledger::default());
        w.area.season = Some(map::land::Season {
            temp_c: vec![27.0; 12],
            precip_mm: Some(2100.0),
            ..Default::default()
        });
        w.area.markings.push(map::area::ObservedMarking {
            kind: "centre".into(),
            color: Some("white".into()),
            ..Default::default()
        });
        compute_fabric(&mut w);
        assert_eq!(w.area.fabric.marking_convention.as_deref(), Some("white_centre"));
        assert_eq!(w.area.fabric.utility_overhead.as_deref(), Some("none"));
        assert_eq!(w.area.fabric.climate_biome.as_deref(), Some("tropical"));
        assert_eq!(w.area.meta.driving_side.as_deref(), Some("left"));

        let mut w_cat = World::new(Place { lat: 52.0, lon: 5.0, half: 250.0, label: "nl".into() }, ByKind::default(), vec![], Ledger::default());
        for i in 0..4 {
            let y = (i as f64) * 30.0;
            w_cat.area.streets.push(map::area::ObservedStreet {
                id: i,
                class: "residential".into(),
                line: vec![[-40.0, y], [40.0, y]],
                half: [Some(3.5), Some(3.5)],
                ..Default::default()
            });
        }
        w_cat.area.wires.push(map::schema::Wire {
            kind: "contact_line".into(),
            line: vec![[-40.0, 0.0], [40.0, 0.0]],
            height: 5.5,
            source: "osm".into(),
            ..Default::default()
        });
        w_cat.area.props.push(map::area::ObservedProp {
            kind: "utility_pole".into(),
            p: [0.0, 5.0],
            source: "street_read".into(),
            ..Default::default()
        });
        compute_fabric(&mut w_cat);
        assert_eq!(w_cat.area.fabric.utility_overhead, None);

        for i in 0..3 {
            let y = (i as f64) * 30.0;
            w_cat.area.props.push(map::area::ObservedProp {
                kind: "utility_pole".into(),
                p: [-10.0, y + 4.5],
                source: "osm".into(),
                ..Default::default()
            });
            w_cat.area.props.push(map::area::ObservedProp {
                kind: "utility_pole".into(),
                p: [10.0, y + 4.5],
                source: "osm".into(),
                ..Default::default()
            });
        }
        compute_fabric(&mut w_cat);
        assert_eq!(w_cat.area.fabric.utility_overhead.as_deref(), Some("present"));
    }

    #[test]
    fn assemble_until_prunes_empty_or_disjoint_rasters() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let place = Place { lat: 35.72776, lon: 139.88384, half: 250.0, label: "t".into() };
        let proj = map::proj::Proj::new(place.lat, place.lon);
        let (mx, my) = map::proj::merc(place.lat, place.lon);
        let bad = map::raster::Raster {
            source: "dem".into(),
            bands: vec!["dtm".into()],
            w: 4,
            h: 4,
            data: vec![map::raster::Band::F32(vec![f32::NAN; 16])],
            merc: [mx - 100.0, my - 100.0, mx + 100.0, my + 100.0],
            proj,
            shift: map::gx::P { x: 0.0, y: 0.0 },
        };
        let fetched = sources::Fetched {
            facts: vec![],
            evidence: vec![],
            rasters: vec![bad],
            attribution: vec![],
            complete: Default::default(),
            authority: Default::default(),
            ml_stats: Default::default(),
        };
        let w = assemble_until(place, fetched, Ledger::default(), Some("terrain"), &|_, _| Some(Ok(()))).unwrap();
        assert!(w.rasters.is_empty());
        assert!(w.ledger.gaps.iter().any(|(k, _)| k == "dem"));
    }

    #[test]
    fn compute_fabric_aggregates_facade_cues_when_building_hits_are_sparse() {
        let mk = |fid: &str, wm: &str, rm: &str| Claim {
            source: "street_read".into(),
            unit: "street_read".into(),
            fid: fid.into(),
            kind: "facade".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: [("wall_material".into(), json!(wm)), ("roof_material".into(), json!(rm))].into(),
            priority: 0,
            attrs_only: false,
        };
        let facts = ByKind::new(vec![
            mk("f0", "render", "shingle"),
            mk("f1", "render", "shingle"),
            mk("f2", "brick", "tile"),
        ]);
        let mut w = World::new(Place { lat: 48.0, lon: 2.0, half: 200.0, label: "t".into() }, facts, vec![], Ledger::default());
        w.evidence = ByKind::new(vec![
            Claim { source: "street_photos".into(), unit: String::new(), fid: "p0".into(), kind: "street_photo".into(), geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }), attrs: [("lane_marking_colour".into(), json!("yellow"))].into(), priority: 0, attrs_only: false },
            Claim { source: "street_photos".into(), unit: String::new(), fid: "p1".into(), kind: "street_photo".into(), geom: Geom::Point(geo::Coord { x: 1.0, y: 0.0 }), attrs: [("lane_marking_colour".into(), json!("yellow"))].into(), priority: 0, attrs_only: false },
            Claim { source: "street_photos".into(), unit: String::new(), fid: "p2".into(), kind: "street_photo".into(), geom: Geom::Point(geo::Coord { x: 2.0, y: 0.0 }), attrs: [("lane_marking_colour".into(), json!("white"))].into(), priority: 0, attrs_only: false },
        ]);
        compute_fabric(&mut w);
        assert_eq!(w.area.fabric.wall_regime.as_deref(), Some("plaster"));
        assert_eq!(w.area.fabric.roof_regime.as_deref(), Some("asphalt"));
        assert_eq!(w.area.fabric.marking_convention.as_deref(), Some("yellow_centre"));
        for i in 0..3 {
            w.area.buildings.push(map::area::ObservedBuilding {
                id: i,
                wall_material: Some("stone".into()),
                roof_material: Some("slate".into()),
                ..Default::default()
            });
        }
        compute_fabric(&mut w);
        assert_eq!(w.area.fabric.wall_regime.as_deref(), Some("stone"));
        assert_eq!(w.area.fabric.roof_regime.as_deref(), Some("slate"));
    }
}
