//! The running game: the map and the game layer read once, every body with its mind and needs, the
//! things' state, households, kingdoms' memory, sounds, vehicles and the clock, stepped one tick at
//! a time. Deterministic for a seed and the commands given, so a run can be replayed and checked.

use crate::act::{self, Command, Controls};
use crate::body::nav::{Nav, Walker};
use crate::body::solids::Solids;
use crate::body::{self, Body, Event, Gait, Intent};
use crate::clock::Clock;
use crate::geom::{self, Pt};
use crate::kingdom::{self, BorderShift, Campaign, Diplomacy, DroppedFood, KingdomState, Quest, Rank, TrackMark};
use crate::mind::needs::Vitals;
use crate::mind::traits::{size_factor, Traits, PERSON};
use crate::mind::{self, choose, perceive, Mind};
use crate::replay::hash::Hasher;
use crate::replay::rng::Rng;
use crate::senses::{Light, LightGrid, Senses};
use crate::traffic::{Route, Traffic};
use anyhow::{bail, Result};
use map::game::GameLayer;
use map::schema::Map;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

/// what a run starts from (besides the map and the game layer)
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Spec {
    /// UTC start, "YYYY-MM-DD hh:mm:ss"
    pub start: String,
    pub seed: u64,
    #[serde(default)]
    pub player: Option<Spawn>,
    /// bodies a scenario puts down besides the game layer's
    #[serde(default)]
    pub spawns: Vec<Spawn>,
    /// vehicle routes a scenario runs besides the game layer's
    #[serde(default)]
    pub routes: Vec<Route>,
    #[serde(default)]
    pub weather: Option<Weather>,
    /// leave out the game layer's residents and dens (a scenario of its own bodies)
    #[serde(default)]
    pub bare: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Spawn {
    pub kind: String,
    pub at: Pt,
    #[serde(default)]
    pub age: f64,
    #[serde(default)]
    pub name: String,
    /// walk there and stop (a scripted course), instead of having a mind
    #[serde(default)]
    pub goal: Option<Pt>,
    #[serde(default)]
    pub gait: Option<String>,
}

/// the weather the run is in: air temperature and rain (from the game spec; a climate source
/// fills it when one is wired)
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
pub struct Weather {
    pub air_c: f64,
    pub rain: bool,
}

#[derive(Clone, Debug)]
pub struct Agent {
    pub id: u32,
    pub name: String,
    /// adult, child, senior, dog, cat for residents; empty for wild animals
    pub role: String,
    pub body: Body,
    pub mind: Mind,
    pub vitals: Vitals,
    pub home: Option<usize>,
    pub den: Option<usize>,
    /// all dens this wild animal uses (core first)
    pub dens: Vec<usize>,
    pub kingdom: Option<usize>,
    /// out of the neighbourhood (at work, at school)
    pub present: bool,
    pub seed: u64,
    pub script: Option<Walker>,
    pub has_mind: bool,
    /// where it started: the centre of its wanderings when it has no den
    pub base: Pt,
    /// portions it carries, their energy each (kcal), and when it may eat, call, strike, or defend again
    pub cargo: u32,
    pub cargo_kcal: f64,
    pub next_eat: f64,
    pub next_call: f64,
    pub next_contact: f64,
    pub next_defence: f64,
    pub next_gather: f64,
    /// rank within its kingdom (Independent, Member, Warden, Ruler)
    pub rank: Rank,
    /// personal standing earned through defending borders, caching food, and winning contests
    pub prestige: i32,
    /// tucked out of sight inside a concealed den during off-hours sleep or hiding
    pub sheltered: bool,
    /// last ground point where this body left a fading paw track
    pub last_track: Option<Pt>,
    /// precomputed `10 * log10(mass / person_kg)` for O(1) footstep dB
    pub(crate) mass_step_db: f64,
    /// precomputed bitmask of `defs/sim/mind.toml` activity rows whose `who` matches this agent
    pub(crate) activity_mask: u64,
}

impl Agent {
    /// visual pose and prop keys for this body at sim time `now` (shared by `Sim::views` and `render`)
    pub fn pose(&self, now: f64) -> (&str, &str) {
        if self.vitals.health <= 0.0 {
            ("play_dead", "")
        } else if now < self.mind.defence_until {
            (self.body.t.defence.as_str(), "")
        } else {
            self.mind.pose(now)
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThingState {
    pub kind: String,
    pub p: Pt,
    pub z: f64,
    pub home: Option<usize>,
    /// building index when this thing sits inside an interior (None outdoors)
    pub indoor: Option<usize>,
    pub food: u32,
    pub lid: u8,
    pub tipped: bool,
    /// a wild animal fed here and its household has not found the mess yet
    pub mess: bool,
    pub last_restock: i64,
    /// false when folded into a co-located duplicate (e.g. multi-unit apartment home_bins sharing one doorway)
    pub active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct HomeState {
    pub raids: u32,
    pub defences: Vec<String>,
    /// a motion light at the door, on until this time
    pub light: Option<f64>,
    /// animals its cameras saw since its people last thought, by id
    pub seen: Vec<u32>,
}

/// a camera of the game layer: where its lens is, which way it faces, its reach and half field
#[derive(Clone, Debug)]
pub struct Camera {
    pub p: Pt,
    pub z: f64,
    pub facing: Pt,
    pub range: f64,
    pub cone: f64,
    pub home: Option<usize>,
}

/// the game layer's thing kind where sounds from under the ground come out (defs/game/things.toml)
const DRAIN_PORTAL: &str = "drain_inlet";

/// what kind of sound was made (steps, actions, kin alarm, kin rally call)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseKind {
    Step,
    Action,
    Alarm,
    Call,
}

/// audio cue name for a species' vocalization (dog bark, cat hiss, otherwise chatter)
pub fn vocal_cue(kind: &str) -> &'static str {
    match kind {
        "dog" => "bark",
        "cat" => "hiss",
        _ => "chatter",
    }
}

/// a sound made: where, how loud at 1 m, when, by whom, any kingdom signal, and its audio cue name
#[derive(Clone, Debug)]
pub struct Noise {
    pub p: Pt,
    pub indoor: Option<usize>,
    pub db: f64,
    /// precomputed `10^(db / 10)` for fast squared-distance hearing checks without `sqrt`/`log10`
    pub(crate) power: f64,
    pub t: f64,
    pub by: u32,
    pub kind: NoiseKind,
    pub kingdom: Option<usize>,
    pub threat: Option<u32>,
    pub cue: &'static str,
}

impl Noise {
    #[inline]
    pub fn new(p: Pt, indoor: Option<usize>, db: f64, t: f64, by: u32, kind: NoiseKind, kingdom: Option<usize>, threat: Option<u32>, cue: &'static str) -> Noise {
        Noise { p, indoor, db, power: 10.0_f64.powf(db * 0.1), t, by, kind, kingdom, threat, cue }
    }
}

/// a body as the renderer needs it each frame (crates/render_figures Motion)
#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub id: u32,
    pub kind: String,
    pub role: String,
    pub name: String,
    pub seed: u64,
    pub age_years: f64,
    pub height_m: f64,
    pub mass_kg: f64,
    pub p: [f64; 3],
    pub yaw: f64,
    pub speed: f64,
    pub gait: String,
    pub mode: String,
    pub pose: String,
    pub prop: String,
    pub indoor: Option<usize>,
    /// young, adult, old; body condition 1-9
    pub stage: String,
    pub condition: f64,
}

pub struct Sim {
    pub map: Arc<Map>,
    pub layer: Arc<GameLayer>,
    pub spec: Spec,
    pub clock: Clock,
    pub solids: Solids,
    pub senses: Senses,
    pub nav: Option<Nav>,
    pub agents: Vec<Agent>,
    pub things: Vec<ThingState>,
    pub cameras: Vec<Camera>,
    pub homes: Vec<HomeState>,
    /// per kingdom: remembered danger spots, respected ruler, seat food larder, and activity counts
    pub kingdoms: Vec<KingdomState>,
    /// king-set diplomatic posture between neighboring kingdom pairs `(min(a,b), max(a,b))`
    pub diplomacy: BTreeMap<(usize, usize), Diplomacy>,
    /// active physical military campaigns (Border Skirmish, Stash Raid, Defence)
    pub campaigns: Vec<Campaign>,
    /// border strips won in physical Border Skirmishes
    pub border_shifts: Vec<BorderShift>,
    /// current owner kingdom per den index (reflecting Border Skirmish den transfers)
    pub den_owners: Vec<Option<usize>>,
    /// player's per-kingdom cred
    pub cred: Vec<i32>,
    /// sim time (s) until which the player is exiled from each kingdom
    pub exiled_until: Vec<f64>,
    /// player's current active starter quest, if any
    pub active_quest: Option<Quest>,
    /// total starter quests completed by the player
    pub quests_completed: u32,
    /// increments whenever territory borders shift (triggers big-map overlay redraw)
    pub territory_rev: u64,
    pub(crate) next_campaign_id: u32,
    pub(crate) next_diplomacy: f64,
    pub(crate) next_campaign_tick: f64,
    /// food portions lying dropped on the ground
    pub drops: Vec<DroppedFood>,
    /// fading paw-track traces left outdoors by moving wildlife
    pub tracks: Vec<TrackMark>,
    pub noises: VecDeque<Noise>,
    pub traffic: Traffic,
    pub rng: Rng,
    pub controls: Controls,
    pub player: Option<usize>,
    /// activity changes and what happened, when `watch` is on
    pub journal: Vec<String>,
    /// bounded narrative chronicle of meaningful kingdom and individual events
    pub chronicle: Vec<kingdom::ChronicleEntry>,
    pub watch: bool,
    /// barrier crossings by how: over (climbed or jumped), gate, through (a gap it fits) (GAM126)
    pub fence_use: BTreeMap<String, u32>,
    /// cached window light coordinates per building
    pub(crate) building_windows: Vec<Vec<(Pt, f64)>>,
    /// thing indices owned by each home
    pub(crate) home_things: Vec<Vec<usize>>,
    /// thing indices providing water
    pub(crate) water_things: Vec<usize>,
    /// thing indices that can hold food (avoids scanning non-food props/doors in `find_food`)
    pub(crate) food_things: Vec<usize>,
    /// homes with an active motion_light defence
    pub(crate) motion_light_homes: Vec<usize>,
    /// number of things currently flagged with a wild-animal mess
    pub(crate) mess_count: usize,
    /// last calendar day on which daily restocking ran
    pub(crate) last_restock_day: i64,
    /// persistent spatial index of present agents, kept incrementally synced across ticks
    pub(crate) agent_index: Option<perceive::AgentIndex>,
    /// O(1) lookup from building index to its ground-storey interior index in `map.interiors`
    pub(crate) building_interior: Vec<Option<usize>>,
    /// cached indoor floor grids keyed by `(building, radius_mm, height_mm)`
    pub(crate) floor_cache: std::collections::HashMap<(usize, u32, u32), Option<crate::body::indoor::Floor>>,
    /// precomputed building doors and barrier gate midpoints for steering assist
    pub(crate) assist_pts: Vec<Pt>,
    /// O(1) resolved ThingDef reference per thing index (eliminates repeated BTreeMap string lookups)
    pub(crate) thing_defs: Vec<&'static act::ThingDef>,
    /// precomputed seat point per kingdom (resolved onto open main-component ground)
    kingdom_seats: Vec<Option<Pt>>,
    /// precomputed reachable ground entrance point per den (resolved onto open main-component ground)
    den_spots: Vec<Pt>,
    /// precomputed outer-ring bounding box `[min_x, min_y, max_x, max_y]` per kingdom
    pub(crate) kingdom_bb: Vec<[f64; 4]>,
    /// precomputed dry-land border perimeter samples per kingdom (avoids rescanning rings on patrol)
    pub(crate) kingdom_borders: Vec<Vec<Pt>>,
    /// precomputed outdoor walkway targets (10 m margin) for resident strolls
    pub(crate) walkway_spots: Vec<Pt>,
    /// cached night extra-light grid keyed by exact awake-home + motion-light bitmask
    extra_lights_cache: Option<(Vec<u64>, LightGrid)>,
    /// reusable per-tick target illuminance cache (`f64::NAN` = uncomputed)
    target_lux_scratch: Vec<f64>,
}

impl Sim {
    pub fn new(map: impl Into<Arc<Map>>, layer: impl Into<Arc<GameLayer>>, spec: Spec) -> Result<Sim> {
        let map = map.into();
        let mut layer = layer.into();
        if !spec.bare {
            map::wildlife::ensure_populated(&map, Arc::make_mut(&mut layer));
            if map::kingdoms::needs_rebalance(&layer) {
                let kd = kingdom::def();
                map::kingdoms::partition(&map, Arc::make_mut(&mut layer), kd.ha_per_kingdom, kd.cluster_rounds);
            }
        }
        let clock = Clock::new(&spec.start, map.meta.lat, map.meta.lon)?;
        let mut things = Vec::with_capacity(layer.things.len());
        let mut thing_defs = Vec::with_capacity(layer.things.len());
        let mut sizes = Vec::with_capacity(layer.things.len());
        let mut home_things = vec![vec![]; layer.homes.len()];
        let mut water_things = vec![];
        let mut food_things = vec![];
        let mut kept_bins: Vec<Pt> = vec![];
        for (idx, t) in layer.things.iter().enumerate() {
            let Some(k) = act::def().thing.get(&t.kind) else { bail!("game layer thing kind {:?} is not in defs/sim/act.toml", t.kind) };
            let indoor = if let Some(rest) = t.from.strip_prefix("interior:") {
                rest.split('/').next().and_then(|s| s.parse::<usize>().ok()).and_then(|ii| map.interiors.get(ii)).map(|it| it.building)
            } else if t.kind == "shop_stock" {
                t.from.strip_prefix("building:").and_then(|s| s.parse::<usize>().ok())
            } else {
                None
            };
            // fold co-located multi-unit apartment home_bins into one physical bin per doorway
            let duplicate_bin = !spec.bare && indoor.is_none() && t.kind == "home_bin" && kept_bins.iter().any(|&q| geom::dist(q, t.p) < 2.5);
            if duplicate_bin {
                sizes.push((t.p, 0.0, 0.0));
                thing_defs.push(k);
                things.push(ThingState { kind: t.kind.clone(), p: t.p, z: t.z, home: t.home, indoor, food: 0, lid: k.lid, tipped: false, mess: false, last_restock: i64::MIN, active: false });
                continue;
            }
            if !spec.bare && indoor.is_none() && t.kind == "home_bin" {
                kept_bins.push(t.p);
            }
            sizes.push((t.p, k.radius, k.height));
            if let Some(h) = t.home.filter(|&h| h < home_things.len()) {
                home_things[h].push(idx);
            }
            if k.water {
                water_things.push(idx);
            }
            if (!k.food.is_empty() && k.portions > 0) || k.tips {
                food_things.push(idx);
            }
            thing_defs.push(k);
            things.push(ThingState { kind: t.kind.clone(), p: t.p, z: t.z, home: t.home, indoor, food: k.portions, lid: k.lid, tipped: false, mess: false, last_restock: i64::MIN, active: true });
        }
        // ecological scarcity & balanced urban food web on full places:
        // 1) thin ubiquitous ground forage and residential home_bins so home turf is finite and drives cross-border friction
        // 2) seed sparse tree_mast & shrub_forage under mature trees (and grass/fern margins when trees are clustered)
        // 3) seed sparse street_bin hotspots beside stores and non-residential building doors so no ward is a food desert
        if !spec.bare {
            let terrain_g = map::ground::Ground::new(&map);
            let ground_at = |p: Pt| terrain_g.as_ref().map_or(0.0, |g| g.at(p));
            let lim = map.meta.half_size - 8.0;
            let in_water = |p: Pt| {
                map.water.iter().any(|w| {
                    w.rings.first().is_some_and(|r| geom::inside(p, geom::open_ring_slice(r)))
                        && !w.rings.iter().skip(1).any(|h| geom::inside(p, geom::open_ring_slice(h)))
                })
            };
            let thin = |things: &mut [ThingState], share: f64, pred: fn(&ThingState) -> bool| {
                if things.iter().filter(|t| t.active && pred(t)).count() <= 16 {
                    return;
                }
                for (idx, t) in things.iter_mut().enumerate() {
                    if t.active && pred(t) {
                        let h = ((idx as u64).wrapping_mul(2654435761) ^ spec.seed) % 100;
                        if (h as f64) >= share * 100.0 {
                            t.food = 0;
                        }
                    }
                }
            };
            thin(&mut things, act::def().ground_forage_share, |t| matches!(t.kind.as_str(), "shrub_forage" | "garden_bed"));
            thin(&mut things, act::def().home_bin_share, |t| t.indoor.is_none() && t.kind == "home_bin");
            thin(&mut things, act::def().home_bin_share, |t| t.indoor.is_none() && t.kind == "pet_bowl");
            let kingdom_seats: Vec<Pt> = (0..layer.kingdoms.len())
                .filter(|&k| layer.kingdoms[k].members > 0)
                .filter_map(|k| kingdom::seat_of(&layer, k))
                .collect();
            let near_any_seat = |p: Pt, max_d: f64| kingdom_seats.iter().any(|&s| geom::dist(p, s) <= max_d);
            let existing_seeds = things.iter().filter(|t| t.active && t.indoor.is_none() && matches!(t.kind.as_str(), "fruit_tree" | "bird_feeder" | "tree_mast")).count();
            let mut invert_pts: Vec<Pt> = things
                .iter()
                .filter(|t| t.active && t.indoor.is_none() && matches!(t.kind.as_str(), "shrub_forage" | "garden_bed" | "fruit_tree" | "compost"))
                .map(|t| t.p)
                .collect();
            let mut bin_pts: Vec<Pt> = things
                .iter()
                .filter(|t| t.active && t.indoor.is_none() && matches!(t.kind.as_str(), "street_bin" | "dumpster" | "home_bin"))
                .map(|t| t.p)
                .collect();
            let mut push_food = |kind: &str, p: Pt| {
                let Some(td) = act::def().thing.get(kind) else { return };
                let z = ground_at(p);
                let idx = things.len();
                sizes.push((p, td.radius, td.height));
                food_things.push(idx);
                thing_defs.push(td);
                things.push(ThingState { kind: kind.into(), p, z, home: None, indoor: None, food: td.portions, lid: td.lid, tipped: false, mess: false, last_restock: i64::MIN, active: true });
            };
            if existing_seeds < 16 {
                let mut placed: Vec<Pt> = vec![];
                for tr in map.trees.iter().filter(|t| t.height >= 8.0 && t.p[0].abs() < lim && t.p[1].abs() < lim) {
                    if placed.len() + existing_seeds >= 16 {
                        break;
                    }
                    if placed.iter().any(|&q| geom::dist(q, tr.p) < 38.0) {
                        continue;
                    }
                    let off = (tr.trunk * 0.5).max(0.3) + 0.9;
                    let p = [tr.p[0] + off, tr.p[1]];
                    if !in_water(p) {
                        push_food("tree_mast", p);
                        placed.push(p);
                    }
                }
            }
            let mut seed_scarce = |kind: &str, existing: &mut Vec<Pt>, cands: &[Pt], target: usize, spacing: f64, near_m: f64| {
                for &near_only in &[true, false] {
                    for &p in cands {
                        if existing.len() >= target {
                            return;
                        }
                        if (near_only && !near_any_seat(p, near_m)) || in_water(p) || existing.iter().any(|&q| geom::dist(q, p) < spacing) {
                            continue;
                        }
                        push_food(kind, p);
                        existing.push(p);
                    }
                }
            };
            // natural ground invertebrate forage: trees first, then grass/forest/fern margins so
            // non-forested industrial/commercial wards still have finite, depletable ground forage
            if invert_pts.len() < 18 {
                let mut cands: Vec<Pt> = map
                    .trees
                    .iter()
                    .filter(|t| t.height >= 5.0 && t.p[0].abs() < lim && t.p[1].abs() < lim)
                    .map(|tr| [tr.p[0] - ((tr.trunk * 0.5).max(0.3) + 1.1), tr.p[1]])
                    .collect();
                cands.extend(
                    map.props
                        .iter()
                        .filter(|pr| matches!(pr.kind.as_str(), "fern" | "clover" | "daisy" | "kerb_weed") && pr.p[0].abs() < lim && pr.p[1].abs() < lim)
                        .map(|pr| pr.p),
                );
                cands.extend(
                    map.surfaces
                        .iter()
                        .filter(|s| matches!(s.kind.as_str(), "grass" | "forest_floor"))
                        .filter_map(|s| s.rings.first().and_then(|r| r.first()).copied())
                        .filter(|p| p[0].abs() < lim && p[1].abs() < lim),
                );
                seed_scarce("shrub_forage", &mut invert_pts, &cands, 18, 34.0, 55.0);
            }
            // outdoor scrap bins: stores first, then non-residential building doors (scarce & distributed)
            let ha = (2.0 * map.meta.half_size).powi(2) / 10_000.0;
            let bin_target = (ha * 0.48).round().clamp(6.0, 14.0) as usize;
            if bin_pts.len() < bin_target {
                let mut cands: Vec<Pt> = vec![];
                for st in &layer.stores {
                    if st.door[0].abs() >= lim || st.door[1].abs() >= lim {
                        continue;
                    }
                    let out_dir = map
                        .buildings
                        .get(st.building)
                        .and_then(|b| b.doors.iter().min_by(|a, c| geom::dist(a.p, st.door).total_cmp(&geom::dist(c.p, st.door))))
                        .map_or([1.0, 0.0], |d| d.dir);
                    let side = geom::perp(out_dir);
                    cands.push(geom::add(geom::add(st.door, geom::mul(out_dir, 1.4)), geom::mul(side, 1.3)));
                }
                for b in &map.buildings {
                    if let Some(dr) = b.doors.first() {
                        let side = geom::perp(dr.dir);
                        let p = geom::add(geom::add(dr.p, geom::mul(dr.dir, 1.4)), geom::mul(side, 1.2));
                        if p[0].abs() < lim && p[1].abs() < lim {
                            cands.push(p);
                        }
                    }
                }
                seed_scarce("street_bin", &mut bin_pts, &cands, bin_target, 42.0, 58.0);
            }
            // runtime fallback only for pre-built read-only game.json sites that predate
            // `game/src/things.rs` urban water synthesis and have zero water access
            if water_things.is_empty() && map.water.is_empty() {
                let mut water_pts: Vec<Pt> = vec![];
                let mut added = false;
                let mut add_water = |kind: &str, p: Pt| {
                    if !water_pts.iter().all(|&w| geom::dist(w, p) >= 80.0) {
                        return false;
                    }
                    let Some(td) = act::def().thing.get(kind) else { return false };
                    let idx = things.len();
                    sizes.push((p, td.radius, td.height));
                    water_things.push(idx);
                    thing_defs.push(td);
                    things.push(ThingState { kind: kind.into(), p, z: ground_at(p), home: None, indoor: None, food: 0, lid: td.lid, tipped: false, mess: false, last_restock: i64::MIN, active: true });
                    water_pts.push(p);
                    true
                };
                for h in &layer.homes {
                    let cand = h.garden.first().and_then(|r| r.first()).copied().unwrap_or(h.door);
                    if cand[0].abs() < lim && cand[1].abs() < lim {
                        added |= add_water("bird_bath", cand);
                    }
                }
                for &seat in &kingdom_seats {
                    added |= add_water("drain_inlet", [seat[0].clamp(-lim, lim), seat[1].clamp(-lim, lim)]);
                }
                if !added {
                    add_water("drain_inlet", [0.0, 0.0]);
                }
            }
        }
        let solids = Solids::from_map(&map, &layer, &sizes, body::def());
        let building_windows: Vec<Vec<(Pt, f64)>> = map
            .buildings
            .iter()
            .map(|bl| {
                let ground = solids.ground(bl.doors.first().map_or([0.0, 0.0], |d| d.p));
                let ring = bl.rings.first().map(|r| geom::open_ring(r)).unwrap_or_default();
                let v: Vec<(Pt, f64)> = bl
                    .openings
                    .iter()
                    .filter(|o| o.kind == "window" && o.edge < ring.len())
                    .map(|o| {
                        let (a, c) = (ring[o.edge], ring[(o.edge + 1) % ring.len()]);
                        (geom::add(a, geom::mul(geom::norm(geom::sub(c, a)), o.along)), ground + bl.base + o.sill + o.height * 0.5)
                    })
                    .collect();
                if v.is_empty() {
                    bl.doors.iter().map(|d| (d.p, ground + d.height * 0.5)).collect()
                } else {
                    v
                }
            })
            .collect();
        let cameras = layer
            .things
            .iter()
            .enumerate()
            .filter_map(|(idx, t)| {
                if t.range <= 0.0 {
                    return None;
                }
                let facing = t.facing?;
                Some(Camera {
                    p: t.p,
                    z: t.z + thing_defs[idx].height,
                    facing,
                    range: t.range,
                    cone: t.cone.to_radians(),
                    home: t.home.or_else(|| layer.homes.iter().position(|h| h.share.iter().any(|r| geom::inside(t.p, &geom::open_ring(r))))),
                })
            })
            .collect();
        let senses = Senses::new(&map, &solids);
        let nav = Some(Nav::new(&solids, map.meta.half_size));
        let rng = Rng::new(spec.seed);
        let homes = vec![HomeState::default(); layer.homes.len()];
        let kingdoms = vec![KingdomState::default(); layer.kingdoms.len()];
        let traffic = Traffic::from_layer(map.meta.half_size, &layer, &spec.routes, spec.bare);
        let mut building_interior = vec![None; map.buildings.len()];
        for (ii, it) in map.interiors.iter().enumerate() {
            if let Some(slot) = building_interior.get_mut(it.building) {
                if slot.is_none() {
                    *slot = Some(ii);
                }
            }
        }
        let mut assist_pts: Vec<Pt> = Vec::new();
        for bl in &map.buildings {
            assist_pts.extend(bl.doors.iter().map(|d| d.p));
        }
        for br in &map.barriers {
            if br.line.len() >= 2 {
                assist_pts.extend(br.gates.iter().map(|g| geom::along(&br.line, (g.from + g.to) * 0.5).0));
            }
        }
        let raw_seats: Vec<Option<Pt>> = (0..layer.kingdoms.len()).map(|k| kingdom::seat_of(&layer, k)).collect();
        let kingdom_bb: Vec<[f64; 4]> = layer
            .kingdoms
            .iter()
            .map(|kg| {
                kg.rings.first().map_or([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r| {
                    let (lo, hi) = geom::bbox(r.iter());
                    [lo[0], lo[1], hi[0], hi[1]]
                })
            })
            .collect();
        let kingdom_borders: Vec<Vec<Pt>> = {
            let step = kingdom::def().border_step_m.max(8.0);
            let lim = map.meta.half_size - 6.0;
            layer
                .kingdoms
                .iter()
                .map(|kg| {
                    let Some(ring) = kg.rings.first().map(|r| geom::open_ring_slice(r)) else { return vec![] };
                    let mut pts = Vec::new();
                    for idx in 0..ring.len() {
                        let a = ring[idx];
                        let b = ring[(idx + 1) % ring.len()];
                        let steps = (geom::dist(a, b) / step).ceil().max(1.0) as usize;
                        for s in 0..steps {
                            let v = geom::lerp(a, b, (s as f64 + 0.5) / steps as f64);
                            if v[0].abs() < lim && v[1].abs() < lim && !solids.in_water(v) {
                                pts.push(v);
                            }
                        }
                    }
                    pts
                })
                .collect()
        };
        let walkway_spots = choose::walkway_spots(&map, &layer, map.meta.half_size, 10.0);
        let last_restock_day = if clock.hour() >= act::def().restock_hour { clock.day() } else { clock.day() - 1 };
        let den_owners: Vec<Option<usize>> = layer
            .dens
            .iter()
            .enumerate()
            .map(|(di, d)| {
                layer
                    .animals
                    .iter()
                    .find(|a| a.core == di || a.dens.contains(&di))
                    .and_then(|a| a.kingdom)
                    .or_else(|| kingdom::kingdom_at(&layer, d.p))
            })
            .collect();
        let n_kingdoms = layer.kingdoms.len();
        let mut sim = Sim {
            map,
            layer,
            spec,
            clock,
            solids,
            senses,
            nav,
            agents: vec![],
            things,
            cameras,
            homes,
            kingdoms,
            diplomacy: BTreeMap::new(),
            campaigns: vec![],
            border_shifts: vec![],
            den_owners,
            cred: vec![0; n_kingdoms],
            exiled_until: vec![0.0; n_kingdoms],
            active_quest: None,
            quests_completed: 0,
            territory_rev: 0,
            next_campaign_id: 1,
            next_diplomacy: kingdom::def().diplomacy_tick_s,
            next_campaign_tick: kingdom::def().campaign_tick_s,
            drops: vec![],
            tracks: vec![],
            noises: VecDeque::new(),
            traffic,
            rng,
            controls: Controls::default(),
            player: None,
            journal: vec![],
            chronicle: vec![],
            watch: false,
            fence_use: BTreeMap::new(),
            building_windows,
            home_things,
            water_things,
            food_things,
            motion_light_homes: vec![],
            mess_count: 0,
            last_restock_day,
            agent_index: None,
            building_interior,
            floor_cache: std::collections::HashMap::new(),
            assist_pts,
            thing_defs,
            kingdom_seats: raw_seats,
            den_spots: vec![],
            kingdom_bb,
            kingdom_borders,
            walkway_spots,
            extra_lights_cache: None,
            target_lux_scratch: Vec::new(),
        };
        // resolve every den's ground entrance and every kingdom's gathering seat onto an open,
        // main-component walkable cell so roof/chimney/burrow/courtyard dens never trap animals
        let den_raw: Vec<(String, Pt)> = sim.layer.dens.iter().map(|d| (d.species.clone(), d.p)).collect();
        let mut den_spots = Vec::with_capacity(den_raw.len());
        let fallback_t = Traits::of("eurasian_badger", 2.0, 1.0).ok();
        for (species, p) in den_raw {
            let t = crate::mind::traits::kind_for(&species)
                .and_then(|k| Traits::of(&k, 2.0, 1.0).ok())
                .or_else(|| fallback_t.clone());
            let resolved = match t {
                Some(tr) => {
                    let z = sim.solids.ground(p);
                    sim.free_spot(p, &tr, z, true)
                }
                None => p,
            };
            den_spots.push(resolved);
        }
        sim.den_spots = den_spots;
        if let Some(ground_t) = fallback_t {
            let seats = sim.kingdom_seats.clone();
            let resolved: Vec<Option<Pt>> = seats
                .into_iter()
                .map(|opt| {
                    opt.map(|p| {
                        let z = sim.solids.ground(p);
                        sim.free_spot(p, &ground_t, z, true)
                    })
                })
                .collect();
            sim.kingdom_seats = resolved;
        }
        sim.populate()?;
        sim.agent_index = Some(perceive::AgentIndex::build(&sim.agents, 24.0));
        Ok(sim)
    }

    fn add(&mut self, kind: &str, role: &str, age: f64, at: Pt, name: String) -> Result<usize> {
        let id = self.agents.len() as u32;
        let mut r = self.rng.fork(id as u64);
        // a standard normal draw (Box-Muller) for the body condition
        let normal = (-2.0 * r.f().max(f64::MIN_POSITIVE).ln()).sqrt() * (std::f64::consts::TAU * r.f()).cos();
        let t = Traits::of(kind, age, size_factor(r.f()))?.with_condition(crate::mind::traits::condition_score(normal));
        // on the ground, out of anything solid (keep explicit spawn coordinates local; dens & seats
        // already resolve onto the main open nav component in `Sim::new`)
        let at = self.free_spot(at, &t, self.solids.ground(at), false);
        let z = self.solids.floor(at, t.radius, self.solids.ground(at) + t.step_up, None).0.max(self.solids.ground(at));
        let mut b = Body::new(t, at, z);
        b.yaw = r.range(-std::f64::consts::PI, std::f64::consts::PI);
        let vit = Vitals::start(r.range(0.15, 0.65), r.range(0.15, 0.65));
        let mass_step_db = 10.0 * (b.t.mass / crate::senses::def().sound.person_kg).log10();
        let mut activity_mask = 0u64;
        for (k, act) in mind::def().activity.iter().enumerate() {
            if k < 64 && mind::names(&act.who, &b.t.kind, role) {
                activity_mask |= 1u64 << k;
            }
        }
        self.agents.push(Agent { id, name, role: role.to_string(), body: b, mind: Mind { nerve: 1.0, ..Mind::default() }, vitals: vit, home: None, den: None, dens: vec![], kingdom: None, present: true, seed: r.next_u64(), script: None, has_mind: true, base: at, cargo: 0, cargo_kcal: 0.0, next_eat: 0.0, next_call: 0.0, next_contact: 0.0, next_defence: 0.0, next_gather: 0.0, rank: Rank::Independent, prestige: 0, sheltered: false, last_track: None, mass_step_db, activity_mask });
        Ok(id as usize)
    }

    /// the nearest spot to `at`, on rings around it, where the body touches nothing and stands on a
    /// walkable nav cell. When `prefer_main` is true (dens and kingdom seats), prefers the
    /// neighborhood's main connected nav component so enclosed courtyards and roofs never trap bodies.
    fn free_spot(&mut self, at: Pt, t: &Traits, z: f64, prefer_main: bool) -> Pt {
        let nav_body = Body::new(t.clone(), at, z);
        let clear = |solids: &Solids, p: Pt| {
            let pz = solids.ground(p);
            let probe = crate::body::solids::Probe { r: t.radius, z0: pz + t.step_up, z1: pz + t.height, squeeze: t.squeeze, opens: t.person, enter: false, indoor: None };
            solids.hit(p, &probe).is_none() && !solids.in_water(p)
        };
        let mut fallback: Option<Pt> = None;
        let check = |nav: &mut Option<Nav>, solids: &Solids, p: Pt, fallback: &mut Option<Pt>| -> bool {
            if !clear(solids, p) {
                return false;
            }
            let Some(n) = nav.as_mut() else { return true };
            if prefer_main {
                if n.in_main_component(&nav_body, p) {
                    return true;
                }
                if fallback.is_none() && n.cell_at(p).is_some_and(|c| n.cost(&nav_body, c).is_some()) {
                    *fallback = Some(p);
                }
                false
            } else {
                n.cell_at(p).is_some_and(|c| n.cost(&nav_body, c).is_some())
            }
        };
        if check(&mut self.nav, &self.solids, at, &mut fallback) {
            return at;
        }
        let step = (t.radius * 2.0).max(if prefer_main { 0.5 } else { 0.25 });
        let max_r = if prefer_main { self.map.meta.half_size.min(48.0) } else { self.map.meta.half_size };
        let rings = (max_r / step).ceil().max(1.0) as usize;
        for ring in 1..=rings {
            let r = step * ring as f64;
            let arc = if prefer_main && r > 6.0 { 1.5 } else { step };
            let n = (std::f64::consts::TAU * r / arc).ceil().max(8.0) as usize;
            for k in 0..n {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                let p = geom::add(at, geom::mul(geom::heading(a), r));
                if check(&mut self.nav, &self.solids, p, &mut fallback) {
                    return p;
                }
            }
        }
        fallback.unwrap_or(at)
    }

    /// the game layer's residents (indoors at home) and an animal at each den, and the spec's bodies
    fn populate(&mut self) -> Result<()> {
        if !self.spec.bare {
            for h in 0..self.layer.homes.len() {
                let home = self.layer.homes[h].clone();
                for (k, r) in home.residents.iter().enumerate() {
                    let is_pet = r.role == "dog" || r.role == "cat";
                    let kind = if is_pet { r.role.clone() } else { PERSON.to_string() };
                    let label = if is_pet {
                        if !r.name.is_empty() {
                            r.name.clone()
                        } else {
                            kingdom::pet_name(&kind, h * 4 + k, self.spec.seed)
                        }
                    } else {
                        kingdom::human_descriptor(&r.role, h * 4 + k, self.spec.seed)
                    };
                    let i = self.add(&kind, &r.role, r.age as f64, home.door, label)?;
                    self.agents[i].home = Some(h);
                    choose::go_inside(self, i, home.building);
                }
            }
            // when the game layer populated no household residents (e.g. commercial districts or cities
            // without census resident counts), seed a compact living neighborhood of households, pets,
            // and/or daytime passersby so humans, dogs, and prowling cats remain part of the ecosystem
            let has_residents = self.agents.iter().any(|a| a.home.is_some());
            if !has_residents {
                if !self.layer.homes.is_empty() {
                    let lim = self.map.meta.half_size - 12.0;
                    let mut picked: Vec<(usize, Pt)> = vec![];
                    for (h, home) in self.layer.homes.iter().enumerate() {
                        if picked.len() >= 10 {
                            break;
                        }
                        if home.door[0].abs() >= lim || home.door[1].abs() >= lim {
                            continue;
                        }
                        if picked.iter().any(|&(_, q)| geom::dist(q, home.door) < 45.0) {
                            continue;
                        }
                        picked.push((h, home.door));
                    }
                    for (idx, (h, door)) in picked.into_iter().enumerate() {
                        let building = self.layer.homes[h].building;
                        let role = if idx % 3 == 0 { "senior" } else { "adult" };
                        let age = if role == "senior" { self.rng.range(66.0, 78.0) } else { self.rng.range(24.0, 56.0) };
                        let person_name = kingdom::human_descriptor(role, h, self.spec.seed);
                        let i = self.add(PERSON, role, age, door, person_name)?;
                        self.agents[i].home = Some(h);
                        choose::go_inside(self, i, building);
                        if idx < 3 {
                            // outdoor neighborhood cats prowl day and night as natural urban hazards
                            let cat_age = self.rng.range(2.0, 7.0);
                            let cname = kingdom::pet_name("cat", h + idx, self.spec.seed);
                            let ci = self.add("cat", "cat", cat_age, door, cname)?;
                            self.agents[ci].base = door;
                        } else if idx < 5 {
                            let dog_age = self.rng.range(2.0, 8.0);
                            let dname = kingdom::pet_name("dog", h + idx, self.spec.seed);
                            let di = self.add("dog", "dog", dog_age, door, dname)?;
                            self.agents[di].home = Some(h);
                            choose::go_inside(self, di, building);
                        }
                    }
                } else {
                    let spots = choose::walkway_spots(&self.map, &self.layer, self.map.meta.half_size, 12.0);
                    let mut picked: Vec<Pt> = vec![];
                    for p in spots {
                        if picked.len() >= 10 {
                            break;
                        }
                        if picked.iter().all(|&q| geom::dist(q, p) >= 35.0) {
                            picked.push(p);
                        }
                    }
                    let daytime = choose::in_hours(self.clock.hour(), [8.0, 20.0]);
                    for (k, at) in picked.into_iter().enumerate() {
                        let age = self.rng.range(22.0, 62.0);
                        let pname = kingdom::human_descriptor("visitor", k, self.spec.seed);
                        let i = self.add(PERSON, "visitor", age, at, pname)?;
                        if !daytime {
                            self.agents[i].present = false;
                            let until_8 = (8.0 - self.clock.hour()).rem_euclid(24.0) * crate::clock::Clock::hour_secs();
                            self.agents[i].mind.until = Some(self.now() + until_8);
                        }
                        if k < 2 {
                            let cat_age = self.rng.range(2.0, 7.0);
                            let cname = kingdom::pet_name("cat", k, self.spec.seed);
                            let _ = self.add("cat", "cat", cat_age, at, cname)?;
                        }
                    }
                }
            }
            let mut missing = std::collections::BTreeSet::new();
            let wild_list: Vec<(String, usize, Vec<usize>, Option<usize>)> = if !self.layer.animals.is_empty() {
                self.layer.animals.iter().map(|a| (a.species.clone(), a.core, if a.dens.is_empty() { vec![a.core] } else { a.dens.clone() }, a.kingdom)).collect()
            } else {
                self.layer.dens.iter().enumerate().map(|(d, den)| (den.species.clone(), d, vec![d], None)).collect()
            };
            for (idx, (species, core, dens, kingdom)) in wild_list.into_iter().enumerate() {
                let Some(den) = self.layer.dens.get(core).cloned() else { continue };
                let Some(kind) = crate::mind::traits::kind_for(&species) else {
                    if missing.insert(species.clone()) {
                        eprintln!("{species}: no kind in defs/sim/species.toml; its dens stay empty");
                    }
                    continue;
                };
                // deterministic age across young, prime adult, and elder life stages; keep add()'s
                // grounded free_spot elevation (den.z is already absolute elevation, not a ground offset)
                let age = self.rng.range(0.6, 5.4);
                let name = kingdom::wild_name(&species, idx, self.spec.seed);
                let spawn_p = self.den_spot(core).unwrap_or(den.p);
                let i = self.add(&kind, "", age, spawn_p, name)?;
                self.agents[i].den = Some(core);
                self.agents[i].dens = dens;
                self.agents[i].kingdom = kingdom.or_else(|| kingdom::kingdom_at(&self.layer, den.p));
            }
        }
        for s in self.spec.spawns.clone() {
            let i = self.add(&s.kind, "", s.age, s.at, s.name.clone())?;
            if !self.agents[i].body.t.person && s.kind != "dog" && s.kind != "cat" {
                self.agents[i].kingdom = kingdom::kingdom_at(&self.layer, self.agents[i].body.p);
            }
            if let Some(g) = s.goal {
                let gait = s.gait.as_deref().and_then(Gait::parse).unwrap_or(Gait::Walk);
                self.agents[i].script = Some(Walker::new(g, gait));
                self.agents[i].has_mind = false;
            }
        }
        if let Some(p) = self.spec.player.clone() {
            let i = self.add(&p.kind, "", p.age, p.at, if p.name.is_empty() { "player".into() } else { p.name.clone() })?;
            self.agents[i].has_mind = false;
            // start the player comfortably fed and watered, and arrive as an Independent outsider
            self.agents[i].vitals = Vitals::start(0.25, 0.20);
            self.agents[i].kingdom = None;
            self.agents[i].rank = Rank::Independent;
            self.player = Some(i);
        }
        kingdom::init_societies(self);
        Ok(())
    }

    pub fn now(&self) -> f64 {
        self.clock.secs()
    }

    pub fn note(&mut self, s: String) {
        if self.watch {
            self.journal.push(format!("{} {s}", self.clock.utc()));
        }
    }

    /// drain pending journal lines (used by live play HUD so `journal` stays bounded in RAM)
    pub fn drain_journal(&mut self) -> std::vec::Drain<'_, String> {
        self.journal.drain(..)
    }

    /// O(1) ground-storey level lookup for building `b`
    pub(crate) fn interior_level(&self, building: usize) -> Option<&map::layers::Level> {
        let ii = (*self.building_interior.get(building)?)?;
        self.map.interiors[ii].levels.iter().filter(|l| l.z >= 0.0).min_by(|p, q| p.z.total_cmp(&q.z))
    }

    /// O(1)-indexed indoor sight check for building `b`
    pub(crate) fn indoor_clear(&self, building: usize, a: Pt, b: Pt) -> bool {
        let Some(level) = self.interior_level(building) else { return true };
        crate::senses::indoor_clear(level, a, b)
    }

    /// lights beyond the street lamps: lit windows of awake households at home and motion lights
    pub fn lights(&self) -> Vec<Light> {
        let mut v = vec![];
        if !self.clock.dark() {
            return v;
        }
        let now = self.now();
        let mut awake = vec![false; self.layer.homes.len()];
        for a in &self.agents {
            if let Some(h) = a.home {
                if a.present && a.body.indoor.is_some() && a.mind.activity().is_none_or(|x| x.pose != "sleep") {
                    if let Some(slot) = awake.get_mut(h) {
                        *slot = true;
                    }
                }
            }
        }
        let l = &crate::senses::def().light;
        for (h, home) in self.layer.homes.iter().enumerate() {
            if awake[h] {
                if let Some(wins) = self.building_windows.get(home.building) {
                    v.extend(wins.iter().map(|&(p, z)| Light::Window { p, z }));
                }
            }
            if self.homes[h].light.is_some_and(|t| t > now) {
                v.push(Light::Point { p: home.door, z: self.solids.ground(home.door) + l.motion_height_m, cd: l.motion_cd });
            }
        }
        v
    }

    /// exact bitmask of awake indoor homes + active motion-light homes for caching `extra_lights`
    fn extra_lights_key(&self, now: f64) -> Vec<u64> {
        let nh = self.layer.homes.len();
        let mut bits = vec![0u64; (nh * 2).div_ceil(64)];
        for a in &self.agents {
            if let Some(h) = a.home {
                if h < nh && a.present && a.body.indoor.is_some() && a.mind.activity().is_none_or(|x| x.pose != "sleep") {
                    bits[h >> 6] |= 1u64 << (h & 63);
                }
            }
        }
        for &h in &self.motion_light_homes {
            if h < nh && self.homes[h].light.is_some_and(|t| t > now) {
                let b = nh + h;
                bits[b >> 6] |= 1u64 << (b & 63);
            }
        }
        bits
    }

    /// one tick: the player's commands, then every body, the vehicles and the clock
    pub fn step(&mut self, cmds: &[Command]) {
        let dt = self.clock.dt;
        let now = self.now();
        for c in cmds {
            act::command(self, c);
        }
        let think_s = crate::senses::def().sight.think_s;
        while self.noises.front().is_some_and(|n| now - n.t > think_s) {
            self.noises.pop_front();
        }
        let dark = self.clock.dark();
        let mut extra_cache = if dark { self.extra_lights_cache.take() } else { self.extra_lights_cache = None; None };
        let mut extra_checked = false;
        let mut target_lux = std::mem::take(&mut self.target_lux_scratch);
        let mut target_lux_ready = false;
        let mut max_noise_db: Option<(f64, f64)> = None;
        let mut noise_seen_len = 0usize;
        let mut agent_index = self.agent_index.take().unwrap_or_else(|| perceive::AgentIndex::build(&self.agents, 24.0));
        let mut nav = self.nav.take();
        for i in 0..self.agents.len() {
            let (was_visible, was_p, was_indoor) = (self.agents[i].present && !self.agents[i].sheltered, self.agents[i].body.p, self.agents[i].body.indoor);
            if !self.agents[i].present {
                if self.agents[i].has_mind {
                    choose::away(self, i);
                }
                agent_index.sync(i, was_visible, was_p, was_indoor, &self.agents[i]);
                continue;
            }
            if self.agents[i].sheltered {
                if self.agents[i].vitals.health > 0.0 && self.agents[i].has_mind && now >= self.agents[i].mind.next_think {
                    // expire fear while tucked in a concealed den (perceive::think is skipped while sheltered)
                    if self.agents[i].mind.threat.is_some() && now >= self.agents[i].mind.hide_until {
                        self.agents[i].mind.threat = None;
                    }
                    self.nav = nav.take();
                    choose::think(self, i);
                    nav = self.nav.take();
                    self.agents[i].mind.next_think = now + crate::senses::def().sight.think_s;
                }
                self.after_step(i, &[]);
                agent_index.sync(i, was_visible, was_p, was_indoor, &self.agents[i]);
                continue;
            }
            let intent = if self.agents[i].vitals.health <= 0.0 {
                if self.agents[i].rank == Rank::Ruler {
                    if let Some(k) = self.agents[i].kingdom {
                        kingdom::check_succession(self, k);
                    }
                }
                self.agents[i].mind.react = None;
                self.agents[i].mind.walker = None;
                Intent::default()
            } else if Some(i) == self.player {
                act::player_intent(self, i)
            } else if let Some(mut w) = self.agents[i].script.take() {
                let mut r = self.rng.fork(self.clock.tick ^ i as u64);
                let it = w.intent(&self.agents[i].body, nav.as_mut().expect("nav"), dt, &mut r).unwrap_or_default();
                self.agents[i].script = Some(w);
                it
            } else if self.agents[i].has_mind {
                if now >= self.agents[i].mind.next_think {
                    if dark && !extra_checked {
                        extra_checked = true;
                        let key = self.extra_lights_key(now);
                        if extra_cache.as_ref().is_none_or(|(k, _)| *k != key) {
                            let ld = &crate::senses::def().light;
                            let list = self.lights();
                            extra_cache = Some((key, LightGrid::new(&list, ld.lamp_reach_m.max(ld.window_reach_m))));
                        }
                    }
                    let extra: Option<&LightGrid> = if dark { extra_cache.as_ref().map(|(_, g)| g) } else { None };
                    if !target_lux_ready {
                        target_lux.resize(self.agents.len(), f64::NAN);
                        target_lux.fill(f64::NAN);
                        target_lux_ready = true;
                    }
                    let (max_out_db, max_in_db) = match max_noise_db {
                        Some((mut mo, mut mi)) => {
                            for n in self.noises.range(noise_seen_len..) {
                                if n.indoor.is_some() {
                                    mi = mi.max(n.db);
                                } else {
                                    mo = mo.max(n.db);
                                }
                            }
                            noise_seen_len = self.noises.len();
                            max_noise_db = Some((mo, mi));
                            (mo, mi)
                        }
                        None => {
                            let (mut mo, mut mi) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
                            for n in &self.noises {
                                if n.indoor.is_some() {
                                    mi = mi.max(n.db);
                                } else {
                                    mo = mo.max(n.db);
                                }
                            }
                            noise_seen_len = self.noises.len();
                            max_noise_db = Some((mo, mi));
                            (mo, mi)
                        }
                    };
                    perceive::think(self, i, extra, &agent_index, max_out_db, max_in_db, &mut target_lux);
                    // choosing a place looks at the grid (where a body can stand)
                    self.nav = nav.take();
                    choose::think(self, i);
                    nav = self.nav.take();
                    self.agents[i].mind.next_think = now + crate::senses::def().sight.think_s;
                }
                choose::intent(self, i, nav.as_mut().expect("nav"), dt)
            } else {
                Intent::default()
            };
            let intent = if !self.agents[i].vitals.can_run() && intent.gait == Some(Gait::Run) { Intent { gait: Some(Gait::Walk), ..intent } } else { intent };
            // a body at rest on the ground with nothing moving near it keeps its place without a
            // physics step (GAM118)
            let before = self.agents[i].body.p;
            let b = &self.agents[i].body;
            let still = geom::len(intent.dir) == 0.0 && !intent.jump && b.mode == body::Mode::Ground && b.speed == 0.0 && b.vz == 0.0;
            let quiet = b.indoor.is_some() || self.solids.dynamic.is_empty() || {
                let rest2 = body::def().rest_m * body::def().rest_m;
                self.solids.dynamic.iter().all(|s| match s.form {
                    body::solids::Form::Line { a, b: e, .. } => {
                        let dx = (a[0] + e[0]) * 0.5 - b.p[0];
                        let dy = (a[1] + e[1]) * 0.5 - b.p[1];
                        dx * dx + dy * dy > rest2
                    }
                    _ => false,
                })
            };
            let ev = if still && quiet { vec![] } else { body::step(&mut self.agents[i].body, &intent, &self.solids, dt) };
            self.fence_crossed(before, i, &ev);
            self.after_step(i, &ev);
            agent_index.sync(i, was_visible, was_p, was_indoor, &self.agents[i]);
        }
        self.extra_lights_cache = extra_cache;
        self.target_lux_scratch = target_lux;
        self.nav = nav;
        let traffic_events = self.traffic.step(&mut self.solids, &self.agents, &agent_index, self.clock.hour(), dt, now);
        self.agent_index = Some(agent_index);
        for te in traffic_events {
            let i = te.agent;
            if i >= self.agents.len() || !self.agents[i].present || self.agents[i].sheltered || self.agents[i].vitals.health <= 0.0 {
                continue;
            }
            if te.struck {
                if now >= self.agents[i].next_contact {
                    self.agents[i].next_contact = now + 3.0;
                    self.agents[i].vitals.hurt(0.35);
                    self.agents[i].body.p = geom::add(self.agents[i].body.p, geom::mul(te.push, 1.4));
                    self.agents[i].mind.nerve = 0.0;
                    if let Some(k) = self.agents[i].kingdom {
                        let p = self.agents[i].body.p;
                        kingdom::record_danger(self, k, p, now + crate::mind::def().threat.shun_h * crate::clock::Clock::hour_secs(), 1.8);
                    }
                    let name = self.agents[i].name.clone();
                    if self.agents[i].has_mind {
                        self.agents[i].mind.hide_until = now + crate::mind::def().threat.hide_s;
                        self.agents[i].mind.threat = Some(self.agents[i].id);
                        if self.agents[i].kingdom.is_some() {
                            kingdom::chronicle(self, "traffic", format!("{name} is clipped by passing traffic"));
                        }
                    } else {
                        self.note(format!("{name} is struck by a passing vehicle"));
                    }
                }
            } else if self.agents[i].has_mind && self.agents[i].mind.threat.is_none() && now >= self.agents[i].mind.hide_until {
                self.agents[i].mind.hide_until = now + 25.0;
                self.agents[i].mind.threat = Some(self.agents[i].id);
            }
        }
        if self.clock.tick % 1200 == 0 {
            kingdom::prune(self);
        }
        kingdom::step_diplomacy(self);
        kingdom::step_campaigns(self);
        kingdom::step_quest(self);
        act::restock(self);
        self.clock.advance();
    }

    fn after_step(&mut self, i: usize, ev: &[Event]) {
        let at_den = self.agents[i].sheltered || (!self.agents[i].body.t.person && self.agents[i].body.speed == 0.0 && kingdom::at_friendly_den(self, i));
        let mut nerve_mult = if self.agents[i].mind.nerve >= 1.0 {
            1.0
        } else if at_den {
            crate::mind::def().needs.den_nerve_mult
        } else if !self.agents[i].body.t.person && kingdom::on_friendly_turf(self, i) {
            kingdom::def().turf_nerve_mult
        } else {
            1.0
        };
        if !self.agents[i].body.t.person && self.agents[i].mind.nerve < 1.0 && kingdom::ruler_nearby(self, i) {
            nerve_mult *= kingdom::def().ruler_nerve_mult;
        }
        let a = &mut self.agents[i];
        a.vitals.step(self.clock.dt, a.body.gait, at_den, true);
        a.mind.nerve = (a.mind.nerve + act::def().blow.regain * nerve_mult * self.clock.dt).min(1.0);
        if !ev.is_empty() {
            let mut notes = vec![];
            for e in ev {
                if let Event::Landed { hurt, drop } = e {
                    if *hurt > 0.0 {
                        self.agents[i].vitals.hurt(*hurt);
                        if self.watch {
                            notes.push(format!("{} landed from {drop:.1} m, hurt {hurt:.2}", self.agents[i].name));
                        }
                    }
                }
            }
            for n in notes {
                self.note(n);
            }
        }
        // the player pressing against something: auto-mount's clock, and a refusal when a jump at
        // it cannot get on
        if Some(i) == self.player {
            let blocked = ev.iter().find_map(|e| if let Event::Blocked { solid } = e { Some(*solid) } else { None });
            match blocked {
                Some(k) => {
                    let now = self.now();
                    self.controls.blocked_at.get_or_insert(now);
                    let (s, b) = (self.solids.get(k), &self.agents[i].body);
                    let rise = s.top - b.z;
                    // only hint on plausibly jumpable obstacles (fences, bins, low walls), never spam on 20 m facades
                    if self.controls.blocked_at.is_some_and(|t| now - t >= act::def().controls.mount_s) && rise > b.t.reach_top && rise <= b.t.reach_top * 2.5 && !b.t.can_grip(&s.grip) {
                        let msg = format!("{} cannot get onto that: {:.1} m up, out of reach", self.agents[i].name, rise);
                        self.note(msg);
                        self.controls.blocked_at = None;
                    }
                }
                None => self.controls.blocked_at = None,
            }
        }
        act::find_mess(self, i);
        self.cameras_see(i);
        if self.agents[i].body.speed > 0.0 {
            kingdom::record_track(self, i);
            let a = &self.agents[i];
            let db = self.senses.steps(a.mass_step_db, a.body.gait, a.body.p, a.body.on.is_some());
            // a body under the ground (in a drain or burrow) is heard at the nearest drain inlet
            let under = a.body.indoor.is_none()
                && !(a.body.mode == body::Mode::Ground && a.body.on.is_none())
                && a.body.z < self.solids.ground(a.body.p) - a.body.t.height;
            let at = if under { self.things.iter().filter(|t| t.kind == DRAIN_PORTAL).map(|t| t.p).min_by(|x, y| geom::dist(*x, a.body.p).total_cmp(&geom::dist(*y, a.body.p))).unwrap_or(a.body.p) } else { a.body.p };
            let n = Noise::new(at, a.body.indoor, db, self.now(), a.id, NoiseKind::Step, a.kingdom, None, "step");
            // motion lights see what moves near the door
            if !self.motion_light_homes.is_empty() {
                let l = &crate::senses::def().light;
                let lim2 = l.motion_detect_m * l.motion_detect_m;
                if let Some(&h) = self.motion_light_homes.iter().find(|&&h| {
                    let d = self.layer.homes[h].door;
                    let dx = d[0] - n.p[0];
                    let dy = d[1] - n.p[1];
                    dx * dx + dy * dy <= lim2
                }) {
                    self.homes[h].light = Some(self.now() + l.motion_on_s);
                }
            }
            self.noises.push_back(n);
        }
    }

    /// count a barrier body i crossed this step, by how (using the solids spatial grid)
    fn fence_crossed(&mut self, before: Pt, i: usize, ev: &[Event]) {
        use body::solids::{Form, Owner};
        let after = self.agents[i].body.p;
        if before == after {
            return;
        }
        let in_air = self.agents[i].body.mode == body::Mode::Air;
        let mut how: Option<&'static str> = None;
        for e in ev {
            if let Event::Topped { solid } = *e {
                let s = self.solids.get(solid);
                if matches!(s.form, Form::Line { .. }) && matches!(s.owner, Owner::Barrier(_) | Owner::Gate(_)) {
                    how = Some("over");
                }
            }
        }
        if how.is_none() {
            let (x0, x1) = (before[0].min(after[0]), before[0].max(after[0]));
            let (y0, y1) = (before[1].min(after[1]), before[1].max(after[1]));
            let mid = [(x0 + x1) * 0.5, (y0 + y1) * 0.5];
            let r = ((x1 - x0) * 0.5).max((y1 - y0) * 0.5);
            self.solids.for_each_near(mid, r, |k| {
                let s = self.solids.get(k);
                if !matches!(s.owner, Owner::Barrier(_) | Owner::Gate(_)) {
                    return;
                }
                if s.bb[2] < x0 || s.bb[0] > x1 || s.bb[3] < y0 || s.bb[1] > y1 {
                    return;
                }
                let Form::Line { a, b, .. } = s.form else { return };
                if geom::seg_cross(before, after, a, b).is_some() {
                    how = Some(if in_air {
                        "over"
                    } else if matches!(s.owner, Owner::Gate(_)) {
                        "gate"
                    } else {
                        "through"
                    });
                }
            });
        }
        if let Some(h) = how {
            *self.fence_use.entry(h.into()).or_insert(0) += 1;
        }
    }

    /// the cameras that see wild body i (in reach, inside the field, a clear line from the lens)
    /// tell their households (GAM261)
    fn cameras_see(&mut self, i: usize) {
        if self.cameras.is_empty() {
            return;
        }
        let a = &self.agents[i];
        if !a.role.is_empty() || a.body.t.person || a.body.indoor.is_some() || a.sheltered {
            return;
        }
        let (p, z) = (a.body.p, a.body.z + a.body.t.height * 0.5);
        let id = a.id;
        for c in &self.cameras {
            let Some(h) = c.home else { continue };
            if self.homes[h].seen.contains(&id) {
                continue;
            }
            let to = geom::sub(p, c.p);
            if to[0] * to[0] + to[1] * to[1] > c.range * c.range || geom::angle_gap(geom::yaw_of(to), geom::yaw_of(c.facing)).abs() > c.cone || self.solids.clear(c.p, c.z, p, z, None) <= 0.0 {
                continue;
            }
            self.homes[h].seen.push(id);
        }
    }

    /// what the renderer draws for each body present
    pub fn views(&self) -> Vec<View> {
        let now = self.now();
        self.agents
            .iter()
            .filter(|a| a.present && !a.sheltered)
            .map(|a| {
                let b = &a.body;
                let (pose, prop) = a.pose(now);
                View {
                    id: a.id,
                    kind: b.t.kind.clone(),
                    role: a.role.clone(),
                    name: a.name.clone(),
                    seed: a.seed,
                    age_years: b.t.age,
                    height_m: b.t.height,
                    mass_kg: b.t.mass,
                    p: [b.p[0], b.p[1], b.z],
                    yaw: b.yaw,
                    speed: b.speed,
                    gait: b.gait.name().into(),
                    mode: b.mode.name().into(),
                    pose: pose.into(),
                    prop: prop.into(),
                    indoor: b.indoor,
                    stage: b.t.stage().into(),
                    condition: b.t.condition,
                }
            })
            .collect()
    }

    /// the state hash: clock, every body, mind and need, things, homes and vehicles
    pub fn hash(&self) -> u64 {
        let mut h = Hasher::default();
        h.u64(self.clock.tick);
        h.u64(self.rng.state());
        for a in &self.agents {
            let b = &a.body;
            for v in [b.p[0], b.p[1], b.z, b.yaw, a.vitals.hunger, a.vitals.thirst, a.vitals.stamina, a.vitals.health] {
                h.f64(v);
            }
            h.str(b.mode.name());
            h.u64(a.mind.act.map_or(u64::MAX, |x| x as u64));
            h.u64(u64::from(a.present));
            h.u64(u64::from(a.sheltered));
            h.u64(a.prestige as u64);
            h.u64(a.cargo as u64);
        }
        for t in &self.things {
            h.u64(t.food as u64);
            h.u64(t.lid as u64);
            h.u64(u64::from(t.tipped));
        }
        for x in &self.homes {
            h.u64(x.raids as u64);
        }
        for k in &self.kingdoms {
            h.u64(k.stash as u64);
            h.u64(k.skirmishes as u64);
            h.u64(k.rallies as u64);
            h.u64(k.raids as u64);
            h.u64(k.gatherings as u64);
        }
        for (&(a, b), &dip) in &self.diplomacy {
            h.u64(a as u64);
            h.u64(b as u64);
            h.u64(dip as u64);
        }
        for c in &self.campaigns {
            h.u64(c.id as u64);
            h.u64(c.kind as u64);
            h.u64(c.attacker as u64);
            h.u64(c.target_kingdom as u64);
            h.f64(c.progress);
            h.u64(c.loot as u64);
        }
        for sh in &self.border_shifts {
            h.u64(sh.winner as u64);
            h.u64(sh.loser as u64);
            h.f64(sh.center[0]);
            h.f64(sh.center[1]);
        }
        for &c in &self.cred {
            h.u64(c as u64);
        }
        h.u64(self.quests_completed as u64);
        for d in &self.drops {
            h.f64(d.p[0]);
            h.f64(d.p[1]);
            h.f64(d.kcal);
            h.f64(d.at);
            h.u64(d.owner.map_or(u64::MAX, |k| k as u64));
        }
        for tr in &self.tracks {
            h.f64(tr.p[0]);
            h.f64(tr.p[1]);
            h.f64(tr.at);
        }
        self.traffic.hash(&mut h);
        h.finish()
    }

    /// run without bodies moving until the predicate holds or `max_s` passes (skip to when a
    /// kind is active; settle a town); needs advance, minds re-plan on the next step
    pub fn skip(&mut self, max_s: f64, until: impl Fn(&Sim) -> bool) {
        let step = (crate::clock::def().skip_step_s / self.clock.dt).max(1.0) as u64;
        let end = self.now() + max_s;
        let at_dens: Vec<bool> = (0..self.agents.len()).map(|i| !self.agents[i].body.t.person && kingdom::at_friendly_den(self, i)).collect();
        while self.now() < end && !until(self) {
            self.clock.jump(step);
            let now = self.now();
            for (a, &at_den) in self.agents.iter_mut().zip(&at_dens) {
                a.vitals.step(step as f64 * self.clock.dt, Gait::Still, at_den, false);
                if at_den {
                    a.mind.nerve = 1.0;
                }
                if !a.present {
                    // bring away residents/workers back on time instead of wiping their return clock
                    if a.mind.until.is_none_or(|u| now >= u) {
                        a.present = true;
                        a.mind.act = None;
                        a.mind.until = None;
                    }
                } else {
                    a.mind.until = None;
                }
                a.mind.walker = None;
                a.mind.next_think = 0.0;
            }
            act::restock(self);
        }
        kingdom::prune(self);
        // settle wildlife onto the new shift's active/sleeping state after a multi-minute time skip
        let sun = self.clock.sun();
        let den_spots = self.den_spots.clone();
        for i in 0..self.agents.len() {
            if Some(i) == self.player || !self.agents[i].has_mind || self.agents[i].vitals.health <= 0.0 {
                continue;
            }
            let Some(di) = self.agents[i].den else { continue };
            let active = self.agents[i].body.t.active_at(sun);
            if !active {
                if let Some(&dp) = den_spots.get(di) {
                    let z = self.solids.ground(dp);
                    self.agents[i].body.p = dp;
                    self.agents[i].body.z = z;
                    self.agents[i].body.indoor = None;
                    self.agents[i].body.on = None;
                }
                self.agents[i].sheltered = kingdom::at_concealed_den(self, i);
                self.agents[i].mind.react = None;
                self.agents[i].mind.threat = None;
            } else if self.agents[i].sheltered {
                self.agents[i].sheltered = false;
            }
        }
        self.agent_index = Some(perceive::AgentIndex::build(&self.agents, 24.0));
    }

    pub fn by_name(&self, name: &str) -> Option<usize> {
        self.agents.iter().position(|a| a.name == name)
    }

    /// the mind table's row named `name` for this body, if any
    pub fn activity_named(&self, i: usize) -> &str {
        self.agents[i].mind.activity().map_or("", |a| a.name.as_str())
    }

    /// precomputed seat point of kingdom `k`, if any (O(1))
    #[inline]
    pub fn kingdom_seat(&self, k: usize) -> Option<Pt> {
        self.kingdom_seats.get(k).copied().flatten()
    }

    /// precomputed reachable ground entrance of den `d` (falls back to raw den position if unbuilt)
    #[inline]
    pub fn den_spot(&self, d: usize) -> Option<Pt> {
        self.den_spots.get(d).copied().or_else(|| self.layer.dens.get(d).map(|dn| dn.p))
    }

    /// precomputed indices of things that can hold food or be tipped (skips doors/static props)
    #[inline]
    pub fn food_things(&self) -> &[usize] {
        &self.food_things
    }

    /// O(1) resolved ThingDef for thing index `i`
    #[inline]
    pub fn thing_def(&self, i: usize) -> &'static act::ThingDef {
        self.thing_defs[i]
    }
}

/// the reactions table, for minds
pub fn reacts() -> &'static [mind::React] {
    &mind::def().react
}
