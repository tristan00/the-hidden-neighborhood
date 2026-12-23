use crate::body::{Gait, Intent, Mode};
use crate::geom::{self, Pt};
use crate::kingdom;
use crate::mind::{Reaction, Target};
use crate::skills::Skill;
use crate::world::{Agent, CargoKind, CombatEvent, CombatEventKind, Noise, NoiseKind, Sim};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub reach_m: f64,
    pub restock_hour: f64,
    pub restock_share: f64,
    pub ground_forage_share: f64,
    pub home_bin_share: f64,
    pub opens: BTreeMap<String, u8>,
    pub tip_kg: f64,
    pub mess_m: f64,
    pub eat_cooldown_s: f64,
    pub cargo: BTreeMap<String, u32>,
    pub thing: BTreeMap<String, ThingDef>,
    pub material: BTreeMap<String, MaterialDef>,
    pub action: BTreeMap<String, ActionDef>,
    pub defence: Vec<Defence>,
    pub blow: Blow,
    pub controls: ControlsDef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThingDef {
    pub radius: f64,
    pub height: f64,
    pub food: String,
    pub portions: u32,
    pub kcal: f64,
    pub lid: u8,
    pub tips: bool,
    #[serde(default)]
    pub water: bool,
    #[serde(default)]
    pub rummage: bool,
    #[serde(default)]
    pub dig: bool,
    #[serde(default)]
    pub material: String,
    #[serde(default)]
    pub seasonal: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialDef {
    pub label: String,
    #[serde(rename = "use")]
    pub use_as: String,
    pub model: String,
    pub icon: String,
}

impl MaterialDef {
    pub fn cargo(&self) -> CargoKind {
        match self.use_as.as_str() {
            "brace" => CargoKind::Brace,
            _ => CargoKind::Bedding,
        }
    }
}

pub fn material(name: &str) -> Option<&'static MaterialDef> {
    def().material.get(name)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDef {
    pub pose: String,
    pub s: f64,
    #[serde(default)]
    pub lead: String,
    #[serde(default)]
    pub lead_s: f64,
}

pub fn begin_action(sim: &mut Sim, i: usize, name: &str) {
    if let Some((key, _)) = def().action.get_key_value(name) {
        sim.agents[i].doing = Some((key.as_str(), sim.now()));
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defence {
    pub name: String,
    pub after: u32,
    #[serde(default)]
    pub lid: Option<u8>,
    #[serde(default)]
    pub light: bool,
    #[serde(default)]
    pub mesh: bool,
    #[serde(default)]
    pub trap_s: Option<f64>,
    #[serde(default)]
    pub clear_dens: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blow {
    pub swipe_m: f64,
    pub swipe_deg: f64,
    pub swipe_nerve: f64,
    pub threaten_m: f64,
    pub threaten_nerve: f64,
    pub threaten_step_mps: f64,
    pub threaten_gap_m: f64,
    pub threaten_mass_k: f64,
    pub threaten_lunge_m: f64,
    pub threaten_react_s: f64,
    pub threaten_up_m: f64,
    pub regain: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlsDef {
    pub buffer_s: f64,
    pub coyote_s: f64,
    pub assist_deg: f64,
    pub assist_m: f64,
    pub mount_s: f64,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/act")
}

pub fn thing_label(kind: &str) -> &str {
    match kind {
        "home_bin" => "wheeled bin",
        "street_bin" => "street bin",
        "kitchen_bin" => "kitchen bin",
        "dumpster" => "dumpster",
        "compost" => "compost heap",
        "pet_bowl" => "pet bowl",
        "fruit_tree" => "windfalls",
        "tree_mast" => "fallen nuts",
        "shrub_forage" => "undergrowth",
        "garden_bed" => "garden bed",
        "bird_feeder" => "bird feeder",
        "shop_stock" => "shop scraps",
        "bbq" => "barbecue",
        "coop" => "chicken coop",
        "grease_trap" => "grease trap",
        "pot" => "plant pot",
        "garden_pond" => "garden pond",
        "swimming_pool" => "swimming pool",
        "puddle" => "puddle",
        other => other,
    }
}

pub fn den_label(den: &map::game::Den) -> String {
    let animal = den.species.rsplit('_').next().unwrap_or("").replace('-', " ");
    match den.kind.as_str() {
        "earth" | "burrow" if !animal.is_empty() => format!("{animal} {}", den.kind),
        kind => den_kind_label(kind).to_string(),
    }
}

pub fn den_kind_label(kind: &str) -> &'static str {
    match kind {
        "under" => "porch den",
        "earth" => "earth",
        "sett" => "badger sett",
        "burrow" => "burrow",
        "hollow" => "tree hollow",
        "drey" => "leaf drey",
        "roof" => "roof den",
        "chimney" => "chimney",
        _ => "den",
    }
}

pub(crate) fn actor_verb(name: &str, you_verb: &str, third_verb: &str) -> String {
    if name.eq_ignore_ascii_case("you") {
        format!("{name} {you_verb}")
    } else {
        format!("{name} {third_verb}")
    }
}

pub fn max_cargo(a: &Agent) -> u32 {
    let base = def().cargo.get(&a.body.t.kind).copied().unwrap_or(def().cargo["default"]);
    let bonus = (a.skills.carry_bonus() * 3.4).floor() as u32;
    base + bonus
}

fn effective_tip_kg(a: &Agent) -> f64 {
    a.body.t.mass * (1.0 + a.skills.carry_bonus())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StashAt {
    Den(usize),
    Seat(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Steer { dir: Pt, gait: Gait },
    Jump,
    Drop,
    Eat,
    Drink,
    Sniff,
    Knock,
    Swipe,
    Threaten,
    Greet,
    Carry,
    PickUp(Pt),
    Stash(StashAt),
    ClaimDen,
    Build,
    DiscoverDen(usize),
    DiscoverKingdom(usize),
    JoinKingdom(usize),
    LeaveKingdom,
    AcceptQuest(u32),
    JoinCampaign(u32),
    StartCampaign { kind: kingdom::CampaignKind, target: usize },
    SetDiplomacy { target: usize, state: kingdom::Diplomacy },
    PartyMove { group: kingdom::PartyGroup, order: kingdom::MoveOrder },
    PartyFormation { group: kingdom::PartyGroup, formation: kingdom::Formation },
    PartyStance { group: kingdom::PartyGroup, stance: kingdom::Stance },
    Skip,
}

impl Command {
    pub fn text(&self) -> String {
        match self {
            Command::Steer { dir, gait } => format!("steer {} {} {}", dir[0], dir[1], gait.name()),
            Command::PickUp(p) => format!("pick_up {} {}", p[0], p[1]),
            Command::Stash(StashAt::Den(d)) => format!("stash den {d}"),
            Command::Stash(StashAt::Seat(k)) => format!("stash seat {k}"),
            Command::ClaimDen => "claim_den".into(),
            Command::Build => "build".into(),
            Command::DiscoverDen(d) => format!("discover_den {d}"),
            Command::DiscoverKingdom(k) => format!("discover_kingdom {k}"),
            Command::JoinKingdom(k) => format!("join_kingdom {k}"),
            Command::LeaveKingdom => "leave_kingdom".into(),
            Command::AcceptQuest(g) => format!("accept_quest {g}"),
            Command::JoinCampaign(id) => format!("join_campaign {id}"),
            Command::StartCampaign { kind, target } => format!("start_campaign {} {target}", kind.name()),
            Command::SetDiplomacy { target, state } => format!("set_diplomacy {target} {}", state.name()),
            Command::PartyMove { group, order } => match order {
                kingdom::MoveOrder::MoveTo(p) => format!("party_move {} move_to {} {}", group.name(), p[0], p[1]),
                other => format!("party_move {} {}", group.name(), other.name()),
            },
            Command::PartyFormation { group, formation } => format!("party_formation {} {}", group.name(), formation.name()),
            Command::PartyStance { group, stance } => format!("party_stance {} {}", group.name(), stance.name()),
            c => format!("{c:?}").to_lowercase(),
        }
    }
    pub fn parse(s: &str) -> Result<Command> {
        let w: Vec<&str> = s.split_whitespace().collect();
        Ok(match w.as_slice() {
            ["steer", x, y, g] => {
                let dir = [x.parse::<f64>().context("steer x")?, y.parse::<f64>().context("steer y")?];
                if !dir[0].is_finite() || !dir[1].is_finite() || geom::len(dir) > 1.0 + f64::EPSILON.sqrt() {
                    bail!("steer direction must be finite and at most 1 long: {s}");
                }
                Command::Steer { dir, gait: Gait::parse(g).with_context(|| format!("no gait {g}"))? }
            }
            ["jump"] => Command::Jump,
            ["drop"] => Command::Drop,
            ["eat"] => Command::Eat,
            ["drink"] => Command::Drink,
            ["sniff"] => Command::Sniff,
            ["knock"] => Command::Knock,
            ["swipe"] => Command::Swipe,
            ["threaten"] => Command::Threaten,
            ["greet"] => Command::Greet,
            ["carry"] => Command::Carry,
            ["pick_up", x, y] => Command::PickUp([x.parse::<f64>().context("pick_up x")?, y.parse::<f64>().context("pick_up y")?]),
            ["stash", "den", d] => Command::Stash(StashAt::Den(d.parse().context("stash den")?)),
            ["stash", "seat", k] => Command::Stash(StashAt::Seat(k.parse().context("stash seat")?)),
            ["claim_den"] => Command::ClaimDen,
            ["build"] => Command::Build,
            ["discover_den", d] => Command::DiscoverDen(d.parse().context("discover_den")?),
            ["discover_kingdom", k] => Command::DiscoverKingdom(k.parse().context("discover_kingdom")?),
            ["join_kingdom", k] => Command::JoinKingdom(k.parse().context("join_kingdom")?),
            ["leave_kingdom"] => Command::LeaveKingdom,
            ["accept_quest", g] => Command::AcceptQuest(g.parse().context("accept_quest")?),
            ["join_campaign", id] => Command::JoinCampaign(id.parse().context("join_campaign")?),
            ["start_campaign", kind, target] => Command::StartCampaign {
                kind: kingdom::CampaignKind::parse(kind).with_context(|| format!("no campaign kind {kind}"))?,
                target: target.parse().context("start_campaign target")?,
            },
            ["set_diplomacy", target, state] => Command::SetDiplomacy {
                target: target.parse().context("set_diplomacy target")?,
                state: kingdom::Diplomacy::parse(state).with_context(|| format!("no diplomacy {state}"))?,
            },
            ["party_move", g, "move_to", x, y] => {
                let group = kingdom::PartyGroup::parse(g).with_context(|| format!("no party group {g}"))?;
                let pt = [x.parse::<f64>().context("party_move x")?, y.parse::<f64>().context("party_move y")?];
                if !pt[0].is_finite() || !pt[1].is_finite() {
                    bail!("party_move target must be finite: {s}");
                }
                Command::PartyMove { group, order: kingdom::MoveOrder::MoveTo(pt) }
            }
            ["party_move", g, ord] => Command::PartyMove {
                group: kingdom::PartyGroup::parse(g).with_context(|| format!("no party group {g}"))?,
                order: kingdom::MoveOrder::parse_simple(ord).with_context(|| format!("no party move {ord}"))?,
            },
            ["party_formation", g, f] => Command::PartyFormation {
                group: kingdom::PartyGroup::parse(g).with_context(|| format!("no party group {g}"))?,
                formation: kingdom::Formation::parse(f).with_context(|| format!("no party formation {f}"))?,
            },
            ["party_stance", g, st] => Command::PartyStance {
                group: kingdom::PartyGroup::parse(g).with_context(|| format!("no party group {g}"))?,
                stance: kingdom::Stance::parse(st).with_context(|| format!("no party stance {st}"))?,
            },
            ["skip"] => Command::Skip,
            _ => bail!("not a command: {s:?}"),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Controls {
    pub dir: Pt,
    pub gait: Option<Gait>,
    pub jump_at: Option<f64>,
    pub drop: bool,
    pub ground_at: f64,
    pub blocked_at: Option<f64>,
}

pub fn command(sim: &mut Sim, c: &Command) {
    let Some(i) = sim.player else { return };
    let now = sim.now();
    match c {
        Command::Steer { dir, gait } => {
            if *dir != [0.0, 0.0] {
                sim.agents[i].doing = None;
            }
            sim.controls.dir = *dir;
            sim.controls.gait = Some(*gait);
        }
        Command::Jump => sim.controls.jump_at = Some(now),
        Command::Drop => {
            if !matches!(sim.agents[i].body.mode, Mode::Climb { .. }) && sim.agents[i].cargo > 0 {
                let delivering = sim.active_quest.as_ref().is_some_and(|q| {
                    let near_target = |tid: u32| {
                        sim.agents.get(tid as usize).is_some_and(|o| {
                            o.present
                                && !o.sheltered
                                && o.vitals.health > 0.0
                                && geom::dist(sim.agents[i].body.p, o.body.p) <= 5.5
                        })
                    };
                    match q.kind {
                        kingdom::QuestKind::DeliverItem => q.target_agent.is_some_and(near_target),
                        kingdom::QuestKind::BringFood => near_target(q.giver_id),
                        _ => false,
                    }
                });
                if !delivering
                    && sim.agents[i].cargo_kind == CargoKind::Food
                    && kingdom::stash_target(sim, i).is_some_and(|at| kingdom::stash_food(sim, i, at))
                {
                    return;
                }
                let p = sim.agents[i].body.p;
                if kingdom::drop_food(sim, i, "dropped") {
                    kingdom::on_food_dropped_for_quest(sim, i);
                    for j in 0..sim.agents.len() {
                        if j == i || !sim.agents[j].present || sim.agents[j].sheltered || !sim.agents[j].has_mind {
                            continue;
                        }
                        let is_forager = sim.agents[j].body.t.can_fly
                            || matches!(sim.agents[j].body.t.kind.as_str(), "grey_squirrel" | "red_squirrel" | "fox_squirrel");
                        if is_forager && sim.agents[j].mind.threat.is_none() && geom::dist(sim.agents[j].body.p, p) <= 14.0 {
                            sim.agents[j].mind.next_think = now;
                            sim.agents[j].mind.until = None;
                        }
                    }
                }
            } else {
                sim.controls.drop = true;
            }
        }
        Command::Eat => {
            if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied()) {
                eat(sim, i, k);
            } else if let Some(d) = nearest_drop(sim, i, true) {
                eat_drop(sim, i, d);
            } else if kingdom::eat_from_stash(sim, i) {
            } else if sim.agents[i].cargo > 0 && sim.agents[i].cargo_kind == CargoKind::Food && now >= sim.agents[i].next_eat {
                sim.agents[i].cargo -= 1;
                if sim.agents[i].cargo == 0 {
                    sim.agents[i].cargo_from = None;
                }
                let mult = sim.agents[i].skills.forage_kcal_mult();
                let kcal = sim.agents[i].cargo_kcal * mult;
                let t = sim.agents[i].body.t.clone();
                sim.agents[i].vitals.eat(&t, kcal);
                sim.agents[i].next_eat = now + def().eat_cooldown_s / mult;
                begin_action(sim, i, "eat");
                sim.train_skill(i, Skill::Foraging, 1.5);
                let msg = actor_verb(&sim.agents[i].name, "eat carried food", "eats carried food");
                sim.note(msg);
            }
        }
        Command::Carry => {
            let can_food = sim.agents[i].cargo == 0 || sim.agents[i].cargo_kind == CargoKind::Food;
            if let Some(d) = nearest_material_drop(sim, i, None) {
                if carry_from_drop(sim, i, d) {
                    return;
                }
            }
            if can_food {
                if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied()) {
                    if carry_from_thing(sim, i, k) {
                        return;
                    }
                } else if let Some(d) = nearest_drop(sim, i, true) {
                    if carry_from_drop(sim, i, d) {
                        return;
                    }
                } else if let Some(rival) = kingdom::rival_stash_near(sim, i) {
                    if kingdom::raid_stash(sim, i, rival) {
                        return;
                    }
                }
            }
            if let Some(bk) = nearest_material_thing(sim, i, None) {
                carry_material(sim, i, bk);
            }
        }
        Command::PickUp(at) => {
            if let Some(d) = drop_at(sim, i, *at) {
                carry_from_drop(sim, i, d);
            }
        }
        Command::Stash(at) => {
            kingdom::stash_food(sim, i, *at);
        }
        Command::ClaimDen => {
            kingdom::claim_den(sim, i);
        }
        Command::Build => {
            kingdom::build_den(sim, i);
        }
        Command::DiscoverDen(d) => {
            sim.discover_den(*d);
        }
        Command::DiscoverKingdom(k) => {
            sim.discover_kingdom(*k);
        }
        Command::JoinKingdom(k) => {
            kingdom::join_kingdom(sim, i, *k);
        }
        Command::LeaveKingdom => {
            kingdom::leave_kingdom(sim, i);
        }
        Command::AcceptQuest(g) => {
            kingdom::accept_quest(sim, i, *g);
        }
        Command::JoinCampaign(id) => {
            if Some(i) != sim.player || joinable_campaign_gaze(sim, i, None).is_some_and(|(ci, _)| sim.campaigns[ci].id == *id) {
                kingdom::join_campaign(sim, i, *id);
            }
        }
        Command::StartCampaign { kind, target } => {
            kingdom::start_campaign(sim, i, *kind, *target);
        }
        Command::SetDiplomacy { target, state } => {
            if let Some(k) = sim.agents[i].kingdom {
                if sim.agents[i].rank == kingdom::Rank::Ruler {
                    kingdom::set_diplomacy(sim, k, *target, *state);
                }
            }
        }
        Command::PartyMove { group, order } => {
            kingdom::issue_party_move(sim, i, *group, *order);
        }
        Command::PartyFormation { group, formation } => {
            kingdom::issue_party_formation(sim, i, *group, *formation);
        }
        Command::PartyStance { group, stance } => {
            kingdom::issue_party_stance(sim, i, *group, *stance);
        }
        Command::Drink => {
            let water = nearest_thing(sim, i, sim.water_things.iter().copied()).is_some() || water_edge_gaze(sim, i, None).is_some();
            if water {
                sim.agents[i].vitals.drink();
                begin_action(sim, i, "drink");
                let msg = actor_verb(&sim.agents[i].name, "drink cool water", "drinks cool water");
                sim.note(msg);
            }
        }
        Command::Knock => {
            if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied().filter(|&k| !sim.things[k].tipped && sim.things[k].lid >= 2 && can_unhook(&sim.agents[i], sim.things[k].lid))) {
                unhook_lid(sim, i, k);
            } else if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied().filter(|&k| sim.thing_defs[k].tips)) {
                tip(sim, i, k);
            }
        }
        Command::Threaten => {
            if !kingdom::trigger_defence(sim, i, None) {
                begin_action(sim, i, "threaten");
                threaten_step(sim, i);
                blow(sim, i, c);
            }
        }
        Command::Swipe => {
            let me = &sim.agents[i];
            let has_melee = sim.agents.iter().enumerate().any(|(j, o)| {
                j != i
                    && o.present
                    && !o.sheltered
                    && !o.body.t.person
                    && o.vitals.health > 0.0
                    && geom::dist(o.body.p, me.body.p) <= crate::body::melee_reach(&me.body.t, &o.body.t)
                    && sim.can_interact_agent(i, j, true)
            });
            blow(sim, i, c);
            if !has_melee {
                if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied().filter(|&k| !sim.things[k].tipped && sim.things[k].lid >= 2 && can_unhook(&sim.agents[i], sim.things[k].lid))) {
                    unhook_lid(sim, i, k);
                } else if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied().filter(|&k| sim.thing_defs[k].tips)) {
                    tip(sim, i, k);
                }
            }
        }
        Command::Greet => blow(sim, i, c),
        Command::Sniff => {
            begin_action(sim, i, "sniff");
            noise(sim, i, crate::senses::def().sound.sniff, "sniff");
        }
        Command::Skip => {
            let at_den = kingdom::at_friendly_den(sim, i);
            if at_den {
                let heal_bonus = sim.agents[i].skills.den_heal_mult() * kingdom::den_fortify_bonus(sim, i);
                sim.agents[i].vitals.health = (sim.agents[i].vitals.health + 0.35 * heal_bonus).min(1.0);
                sim.agents[i].vitals.stamina = 1.0;
                sim.agents[i].mind.nerve = 1.0;
                sim.agents[i].mind.threat = None;
                sim.agents[i].mind.hide_until = 0.0;
                let msg = actor_verb(&sim.agents[i].name, "rest safely in the den", "rests safely in the den");
                sim.note(msg);
            }
            let day = crate::clock::Clock::day_secs();
            let already_active = sim.agents[i].body.t.active_at(sim.clock.sun());
            let min_until = if already_active { now + crate::clock::Clock::hour_secs() } else { now };
            sim.skip(day, |s| s.now() >= min_until && s.player.is_some_and(|p| s.agents[p].body.t.active_at(s.clock.sun())));
        }
    }
}

fn steer_ledge_assist(b: &crate::body::Body, w: &crate::body::solids::Solids, dir: Pt, assist_deg: f64, assist_m: f64) -> Pt {
    let d_len = geom::len(dir);
    if d_len <= 1e-6 || assist_m <= 0.0 || assist_deg <= 0.0 {
        return dir;
    }
    let d_unit = geom::mul(dir, 1.0 / d_len);
    let min_cos = assist_deg.to_radians().cos();
    let eye_z = b.z + b.t.height * 0.5;
    let fence_min_w = crate::body::def().fence_top_share * b.t.length;
    let mut best: Option<(f64, Pt)> = None;
    w.for_each_near_in(b.p, assist_m, b.indoor, |si| {
        let s = w.get(si);
        if matches!(
            s.owner,
            crate::body::solids::Owner::FloorSlab(..)
                | crate::body::solids::Owner::Stair(..)
                | crate::body::solids::Owner::InnerWall(..)
        ) {
            return;
        }
        if s.top <= b.z + b.t.step_up || s.base > b.z + b.t.reach_top {
            return;
        }
        let climbable = crate::body::can_climb_solid(b, s);
        let standable_top = s.top - b.z <= b.t.reach_top
            && (s.perch > 0.0 || s.width >= fence_min_w || matches!(s.form, crate::body::solids::Form::Ring { .. }));
        if !climbable && !standable_top {
            return;
        }
        let (q, dist, _) = w.closest_surface(si, b.p);
        if dist <= 0.02 || dist > assist_m {
            return;
        }
        let to_q = geom::norm(geom::sub(q, b.p));
        let dot = geom::dot(d_unit, to_q);
        if dot < min_cos {
            return;
        }
        if w.clear(b.p, eye_z, geom::lerp(b.p, q, 0.9), eye_z, Some(si)) <= 0.0 {
            return;
        }
        let score = (1.0 - dot) * 2.0 + dist;
        if best.is_none_or(|(bs, _)| score < bs) {
            best = Some((score, to_q));
        }
    });
    match best {
        Some((_, to_q)) => geom::mul(to_q, d_len),
        None => dir,
    }
}

pub fn player_intent(sim: &mut Sim, i: usize) -> Intent {
    let c = &def().controls;
    let now = sim.now();
    let b = &mut sim.agents[i].body;
    if b.mode == Mode::Ground {
        sim.controls.ground_at = now;
    }
    let pressed = sim.controls.jump_at.is_some_and(|t| now - t <= c.buffer_s);
    if pressed && b.mode == Mode::Air && now - sim.controls.ground_at <= c.coyote_s && b.vz <= 0.0 {
        b.mode = Mode::Ground;
    }
    let mut dir = sim.controls.dir;
    if pressed && geom::len(dir) > 0.1 && matches!(sim.agents[i].body.mode, Mode::Ground | Mode::Air) {
        dir = steer_ledge_assist(&sim.agents[i].body, &sim.solids, dir, c.assist_deg, c.assist_m);
    }
    if geom::len(dir) > 0.1 {
        let def_end = sim.agents[i].mind.defence_until;
        let def_dur = crate::mind::def().threat.defence_s;
        if def_end > now && def_end - now < def_dur - 0.8 {
            sim.agents[i].mind.defence_until = 0.0;
        }
    }
    let it = Intent { dir, gait: sim.controls.gait, jump: pressed, drop: sim.controls.drop, enter: true };
    if pressed && (sim.agents[i].body.mode == Mode::Ground || matches!(sim.agents[i].body.mode, Mode::Climb { .. })) {
        sim.controls.jump_at = None;
    }
    sim.controls.drop = false;
    it
}

fn thing_point(sim: &Sim, k: usize, fallback_z: f64) -> [f64; 3] {
    let t = &sim.things[k];
    let gz = sim.map.terrain.as_ref().map_or(fallback_z, |tr| tr.at(t.p));
    let d = sim.thing_def(k);
    if d.water {
        [t.p[0], t.p[1], t.z.max(gz) + 0.25]
    } else {
        let h = d.height.max(0.25);
        [t.p[0], t.p[1], t.z.max(gz) + h * 0.65]
    }
}

fn water_edge_gaze(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<[f64; 3]> {
    let a = &sim.agents[i];
    if a.body.indoor.is_some() {
        return None;
    }
    let lim = def().reach_m;
    sim.solids
        .water
        .iter()
        .filter_map(|r| {
            let (q, d, _) = geom::ring_closest(a.body.p, r);
            if d > lim {
                return None;
            }
            let z = sim.solids.ground(q) + 0.1;
            if !sim.can_interact_point(i, q, z, None, true) {
                return None;
            }
            let sc = sim.gaze_score(i, q, z, gaze_dir)?;
            Some((sc, [q[0], q[1], z + 0.05]))
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, pt)| pt)
}

pub fn actions(sim: &Sim, i: usize) -> Vec<(&'static str, Command, String)> {
    actions_with_gaze(sim, i, None)
        .into_iter()
        .map(|(slot, cmd, lbl, _)| (slot, cmd, lbl))
        .collect()
}

pub fn actions_with_gaze(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Vec<(&'static str, Command, String, Option<[f64; 3]>)> {
    let mut v = vec![];
    let a = &sim.agents[i];
    let ground = |p: Pt| sim.map.terrain.as_ref().map_or(a.body.z, |t| t.at(p));
    let inside_den = sim.solids.burrow_den_at(a.body.p, a.body.z);
    let den_pt = |di: usize| -> [f64; 3] {
        if let Some(db) = sim.solids.den_burrow(di).filter(|_| inside_den == Some(di)) {
            let sp = db.stash_spot();
            return [sp[0], sp[1], db.floor_z + 0.15];
        }
        let sp = sim.den_spot(di).unwrap_or(sim.layer.dens[di].p);
        let z = sim.layer.dens.get(di).map_or_else(|| ground(sp), |d| d.z.max(ground(sp)));
        [sp[0], sp[1], z + 0.45]
    };
    let seat_pt = |k: usize| -> Option<[f64; 3]> {
        let sp = sim.kingdom_den(k)?;
        Some([sp[0], sp[1], ground(sp) + 0.45])
    };
    let agent_pt = |o: &Agent| -> [f64; 3] { [o.body.p[0], o.body.p[1], o.body.z + o.body.t.height + 0.28] };
    let food = nearest_thing_gaze(sim, i, sim.food_things.iter().copied().filter(|&k| sim.things[k].food > 0 && can_get(sim, i, k)), gaze_dir);
    let drop = nearest_drop_gaze(sim, i, gaze_dir, kingdom::Dropped::is_food);
    let at_den = kingdom::at_friendly_den(sim, i);
    let at_seat = a.kingdom.is_some_and(|k| kingdom::at_kingdom_seat_gaze(sim, i, k, gaze_dir));
    let stash_seat = kingdom::seat_near_gaze(sim, i, gaze_dir).filter(|&k| kingdom::can_stash_at(sim, i, k));
    let rival_stash = kingdom::rival_stash_near_gaze(sim, i, gaze_dir);
    let stash = a.kingdom.and_then(|k| sim.kingdoms.get(k)).map_or(0, |s| s.stash);
    let can_eat = sim.now() >= a.next_eat;
    let water_thing = nearest_thing_gaze(sim, i, sim.water_things.iter().copied(), gaze_dir);
    let water_pt = water_thing
        .map(|k| thing_point(sim, k, a.body.z))
        .or_else(|| water_edge_gaze(sim, i, gaze_dir));
    let has_water = water_pt.is_some();
    let prefer_drink = has_water && (a.vitals.thirst > a.vitals.hunger + 0.15 || (a.vitals.hunger < 0.05 && a.vitals.thirst >= 0.15));
    let food_m = food.filter(|_| can_eat).map(|k| geom::dist(a.body.p, sim.things[k].p));
    let vacant_den = kingdom::vacant_den_near_gaze(sim, i, 4.5, gaze_dir).filter(|&(_, den_m)| food_m.is_none_or(|m| den_m < m));
    let build_tgt = kingdom::build_target_gaze(sim, i, gaze_dir);
    let build_pt = |t: kingdom::BuildTarget| -> Option<[f64; 3]> {
        match t {
            kingdom::BuildTarget::Seat(k) => seat_pt(k),
            kingdom::BuildTarget::Den(di, kingdom::Work::Repair) => {
                let m = sim.layer.dens[di].p;
                Some([m[0], m[1], ground(m) + 0.2])
            }
            kingdom::BuildTarget::Den(di, _) => Some(den_pt(di)),
        }
    };
    let build_first = build_tgt.filter(|t| match t {
        kingdom::BuildTarget::Den(_, w) => *w != kingdom::Work::Clear,
        kingdom::BuildTarget::Seat(k) => sim.active_quest.as_ref().is_some_and(|q| q.kind == kingdom::QuestKind::FortifyDen && q.kingdom == Some(*k)),
    });
    let delivery_here = if a.cargo > 0 {
        sim.active_quest.as_ref().and_then(|q| {
            if q.kind != kingdom::QuestKind::DeliverItem {
                return None;
            }
            let tid = q.target_agent?;
            let o = sim.agents.get(tid as usize)?;
            if !o.present || o.sheltered || o.vitals.health <= 0.0 {
                return None;
            }
            if geom::dist(a.body.p, o.body.p) <= 5.5 && sim.can_interact_agent(i, tid as usize, false) {
                Some((o.name.clone(), [o.body.p[0], o.body.p[1], o.body.z + o.body.t.height * 0.6]))
            } else {
                None
            }
        })
    } else {
        None
    };
    if let Some((rname, rpt)) = delivery_here {
        v.push(("use", Command::Drop, format!("deliver parcel to {rname}"), Some(rpt)));
    } else if let Some(d_idx) = kingdom::den_stash_here(sim, i) {
        v.push(("use", Command::Stash(StashAt::Den(d_idx)), format!("stock food in your {}", den_label(&sim.layer.dens[d_idx])), Some(den_pt(d_idx))));
    } else if a.cargo > 0 && a.cargo_kind == CargoKind::Food && stash_seat.is_some() {
        let sk = stash_seat.unwrap();
        let kname = kingdom::name_of(&sim.layer, sk);
        v.push(("use", Command::Stash(StashAt::Seat(sk)), format!("stash food in {kname}'s stash"), seat_pt(sk)));
    } else if let Some(t) = build_first {
        v.push(("use", Command::Build, kingdom::build_label(sim, i, t), build_pt(t)));
    } else if let Some((d_idx, _)) = vacant_den {
        let kind_lbl = den_label(&sim.layer.dens[d_idx]);
        v.push(("use", Command::ClaimDen, format!("claim vacant {kind_lbl}"), Some(den_pt(d_idx))));
    } else if prefer_drink {
        v.push(("use", Command::Drink, "drink".into(), water_pt));
    } else if can_eat && food.is_some() {
        let k = food.unwrap();
        v.push(("use", Command::Eat, format!("eat from the {}", thing_label(&sim.things[k].kind)), Some(thing_point(sim, k, a.body.z))));
    } else if can_eat && drop.is_some() {
        let dr = &sim.drops[drop.unwrap()];
        v.push(("use", Command::Eat, "eat dropped food".into(), Some([dr.p[0], dr.p[1], dr.z.max(ground(dr.p)) + 0.25])));
    } else if let Some(t) = build_tgt.filter(|_| a.vitals.hunger < 0.45 || !at_seat || stash == 0) {
        v.push(("use", Command::Build, kingdom::build_label(sim, i, t), build_pt(t)));
    } else if can_eat && at_seat && stash > 0 {
        let pt = a.kingdom.and_then(seat_pt);
        v.push(("use", Command::Eat, "eat from the kingdom stash".into(), pt));
    } else if has_water {
        v.push(("use", Command::Drink, "drink".into(), water_pt));
    } else if can_eat && a.cargo > 0 && a.cargo_kind == CargoKind::Food {
        v.push(("use", Command::Eat, "eat carried food".into(), None));
    }
    if let Some(k) = nearest_thing_gaze(sim, i, sim.food_things.iter().copied().filter(|&k| !sim.things[k].tipped && sim.things[k].lid >= 2 && sim.things[k].lid > effective_opens(a) && can_unhook(a, sim.things[k].lid)), gaze_dir) {
        v.push(("knock", Command::Knock, format!("unhook the {} lid", thing_label(&sim.things[k].kind)), Some(thing_point(sim, k, a.body.z))));
    } else if let Some(k) = nearest_thing_gaze(sim, i, sim.food_things.iter().copied().filter(|&k| sim.thing_defs[k].tips && sim.things[k].food > 0 && !sim.things[k].tipped && effective_tip_kg(a) >= def().tip_kg), gaze_dir) {
        v.push(("knock", Command::Knock, format!("knock the {} over", thing_label(&sim.things[k].kind)), Some(thing_point(sim, k, a.body.z))));
    }
    let most = max_cargo(a);
    if a.cargo < most {
        let can_food = a.cargo == 0 || a.cargo_kind == CargoKind::Food;
        if let Some(d) = nearest_material_drop(sim, i, gaze_dir) {
            let dr = &sim.drops[d];
            let lbl = material(&dr.item).map_or("bundle", |m| m.label.as_str());
            v.push(("carry", Command::PickUp(dr.p), format!("pick up {lbl}"), Some([dr.p[0], dr.p[1], dr.z.max(ground(dr.p)) + 0.15])));
        } else if can_food && food.is_some() {
            let k = food.unwrap();
            v.push(("carry", Command::Carry, format!("take a portion from the {}", thing_label(&sim.things[k].kind)), Some(thing_point(sim, k, a.body.z))));
        } else if can_food && drop.is_some() {
            let dr = &sim.drops[drop.unwrap()];
            v.push(("carry", Command::PickUp(dr.p), "pick up dropped food".into(), Some([dr.p[0], dr.p[1], dr.z.max(ground(dr.p)) + 0.25])));
        } else if can_food && rival_stash.is_some() {
            let rk = rival_stash.unwrap();
            let raiding = a.kingdom.is_some()
                || kingdom::active_for_agent(sim, a.id)
                    .is_some_and(|c| c.kind == kingdom::CampaignKind::Raid && c.target_kingdom == rk);
            let verb = if raiding { "raid" } else { "steal from" };
            let label = if sim.awareness_of_kingdom(Some(i), rk) != crate::world::Awareness::Unknown {
                format!("{verb} {}'s stash", kingdom::name_of(&sim.layer, rk))
            } else {
                format!("{verb} nearby stash")
            };
            v.push(("carry", Command::Carry, label, seat_pt(rk)));
        } else if let Some(bk) = nearest_material_thing(sim, i, gaze_dir) {
            let lbl = material(&sim.thing_defs[bk].material).map_or("bedding", |m| m.label.as_str());
            v.push(("carry", Command::Carry, format!("gather {lbl} from the {}", thing_label(&sim.things[bk].kind)), Some(thing_point(sim, bk, a.body.z))));
        }
    }
    if !a.body.t.person {
        let near_officer = sim
            .agents
            .iter()
            .enumerate()
            .filter_map(|(j, o)| {
                if j == i
                    || !o.present
                    || o.sheltered
                    || o.vitals.health <= 0.0
                    || !matches!(o.rank, kingdom::Rank::Ruler | kingdom::Rank::Warden)
                    || geom::dist(o.body.p, a.body.p) > 6.5
                    || !sim.can_interact_agent(i, j, false)
                {
                    return None;
                }
                let sc = sim.gaze_score(i, o.body.p, o.body.z + o.body.t.height * 0.6, gaze_dir)?;
                Some((sc, j, o))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)))
            .and_then(|(_, j, o)| o.kingdom.map(|k| (k, j, o)));
        let focus = kingdom::seat_within_gaze(sim, i, 7.5, gaze_dir)
            .filter(|&k| sim.awareness_of_kingdom(Some(i), k) != crate::world::Awareness::Unknown)
            .and_then(|k| seat_pt(k).map(|pt| (k, pt)))
            .or_else(|| {
                near_officer
                    .filter(|(k, _, _)| sim.awareness_of_kingdom(Some(i), *k) != crate::world::Awareness::Unknown)
                    .map(|(k, _, o)| (k, agent_pt(o)))
            });
        let near_giver = sim
            .agents
            .iter()
            .enumerate()
            .filter_map(|(j, o)| {
                if j == i
                    || !o.present
                    || o.sheltered
                    || o.vitals.health <= 0.0
                    || !o.role.is_empty()
                    || o.body.t.person
                    || geom::dist(o.body.p, a.body.p) > 6.5
                    || !sim.can_interact_agent(i, j, false)
                {
                    return None;
                }
                let max_d = if matches!(o.rank, kingdom::Rank::Ruler | kingdom::Rank::Warden) && o.kingdom.is_some() { 6.5 } else { 5.0 };
                if geom::dist(o.body.p, a.body.p) > max_d {
                    return None;
                }
                let sc = sim.gaze_score(i, o.body.p, o.body.z + o.body.t.height * 0.6, gaze_dir)?;
                Some((sc, j, o))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)))
            .map(|(_, j, o)| (j, o));
        if let Some((fk, pt)) = focus {
            if a.kingdom.is_none() && kingdom::can_join(sim, i, fk) {
                let kname = kingdom::name_of(&sim.layer, fk);
                v.push(("kingdom", Command::JoinKingdom(fk), format!("join {kname}"), Some(pt)));
            }
        }
        if let Some((ci, pt)) = joinable_campaign_gaze(sim, i, gaze_dir) {
            let c = &sim.campaigns[ci];
            let kname = kingdom::name_of(&sim.layer, c.attacker);
            v.push(("kingdom", Command::JoinCampaign(c.id), format!("join {kname}'s {}", c.kind.name()), pt));
        }
        if let Some((gj, go)) = near_giver {
            if let Some(q) = sim
                .active_quest
                .as_ref()
                .filter(|q| q.giver_id == go.id && q.kind == kingdom::QuestKind::BringFood)
            {
                if a.cargo > 0 && a.cargo_kind == CargoKind::Food {
                    v.push(("use", Command::Drop, format!("give food to {}", q.giver_name), Some(agent_pt(go))));
                }
            } else if sim.has_offered_quest(go.id)
                && sim.active_quest.as_ref().is_none_or(|q| q.giver_id != go.id)
            {
                if let Some(q) = kingdom::offered_for_agent(sim, gj) {
                    v.push(("kingdom", Command::AcceptQuest(go.id), q.short_prompt(&sim.layer), Some(agent_pt(go))));
                }
            }
        }
    }
    let bl = &def().blow;
    let defence_hint = if sim.now() >= a.next_defence {
        match a.body.t.defence.as_str() {
            "spray" => Some(if kingdom::skunk_should_spray(sim, i, None) { "spray musk" } else { "stomp warning" }),
            "play_dead" => Some("play dead"),
            "curl" => Some("curl into spines"),
            _ => None,
        }
    } else {
        None
    };
    let near_other = sim
        .agents
        .iter()
        .enumerate()
        .filter_map(|(j, o)| {
            if j == i
                || !o.present
                || o.sheltered
                || o.body.t.person
                || o.vitals.health <= 0.0
                || geom::dist(o.body.p, a.body.p) > bl.threaten_m + o.body.t.radius
                || !sim.can_interact_agent(i, j, false)
            {
                return None;
            }
            let sc = sim.gaze_score(i, o.body.p, o.body.z + o.body.t.height * 0.6, gaze_dir)?;
            Some((sc, j, o))
        })
        .min_by(|&(sx, _, x), &(sy, _, y)| {
            if gaze_dir.is_some() {
                sx.total_cmp(&sy)
            } else {
                let prio = |o: &crate::world::Agent| -> u8 {
                    let hostile = o.mind.react.as_ref().is_some_and(|r| r.at == a.id && matches!(r.does.as_str(), "chase" | "stalk" | "warn"));
                    let same_k = a.kingdom.is_some() && a.kingdom == o.kingdom;
                    if hostile { 0 } else if !same_k { 1 } else { 2 }
                };
                prio(x).cmp(&prio(y)).then(sx.total_cmp(&sy))
            }
        })
        .map(|(_, j, o)| (j, o));
    if let Some((j, o)) = near_other {
        let pt = Some(agent_pt(o));
        let same_kingdom = a.kingdom.is_some() && a.kingdom == o.kingdom;
        let who = if o.role.is_empty() {
            let role_tag = match o.rank {
                kingdom::Rank::Ruler => ", ruler",
                kingdom::Rank::Warden => ", warden",
                _ => "",
            };
            format!("{} ({}{role_tag})", o.name, o.body.t.kind.replace('_', " "))
        } else if !o.name.is_empty() {
            format!("{} ({})", o.name, o.role)
        } else {
            o.role.clone()
        };
        let hostile = kingdom::is_hostile_toward(sim, j, a.id);
        if same_kingdom {
            if !hostile {
                v.push(("greet", Command::Greet, format!("greet kin {who}"), pt));
            }
            if let Some(dh) = defence_hint {
                v.push(("swipe", Command::Threaten, dh.into(), pt));
            }
        } else {
            let in_melee = geom::dist(o.body.p, a.body.p) <= crate::body::melee_reach(&a.body.t, &o.body.t)
                && sim.can_interact_agent(i, j, true);
            if in_melee {
                v.push(("swipe", Command::Swipe, format!("swipe at {who}"), pt));
            } else {
                v.push(("swipe", Command::Threaten, format!("threaten {who}"), pt));
            }
            if let Some(dh) = defence_hint {
                v.push(("knock", Command::Threaten, format!("{dh} at {who}"), pt));
            }
            if !hostile {
                v.push(("greet", Command::Greet, format!("sniff and greet {who}"), pt));
            }
        }
    } else if a.mind.threat.is_some_and(|tid| {
            sim.agents
                .get(tid as usize)
                .is_some_and(|o| o.present && o.vitals.health > 0.0 && o.body.indoor.is_none() && geom::dist(a.body.p, o.body.p) <= 7.5)
        }) || sim.now() < a.mind.stomp_until
    {
        if let Some(dh) = defence_hint {
            v.push(("knock", Command::Threaten, dh.into(), None));
        }
    }
    if !a.body.t.person && a.cargo > 0 && !at_den {
        let drop_hint = if near_other.is_some() { "offer / drop food" } else { "drop carried food" };
        v.push(("drop", Command::Drop, drop_hint.into(), None));
    }
    if !a.body.t.person && (at_den || !a.body.t.active_at(sim.clock.sun())) {
        let (rest_hint, rest_pt) = if !a.body.t.active_at(sim.clock.sun()) {
            (if a.body.t.is_diurnal() { "sleep till dawn" } else { "sleep till dusk" }, None)
        } else {
            let pt = sim.player_home_den.or(a.den).map(den_pt);
            ("rest in den", pt)
        };
        v.push(("skip", Command::Skip, rest_hint.into(), rest_pt));
    }
    for (_, _, lbl, _) in &mut v {
        *lbl = sentence_case(lbl);
    }
    v
}

fn sentence_case(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {
            let mut out = String::with_capacity(s.len());
            out.push(c.to_ascii_uppercase());
            out.push_str(chars.as_str());
            out
        }
        _ => s.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusTarget {
    Animal(usize),
    Den(usize),
    Seat(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FocusAction {
    pub cmd: Command,
    pub label: String,
    pub point: Option<[f64; 3]>,
}

#[derive(Clone, Debug)]
pub struct FocusOffer {
    pub target: FocusTarget,
    pub title: String,
    pub point: [f64; 3],
    pub actions: Vec<FocusAction>,
}

const FOCUS_AIM_W: f64 = 3.5;

pub fn resolve_focus(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<FocusOffer> {
    let a = sim.agents.get(i)?;
    if a.body.t.person {
        return None;
    }
    let ground = |p: Pt| sim.map.terrain.as_ref().map_or(a.body.z, |t| t.at(p));
    let inside_den = sim.solids.burrow_den_at(a.body.p, a.body.z);
    let den_pt = |di: usize| -> [f64; 3] {
        if let Some(db) = sim.solids.den_burrow(di).filter(|_| inside_den == Some(di)) {
            let sp = db.stash_spot();
            return [sp[0], sp[1], db.floor_z + 0.15];
        }
        let sp = sim.den_spot(di).unwrap_or(sim.layer.dens[di].p);
        let z = sim.layer.dens.get(di).map_or_else(|| ground(sp), |d| d.z.max(ground(sp)));
        [sp[0], sp[1], z + 0.45]
    };
    let seat_pt = |k: usize| -> Option<[f64; 3]> {
        let sp = sim.kingdom_den(k)?;
        Some([sp[0], sp[1], ground(sp) + 0.45])
    };
    let agent_pt = |o: &Agent| -> [f64; 3] { [o.body.p[0], o.body.p[1], o.body.z + o.body.t.height + 0.28] };
    let eye = [a.body.p[0], a.body.p[1], a.body.z + a.body.t.height * 0.65];
    let aim_off = |pt: [f64; 3]| -> f64 {
        let Some(g) = gaze_dir else { return 0.0 };
        let d = [pt[0] - eye[0], pt[1] - eye[1], pt[2] - eye[2]];
        let (gl, dl) = ((g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).sqrt(), (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt());
        if gl <= 1e-6 || dl <= 1e-6 {
            return 0.0;
        }
        ((g[0] * d[0] + g[1] * d[1] + g[2] * d[2]) / (gl * dl)).clamp(-1.0, 1.0).acos()
    };

    let mut best: Option<(f64, FocusTarget, [f64; 3])> = None;
    let mut consider = |sc: f64, tgt: FocusTarget, pt: [f64; 3]| {
        let sc = sc + FOCUS_AIM_W * aim_off(pt);
        if best.as_ref().is_none_or(|(bs, _, _)| sc < *bs) {
            best = Some((sc, tgt, pt));
        }
    };

    for (j, o) in sim.agents.iter().enumerate() {
        if j == i
            || !o.present
            || o.sheltered
            || o.body.t.person
            || o.vitals.health <= 0.0
            || geom::dist(o.body.p, a.body.p) > 6.5
            || !sim.can_interact_agent(i, j, false)
        {
            continue;
        }
        if let Some(sc) = sim.gaze_score(i, o.body.p, o.body.z + o.body.t.height * 0.6, gaze_dir) {
            consider(sc, FocusTarget::Animal(j), agent_pt(o));
        }
    }

    if let Some(k) = kingdom::seat_within_gaze(sim, i, 7.5, gaze_dir) {
        if let Some(pt) = seat_pt(k) {
            if let Some(sc) = sim.gaze_score(i, [pt[0], pt[1]], pt[2], gaze_dir) {
                consider(sc + 0.35, FocusTarget::Seat(k), pt);
            }
        }
    }

    if let Some((di, _)) = kingdom::vacant_den_near_gaze(sim, i, 4.5, gaze_dir) {
        let pt = den_pt(di);
        if let Some(sc) = sim.gaze_score(i, [pt[0], pt[1]], pt[2], gaze_dir) {
            consider(sc + 0.35, FocusTarget::Den(di), pt);
        }
    }
    if let Some(di) = kingdom::home_den_near(sim, i) {
        let pt = den_pt(di);
        if let Some(sc) = sim.gaze_score(i, [pt[0], pt[1]], pt[2], gaze_dir) {
            consider(sc + 0.35, FocusTarget::Den(di), pt);
        }
    }

    let (_, target, point) = best?;
    let mut actions = Vec::new();
    let title = match target {
        FocusTarget::Animal(j) => {
            let o = &sim.agents[j];
            let pt = Some(point);
            let same_kingdom = a.kingdom.is_some() && a.kingdom == o.kingdom;
            let hostile = kingdom::is_hostile_toward(sim, j, a.id);
            if !hostile {
                let lbl = if same_kingdom {
                    format!("Greet {}", o.name)
                } else {
                    format!("Sniff & greet {}", o.name)
                };
                actions.push(FocusAction { cmd: Command::Greet, label: lbl, point: pt });
            }
            if a.cargo > 0 {
                if let Some(q) = sim.active_quest.as_ref() {
                    if q.kind == kingdom::QuestKind::DeliverItem && q.target_agent == Some(o.id) {
                        actions.push(FocusAction {
                            cmd: Command::Drop,
                            label: format!("Deliver parcel to {}", o.name),
                            point: pt,
                        });
                    } else if q.kind == kingdom::QuestKind::BringFood
                        && q.giver_id == o.id
                        && a.cargo_kind == CargoKind::Food
                    {
                        actions.push(FocusAction {
                            cmd: Command::Drop,
                            label: format!("Give food to {}", o.name),
                            point: pt,
                        });
                    }
                }
            }
            if o.role.is_empty()
                && sim.has_offered_quest(o.id)
                && sim.active_quest.as_ref().is_none_or(|q| q.giver_id != o.id)
            {
                if let Some(q) = kingdom::offered_for_agent(sim, j) {
                    actions.push(FocusAction {
                        cmd: Command::AcceptQuest(o.id),
                        label: q.short_prompt(&sim.layer),
                        point: pt,
                    });
                }
            }
            if let Some(k) = o.kingdom {
                if matches!(o.rank, kingdom::Rank::Ruler | kingdom::Rank::Warden)
                    && sim.awareness_of_kingdom(Some(i), k) != crate::world::Awareness::Unknown
                    && a.kingdom.is_none()
                    && kingdom::can_join(sim, i, k)
                {
                    let kname = kingdom::name_of(&sim.layer, k);
                    actions.push(FocusAction {
                        cmd: Command::JoinKingdom(k),
                        label: format!("Join {kname}"),
                        point: pt,
                    });
                }
                for c in &sim.campaigns {
                    if c.attacker == k
                        && (c.leader == o.id || c.members.contains(&o.id))
                        && sim.is_kingdom_discovered(k)
                        && kingdom::can_join_campaign(sim, i, c.id)
                    {
                        let kname = kingdom::name_of(&sim.layer, k);
                        actions.push(FocusAction {
                            cmd: Command::JoinCampaign(c.id),
                            label: format!("Join {kname}'s {}", c.kind.name()),
                            point: pt,
                        });
                    }
                }
            }
            let sp = o.body.t.kind.replace('_', " ");
            if o.role.is_empty() {
                match o.rank {
                    kingdom::Rank::Ruler => format!("{} ({sp}, ruler)", o.name),
                    kingdom::Rank::Warden => format!("{} ({sp}, warden)", o.name),
                    _ => format!("{} ({sp})", o.name),
                }
            } else if !o.name.is_empty() {
                format!("{} ({})", o.name, o.role)
            } else {
                o.role.clone()
            }
        }
        FocusTarget::Den(di) => {
            let pt = Some(point);
            let kind_lbl = den_label(&sim.layer.dens[di]);
            if kingdom::is_vacant_den(sim, di) {
                actions.push(FocusAction {
                    cmd: Command::ClaimDen,
                    label: format!("Claim vacant {kind_lbl}"),
                    point: pt,
                });
            } else {
                if kingdom::den_stash_here(sim, i) == Some(di) {
                    actions.push(FocusAction {
                        cmd: Command::Stash(StashAt::Den(di)),
                        label: format!("Stock food in {kind_lbl}"),
                        point: pt,
                    });
                }
                if let Some(t) = kingdom::build_target(sim, i).filter(|t| matches!(t, kingdom::BuildTarget::Den(d, _) if *d == di)) {
                    let lbl = kingdom::build_label(sim, i, t);
                    let mut cs = lbl.chars();
                    let lbl = cs.next().map_or_else(String::new, |c| c.to_uppercase().chain(cs).collect());
                    actions.push(FocusAction { cmd: Command::Build, label: lbl, point: pt });
                }
                if kingdom::at_friendly_den(sim, i) {
                    let rest_lbl = if !a.body.t.active_at(sim.clock.sun()) {
                        if a.body.t.is_diurnal() { "Sleep till dawn" } else { "Sleep till dusk" }
                    } else {
                        "Rest in den"
                    };
                    actions.push(FocusAction { cmd: Command::Skip, label: rest_lbl.into(), point: pt });
                }
            }
            format!("Den ({kind_lbl})")
        }
        FocusTarget::Seat(k) => {
            let pt = Some(point);
            let known = sim.awareness_of_kingdom(Some(i), k) != crate::world::Awareness::Unknown;
            let kname = if known {
                kingdom::name_of(&sim.layer, k).to_string()
            } else {
                "Nearby den".into()
            };
            if a.cargo > 0 && a.cargo_kind == CargoKind::Food && kingdom::can_stash_at(sim, i, k) {
                actions.push(FocusAction {
                    cmd: Command::Stash(StashAt::Seat(k)),
                    label: format!("Stash food in {kname}"),
                    point: pt,
                });
            }
            if a.kingdom == Some(k) {
                if sim.kingdoms[k].fortified < kingdom::MAX_KINGDOM_DEN_FORTIFY {
                    actions.push(FocusAction {
                        cmd: Command::Build,
                        label: format!("Fortify {kname}'s den"),
                        point: pt,
                    });
                }
                if sim.kingdoms[k].stash > 0 && sim.now() >= a.next_eat {
                    actions.push(FocusAction {
                        cmd: Command::Eat,
                        label: "Eat from stash".into(),
                        point: pt,
                    });
                }
                actions.push(FocusAction { cmd: Command::Skip, label: "Rest in den".into(), point: pt });
            } else if a.cargo < max_cargo(a) && (a.cargo == 0 || a.cargo_kind == CargoKind::Food) && sim.kingdoms[k].stash > 0 {
                let raiding = a.kingdom.is_some()
                    || kingdom::active_for_agent(sim, a.id)
                        .is_some_and(|c| c.kind == kingdom::CampaignKind::Raid && c.target_kingdom == k);
                let verb = if raiding { "Raid" } else { "Steal from" };
                actions.push(FocusAction {
                    cmd: Command::Carry,
                    label: format!("{verb} {kname}'s stash"),
                    point: pt,
                });
            }
            if known && a.kingdom.is_none() && kingdom::can_join(sim, i, k) {
                actions.push(FocusAction {
                    cmd: Command::JoinKingdom(k),
                    label: format!("Join {kname}"),
                    point: pt,
                });
            }
            if sim.is_kingdom_discovered(k) {
                for c in &sim.campaigns {
                    if c.attacker == k && kingdom::can_join_campaign(sim, i, c.id) {
                        actions.push(FocusAction {
                            cmd: Command::JoinCampaign(c.id),
                            label: format!("Join {kname}'s {}", c.kind.name()),
                            point: pt,
                        });
                    }
                }
            }
            kname
        }
    };
    if actions.is_empty() {
        return None;
    }
    for act in &mut actions {
        act.label = sentence_case(&act.label);
    }
    Some(FocusOffer { target, title, point, actions })
}

fn campaign_member_near_gaze(sim: &Sim, i: usize, c: &kingdom::Campaign, gaze_dir: Option<[f64; 3]>) -> Option<[f64; 3]> {
    let p = sim.agents[i].body.p;
    sim.agents
        .iter()
        .enumerate()
        .filter_map(|(j, o)| {
            if j == i
                || !o.present
                || o.sheltered
                || o.vitals.health <= 0.0
                || (o.id != c.leader && !c.members.contains(&o.id))
                || geom::dist(o.body.p, p) > 6.5
                || !sim.can_interact_agent(i, j, false)
            {
                return None;
            }
            let sc = sim.gaze_score(i, o.body.p, o.body.z + o.body.t.height * 0.6, gaze_dir)?;
            Some((sc, [o.body.p[0], o.body.p[1], o.body.z + o.body.t.height + 0.28]))
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, pt)| pt)
}

fn joinable_campaign_gaze(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<(usize, Option<[f64; 3]>)> {
    let a = sim.agents.get(i)?;
    if a.body.t.person {
        return None;
    }
    if let Some(mk) = a.kingdom {
        if kingdom::controller_at(sim, a.body.p) == Some(mk) {
            if let Some(ci) = sim
                .campaigns
                .iter()
                .position(|c| c.kind == kingdom::CampaignKind::Defence && c.attacker == mk && kingdom::can_join_campaign(sim, i, c.id))
            {
                return Some((ci, None));
            }
        }
    }
    let seat_k = kingdom::seat_within_gaze(sim, i, 7.5, gaze_dir).filter(|&k| sim.is_kingdom_discovered(k));
    if let Some(fk) = seat_k {
        if let Some(ci) = sim.campaigns.iter().position(|c| c.attacker == fk && kingdom::can_join_campaign(sim, i, c.id)) {
            let gz = sim.kingdom_den(fk).map(|sp| [sp[0], sp[1], sim.solids.ground(sp) + 0.55]);
            return Some((ci, gz));
        }
    }
    sim.campaigns.iter().enumerate().find_map(|(ci, c)| {
        if !kingdom::can_join_campaign(sim, i, c.id) || !sim.is_kingdom_discovered(c.attacker) {
            return None;
        }
        let pt = campaign_member_near_gaze(sim, i, c, gaze_dir)?;
        Some((ci, Some(pt)))
    })
}

pub fn action_target(sim: &Sim, i: usize, cmd: &Command) -> Option<[f64; 3]> {
    actions_with_gaze(sim, i, None)
        .into_iter()
        .find(|(_, c, _, _)| c == cmd)
        .and_then(|(_, _, _, pt)| pt)
}

pub fn place(sim: &Sim, i: usize) -> &'static str {
    let b = &sim.agents[i].body;
    if b.indoor.is_some() {
        return "indoors";
    }
    match b.mode {
        Mode::Swim => "water",
        Mode::Climb { .. } => "climbing",
        Mode::Air | Mode::Fly => "air",
        Mode::Vault { .. } => "vault",
        Mode::Recover { .. } => "down",
        Mode::Ground => match b.on.map(|k| sim.solids.get(k).owner) {
            Some(crate::body::solids::Owner::Building(_)) => "roof",
            Some(crate::body::solids::Owner::Tree(_)) => "tree",
            Some(_) => "top",
            None => "ground",
        },
    }
}

pub(crate) fn is_climber(b: &crate::body::Body) -> bool {
    b.t.can_grip("trunk") || b.t.can_grip("rough") || b.t.can_grip("pipe")
}

pub(crate) fn stand_reach(b: &crate::body::Body) -> f64 {
    if b.t.person {
        b.t.reach_top
    } else {
        (b.t.height * 1.65).max(b.t.hip + 0.25)
    }
}

fn reaches_height(b: &crate::body::Body, stand_z: f64, t: &crate::world::ThingState, d: &ThingDef) -> bool {
    let h = if t.tipped { d.radius.min(0.25) } else { d.height };
    let rel_z = t.z - stand_z;
    if (t.z + h) - stand_z < -b.t.height.max(0.5) {
        return false;
    }
    let reach = stand_reach(b);
    let can_tip = d.tips && !t.tipped && b.t.mass >= def().tip_kg && rel_z <= reach;
    let can_dig = d.dig && b.t.dig && rel_z <= reach;
    let climbing = matches!(b.mode, Mode::Climb { .. }) && is_climber(b) && rel_z <= b.t.reach_top && h <= 2.0;
    can_tip || can_dig || climbing || rel_z + h <= reach
}

fn reaches(sim: &Sim, i: usize, k: usize) -> bool {
    let b = &sim.agents[i].body;
    let t = &sim.things[k];
    if !t.active || t.indoor != b.indoor {
        return false;
    }
    let d = sim.thing_defs[k];
    let lim = def().reach_m + d.radius + b.t.radius;
    let dx = b.p[0] - t.p[0];
    let dy = b.p[1] - t.p[1];
    let face = thing_face(sim, k, b.p);
    let lim_face = def().reach_m + b.t.radius;
    (dx * dx + dy * dy <= lim * lim || geom::dist(b.p, face) <= lim_face)
        && reaches_height(b, b.z, t, d)
        && sim.can_interact_point(i, face, t.z + d.height * 0.5, t.indoor, true)
}

fn prop_rect(sim: &Sim, k: usize) -> Option<(Pt, Pt, [f64; 2])> {
    if !sim.layer.things.get(k).is_some_and(|t| t.from.starts_with("prop:")) {
        return None;
    }
    let at = sim.things[k].p;
    let mut wall: Option<(f64, Pt, Pt, [f64; 2])> = None;
    sim.solids.for_each_near(at, 3.0, |si| {
        let s = sim.solids.get(si);
        if let (crate::body::solids::Owner::Prop(_), crate::body::solids::Form::Rect { c, u, half }) = (s.owner, &s.form) {
            let rel = geom::sub(at, *c);
            let inside = geom::dot(rel, *u).abs() <= half[0] && geom::dot(rel, geom::perp(*u)).abs() <= half[1];
            let d = geom::len(rel);
            if inside && wall.is_none_or(|(best, ..)| d < best) {
                wall = Some((d, *c, *u, *half));
            }
        }
    });
    wall.map(|(_, c, u, half)| (c, u, half))
}

fn rect_face(c: Pt, u: Pt, half: [f64; 2], from: Pt, out: f64) -> Pt {
    let v = geom::perp(u);
    let rel = geom::sub(from, c);
    let (lx, ly) = (geom::dot(rel, u), geom::dot(rel, v));
    let along = |x: f64, hx: f64| x.clamp(-(hx - out).max(0.0), (hx - out).max(0.0));
    let (ex, ey) = if (lx.abs() - half[0]) > (ly.abs() - half[1]) {
        (half[0].copysign(lx) + out.copysign(lx), along(ly, half[1]))
    } else {
        (along(lx, half[0]), half[1].copysign(ly) + out.copysign(ly))
    };
    geom::add(c, geom::add(geom::mul(u, ex), geom::mul(v, ey)))
}

fn thing_face(sim: &Sim, k: usize, from: Pt) -> Pt {
    prop_rect(sim, k).map_or(sim.things[k].p, |(c, u, half)| rect_face(c, u, half, from, FACE_OUT_M))
}

const FACE_OUT_M: f64 = 0.05;

fn nearest_thing_gaze(sim: &Sim, i: usize, indices: impl Iterator<Item = usize>, gaze_dir: Option<[f64; 3]>) -> Option<usize> {
    indices
        .filter(|&k| reaches(sim, i, k))
        .filter_map(|k| {
            let t = &sim.things[k];
            let d = sim.thing_defs[k];
            let sc = sim.gaze_score(i, t.p, t.z + d.height * 0.5, gaze_dir)?;
            Some((k, sc))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .map(|(k, _)| k)
}

fn nearest_thing(sim: &Sim, i: usize, indices: impl Iterator<Item = usize>) -> Option<usize> {
    nearest_thing_gaze(sim, i, indices, None)
}

fn opens(kind: &str) -> u8 {
    let o = &def().opens;
    o.get(kind).copied().unwrap_or(o["default"])
}

pub fn effective_opens(a: &Agent) -> u8 {
    let base = opens(&a.body.t.kind);
    let bonus = if a.skills.get(Skill::Foraging) >= 65.0 || a.skills.get(Skill::Strength) >= 65.0 { 1 } else { 0 };
    base.saturating_add(bonus)
}

fn can_unhook(a: &Agent, lid: u8) -> bool {
    lid >= 2 && effective_opens(a).saturating_add(1) >= lid
}

fn can_take_material(a: &Agent, name: &str) -> bool {
    a.cargo < max_cargo(a) && (a.cargo == 0 || (a.cargo_kind != CargoKind::Food && a.cargo_material == name))
}

fn nearest_material_thing(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<usize> {
    let a = &sim.agents[i];
    nearest_thing_gaze(sim, i, (0..sim.things.len()).filter(|&k| !sim.thing_defs[k].material.is_empty() && can_take_material(a, &sim.thing_defs[k].material)), gaze_dir)
}

fn nearest_material_drop(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>) -> Option<usize> {
    let a = &sim.agents[i];
    nearest_drop_gaze(sim, i, gaze_dir, |dr| !dr.is_food() && can_take_material(a, &dr.item))
}

fn can_get(sim: &Sim, i: usize, k: usize) -> bool {
    let t = &sim.things[k];
    let d = sim.thing_defs[k];
    let a = &sim.agents[i];
    t.tipped || t.lid <= effective_opens(a) || can_unhook(a, t.lid) || (d.tips && effective_tip_kg(a) >= def().tip_kg)
}

fn nearest_drop_gaze(sim: &Sim, i: usize, gaze_dir: Option<[f64; 3]>, keep: impl Fn(&kingdom::Dropped) -> bool) -> Option<usize> {
    let b = &sim.agents[i].body;
    let lim = def().reach_m + b.t.radius;
    let lim2 = lim * lim;
    (0..sim.drops.len())
        .filter_map(|d| {
            let dr = &sim.drops[d];
            if !keep(dr) {
                return None;
            }
            let dx = b.p[0] - dr.p[0];
            let dy = b.p[1] - dr.p[1];
            let d2 = dx * dx + dy * dy;
            if d2 > lim2 || !sim.can_interact_point(i, dr.p, dr.z + 0.1, None, true) {
                return None;
            }
            let sc = sim.gaze_score(i, dr.p, dr.z + 0.1, gaze_dir)?;
            Some((d, sc))
        })
        .min_by(|a, b_idx| a.1.total_cmp(&b_idx.1).then(a.0.cmp(&b_idx.0)))
        .map(|(d, _)| d)
}

fn drop_at(sim: &Sim, i: usize, at: Pt) -> Option<usize> {
    let a = &sim.agents[i];
    let lim = def().reach_m + a.body.t.radius;
    let can_food = a.cargo == 0 || a.cargo_kind == CargoKind::Food;
    (0..sim.drops.len()).find(|&d| {
        let dr = &sim.drops[d];
        geom::dist(dr.p, at) <= DROP_NAME_M
            && geom::dist(dr.p, a.body.p) <= lim
            && (if dr.is_food() { can_food } else { can_take_material(a, &dr.item) })
            && sim.can_interact_point(i, dr.p, dr.z + 0.1, None, true)
    })
}

const DROP_NAME_M: f64 = 0.05;

fn nearest_drop(sim: &Sim, i: usize, food: bool) -> Option<usize> {
    nearest_drop_gaze(sim, i, None, |dr| dr.is_food() == food)
}

pub fn find_food(sim: &mut Sim, i: usize) -> Option<Target> {
    let mut nav = sim.nav.take();
    let res = find_food_with_nav(sim, nav.as_mut(), i);
    sim.nav = nav;
    res
}

fn find_food_with_nav(sim: &Sim, mut nav: Option<&mut crate::body::nav::Nav>, i: usize) -> Option<Target> {
    let a = &sim.agents[i];
    let p = a.body.p;
    let kd = kingdom::def();
    let desperate = a.vitals.hunger >= kd.hungry_forage_at;
    let open_lim = a.body.t.smell * a.skills.scent_range_mult();
    let wide_open_lim = open_lim * kd.cross_border_smell_mult;
    let closed_share = crate::senses::def().smell.indoor_share;
    let open_cap = effective_opens(a);
    let can_tip_mass = effective_tip_kg(a) >= def().tip_kg;
    let mut best_local: Option<(f64, Target)> = None;
    let mut best_wide: Option<(f64, Target)> = None;
    let consider = |best_local: &mut Option<(f64, Target)>, best_wide: &mut Option<(f64, Target)>, q: Pt, dist: f64, muffled: bool, tgt: Target| {
        let local_lim = if muffled { open_lim * closed_share } else { open_lim };
        let wide_lim = if muffled { wide_open_lim * closed_share } else { wide_open_lim };
        if dist > wide_lim {
            return;
        }
        let wide = dist > local_lim;
        if wide && best_local.is_some() {
            return;
        }
        let base_sc = dist + if wide { kd.rival_turf_penalty_m * 0.5 } else { 0.0 };
        let slot = if wide { best_wide } else { best_local };
        if slot.as_ref().is_some_and(|(bs, _)| base_sc >= *bs) {
            return;
        }
        let risk = kingdom::spot_risk(sim, i, q);
        if risk >= 0.75 && !desperate {
            return;
        }
        let sc_no_turf = base_sc + risk * kd.risk_weight_m;
        if slot.as_ref().is_some_and(|(bs, _)| sc_no_turf >= *bs) {
            return;
        }
        let turf_pen = match (a.kingdom, kingdom::controller_at(sim, q)) {
            (Some(my), Some(ctrl)) if ctrl != my => kd.rival_turf_penalty_m,
            _ => 0.0,
        };
        let sc = sc_no_turf + turf_pen;
        if slot.as_ref().is_none_or(|(bs, _)| sc < *bs) {
            *slot = Some((sc, tgt));
        }
    };
    let wide_open_lim2 = wide_open_lim * wide_open_lim;
    let mut visit_food = |k: usize| {
        let t = &sim.things[k];
        if t.food == 0 || t.indoor != a.body.indoor {
            return;
        }
        let dx = p[0] - t.p[0];
        let dy = p[1] - t.p[1];
        let d2 = dx * dx + dy * dy;
        if d2 > wide_open_lim2 {
            return;
        }
        let d = sim.thing_defs[k];
        if !(t.tipped || t.lid <= open_cap || (d.tips && can_tip_mass)) || !a.body.t.diet.iter().any(|x| *x == d.food) {
            return;
        }
        let muffled = t.lid > 0 && !t.tipped;
        let dist = d2.sqrt();
        let local_lim = if muffled { open_lim * closed_share } else { open_lim };
        let wide = dist > local_lim;
        if wide && best_local.is_some() {
            return;
        }
        let base_sc = dist + if wide { kd.rival_turf_penalty_m * 0.5 } else { 0.0 };
        let cur_best = if wide { &best_wide } else { &best_local };
        if cur_best.as_ref().is_some_and(|(bs, _)| base_sc >= *bs) {
            return;
        }
        let stand_z = if t.indoor.is_some() { a.body.z } else { sim.solids.ground(t.p) };
        if reaches_height(&a.body, stand_z, t, d) && (t.indoor.is_some() || nav.as_deref_mut().is_none_or(|n| n.can_reach(&a.body, p, t.p))) {
            consider(&mut best_local, &mut best_wide, t.p, dist, muffled, Target::Thing(k));
        }
    };
    if let Some(b) = a.body.indoor {
        if let Some(list) = sim.indoor_food_things.get(&b) {
            for &k in list {
                visit_food(k);
            }
        }
    } else if !sim.food_grid.is_empty() {
        let inv = sim.food_grid_inv;
        let x0 = ((p[0] - wide_open_lim) * inv).floor() as i64;
        let x1 = ((p[0] + wide_open_lim) * inv).floor() as i64;
        let y0 = ((p[1] - wide_open_lim) * inv).floor() as i64;
        let y1 = ((p[1] + wide_open_lim) * inv).floor() as i64;
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                if let Some(list) = sim.food_grid.get(&(cx, cy)) {
                    for &k in list {
                        visit_food(k);
                    }
                }
            }
        }
    }
    for (idx, dr) in sim.drops.iter().enumerate() {
        if dr.is_food() && a.body.t.diet.contains(&dr.item) && (a.body.indoor.is_some() || nav.as_deref_mut().is_none_or(|n| n.can_reach(&a.body, p, dr.p))) {
            let dist = geom::dist(p, dr.p);
            consider(&mut best_local, &mut best_wide, dr.p, dist, false, Target::Drop(idx));
        }
    }
    if let Some((_, tgt)) = best_local {
        return Some(tgt);
    }
    if !desperate {
        if let Some((_, tgt)) = best_wide {
            return Some(tgt);
        }
    }
    if a.vitals.hunger >= 0.55 {
        if let Some(k) = a.kingdom {
            if sim.kingdoms.get(k).is_some_and(|s| s.stash > 0)
                && sim.kingdom_den(k).is_some_and(|seat| nav.as_deref_mut().is_none_or(|n| n.can_reach(&a.body, p, seat)))
            {
                return Some(Target::Stash);
            }
        }
    }
    best_wide.map(|(_, tgt)| tgt)
}

pub fn find_water(sim: &mut Sim, i: usize) -> Option<Target> {
    let mut nav = sim.nav.take();
    let res = find_water_with_nav(sim, nav.as_mut(), i);
    sim.nav = nav;
    res
}

fn find_water_with_nav(sim: &Sim, mut nav: Option<&mut crate::body::nav::Nav>, i: usize) -> Option<Target> {
    let a = &sim.agents[i];
    let p = a.body.p;
    let rw = kingdom::def().risk_weight_m;
    let score = |q: Pt| geom::dist(p, q) + kingdom::spot_risk(sim, i, q) * rw;
    let mut best: Option<(f64, Target)> = None;
    for &k in &sim.water_things {
        let t = &sim.things[k];
        if t.indoor != a.body.indoor {
            continue;
        }
        let d = sim.thing_defs[k];
        let stand_z = if t.indoor.is_some() { a.body.z } else { sim.solids.ground(t.p) };
        if !reaches_height(&a.body, stand_z, t, d) {
            continue;
        }
        if t.indoor.is_none() && !nav.as_deref_mut().is_none_or(|n| n.can_reach(&a.body, p, t.p)) {
            continue;
        }
        let sc = score(t.p);
        if best.as_ref().is_none_or(|(b, _)| sc < *b) {
            best = Some((sc, Target::Thing(k)));
        }
    }
    if a.body.indoor.is_none() {
        for r in &sim.solids.water {
            let (q, _, _) = geom::ring_closest(p, r);
            let Some(sq) = nav.as_deref_mut().map_or(Some(q), |n| n.snap(&a.body, q).filter(|&s| n.can_reach(&a.body, p, s))) else { continue };
            let sc = score(sq);
            if best.as_ref().is_none_or(|(b, _)| sc < *b) {
                best = Some((sc, Target::Point(sq)));
            }
        }
    }
    best.map(|x| x.1)
}

fn noise(sim: &mut Sim, i: usize, db: f64, cue: &'static str) {
    let a = &sim.agents[i];
    let n = Noise::new(a.body.p, a.body.indoor, db, sim.now(), a.id, NoiseKind::Action, a.kingdom, None, cue);
    sim.noises.push_back(n);
}

fn tip(sim: &mut Sim, i: usize, k: usize) -> bool {
    let d = sim.thing_defs[k];
    if !d.tips || sim.things[k].tipped || effective_tip_kg(&sim.agents[i]) < def().tip_kg {
        return false;
    }
    sim.things[k].tipped = true;
    sim.train_skill(i, Skill::Strength, 2.5);
    noise(sim, i, crate::senses::def().sound.knock, "bin_crash");
    let s = format!("{} the {} over", actor_verb(&sim.agents[i].name, "tip", "tips"), thing_label(&sim.things[k].kind));
    sim.note(s);
    true
}

fn unhook_lid(sim: &mut Sim, i: usize, k: usize) -> bool {
    if !reaches(sim, i, k) || sim.things[k].tipped || sim.things[k].lid < 2 || !can_unhook(&sim.agents[i], sim.things[k].lid) {
        return false;
    }
    sim.things[k].lid = sim.things[k].lid.saturating_sub(1);
    sim.train_skill(i, Skill::Foraging, 2.0);
    sim.train_skill(i, Skill::Strength, 1.5);
    noise(sim, i, crate::senses::def().sound.lid, "lid_clank");
    let s = format!("{} the restraint on the {}", actor_verb(&sim.agents[i].name, "unhook", "unhooks"), thing_label(&sim.things[k].kind));
    sim.note(s);
    true
}

fn get_at(sim: &mut Sim, i: usize, k: usize, check_eat_cd: bool) -> bool {
    if !reaches(sim, i, k) || sim.things[k].food == 0 || (check_eat_cd && sim.now() < sim.agents[i].next_eat) {
        return false;
    }
    if !sim.things[k].tipped && sim.things[k].lid > effective_opens(&sim.agents[i]) && can_unhook(&sim.agents[i], sim.things[k].lid) {
        unhook_lid(sim, i, k);
    }
    let t = &sim.things[k];
    let d = sim.thing_defs[k];
    let b = &sim.agents[i].body;
    let rel_z = t.z - b.z;
    let climbing = matches!(b.mode, Mode::Climb { .. }) && is_climber(b);
    let needs_tip = t.lid > effective_opens(&sim.agents[i]) || (rel_z + d.height > stand_reach(b) && !climbing && !(d.dig && b.t.dig));
    if !t.tipped && needs_tip && !tip(sim, i, k) {
        return false;
    }
    let s = &crate::senses::def().sound;
    if sim.things[k].lid > 0 && !sim.things[k].tipped {
        noise(sim, i, s.lid, "lid_clank");
    }
    if d.rummage {
        noise(sim, i, s.rummage, "rummage");
    }
    if d.dig {
        noise(sim, i, s.dig, "rummage");
        sim.things[k].dug = Some(dig_spot(sim, i, k));
    }
    let wild = sim.agents[i].role.is_empty() && !sim.agents[i].body.t.person;
    if wild && sim.things[k].home.is_some() && !sim.things[k].mess {
        sim.things[k].mess = true;
        sim.mess_count += 1;
        if let Some(h) = sim.things[k].home.filter(|&h| h < sim.homes.len()) {
            sim.homes[h].mess_count = sim.homes[h].mess_count.saturating_add(1);
        }
    }
    let trap = sim.things[k].home.filter(|_| wild).and_then(|h| def().defence.iter().filter(|d| sim.homes[h].defences.contains(&d.name)).find_map(|d| d.trap_s));
    if let Some(t) = trap {
        let now = sim.now();
        sim.agents[i].mind.defence_until = now + t;
        if let Some(kg) = sim.agents[i].kingdom {
            let until = now + crate::mind::def().threat.shun_h * 2.0 * crate::clock::Clock::hour_secs();
            kingdom::record_danger(sim, kg, sim.things[k].p, until, 1.8);
        }
        let s = format!("{} caught in a trap at the {}", actor_verb(&sim.agents[i].name, "are", "is"), thing_label(&sim.things[k].kind));
        kingdom::chronicle(sim, "trap", s);
    }
    true
}

pub fn carry_material(sim: &mut Sim, i: usize, k: usize) -> bool {
    let name = sim.thing_defs[k].material.as_str();
    let Some(m) = material(name) else { return false };
    if !can_take_material(&sim.agents[i], name) || !reaches(sim, i, k) {
        return false;
    }
    hold_material(sim, i, name, m.cargo());
    begin_action(sim, i, "dig");
    sim.train_skill(i, Skill::Construction, 1.5);
    let s = format!("{} {} from the {}", actor_verb(&sim.agents[i].name, "gather", "gathers"), m.label, thing_label(&sim.things[k].kind));
    sim.note(s);
    true
}

fn hold_material(sim: &mut Sim, i: usize, name: &str, kind: CargoKind) {
    let a = &mut sim.agents[i];
    a.cargo += 1;
    a.cargo_kind = kind;
    a.cargo_material = name.to_string();
    a.cargo_kcal = 0.0;
    a.cargo_from = None;
}

fn dig_spot(sim: &Sim, i: usize, k: usize) -> Pt {
    let b = &sim.agents[i].body;
    let mouth = geom::add(b.p, geom::mul([b.yaw.cos(), b.yaw.sin()], b.t.length * 0.5));
    prop_rect(sim, k).map_or(mouth, |(c, u, half)| rect_face(c, u, half, b.p, DIG_FOOT_M))
}

const DIG_FOOT_M: f64 = 0.24;

pub fn carry_from_thing(sim: &mut Sim, i: usize, k: usize) -> bool {
    let a = &sim.agents[i];
    let most = max_cargo(a);
    if a.cargo >= most || (a.cargo > 0 && a.cargo_kind != CargoKind::Food) || !get_at(sim, i, k, false) {
        return false;
    }
    let spot = sim.things[k].p;
    sim.things[k].food -= 1;
    sim.agents[i].cargo += 1;
    sim.agents[i].cargo_kind = CargoKind::Food;
    sim.agents[i].cargo_kcal = sim.thing_defs[k].kcal;
    sim.agents[i].cargo_from = None;
    if sim.thing_defs[k].dig {
        begin_action(sim, i, "dig");
    }
    sim.train_skill(i, Skill::Foraging, 1.5);
    sim.train_skill(i, Skill::Strength, 0.8);
    kingdom::on_food_foraged(sim, i, spot);
    true
}

pub fn carry_from_drop(sim: &mut Sim, i: usize, d: usize) -> bool {
    let a = &sim.agents[i];
    let most = max_cargo(a);
    let Some(dr) = sim.drops.get(d) else { return false };
    let fits = if dr.is_food() { a.cargo < most && (a.cargo == 0 || a.cargo_kind == CargoKind::Food) } else { can_take_material(a, &dr.item) };
    if !fits {
        return false;
    }
    if geom::dist(a.body.p, sim.drops[d].p) > def().reach_m + a.body.t.radius
        || !sim.can_interact_point(i, sim.drops[d].p, sim.drops[d].z + 0.1, None, true)
    {
        return false;
    }
    let dr = sim.drops.remove(d);
    if !dr.is_food() {
        hold_material(sim, i, &dr.item, dr.kind);
        begin_action(sim, i, "eat");
        let lbl = material(&dr.item).map_or_else(|| dr.item.clone(), |m| m.label.clone());
        let s = format!("{} up {lbl}", actor_verb(&sim.agents[i].name, "pick", "picks"));
        sim.note(s);
        return true;
    }
    sim.agents[i].cargo += 1;
    sim.agents[i].cargo_kind = CargoKind::Food;
    sim.agents[i].cargo_kcal = dr.kcal;
    sim.agents[i].cargo_from = None;
    sim.train_skill(i, Skill::Foraging, 1.2);
    sim.train_skill(i, Skill::Strength, 0.6);
    kingdom::on_food_foraged(sim, i, dr.p);
    true
}

pub fn eat_drop(sim: &mut Sim, i: usize, d: usize) -> bool {
    if d >= sim.drops.len() || !sim.drops[d].is_food() || sim.now() < sim.agents[i].next_eat {
        return false;
    }
    if geom::dist(sim.agents[i].body.p, sim.drops[d].p) > def().reach_m + sim.agents[i].body.t.radius
        || !sim.can_interact_point(i, sim.drops[d].p, sim.drops[d].z + 0.1, None, true)
    {
        return false;
    }
    let dr = sim.drops.remove(d);
    if let Some(giver) = dr.by.filter(|&id| id != sim.agents[i].id) {
        kingdom::adjust_trust(sim, i, giver, kingdom::def().gift_trust_gain);
        let gi = giver as usize;
        kingdom::try_discover_kingdom(sim, gi, i);
        if sim.agents.get(gi).is_some_and(|g| g.kingdom.is_some() && g.kingdom == sim.agents[i].kingdom) {
            kingdom::award_prestige(sim, gi, 1);
        }
        if sim.player == Some(gi) {
            let eater = sim.agents[i].name.clone();
            let att = kingdom::attitude(sim, i, giver).label();
            sim.note(format!("{eater} eats the food you left [{att}]"));
        }
    }
    let mult = sim.agents[i].skills.forage_kcal_mult();
    let next_eat = sim.now() + def().eat_cooldown_s / mult;
    let a = &mut sim.agents[i];
    a.vitals.eat(&a.body.t, dr.kcal * mult);
    a.next_eat = next_eat;
    begin_action(sim, i, "eat");
    sim.train_skill(i, Skill::Foraging, 2.0);
    kingdom::on_food_foraged(sim, i, dr.p);
    if sim.watch && dr.by.is_none_or(|g| sim.player != Some(g as usize)) {
        let s = actor_verb(&sim.agents[i].name, "eat dropped food", "eats dropped food");
        sim.note(s);
    }
    true
}

pub fn eat(sim: &mut Sim, i: usize, k: usize) -> bool {
    if !get_at(sim, i, k, true) {
        return false;
    }
    let spot = sim.things[k].p;
    let mult = sim.agents[i].skills.forage_kcal_mult();
    let kcal = sim.thing_defs[k].kcal * mult;
    sim.things[k].food -= 1;
    let next_eat = sim.now() + def().eat_cooldown_s / mult;
    let a = &mut sim.agents[i];
    a.vitals.eat(&a.body.t, kcal);
    a.next_eat = next_eat;
    begin_action(sim, i, if sim.thing_defs[k].dig { "dig" } else { "eat" });
    sim.train_skill(i, Skill::Foraging, 2.0);
    kingdom::on_food_foraged(sim, i, spot);
    if sim.watch {
        let s = format!("{} from the {}", actor_verb(&sim.agents[i].name, "eat", "eats"), thing_label(&sim.things[k].kind));
        sim.note(s);
    }
    true
}

pub fn find_mess(sim: &mut Sim, i: usize) {
    if sim.mess_count == 0 {
        return;
    }
    let a = &sim.agents[i];
    let (Some(h), true) = (a.home, a.body.t.person) else { return };
    let p = a.body.p;
    let lim2 = def().mess_m * def().mess_m;
    let found: Vec<usize> = sim
        .home_things
        .get(h)
        .into_iter()
        .flatten()
        .copied()
        .filter(|&k| {
            let t = &sim.things[k];
            if !t.mess {
                return false;
            }
            let dx = t.p[0] - p[0];
            let dy = t.p[1] - p[1];
            dx * dx + dy * dy <= lim2
        })
        .collect();
    for k in found {
        let was_tipped = sim.things[k].tipped;
        if sim.things[k].mess {
            sim.things[k].mess = false;
            sim.mess_count = sim.mess_count.saturating_sub(1);
            if h < sim.homes.len() {
                sim.homes[h].mess_count = sim.homes[h].mess_count.saturating_sub(1);
            }
        }
        sim.things[k].tipped = false;
        let lbl = thing_label(&sim.things[k].kind);
        let s = if was_tipped {
            format!("{} rights the overturned {lbl}", sim.agents[i].name)
        } else {
            format!("{} finds a mess at the {lbl}", sim.agents[i].name)
        };
        sim.note(s);
        raid(sim, h);
    }
}

fn raid(sim: &mut Sim, h: usize) {
    let Some(home) = sim.homes.get_mut(h) else { return };
    home.raids += 1;
    let raids = home.raids;
    for d in &def().defence {
        if raids >= d.after && !sim.homes[h].defences.contains(&d.name) {
            sim.homes[h].defences.push(d.name.clone());
            if d.name == "motion_light" && !sim.motion_light_homes.contains(&h) {
                sim.motion_light_homes.push(h);
            }
            if let Some(l) = d.lid {
                if let Some(indices) = sim.home_things.get(h) {
                    for &k in indices {
                        if sim.things[k].lid > 0 {
                            sim.things[k].lid = sim.things[k].lid.max(l);
                        }
                    }
                }
            }
            let share: Vec<Vec<Pt>> = sim.layer.homes.get(h).map(|x| x.share.iter().map(|r| geom::open_ring(r)).collect()).unwrap_or_default();
            let on_share = |p: Pt| share.iter().any(|r| geom::inside(p, r));
            if d.mesh {
                for s in sim.solids.list.iter_mut().filter(|s| matches!(s.owner, crate::body::solids::Owner::Barrier(_))) {
                    if let crate::body::solids::Form::Line { a, b, .. } = s.form {
                        if on_share(geom::lerp(a, b, 0.5)) {
                            s.gap = 0.0;
                        }
                    }
                }
            }
            if d.clear_dens {
                for a in sim.agents.iter_mut() {
                    a.dens.retain(|k| !on_share(sim.layer.dens[*k].p));
                    if a.den.is_some_and(|k| on_share(sim.layer.dens[k].p)) {
                        a.den = a.dens.first().copied();
                    }
                }
            }
            let measure = match d.name.as_str() {
                "strap" => "straps down the bin lids",
                "motion_light" => "switches on a yard motion light",
                "brick" => "weights the bin lids down",
                "fence_mesh" => "patches the yard fence with mesh",
                "trap" => "sets a yard trap",
                "pest_control" => "clears out yard dens",
                other => other,
            };
            sim.note(format!("a household {measure} after {raids} raids"));
        }
    }
}

pub fn restock(sim: &mut Sim) {
    let day = sim.clock.day();
    if sim.last_restock_day == day || sim.clock.hour() < def().restock_hour {
        return;
    }
    sim.last_restock_day = day;
    let share = def().restock_share;
    let sparse_ground = sim.food_things.iter().filter(|&&idx| sim.things[idx].active && sim.things[idx].kind == "shrub_forage").count() > 16;
    let sparse_bins = sim.food_things.iter().filter(|&&idx| sim.things[idx].active && sim.things[idx].indoor.is_none() && sim.things[idx].kind == "home_bin").count() > 16;
    let sparse_bowls = sim.food_things.iter().filter(|&&idx| sim.things[idx].active && sim.things[idx].indoor.is_none() && sim.things[idx].kind == "pet_bowl").count() > 16;
    let ground_share = def().ground_forage_share;
    let bin_share = def().home_bin_share;
    for k in 0..sim.food_things.len() {
        let idx = sim.food_things[k];
        let max = sim.thing_defs[idx].portions;
        let in_season = !sim.thing_defs[idx].seasonal || sim.layer.things.get(idx).is_none_or(|lt| lt.stock > 0.0);
        let t = &mut sim.things[idx];
        if !t.active || t.last_restock == day {
            continue;
        }
        t.last_restock = day;
        if max > 0 && in_season {
            if sparse_ground && t.kind == "shrub_forage" {
                let h = ((idx as u64).wrapping_mul(2654435761) ^ (day as u64).wrapping_mul(11400714819323198485) ^ sim.spec.seed) % 100;
                if (h as f64) < ground_share * 100.0 {
                    t.food = (t.food + 1).min(max);
                }
            } else if (sparse_bins && t.indoor.is_none() && t.kind == "home_bin") || (sparse_bowls && t.indoor.is_none() && t.kind == "pet_bowl") {
                let h = ((idx as u64).wrapping_mul(2654435761) ^ (day as u64).wrapping_mul(11400714819323198485) ^ sim.spec.seed) % 100;
                if (h as f64) < bin_share * 100.0 {
                    t.food = (t.food + 1).min(max);
                }
            } else {
                let add = ((max as f64) * share).ceil() as u32;
                t.food = (t.food + add).min(max);
            }
        }
        t.tipped = false;
        t.dug = None;
    }
    kingdom::decay_memories(sim);
}

fn threaten_step(sim: &mut Sim, i: usize) {
    let bl = &def().blow;
    let me = &sim.agents[i];
    let my_k = me.kingdom;
    let kin = |j: usize| my_k.is_some() && sim.agents[j].kingdom == my_k;
    let fwd = geom::heading(me.body.yaw);
    let target = (0..sim.agents.len())
        .filter(|&j| j != i && !sim.agents[j].body.t.person && sim.agents[j].body.indoor == me.body.indoor && sim.can_reach_agent(i, j, false, bl.threaten_up_m))
        .map(|j| {
            let to = geom::sub(sim.agents[j].body.p, me.body.p);
            let d = geom::len(to);
            (j, d, if d > 1e-6 { geom::dot(to, fwd) / d } else { 1.0 })
        })
        .filter(|&(j, d, _)| d <= bl.threaten_m + sim.agents[j].body.t.radius)
        .min_by(|a, b| kin(a.0).cmp(&kin(b.0)).then(b.2.total_cmp(&a.2)).then(a.1.total_cmp(&b.1)).then(a.0.cmp(&b.0)));
    let Some((j, d, _)) = target else { return };
    if d < 1e-4 {
        return;
    }
    let to = geom::sub(sim.agents[j].body.p, me.body.p);
    let stop = (bl.swipe_m + me.body.t.radius + sim.agents[j].body.t.radius).max(bl.threaten_gap_m);
    let near = me.body.t.radius + sim.agents[j].body.t.radius + bl.threaten_lunge_m;
    let lunge = (d - stop).max(bl.threaten_lunge_m.min(d - near)).max(0.0);
    let mps = bl.threaten_step_mps.min(lunge * crate::body::VEL_DECAY);
    let b = &mut sim.agents[i].body;
    b.yaw = geom::yaw_of(to);
    b.vel = geom::add(b.vel, geom::mul(to, mps / d));
}

fn blow(sim: &mut Sim, i: usize, c: &Command) {
    let bl = &def().blow;
    let now = sim.now();
    let tick = sim.clock.tick;
    if *c == Command::Swipe {
        if now < sim.agents[i].next_contact {
            return;
        }
        sim.agents[i].next_contact = now + 0.45;
        sim.agents[i].attack_until = now + 0.35;
        let fwd = geom::heading(sim.agents[i].body.yaw);
        sim.agents[i].body.vel = geom::add(sim.agents[i].body.vel, geom::mul(fwd, 1.5));
    }
    let me = sim.agents[i].body.clone();
    let my_kingdom = sim.agents[i].kingdom;
    let fwd = geom::heading(me.yaw);
    if *c == Command::Threaten {
        let s = &crate::senses::def().sound;
        let db = s.vocal.get(&me.t.kind).copied().unwrap_or(s.vocal["default"]);
        noise(sim, i, db, "hiss");
        sim.push_combat_event(CombatEvent {
            tick,
            attacker: i,
            target: None,
            pos: me.p,
            z: me.z + me.t.height * 0.5,
            kind: CombatEventKind::Warn,
        });
    }
    let near: Vec<usize> = (0..sim.agents.len())
        .filter(|j| {
            *j != i
                && sim.agents[*j].present
                && !sim.agents[*j].sheltered
                && !sim.agents[*j].body.t.person
                && sim.agents[*j].vitals.health > 0.0
                && (*c != Command::Threaten || sim.agents[*j].body.indoor == me.indoor)
                && sim.can_reach_agent(i, *j, *c == Command::Swipe, if *c == Command::Threaten { bl.threaten_up_m } else { 1.8 })
        })
        .filter(|j| {
            let o = &sim.agents[*j].body;
            let to = geom::sub(o.p, me.p);
            let d = geom::len(to);
            if *c == Command::Swipe {
                let reach = crate::body::melee_reach(&me.t, &o.t);
                let v_reach = me.t.height + o.t.height + 0.15;
                let ang_ok = d < 1e-4 || geom::angle_gap(geom::yaw_of(to), me.yaw).abs() <= bl.swipe_deg.to_radians();
                d <= reach && ang_ok && (o.z - me.z).abs() <= v_reach
            } else {
                let max_d = bl.threaten_m + o.t.radius;
                if d > max_d {
                    return false;
                }
                if d <= 2.2 {
                    return true;
                }
                let dir = [to[0] / d.max(1e-6), to[1] / d.max(1e-6)];
                dir[0] * fwd[0] + dir[1] * fwd[1] >= 0.25
            }
        })
        .collect();
    if *c == Command::Swipe && near.is_empty() {
        sim.push_combat_event(CombatEvent {
            tick,
            attacker: i,
            target: None,
            pos: geom::add(me.p, geom::mul(fwd, 0.7)),
            z: me.z + me.t.height * 0.5,
            kind: CombatEventKind::Whiff,
        });
        return;
    }
    for j in near {
        let same_kingdom = my_kingdom.is_some() && my_kingdom == sim.agents[j].kingdom;
        if *c == Command::Greet {
            let ida = sim.agents[i].id;
            let to_them = geom::sub(sim.agents[j].body.p, sim.agents[i].body.p);
            if geom::len(to_them) > 1e-4 {
                sim.agents[i].body.yaw = geom::yaw_of(to_them);
                sim.agents[j].body.yaw = geom::yaw_of(geom::mul(to_them, -1.0));
            }
            if same_kingdom || sim.agents[j].role.is_empty() {
                let fresh = now >= sim.agents[j].mind.greet_until;
                if fresh {
                    kingdom::greet_kin(sim, i, j);
                } else if Some(i) == sim.player {
                    let o_name = sim.agents[j].name.clone();
                    let o_kind = sim.agents[j].body.t.kind.clone();
                    let idb = sim.agents[j].id;
                    let trust = kingdom::trust_of(&sim.agents[j], ida);
                    sim.push_interaction_event(crate::world::InteractionEvent {
                        tick,
                        kind: crate::world::InteractionKind::Greet,
                        actor_id: ida,
                        target_id: Some(idb),
                        den_idx: sim.agents[j].den,
                        kingdom: sim.agents[j].kingdom.filter(|&k| sim.is_kingdom_discovered(k)),
                        trust_before: trust,
                        trust_after: trust,
                        posture: "touches noses again in recognition".into(),
                        cue: crate::world::vocal_cue(&o_kind).into(),
                        subtitle: format!("{o_name} recognises your scent."),
                    });
                }
                sim.agents[j].mind.react = Some(crate::mind::Reaction {
                    does: "greet".into(),
                    at: ida,
                    until: now + 7.5,
                });
                let gv = actor_verb(&sim.agents[i].name, "greet", "greets");
                let s = if same_kingdom {
                    format!("{gv} kin {}", sim.agents[j].name)
                } else {
                    let att = kingdom::attitude(sim, j, sim.agents[i].id).label();
                    format!("{gv} {} [{att}]", sim.agents[j].name)
                };
                sim.note(s);
                continue;
            }
            if matches!(sim.agents[j].role.as_str(), "cat" | "dog") {
                if kingdom::is_hostile_toward(sim, j, ida) {
                    continue;
                }
                let o_name = sim.agents[j].name.clone();
                let o_role = sim.agents[j].role.clone();
                let o_kind = sim.agents[j].body.t.kind.clone();
                let idb = sim.agents[j].id;
                let fresh = now >= sim.agents[j].mind.greet_until;
                let trust_before = kingdom::trust_of(&sim.agents[j], ida);
                if fresh {
                    kingdom::adjust_trust(sim, j, ida, 0.08);
                    sim.agents[j].mind.greet_until = now + 20.0;
                }
                let trust_after = kingdom::trust_of(&sim.agents[j], ida);
                sim.agents[j].mind.react = Some(crate::mind::Reaction {
                    does: "greet".into(),
                    at: ida,
                    until: now + 5.5,
                });
                if Some(i) == sim.player {
                    let posture = if o_role == "cat" {
                        "slow-blinks and flicks its tail"
                    } else {
                        "sniffs curiously and wags its tail"
                    };
                    sim.push_interaction_event(crate::world::InteractionEvent {
                        tick,
                        kind: crate::world::InteractionKind::Greet,
                        actor_id: ida,
                        target_id: Some(idb),
                        den_idx: None,
                        kingdom: None,
                        trust_before,
                        trust_after,
                        posture: posture.into(),
                        cue: crate::world::vocal_cue(&o_kind).into(),
                        subtitle: format!("{o_name} {posture}."),
                    });
                }
                let gv = actor_verb(&sim.agents[i].name, "greet", "greets");
                sim.note(format!("{gv} {o_name}"));
                continue;
            }
        }
        let mut dmg_mult = 1.0;
        let mut nerve_mult = 1.0;
        let attacker_id = sim.agents[i].id;
        if *c == Command::Swipe {
            if same_kingdom {
                if let Some(k) = my_kingdom {
                    kingdom::exile_from(sim, i, k);
                }
            } else {
                let (dm, nm) = kingdom::resolve_defence_on_hit(sim, i, j);
                dmg_mult = dm;
                nerve_mult = nm;
                if dmg_mult <= 0.0 {
                    sim.push_combat_event(CombatEvent {
                        tick,
                        attacker: i,
                        target: Some(j),
                        pos: sim.agents[j].body.p,
                        z: sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5,
                        kind: CombatEventKind::Stun,
                    });
                    continue;
                }
            }
            kingdom::drop_food(sim, j, "knocked loose");
            kingdom::adjust_trust(sim, j, attacker_id, -kingdom::def().grudge_trust_loss);
            let skill_dmg = sim.agents[i].skills.combat_damage_mult();
            let ratio = sim.agents[i].body.t.mass / sim.agents[j].body.t.mass.max(f64::EPSILON);
            sim.agents[j].vitals.hurt(kingdom::def().contact_hurt * ratio.min(1.0) * dmg_mult * skill_dmg);
            let to = geom::sub(sim.agents[j].body.p, me.p);
            let push_dir = if geom::len(to) > 1e-4 { geom::norm(to) } else { fwd };
            sim.agents[j].body.vel = geom::add(sim.agents[j].body.vel, geom::mul(push_dir, 2.8));
            sim.agents[j].hit_until = now + 0.25;
            sim.agents[j].mind.aware.insert(attacker_id, 2.0);
            sim.agents[j].mind.next_think = now;
            sim.push_combat_event(CombatEvent {
                tick,
                attacker: i,
                target: Some(j),
                pos: sim.agents[j].body.p,
                z: sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5,
                kind: CombatEventKind::Hit,
            });
            sim.train_skill(i, Skill::Combat, 2.5);
            sim.train_skill(j, Skill::Combat, 1.0);
        } else if *c == Command::Threaten {
            sim.agents[j].mind.aware.insert(attacker_id, 1.5);
            sim.train_skill(i, Skill::Combat, 1.0);
        }
        let skill_nerve = sim.agents[i].skills.combat_nerve_mult();
        let hit = match c {
            Command::Swipe => bl.swipe_nerve * nerve_mult * skill_nerve * (kingdom::effective_mass(sim, i) / kingdom::effective_mass(sim, j).max(f64::EPSILON)).clamp(0.45, 2.2),
            Command::Threaten => bl.threaten_nerve * skill_nerve * (kingdom::effective_mass(sim, i) / kingdom::effective_mass(sim, j).max(f64::EPSILON) * bl.threaten_mass_k).clamp(0.6, 2.2),
            _ => -bl.threaten_nerve,
        };
        let o = &mut sim.agents[j];
        o.mind.nerve = (o.mind.nerve - hit).min(1.0);
        let broken = o.mind.nerve <= 0.0 || (*c == Command::Swipe && o.vitals.health < 0.35);
        if broken {
            let is_pet = o.role == "dog" || o.role == "cat";
            let tgt_p = o.body.p;
            let tgt_z = o.body.z + o.body.t.height * 0.5;
            kingdom::retreat_from(sim, j, i);
            sim.push_combat_event(CombatEvent {
                tick,
                attacker: i,
                target: Some(j),
                pos: tgt_p,
                z: tgt_z,
                kind: CombatEventKind::Flee,
            });
            if is_pet && sim.agents[i].kingdom.is_some() {
                kingdom::award_prestige(sim, i, 2);
            }
            let s = format!("{} {} off", actor_verb(&sim.agents[i].name, "send", "sends"), sim.agents[j].name);
            sim.note(s);
        } else if *c == Command::Greet {
            o.mind.react = None;
        } else if *c == Command::Swipe {
            let combat_capable = o.has_mind
                && !o.body.t.can_fly
                && !matches!(o.body.t.defence.as_str(), "curl" | "play_dead")
                && o.body.t.mass >= me.t.mass * 0.25;
            if combat_capable {
                let face = geom::sub(me.p, o.body.p);
                if geom::len(face) > 1e-4 {
                    o.body.yaw = geom::yaw_of(face);
                }
                o.mind.threat = None;
                o.mind.hide_until = 0.0;
                o.mind.telegraph_until = 0.0;
                o.mind.react = Some(Reaction { does: "chase".into(), at: attacker_id, until: now + 15.0 });
            } else if o.has_mind {
                let tgt_p = o.body.p;
                let tgt_z = o.body.z + o.body.t.height * 0.5;
                kingdom::retreat_from(sim, j, i);
                sim.push_combat_event(CombatEvent {
                    tick,
                    attacker: i,
                    target: Some(j),
                    pos: tgt_p,
                    z: tgt_z,
                    kind: CombatEventKind::Flee,
                });
            }
            let s = format!("{} at {} — it flinches back", actor_verb(&sim.agents[i].name, "swipe", "swipes"), sim.agents[j].name);
            sim.note(s);
        } else if *c == Command::Threaten {
            let answers = o.has_mind
                && !o.body.t.can_fly
                && !matches!(o.body.t.defence.as_str(), "curl" | "play_dead" | "spray")
                && o.body.t.mass >= me.t.mass * 0.25
                && !o.mind.react.as_ref().is_some_and(|r| r.at == attacker_id && matches!(r.does.as_str(), "chase" | "strike" | "bark"));
            if answers {
                let face = geom::sub(me.p, o.body.p);
                if geom::len(face) > 1e-4 {
                    o.body.yaw = geom::yaw_of(face);
                }
                o.mind.react = Some(Reaction { does: "warn".into(), at: attacker_id, until: now + bl.threaten_react_s });
                let sd = &crate::senses::def().sound;
                let db = sd.vocal.get(&o.body.t.kind).copied().unwrap_or(sd.vocal["default"]);
                noise(sim, j, db, "hiss");
            }
            let s = format!("{} {}", actor_verb(&sim.agents[i].name, "threaten", "threatens"), sim.agents[j].name);
            sim.note(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Spawn, Spec};
    use map::game::{Den, GameLayer, Kingdom};
    use map::schema::{Barrier, Map, Meta};

    fn walled_map() -> Map {
        Map {
            meta: Meta { half_size: 40.0, ..Meta::default() },
            barriers: vec![Barrier {
                kind: "wall".into(),
                line: vec![[0.0, -12.0], [0.0, 12.0]],
                height: 2.5,
                thickness: Some(0.3),
                see_through: Some(0.0),
                ..Barrier::default()
            }],
            ..Map::default()
        }
    }

    #[test]
    fn wall_blocks_den_discovery_claim_drops_seats_and_campaign_join() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let map = walled_map();
        let mut layer = GameLayer { seed: 9, ..GameLayer::default() };
        layer.dens.push(Den {
            species: "fox".into(),
            kind: "earth".into(),
            p: [1.5, 0.0],
            facing: [1.0, 0.0],
            entrance: [0.25, 0.25],
            sleeps: 1,
            ..Den::default()
        });
        layer.dens.push(Den {
            species: "fox".into(),
            kind: "earth".into(),
            p: [1.5, 2.0],
            facing: [1.0, 0.0],
            entrance: [0.25, 0.25],
            sleeps: 1,
            ..Den::default()
        });
        layer.kingdoms.push(Kingdom {
            name: "Brick Ward".into(),
            seat: Some(1),
            ..Kingdom::default()
        });
        let spec = Spec {
            start: "2026-06-15 23:00:00".into(),
            seed: 9,
            bare: true,
            player: Some(Spawn { kind: "fox".into(), at: [-1.5, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.agents[p].body.yaw = 0.0;
        sim.discover_kingdom(0);
        sim.drops.push(kingdom::Dropped {
            kind: crate::world::CargoKind::Food,
            p: [1.2, 0.0],
            z: 0.0,
            kcal: 80.0,
            item: "scrap".into(),
            at: 0.0,
            owner: None,
            by: None,
        });
        sim.kingdoms[0].stash = 2;
        sim.campaigns.push(kingdom::Campaign {
            id: 42,
            kind: kingdom::CampaignKind::Raid,
            attacker: 0,
            target_kingdom: 0,
            objective: [2.0, 0.0],
            leader: 999,
            members: vec![],
            phase: kingdom::CampaignPhase::Advancing,
            started_at: 0.0,
            expires_at: 600.0,
            progress: 0.0,
            loot: 0,
            player_joined: false,
            heavy_order: kingdom::GroupOrder::initial([2.0, 0.0], [1.0, 0.0], 0.0),
            agile_order: kingdom::GroupOrder::initial([2.0, 0.0], [1.0, 0.0], 0.0),
        });

        assert_eq!(sim.visible_den_near(p, 5.5), None);
        assert_eq!(kingdom::vacant_den_near(&sim, p, 4.5), None);
        assert_eq!(kingdom::seat_near(&sim, p), None);
        assert_eq!(kingdom::build_target(&sim, p), None);
        assert_eq!(nearest_drop(&sim, p, true), None);
        assert!(!carry_from_drop(&mut sim, p, 0));
        assert!(!eat_drop(&mut sim, p, 0));
        assert!(!kingdom::claim_den(&mut sim, p));
        let acts = actions(&sim, p);
        assert!(!acts.iter().any(|(_, c, _)| matches!(c, Command::ClaimDen | Command::Stash(_) | Command::JoinCampaign(_))));
        sim.step(&[Command::JoinCampaign(42)]);
        assert!(!sim.campaigns[0].player_joined);

        sim.agents[p].body.p = [1.5, -1.5];
        sim.agents[p].body.yaw = -std::f64::consts::FRAC_PI_2;
        assert_eq!(sim.visible_den_near(p, 5.5), None);
        assert_eq!(sim.visible_den_near_gaze(p, 5.5, Some([0.0, 1.0, 0.0])), Some(0));
        assert_eq!(sim.visible_den_near_gaze(p, 5.5, Some([0.0, -1.0, 0.0])), None);
        sim.agents[p].body.p = [1.5, -0.8];
        sim.agents[p].body.yaw = -std::f64::consts::FRAC_PI_2;
        assert_eq!(sim.visible_den_near(p, 5.5), None);
        sim.agents[p].body.p = [1.5, -1.5];
        sim.agents[p].body.yaw = std::f64::consts::FRAC_PI_2;
        assert_eq!(sim.visible_den_near(p, 5.5), Some(0));
        assert_eq!(kingdom::vacant_den_near(&sim, p, 4.5).map(|x| x.0), Some(0));
        assert!(actions(&sim, p).iter().any(|(_, c, _)| matches!(c, Command::ClaimDen)));
        assert!(action_target(&sim, p, &Command::ClaimDen).is_some());
        assert!(kingdom::claim_den(&mut sim, p));
    }

    #[test]
    fn gaze_tie_breaking_and_cone_blocks_behind_back_targets() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let map = Map { meta: Meta { half_size: 40.0, ..Meta::default() }, ..Map::default() };
        let mut layer = GameLayer { seed: 11, ..GameLayer::default() };
        layer.things.push(map::game::Thing {
            kind: "pet_bowl".into(),
            p: [0.85, 0.45],
            from: "test".into(),
            ..map::game::Thing::default()
        });
        layer.things.push(map::game::Thing {
            kind: "street_bin".into(),
            p: [1.10, 0.0],
            from: "test".into(),
            ..map::game::Thing::default()
        });
        let spec = Spec {
            start: "2026-06-15 23:00:00".into(),
            seed: 11,
            bare: true,
            player: Some(Spawn { kind: "red_fox".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.drops.push(kingdom::Dropped {
            kind: crate::world::CargoKind::Food,
            p: [-0.5, 0.0],
            z: 0.0,
            kcal: 60.0,
            item: "scraps".into(),
            at: 0.0,
            owner: None,
            by: None,
        });

        let ahead = actions_with_gaze(&sim, p, Some([1.0, 0.0, 0.0]));
        let eat_ahead = ahead.iter().find(|(_, c, _, _)| matches!(c, Command::Eat)).expect("eat street bin ahead");
        assert!(eat_ahead.2.contains("street bin"), "expected reticle-aligned street bin over closer off-axis pet bowl, got {}", eat_ahead.2);
        assert!(eat_ahead.3.is_some_and(|pt| (pt[0] - 1.10).abs() < 1e-4));

        let angled = actions_with_gaze(&sim, p, Some([0.85, 0.45, 0.0]));
        let eat_bowl = angled.iter().find(|(_, c, _, _)| matches!(c, Command::Eat)).expect("eat pet bowl");
        assert!(eat_bowl.2.contains("pet bowl"), "looking at pet bowl should select it, got {}", eat_bowl.2);

        sim.things[0].active = false;
        sim.things[1].active = false;
        let looking_forward = actions_with_gaze(&sim, p, Some([1.0, 0.0, 0.0]));
        assert!(!looking_forward.iter().any(|(_, c, _, _)| matches!(c, Command::Eat | Command::Carry | Command::PickUp(_))), "drop behind back must not offer prompt");
        let looking_back = actions_with_gaze(&sim, p, Some([-1.0, 0.0, 0.0]));
        assert!(looking_back.iter().any(|(_, c, _, _)| matches!(c, Command::Eat)), "looking directly at drop <=0.65m ahead should offer Eat");
    }

    #[test]
    fn pick_up_takes_the_named_bundle_not_its_neighbour() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let map = Map { meta: Meta { half_size: 40.0, ..Meta::default() }, ..Map::default() };
        let layer = GameLayer { seed: 11, ..GameLayer::default() };
        let spec = Spec {
            start: "2026-06-15 23:00:00".into(),
            seed: 11,
            bare: true,
            player: Some(Spawn { kind: "eurasian_badger".into(), at: [0.0, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        sim.agents[p].body.yaw = 0.0;
        let bundle = |item: &str, kind: CargoKind, at: Pt| kingdom::Dropped { kind, p: at, z: 0.0, kcal: 0.0, item: item.into(), at: 0.0, owner: None, by: None };
        sim.drops.push(bundle("leaf_litter", CargoKind::Bedding, [0.42, 0.12]));
        sim.drops.push(bundle("brushwood", CargoKind::Brace, [0.55, -0.2]));
        let cmd = Command::PickUp([0.55, -0.2]);
        assert_eq!(Command::parse(&cmd.text()).expect("parse"), cmd);
        sim.step(&[cmd]);
        assert_eq!(sim.agents[p].cargo_material, "brushwood", "the named bundle is taken");
        assert_eq!(sim.drops.len(), 1);
        assert_eq!(sim.drops[0].item, "leaf_litter", "the neighbouring bundle stays on the ground");
    }

    #[test]
    fn coyote_buffer_and_ledge_assist_jump_responsiveness() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut map = Map { meta: Meta { half_size: 40.0, ..Meta::default() }, ..Map::default() };
        map.yard_objects.push(map::schema::YardObject {
            kind: "raised_bed".into(),
            rings: vec![vec![[-4.0, -2.0], [0.0, -2.0], [0.0, 2.0], [-4.0, 2.0], [-4.0, -2.0]]],
            height: 0.8,
            ..map::schema::YardObject::default()
        });
        map.barriers.push(Barrier {
            kind: "fence".into(),
            line: vec![[12.0, 0.35], [12.0, 1.35]],
            height: 0.9,
            form: "panel".into(),
            thickness: Some(0.1),
            ..Barrier::default()
        });
        let spec = Spec {
            start: "2026-06-15 23:00:00".into(),
            seed: 12,
            bare: true,
            player: Some(Spawn { kind: "red_fox".into(), at: [-0.5, 0.0], age: 2.0, name: "you".into(), goal: None, gait: None }),
            ..Spec::default()
        };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");
        let p = sim.player.unwrap();
        sim.agents[p].body.z = 0.8;
        sim.agents[p].body.on = sim.solids.floor([-0.5, 0.0], sim.agents[p].body.t.radius, 1.2, None).1;
        sim.step(&[Command::Steer { dir: [1.0, 0.0], gait: Gait::Run }]);
        for _ in 0..3 {
            sim.step(&[]);
            if sim.agents[p].body.mode == Mode::Air {
                break;
            }
        }
        assert_eq!(sim.agents[p].body.mode, Mode::Air);
        sim.step(&[Command::Jump]);
        assert!(sim.agents[p].body.vz > 1.5, "coyote_s jump after stepping off ledge must launch upward, vz={}", sim.agents[p].body.vz);

        sim.agents[p].body.p = [5.0, 0.0];
        sim.agents[p].body.z = 0.08;
        sim.agents[p].body.vz = -1.6;
        sim.agents[p].body.mode = Mode::Air;
        sim.agents[p].body.on = None;
        sim.controls.ground_at = -10.0;
        sim.step(&[Command::Steer { dir: [1.0, 0.0], gait: Gait::Walk }, Command::Jump]);
        for _ in 0..4 {
            sim.step(&[]);
        }
        assert_eq!(sim.agents[p].body.mode, Mode::Air);
        assert!(sim.agents[p].body.vz > 1.5, "buffered jump before landing must trigger on touchdown, vz={}", sim.agents[p].body.vz);

        sim.agents[p].body.p = [10.0, 0.0];
        sim.agents[p].body.z = 0.0;
        sim.agents[p].body.vz = 0.0;
        sim.agents[p].body.mode = Mode::Ground;
        sim.controls.dir = [1.0, 0.0];
        sim.controls.jump_at = Some(sim.now());
        let it = player_intent(&mut sim, p);
        assert!(it.dir[1] > 0.1, "assist_deg should gently steer jump toward nearby climbable/mountable fence top, got {:?}", it.dir);
    }

    #[test]
    fn hostile_react_and_grudge_suppress_greet_command() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let map = Map { meta: Meta { half_size: 30.0, ..Meta::default() }, ..Map::default() };
        let spec = Spec {
            start: "2026-06-15 23:00:00".into(),
            seed: 19,
            bare: true,
            player: Some(Spawn { kind: "stone_marten".into(), at: [0.0, 0.0], age: 2.0, name: "Sable".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [1.0, 0.0], age: 3.0, name: "Milo".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, GameLayer::default(), spec).expect("sim");
        let p = sim.player.unwrap();
        let pid = sim.agents[p].id;

        let calm = actions(&sim, p);
        assert!(calm.iter().any(|(_, c, _)| matches!(c, Command::Greet)));

        for does in ["warn", "stalk", "chase"] {
            sim.agents[0].mind.react = Some(crate::mind::Reaction { does: does.into(), at: pid, until: sim.now() + 10.0 });
            let list = actions(&sim, p);
            assert!(!list.iter().any(|(_, c, _)| matches!(c, Command::Greet)), "Greet must be suppressed during {does}");
            assert!(list.iter().any(|(_, c, _)| matches!(c, Command::Swipe | Command::Threaten)));
        }

        sim.agents[0].mind.react = None;
        sim.agents[0].mind.memory.insert(pid, -0.6);
        let grudged = actions(&sim, p);
        assert!(!grudged.iter().any(|(_, c, _)| matches!(c, Command::Greet)), "Greet must be suppressed for Grudge attitude");
    }

    #[test]
    fn reaches_height_blocks_ground_small_animal_on_tall_upright_bin_and_allows_tipped_perched_or_climbing() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let map = Map { meta: Meta { half_size: 30.0, ..Meta::default() }, ..Map::default() };
        let mut layer = GameLayer { seed: 23, ..GameLayer::default() };
        layer.things.push(map::game::Thing {
            kind: "home_bin".into(),
            p: [0.8, 0.0],
            from: "test".into(),
            ..map::game::Thing::default()
        });
        layer.things.push(map::game::Thing {
            kind: "bird_bath".into(),
            p: [0.0, 0.8],
            from: "test".into(),
            ..map::game::Thing::default()
        });
        layer.things.push(map::game::Thing {
            kind: "pet_bowl".into(),
            p: [-0.8, 0.0],
            from: "test".into(),
            ..map::game::Thing::default()
        });
        let spec = Spec {
            start: "2026-06-15 23:00:00".into(),
            seed: 23,
            bare: true,
            player: Some(Spawn { kind: "stone_marten".into(), at: [0.0, 0.0], age: 2.0, name: "Sable".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "red_fox".into(), at: [0.1, 0.0], age: 2.0, name: "Vixen".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        let fox = 0;

        sim.things[0].lid = 0;
        assert!(!reaches(&sim, p, 0), "ground stone marten must not reach upright 1.07m home_bin");
        assert!(!reaches(&sim, p, 1), "ground stone marten must not reach upright 0.70m bird_bath");
        assert!(reaches(&sim, p, 2), "ground stone marten must reach low 0.08m pet_bowl");

        sim.agents[p].body.z = 0.90;
        assert!(reaches(&sim, p, 0), "elevated/perched stone marten at 0.90m must reach 1.07m home_bin top");
        sim.agents[p].body.z = 0.0;

        sim.agents[p].body.mode = Mode::Climb { solid: 0, normal: [1.0, 0.0], up: true };
        assert!(reaches(&sim, p, 0), "climbing stone marten must reach 1.07m home_bin");
        sim.agents[p].body.mode = Mode::Ground;

        sim.things[0].tipped = true;
        assert!(reaches(&sim, p, 0), "ground stone marten must reach tipped home_bin");
        sim.things[0].tipped = false;

        assert!(reaches(&sim, fox, 0), "6kg red_fox can reach upright home_bin to tip it");
        assert!(get_at(&mut sim, fox, 0, false), "red_fox eating from upright 1.07m home_bin must tip it first");
        assert!(sim.things[0].tipped);
    }

    #[test]
    fn every_offered_focus_action_is_simultaneously_reachable() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let map = Map { meta: Meta { half_size: 60.0, ..Meta::default() }, ..Map::default() };
        let mut layer = GameLayer { seed: 41, ..GameLayer::default() };
        layer.dens.push(map::game::Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [6.0, 0.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.3, 0.3],
            sleeps: 4,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: "test".into(),
        });
        layer.dens.push(map::game::Den {
            species: "raccoon".into(),
            kind: "hollow".into(),
            p: [40.0, 0.0],
            z: 0.0,
            facing: [-1.0, 0.0],
            entrance: [0.3, 0.3],
            sleeps: 4,
            nursery: false,
            latrine: None,
            holes: vec![],
            from: "test".into(),
        });
        layer.kingdoms.push(map::game::Kingdom {
            name: "Cedar Canopy".into(),
            seat: Some(0),
            members: 3,
            makeup: std::collections::BTreeMap::from([("raccoon".into(), 3)]),
            rings: vec![],
        });
        layer.kingdoms.push(map::game::Kingdom {
            name: "Pine Reach".into(),
            seat: Some(1),
            members: 3,
            makeup: std::collections::BTreeMap::from([("raccoon".into(), 3)]),
            rings: vec![],
        });
        let spec = Spec {
            start: "2026-06-15 22:00:00".into(),
            seed: 41,
            bare: true,
            player: Some(Spawn { kind: "skunk".into(), at: [0.0, 0.0], age: 2.0, name: "Pip".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "raccoon".into(), at: [2.2, 0.0], age: 3.0, name: "Elm".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let p = sim.player.unwrap();
        let ruler = 0;
        sim.agents[ruler].kingdom = Some(0);
        sim.agents[ruler].rank = kingdom::Rank::Ruler;
        sim.agents[ruler].den = Some(0);
        sim.discover_kingdom(0);
        sim.completed_kingdom_quests.insert(0);
        sim.cred[0] = kingdom::def().join_cred;
        let rid = sim.agents[ruler].id;
        sim.mark_quest_offered(rid);
        sim.campaigns.push(kingdom::Campaign {
            id: 7,
            kind: kingdom::CampaignKind::Skirmish,
            attacker: 0,
            target_kingdom: 1,
            objective: [40.0, 0.0],
            leader: rid,
            members: vec![rid],
            phase: kingdom::CampaignPhase::Advancing,
            started_at: sim.now(),
            expires_at: sim.now() + 300.0,
            progress: 0.0,
            loot: 0,
            player_joined: false,
            heavy_order: kingdom::GroupOrder::initial([2.2, 0.0], [1.0, 0.0], 0.0),
            agile_order: kingdom::GroupOrder::initial([2.2, 0.0], [1.0, 0.0], 0.0),
        });

        let offer = resolve_focus(&sim, p, Some([1.0, 0.0, 0.0])).expect("focus offer on ruler");
        assert_eq!(offer.target, FocusTarget::Animal(ruler));
        let cmds: Vec<&Command> = offer.actions.iter().map(|a| &a.cmd).collect();
        assert!(cmds.iter().any(|c| matches!(c, Command::Greet)), "Greet missing from focus offer: {cmds:?}");
        assert!(cmds.iter().any(|c| matches!(c, Command::AcceptQuest(id) if *id == rid)), "AcceptQuest missing from focus offer: {cmds:?}");
        assert!(cmds.iter().any(|c| matches!(c, Command::JoinKingdom(0))), "JoinKingdom missing from focus offer: {cmds:?}");
        assert!(cmds.iter().any(|c| matches!(c, Command::JoinCampaign(7))), "JoinCampaign missing from focus offer: {cmds:?}");
    }
}
