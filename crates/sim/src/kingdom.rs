//! Living wildlife kingdoms: territory scent marks, border contests, food caches at kingdom
//! seats, shared threat/shun memory, and kingdom standings. All runtime state for kingdoms lives
//! here (one path, replacing standalone shun tables); values in `defs/sim/kingdom.toml`.

use crate::clock::Clock;
use crate::geom::{self, Pt};
use crate::world::Sim;
use map::game::GameLayer;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub mark_hours: f64,
    pub mark_cooldown_s: f64,
    pub contest_m: f64,
    pub max_marks: usize,
    pub mark_smell_scale: f64,
    pub stash_reach_m: f64,
    pub max_stash: u32,
    pub drop_hours: f64,
    pub max_drops: usize,
    pub mark_gain: i32,
    pub overmark_gain: i32,
    pub overmark_loss: i32,
    pub skirmish_gain: i32,
    pub skirmish_loss: i32,
    pub stash_gain: i32,
    pub challenge_mass_ratio: f64,
    pub bold_mass_ratio: f64,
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
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/kingdom")
}

/// runtime state for one kingdom of the game layer
#[derive(Clone, Debug, Default, Serialize)]
pub struct KingdomState {
    /// things this kingdom shuns, until when (game time s)
    #[serde(skip)]
    pub shun: BTreeMap<usize, f64>,
    /// food portions cached at the kingdom's seat and kcal per portion
    pub stash: u32,
    pub stash_kcal: f64,
    /// territorial standing: grows on marking, overmarking, stashing, and driving off rivals
    pub influence: i32,
    pub marks_placed: u32,
    pub overmarks: u32,
    pub skirmishes: u32,
    pub rallies: u32,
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
    pub fn strength(&self, now: f64) -> f64 {
        let life = def().mark_hours * Clock::hour_secs();
        if life <= 0.0 {
            return 0.0;
        }
        (1.0 - (now - self.at).max(0.0) / life).clamp(0.0, 1.0)
    }
}

/// a portion of food dropped onto the ground (by a player/animal or knocked loose in a chase)
#[derive(Clone, Debug, Serialize)]
pub struct DroppedFood {
    pub p: Pt,
    pub z: f64,
    pub kcal: f64,
    pub food: String,
    pub at: f64,
}

/// whether point `p` lies inside any polygon ring set (outer ring with optional holes)
pub fn in_rings(p: Pt, rings: &[Vec<Pt>]) -> bool {
    let Some(outer) = rings.first() else { return false };
    if !geom::inside(p, &geom::open_ring(outer)) {
        return false;
    }
    !rings.iter().skip(1).any(|hole| geom::inside(p, &geom::open_ring(hole)))
}

/// the kingdom whose territory contains `p`, if any
pub fn kingdom_at(layer: &GameLayer, p: Pt) -> Option<usize> {
    layer.kingdoms.iter().position(|k| in_rings(p, &k.rings))
}

/// a kingdom's display name
pub fn name_of(layer: &GameLayer, k: usize) -> &str {
    layer.kingdoms.get(k).map_or("wild", |x| x.name.as_str())
}

/// the seat point of kingdom `k`: its designated seat den, else a den inside it, else its ring centre
pub fn seat_of(layer: &GameLayer, k: usize) -> Option<Pt> {
    let kg = layer.kingdoms.get(k)?;
    if let Some(d) = kg.seat.and_then(|i| layer.dens.get(i)) {
        return Some(d.p);
    }
    if let Some(d) = layer.dens.iter().find(|d| in_rings(d.p, &kg.rings)) {
        return Some(d.p);
    }
    let ring = geom::open_ring(kg.rings.first()?);
    let n = ring.len().max(1) as f64;
    Some(ring.iter().fold([0.0, 0.0], |s, p| geom::add(s, geom::mul(*p, 1.0 / n))))
}

/// prune expired scent marks and spoiled dropped food
pub fn prune(sim: &mut Sim) {
    let now = sim.now();
    let mark_life = def().mark_hours * Clock::hour_secs();
    let drop_life = def().drop_hours * Clock::hour_secs();
    sim.marks.retain(|m| now - m.at < mark_life);
    sim.drops.retain(|d| now - d.at < drop_life);
}

/// whether kingdom `k` currently shuns thing `thing_idx`
pub fn is_shunned(sim: &Sim, k: usize, thing_idx: usize) -> bool {
    sim.kingdoms.get(k).and_then(|st| st.shun.get(&thing_idx)).is_some_and(|u| *u > sim.now())
}

/// record that kingdom `k` shuns thing `thing_idx` until `until`
pub fn shun(sim: &mut Sim, k: usize, thing_idx: usize, until: f64) {
    if let Some(st) = sim.kingdoms.get_mut(k) {
        let entry = st.shun.entry(thing_idx).or_insert(0.0);
        *entry = entry.max(until);
    }
}

/// deposit a territory scent mark at agent `i`'s position; overmarks any rival mark within
/// `contest_m`, shifts kingdom influence, and alerts nearby rivals
pub fn deposit_mark(sim: &mut Sim, i: usize) -> bool {
    let d = def();
    let now = sim.now();
    let Some(k) = sim.agents[i].kingdom else { return false };
    if k >= sim.kingdoms.len() || now < sim.agents[i].next_mark {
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
        sim.kingdoms[k].influence += d.mark_gain;
        sim.note(format!("{agent_name} marks territory for {my_name}"));
    } else {
        sim.kingdoms[k].marks_placed += 1;
        sim.kingdoms[k].overmarks += overmarked.len() as u32;
        sim.kingdoms[k].influence += d.overmark_gain * overmarked.len() as i32;
        for rival in &overmarked {
            if let Some(rs) = sim.kingdoms.get_mut(*rival) {
                rs.influence -= d.overmark_loss;
            }
            let rname = name_of(&sim.layer, *rival).to_string();
            sim.note(format!("{agent_name} overmarks {rname}'s border scent for {my_name}"));
        }
        // nearby rivals smelling the fresh overmark become aware of the challenger
        for j in 0..sim.agents.len() {
            if j == i || !sim.agents[j].present {
                continue;
            }
            let o = &mut sim.agents[j];
            if o.kingdom.is_some_and(|ok| overmarked.contains(&ok)) && geom::dist(o.body.p, p) <= o.body.t.smell * d.mark_smell_scale {
                let entry = o.mind.aware.entry(by).or_insert(0.0);
                *entry = entry.max(d.alarm_aware);
            }
        }
    }
    true
}

/// the nearest active rival scent mark agent `i` smells (or inside its own territory)
pub fn rival_mark_near(sim: &Sim, i: usize) -> Option<Pt> {
    let d = def();
    let now = sim.now();
    let a = &sim.agents[i];
    let k = a.kingdom?;
    let reach = a.body.t.smell * d.mark_smell_scale;
    let rings = sim.layer.kingdoms.get(k).map(|x| x.rings.as_slice()).unwrap_or(&[]);
    sim.marks
        .iter()
        .filter(|m| m.kingdom != k && m.strength(now) > 0.0 && (geom::dist(a.body.p, m.p) <= reach || in_rings(m.p, rings)))
        .min_by(|x, y| geom::dist(a.body.p, x.p).total_cmp(&geom::dist(a.body.p, y.p)))
        .map(|m| m.p)
}

/// whether agent `i` is within reach of its kingdom's seat or one of its own dens
pub fn at_friendly_den(sim: &Sim, i: usize) -> bool {
    let a = &sim.agents[i];
    let reach = def().stash_reach_m;
    if let Some(k) = a.kingdom {
        if seat_of(&sim.layer, k).is_some_and(|s| geom::dist(a.body.p, s) <= reach) {
            return true;
        }
    }
    a.dens.iter().filter_map(|&d| sim.layer.dens.get(d)).any(|d| geom::dist(a.body.p, d.p) <= reach)
}

/// stash one portion of agent `i`'s carried food into its kingdom's seat cache
pub fn stash_food(sim: &mut Sim, i: usize) -> bool {
    let d = def();
    let Some(k) = sim.agents[i].kingdom else { return false };
    if k >= sim.kingdoms.len() || sim.agents[i].cargo == 0 || !at_friendly_den(sim, i) {
        return false;
    }
    if sim.kingdoms[k].stash >= d.max_stash {
        return false;
    }
    let kcal = sim.agents[i].cargo_kcal;
    sim.agents[i].cargo -= 1;
    let st = &mut sim.kingdoms[k];
    let prev = st.stash as f64;
    st.stash += 1;
    st.stash_kcal = (st.stash_kcal * prev + kcal) / st.stash as f64;
    st.influence += d.stash_gain;
    let total = st.stash;
    let kname = name_of(&sim.layer, k).to_string();
    let aname = sim.agents[i].name.clone();
    sim.note(format!("{aname} caches food for {kname} (stash {total})"));
    true
}

/// eat one portion from kingdom `k`'s stash when at its seat or a friendly den
pub fn eat_from_stash(sim: &mut Sim, i: usize) -> bool {
    let now = sim.now();
    let Some(k) = sim.agents[i].kingdom else { return false };
    if k >= sim.kingdoms.len() || sim.kingdoms[k].stash == 0 || now < sim.agents[i].next_eat || !at_friendly_den(sim, i) {
        return false;
    }
    let kcal = sim.kingdoms[k].stash_kcal;
    sim.kingdoms[k].stash -= 1;
    let t = sim.agents[i].body.t.clone();
    sim.agents[i].vitals.eat(&t, kcal);
    sim.agents[i].next_eat = now + crate::act::def().eat_cooldown_s;
    let kname = name_of(&sim.layer, k).to_string();
    let aname = sim.agents[i].name.clone();
    sim.note(format!("{aname} eats from {kname}'s cache"));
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
    sim.drops.push(DroppedFood { p, z, kcal, food, at: now });
    if sim.drops.len() > d.max_drops {
        let excess = sim.drops.len() - d.max_drops;
        sim.drops.drain(..excess);
    }
    let aname = sim.agents[i].name.clone();
    sim.note(format!("{aname} drops food ({reason})"));
    true
}

/// record a territorial skirmish victory by `winner` over `loser`
pub fn record_skirmish(sim: &mut Sim, winner: usize, loser: usize) {
    let d = def();
    let (wk, lk) = (sim.agents[winner].kingdom, sim.agents[loser].kingdom);
    if let (Some(w), Some(l)) = (wk, lk) {
        if w != l {
            if let Some(ws) = sim.kingdoms.get_mut(w) {
                ws.skirmishes += 1;
                ws.influence += d.skirmish_gain;
            }
            if let Some(ls) = sim.kingdoms.get_mut(l) {
                ls.influence -= d.skirmish_loss;
            }
        }
    }
}

/// same-kingdom greeting: restores nerve and merges any active threat/awareness
pub fn greet_kin(sim: &mut Sim, a: usize, b: usize) {
    let d = def();
    let now = sim.now();
    for idx in [a, b] {
        sim.agents[idx].mind.nerve = (sim.agents[idx].mind.nerve + d.greet_nerve).min(1.0);
        sim.agents[idx].mind.greet_until = now + d.greet_cooldown_s;
    }
    // share any active threat between kin so one alerts the other
    let (ta, tb) = (sim.agents[a].mind.threat, sim.agents[b].mind.threat);
    if let Some(t) = ta {
        let entry = sim.agents[b].mind.aware.entry(t).or_insert(0.0);
        *entry = entry.max(d.alarm_aware);
    }
    if let Some(t) = tb {
        let entry = sim.agents[a].mind.aware.entry(t).or_insert(0.0);
        *entry = entry.max(d.alarm_aware);
    }
}

/// describe the territory a point lies in relative to `my_kingdom`
pub fn turf_label(layer: &GameLayer, p: Pt, my_kingdom: Option<usize>) -> String {
    match (kingdom_at(layer, p), my_kingdom) {
        (Some(k), Some(me)) if k == me => format!("{} (home turf)", name_of(layer, k)),
        (Some(k), Some(_)) => format!("{} (rival turf)", name_of(layer, k)),
        (Some(k), None) => format!("{} territory", name_of(layer, k)),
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
        let east_before = sim.kingdoms[1].influence;

        // Player moves to the same border spot and overmarks it via Command::Mark
        let p = sim.player.unwrap();
        sim.agents[p].body.p = [-0.5, 0.0];
        sim.step(&[Command::Mark]);
        assert_eq!(sim.kingdoms[0].overmarks, 1);
        assert!(sim.kingdoms[0].influence > 0);
        assert!(sim.kingdoms[1].influence < east_before);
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
}
