//! Living wildlife kingdoms: territory scent marks, border contests, food caches at kingdom
//! seats, respected rulers & organic roles, personal memory (`warning -> ignoring -> greeting`),
//! unified spatial danger memory, and a narrative chronicle. All runtime state for kingdoms lives
//! here (one path); values in `defs/sim/kingdom.toml`.

use crate::body::nav::Walker;
use crate::body::Gait;
use crate::clock::Clock;
use crate::geom::{self, Pt};
use crate::mind::Target;
use crate::world::{Noise, NoiseKind, Sim};
use map::game::GameLayer;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub mark_hours: f64,
    pub mark_cooldown_s: f64,
    pub contest_m: f64,
    pub claim_radius_m: f64,
    pub max_marks: usize,
    pub mark_smell_scale: f64,
    pub stash_reach_m: f64,
    pub max_stash: u32,
    pub drop_hours: f64,
    pub buried_hours: f64,
    pub soft_surfaces: Vec<String>,
    pub max_drops: usize,
    pub ha_per_kingdom: f64,
    pub cluster_rounds: usize,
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
    pub bait_m: f64,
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

/// organic behavioral role within a kingdom (expressed through behavior, never bureaucratic menus)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SocietyRole {
    #[default]
    Forager,
    Warden,
    Ruler,
}

impl SocietyRole {
    pub fn name(self) -> &'static str {
        match self {
            SocietyRole::Forager => "forager",
            SocietyRole::Warden => "warden",
            SocietyRole::Ruler => "ruler",
        }
    }
}

/// personal attitude toward another individual derived from remembered trust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attitude {
    Grudge,
    Warning,
    Ignoring,
    Greeting,
}

impl Attitude {
    pub fn label(self) -> &'static str {
        match self {
            Attitude::Grudge => "hostile",
            Attitude::Warning => "wary",
            Attitude::Ignoring => "tolerant",
            Attitude::Greeting => "friendly",
        }
    }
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
    /// sim time (s) when a cache milestone was last chronicled
    #[serde(skip)]
    pub last_cache_note: Option<f64>,
    /// food portions cached at the kingdom's seat and kcal per portion
    pub stash: u32,
    pub stash_kcal: f64,
    pub marks_placed: u32,
    pub overmarks: u32,
    pub skirmishes: u32,
    pub standoffs: u32,
    pub rallies: u32,
    pub raids: u32,
    pub gatherings: u32,
    pub seats_claimed: u32,
}

/// a scent mark left on the ground by a kingdom member
#[derive(Clone, Debug, Serialize)]
pub struct ScentMark {
    pub p: Pt,
    pub kingdom: usize,
    pub by: u32,
    pub species: String,
    pub at: f64,
}

impl ScentMark {
    /// current scent strength in 0..=1, decaying linearly over `mark_hours`
    #[inline]
    pub fn strength_with(&self, now: f64, life: f64) -> f64 {
        if life <= 0.0 {
            return 0.0;
        }
        (1.0 - (now - self.at).max(0.0) / life).clamp(0.0, 1.0)
    }

    pub fn strength(&self, now: f64) -> f64 {
        self.strength_with(now, def().mark_hours * Clock::hour_secs())
    }
}

/// a portion of food lying on the ground or buried as a scatter-cache
#[derive(Clone, Debug, Serialize)]
pub struct DroppedFood {
    pub p: Pt,
    pub z: f64,
    pub kcal: f64,
    pub food: String,
    pub at: f64,
    pub buried: bool,
    pub owner: Option<usize>,
    /// agent id who dropped/cached this morsel (peaceful drops build trust with whoever eats them)
    pub by: Option<u32>,
}

impl DroppedFood {
    /// whether this morsel's scent is muffled (buried and not belonging to `kingdom`)
    pub fn muffled_for(&self, kingdom: Option<usize>) -> bool {
        self.buried && (kingdom.is_none() || self.owner != kingdom)
    }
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

/// nearest kingdom to `p` by seat/ring centre, for wild players spawned on a border road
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

/// the kingdom that dynamically controls `p`: the strongest active scent mark within
/// `claim_radius_m` overrides the base ward border, falling back to `kingdom_at`
pub fn controller_at(sim: &Sim, p: Pt) -> Option<usize> {
    let now = sim.now();
    let d = def();
    let life = d.mark_hours * Clock::hour_secs();
    let r2 = d.claim_radius_m * d.claim_radius_m;
    let claimed = sim
        .marks
        .iter()
        .filter_map(|m| {
            let dx = p[0] - m.p[0];
            let dy = p[1] - m.p[1];
            let d2 = dx * dx + dy * dy;
            if d2 > r2 {
                return None;
            }
            let s = m.strength_with(now, life);
            (s > 0.0).then_some((m.kingdom, s, d2))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.2.total_cmp(&a.2)).then(b.0.cmp(&a.0)))
        .map(|(k, _, _)| k);
    claimed.or_else(|| (0..sim.layer.kingdoms.len()).find(|&k| in_ward(sim, k, p)))
}

/// whether kingdom `k` defends point `p`: inside `k`'s home ward OR actively controlled by `k`'s scent
pub fn defends_at(sim: &Sim, k: usize, p: Pt) -> bool {
    in_ward(sim, k, p) || controller_at(sim, p) == Some(k)
}

/// organic territorial strength of kingdom `k` from physical presence: living members, active
/// scent marks, stocked food cache, and secure control of its seat (no abstract point ledger)
fn standing(sim: &Sim, k: usize) -> i32 {
    let living = sim.agents.iter().filter(|a| a.den.is_some() && a.kingdom == Some(k) && a.vitals.health > 0.0).count() as i32;
    let marks = active_marks_of(sim, k) as i32;
    let stash = sim.kingdoms.get(k).map_or(0, |s| s.stash as i32);
    let contested_pen = if seat_contested(sim, k).is_some() { 4 } else { 0 };
    living * 2 + marks + stash - contested_pen
}

/// 1-based rank of kingdom `k` by organic physical standing (descending, ties broken by index)
pub fn rank_of(sim: &Sim, k: usize) -> usize {
    if k >= sim.kingdoms.len() {
        return 1;
    }
    let my = standing(sim, k);
    1 + (0..sim.kingdoms.len()).filter(|&j| j != k && {
        let sj = standing(sim, j);
        sj > my || (sj == my && j < k)
    }).count()
}

/// count of currently active scent marks held by kingdom `k`
pub fn active_marks_of(sim: &Sim, k: usize) -> usize {
    let now = sim.now();
    let life = def().mark_hours * Clock::hour_secs();
    sim.marks.iter().filter(|m| m.kingdom == k && m.strength_with(now, life) > 0.0).count()
}

#[inline]
fn is_pack_ally(me: &crate::world::Agent, k: usize, o: &crate::world::Agent, p2: f64) -> bool {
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
pub fn ruler_of(sim: &Sim, k: usize) -> Option<&crate::world::Agent> {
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

/// baseline prestige score used for initial organic ruler emergence (prime adult age, mass, condition)
fn initial_prestige(a: &crate::world::Agent) -> i32 {
    let prime = if a.body.t.stage() == "adult" { 8 } else if a.body.t.stage() == "old" { 5 } else { 0 };
    let mass = (a.body.t.mass.sqrt() * 4.0).round() as i32;
    let cond = (a.body.t.condition * 1.5).round() as i32;
    prime + mass + cond
}

/// organically initialize respected rulers and behavioral roles (warden / forager) per kingdom
pub fn init_societies(sim: &mut Sim) {
    let d = def();
    for k in 0..sim.kingdoms.len() {
        let mut members: Vec<usize> = (0..sim.agents.len())
            .filter(|&i| sim.agents[i].has_mind && sim.agents[i].kingdom == Some(k) && sim.agents[i].vitals.health > 0.0)
            .collect();
        if members.is_empty() {
            continue;
        }
        for &i in &members {
            sim.agents[i].prestige = initial_prestige(&sim.agents[i]);
            sim.agents[i].society_role = SocietyRole::Forager;
        }
        members.sort_by(|&a, &b| sim.agents[b].prestige.cmp(&sim.agents[a].prestige).then(a.cmp(&b)));
        let ruler_idx = members[0];
        sim.agents[ruler_idx].society_role = SocietyRole::Ruler;
        sim.kingdoms[k].ruler = Some(sim.agents[ruler_idx].id);
        let adults: Vec<usize> = members
            .iter()
            .copied()
            .skip(1)
            .filter(|&i| sim.agents[i].body.t.stage() != "young")
            .collect();
        let want_wardens = ((adults.len() as f64) * d.warden_share).round() as usize;
        for &i in adults.iter().take(want_wardens) {
            sim.agents[i].society_role = SocietyRole::Warden;
        }
    }
    if let Some(p) = sim.player {
        if sim.agents[p].kingdom.is_some() {
            // newcomer player starts with modest standing so actions organically build toward warden & ruler
            sim.agents[p].prestige = (initial_prestige(&sim.agents[p]) / 2).max(4);
            sim.agents[p].society_role = SocietyRole::Forager;
        }
    }
    seed_living_state(sim);
}

/// walkable dry-land points sampled along kingdom `k`'s ward perimeter, tagged with whether each
/// point faces another inhabited kingdom's frontier (shared by border patrols and initial seeding)
pub fn border_samples(sim: &Sim, k: usize, body: &crate::body::Body) -> Vec<(bool, Pt)> {
    let Some(kg) = sim.layer.kingdoms.get(k) else { return vec![] };
    let Some(ring) = kg.rings.first().map(|r| geom::open_ring_slice(r)) else { return vec![] };
    if ring.is_empty() {
        return vec![];
    }
    let step = def().claim_radius_m.max(8.0);
    let lim = sim.map.meta.half_size - 6.0;
    let mut out = Vec::new();
    for idx in 0..ring.len() {
        let a = ring[idx];
        let b = ring[(idx + 1) % ring.len()];
        let steps = (geom::dist(a, b) / step).ceil().max(1.0) as usize;
        for s in 0..steps {
            let v = geom::lerp(a, b, (s as f64 + 0.5) / steps as f64);
            if v[0].abs() >= lim || v[1].abs() >= lim || sim.solids.in_water(v) {
                continue;
            }
            let Some(sp) = sim.nav.as_ref().and_then(|n| n.snap(body, v)) else { continue };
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
    }
    out
}

/// give populated neighborhoods a lived-in starting state (modest seat larders and aged frontier
/// scent marks) so the world feels active from minute one rather than freshly blank
fn seed_living_state(sim: &mut Sim) {
    if sim.spec.bare || sim.layer.animals.len() < 12 || sim.kingdoms.len() < 2 {
        return;
    }
    let now = sim.now();
    let hour = Clock::hour_secs();
    let d = def();
    for k in 0..sim.kingdoms.len() {
        let members = sim.layer.kingdoms[k].members;
        if members == 0 {
            continue;
        }
        sim.kingdoms[k].stash = (members / 5).clamp(1, 3) as u32;
        sim.kingdoms[k].stash_kcal = 220.0;
        let Some(ruler) = ruler_of(sim, k) else { continue };
        let (by, species, r_body) = (ruler.id, ruler.body.t.kind.clone(), ruler.body.clone());
        let Some(seat) = sim.kingdom_seat(k) else { continue };
        let mut cands: Vec<(bool, f64, Pt)> = border_samples(sim, k, &r_body)
            .into_iter()
            .map(|(faces_rival, sp)| (faces_rival, geom::dist(sp, seat), sp))
            .collect();
        cands.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.total_cmp(&y.1)));
        let mut placed: Vec<Pt> = vec![];
        for (_, _, sp) in cands {
            if placed.len() >= 2 {
                break;
            }
            if placed.iter().any(|&q| geom::dist(q, sp) < d.claim_radius_m * 1.6)
                || sim.marks.iter().any(|m| geom::dist(m.p, sp) <= d.contest_m * 1.5)
            {
                continue;
            }
            let age_h = 2.5 + (placed.len() as f64) * 3.0;
            sim.marks.push(ScentMark { p: sp, kingdom: k, by, species: species.clone(), at: now - age_h * hour });
            placed.push(sp);
        }
    }
}

/// award or deduct personal prestige and check for organic role progression and leadership succession
pub fn award_prestige(sim: &mut Sim, i: usize, delta: i32) {
    if delta == 0 {
        return;
    }
    sim.agents[i].prestige += delta;
    if let Some(k) = sim.agents[i].kingdom.filter(|&k| k < sim.kingdoms.len()) {
        if sim.agents[i].society_role == SocietyRole::Forager && delta > 0 {
            let ruler_p = ruler_of(sim, k).map_or(16, |r| r.prestige);
            let warden_bar = (ruler_p - 4).max(12);
            if sim.agents[i].prestige >= warden_bar {
                sim.agents[i].society_role = SocietyRole::Warden;
                if Some(i) == sim.player {
                    let cname = sim.agents[i].name.clone();
                    let kname = name_of(&sim.layer, k).to_string();
                    chronicle(sim, "role", format!("{} respect as a border warden of {kname}", crate::act::actor_verb(&cname, "earn", "earns")));
                }
            }
        }
        check_succession(sim, k);
    }
}

/// check whether kingdom `k`'s ruler has fallen or been organically surpassed by a respected member
pub fn check_succession(sim: &mut Sim, k: usize) {
    let Some(st) = sim.kingdoms.get(k) else { return };
    let cur = st.ruler.and_then(|id| sim.agents.get(id as usize).filter(|a| a.vitals.health > 0.0 && a.kingdom == Some(k)).map(|a| (id as usize, a.prestige)));
    let best = (0..sim.agents.len())
        .filter(|&i| sim.agents[i].kingdom == Some(k) && sim.agents[i].vitals.health > 0.0 && (sim.agents[i].has_mind || Some(i) == sim.player))
        .max_by(|&a, &b| sim.agents[a].prestige.cmp(&sim.agents[b].prestige).then(b.cmp(&a)));
    let Some(cand) = best else {
        if let Some(st) = sim.kingdoms.get_mut(k) {
            st.ruler = None;
        }
        return;
    };
    let should_replace = match cur {
        None => true,
        Some((cur_idx, cur_p)) if cur_idx != cand => sim.agents[cand].prestige >= cur_p + def().succession_margin,
        _ => false,
    };
    if should_replace {
        if let Some((old_idx, _)) = cur {
            if sim.agents[old_idx].society_role == SocietyRole::Ruler {
                sim.agents[old_idx].society_role = SocietyRole::Warden;
            }
        }
        sim.agents[cand].society_role = SocietyRole::Ruler;
        sim.kingdoms[k].ruler = Some(sim.agents[cand].id);
        let cname = sim.agents[cand].name.clone();
        let ckind = sim.agents[cand].body.t.kind.replace('_', " ");
        let kname = name_of(&sim.layer, k).to_string();
        let line = if cname.eq_ignore_ascii_case("you") {
            format!("{cname} rise to lead {kname}")
        } else {
            format!("{cname} ({ckind}) rises to lead {kname}")
        };
        chronicle(sim, "ruler", line);
    }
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

/// personal trust score agent `a` holds toward individual `other_id` (0.0 if unknown)
pub fn trust_of(a: &crate::world::Agent, other_id: u32) -> f64 {
    a.mind.memory.get(&other_id).copied().unwrap_or(0.0)
}

/// personal attitude of agent `i` toward `other_id`: grudge / warning / ignoring / greeting
pub fn attitude(sim: &Sim, i: usize, other_id: u32) -> Attitude {
    let d = def();
    let t = trust_of(&sim.agents[i], other_id);
    if t <= d.grudge_trust {
        Attitude::Grudge
    } else if t >= d.greet_trust {
        Attitude::Greeting
    } else if t >= d.ignore_trust {
        Attitude::Ignoring
    } else {
        Attitude::Warning
    }
}

/// adjust agent `i`'s personal trust toward `other_id` and chronicle crossing friendship/grudge thresholds
pub fn adjust_trust(sim: &mut Sim, i: usize, other_id: u32, delta: f64) {
    if sim.agents[i].id == other_id || delta == 0.0 {
        return;
    }
    let d = def();
    let before = trust_of(&sim.agents[i], other_id);
    let after = (before + delta).clamp(-1.0, 1.0);
    let mem = &mut sim.agents[i].mind.memory;
    mem.insert(other_id, after);
    if mem.len() > d.max_memory {
        if let Some((&drop_id, _)) = mem.iter().filter(|(&id, _)| id != other_id).min_by(|a, b| a.1.abs().total_cmp(&b.1.abs())) {
            mem.remove(&drop_id);
        }
    }
    if let Some(o) = sim.agents.get(other_id as usize) {
        let same_k = sim.agents[i].kingdom.is_some() && sim.agents[i].kingdom == o.kingdom;
        if !same_k {
            let (iname, ikind, oname, okind) = (
                sim.agents[i].name.clone(),
                sim.agents[i].body.t.kind.replace('_', " "),
                o.name.clone(),
                o.body.t.kind.replace('_', " "),
            );
            if before < d.greet_trust && after >= d.greet_trust {
                chronicle(sim, "bond", format!("{iname} ({ikind}) warms to {oname} ({okind})"));
            } else if before > d.grudge_trust && after <= d.grudge_trust {
                chronicle(sim, "grudge", format!("{iname} ({ikind}) holds a grudge against {oname} ({okind})"));
            }
        }
    }
}

/// gently decay personal memories once per day toward 0 so fleeting encounters fade naturally
pub fn decay_memories(sim: &mut Sim) {
    let decay = def().memory_decay_per_day;
    for a in &mut sim.agents {
        a.mind.memory.retain(|_, v| {
            if *v > 0.0 {
                *v = (*v - decay).max(0.0);
            } else {
                *v = (*v + decay).min(0.0);
            }
            v.abs() > 0.02
        });
    }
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

/// effective mass multiplier from nearby same-kingdom kin (pack courage)
pub fn pack_factor(sim: &Sim, i: usize) -> f64 {
    1.0 + def().pack_bonus * pack_allies(sim, i) as f64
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

/// kingdom currently controlling kingdom `k`'s seat point (may be a rival if claimed by scent)
pub fn seat_controller(sim: &Sim, k: usize) -> Option<usize> {
    sim.kingdom_seat(k).and_then(|s| controller_at(sim, s))
}

/// if kingdom `k`'s seat is currently claimed by a rival scent mark, returns that rival kingdom
pub fn seat_contested(sim: &Sim, k: usize) -> Option<usize> {
    seat_controller(sim, k).filter(|&c| c != k)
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

/// prune expired scent marks, spoiled dropped/buried food, faded paw tracks, and expired danger spots
pub fn prune(sim: &mut Sim) {
    let now = sim.now();
    let d = def();
    let mark_life = d.mark_hours * Clock::hour_secs();
    let drop_life = d.drop_hours * Clock::hour_secs();
    let buried_life = d.buried_hours * Clock::hour_secs();
    let track_life = d.track_mins * 60.0;
    sim.marks.retain(|m| now - m.at < mark_life);
    sim.drops.retain(|dr| now - dr.at < if dr.buried { buried_life } else { drop_life });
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
    // avoid multiple kin dogpiling autonomous rally calls on the same second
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
    let db = if a.society_role == SocietyRole::Ruler { base_db + 3.0 } else { base_db };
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
    let is_ruler = a.society_role == SocietyRole::Ruler;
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

/// alert awake defenders of kingdom `rk` within range of `p` about `challenger`. When `rally` is
/// true (seat claim or cache raid), the closest aware defender also emits a kin rally call; routine
/// border overmarks only raise local defenders' awareness without pulling the whole band off errands.
fn alert_defenders(sim: &mut Sim, rk: usize, challenger_idx: usize, p: Pt, max_dist: Option<f64>, rally: bool) {
    let d = def();
    let challenger_id = sim.agents[challenger_idx].id;
    let mut caller: Option<(usize, f64)> = None;
    for j in 0..sim.agents.len() {
        if j == challenger_idx || !sim.agents[j].present || is_asleep(sim, j) || sim.agents[j].vitals.health <= 0.0 || sim.agents[j].kingdom != Some(rk) {
            continue;
        }
        let dist = geom::dist(sim.agents[j].body.p, p);
        let lim = max_dist.unwrap_or_else(|| sim.agents[j].body.t.smell * d.mark_smell_scale);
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

/// whether agent `i` is off its scent-marking cooldown at its current position (the player contesting
/// a rival mark/seat, or any defender reclaiming its own contested seat, only waits a 15 s floor;
/// routine AI border marking respects the full `mark_cooldown_s` to prevent border ping-pong)
pub fn can_mark_here(sim: &Sim, i: usize) -> bool {
    let d = def();
    let now = sim.now();
    let a = &sim.agents[i];
    let Some(k) = a.kingdom.filter(|&k| k < sim.kingdoms.len()) else { return false };
    if now >= a.next_mark {
        return true;
    }
    let p = a.body.p;
    let floor_ready = now >= a.next_mark - (d.mark_cooldown_s - 15.0).max(0.0);
    if !floor_ready {
        return false;
    }
    let reclaiming_seat = seat_contested(sim, k).is_some()
        && sim.kingdom_seat(k).is_some_and(|s| geom::dist(s, p) <= d.contest_m);
    if reclaiming_seat {
        return true;
    }
    if Some(i) == sim.player {
        return sim.marks.iter().any(|m| m.kingdom != k && geom::dist(m.p, p) <= d.contest_m)
            || (0..sim.kingdoms.len()).any(|rk| rk != k && sim.kingdom_seat(rk).is_some_and(|s| geom::dist(s, p) <= d.contest_m));
    }
    false
}

/// deposit a territory scent mark at agent `i`'s position; overmarks any rival mark within
/// `contest_m` and alerts nearby rivals
pub fn deposit_mark(sim: &mut Sim, i: usize) -> bool {
    let d = def();
    let now = sim.now();
    let Some(k) = sim.agents[i].kingdom else { return false };
    if !can_mark_here(sim, i) {
        return false;
    }
    prune(sim);
    let p = sim.agents[i].body.p;
    let by = sim.agents[i].id;
    let species = sim.agents[i].body.t.kind.clone();
    let my_name = name_of(&sim.layer, k).to_string();
    let agent_name = sim.agents[i].name.clone();
    sim.agents[i].next_mark = now + d.mark_cooldown_s;

    // refresh an existing friendly mark right here without double-counting
    if let Some(m) = sim.marks.iter_mut().find(|m| m.kingdom == k && geom::dist(m.p, p) <= d.contest_m) {
        m.at = now;
        m.by = by;
        return true;
    }

    // check for rival scent marks to overmark
    let mut overmarked: Vec<usize> = vec![];
    sim.marks.retain(|m| {
        if m.kingdom != k && geom::dist(m.p, p) <= d.contest_m {
            overmarked.push(m.kingdom);
            false
        } else {
            true
        }
    });

    sim.marks.push(ScentMark { p, kingdom: k, by, species, at: now });
    if sim.marks.len() > d.max_marks {
        let excess = sim.marks.len() - d.max_marks;
        sim.marks.drain(..excess);
    }

    if overmarked.is_empty() {
        sim.kingdoms[k].marks_placed += 1;
        sim.note(format!("{} territory for {my_name}", crate::act::actor_verb(&agent_name, "mark", "marks")));
    } else {
        sim.kingdoms[k].marks_placed += 1;
        sim.kingdoms[k].overmarks += overmarked.len() as u32;
        let mut noted_rivals: Vec<usize> = vec![];
        for &rival in &overmarked {
            if !noted_rivals.contains(&rival) {
                noted_rivals.push(rival);
                let rname = name_of(&sim.layer, rival).to_string();
                chronicle(sim, "border", format!("{} {rname}'s border scent for {my_name}", crate::act::actor_verb(&agent_name, "overmark", "overmarks")));
            }
        }
        award_prestige(sim, i, overmarked.len() as i32);
        // alert nearby awake defenders locally without dragging the whole band into a mass rally
        for &rival in &noted_rivals {
            alert_defenders(sim, rival, i, p, None, false);
        }
    }
    // check whether this mark contests a rival kingdom's seat or reclaims our own contested seat
    let rival_seat_claimed: Option<usize> = (0..sim.kingdoms.len())
        .filter(|&rk| rk != k)
        .find(|&rk| sim.kingdom_seat(rk).is_some_and(|s| geom::dist(s, p) <= d.contest_m));
    let reclaimed_own_seat = !overmarked.is_empty() && sim.kingdom_seat(k).is_some_and(|s| geom::dist(s, p) <= d.contest_m);

    if let Some(rk) = rival_seat_claimed {
        sim.kingdoms[k].seats_claimed += 1;
        award_prestige(sim, i, 4);
        let rname = name_of(&sim.layer, rk).to_string();
        chronicle(sim, "seat", format!("{} {rname}'s seat for {my_name}", crate::act::actor_verb(&agent_name, "claim", "claims")));
        alert_defenders(sim, rk, i, p, Some(d.rally_m), true);
    } else if reclaimed_own_seat {
        award_prestige(sim, i, 4);
        for j in 0..sim.agents.len() {
            if sim.agents[j].present && !sim.agents[j].sheltered && sim.agents[j].kingdom == Some(k) && geom::dist(sim.agents[j].body.p, p) <= d.rally_m {
                sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve + d.greet_nerve).min(1.0);
            }
        }
        chronicle(sim, "seat", format!("{} {my_name}'s seat", crate::act::actor_verb(&agent_name, "reclaim", "reclaims")));
    }
    true
}

/// the nearest active rival scent mark agent `i` smells (or a rival mark contesting its own seat)
pub fn rival_mark_near(sim: &Sim, i: usize) -> Option<Pt> {
    let d = def();
    let now = sim.now();
    let life = d.mark_hours * Clock::hour_secs();
    let a = &sim.agents[i];
    let k = a.kingdom?;
    if now < a.next_mark && seat_contested(sim, k).is_none() {
        return None;
    }
    let reach = a.body.t.smell * d.mark_smell_scale;
    if seat_contested(sim, k).is_some() {
        if let Some(seat) = sim.kingdom_seat(k) {
            let cr2 = d.claim_radius_m * d.claim_radius_m;
            if let Some(m) = sim.marks.iter().find(|m| {
                m.kingdom != k && {
                    let dx = m.p[0] - seat[0];
                    let dy = m.p[1] - seat[1];
                    dx * dx + dy * dy <= cr2
                } && m.strength_with(now, life) > 0.0
            }) {
                return Some(m.p);
            }
        }
    }
    let reach2 = reach * reach;
    sim.marks
        .iter()
        .filter_map(|m| {
            if m.kingdom == k {
                return None;
            }
            let dx = a.body.p[0] - m.p[0];
            let dy = a.body.p[1] - m.p[1];
            let d2 = dx * dx + dy * dy;
            (d2 <= reach2 && m.strength_with(now, life) > 0.0 && spot_risk(sim, i, m.p) < 0.75).then_some((m.p, d2))
        })
        .min_by(|x, y| x.1.total_cmp(&y.1))
        .map(|(p, _)| p)
}

/// whether agent `i` is within reach of kingdom `k`'s physical seat (where the shared cache lives)
pub fn at_kingdom_seat(sim: &Sim, i: usize, k: usize) -> bool {
    let Some(s) = sim.kingdom_seat(k) else { return false };
    let reach = def().stash_reach_m;
    let p = sim.agents[i].body.p;
    let dx = p[0] - s[0];
    let dy = p[1] - s[1];
    dx * dx + dy * dy <= reach * reach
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

/// whether agent `i` can bury a scatter-cache here (digging species, carrying food, outdoors on soft ground)
pub fn can_bury(sim: &Sim, i: usize) -> bool {
    let a = &sim.agents[i];
    if a.cargo == 0 || !a.body.t.dig || a.body.indoor.is_some() || a.body.mode != crate::body::Mode::Ground || a.body.on.is_some() || sim.solids.in_water(a.body.p) {
        return false;
    }
    let surf = sim.senses.surfaces.at(a.body.p);
    def().soft_surfaces.iter().any(|s| s == surf)
}

/// bury one portion of carried food into a long-lasting hidden scatter-cache on soft ground
pub fn bury_food(sim: &mut Sim, i: usize) -> bool {
    if !can_bury(sim, i) {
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
    let id = sim.agents[i].id;
    let indoor = sim.agents[i].body.indoor;
    sim.drops.push(DroppedFood { p, z, kcal, food, at: now, buried: true, owner, by: Some(id) });
    if sim.drops.len() > d.max_drops {
        let excess = sim.drops.len() - d.max_drops;
        sim.drops.drain(..excess);
    }
    sim.noises.push_back(Noise::new(p, indoor, crate::senses::def().sound.dig, now, id, NoiseKind::Action, owner, None, "rummage"));
    let aname = sim.agents[i].name.clone();
    sim.note(crate::act::actor_verb(&aname, "bury a food cache", "buries a food cache"));
    true
}

/// stash one portion of agent `i`'s carried food into its kingdom's physical seat cache (at the seat),
/// or bury a scatter-cache on soft ground if the species digs
pub fn stash_food(sim: &mut Sim, i: usize) -> bool {
    let d = def();
    if sim.agents[i].cargo == 0 {
        return false;
    }
    if let Some(k) = sim.agents[i].kingdom.filter(|&k| k < sim.kingdoms.len()) {
        if at_kingdom_seat(sim, i, k) && sim.kingdoms[k].stash < d.max_stash {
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
            award_prestige(sim, i, 1);
            let msg = format!("{} food for {kname} (cache {total})", crate::act::actor_verb(&aname, "cache", "caches"));
            if Some(i) == sim.player || (fresh_note && matches!(total, 3 | 8 | 16)) {
                sim.kingdoms[k].last_cache_note = Some(now);
                chronicle(sim, "cache", msg);
            } else {
                sim.note(msg);
            }
            return true;
        }
    }
    bury_food(sim, i)
}

/// eat one portion from kingdom `k`'s physical seat cache when at the seat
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
    sim.note(format!("{} from {kname}'s cache", crate::act::actor_verb(&aname, "eat", "eats")));
    true
}

/// a rival kingdom whose stocked seat cache agent `i` can currently reach to raid
pub fn rival_stash_near(sim: &Sim, i: usize) -> Option<usize> {
    let a = &sim.agents[i];
    let r2 = def().stash_reach_m * def().stash_reach_m;
    let p = a.body.p;
    (0..sim.kingdoms.len())
        .filter(|&k| Some(k) != a.kingdom && sim.kingdoms[k].stash > 0)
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

/// best reachable, risk-evaluated rival kingdom seat with a stocked food stash (for autonomous raiding)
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
            if k == my_k || sim.kingdoms[k].stash == 0 {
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

/// raid one portion from rival kingdom `rival`'s seat cache (either into cargo or eaten directly),
/// making noise and alerting nearby rival defenders
pub fn raid_stash(sim: &mut Sim, i: usize, rival: usize, carry: bool) -> bool {
    let d = def();
    let now = sim.now();
    if rival >= sim.kingdoms.len() || sim.kingdoms[rival].stash == 0 || sim.agents[i].kingdom == Some(rival) {
        return false;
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
    award_prestige(sim, i, 2);
    let aname = sim.agents[i].name.clone();
    let rname = name_of(&sim.layer, rival).to_string();
    let rv = crate::act::actor_verb(&aname, "raid", "raids");
    match my_k {
        Some(k) => {
            let my_name = name_of(&sim.layer, k).to_string();
            chronicle(sim, "raid", format!("{rv} {rname}'s cache for {my_name}"));
        }
        None => chronicle(sim, "raid", format!("{rv} {rname}'s cache")),
    }
    true
}

/// drop one carried food portion from agent `i` onto the ground (as a distraction or knocked loose)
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
    sim.drops.push(DroppedFood { p, z, kcal, food, at: now, buried: false, owner, by });
    if sim.drops.len() > d.max_drops {
        let excess = sim.drops.len() - d.max_drops;
        sim.drops.drain(..excess);
    }
    let drop_idx = sim.drops.len() - 1;
    let aname = sim.agents[i].name.clone();
    let drop_msg = if reason == "dropped" {
        crate::act::actor_verb(&aname, "drop a morsel of food", "drops a morsel of food")
    } else {
        format!("{} food ({reason})", crate::act::actor_verb(&aname, "drop", "drops"))
    };
    sim.note(drop_msg);
    if reason == "dropped" {
        distract_with_drop(sim, i, drop_idx);
    }
    true
}

/// distract nearby pursuing or hungry pets and wild animals with dropped food morsel `drop_idx`
pub fn distract_with_drop(sim: &mut Sim, dropper: usize, drop_idx: usize) {
    let Some(dr) = sim.drops.get(drop_idx).cloned() else { return };
    let d = def();
    let eat_row = crate::mind::def().activity.iter().position(|a| a.name == "eat");
    let dropper_id = sim.agents[dropper].id;
    let dropper_indoor = sim.agents[dropper].body.indoor;
    for j in 0..sim.agents.len() {
        if j == dropper || Some(j) == sim.player || !sim.agents[j].present || !sim.agents[j].has_mind {
            continue;
        }
        let o = &sim.agents[j];
        if o.body.t.person || o.body.indoor != dropper_indoor || geom::dist(o.body.p, dr.p) > d.bait_m {
            continue;
        }
        let pet = o.role == "dog" || o.role == "cat";
        let likes = o.body.t.diet.iter().any(|x| *x == dr.food) || (pet && (dr.food == "scraps" || dr.food == "pet_food"));
        let chasing = o.mind.react.as_ref().is_some_and(|r| r.at == dropper_id && matches!(r.does.as_str(), "chase" | "stalk" | "warn"));
        let wary_rival = o.kingdom.is_some() && o.kingdom != sim.agents[dropper].kingdom && o.vitals.hunger >= 0.15;
        let eat_at = crate::mind::def().activity.iter().find(|a| a.name == "eat").map_or(0.0, |a| a.at);
        if !likes || (!chasing && !wary_rival && o.vitals.hunger < eat_at) {
            continue;
        }
        let was_warn = o.mind.react.as_ref().is_some_and(|r| r.at == dropper_id && r.does == "warn");
        let name = o.name.clone();
        let o = &mut sim.agents[j];
        o.mind.react = None;
        o.mind.chase = None;
        o.mind.aware.remove(&dropper_id);
        o.mind.act = eat_row;
        o.mind.target = Some(Target::Drop(drop_idx));
        o.mind.walker = Some(Walker::new(dr.p, Gait::Walk));
        o.mind.until = None;
        if was_warn {
            sim.note(format!("{name} lowers its hackles for the offered food"));
        } else {
            sim.note(format!("{name} breaks off for the dropped food"));
        }
    }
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
}

/// trigger body `i`'s signature species defence (`spray`, `play_dead`, `curl`); returns true if
/// triggered. Used both when an animal is cornered and when a player triggers it actively.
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
        // share any active threat between kin so one alerts the other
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
    let okind = o.body.t.kind.replace('_', " ");
    let who = if o.name.is_empty() { okind } else { format!("{} ({okind})", o.name) };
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
        if sub.society_role == SocietyRole::Ruler {
            match o.body.t.kind.as_str() {
                "european_hedgehog" => "flattens its spines and yields the path to its leader",
                "eurasian_badger" => "dips its striped head in quiet deference to its leader",
                "red_fox" => "lowers its ears and brush, deferring to its leader",
                "red_squirrel" | "grey_squirrel" | "fox_squirrel" => "gives a soft chirp and steps aside for its leader",
                _ => "dips its head and yields the path to its leader",
            }
        } else if o.society_role == SocietyRole::Ruler {
            "holds its ground calmly, watching over the band"
        } else if sub.society_role == SocietyRole::Warden && o.society_role == SocietyRole::Forager {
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

/// subtle naturalistic nose/track impression for a wild animal player (never a quest arrow)
pub fn scent_impression(sim: &Sim, i: usize) -> Option<String> {
    let a = &sim.agents[i];
    if a.body.t.person || a.body.t.smell <= 0.0 {
        return None;
    }
    let now = sim.now();
    let p = a.body.p;
    let smell = a.body.t.smell;
    if let Some(k) = a.kingdom {
        if let Some(rk) = seat_contested(sim, k) {
            if let Some(seat) = sim.kingdom_seat(k) {
                let d = geom::dist(p, seat);
                if d <= smell * 3.0 {
                    return Some(format!("{} scent hangs heavy over your seat to the {} ({d:.0} m)", name_of(&sim.layer, rk), compass_to(p, seat)));
                }
            }
        }
    }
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
    // home-seat pull when carrying food back to stash in the kingdom larder
    if a.cargo > 0 {
        if let Some(k) = a.kingdom {
            if let Some(seat) = sim.kingdom_seat(k) {
                let d = geom::dist(p, seat);
                if d > def().stash_reach_m {
                    return Some(format!("home scent of {}'s seat draws you {} ({d:.0} m)", name_of(&sim.layer, k), compass_to(p, seat)));
                }
            }
        }
    }
    // food scent when hungry or with carrying room to forage for the kingdom cache
    if a.vitals.hunger >= 0.30 || (a.cargo == 0 && a.kingdom.is_some()) {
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
    if let Some(k) = a.kingdom {
        // stocked rival seat larder within extended scent range
        if let Some((d, rk, sp)) = (0..sim.kingdoms.len())
            .filter(|&rk| rk != k && sim.kingdoms[rk].stash > 0)
            .filter_map(|rk| sim.kingdom_seat(rk).map(|sp| (geom::dist(p, sp), rk, sp)))
            .filter(|(d, _, _)| *d > 4.0 && *d <= smell * 1.6)
            .min_by(|x, y| x.0.total_cmp(&y.0))
        {
            return Some(format!("rich scent of {}'s food cache drifts from the {} ({d:.0} m)", name_of(&sim.layer, rk), compass_to(p, sp)));
        }
        let life = def().mark_hours * Clock::hour_secs();
        if let Some((d, m)) = sim
            .marks
            .iter()
            .filter(|m| m.kingdom != k && m.strength_with(now, life) > 0.2)
            .map(|m| (geom::dist(p, m.p), m))
            .filter(|(d, _)| *d <= smell * 0.9)
            .min_by(|x, y| x.0.total_cmp(&y.0))
        {
            return Some(format!("fresh {} border scent {} ({d:.0} m)", name_of(&sim.layer, m.kingdom), compass_to(p, m.p)));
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
    // subtle warm scent of nearby active wildlife when nothing more urgent is on the wind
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

/// describe the territory a point lies in relative to `my_kingdom` (reflecting active scent claims)
pub fn turf_label(sim: &Sim, p: Pt, my_kingdom: Option<usize>) -> String {
    let base = kingdom_at(&sim.layer, p);
    let at_contested = base.filter(|&k| seat_contested(sim, k).is_some() && sim.kingdom_seat(k).is_some_and(|s| geom::dist(s, p) <= def().claim_radius_m));
    match (controller_at(sim, p), my_kingdom) {
        (Some(k), Some(me)) if at_contested == Some(me) => format!("{} (seat contested by {}!)", name_of(&sim.layer, me), name_of(&sim.layer, k)),
        (Some(k), Some(me)) if k == me && base != Some(me) => format!("{} (claimed turf)", name_of(&sim.layer, k)),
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
                Den { species: "red_fox".into(), kind: "earth".into(), p: [25.0, 0.0], z: 0.0, facing: [-1.0, 0.0], entrance: [0.3, 0.3], sleeps: 1, nursery: true, latrine: None, holes: vec![], from: String::new() },
            ],
            animals: vec![
                Animal { species: "raccoon".into(), sex: "female".into(), core: 0, dens: vec![0, 1], kingdom: Some(0) },
                Animal { species: "raccoon".into(), sex: "male".into(), core: 0, dens: vec![0, 1], kingdom: Some(0) },
                Animal { species: "red_fox".into(), sex: "female".into(), core: 2, dens: vec![2], kingdom: Some(1) },
            ],
            kingdoms: vec![
                Kingdom { name: "West Ward".into(), rings: west, members: 2, makeup: BTreeMap::from([("raccoon".into(), 2)]), seat: Some(0) },
                Kingdom { name: "East Ward".into(), rings: east, members: 1, makeup: BTreeMap::from([("red_fox".into(), 1)]), seat: Some(2) },
            ],
            things: vec![
                Thing { kind: "street_bin".into(), p: [-23.0, 0.0], z: 0.0, facing: None, home: None, from: String::new(), state: String::new(), stock: 0.0, range: 0.0, cone: 0.0, at: None },
            ],
            ..GameLayer::default()
        };
        (map, layer)
    }

    #[test]
    fn populate_uses_layer_animals_multi_dens_and_kingdoms() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(), // night in Japan (UTC+9 -> 00:00)
            seed: 7,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let sim = Sim::new(map, layer, spec).expect("sim");
        // 3 wild animals from layer.animals (including 2 sharing den 0!) + 1 player
        assert_eq!(sim.agents.len(), 4);
        assert_eq!(sim.agents[0].dens, vec![0, 1]);
        assert_eq!(sim.agents[0].kingdom, Some(0));
        assert_eq!(sim.agents[1].kingdom, Some(0));
        assert_eq!(sim.agents[2].kingdom, Some(1));
        assert_eq!(sim.agents[3].kingdom, Some(0)); // player in West Ward
        assert_eq!(seat_of(&sim.layer, 0), Some([-25.0, 0.0]));
    }

    #[test]
    fn scent_marking_overmarking_and_stash_loop() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 11,
            player: Some(Spawn { kind: "raccoon".into(), at: [-23.2, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.watch = true;
        // East Ward fox marks near border
        sim.agents[2].body.p = [-1.0, 0.0];
        assert!(deposit_mark(&mut sim, 2));
        assert_eq!(sim.kingdoms[1].marks_placed, 1);
        assert_eq!(active_marks_of(&sim, 1), 1);

        // Player moves to the same border spot and overmarks it via Command::Mark
        let p = sim.player.unwrap();
        sim.agents[p].body.p = [-0.5, 0.0];
        sim.step(&[Command::Mark]);
        assert_eq!(sim.kingdoms[0].overmarks, 1);
        assert_eq!(active_marks_of(&sim, 0), 1);
        assert_eq!(active_marks_of(&sim, 1), 0);
        assert_eq!(sim.marks.len(), 1);
        assert_eq!(sim.marks[0].kingdom, 0);

        // Carry from bin near seat, stash at seat, then drop & eat dropped food
        sim.agents[p].body.p = [-23.4, 0.0];
        sim.step(&[Command::Carry]);
        assert_eq!(sim.agents[p].cargo, 1);
        sim.step(&[Command::Stash]);
        assert_eq!(sim.agents[p].cargo, 0);
        assert_eq!(sim.kingdoms[0].stash, 1);

        // Carry another portion, drop it on the ground, then eat it off the ground
        sim.step(&[Command::Carry]);
        assert_eq!(sim.agents[p].cargo, 1);
        sim.agents[p].body.p = [-18.0, 0.0];
        sim.step(&[Command::Drop]);
        assert_eq!(sim.agents[p].cargo, 0);
        assert_eq!(sim.drops.len(), 1);
        sim.agents[p].vitals.hunger = 0.8;
        sim.agents[p].next_eat = 0.0;
        sim.step(&[Command::Eat]);
        assert!(sim.drops.is_empty());
        assert!(sim.agents[p].vitals.hunger < 0.8);
    }

    #[test]
    fn kin_rally_alarm_and_rival_skirmish() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 19,
            player: Some(Spawn { kind: "raccoon".into(), at: [-20.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.watch = true;
        // Place same-kingdom raccoon ally nearby and call out
        sim.agents[0].body.p = [-14.0, 0.0];
        sim.agents[0].mind.next_think = 0.0;
        sim.step(&[Command::Vocal]);
        // Step 1 second so ally thinks and hears the rally call
        for _ in 0..25 {
            sim.step(&[]);
        }
        assert!(sim.agents[0].mind.rally.is_some(), "same-kingdom kin should hear rally call");
        assert!(sim.kingdoms[0].rallies >= 1);

        // Place rival fox right in front of player carrying food and swipe it
        let p = sim.player.unwrap();
        sim.agents[p].body.p = [-5.0, 0.0];
        sim.agents[p].body.yaw = 0.0;
        sim.agents[2].body.p = [-4.4, 0.0];
        sim.agents[2].cargo = 1;
        sim.agents[2].cargo_kcal = 200.0;
        sim.agents[2].mind.nerve = 0.1;
        sim.step(&[Command::Swipe]);
        assert_eq!(sim.agents[2].cargo, 0, "swipe should knock rival's carried food loose");
        assert_eq!(sim.drops.len(), 1);
        assert!(sim.kingdoms[0].skirmishes >= 1);
        assert!(sim.agents[2].mind.threat.is_some());
    }

    #[test]
    fn replay_determinism_with_kingdom_commands() {
        let (map, layer) = two_kingdom_world();
        let (mj, gj) = (serde_json::to_string(&map).unwrap(), serde_json::to_string(&layer).unwrap());
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 42,
            player: Some(Spawn { kind: "raccoon".into(), at: [-23.4, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut rec = crate::replay::log::Recorder::new(&mj, &gj, spec).unwrap();
        rec.step(&[Command::Carry]);
        rec.step(&[Command::Mark]);
        rec.step(&[Command::Stash]);
        rec.step(&[Command::Vocal]);
        for _ in 0..60 {
            rec.step(&[]);
        }
        let h = rec.sim.hash();
        let replayed = crate::replay::log::replay(&mj, &gj, &rec.text()).unwrap();
        assert_eq!(replayed.hash(), h);
    }

    #[test]
    fn autonomous_kingdoms_patrol_mark_and_defend_turf() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(), // local midnight in Chiba (border_walk & gather active)
            seed: 99,
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.watch = true;
        // Put the East Ward fox right inside West Ward near a West Ward raccoon to test autonomous territorial chase
        sim.agents[0].body.p = [-10.0, 0.0];
        sim.agents[2].body.p = [-8.5, 0.0];
        sim.agents[2].cargo = 1;
        sim.agents[2].cargo_kcal = 200.0;
        // Seed awareness so they immediately spot each other on the next think
        let fox_id = sim.agents[2].id;
        sim.agents[0].mind.aware.insert(fox_id, 1.5);
        sim.agents[0].mind.next_think = 0.0;
        for _ in 0..80 {
            sim.step(&[]);
        }
        assert!(sim.kingdoms[0].skirmishes >= 1, "defender should autonomously chase & strike rival trespasser on home turf");
        assert!(!sim.drops.is_empty(), "strike should knock rival's carried food loose");
    }

    #[test]
    fn species_alias_normalization_and_player_den_assignment() {
        let (map, layer) = two_kingdom_world();
        for (alias, canonical) in [("fox", "red_fox"), ("opossum", "virginia_opossum"), ("skunk", "striped_skunk"), ("hedgehog", "european_hedgehog")] {
            let t = crate::mind::traits::Traits::of(alias, 2.0, 1.0).expect(alias);
            assert_eq!(t.kind, canonical);
        }
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 21,
            player: Some(Spawn { kind: "fox".into(), at: [-20.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        assert_eq!(sim.agents[p].body.t.kind, "red_fox");
        assert_eq!(sim.agents[p].kingdom, Some(0));
        assert_eq!(sim.agents[p].den, Some(0));
        assert!(sim.agents[p].dens.contains(&0));
    }

    #[test]
    fn dynamic_scent_claims_and_rival_stash_raiding() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 31,
            player: Some(Spawn { kind: "raccoon".into(), at: [-20.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.watch = true;
        let p = sim.player.unwrap();

        // Cross into East Ward and plant a scent mark: dynamically claims border turf
        sim.agents[p].body.p = [5.0, 0.0];
        assert_eq!(controller_at(&sim, [5.0, 0.0]), Some(1));
        sim.step(&[Command::Mark]);
        assert_eq!(controller_at(&sim, [5.0, 0.0]), Some(0));
        assert!(turf_label(&sim, [5.0, 0.0], Some(0)).contains("claimed turf"));
        assert_eq!(rank_of(&sim, 0), 1);

        // Stock East Ward's cache, sneak to East Ward's seat, and raid it into cargo
        sim.kingdoms[1].stash = 2;
        sim.kingdoms[1].stash_kcal = 250.0;
        let player_prestige_before = sim.agents[p].prestige;
        sim.agents[p].body.p = [24.0, 0.0];
        // Place East Ward fox within smell range to verify alert
        sim.agents[2].body.p = [15.0, 0.0];
        sim.step(&[Command::Carry]);
        assert_eq!(sim.agents[p].cargo, 1);
        assert_eq!(sim.kingdoms[1].stash, 1);
        assert_eq!(sim.kingdoms[0].raids, 1);
        assert!(sim.agents[p].prestige > player_prestige_before);
        assert!(sim.agents[2].mind.aware.get(&sim.agents[p].id).is_some_and(|w| *w >= def().alarm_aware));
    }

    #[test]
    fn species_defences_and_food_bait_distraction() {
        let (map, layer) = two_kingdom_world();
        // Skunk player sprays musk to repel a chasing rival fox
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 41,
            player: Some(Spawn { kind: "skunk".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map.clone(), layer.clone(), spec).expect("sim");
        sim.watch = true;
        let p = sim.player.unwrap();
        let pid = sim.agents[p].id;
        sim.agents[2].body.p = [-3.0, 0.0];
        sim.agents[2].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: pid, until: 100.0 });
        sim.step(&[Command::Threaten]);
        assert!(sim.noises.iter().any(|n| n.cue == "spray"), "skunk defence should emit spray cue");
        assert!(sim.agents[2].mind.react.is_none(), "spray should break off chaser");
        assert!(sim.agents[2].mind.threat.is_some(), "sprayed rival should flee");

        // Opossum plays dead and cancels chaser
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
        assert!(sim2.agents[2].mind.react.is_none(), "play_dead should make chaser lose interest");

        // Curled hedgehog reduces incoming contact damage and recoils onto attacker
        let spec3 = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 43,
            player: Some(Spawn { kind: "hedgehog".into(), at: [-5.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim3 = Sim::new(map.clone(), layer.clone(), spec3).expect("sim");
        let p3 = sim3.player.unwrap();
        sim3.agents[2].body.p = [-4.5, 0.0];
        sim3.step(&[Command::Threaten]);
        let (dmg, _) = resolve_defence_on_hit(&mut sim3, 2, p3);
        assert!(dmg < 0.5, "curled hedgehog should sharply reduce contact damage");
        assert!(sim3.agents[2].vitals.health < 1.0, "attacker should take spine recoil hurt");

        // Dropping food distracts a chasing rival fox into breaking off to eat the morsel
        let spec4 = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 44,
            player: Some(Spawn { kind: "raccoon".into(), at: [-10.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim4 = Sim::new(map, layer, spec4).expect("sim");
        let p4 = sim4.player.unwrap();
        let p4id = sim4.agents[p4].id;
        sim4.agents[p4].cargo = 1;
        sim4.agents[p4].cargo_kcal = 250.0;
        sim4.agents[2].body.p = [-7.0, 0.0];
        sim4.agents[2].mind.react = Some(crate::mind::Reaction { does: "chase".into(), at: p4id, until: 100.0 });
        sim4.step(&[Command::Drop]);
        assert!(sim4.agents[2].mind.react.is_none(), "dropped food should break off chaser");
        assert!(matches!(sim4.agents[2].mind.target, Some(Target::Drop(_))));
    }

    #[test]
    fn pack_courage_and_survival_den_healing() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 55,
            player: Some(Spawn { kind: "raccoon".into(), at: [-24.5, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        // Two same-kingdom raccoons stand beside player -> pack_factor > 1.0
        sim.agents[0].body.p = [-22.0, 0.0];
        sim.agents[1].body.p = [-21.0, 0.0];
        assert!(pack_factor(&sim, p) > 1.5);

        // Starvation drains health during live ticks
        sim.agents[p].vitals.hunger = 1.0;
        sim.agents[p].vitals.health = 0.8;
        let before_starve = sim.agents[p].vitals.health;
        for _ in 0..200 {
            sim.step(&[]);
        }
        assert!(sim.agents[p].vitals.health < before_starve, "starvation should drain health");

        // Fed & watered at friendly den heals faster than in the open
        sim.agents[p].vitals.hunger = 0.1;
        sim.agents[p].vitals.thirst = 0.1;
        sim.agents[p].vitals.health = 0.5;
        for _ in 0..200 {
            sim.step(&[]);
        }
        let healed_den = sim.agents[p].vitals.health - 0.5;
        assert!(healed_den > 0.0);
        sim.agents[p].body.p = [40.0, 40.0]; // away from den
        sim.agents[p].vitals.health = 0.5;
        for _ in 0..200 {
            sim.step(&[]);
        }
        let healed_open = sim.agents[p].vitals.health - 0.5;
        assert!(healed_den > healed_open * 2.0, "den shelter should accelerate healing");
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

    #[test]
    fn den_spawn_elevation_does_not_double_add_terrain() {
        let (mut map, mut layer) = two_kingdom_world();
        // Sloped plateau at z = 8.0 m; den.z is absolute elevation (8.0), just like crates/game/src/wildlife/dens.rs writes
        map.terrain = Some(map::schema::Terrain { cell: 20.0, x0: -80.0, y0: -80.0, nx: 9, ny: 9, z: vec![8.0; 81], ..Default::default() });
        for d in &mut layer.dens {
            d.z = 8.0;
        }
        let spec = Spec { start: "2026-06-15 15:00:00".into(), seed: 71, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.watch = true;
        for a in &mut sim.agents {
            a.vitals.hunger = 0.2;
            a.vitals.thirst = 0.2;
            assert!((a.body.z - 8.0).abs() < 0.05, "{} spawned at z={}, expected ~8.0", a.name, a.body.z);
            assert!(a.body.t.age >= 0.5 && a.body.t.age <= 6.0, "wild animal should have a natural seeded age, got {}", a.body.t.age);
        }
        for _ in 0..40 {
            sim.step(&[]);
        }
        for a in &sim.agents {
            assert_eq!(a.vitals.health, 1.0, "{} should not take spawn fall damage on elevated terrain", a.name);
        }
        assert!(!sim.journal.iter().any(|l| l.contains("landed from")));
    }

    #[test]
    fn contested_seat_claim_reclaim_and_autonomous_rally() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 81,
            player: Some(Spawn { kind: "raccoon".into(), at: [-20.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.watch = true;
        let p = sim.player.unwrap();
        // Put East Ward's fox near its seat so it notices and rallies when seat is claimed
        sim.agents[2].body.p = [20.0, 0.0];
        let fox_prestige_before = sim.agents[2].prestige;

        // Player sneaks to East Ward's seat [25.0, 0.0] and plants a scent mark
        sim.agents[p].body.p = [24.5, 0.0];
        assert!(crate::act::actions(&sim, p).iter().any(|(slot, _, hint)| *slot == "scent" && hint.contains("claim East Ward")));
        sim.step(&[Command::Mark]);
        assert_eq!(seat_contested(&sim, 1), Some(0));
        assert_eq!(sim.kingdoms[0].seats_claimed, 1);
        assert!(sim.noises.iter().any(|n| n.kind == NoiseKind::Call && n.kingdom == Some(1)), "seat claim should trigger autonomous defender rally call");

        // East Ward fox reclaims its own contested seat by overmarking
        sim.agents[2].body.p = [24.8, 0.0];
        assert!(deposit_mark(&mut sim, 2));
        assert_eq!(seat_contested(&sim, 1), None);
        assert!(sim.agents[2].prestige > fox_prestige_before, "reclaiming own seat should earn respect/prestige");
    }

    #[test]
    fn home_turf_advantage_and_buried_scatter_caches() {
        let (map, layer) = two_kingdom_world();
        // Red fox has dig = true; test home turf effective mass & burying scatter-cache away from seat
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 91,
            player: Some(Spawn { kind: "red_fox".into(), at: [-15.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map.clone(), layer.clone(), spec).expect("sim");
        sim.watch = true;
        let p = sim.player.unwrap();
        let eff_home = effective_mass(&sim, p);
        sim.agents[p].body.p = [15.0, 0.0]; // inside East Ward (rival turf)
        let eff_rival = effective_mass(&sim, p);
        assert!(eff_home > eff_rival * 1.15, "home turf should boost effective mass ({eff_home} vs {eff_rival})");

        // Bury a scatter-cache away from den on soft ground via Command::Stash
        sim.agents[p].body.p = [-12.0, 0.0];
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kcal = 220.0;
        sim.agents[p].vitals.hunger = 0.1;
        assert!(can_bury(&sim, p));
        assert!(crate::act::actions(&sim, p).iter().any(|(slot, cmd, hint)| *slot == "use" && *cmd == Command::Stash && hint.contains("bury")));
        sim.step(&[Command::Stash]);
        assert_eq!(sim.agents[p].cargo, 0);
        assert_eq!(sim.drops.len(), 1);
        assert!(sim.drops[0].buried);
        assert_eq!(sim.drops[0].owner, Some(0));

        // Rival digs up and eats the buried cache
        sim.agents[2].body.p = [-12.0, 0.0];
        sim.agents[2].vitals.hunger = 0.8;
        assert!(crate::act::eat_drop(&mut sim, 2, 0));
        assert!(sim.drops.is_empty());
        assert!(sim.agents[2].vitals.hunger < 0.8);

        // Non-digging species (raccoon) cannot bury away from its den
        let spec2 = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 92,
            player: Some(Spawn { kind: "raccoon".into(), at: [-12.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim2 = Sim::new(map, layer, spec2).expect("sim");
        let p2 = sim2.player.unwrap();
        sim2.agents[p2].cargo = 1;
        sim2.agents[p2].cargo_kcal = 200.0;
        assert!(!can_bury(&sim2, p2));
        sim2.step(&[Command::Stash]);
        assert_eq!(sim2.agents[p2].cargo, 1, "raccoon should not bury away from den");
    }

    #[test]
    fn flee_shelters_without_thrashing_and_dead_body_stops() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec { start: "2026-06-15 15:00:00".into(), seed: 95, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.watch = true;
        // Frighten agent 0 right beside its den and run 12 seconds: should start flee once, not thrash every second
        sim.agents[0].body.p = [-24.8, 0.0];
        sim.agents[0].mind.threat = Some(2);
        sim.agents[0].mind.hide_until = sim.now() + 120.0;
        sim.agents[0].mind.next_think = 0.0;
        for _ in 0..240 {
            sim.step(&[]);
        }
        let target_line = format!("{}: flee", sim.agents[0].name);
        let flee_starts = sim.journal.iter().filter(|l| l.contains(&target_line)).count();
        assert!(flee_starts <= 2, "sheltered fleeing animal should not thrash flee restarts (got {flee_starts})");

        // Dead body stops moving and displays play_dead pose
        sim.agents[2].vitals.health = 0.0;
        let dead_p = sim.agents[2].body.p;
        for _ in 0..40 {
            sim.step(&[]);
        }
        assert_eq!(sim.agents[2].body.p, dead_p);
        let dead_view = sim.views().into_iter().find(|v| v.id == sim.agents[2].id).unwrap();
        assert_eq!(dead_view.pose, "play_dead");
    }

    #[test]
    fn rulers_organic_roles_and_dynamic_succession() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec { start: "2026-06-15 15:00:00".into(), seed: 101, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        // Naturalistic names, not "species-idx"
        assert!(!sim.agents[0].name.starts_with("raccoon-"), "expected naturalistic name, got {}", sim.agents[0].name);
        // Each kingdom has an organically emerged ruler
        let r0 = sim.kingdoms[0].ruler.expect("West Ward ruler");
        let r1 = sim.kingdoms[1].ruler.expect("East Ward ruler");
        assert_eq!(sim.agents[r0 as usize].society_role, SocietyRole::Ruler);
        assert_eq!(sim.agents[r1 as usize].society_role, SocietyRole::Ruler);
        // Ruler presence boosts nearby kin effective mass
        let other = if r0 == 0 { 1 } else { 0 };
        sim.agents[r0 as usize].body.p = [-25.0, 0.0];
        sim.agents[other].body.p = [-22.0, 0.0];
        let eff_with_ruler = effective_mass(&sim, other);
        sim.agents[r0 as usize].body.p = [-55.0, 50.0];
        let eff_alone = effective_mass(&sim, other);
        assert!(eff_with_ruler > eff_alone * 1.2, "nearby ruler should boost kin effective mass");
        // When the ruler falls, another living member organically succeeds and is chronicled
        sim.agents[r0 as usize].vitals.health = 0.0;
        sim.step(&[]);
        assert_eq!(sim.kingdoms[0].ruler, Some(other as u32), "living kin should succeed fallen ruler");
        assert_eq!(sim.agents[other].society_role, SocietyRole::Ruler);
        assert!(sim.chronicle.iter().any(|e| e.kind == "ruler"), "succession should be recorded in chronicle");
    }

    #[test]
    fn personal_memory_warning_ignoring_greeting_and_food_gift() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 102,
            player: Some(Spawn { kind: "raccoon".into(), at: [10.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        let pid = sim.agents[p].id;
        // Player belongs to East Ward? Put player in West Ward (kingdom 0), facing East Ward fox (agent 2, kingdom 1)
        sim.agents[p].kingdom = Some(0);
        assert_eq!(attitude(&sim, 2, pid), Attitude::Warning);

        // Fox spots unfamiliar player near East Ward border (outside seat): issues a border stand-off warning first
        sim.agents[2].body.p = [5.0, 0.0];
        sim.agents[p].body.p = [10.0, 0.0];
        sim.agents[2].mind.aware.insert(pid, 1.5);
        sim.agents[2].mind.next_think = 0.0;
        sim.step(&[]);
        assert_eq!(sim.agents[2].mind.react.as_ref().map(|r| r.does.as_str()), Some("warn"), "unfamiliar trespasser should trigger border stand-off warning first");
        assert!(sim.kingdoms[1].standoffs >= 1);

        // Pushing right into the defender's face escalates the stand-off warning into a chase
        sim.agents[p].body.p = [6.5, 0.0];
        sim.agents[2].mind.next_think = 0.0;
        sim.step(&[]);
        sim.agents[2].mind.next_think = 0.0;
        sim.step(&[]);
        assert_eq!(sim.agents[2].mind.react.as_ref().map(|r| r.does.as_str()), Some("chase"), "ignoring warning and pushing close should escalate to chase");

        // Player drops food gift near fox and fox eats it -> trust rises into Ignoring (tolerant)
        sim.agents[2].mind.react = None;
        sim.agents[2].mind.warned = None;
        sim.agents[p].body.p = [5.5, 0.0];
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kcal = 200.0;
        sim.step(&[Command::Drop]);
        if !sim.drops.is_empty() {
            sim.agents[2].body.p = [5.5, 0.0];
            sim.agents[2].vitals.hunger = 0.8;
            sim.agents[2].next_eat = 0.0;
            assert!(crate::act::eat_drop(&mut sim, 2, 0));
        }
        assert_eq!(attitude(&sim, 2, pid), Attitude::Ignoring, "food gift should shift attitude from Warning -> Ignoring");

        // Tolerated neighbor is ignored on East Ward turf (no warn, no chase)
        sim.agents[2].body.p = [5.0, 0.0];
        sim.agents[p].body.p = [11.0, 0.0];
        sim.agents[2].mind.aware.insert(pid, 1.5);
        sim.agents[2].mind.next_think = 0.0;
        sim.step(&[]);
        assert!(sim.agents[2].mind.react.is_none(), "tolerant neighbor should be ignored peacefully");

        // Greeting shifts trust all the way into Greeting (friendly)
        sim.agents[p].body.p = [6.0, 0.0];
        sim.step(&[Command::Greet]);
        assert_eq!(attitude(&sim, 2, pid), Attitude::Greeting, "greeting a tolerant neighbor should shift attitude -> Greeting");
        assert!(sim.chronicle.iter().any(|e| e.kind == "bond"), "forming a cross-kingdom bond should be chronicled");
    }

    #[test]
    fn off_hours_concealed_den_sheltering_and_mixed_species_peace() {
        init_defs();
        let map = Map {
            meta: Meta { lat: 35.72776, lon: 139.88384, half_size: 80.0, label: "test".into(), ..Meta::default() },
            ..Map::default()
        };
        let west = vec![vec![[-60.0, -60.0], [60.0, -60.0], [60.0, 60.0], [-60.0, 60.0], [-60.0, -60.0]]];
        let layer = GameLayer {
            dens: vec![
                Den { species: "grey_squirrel".into(), kind: "drey".into(), p: [-10.0, 0.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.1, 0.1], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() },
                Den { species: "red_fox".into(), kind: "under".into(), p: [-8.0, 0.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.3, 0.3], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() },
                Den { species: "brown_rat".into(), kind: "burrow".into(), p: [-7.0, 0.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.1, 0.1], sleeps: 1, nursery: false, latrine: None, holes: vec![], from: String::new() },
            ],
            animals: vec![
                Animal { species: "grey_squirrel".into(), sex: "female".into(), core: 0, dens: vec![0], kingdom: Some(0) },
                Animal { species: "red_fox".into(), sex: "male".into(), core: 1, dens: vec![1], kingdom: Some(0) },
                Animal { species: "brown_rat".into(), sex: "female".into(), core: 2, dens: vec![2], kingdom: Some(0) },
            ],
            kingdoms: vec![
                Kingdom { name: "Shared Ward".into(), rings: west, members: 3, makeup: BTreeMap::from([("grey_squirrel".into(), 1), ("red_fox".into(), 1), ("brown_rat".into(), 1)]), seat: Some(1) },
            ],
            ..GameLayer::default()
        };
        // Midnight in Japan: diurnal squirrel sleeps inside concealed drey; nocturnal fox & rat are awake in the same kingdom
        let spec = Spec { start: "2026-06-15 15:00:00".into(), seed: 103, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        for _ in 0..40 {
            sim.step(&[]);
        }
        assert!(sim.agents[0].sheltered, "diurnal squirrel at concealed drey should shelter out of sight at midnight");
        assert!(!sim.views().iter().any(|v| v.id == sim.agents[0].id), "sheltered sleeper must not appear in rendered views");

        // Same-kingdom fox must NOT stalk or frighten its own kingdom's brown rat
        sim.agents[1].body.p = [-7.0, 0.0];
        sim.agents[2].body.p = [-6.0, 0.0];
        let rat_id = sim.agents[2].id;
        let fox_id = sim.agents[1].id;
        sim.agents[1].mind.aware.insert(rat_id, 2.0);
        sim.agents[2].mind.aware.insert(fox_id, 2.0);
        sim.agents[1].mind.next_think = 0.0;
        sim.agents[2].mind.next_think = 0.0;
        sim.step(&[]);
        assert_ne!(sim.agents[1].mind.react.as_ref().map(|r| r.does.as_str()), Some("stalk"), "fox must not stalk same-kingdom rat");
        assert!(sim.agents[2].mind.threat.is_none(), "rat must not fear same-kingdom fox");
    }

    #[test]
    fn risk_aware_home_turf_foraging_and_cross_border_scarcity() {
        let (map, mut layer) = two_kingdom_world();
        // Add a safe home bin on West Ward and a closer bin on East Ward (rival turf) + a dangerous bin right beside home
        layer.things = vec![
            Thing { kind: "street_bin".into(), p: [-20.0, 0.0], z: 0.0, facing: None, home: None, from: String::new(), state: String::new(), stock: 0.0, range: 0.0, cone: 0.0, at: None }, // 0: West Ward (will be danger-marked)
            Thing { kind: "street_bin".into(), p: [-32.0, 0.0], z: 0.0, facing: None, home: None, from: String::new(), state: String::new(), stock: 0.0, range: 0.0, cone: 0.0, at: None }, // 1: West Ward safe
            Thing { kind: "street_bin".into(), p: [18.0, 0.0], z: 0.0, facing: None, home: None, from: String::new(), state: String::new(), stock: 0.0, range: 0.0, cone: 0.0, at: None },  // 2: East Ward (rival turf, beyond base 30m smell from -22)
        ];
        let spec = Spec { start: "2026-06-15 15:00:00".into(), seed: 104, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.agents[0].body.p = [-22.0, 0.0];
        sim.agents[0].vitals.hunger = 0.5;
        // Mark thing 0's area as a remembered danger spot for West Ward -> raccoon avoids thing 0 and picks safe home thing 1
        let until = sim.now() + 3600.0;
        record_danger(&mut sim, 0, [-20.0, 0.0], until, 1.5);
        assert_eq!(crate::act::find_food(&mut sim, 0), Some(Target::Thing(1)), "forager should avoid dangerous spot and pick safe home-turf food");

        // Deplete all West Ward food -> hungry forager expands search across border to East Ward bin (thing 2, 40 m away)
        sim.things[0].food = 0;
        sim.things[1].food = 0;
        sim.agents[0].vitals.hunger = 0.75;
        assert_eq!(crate::act::find_food(&mut sim, 0), Some(Target::Thing(2)), "scarcity on home turf should push hungry forager across border");
    }

    #[test]
    fn indoor_things_isolated_and_elevated_outdoor_things_reachable() {
        let (mut map, mut layer) = two_kingdom_world();
        // Elevated 12 m plateau terrain with an indoor worktop (building 0) right beside an outdoor home_bin
        map.terrain = Some(map::schema::Terrain { cell: 20.0, x0: -80.0, y0: -80.0, nx: 9, ny: 9, z: vec![12.0; 81], ..Default::default() });
        map.interiors = vec![map::layers::Interior { building: 0, levels: vec![], filled_by: String::new() }];
        for d in &mut layer.dens {
            d.z = 12.0;
        }
        layer.things = vec![
            // Thing 0: indoor worktop inside building 0 at [-24.5, 0.0] (right beside outdoor animal)
            Thing { kind: "worktop".into(), p: [-24.5, 0.0], z: 12.0, facing: None, home: None, from: "interior:0/0/furniture:0".into(), state: String::new(), stock: 0.5, range: 0.0, cone: 0.0, at: None },
            // Thing 1: outdoor home_bin on the 12 m plateau at [-22.0, 0.0]
            Thing { kind: "home_bin".into(), p: [-22.0, 0.0], z: 12.0, facing: None, home: None, from: String::new(), state: String::new(), stock: 1.0, range: 0.0, cone: 0.0, at: None },
        ];
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 105,
            player: Some(Spawn { kind: "brown_rat".into(), at: [-24.4, 0.0], age: 2.0, name: "rat".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        assert_eq!(sim.things[0].indoor, Some(0), "interior worktop must be tagged indoor");
        assert_eq!(sim.things[1].indoor, None, "home_bin must remain outdoor");
        // Outdoor rat right next to indoor worktop cannot eat it through the wall, and finds the elevated outdoor home_bin instead
        assert!(!crate::act::eat(&mut sim, p, 0), "outdoor animal must not eat indoor worktop through a wall");
        assert_eq!(crate::act::find_food(&mut sim, p), Some(Target::Thing(1)), "climbing rat should find elevated outdoor home_bin");
        // Moving beside the elevated outdoor home_bin lets the rat eat from it
        sim.agents[p].body.p = [-22.0, 0.0];
        assert!(crate::act::eat(&mut sim, p, 1), "climbing rat should reach outdoor home_bin on elevated terrain");
    }

    #[test]
    fn diurnal_active_hours_routines_and_mixed_schedule_gathering() {
        init_defs();
        let map = Map {
            meta: Meta { lat: 35.17472, lon: 128.56011, half_size: 80.0, label: "test".into(), ..Meta::default() },
            ..Map::default()
        };
        let west = vec![vec![[-60.0, -60.0], [60.0, -60.0], [60.0, 60.0], [-60.0, 60.0], [-60.0, -60.0]]];
        let layer = GameLayer {
            dens: vec![
                Den { species: "red_squirrel".into(), kind: "drey".into(), p: [-10.0, 0.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.1, 0.1], sleeps: 2, nursery: true, latrine: None, holes: vec![], from: String::new() },
                Den { species: "brown_rat".into(), kind: "burrow".into(), p: [-10.5, 0.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.1, 0.1], sleeps: 2, nursery: false, latrine: None, holes: vec![], from: String::new() },
            ],
            animals: vec![
                Animal { species: "red_squirrel".into(), sex: "female".into(), core: 0, dens: vec![0], kingdom: Some(0) },
                Animal { species: "red_squirrel".into(), sex: "male".into(), core: 0, dens: vec![0], kingdom: Some(0) },
                Animal { species: "brown_rat".into(), sex: "female".into(), core: 1, dens: vec![1], kingdom: Some(0) },
                Animal { species: "brown_rat".into(), sex: "male".into(), core: 1, dens: vec![1], kingdom: Some(0) },
            ],
            kingdoms: vec![
                Kingdom { name: "Mixed Ward".into(), rings: west, members: 4, makeup: BTreeMap::from([("red_squirrel".into(), 2), ("brown_rat".into(), 2)]), seat: Some(0) },
            ],
            ..GameLayer::default()
        };
        // Local solar noon in South Korea (~03:25 UTC -> ~12:00 local): diurnal squirrels gather & patrol, nocturnal rats shelter
        let day_spec = Spec { start: "2026-06-15 03:28:00".into(), seed: 106, ..Spec::default() };
        let mut day_sim = Sim::new(map.clone(), layer.clone(), day_spec).expect("day sim");
        for a in &mut day_sim.agents {
            a.vitals.hunger = 0.0;
            a.vitals.thirst = 0.0;
        }
        for _ in 0..80 {
            day_sim.step(&[]);
        }
        assert!(day_sim.agents[2].sheltered && day_sim.agents[3].sheltered, "nocturnal rats should shelter during midday");
        assert!(!day_sim.agents[0].sheltered && !day_sim.agents[1].sheltered, "diurnal squirrels should be awake during midday");
        assert!(day_sim.kingdoms[0].gatherings >= 1, "diurnal squirrels should hold midday gatherings via active_hours");

        // Local midnight (~15:28 UTC): force diurnal squirrel as ruler (asleep) -> awake nocturnal rats STILL hold a gathering!
        let night_spec = Spec { start: "2026-06-15 15:28:00".into(), seed: 107, ..Spec::default() };
        let mut night_sim = Sim::new(map, layer, night_spec).expect("night sim");
        for a in &mut night_sim.agents {
            a.vitals.hunger = 0.0;
            a.vitals.thirst = 0.0;
        }
        night_sim.agents[0].society_role = SocietyRole::Ruler;
        night_sim.kingdoms[0].ruler = Some(night_sim.agents[0].id);
        for _ in 0..80 {
            night_sim.step(&[]);
        }
        assert!(night_sim.agents[0].sheltered, "diurnal ruler should be sheltered at midnight");
        assert!(night_sim.kingdoms[0].gatherings >= 1, "awake nocturnal kin should still gather when diurnal ruler sleeps");
    }

    #[test]
    fn mammalian_scent_home_ward_defence_tracks_and_impressions() {
        init_defs();
        let map = Map {
            meta: Meta { lat: 35.72776, lon: 139.88384, half_size: 80.0, label: "test".into(), ..Meta::default() },
            ..Map::default()
        };
        let west = vec![vec![[-60.0, -60.0], [0.0, -60.0], [0.0, 60.0], [-60.0, 60.0], [-60.0, -60.0]]];
        let east = vec![vec![[0.0, -60.0], [60.0, -60.0], [60.0, 60.0], [0.0, 60.0], [0.0, -60.0]]];
        let layer = GameLayer {
            dens: vec![
                Den { species: "brown_rat".into(), kind: "burrow".into(), p: [-20.0, 0.0], z: 0.0, facing: [1.0, 0.0], entrance: [0.1, 0.1], sleeps: 1, nursery: true, latrine: None, holes: vec![], from: String::new() },
                Den { species: "brown_rat".into(), kind: "burrow".into(), p: [20.0, 0.0], z: 0.0, facing: [-1.0, 0.0], entrance: [0.1, 0.1], sleeps: 1, nursery: true, latrine: None, holes: vec![], from: String::new() },
            ],
            animals: vec![
                Animal { species: "brown_rat".into(), sex: "male".into(), core: 0, dens: vec![0], kingdom: Some(0) },
                Animal { species: "brown_rat".into(), sex: "female".into(), core: 1, dens: vec![1], kingdom: Some(1) },
            ],
            kingdoms: vec![
                Kingdom { name: "West Ward".into(), rings: west, members: 1, makeup: BTreeMap::from([("brown_rat".into(), 1)]), seat: Some(0) },
                Kingdom { name: "East Ward".into(), rings: east, members: 1, makeup: BTreeMap::from([("brown_rat".into(), 1)]), seat: Some(1) },
            ],
            ..GameLayer::default()
        };
        let spec = Spec { start: "2026-06-15 15:00:00".into(), seed: 108, ..Spec::default() };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        // Place East Ward rat inside West Ward facing away, 3.5 m from West Ward rat in total starlight darkness
        sim.agents[0].body.t.mass = 0.4;
        sim.agents[1].body.t.mass = 0.4;
        sim.agents[0].body.p = [-10.0, 0.0];
        sim.agents[0].body.yaw = std::f64::consts::PI; // facing away from intruder
        sim.agents[1].body.p = [-6.5, 0.0];
        // Even if intruder drops a scent mark right inside West Ward (flipping controller_at -> 1), West Ward still defends its home ward
        assert!(deposit_mark(&mut sim, 1));
        assert_eq!(controller_at(&sim, [-6.5, 0.0]), Some(1));
        assert!(defends_at(&sim, 0, [-6.5, 0.0]), "kingdom must still defend its home ward after a rival overmarks it");
        // Step 3 seconds: West Ward rat smells intruder in darkness and issues a border stand-off warning!
        for _ in 0..60 {
            sim.step(&[]);
        }
        let rat1_id = sim.agents[1].id;
        assert!(sim.agents[0].mind.aware.get(&rat1_id).is_some_and(|&w| w >= 1.0), "low-acuity rat should smell nearby rival in darkness");
        assert!(sim.kingdoms[0].standoffs >= 1, "defender should warn rival inside its home ward even after rival marked there");
        // Unspoken body-language impression reflects border warning
        sim.agents[0].mind.react = Some(crate::mind::Reaction { does: "warn".into(), at: rat1_id, until: sim.now() + 10.0 });
        let imp = impression(&sim, 0, 1);
        assert!(imp.contains("warning") && imp.contains("West Ward"), "unexpected impression: {imp}");
        // Moving outdoors leaves fading paw-track traces
        sim.agents[0].body.p = [-20.0, 0.0];
        record_track(&mut sim, 0);
        sim.agents[0].body.p = [-12.0, 0.0];
        record_track(&mut sim, 0);
        assert!(sim.tracks.len() >= 2, "outdoor travel should leave fading paw tracks");
    }

    #[test]
    fn sheltered_flee_expires_cleanly_and_peace_offering_breaks_standoff() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 109,
            player: Some(Spawn { kind: "raccoon".into(), at: [-20.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        // Player starts comfortably fed & watered, not near-starving
        assert!(sim.agents[p].vitals.hunger <= 0.3 && sim.agents[p].vitals.thirst <= 0.3);

        // Animal 0 flees into concealed den 0; once hide_until passes, threat clears even while sheltered
        sim.agents[0].body.p = [-25.0, 0.0];
        sim.agents[0].mind.threat = Some(sim.agents[2].id);
        sim.agents[0].mind.hide_until = sim.now() + 2.0;
        sim.agents[0].sheltered = true;
        sim.agents[0].mind.next_think = 0.0;
        for _ in 0..80 {
            sim.step(&[]);
        }
        assert!(sim.agents[0].mind.threat.is_none(), "sheltered animal must clear expired threat instead of looping flee forever");
        assert!(!sim.agents[0].sheltered, "active nocturnal animal should emerge once threat expires");

        // Wary rival warning the player lowers hackles and eats a dropped peace offering
        sim.agents[p].body.p = [5.0, 0.0];
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kcal = 300.0;
        sim.agents[2].body.p = [9.0, 0.0];
        sim.agents[2].vitals.hunger = 0.25;
        sim.agents[2].mind.react = Some(crate::mind::Reaction { does: "warn".into(), at: sim.agents[p].id, until: sim.now() + 10.0 });
        sim.step(&[Command::Drop]);
        assert!(sim.agents[2].mind.react.is_none(), "wary rival should break off warning for dropped peace offering");
        assert!(matches!(sim.agents[2].mind.target, Some(crate::mind::Target::Drop(_))));

        // Naturalistic scent impression points hungry wild player toward edible food
        sim.agents[p].body.p = [-15.0, 0.0];
        sim.agents[p].vitals.hunger = 0.6;
        let scent = scent_impression(&sim, p).expect("hungry wild player should catch scent of nearby bin");
        assert!(scent.contains("scraps") && scent.contains("west"), "unexpected scent impression: {scent}");
    }

    #[test]
    fn physical_seat_cache_and_player_role_progression() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 110,
            player: Some(Spawn { kind: "raccoon".into(), at: [-10.0, 10.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        // Player is standing at secondary den 1 ([-10, 10]), NOT at kingdom seat 0 ([-25, 0])
        assert!(at_friendly_den(&sim, p));
        assert!(!at_kingdom_seat(&sim, p, 0));
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kcal = 250.0;
        // Raccoon (non-digger) cannot teleport-stash into the kingdom seat cache from a secondary den
        assert!(!stash_food(&mut sim, p));
        assert_eq!(sim.kingdoms[0].stash, 0);
        // Walking to the physical seat lets the player cache food and draw from the cache
        sim.agents[p].body.p = [-24.5, 0.0];
        assert!(at_kingdom_seat(&sim, p, 0));
        assert!(stash_food(&mut sim, p));
        assert_eq!(sim.kingdoms[0].stash, 1);
        sim.agents[p].body.p = [-10.0, 10.0];
        sim.agents[p].vitals.hunger = 0.8;
        assert!(!eat_from_stash(&mut sim, p), "cannot eat from kingdom seat cache remotely at secondary den");
        sim.agents[p].body.p = [-24.5, 0.0];
        assert!(eat_from_stash(&mut sim, p), "should eat from kingdom seat cache at the seat");

        // Earning prestige organically promotes a wild player from forager -> warden -> ruler
        assert_eq!(sim.agents[p].society_role, SocietyRole::Forager);
        award_prestige(&mut sim, p, 14);
        assert_eq!(sim.agents[p].society_role, SocietyRole::Warden);
        assert!(sim.chronicle.iter().any(|e| e.kind == "role"));
        award_prestige(&mut sim, p, 20);
        assert_eq!(sim.agents[p].society_role, SocietyRole::Ruler);
        assert_eq!(sim.kingdoms[0].ruler, Some(sim.agents[p].id));
    }

    #[test]
    fn duplicate_home_bins_folded_and_insectivore_web_seeded() {
        let (mut map, mut layer) = two_kingdom_world();
        // Add a mature tree and 6 co-located apartment home_bins at the exact same doorway
        map.trees.push(
            serde_json::from_str(r#"{"p":[10.0,10.0],"height":10.0,"crown":5.0,"crown_base":3.0,"leaf":"","species":"","trunk":0.4,"source":"","inferred":false}"#).unwrap(),
        );
        layer.things.clear();
        for _ in 0..6 {
            layer.things.push(Thing { kind: "home_bin".into(), p: [-20.0, 0.0], z: 0.0, facing: None, home: None, from: String::new(), state: String::new(), stock: 1.0, range: 0.0, cone: 0.0, at: None });
        }
        let spec = Spec { start: "2026-06-15 15:00:00".into(), seed: 111, ..Spec::default() };
        let sim = Sim::new(map, layer, spec).expect("sim");
        let active_bins = sim.things.iter().filter(|t| t.active && t.kind == "home_bin").count();
        assert_eq!(active_bins, 1, "co-located apartment home_bins should fold to one active bin");
        assert!(sim.things.iter().any(|t| t.active && t.kind == "shrub_forage"), "sparse natural invertebrate forage should be seeded under trees when absent");
        assert!(sim.things.iter().any(|t| t.active && t.kind == "tree_mast"), "sparse tree mast should be seeded under mature trees when absent");
    }

    #[test]
    fn brushing_wall_without_climb_intent_slides_cleanly() {
        let (mut map, layer) = two_kingdom_world();
        // Add a brick building right beside x = 0
        map.buildings.push(map::schema::Building {
            rings: vec![vec![[0.0, -5.0], [10.0, -5.0], [10.0, 5.0], [0.0, 5.0], [0.0, -5.0]]],
            eave: 12.0,
            ridge: 12.0,
            wall_material: "brick".into(),
            ..Default::default()
        });
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 112,
            bare: true,
            spawns: vec![Spawn { kind: "brown_rat".into(), at: [-0.2, 0.0], age: 2.0, name: "rat".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        // Walking diagonally along the brick wall with jump=false should slide rather than latch into Mode::Climb
        let intent = crate::body::Intent { dir: [0.3, 0.95], gait: Some(Gait::Walk), jump: false, drop: false, enter: false };
        for _ in 0..10 {
            let _ = crate::body::step(&mut sim.agents[0].body, &intent, &sim.solids, sim.clock.dt);
        }
        assert_eq!(sim.agents[0].body.mode, crate::body::Mode::Ground, "walking past a brick wall without climb intent should stay grounded");
        // With explicit jump/climb intent into the wall, the rat climbs immediately
        let climb = crate::body::Intent { dir: [1.0, 0.0], gait: Some(Gait::Walk), jump: true, drop: false, enter: false };
        for _ in 0..5 {
            let _ = crate::body::step(&mut sim.agents[0].body, &climb, &sim.solids, sim.clock.dt);
        }
        assert!(matches!(sim.agents[0].body.mode, crate::body::Mode::Climb { .. }), "explicit climb intent should engage wall climbing");
    }

    #[test]
    fn skip_returns_away_agents_and_cargo_pulls_toward_home_seat() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 113,
            player: Some(Spawn { kind: "raccoon".into(), at: [10.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        // Put player in West Ward carrying food away from seat -> scent impression guides home
        sim.agents[p].kingdom = Some(0);
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kcal = 250.0;
        let home_scent = scent_impression(&sim, p).expect("carrying food should catch home seat scent");
        assert!(home_scent.contains("West Ward") && home_scent.contains("west"), "unexpected home scent: {home_scent}");

        // Away agent with mind.until must come back after Sim::skip instead of vanishing permanently
        sim.agents[0].present = false;
        sim.agents[0].mind.until = Some(sim.now() + 600.0);
        sim.skip(1200.0, |_| false);
        assert!(sim.agents[0].present, "away agent should return once its away timer passes during skip()");

        // Active contest overmarking bypasses the routine cooldown after the 15 s floor
        sim.agents[2].body.p = [8.0, 0.0];
        assert!(deposit_mark(&mut sim, 2));
        sim.agents[p].body.p = [8.0, 0.0];
        sim.agents[p].next_mark = sim.now() + 50.0; // > 15 s after previous mark, still inside 120 s routine cooldown
        assert!(can_mark_here(&sim, p), "overmarking a rival mark should be allowed after the 15 s floor");
        assert!(deposit_mark(&mut sim, p));
    }

    #[test]
    fn wave11_ruler_deference_kin_gift_and_ai_overmark_pacing() {
        let (map, layer) = two_kingdom_world();
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 114,
            player: Some(Spawn { kind: "raccoon".into(), at: [-20.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        // Routine AI border overmarking respects full cooldown (prevents border ping-pong), while player still gets snappy contest override
        sim.agents[2].body.p = [8.0, 0.0];
        assert!(deposit_mark(&mut sim, 2));
        sim.agents[0].body.p = [8.0, 0.0];
        sim.agents[0].next_mark = sim.now() + 50.0;
        assert!(!can_mark_here(&sim, 0), "AI routine border overmark must respect full mark cooldown");

        // Sharing food with same-kingdom kin builds respect (prestige)
        let before_p = sim.agents[p].prestige;
        sim.agents[p].body.p = [-22.0, 0.0];
        sim.agents[p].cargo = 1;
        sim.agents[p].cargo_kcal = 250.0;
        sim.step(&[Command::Drop]);
        assert!(!sim.drops.is_empty());
        sim.agents[0].body.p = [-22.0, 0.0];
        sim.agents[0].vitals.hunger = 0.7;
        sim.agents[0].next_eat = 0.0;
        assert!(crate::act::eat_drop(&mut sim, 0, 0));
        assert!(sim.agents[p].prestige > before_p, "sharing food with kin should earn quiet respect");

        // When player rises to Ruler, kin express naturalistic deference in body-language impressions
        sim.agents[p].society_role = SocietyRole::Ruler;
        sim.agents[0].society_role = SocietyRole::Forager;
        sim.agents[0].mind.react = None;
        sim.agents[0].mind.threat = None;
        let imp = impression(&sim, 0, p);
        assert!(imp.contains("leader"), "kin should express deference to their leader, got: {imp}");

        // Unique naturalistic names across 100+ animals without fake "Young" age prefixes
        let names: std::collections::BTreeSet<String> = (0..100).map(|idx| wild_name("brown_rat", idx, 1)).collect();
        assert_eq!(names.len(), 100, "first 100 animals should have unique names");
        assert!(names.iter().all(|n| !n.starts_with("Young ")), "names should not use age-inaccurate Young prefix");
    }

    #[test]
    fn wave12_actions_grammar_skip_restock_and_clean_prompts() {
        let (map, mut layer) = two_kingdom_world();
        // place an empty wheeled bin right beside the player
        layer.things.push(Thing { kind: "home_bin".into(), p: [-20.0, 0.5], z: 0.0, ..Thing::default() });
        let spec = Spec {
            start: "2026-06-15 15:00:00".into(),
            seed: 120,
            player: Some(Spawn { kind: "red_fox".into(), at: [-20.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        sim.watch = true;
        let p = sim.player.unwrap();
        let bin_idx = sim.things.iter().position(|t| t.kind == "home_bin").unwrap();

        // 1. Empty wheeled bin does not offer a distracting Knock prompt
        sim.things[bin_idx].food = 0;
        let acts_empty = crate::act::actions(&sim, p);
        assert!(!acts_empty.iter().any(|(s, _, _)| *s == "knock"), "empty bin should not offer Knock prompt");

        // 2. Stocked bin uses naturalistic label ("wheeled bin"), and after eating, Eat prompt respects cooldown
        sim.things[bin_idx].food = 2;
        let acts_full = crate::act::actions(&sim, p);
        let eat_hint = acts_full.iter().find(|(s, _, _)| *s == "use").map(|(_, _, h)| h.as_str()).unwrap_or("");
        assert!(eat_hint.contains("wheeled bin"), "expected naturalistic thing label, got: {eat_hint}");
        sim.step(&[Command::Eat]);
        assert!(sim.journal.iter().any(|l| l.contains("you eat from the wheeled bin")), "expected clean second-person grammar: {:?}", sim.journal);
        let acts_cd = crate::act::actions(&sim, p);
        assert!(!acts_cd.iter().any(|(_, c, _)| *c == Command::Eat), "Eat prompt must be hidden during eat cooldown");

        // 3. Fresh own mark hides redundant Mark territory prompt
        sim.agents[p].body.p = [-30.0, 0.0];
        assert!(deposit_mark(&mut sim, p));
        sim.agents[p].next_mark = 0.0;
        let acts_marked = crate::act::actions(&sim, p);
        assert!(!acts_marked.iter().any(|(s, _, _)| *s == "scent"), "fresh friendly mark should suppress redundant Mark prompt");

        // 4. Sim::skip() triggers daily restock across restock_hour (18:00 local)
        sim.things[bin_idx].food = 0;
        sim.skip(20.0 * Clock::hour_secs(), |_| false);
        assert!(sim.things[bin_idx].food > 0, "Sim::skip crossing restock_hour should replenish food");
    }
}
