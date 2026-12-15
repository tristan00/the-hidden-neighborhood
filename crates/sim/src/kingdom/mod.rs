//! Living wildlife kingdoms: territory borders, seat food larders, king-set diplomacy
//! (`diplomacy.rs`), 3 physical military campaigns (`campaign.rs`), grounded starter quests
//! (`quest.rs`), per-kingdom cred, personal trust, and the optional 4-tier rank ladder
//! (`social.rs`). Values in `defs/sim/kingdom.toml`.

pub mod campaign;
pub mod diplomacy;
pub mod quest;
pub mod social;

pub use campaign::{
    active_for_agent, apply_border_shift, campaign_target_for, can_join_campaign, can_start,
    join_campaign, on_raid_delivered, on_raid_loot, raise_defence, start_campaign, step_campaigns,
    BorderShift, Campaign, CampaignKind, CampaignPhase,
};
pub use diplomacy::{get as diplomacy_of, neighbors, set as set_diplomacy, step_diplomacy, Diplomacy};
pub use quest::{accept_quest, offered_for, on_larder_stashed, on_trespasser_driven_off, step_quest, Quest, QuestKind};
pub use social::{
    adjust_trust, attitude, award_cred, award_prestige, can_join, check_succession, cred_of,
    decay_memories, exile_from, human_descriptor, init_societies, is_exiled, join_kingdom,
    leave_kingdom, pet_name, trust_of, Attitude, Rank,
};

use crate::body::nav::Walker;
use crate::body::Gait;
use crate::clock::Clock;
use crate::geom::{self, Pt};
use crate::world::{Agent, Noise, NoiseKind, Sim};
use map::game::GameLayer;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub stash_reach_m: f64,
    pub max_stash: u32,
    pub seat_alert_m: f64,
    pub drop_hours: f64,
    pub max_drops: usize,
    pub ha_per_kingdom: f64,
    pub cluster_rounds: usize,
    pub border_step_m: f64,
    pub neighbor_gap_m: f64,
    pub challenge_mass_ratio: f64,
    pub min_challenge_raw_ratio: f64,
    pub bold_mass_ratio: f64,
    pub pack_m: f64,
    pub pack_bonus: f64,
    pub pack_max: usize,
    pub turf_bonus: f64,
    pub turf_nerve_mult: f64,
    pub call_cooldown_s: f64,
    pub predator_m: f64,
    pub flee_nerve: f64,
    pub contact_nerve: f64,
    pub contact_hurt: f64,
    pub contact_cooldown_s: f64,
    pub greet_nerve: f64,
    pub greet_cooldown_s: f64,
    pub rally_m: f64,
    pub rally_s: f64,
    pub alarm_aware: f64,
    pub defence_cooldown_s: f64,
    pub spray_m: f64,
    pub spray_nerve: f64,
    pub curl_damage_mult: f64,
    pub curl_recoil_hurt: f64,
    pub curl_recoil_nerve: f64,
    pub stand_nerve_mult: f64,
    pub stand_counter_nerve: f64,
    pub stand_counter_hurt: f64,
    pub ruler_bonus: f64,
    pub ruler_rally_mult: f64,
    pub ruler_nerve_mult: f64,
    pub warden_share: f64,
    pub succession_margin: i32,
    pub join_cred: i32,
    pub warden_cred: i32,
    pub ruler_cred: i32,
    pub cred_stash: i32,
    pub cred_quest: i32,
    pub cred_campaign_join: i32,
    pub cred_campaign_win: i32,
    pub quest_trust_gain: f64,
    pub exile_hours: f64,
    pub diplomacy_tick_s: f64,
    pub campaign_tick_s: f64,
    pub campaign_min_band: usize,
    pub campaign_max_band: usize,
    pub campaign_duration_s: f64,
    pub campaign_cooldown_s: f64,
    pub campaign_objective_m: f64,
    pub skirmish_strip_m: f64,
    pub skirmish_win_s: f64,
    pub ignore_trust: f64,
    pub greet_trust: f64,
    pub grudge_trust: f64,
    pub familiar_per_s: f64,
    pub greet_trust_gain: f64,
    pub gift_trust_gain: f64,
    pub grudge_trust_loss: f64,
    pub memory_decay_per_day: f64,
    pub max_memory: usize,
    pub warn_s: f64,
    pub warn_nerve_per_s: f64,
    pub warn_close_m: f64,
    pub danger_radius_m: f64,
    pub danger_merge_m: f64,
    pub max_dangers: usize,
    pub risk_weight_m: f64,
    pub rival_turf_penalty_m: f64,
    pub hungry_forage_at: f64,
    pub cross_border_smell_mult: f64,
    pub patrol_m: f64,
    pub concealed_dens: Vec<String>,
    pub max_chronicle: usize,
    pub animal_smell_scale: f64,
    pub animal_smell_rate: f64,
    pub track_step_m: f64,
    pub track_mins: f64,
    pub max_tracks: usize,
    pub names: Vec<String>,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/kingdom")
}

/// a remembered dangerous location for a kingdom (threat, trap, skirmish defeat, spray)
#[derive(Clone, Debug, Serialize)]
pub struct DangerSpot {
    pub p: Pt,
    pub radius: f64,
    pub until: f64,
    pub severity: f64,
}

/// a readable chronicle event describing meaningful kingdom or individual life
#[derive(Clone, Debug, Serialize)]
pub struct ChronicleEntry {
    pub utc: String,
    pub local: String,
    pub kind: &'static str,
    pub text: String,
    #[serde(skip)]
    pub t: f64,
}

/// runtime state for one kingdom of the game layer
#[derive(Clone, Debug, Default, Serialize)]
pub struct KingdomState {
    /// spatial danger spots this kingdom remembers and avoids until expiry
    #[serde(skip)]
    pub dangers: Vec<DangerSpot>,
    /// id of the kingdom's currently respected ruler (king/queen), if any
    pub ruler: Option<u32>,
    /// sim time (s) when a gathering at the seat was last chronicled
    #[serde(skip)]
    pub last_gather_at: Option<f64>,
    /// sim time (s) when a larder milestone was last chronicled
    #[serde(skip)]
    pub last_cache_note: Option<f64>,
    /// sim time (s) when this kingdom last launched an offensive campaign
    #[serde(skip)]
    pub last_campaign_at: Option<f64>,
    /// food portions cached at the kingdom's seat larder and kcal per portion
    pub stash: u32,
    pub stash_kcal: f64,
    pub skirmishes: u32,
    pub standoffs: u32,
    pub rallies: u32,
    pub raids: u32,
    pub gatherings: u32,
}

/// a portion of food lying on the ground (dropped or knocked loose)
#[derive(Clone, Debug, Serialize)]
pub struct DroppedFood {
    pub p: Pt,
    pub z: f64,
    pub kcal: f64,
    pub food: String,
    pub at: f64,
    pub owner: Option<usize>,
    /// agent id who dropped this morsel (peaceful drops build trust with whoever eats them)
    pub by: Option<u32>,
}

/// a fading paw-track trace left outdoors by a moving wild animal
#[derive(Clone, Debug, Serialize)]
pub struct TrackMark {
    pub p: Pt,
    pub yaw: f64,
    pub species: String,
    pub kingdom: Option<usize>,
    pub at: f64,
}

impl TrackMark {
    /// current freshness in 0..=1, fading linearly over `track_mins`
    pub fn strength(&self, now: f64) -> f64 {
        let life = def().track_mins * 60.0;
        if life <= 0.0 {
            return 0.0;
        }
        (1.0 - (now - self.at).max(0.0) / life).clamp(0.0, 1.0)
    }
}

/// naturalistic actor display label (never appends `(person)` to human descriptors)
pub fn actor_label(a: &Agent) -> String {
    if a.body.t.person {
        return if a.name.is_empty() { "a passerby".into() } else { a.name.clone() };
    }
    let kind = a.body.t.kind.replace('_', " ");
    if a.name.is_empty() {
        kind
    } else if a.name.eq_ignore_ascii_case("you") {
        a.name.clone()
    } else {
        format!("{} ({kind})", a.name)
    }
}

/// whether point `p` lies inside any polygon ring set (outer ring with optional holes)
pub fn in_rings(p: Pt, rings: &[Vec<Pt>]) -> bool {
    let Some(outer) = rings.first() else { return false };
    if !geom::inside(p, geom::open_ring_slice(outer)) {
        return false;
    }
    !rings.iter().skip(1).any(|hole| geom::inside(p, geom::open_ring_slice(hole)))
}

/// the kingdom whose base ward polygon contains `p`, if any
pub fn kingdom_at(layer: &GameLayer, p: Pt) -> Option<usize> {
    layer.kingdoms.iter().position(|k| in_rings(p, &k.rings))
}

/// nearest kingdom to `p` by seat/ring centre
pub fn nearest_kingdom(layer: &GameLayer, p: Pt) -> Option<usize> {
    (0..layer.kingdoms.len())
        .filter_map(|k| seat_of(layer, k).map(|s| (k, geom::dist(p, s))))
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .map(|(k, _)| k)
}

#[inline]
fn in_ward(sim: &Sim, k: usize, p: Pt) -> bool {
    sim.layer.kingdoms.get(k).is_some_and(|kg| {
        let bb = sim.kingdom_bb.get(k).copied().unwrap_or([f64::MIN, f64::MIN, f64::MAX, f64::MAX]);
        p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3] && in_rings(p, &kg.rings)
    })
}

/// the kingdom that currently controls `p`: base ward polygon adjusted by any border shifts won in
/// physical Border Skirmishes
pub fn controller_at(sim: &Sim, p: Pt) -> Option<usize> {
    let mut ctrl = (0..sim.layer.kingdoms.len()).find(|&k| in_ward(sim, k, p));
    for sh in &sim.border_shifts {
        if ctrl == Some(sh.loser) {
            let dx = p[0] - sh.center[0];
            let dy = p[1] - sh.center[1];
            if dx * dx + dy * dy <= sh.radius * sh.radius {
                ctrl = Some(sh.winner);
            }
        }
    }
    ctrl
}

/// current owner kingdom of den `d_idx` (reflecting any Border Skirmish den transfers)
pub fn den_owner(sim: &Sim, d_idx: usize) -> Option<usize> {
    sim.den_owners
        .get(d_idx)
        .copied()
        .flatten()
        .or_else(|| sim.layer.dens.get(d_idx).and_then(|d| kingdom_at(&sim.layer, d.p)))
}

/// whether kingdom `k` defends point `p` (currently controls `p`)
pub fn defends_at(sim: &Sim, k: usize, p: Pt) -> bool {
    controller_at(sim, p) == Some(k)
}

/// organic territorial strength of kingdom `k` from physical presence: living members, owned dens,
/// and stocked seat larder
fn standing(sim: &Sim, k: usize) -> i32 {
    let living = sim.agents.iter().filter(|a| a.den.is_some() && a.kingdom == Some(k) && a.vitals.health > 0.0).count() as i32;
    let dens = (0..sim.layer.dens.len()).filter(|&di| den_owner(sim, di) == Some(k)).count() as i32;
    let stash = sim.kingdoms.get(k).map_or(0, |s| s.stash as i32);
    living * 2 + dens + stash
}

/// 1-based rank of kingdom `k` by organic physical standing (descending, ties broken by index)
pub fn rank_of(sim: &Sim, k: usize) -> usize {
    if k >= sim.kingdoms.len() {
        return 1;
    }
    let my = standing(sim, k);
    1 + (0..sim.kingdoms.len())
        .filter(|&j| {
            j != k && {
                let sj = standing(sim, j);
                sj > my || (sj == my && j < k)
            }
        })
        .count()
}

#[inline]
fn is_pack_ally(me: &Agent, k: usize, o: &Agent, p2: f64) -> bool {
    o.present && !o.sheltered && o.vitals.health > 0.0 && o.body.indoor == me.body.indoor && o.kingdom == Some(k) && {
        let dx = me.body.p[0] - o.body.p[0];
        let dy = me.body.p[1] - o.body.p[1];
        dx * dx + dy * dy <= p2
    }
}

/// whether agent `i` is near its own kingdom's respected ruler (within `pack_m`)
pub fn ruler_nearby(sim: &Sim, i: usize) -> bool {
    let Some(k) = sim.agents[i].kingdom else { return false };
    let Some(rid) = sim.kingdoms.get(k).and_then(|s| s.ruler) else { return false };
    if sim.agents[i].id == rid {
        return true;
    }
    let Some(r) = sim.agents.get(rid as usize) else { return false };
    let me = &sim.agents[i];
    let p2 = def().pack_m * def().pack_m;
    r.present && !r.sheltered && r.vitals.health > 0.0 && r.body.indoor == me.body.indoor && {
        let dx = me.body.p[0] - r.body.p[0];
        let dy = me.body.p[1] - r.body.p[1];
        dx * dx + dy * dy <= p2
    }
}

/// the living respected ruler of kingdom `k`, if any
pub fn ruler_of(sim: &Sim, k: usize) -> Option<&Agent> {
    let rid = sim.kingdoms.get(k)?.ruler?;
    sim.agents.get(rid as usize).filter(|a| a.vitals.health > 0.0 && a.kingdom == Some(k))
}

/// deterministic naturalistic individual name for a wild animal (Watership Down tone)
pub fn wild_name(species: &str, idx: usize, seed: u64) -> String {
    let pool = &def().names;
    if pool.is_empty() {
        return format!("{species}-{idx}");
    }
    let shift = (seed.wrapping_mul(2654435761) as usize) % pool.len();
    let base = &pool[(idx + shift) % pool.len()];
    let cycle = idx / pool.len();
    match cycle {
        0 => base.clone(),
        1 => format!("Dark {base}"),
        2 => format!("Swift {base}"),
        3 => format!("Bright {base}"),
        _ => format!("{base} {}", cycle + 1),
    }
}

/// walkable dry-land points sampled along kingdom `k`'s ward perimeter, tagged with whether each
/// point faces another inhabited kingdom's frontier
pub fn border_samples(sim: &Sim, k: usize, body: &crate::body::Body) -> Vec<(bool, Pt)> {
    let Some(raw) = sim.kingdom_borders.get(k) else { return vec![] };
    let Some(nav) = sim.nav.as_ref() else { return vec![] };
    let mut out = Vec::with_capacity(raw.len());
    for &v in raw {
        let Some(sp) = nav.snap(body, v) else { continue };
        if sim.solids.in_water(sp) {
            continue;
        }
        let faces_rival = (0..sim.layer.kingdoms.len()).any(|ok| {
            ok != k
                && sim.layer.kingdoms[ok].members > 0
                && sim.kingdom_bb.get(ok).is_some_and(|bb| {
                    sp[0] >= bb[0] - 12.0 && sp[0] <= bb[2] + 12.0 && sp[1] >= bb[1] - 12.0 && sp[1] <= bb[3] + 12.0
                })
        });
        out.push((faces_rival, sp));
    }
    out
}

/// format local solar hour (0..24) cleanly as HH:MM
fn local_hhmm(hour: f64) -> String {
    let mins = (hour.rem_euclid(24.0) * 60.0).floor() as u32 % (24 * 60);
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

/// record a readable chronicle event (bounded, deduplicating repetitive border/standoff chatter)
/// and mirror it into the watch journal
pub fn chronicle(sim: &mut Sim, kind: &'static str, text: String) {
    let max = def().max_chronicle;
    let now = sim.now();
    let involves_player = sim.player.is_some_and(|p| {
        let name = &sim.agents[p].name;
        !name.is_empty() && text.contains(name.as_str())
    });
    let quiet_s = match kind {
        "standoff" if !involves_player => 120.0,
        "skirmish" if !involves_player => 90.0,
        "grudge" if !involves_player => 180.0,
        "border" if !involves_player => 240.0,
        "traffic" if !involves_player => 180.0,
        _ => 0.0,
    };
    let suppressed = quiet_s > 0.0
        && sim
            .chronicle
            .iter()
            .rev()
            .take_while(|e| now - e.t <= quiet_s)
            .any(|e| e.kind == kind);
    if max > 0 && !suppressed {
        let entry = ChronicleEntry { utc: sim.clock.utc(), local: local_hhmm(sim.clock.hour()), kind, text: text.clone(), t: now };
        sim.chronicle.push(entry);
        if sim.chronicle.len() > max {
            let excess = sim.chronicle.len() - max;
            sim.chronicle.drain(..excess);
        }
    }
    sim.note(text);
}

/// whether agent `i` is standing at one of its concealed dens (where sleepers tuck out of sight)
pub fn at_concealed_den(sim: &Sim, i: usize) -> bool {
    let a = &sim.agents[i];
    let p = a.body.p;
    let r2 = def().stash_reach_m * def().stash_reach_m;
    let concealed = &def().concealed_dens;
    a.dens
        .iter()
        .copied()
        .chain(a.den)
        .filter_map(|d| sim.layer.dens.get(d).map(|dn| (d, dn)))
        .any(|(d, dn)| {
            let spot = sim.den_spot(d).unwrap_or(dn.p);
            let dx = spot[0] - p[0];
            let dy = spot[1] - p[1];
            dx * dx + dy * dy <= r2 && concealed.iter().any(|k| k == &dn.kind)
        })
}

/// whether agent `i` is currently resting asleep (at its den during off-hours)
pub fn is_asleep(sim: &Sim, i: usize) -> bool {
    let a = &sim.agents[i];
    a.sheltered || (a.mind.activity().is_some_and(|act| act.name == "sleep") && a.mind.walker.is_none())
}

fn pack_allies_with(sim: &Sim, i: usize, idx: Option<&crate::mind::perceive::AgentIndex>) -> usize {
    let Some(k) = sim.agents[i].kingdom else { return 0 };
    let d = def();
    let me = &sim.agents[i];
    let p2 = d.pack_m * d.pack_m;
    match idx {
        Some(idx) => {
            let mut allies = 0usize;
            idx.for_each_within(me.body.p, d.pack_m, me.body.indoor, |j| {
                if j != i && allies < d.pack_max && is_pack_ally(me, k, &sim.agents[j], p2) {
                    allies += 1;
                }
            });
            allies
        }
        None => sim.agents.iter().enumerate().filter(|(j, o)| *j != i && is_pack_ally(me, k, o, p2)).count().min(d.pack_max),
    }
}

/// nearby same-kingdom kin within `pack_m` (capped at `pack_max`)
pub fn pack_allies(sim: &Sim, i: usize) -> usize {
    pack_allies_with(sim, i, None)
}

/// whether agent `i` currently stands on turf controlled by its own kingdom
pub fn on_friendly_turf(sim: &Sim, i: usize) -> bool {
    sim.agents[i].kingdom.is_some_and(|k| controller_at(sim, sim.agents[i].body.p) == Some(k))
}

fn effective_mass_with(sim: &Sim, i: usize, idx: Option<&crate::mind::perceive::AgentIndex>) -> f64 {
    let d = def();
    let pack = 1.0 + d.pack_bonus * pack_allies_with(sim, i, idx) as f64;
    let turf = if on_friendly_turf(sim, i) { 1.0 + d.turf_bonus } else { 1.0 };
    let ruler = if ruler_nearby(sim, i) { 1.0 + d.ruler_bonus } else { 1.0 };
    sim.agents[i].body.t.mass * pack * turf * ruler
}

/// unified effective combat/territorial mass: body mass scaled by pack courage and home-turf edge
pub fn effective_mass(sim: &Sim, i: usize) -> f64 {
    effective_mass_with(sim, i, None)
}

/// effective combat/territorial mass using the spatial `AgentIndex`
pub(crate) fn effective_mass_indexed(sim: &Sim, i: usize, idx: &crate::mind::perceive::AgentIndex) -> f64 {
    effective_mass_with(sim, i, Some(idx))
}

/// a kingdom's display name
pub fn name_of(layer: &GameLayer, k: usize) -> &str {
    layer.kingdoms.get(k).map_or("wild", |x| x.name.as_str())
}

/// the seat point of kingdom `k`: its designated seat den, else a nursery/sett inside it,
/// else the den inside it nearest its ring centre, else its ring centre
pub fn seat_of(layer: &GameLayer, k: usize) -> Option<Pt> {
    let kg = layer.kingdoms.get(k)?;
    if let Some(d) = kg.seat.and_then(|i| layer.dens.get(i)) {
        return Some(d.p);
    }
    let ring = geom::open_ring_slice(kg.rings.first()?);
    let n = ring.len().max(1) as f64;
    let centre = ring.iter().fold([0.0, 0.0], |s, p| geom::add(s, geom::mul(*p, 1.0 / n)));
    let best_den = layer
        .dens
        .iter()
        .filter(|d| in_rings(d.p, &kg.rings))
        .min_by(|a, b| {
            let pa = u8::from(!(a.kind == "sett" || a.nursery));
            let pb = u8::from(!(b.kind == "sett" || b.nursery));
            pa.cmp(&pb).then(geom::dist(a.p, centre).total_cmp(&geom::dist(b.p, centre)))
        });
    Some(best_den.map_or(centre, |d| d.p))
}

/// prune spoiled dropped food, faded paw tracks, and expired danger spots
pub fn prune(sim: &mut Sim) {
    let now = sim.now();
    let d = def();
    let drop_life = d.drop_hours * Clock::hour_secs();
    let track_life = d.track_mins * 60.0;
    sim.drops.retain(|dr| now - dr.at < drop_life);
    sim.tracks.retain(|tr| now - tr.at < track_life);
    for st in &mut sim.kingdoms {
        st.dangers.retain(|sp| sp.until > now);
    }
}

/// record a fading outdoor paw track once wild agent `i` has moved `track_step_m` from its last print
pub fn record_track(sim: &mut Sim, i: usize) {
    let d = def();
    if d.max_tracks == 0 {
        return;
    }
    let a = &sim.agents[i];
    if !a.role.is_empty() || a.body.t.person || a.body.indoor.is_some() || a.body.mode != crate::body::Mode::Ground || a.body.on.is_some() {
        return;
    }
    let p = a.body.p;
    if let Some(prev) = a.last_track {
        let dx = p[0] - prev[0];
        let dy = p[1] - prev[1];
        if dx * dx + dy * dy < d.track_step_m * d.track_step_m {
            return;
        }
    }
    let now = sim.now();
    let yaw = a.body.yaw;
    let species = a.body.t.kind.clone();
    let kingdom = a.kingdom;
    sim.agents[i].last_track = Some(p);
    sim.tracks.push(TrackMark { p, yaw, species, kingdom, at: now });
    if sim.tracks.len() > d.max_tracks {
        let excess = sim.tracks.len() - d.max_tracks;
        sim.tracks.drain(..excess);
    }
}

/// emit a vocal kin rally or alarm call (shared by player `Command::Vocal` and autonomous defenders);
/// returns true when emitted. When `force` is false, respects `call_cooldown_s`.
pub fn call_kin(sim: &mut Sim, i: usize, explicit_threat: Option<u32>, force: bool) -> bool {
    let d = def();
    let now = sim.now();
    if !force && now < sim.agents[i].next_call {
        return false;
    }
    if !force {
        if let Some(k) = sim.agents[i].kingdom {
            let p = sim.agents[i].body.p;
            let r2 = d.rally_m * d.rally_m;
            if sim.noises.iter().any(|n| {
                n.kind == NoiseKind::Call
                    && n.kingdom == Some(k)
                    && now - n.t <= 20.0
                    && (n.p[0] - p[0]).powi(2) + (n.p[1] - p[1]).powi(2) <= r2
            }) {
                return false;
            }
        }
    }
    let s = &crate::senses::def().sound;
    let a = &sim.agents[i];
    let base_db = s.vocal.get(&a.body.t.kind).copied().unwrap_or(s.vocal["default"]);
    let db = if a.rank == Rank::Ruler { base_db + 3.0 } else { base_db };
    let near_hostile = explicit_threat.or_else(|| {
        sim.agents
            .iter()
            .find(|o| {
                o.present
                    && !o.sheltered
                    && o.id != a.id
                    && o.body.indoor == a.body.indoor
                    && !(a.kingdom.is_some() && o.kingdom == a.kingdom)
                    && (o.mind.react.as_ref().is_some_and(|r| r.at == a.id) || (o.kingdom.is_some() && geom::dist(o.body.p, a.body.p) <= d.pack_m))
            })
            .map(|o| o.id)
    });
    let (kind, threat, you_verb, third_verb) = match a.mind.threat {
        Some(t) => (NoiseKind::Alarm, Some(t), "sound an alarm", "sounds an alarm"),
        None => (NoiseKind::Call, near_hostile, "call out", "calls out"),
    };
    let cue = crate::world::vocal_cue(&a.body.t.kind);
    let n = Noise::new(a.body.p, a.body.indoor, db, now, a.id, kind, a.kingdom, threat, cue);
    let name = a.name.clone();
    let k_opt = a.kingdom;
    let is_ruler = a.rank == Rank::Ruler;
    let my_p = a.body.p;
    let my_id = a.id;
    let my_indoor = a.body.indoor;
    sim.agents[i].next_call = now + d.call_cooldown_s;
    sim.noises.push_back(n);
    let phr = crate::act::actor_verb(&name, you_verb, third_verb);
    if Some(i) == sim.player {
        let lim = d.rally_m * if is_ruler { d.ruler_rally_mult } else { 1.0 };
        let kin_in_earshot = k_opt.map_or(0, |k| {
            sim.agents
                .iter()
                .enumerate()
                .filter(|&(j, o)| {
                    j != i
                        && o.present
                        && !o.sheltered
                        && !is_asleep(sim, j)
                        && o.vitals.health > 0.0
                        && o.id != my_id
                        && o.body.indoor == my_indoor
                        && o.kingdom == Some(k)
                        && geom::dist(o.body.p, my_p) <= lim
                })
                .count()
        });
        if kin_in_earshot > 0 {
            sim.note(format!("{phr} ({kin_in_earshot} kin in earshot)"));
        } else {
            sim.note(phr);
        }
    } else {
        sim.note(phr);
    }
    true
}

/// record a spatial danger spot for kingdom `k` (merging nearby spots to stay compact)
pub fn record_danger(sim: &mut Sim, k: usize, p: Pt, until: f64, severity: f64) {
    let d = def();
    let now = sim.now();
    let Some(st) = sim.kingdoms.get_mut(k) else { return };
    st.dangers.retain(|sp| sp.until > now);
    if let Some(existing) = st.dangers.iter_mut().find(|sp| geom::dist(sp.p, p) <= d.danger_merge_m) {
        existing.p = geom::lerp(existing.p, p, 0.5);
        existing.until = existing.until.max(until);
        existing.severity = (existing.severity + severity * 0.5).min(2.5);
        return;
    }
    st.dangers.push(DangerSpot { p, radius: d.danger_radius_m, until, severity: severity.clamp(0.2, 2.5) });
    if st.dangers.len() > d.max_dangers {
        if let Some((idx, _)) = st.dangers.iter().enumerate().min_by(|a, b| a.1.until.total_cmp(&b.1.until)) {
            st.dangers.remove(idx);
        }
    }
}

/// elementary risk assessment of point `p` for agent `i`: combines remembered kingdom danger spots
/// with live threats (people, scary pets, predators, stronger unfriendly rivals) currently near `p`
pub fn spot_risk(sim: &Sim, i: usize, p: Pt) -> f64 {
    let a = &sim.agents[i];
    let d = def();
    let th = &crate::mind::def().threat;
    let now = sim.now();
    let mut risk = 0.0;
    if let Some(st) = a.kingdom.and_then(|k| sim.kingdoms.get(k)) {
        for sp in &st.dangers {
            if sp.until <= now {
                continue;
            }
            let dist = geom::dist(sp.p, p);
            if dist < sp.radius {
                risk += sp.severity * (1.0 - dist / sp.radius);
            }
        }
    }
    let mut my_eff: Option<f64> = None;
    for (&oid, &aware) in &a.mind.aware {
        if aware < 0.5 {
            continue;
        }
        let j = oid as usize;
        if j == i {
            continue;
        }
        let Some(o) = sim.agents.get(j) else { continue };
        if !o.present || o.sheltered || o.vitals.health <= 0.0 || o.body.indoor != a.body.indoor {
            continue;
        }
        let dist = geom::dist(o.body.p, p);
        let person = o.body.t.person;
        let pet = o.role == "dog" || o.role == "cat";
        let same_k = a.kingdom.is_some() && a.kingdom == o.kingdom;
        if person && dist <= a.body.t.flight + 4.0 {
            risk += 1.2 * (1.0 - dist / (a.body.t.flight + 4.0));
        } else if pet && dist <= th.pet_m {
            let eff = *my_eff.get_or_insert_with(|| effective_mass(sim, i));
            if eff < o.body.t.mass * d.bold_mass_ratio {
                risk += 1.4 * (1.0 - dist / th.pet_m);
            }
        } else if !same_k && o.kingdom.is_some() && dist <= d.predator_m {
            let att = attitude(sim, i, o.id);
            if matches!(att, Attitude::Grudge | Attitude::Warning) {
                let eff = *my_eff.get_or_insert_with(|| effective_mass(sim, i));
                if effective_mass(sim, j) > eff * 1.05 {
                    risk += 0.9 * (1.0 - dist / d.predator_m);
                }
            }
        }
    }
    risk
}

/// alert awake defenders of kingdom `rk` within range of `p` about `challenger`
pub fn alert_defenders(sim: &mut Sim, rk: usize, challenger_idx: usize, p: Pt, max_dist: Option<f64>, rally: bool) {
    let d = def();
    let challenger_id = sim.agents[challenger_idx].id;
    let mut caller: Option<(usize, f64)> = None;
    for j in 0..sim.agents.len() {
        if j == challenger_idx || !sim.agents[j].present || is_asleep(sim, j) || sim.agents[j].vitals.health <= 0.0 || sim.agents[j].kingdom != Some(rk) {
            continue;
        }
        let dist = geom::dist(sim.agents[j].body.p, p);
        let lim = max_dist.unwrap_or_else(|| sim.agents[j].body.t.smell.max(d.rally_m * 0.5));
        if dist <= lim {
            let entry = sim.agents[j].mind.aware.entry(challenger_id).or_insert(0.0);
            *entry = entry.max(d.alarm_aware);
            if rally && caller.is_none_or(|(_, bd)| dist < bd) {
                caller = Some((j, dist));
            }
        }
    }
    if let Some((defender, _)) = caller {
        call_kin(sim, defender, Some(challenger_id), false);
    }
}

/// whether agent `i` is within reach of kingdom `k`'s physical seat (where the shared larder lives)
pub fn at_kingdom_seat(sim: &Sim, i: usize, k: usize) -> bool {
    let Some(s) = sim.kingdom_seat(k) else { return false };
    let reach = def().stash_reach_m;
    let p = sim.agents[i].body.p;
    let dx = p[0] - s[0];
    let dy = p[1] - s[1];
    dx * dx + dy * dy <= reach * reach
}

/// nearest kingdom whose physical seat agent `i` is currently standing at
pub fn seat_near(sim: &Sim, i: usize) -> Option<usize> {
    let p = sim.agents[i].body.p;
    let r2 = def().stash_reach_m * def().stash_reach_m;
    (0..sim.kingdoms.len())
        .filter_map(|k| {
            let s = sim.kingdom_seat(k)?;
            let dx = p[0] - s[0];
            let dy = p[1] - s[1];
            let d2 = dx * dx + dy * dy;
            (d2 <= r2).then_some((k, d2))
        })
        .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)))
        .map(|(k, _)| k)
}

/// whether kingdom `k` will accept a food stash from agent `i` (own member, or non-exiled Independent / Peace visitor)
pub fn can_stash_at(sim: &Sim, i: usize, k: usize) -> bool {
    if k >= sim.kingdoms.len() || sim.kingdoms[k].stash >= def().max_stash {
        return false;
    }
    if Some(i) == sim.player && is_exiled(sim, k) {
        return false;
    }
    match sim.agents[i].kingdom {
        Some(my_k) if my_k == k => true,
        Some(my_k) => diplomacy::get(sim, my_k, k) == Diplomacy::Peace,
        None => true,
    }
}

/// whether agent `i` is within reach of its kingdom's seat or one of its own dens
pub fn at_friendly_den(sim: &Sim, i: usize) -> bool {
    let a = &sim.agents[i];
    if a.kingdom.is_some_and(|k| at_kingdom_seat(sim, i, k)) {
        return true;
    }
    let reach = def().stash_reach_m;
    let r2 = reach * reach;
    let p = a.body.p;
    a.dens.iter().filter_map(|&d| sim.den_spot(d)).any(|spot| {
        let dx = p[0] - spot[0];
        let dy = p[1] - spot[1];
        dx * dx + dy * dy <= r2
    })
}

/// stash one portion of agent `i`'s carried food into a tolerant kingdom's physical seat larder
pub fn stash_food(sim: &mut Sim, i: usize) -> bool {
    let d = def();
    if sim.agents[i].cargo == 0 {
        return false;
    }
    let target_k = sim.agents[i]
        .kingdom
        .filter(|&k| at_kingdom_seat(sim, i, k) && can_stash_at(sim, i, k))
        .or_else(|| seat_near(sim, i).filter(|&k| can_stash_at(sim, i, k)));
    let Some(k) = target_k else { return false };

    let now = sim.now();
    let kcal = sim.agents[i].cargo_kcal;
    sim.agents[i].cargo -= 1;
    let st = &mut sim.kingdoms[k];
    let prev = st.stash as f64;
    st.stash += 1;
    st.stash_kcal = (st.stash_kcal * prev + kcal) / st.stash as f64;
    let total = st.stash;
    let fresh_note = st.last_cache_note.is_none_or(|t| now - t >= 600.0);
    let kname = name_of(&sim.layer, k).to_string();
    let aname = sim.agents[i].name.clone();
    let aid = sim.agents[i].id;
    let my_p = sim.agents[i].body.p;

    if Some(i) == sim.player {
        award_cred(sim, k, d.cred_stash);
        if let Some(rid) = sim.kingdoms[k].ruler {
            adjust_trust(sim, rid as usize, aid, d.gift_trust_gain);
        }
        // nearby members of `k` appreciate the larder contribution
        let r2 = d.pack_m * d.pack_m;
        let witnesses: Vec<usize> = (0..sim.agents.len())
            .filter(|&j| {
                j != i
                    && sim.agents[j].kingdom == Some(k)
                    && sim.agents[j].present
                    && !sim.agents[j].sheltered
                    && {
                        let dx = sim.agents[j].body.p[0] - my_p[0];
                        let dy = sim.agents[j].body.p[1] - my_p[1];
                        dx * dx + dy * dy <= r2
                    }
            })
            .collect();
        for j in witnesses {
            adjust_trust(sim, j, aid, d.gift_trust_gain * 0.5);
        }
        quest::on_larder_stashed(sim, i, k);
    } else {
        award_prestige(sim, i, 1);
    }
    campaign::on_raid_delivered(sim, i, k);

    let msg = format!("{} food in {kname}'s larder ({total})", crate::act::actor_verb(&aname, "stash", "stashes"));
    if Some(i) == sim.player || (fresh_note && matches!(total, 3 | 8 | 16)) {
        sim.kingdoms[k].last_cache_note = Some(now);
        chronicle(sim, "cache", msg);
    } else {
        sim.note(msg);
    }
    true
}

/// eat one portion from kingdom `k`'s physical seat larder when at the seat (members only)
pub fn eat_from_stash(sim: &mut Sim, i: usize) -> bool {
    let now = sim.now();
    let Some(k) = sim.agents[i].kingdom else { return false };
    if k >= sim.kingdoms.len() || sim.kingdoms[k].stash == 0 || now < sim.agents[i].next_eat || !at_kingdom_seat(sim, i, k) {
        return false;
    }
    let kcal = sim.kingdoms[k].stash_kcal;
    sim.kingdoms[k].stash -= 1;
    let t = sim.agents[i].body.t.clone();
    sim.agents[i].vitals.eat(&t, kcal);
    sim.agents[i].next_eat = now + crate::act::def().eat_cooldown_s;
    let kname = name_of(&sim.layer, k).to_string();
    let aname = sim.agents[i].name.clone();
    sim.note(format!("{} from {kname}'s larder", crate::act::actor_verb(&aname, "eat", "eats")));
    true
}

/// a rival kingdom whose stocked seat larder agent `i` can currently reach to raid (allowed when
/// Independent, or when diplomacy is `Tense` or `War`)
pub fn rival_stash_near(sim: &Sim, i: usize) -> Option<usize> {
    let a = &sim.agents[i];
    let r2 = def().stash_reach_m * def().stash_reach_m;
    let p = a.body.p;
    (0..sim.kingdoms.len())
        .filter(|&k| {
            Some(k) != a.kingdom
                && sim.kingdoms[k].stash > 0
                && a.kingdom.is_none_or(|my_k| diplomacy::get(sim, my_k, k).allows_raid())
        })
        .filter_map(|k| {
            let s = sim.kingdom_seat(k)?;
            let dx = p[0] - s[0];
            let dy = p[1] - s[1];
            let d2 = dx * dx + dy * dy;
            (d2 <= r2).then_some((k, d2))
        })
        .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)))
        .map(|(k, _)| k)
}

/// best reachable, risk-evaluated `Tense`/`War` rival kingdom seat with a stocked food larder
pub fn find_rival_stash(sim: &mut Sim, i: usize) -> Option<Pt> {
    let mut nav = sim.nav.take();
    let res = {
        let a = &sim.agents[i];
        let Some(my_k) = a.kingdom else {
            sim.nav = nav;
            return None;
        };
        let p = a.body.p;
        let d = def();
        let max_m = d.patrol_m * 1.5;
        let mut best: Option<(f64, Pt)> = None;
        for k in 0..sim.kingdoms.len() {
            if k == my_k || sim.kingdoms[k].stash == 0 || !diplomacy::get(sim, my_k, k).allows_raid() {
                continue;
            }
            let Some(s) = sim.kingdom_seat(k) else { continue };
            let dist = geom::dist(p, s);
            if dist > max_m {
                continue;
            }
            if !nav.as_mut().is_none_or(|n| n.can_reach(&a.body, p, s)) {
                continue;
            }
            let risk = spot_risk(sim, i, s);
            if risk >= 1.0 {
                continue;
            }
            let sc = dist + risk * d.risk_weight_m;
            if best.as_ref().is_none_or(|(b, _)| sc < *b) {
                best = Some((sc, s));
            }
        }
        best.map(|(_, s)| s)
    };
    sim.nav = nav;
    res
}

/// raid one portion from rival kingdom `rival`'s seat larder (into cargo or eaten directly),
/// making noise, alerting defenders, and triggering automatic Defence if part of a Raid
pub fn raid_stash(sim: &mut Sim, i: usize, rival: usize, carry: bool) -> bool {
    let d = def();
    let now = sim.now();
    if rival >= sim.kingdoms.len() || sim.kingdoms[rival].stash == 0 || sim.agents[i].kingdom == Some(rival) {
        return false;
    }
    if let Some(my_k) = sim.agents[i].kingdom {
        if !diplomacy::get(sim, my_k, rival).allows_raid() {
            return false;
        }
    }
    let Some(seat) = sim.kingdom_seat(rival) else { return false };
    if geom::dist(sim.agents[i].body.p, seat) > d.stash_reach_m {
        return false;
    }
    if carry {
        let most = crate::act::def().cargo.get(&sim.agents[i].body.t.kind).copied().unwrap_or(crate::act::def().cargo["default"]);
        if sim.agents[i].cargo >= most {
            return false;
        }
        let kcal = sim.kingdoms[rival].stash_kcal;
        sim.kingdoms[rival].stash -= 1;
        sim.agents[i].cargo += 1;
        sim.agents[i].cargo_kcal = kcal;
    } else {
        if now < sim.agents[i].next_eat {
            return false;
        }
        let kcal = sim.kingdoms[rival].stash_kcal;
        sim.kingdoms[rival].stash -= 1;
        let t = sim.agents[i].body.t.clone();
        sim.agents[i].vitals.eat(&t, kcal);
        sim.agents[i].next_eat = now + crate::act::def().eat_cooldown_s;
    }
    let my_k = sim.agents[i].kingdom;
    if let Some(k) = my_k.filter(|&k| k < sim.kingdoms.len()) {
        sim.kingdoms[k].raids += 1;
    }
    let raider_id = sim.agents[i].id;
    let p = sim.agents[i].body.p;
    sim.noises.push_back(Noise::new(
        p,
        sim.agents[i].body.indoor,
        crate::senses::def().sound.rummage,
        now,
        raider_id,
        NoiseKind::Action,
        my_k,
        None,
        "rummage",
    ));
    alert_defenders(sim, rival, i, p, None, true);
    campaign::on_raid_loot(sim, i, rival);
    award_prestige(sim, i, 2);
    let aname = sim.agents[i].name.clone();
    let rname = name_of(&sim.layer, rival).to_string();
    let rv = crate::act::actor_verb(&aname, "raid", "raids");
    match my_k {
        Some(k) => {
            let my_name = name_of(&sim.layer, k).to_string();
            chronicle(sim, "raid", format!("{rv} {rname}'s larder for {my_name}"));
        }
        None => chronicle(sim, "raid", format!("{rv} {rname}'s larder")),
    }
    true
}

/// drop one carried food portion from agent `i` onto the ground (knocked loose or dropped)
pub fn drop_food(sim: &mut Sim, i: usize, reason: &str) -> bool {
    if sim.agents[i].cargo == 0 {
        return false;
    }
    prune(sim);
    let d = def();
    sim.agents[i].cargo -= 1;
    let kcal = sim.agents[i].cargo_kcal;
    let p = sim.agents[i].body.p;
    let z = sim.agents[i].body.z;
    let now = sim.now();
    let food = sim.agents[i].body.t.diet.first().cloned().unwrap_or_else(|| "scraps".into());
    let owner = sim.agents[i].kingdom;
    let by = (reason == "dropped").then_some(sim.agents[i].id);
    sim.drops.push(DroppedFood { p, z, kcal, food, at: now, owner, by });
    if sim.drops.len() > d.max_drops {
        let excess = sim.drops.len() - d.max_drops;
        sim.drops.drain(..excess);
    }
    let aname = sim.agents[i].name.clone();
    let drop_msg = if reason == "dropped" {
        crate::act::actor_verb(&aname, "drop a morsel of food", "drops a morsel of food")
    } else {
        format!("{} food ({reason})", crate::act::actor_verb(&aname, "drop", "drops"))
    };
    sim.note(drop_msg);
    true
}

/// force `victim` to break off and retreat to its home or den, recording a territorial skirmish
pub fn retreat_from(sim: &mut Sim, victim: usize, attacker: usize) {
    let attacker_id = sim.agents[attacker].id;
    let now = sim.now();
    let retreat = sim.agents[victim]
        .home
        .map(|h| sim.layer.homes[h].door)
        .or_else(|| {
            sim.agents[victim]
                .dens
                .iter()
                .filter_map(|&d| sim.den_spot(d))
                .min_by(|a, b| geom::dist(sim.agents[victim].body.p, *a).total_cmp(&geom::dist(sim.agents[victim].body.p, *b)))
        })
        .or_else(|| sim.agents[victim].den.and_then(|d| sim.den_spot(d)))
        .unwrap_or(sim.agents[victim].base);
    let o = &mut sim.agents[victim];
    let victim_p = o.body.p;
    let victim_k = o.kingdom;
    o.mind.react = None;
    o.mind.chase = None;
    o.mind.act = None;
    o.mind.walker = Some(Walker::new(retreat, Gait::Run));
    o.mind.nerve = 1.0;
    if o.role.is_empty() && !o.body.t.person {
        o.mind.threat = Some(attacker_id);
        o.mind.hide_until = now + crate::mind::def().threat.hide_s;
    }
    if let Some(vk) = victim_k {
        let until = now + crate::mind::def().threat.shun_h * Clock::hour_secs();
        record_danger(sim, vk, victim_p, until, 1.0);
    }
    adjust_trust(sim, victim, attacker_id, -def().grudge_trust_loss);
    record_skirmish(sim, attacker, victim);
    quest::on_trespasser_driven_off(sim, attacker, victim_p);
}

/// trigger body `i`'s signature species defence (`spray`, `play_dead`, `curl`); returns true if
/// triggered. Kept intact as a core species-identity mechanic!
pub fn trigger_defence(sim: &mut Sim, i: usize) -> bool {
    let d = def();
    let now = sim.now();
    if now < sim.agents[i].next_defence {
        return false;
    }
    let defence = sim.agents[i].body.t.defence.clone();
    let me_id = sim.agents[i].id;
    let me_p = sim.agents[i].body.p;
    let me_indoor = sim.agents[i].body.indoor;
    let my_k = sim.agents[i].kingdom;
    let name = sim.agents[i].name.clone();
    match defence.as_str() {
        "spray" => {
            sim.agents[i].next_defence = now + d.defence_cooldown_s;
            let db = crate::senses::def().sound.vocal.get(&sim.agents[i].body.t.kind).copied().unwrap_or(crate::senses::def().sound.vocal["default"]);
            sim.noises.push_back(Noise::new(me_p, me_indoor, db, now, me_id, NoiseKind::Action, my_k, None, "spray"));
            let victims: Vec<usize> = (0..sim.agents.len())
                .filter(|&j| {
                    j != i
                        && sim.agents[j].present
                        && sim.agents[j].body.indoor == me_indoor
                        && !(my_k.is_some() && sim.agents[j].kingdom == my_k)
                        && geom::dist(sim.agents[j].body.p, me_p) <= d.spray_m
                })
                .collect();
            for j in victims {
                sim.agents[j].mind.aware.remove(&me_id);
                sim.agents[j].mind.nerve -= d.spray_nerve;
                if sim.agents[j].mind.nerve < 0.0 || sim.agents[j].mind.react.as_ref().is_some_and(|r| r.at == me_id) {
                    retreat_from(sim, j, i);
                }
            }
            sim.agents[i].mind.threat = None;
            chronicle(sim, "defence", format!("{name} sprays musk, driving off nearby threats"));
            true
        }
        "play_dead" => {
            sim.agents[i].mind.defence_until = now + crate::mind::def().threat.defence_s;
            sim.agents[i].next_defence = now + d.defence_cooldown_s;
            for j in 0..sim.agents.len() {
                if j != i && sim.agents[j].mind.react.as_ref().is_some_and(|r| r.at == me_id) {
                    sim.agents[j].mind.react = None;
                    sim.agents[j].mind.chase = None;
                    sim.agents[j].mind.aware.remove(&me_id);
                }
            }
            sim.note(format!("{name} plays dead"));
            true
        }
        "curl" => {
            sim.agents[i].mind.defence_until = now + crate::mind::def().threat.defence_s;
            sim.agents[i].next_defence = now + d.defence_cooldown_s;
            sim.note(format!("{name} curls into a spiny ball"));
            true
        }
        _ => false,
    }
}

/// resolve `defender`'s species defence against a melee contact by `attacker`; returns the damage
/// multiplier (0.0 cancels the strike) and nerve loss multiplier
pub fn resolve_defence_on_hit(sim: &mut Sim, attacker: usize, defender: usize) -> (f64, f64) {
    let d = def();
    let now = sim.now();
    let defence = sim.agents[defender].body.t.defence.clone();
    let active = now < sim.agents[defender].mind.defence_until;
    match defence.as_str() {
        "play_dead" if active => {
            let def_id = sim.agents[defender].id;
            sim.agents[attacker].mind.react = None;
            sim.agents[attacker].mind.chase = None;
            sim.agents[attacker].mind.aware.remove(&def_id);
            (0.0, 0.0)
        }
        "spray" if now >= sim.agents[defender].next_defence => {
            trigger_defence(sim, defender);
            (0.0, 0.0)
        }
        "curl" if active => {
            sim.agents[attacker].vitals.hurt(d.curl_recoil_hurt);
            sim.agents[attacker].mind.nerve -= d.curl_recoil_nerve;
            let (aname, dname) = (sim.agents[attacker].name.clone(), sim.agents[defender].name.clone());
            sim.note(format!("{aname} recoils from {dname}'s spines"));
            if sim.agents[attacker].mind.nerve < 0.0 {
                retreat_from(sim, attacker, defender);
            }
            (d.curl_damage_mult, d.curl_damage_mult)
        }
        "stand" => {
            sim.agents[attacker].vitals.hurt(d.stand_counter_hurt);
            sim.agents[attacker].mind.nerve -= d.stand_counter_nerve;
            if sim.agents[attacker].mind.nerve < 0.0 {
                retreat_from(sim, attacker, defender);
            }
            (1.0, d.stand_nerve_mult)
        }
        _ => (1.0, 1.0),
    }
}

/// record a territorial skirmish victory by `winner` over `loser`
pub fn record_skirmish(sim: &mut Sim, winner: usize, loser: usize) {
    let (wk, lk) = (sim.agents[winner].kingdom, sim.agents[loser].kingdom);
    if let (Some(w), Some(l)) = (wk, lk) {
        if w != l {
            if let Some(ws) = sim.kingdoms.get_mut(w) {
                ws.skirmishes += 1;
            }
            award_prestige(sim, winner, 2);
            award_prestige(sim, loser, -2);
        }
    }
}

/// greeting between two individuals (same-kingdom kin or friendly neighbors): restores nerve,
/// builds mutual trust, and shares active threats between kin
pub fn greet_kin(sim: &mut Sim, a: usize, b: usize) {
    let d = def();
    let now = sim.now();
    for idx in [a, b] {
        sim.agents[idx].mind.nerve = (sim.agents[idx].mind.nerve + d.greet_nerve).min(1.0);
        sim.agents[idx].mind.greet_until = now + d.greet_cooldown_s;
    }
    let (ida, idb) = (sim.agents[a].id, sim.agents[b].id);
    adjust_trust(sim, a, idb, d.greet_trust_gain);
    adjust_trust(sim, b, ida, d.greet_trust_gain);
    let same_k = sim.agents[a].kingdom.is_some() && sim.agents[a].kingdom == sim.agents[b].kingdom;
    if same_k {
        let (ta, tb) = (sim.agents[a].mind.threat, sim.agents[b].mind.threat);
        if let Some(t) = ta.filter(|&t| t != idb) {
            let entry = sim.agents[b].mind.aware.entry(t).or_insert(0.0);
            *entry = entry.max(d.alarm_aware);
        }
        if let Some(t) = tb.filter(|&t| t != ida) {
            let entry = sim.agents[a].mind.aware.entry(t).or_insert(0.0);
            *entry = entry.max(d.alarm_aware);
        }
    }
}

/// species-grounded unspoken body-language impression of `observer` reacting to `subject`
pub fn impression(sim: &Sim, observer: usize, subject: usize) -> String {
    let o = &sim.agents[observer];
    let sub = &sim.agents[subject];
    let who = actor_label(o);
    let same_k = sub.kingdom.is_some() && sub.kingdom == o.kingdom;
    let att_tag = if o.role.is_empty() && !o.body.t.person && !same_k {
        format!(" [{}]", attitude(sim, observer, sub.id).label())
    } else {
        String::new()
    };
    if o.mind.threat == Some(sub.id) {
        let flee_body = match o.body.t.kind.as_str() {
            "european_hedgehog" => "huffs tightly and tucks its spines toward cover",
            "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "barks sharply and scrambles for the nearest trunk",
            "eurasian_badger" => "grunts low and trots back toward its sett",
            _ => "flattens its ears and bolts for cover",
        };
        return format!("{who}{att_tag} {flee_body}");
    }
    if let Some(r) = o.mind.react.as_ref().filter(|r| r.at == sub.id) {
        let body = match r.does.as_str() {
            "warn" => {
                let kname = o.kingdom.map_or("its turf", |k| name_of(&sim.layer, k));
                match o.body.t.kind.as_str() {
                    "european_hedgehog" => format!("snorts and bristles its spines along {kname}'s edge"),
                    "eurasian_badger" => format!("snorts and lowers its striped head, guarding {kname}'s border"),
                    "red_fox" => format!("arches its brush and bares teeth, warning you off {kname}'s turf"),
                    "red_squirrel" | "grey_squirrel" | "fox_squirrel" => format!("chatters and flicks its tail furiously at {kname}'s border"),
                    "striped_skunk" | "cat" | "virginia_opossum" | "stone_marten" => {
                        format!("arches its back and hisses, warning you off {kname}'s border")
                    }
                    _ => format!("bristles and stamps, warning you off {kname}'s border"),
                }
            }
            "chase" => "lunges toward you, ears pinned back!".into(),
            "stalk" => "crouches low and creeps closer, eyes locked on you".into(),
            "greet" => match o.body.t.kind.as_str() {
                "european_hedgehog" => "snuffles close with relaxed spines".into(),
                "eurasian_badger" => "rumbles softly and touches snouts".into(),
                "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "chirps softly and dips its tail".into(),
                "brown_rat" => "twitches its whiskers and chitters warmly".into(),
                _ => "trots over, touching noses warmly".into(),
            },
            "shoo" => "waves and shouts to drive you away".into(),
            "look" => "turns to watch you closely".into(),
            other => format!("reacts ({other})"),
        };
        return format!("{who}{att_tag} {body}");
    }
    let body = if o.body.t.person {
        "glances in your direction"
    } else if same_k {
        if sub.rank == Rank::Ruler {
            match o.body.t.kind.as_str() {
                "european_hedgehog" => "flattens its spines and yields the path to its leader",
                "eurasian_badger" => "dips its striped head in quiet deference to its leader",
                "red_fox" => "lowers its ears and brush, deferring to its leader",
                "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "gives a soft chirp and steps aside for its leader",
                _ => "dips its head and yields the path to its leader",
            }
        } else if o.rank == Rank::Ruler {
            "holds its ground calmly, watching over the band"
        } else if sub.rank == Rank::Warden && o.rank == Rank::Member {
            "glances over with quiet respect for a border warden"
        } else {
            match o.body.t.kind.as_str() {
                "european_hedgehog" => "huffs softly, spines lying flat beside kin",
                "eurasian_badger" => "rumbles low and dips its striped snout in greeting",
                "red_fox" => "flicks its brush and tilts an ear toward kin",
                "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "gives a quiet chirp and lowers its tail",
                "brown_rat" => "twitches its whiskers, unbothered by kin",
                "stone_marten" => "glances over with a soft, relaxed chirp",
                _ => "recognizes kin with a relaxed flick of the ears",
            }
        }
    } else {
        match attitude(sim, observer, sub.id) {
            Attitude::Greeting => "recognizes a friend, posture relaxed",
            Attitude::Ignoring => "glances over, then calmly goes about its business",
            Attitude::Grudge => "stiffens and bares teeth, remembering an old clash",
            Attitude::Warning => "freezes briefly, watching warily",
        }
    };
    format!("{who}{att_tag} {body}")
}

/// cardinal direction label from `from` to `to`
fn compass_to(from: Pt, to: Pt) -> &'static str {
    let ang = (to[0] - from[0]).atan2(to[1] - from[1]).to_degrees().rem_euclid(360.0);
    const DIRS: [&str; 8] = ["north", "north-east", "east", "south-east", "south", "south-west", "west", "north-west"];
    DIRS[((ang + 22.5) / 45.0).floor() as usize % 8]
}

/// subtle naturalistic nose/track impression for a wild animal player
pub fn scent_impression(sim: &Sim, i: usize) -> Option<String> {
    let a = &sim.agents[i];
    if a.body.t.person || a.body.t.smell <= 0.0 {
        return None;
    }
    let now = sim.now();
    let p = a.body.p;
    let smell = a.body.t.smell;
    // catch prowling pets or larger predators on the wind before blundering into them
    let danger_smell = smell * 0.6;
    if let Some((d, o)) = sim
        .agents
        .iter()
        .enumerate()
        .filter(|&(j, o)| {
            j != i
                && o.present
                && !o.sheltered
                && o.vitals.health > 0.0
                && o.body.indoor == a.body.indoor
                && (o.role == "dog" || o.role == "cat")
                && o.body.t.mass * def().bold_mass_ratio > effective_mass(sim, i)
        })
        .map(|(_, o)| (geom::dist(p, o.body.p), o))
        .filter(|(d, _)| *d > 2.5 && *d <= danger_smell)
        .min_by(|x, y| x.0.total_cmp(&y.0))
    {
        return Some(format!("sharp scent of a prowling {} drifts from the {} ({d:.0} m)", o.role, compass_to(p, o.body.p)));
    }
    // cool water scent when thirsty
    if a.vitals.thirst >= 0.45 {
        let best_water = sim
            .water_things
            .iter()
            .filter_map(|&idx| {
                let t = &sim.things[idx];
                (t.indoor == a.body.indoor).then_some(t.p)
            })
            .chain(sim.solids.water.iter().filter(|_| a.body.indoor.is_none()).map(|r| geom::ring_closest(p, r).0))
            .map(|wp| (geom::dist(p, wp), wp))
            .filter(|(d, _)| *d > 2.0 && *d <= smell * 1.4)
            .min_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((d, wp)) = best_water {
            return Some(format!("cool scent of water drifts from the {} ({d:.0} m)", compass_to(p, wp)));
        }
    }
    // seat pull when carrying food to stash at home seat (or nearest tolerant seat for an Independent)
    if a.cargo > 0 {
        let target_k = a.kingdom.or_else(|| controller_at(sim, p)).or_else(|| nearest_kingdom(&sim.layer, p));
        if let Some(k) = target_k.filter(|&k| can_stash_at(sim, i, k)) {
            if let Some(seat) = sim.kingdom_seat(k) {
                let d = geom::dist(p, seat);
                if d > def().stash_reach_m {
                    return Some(format!("scent of {}'s seat larder draws you {} ({d:.0} m)", name_of(&sim.layer, k), compass_to(p, seat)));
                }
            }
        }
    }
    // food scent when hungry or with carrying room
    if a.vitals.hunger >= 0.30 || a.cargo == 0 {
        let food_reach = if a.vitals.hunger >= 0.45 { smell * 1.6 } else { smell * 1.2 };
        let best_food = sim
            .food_things
            .iter()
            .filter_map(|&idx| {
                let t = &sim.things[idx];
                if !t.active || t.food == 0 || t.indoor != a.body.indoor {
                    return None;
                }
                let td = sim.thing_defs[idx];
                if !a.body.t.diet.iter().any(|x| *x == td.food) {
                    return None;
                }
                let d = geom::dist(p, t.p);
                let lim = if t.lid > 0 && !t.tipped { food_reach * crate::senses::def().smell.indoor_share } else { food_reach };
                (d > 1.5 && d <= lim).then_some((d, t.p, td.food.as_str()))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((d, fp, food)) = best_food {
            let scent = match food {
                "invertebrates" => "grubs and beetles",
                "scraps" => "discarded scraps",
                "pet_food" => "pet food",
                "seeds" => "fallen nuts and seeds",
                "fruit" => "sweet fallen fruit",
                other => other,
            };
            return Some(format!("scent of {scent} drifts from the {} ({d:.0} m)", compass_to(p, fp)));
        }
    }
    if let Some((d, tr)) = sim
        .tracks
        .iter()
        .filter(|tr| tr.strength(now) > 0.4 && tr.kingdom != a.kingdom)
        .map(|tr| (geom::dist(p, tr.p), tr))
        .filter(|(d, _)| *d <= 12.0)
        .min_by(|x, y| x.0.total_cmp(&y.0))
    {
        return Some(format!("fresh {} tracks pass {} ({d:.0} m)", tr.species.replace('_', " "), compass_to(p, tr.p)));
    }
    if let Some((d, o)) = sim
        .agents
        .iter()
        .enumerate()
        .filter(|&(j, o)| {
            j != i
                && o.present
                && !o.sheltered
                && !is_asleep(sim, j)
                && o.vitals.health > 0.0
                && o.body.indoor == a.body.indoor
                && o.role.is_empty()
                && !o.body.t.person
        })
        .map(|(_, o)| (geom::dist(p, o.body.p), o))
        .filter(|(d, _)| *d > 5.0 && *d <= smell * 1.1)
        .min_by(|x, y| {
            let rival_x = x.1.kingdom != a.kingdom;
            let rival_y = y.1.kingdom != a.kingdom;
            rival_y.cmp(&rival_x).then(x.0.total_cmp(&y.0))
        })
    {
        let sp = o.body.t.kind.replace('_', " ");
        let dir = compass_to(p, o.body.p);
        if o.kingdom.is_some() && o.kingdom == a.kingdom {
            return Some(format!("familiar scent of kin ({sp}) drifts from the {dir} ({d:.0} m)"));
        }
        let k_tag = o.kingdom.map(|k| format!("{} ", name_of(&sim.layer, k))).unwrap_or_default();
        return Some(format!("warm scent of a {k_tag}{sp} drifts from the {dir} ({d:.0} m)"));
    }
    None
}

/// describe the territory a point lies in relative to `my_kingdom`
pub fn turf_label(sim: &Sim, p: Pt, my_kingdom: Option<usize>) -> String {
    match (controller_at(sim, p), my_kingdom) {
        (Some(k), Some(me)) if k == me => format!("{} (home turf)", name_of(&sim.layer, k)),
        (Some(k), Some(_)) => format!("{} (rival turf)", name_of(&sim.layer, k)),
        (Some(k), None) => format!("{} territory", name_of(&sim.layer, k)),
        (None, _) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::act::Command;
    use crate::world::{Sim, Spawn, Spec};
    use map::game::{Animal, Den, GameLayer, Kingdom, Thing};
    use map::schema::{Map, Meta};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn init_defs() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
    }

    fn two_kingdom_world() -> (Map, GameLayer) {
        init_defs();
        let map = Map {
            meta: Meta { lat: 35.72776, lon: 139.88384, half_size: 80.0, label: "test".into(), ..Meta::default() },
            ..Map::default()
        };
        let west = vec![vec![[-60.0, -60.0], [0.0, -60.0], [0.0, 60.0], [-60.0, 60.0], [-60.0, -60.0]]];
        let east = vec![vec![[0.0, -60.0], [60.0, -60.0], [60.0, 60.0], [0.0, 60.0], [0.0, -60.0]]];
        let layer = GameLayer {
            dens: vec![
                Den { species: "raccoon".into(), kind: "hollow".into(), p: [-25.0, 0.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.2, 0.2], sleeps: 2, nursery: true, latrine: None, holes: vec![], from: String::new() },
                Den { species: "raccoon".into(), kind: "hollow".into(), p: [-10.0, 10.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.2, 0.2], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() },
                Den { species: "red_fox".into(), kind: "earth".into(), p: [25.0, 0.0], z: 0.0, facing: [-1.0, 0.0], entrance: [0.3, 0.3], sleeps: 2, nursery: true, latrine: None, holes: vec![], from: String::new() },
                Den { species: "red_fox".into(), kind: "earth".into(), p: [5.0, 0.0], z: 0.0, facing: [-1.0, 0.0], entrance: [0.3, 0.3], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() },
            ],
            animals: vec![
                Animal { species: "raccoon".into(), sex: "female".into(), core: 0, dens: vec![0, 1], kingdom: Some(0) },
                Animal { species: "raccoon".into(), sex: "male".into(), core: 0, dens: vec![0, 1], kingdom: Some(0) },
                Animal { species: "red_fox".into(), sex: "female".into(), core: 2, dens: vec![2, 3], kingdom: Some(1) },
                Animal { species: "red_fox".into(), sex: "male".into(), core: 3, dens: vec![3, 2], kingdom: Some(1) },
            ],
            kingdoms: vec![
                Kingdom { name: "West Ward".into(), rings: west, members: 2, makeup: BTreeMap::from([("raccoon".into(), 2)]), seat: Some(0) },
                Kingdom { name: "East Ward".into(), rings: east, members: 2, makeup: BTreeMap::from([("red_fox".into(), 2)]), seat: Some(2) },
            ],
            things: vec![
                Thing { kind: "street_bin".into(), p: [-23.0, 0.0], z: 0.0, facing: None, home: None, from: String::new(), state: String::new(), stock: 0.0, range: 0.0, cone: 0.0, at: None },
            ],
            ..GameLayer::default()
        };
        (map, layer)
    }

    #[test]
    fn wild_player_spawns_independent_and_builds_cred_to_join_rank_and_exile() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 7,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        // Wild players arrive unaffiliated (Independent)
        assert_eq!(sim.agents[p].kingdom, None);
        assert_eq!(sim.agents[p].rank, Rank::Independent);
        assert!(!can_join(&sim, p, 0));

        // Pillar 1: Independent stashes food at West Ward's tolerant seat larder -> gains cred & trust
        sim.agents[p].cargo = 2;
        sim.agents[p].cargo_kcal = 250.0;
        sim.step(&[Command::Stash]);
        assert_eq!(sim.kingdoms[0].stash, 1);
        assert_eq!(cred_of(&sim, 0), def().cred_stash);
        sim.step(&[Command::Stash]);
        assert!(cred_of(&sim, 0) >= def().join_cred);
        assert!(can_join(&sim, p, 0));

        // Join West Ward as Member
        sim.step(&[Command::JoinKingdom(0)]);
        assert_eq!(sim.agents[p].kingdom, Some(0));
        assert_eq!(sim.agents[p].rank, Rank::Member);
        assert!(at_friendly_den(&sim, p));

        // Progress to Warden -> Ruler via cred
        award_cred(&mut sim, 0, def().warden_cred);
        assert_eq!(sim.agents[p].rank, Rank::Warden);
        award_cred(&mut sim, 0, def().ruler_cred);
        assert_eq!(sim.agents[p].rank, Rank::Ruler);
        assert_eq!(sim.kingdoms[0].ruler, Some(sim.agents[p].id));

        // Attacking same-kingdom kin triggers exile and ruler succession!
        sim.agents[p].body.p = [-24.0, 0.0];
        sim.agents[p].body.yaw = 0.0;
        sim.agents[0].body.p = [-23.4, 0.0];
        sim.step(&[Command::Swipe]);
        assert_eq!(sim.agents[p].kingdom, None, "attacking kin must exile player");
        assert_eq!(sim.agents[p].rank, Rank::Independent);
        assert!(is_exiled(&sim, 0));
        assert_ne!(sim.kingdoms[0].ruler, Some(sim.agents[p].id), "succession must pick a new ruler after exile");
        assert!(sim.chronicle.iter().any(|e| e.kind == "exile"));
    }

    #[test]
    fn diplomacy_skirmish_border_shift_den_transfer_and_defence() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 15,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        // Promote player to Ruler of West Ward
        award_cred(&mut sim, 0, def().ruler_cred);
        assert!(join_kingdom(&mut sim, p, 0));
        assert_eq!(sim.agents[p].rank, Rank::Ruler);

        // At Peace: neither Skirmish nor Raid is allowed
        set_diplomacy(&mut sim, 0, 1, Diplomacy::Peace);
        assert!(!can_start(&sim, p, CampaignKind::Skirmish, 1));
        assert!(!can_start(&sim, p, CampaignKind::Raid, 1));

        // At Tense: Raid allowed (if rival has stash), Skirmish still blocked
        sim.kingdoms[1].stash = 2;
        sim.kingdoms[1].stash_kcal = 220.0;
        sim.step(&[Command::SetDiplomacy { target: 1, state: Diplomacy::Tense }]);
        assert_eq!(diplomacy_of(&sim, 0, 1), Diplomacy::Tense);
        assert!(can_start(&sim, p, CampaignKind::Raid, 1));
        assert!(!can_start(&sim, p, CampaignKind::Skirmish, 1));

        // At War: Border Skirmish allowed -> starts campaign & automatically raises East Ward Defence!
        sim.step(&[Command::SetDiplomacy { target: 1, state: Diplomacy::War }]);
        assert_eq!(diplomacy_of(&sim, 0, 1), Diplomacy::War);
        assert!(can_start(&sim, p, CampaignKind::Skirmish, 1));
        sim.step(&[Command::StartCampaign { kind: CampaignKind::Skirmish, target: 1 }]);
        assert!(sim.campaigns.iter().any(|c| c.kind == CampaignKind::Skirmish && c.attacker == 0 && c.target_kingdom == 1));
        assert!(sim.campaigns.iter().any(|c| c.kind == CampaignKind::Defence && c.attacker == 1 && c.target_kingdom == 0));

        // Place border skirmish center right over East Ward's border den 3 ([5.0, 0.0]) and win the skirmish
        assert_eq!(controller_at(&sim, [5.0, 0.0]), Some(1));
        assert_eq!(den_owner(&sim, 3), Some(1));
        if let Some(c) = sim.campaigns.iter_mut().find(|c| c.kind == CampaignKind::Skirmish) {
            c.objective = [5.0, 0.0];
            c.progress = 0.95;
            c.phase = CampaignPhase::Contesting;
        }
        sim.agents[p].body.p = [5.0, 0.0];
        sim.agents[0].body.p = [4.5, 0.0];
        sim.agents[2].body.p = [55.0, 50.0];
        sim.agents[3].body.p = [55.0, 48.0];
        sim.next_campaign_tick = 0.0;
        step_campaigns(&mut sim);

        // Border shifted and den 3 transferred to West Ward!
        assert_eq!(controller_at(&sim, [5.0, 0.0]), Some(0), "winning border skirmish must shift border");
        assert_eq!(den_owner(&sim, 3), Some(0), "border den inside captured strip must transfer to victor");
        assert!(sim.border_shifts.len() == 1);
    }

    #[test]
    fn stash_raid_campaign_and_quest_completion() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 23,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();

        // Independent accepts starter quest from West Ward (StockLarder on cycle 0) and completes it
        sim.step(&[Command::AcceptQuest(0)]);
        assert!(sim.active_quest.is_some());
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kcal = 250.0;
        sim.step(&[Command::Stash]);
        assert!(sim.active_quest.is_none(), "stashing food should complete StockLarder quest");
        assert_eq!(sim.quests_completed, 1);
        assert!(cred_of(&sim, 0) >= def().cred_stash + def().cred_quest);

        // Join West Ward, become Warden, launch Stash Raid on East Ward at Tense, steal & deliver loot
        assert!(join_kingdom(&mut sim, p, 0));
        award_cred(&mut sim, 0, def().warden_cred);
        assert_eq!(sim.agents[p].rank, Rank::Warden);
        set_diplomacy(&mut sim, 0, 1, Diplomacy::Tense);
        sim.kingdoms[1].stash = 2;
        sim.kingdoms[1].stash_kcal = 240.0;
        let cid = start_campaign(&mut sim, p, CampaignKind::Raid, 1).expect("raid started");
        assert!(sim.campaigns.iter().any(|c| c.id == cid && c.kind == CampaignKind::Raid));

        // Sneak to East Ward seat, grab loot, carry home to West Ward seat
        sim.agents[p].body.p = [24.5, 0.0];
        sim.step(&[Command::Carry]);
        assert_eq!(sim.agents[p].cargo, 1);
        assert_eq!(sim.kingdoms[1].stash, 1);
        assert!(sim.campaigns.iter().any(|c| c.kind == CampaignKind::Defence && c.attacker == 1));
        sim.agents[p].body.p = [-24.5, 0.0];
        let cred_before = cred_of(&sim, 0);
        sim.step(&[Command::Stash]);
        assert_eq!(sim.agents[p].cargo, 0);
        assert!(cred_of(&sim, 0) >= cred_before + def().cred_campaign_win);
        assert!(!sim.campaigns.iter().any(|c| c.id == cid), "delivered raid loot should resolve Raid victory");
    }

    #[test]
    fn species_signature_defences_remain_intact() {
        let (map, layer) = two_kingdom_world();
        // Skunk sprays musk
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 41,
            player: Some(Spawn { kind: "skunk".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map.clone(), layer.clone(), spec).expect("sim");
        let p = sim.player.unwrap();
        let pid = sim.agents[p].id;
        sim.agents[2].body.p = [-3.0, 0.0];
        sim.agents[2].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: pid, until: 100.0 });
        sim.step(&[Command::Threaten]);
        assert!(sim.noises.iter().any(|n| n.cue == "spray"));
        assert!(sim.agents[2].mind.react.is_none());

        // Opossum plays dead
        let spec2 = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 42,
            player: Some(Spawn { kind: "opossum".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim2 = Sim::new(map.clone(), layer.clone(), spec2).expect("sim");
        let p2 = sim2.player.unwrap();
        let p2id = sim2.agents[p2].id;
        sim2.agents[2].body.p = [-3.0, 0.0];
        sim2.agents[2].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: p2id, until: 100.0 });
        sim2.step(&[Command::Threaten]);
        assert!(sim2.agents[2].mind.react.is_none());

        // Hedgehog curls into spines
        let spec3 = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 43,
            player: Some(Spawn { kind: "hedgehog".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim3 = Sim::new(map, layer, spec3).expect("sim");
        let p3 = sim3.player.unwrap();
        sim3.agents[2].body.p = [-4.5, 0.0];
        sim3.step(&[Command::Threaten]);
        let (dmg, _) = resolve_defence_on_hit(&mut sim3, 2, p3);
        assert!(dmg < 0.5);
        assert!(sim3.agents[2].vitals.health < 1.0);
    }

    #[test]
    fn replay_determinism_with_new_kingdom_commands() {
        let (map, layer) = two_kingdom_world();
        let (mj, gj) = (serde_json::to_string(&map).unwrap(), serde_json::to_string(&layer).unwrap());
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 42,
            player: Some(Spawn { kind: "raccoon".into(), at: [-23.4, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut rec = crate::replay::log::Recorder::new(&mj, &gj, spec).unwrap();
        rec.step(&[Command::AcceptQuest(0)]);
        rec.step(&[Command::Carry]);
        rec.step(&[Command::Stash]);
        rec.step(&[Command::JoinKingdom(0)]);
        rec.step(&[Command::Vocal]);
        for _ in 0..40 {
            rec.step(&[]);
        }
        let h = rec.sim.hash();
        let replayed = crate::replay::log::replay(&mj, &gj, &rec.text()).unwrap();
        assert_eq!(replayed.hash(), h);
    }

    #[test]
    fn naturalistic_names_for_people_pets_and_wild_animals() {
        init_defs();
        let h = human_descriptor("senior", 85, 1);
        assert!(!h.contains("85") && !h.contains("Senior"));
        let c = human_descriptor("child", 27, 1);
        assert!(!c.contains("27") && !c.contains("Child"));
        let dog = pet_name("dog", 83, 1);
        assert!(!dog.starts_with("dog-"));
        let cat = pet_name("cat", 83, 1);
        assert!(!cat.starts_with("cat-"));
        let names: std::collections::BTreeSet<String> = (0..100).map(|idx| wild_name("brown_rat", idx, 1)).collect();
        assert_eq!(names.len(), 100);
    }

    #[test]
    fn all_wildlife_species_resolve_in_sim_and_figures() {
        init_defs();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let wildlife_txt = std::fs::read_to_string(root.join("defs/game/wildlife.toml")).expect("wildlife.toml");
        let figures_txt = std::fs::read_to_string(root.join("defs/render/figures_kinds.toml")).expect("figures_kinds.toml");
        let wildlife: toml::Value = toml::from_str(&wildlife_txt).expect("parse wildlife.toml");
        let figures: toml::Value = toml::from_str(&figures_txt).expect("parse figures_kinds.toml");
        let fig_kinds = figures.get("kind").and_then(|v| v.as_table()).expect("figures [kind]");
        let species = wildlife.get("species").and_then(|v| v.as_array()).expect("wildlife [[species]]");
        assert!(!species.is_empty());
        for s in species {
            let name = s.get("name").and_then(|v| v.as_str()).expect("species name");
            let traits = crate::mind::traits::Traits::of(name, 2.0, 1.0).unwrap_or_else(|e| panic!("wildlife species {name} missing in sim/species.toml: {e}"));
            assert!(fig_kinds.contains_key(&traits.kind), "resolved kind {} (from wildlife {name}) missing in figures_kinds.toml", traits.kind);
        }
    }
}
