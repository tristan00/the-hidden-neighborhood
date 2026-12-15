//! Actions on things and bodies: the player's commands (with a text form for logs and the agent
//! API), the controller (jump buffer and coyote time), eating from the game layer's things with
//! reach, lids and tipping, drinking, knocking, the player's blows on pets, daily restocking, and
//! households taking defences after raids. Values in `defs/sim/act.toml`.

use crate::body::{Gait, Intent, Mode};
use crate::geom::{self, Pt};
use crate::kingdom;
use crate::mind::Target;
use crate::world::{Noise, NoiseKind, Sim};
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
    /// food is got at by rummaging (a bag in a bin) or by digging (soil, a bed, a compost heap)
    #[serde(default)]
    pub rummage: bool,
    #[serde(default)]
    pub dig: bool,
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
    /// closes the gaps of the barriers on the home's share
    #[serde(default)]
    pub mesh: bool,
    /// an animal feeding at the home's things is held this long (s)
    #[serde(default)]
    pub trap_s: Option<f64>,
    /// dens on the home's share are cleared: their animals have no den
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

/// human-readable naturalistic name for a game thing kind (avoids raw snake_case in prompts & feed)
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
        other => other,
    }
}

/// conjugate an action phrase cleanly for `"you"` vs named third-person animals
pub(crate) fn actor_verb(name: &str, you_verb: &str, third_verb: &str) -> String {
    if name.eq_ignore_ascii_case("you") {
        format!("{name} {you_verb}")
    } else {
        format!("{name} {third_verb}")
    }
}

/// what the player asks for
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// move along (x, y) (length up to 1) at a gait
    Steer { dir: Pt, gait: Gait },
    Jump,
    /// let go of what it climbs
    Drop,
    Eat,
    Drink,
    Knock,
    Swipe,
    Threaten,
    Greet,
    Vocal,
    /// take a portion from the nearest food into the body's cargo
    Carry,
    /// cache a carried portion at a tolerant kingdom's seat larder
    Stash,
    /// join a kingdom once cred crosses threshold
    JoinKingdom(usize),
    /// leave current kingdom, returning to Independent
    LeaveKingdom,
    /// accept the starter quest offered by a kingdom's ruler or wardens
    AcceptQuest(usize),
    /// join an active military campaign (Skirmish, Raid, or Defence)
    JoinCampaign(u32),
    /// launch a Border Skirmish or Stash Raid (Warden or Ruler)
    StartCampaign { kind: kingdom::CampaignKind, target: usize },
    /// set diplomacy with a neighboring kingdom (Ruler only)
    SetDiplomacy { target: usize, state: kingdom::Diplomacy },
    /// skip ahead to when the player's kind is out
    Skip,
}

impl Command {
    pub fn text(&self) -> String {
        match self {
            Command::Steer { dir, gait } => format!("steer {} {} {}", dir[0], dir[1], gait.name()),
            Command::JoinKingdom(k) => format!("join_kingdom {k}"),
            Command::LeaveKingdom => "leave_kingdom".into(),
            Command::AcceptQuest(k) => format!("accept_quest {k}"),
            Command::JoinCampaign(id) => format!("join_campaign {id}"),
            Command::StartCampaign { kind, target } => format!("start_campaign {} {target}", kind.name()),
            Command::SetDiplomacy { target, state } => format!("set_diplomacy {target} {}", state.name()),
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
            ["knock"] => Command::Knock,
            ["swipe"] => Command::Swipe,
            ["threaten"] => Command::Threaten,
            ["greet"] => Command::Greet,
            ["vocal"] => Command::Vocal,
            ["carry"] => Command::Carry,
            ["stash"] => Command::Stash,
            ["join_kingdom", k] => Command::JoinKingdom(k.parse().context("join_kingdom")?),
            ["leave_kingdom"] => Command::LeaveKingdom,
            ["accept_quest", k] => Command::AcceptQuest(k.parse().context("accept_quest")?),
            ["join_campaign", id] => Command::JoinCampaign(id.parse().context("join_campaign")?),
            ["start_campaign", kind, target] => Command::StartCampaign {
                kind: kingdom::CampaignKind::parse(kind).with_context(|| format!("no campaign kind {kind}"))?,
                target: target.parse().context("start_campaign target")?,
            },
            ["set_diplomacy", target, state] => Command::SetDiplomacy {
                target: target.parse().context("set_diplomacy target")?,
                state: kingdom::Diplomacy::parse(state).with_context(|| format!("no diplomacy {state}"))?,
            },
            ["skip"] => Command::Skip,
            _ => bail!("not a command: {s:?}"),
        })
    }
}

/// the player's held controls
#[derive(Clone, Debug, Default)]
pub struct Controls {
    pub dir: Pt,
    pub gait: Option<Gait>,
    pub jump_at: Option<f64>,
    pub drop: bool,
    pub ground_at: f64,
    /// since when the player has pressed against a solid (auto-mount)
    pub blocked_at: Option<f64>,
}

pub fn command(sim: &mut Sim, c: &Command) {
    let Some(i) = sim.player else { return };
    let now = sim.now();
    match c {
        Command::Steer { dir, gait } => {
            sim.controls.dir = *dir;
            sim.controls.gait = Some(*gait);
        }
        Command::Jump => sim.controls.jump_at = Some(now),
        Command::Drop => {
            if !matches!(sim.agents[i].body.mode, Mode::Climb { .. }) && sim.agents[i].cargo > 0 {
                kingdom::drop_food(sim, i, "dropped");
            } else {
                sim.controls.drop = true;
            }
        }
        Command::Eat => {
            if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied()) {
                eat(sim, i, k);
            } else if let Some(d) = nearest_drop(sim, i) {
                eat_drop(sim, i, d);
            } else if kingdom::eat_from_stash(sim, i) {
            } else if let Some(rival) = kingdom::rival_stash_near(sim, i) {
                kingdom::raid_stash(sim, i, rival, false);
            } else if sim.agents[i].cargo > 0 && now >= sim.agents[i].next_eat {
                // eat what it carries
                sim.agents[i].cargo -= 1;
                let kcal = sim.agents[i].cargo_kcal;
                let t = sim.agents[i].body.t.clone();
                sim.agents[i].vitals.eat(&t, kcal);
                sim.agents[i].next_eat = now + def().eat_cooldown_s;
            }
        }
        Command::Carry => {
            if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied()) {
                carry_from_thing(sim, i, k);
            } else if let Some(d) = nearest_drop(sim, i) {
                carry_from_drop(sim, i, d);
            } else if let Some(rival) = kingdom::rival_stash_near(sim, i) {
                kingdom::raid_stash(sim, i, rival, true);
            }
        }
        Command::Stash => {
            kingdom::stash_food(sim, i);
        }
        Command::JoinKingdom(k) => {
            kingdom::join_kingdom(sim, i, *k);
        }
        Command::LeaveKingdom => {
            kingdom::leave_kingdom(sim, i);
        }
        Command::AcceptQuest(k) => {
            kingdom::accept_quest(sim, i, *k);
        }
        Command::JoinCampaign(id) => {
            kingdom::join_campaign(sim, i, *id);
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
        Command::Drink => {
            let water = nearest_thing(sim, i, sim.water_things.iter().copied()).is_some() || sim.solids.water.iter().any(|r| geom::ring_closest(sim.agents[i].body.p, r).1 <= def().reach_m);
            if water {
                sim.agents[i].vitals.drink();
            }
        }
        Command::Knock => {
            if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied().filter(|&k| sim.thing_defs[k].tips)) {
                tip(sim, i, k);
            }
        }
        Command::Threaten => {
            if !kingdom::trigger_defence(sim, i) {
                blow(sim, i, c);
            }
        }
        Command::Swipe | Command::Greet => blow(sim, i, c),
        Command::Vocal => {
            kingdom::call_kin(sim, i, None, true);
        }
        Command::Skip => {
            let at_den = kingdom::at_friendly_den(sim, i);
            if at_den {
                sim.agents[i].vitals.health = (sim.agents[i].vitals.health + 0.35).min(1.0);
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

/// the player's intent from the held controls: a jump pressed a moment before landing, or a moment
/// after leaving the ground, still counts
pub fn player_intent(sim: &mut Sim, i: usize) -> Intent {
    let c = &def().controls;
    let now = sim.now();
    let b = &mut sim.agents[i].body;
    if b.mode == Mode::Ground {
        sim.controls.ground_at = now;
    }
    let pressed = sim.controls.jump_at.is_some_and(|t| now - t <= c.buffer_s);
    if pressed && b.mode == Mode::Air && now - sim.controls.ground_at <= c.coyote_s && b.vz <= 0.0 {
        // coyote time: a jump just after walking off an edge
        b.mode = Mode::Ground;
    }
    let mounting = sim.controls.blocked_at.is_some_and(|t| now - t >= c.mount_s);
    let dir = assist(sim, i, sim.controls.dir);
    let it = Intent { dir, gait: sim.controls.gait, jump: pressed || mounting, drop: sim.controls.drop, enter: true };
    if pressed && sim.agents[i].body.mode == Mode::Ground {
        sim.controls.jump_at = None;
    }
    sim.controls.drop = false;
    it
}

/// what each of the player's action slots does where body i is now (GAM270): use (stash at seat
/// larder, eat, drink, or eat carried), knock, carry, kingdom (join kingdom / accept quest / join
/// active campaign), call (rally kin / alarm), swipe (rival/pet) or greet (kin/neighbor); each with a hint
pub fn actions(sim: &Sim, i: usize) -> Vec<(&'static str, Command, String)> {
    let mut v = vec![];
    let a = &sim.agents[i];
    let food = nearest_thing(sim, i, sim.food_things.iter().copied()).filter(|k| sim.things[*k].food > 0 && can_get(sim, i, *k));
    let drop = nearest_drop(sim, i);
    let at_den = kingdom::at_friendly_den(sim, i);
    let at_seat = a.kingdom.is_some_and(|k| kingdom::at_kingdom_seat(sim, i, k));
    let stash_seat = kingdom::seat_near(sim, i).filter(|&k| kingdom::can_stash_at(sim, i, k));
    let rival_stash = kingdom::rival_stash_near(sim, i);
    let stash = a.kingdom.and_then(|k| sim.kingdoms.get(k)).map_or(0, |s| s.stash);
    let can_eat = sim.now() >= a.next_eat;
    if a.cargo > 0 && stash_seat.is_some() {
        let sk = stash_seat.unwrap();
        let kname = kingdom::name_of(&sim.layer, sk);
        v.push(("use", Command::Stash, format!("stash food in {kname}'s larder")));
    } else if can_eat && food.is_some() {
        let k = food.unwrap();
        v.push(("use", Command::Eat, format!("eat from the {}", thing_label(&sim.things[k].kind))));
    } else if can_eat && drop.is_some() {
        v.push(("use", Command::Eat, "eat dropped food".into()));
    } else if can_eat && at_seat && stash > 0 {
        v.push(("use", Command::Eat, "eat from the kingdom larder".into()));
    } else if can_eat && rival_stash.is_some() {
        let rk = rival_stash.unwrap();
        v.push(("use", Command::Eat, format!("raid {}'s larder (eat)", kingdom::name_of(&sim.layer, rk))));
    } else if nearest_thing(sim, i, sim.water_things.iter().copied()).is_some() || sim.solids.water.iter().any(|r| geom::ring_closest(a.body.p, r).1 <= def().reach_m) {
        v.push(("use", Command::Drink, "drink".into()));
    } else if can_eat && a.cargo > 0 {
        v.push(("use", Command::Eat, "eat carried food".into()));
    }
    if let Some(k) = nearest_thing(sim, i, sim.food_things.iter().copied().filter(|&k| sim.thing_defs[k].tips))
        .filter(|k| sim.things[*k].food > 0 && !sim.things[*k].tipped && a.body.t.mass >= def().tip_kg)
    {
        v.push(("knock", Command::Knock, format!("knock the {} over", thing_label(&sim.things[k].kind))));
    }
    let most = def().cargo.get(&a.body.t.kind).copied().unwrap_or(def().cargo["default"]);
    if a.cargo < most {
        if let Some(k) = food {
            v.push(("carry", Command::Carry, format!("take a portion from the {}", thing_label(&sim.things[k].kind))));
        } else if drop.is_some() {
            v.push(("carry", Command::Carry, "pick up dropped food".into()));
        } else if let Some(rk) = rival_stash {
            v.push(("carry", Command::Carry, format!("raid {}'s larder", kingdom::name_of(&sim.layer, rk))));
        }
    }
    // naturalistic in-world kingdom interaction near rulers, wardens, or seats (join kingdom,
    // join active campaign, or accept a starter favor)
    if !a.body.t.person {
        let near_leader_k = sim
            .agents
            .iter()
            .enumerate()
            .filter(|&(j, o)| {
                j != i
                    && o.present
                    && !o.sheltered
                    && o.vitals.health > 0.0
                    && matches!(o.rank, kingdom::Rank::Ruler | kingdom::Rank::Warden)
                    && geom::dist(o.body.p, a.body.p) <= 10.0
            })
            .min_by(|(_, x), (_, y)| geom::dist(x.body.p, a.body.p).total_cmp(&geom::dist(y.body.p, a.body.p)))
            .and_then(|(_, o)| o.kingdom);
        let focus_k = kingdom::seat_near(sim, i).or(near_leader_k);
        if let Some(fk) = focus_k {
            let kname = kingdom::name_of(&sim.layer, fk);
            if kingdom::can_join(sim, i, fk) {
                v.push(("kingdom", Command::JoinKingdom(fk), format!("join {kname} as a member")));
            } else if let Some(c) = sim.campaigns.iter().find(|c| c.attacker == fk && kingdom::can_join_campaign(sim, i, c.id)) {
                v.push(("kingdom", Command::JoinCampaign(c.id), format!("join {kname}'s {}", c.kind.label())));
            } else if sim.active_quest.as_ref().is_none_or(|q| q.kingdom != fk) {
                if let Some(q) = kingdom::offered_for(sim, fk) {
                    v.push(("kingdom", Command::AcceptQuest(fk), format!("favor for {kname}: {}", q.description)));
                }
            }
        } else if let Some(c) = sim
            .campaigns
            .iter()
            .find(|c| kingdom::can_join_campaign(sim, i, c.id) && geom::dist(c.objective, a.body.p) <= 28.0)
        {
            let kname = kingdom::name_of(&sim.layer, c.attacker);
            v.push(("kingdom", Command::JoinCampaign(c.id), format!("join {kname}'s {}", c.kind.label())));
        }
    }
    if !a.body.t.person {
        let call_hint = if a.kingdom.is_some() { format!("rally kin / call ({})", a.body.t.kind.replace('_', " ")) } else { format!("call ({})", a.body.t.kind.replace('_', " ")) };
        v.push(("call", Command::Vocal, call_hint));
    }
    let bl = &def().blow;
    let defence_hint = if sim.now() >= a.next_defence {
        match a.body.t.defence.as_str() {
            "spray" => Some("spray musk"),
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
        .find(|(j, o)| *j != i && o.present && !o.sheltered && !o.body.t.person && geom::dist(o.body.p, a.body.p) <= bl.threaten_m + o.body.t.radius);
    if let Some((j, o)) = near_other {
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
        if same_kingdom {
            v.push(("greet", Command::Greet, format!("greet kin {who}")));
            if let Some(dh) = defence_hint {
                v.push(("swipe", Command::Threaten, dh.into()));
            }
        } else {
            let att = if o.role.is_empty() {
                format!(" [{}]", kingdom::attitude(sim, j, a.id).label())
            } else {
                String::new()
            };
            let hostile = o.mind.react.as_ref().is_some_and(|r| r.at == a.id && matches!(r.does.as_str(), "chase" | "stalk" | "warn"));
            if let Some(dh) = defence_hint.filter(|_| hostile || o.body.t.mass > a.body.t.mass) {
                v.push(("swipe", Command::Threaten, format!("{dh} at {who}{att}")));
            } else {
                v.push(("swipe", Command::Swipe, format!("swipe at {who}{att}")));
            }
            v.push(("greet", Command::Greet, format!("sniff and greet {who}{att}")));
        }
    } else if let Some(dh) = defence_hint {
        v.push(("swipe", Command::Threaten, dh.into()));
    }
    if !a.body.t.person && a.cargo > 0 && !at_den {
        let drop_hint = if near_other.is_some() { "offer / drop food" } else { "drop carried food" };
        v.push(("drop", Command::Drop, drop_hint.into()));
    }
    if !a.body.t.person && at_den {
        let rest_hint = if !a.body.t.active_at(sim.clock.sun()) {
            if a.body.t.is_diurnal() { "sleep till dawn" } else { "sleep till dusk" }
        } else {
            "rest in den"
        };
        v.push(("skip", Command::Skip, rest_hint.into()));
    }
    v
}

/// the heading bent toward a door or gate ahead (steering assist): the nearest within assist_m whose
/// bearing is within assist_deg of the heading
fn assist(sim: &Sim, i: usize, dir: Pt) -> Pt {
    let c = &def().controls;
    let b = &sim.agents[i].body;
    let l = geom::len(dir);
    if l == 0.0 || b.mode != Mode::Ground {
        return dir;
    }
    let max2 = c.assist_m * c.assist_m;
    let min2 = b.t.radius * b.t.radius;
    let dir_yaw = geom::yaw_of(dir);
    let max_ang = c.assist_deg.to_radians();
    let best = sim
        .assist_pts
        .iter()
        .filter_map(|&p| {
            let v = geom::sub(p, b.p);
            let d2 = v[0] * v[0] + v[1] * v[1];
            (d2 <= max2 && d2 > min2 && geom::angle_gap(geom::yaw_of(v), dir_yaw).abs() <= max_ang).then_some((d2, v))
        })
        .min_by(|x, y| x.0.total_cmp(&y.0));
    best.map_or(dir, |(_, v)| geom::mul(geom::norm(v), l))
}

/// what kind of place body i is at, for the player's readout: indoors, water, a roof, a climb, a
/// top (fence, wall, perch), the air, or the ground
pub fn place(sim: &Sim, i: usize) -> &'static str {
    let b = &sim.agents[i].body;
    if b.indoor.is_some() {
        return "indoors";
    }
    match b.mode {
        Mode::Swim => "water",
        Mode::Climb { .. } => "climbing",
        Mode::Air => "air",
        Mode::Recover { .. } => "down",
        Mode::Ground => match b.on.map(|k| sim.solids.get(k).owner) {
            Some(crate::body::solids::Owner::Building(_)) => "roof",
            Some(crate::body::solids::Owner::Tree(_)) => "tree",
            Some(_) => "top",
            None => "ground",
        },
    }
}

/// whether body `b` climbs vertical surfaces (bins, trunks, walls, pipes — not just low mesh)
fn is_climber(b: &crate::body::Body) -> bool {
    b.t.can_grip("trunk") || b.t.can_grip("rough") || b.t.can_grip("pipe")
}

/// whether body `b` standing at elevation `stand_z` can reach the usable height of thing `t`
/// (relative to standing elevation so sloped terrain works; tipped, tippable, diggable at base,
/// climbable by climbers, or directly within jump reach)
fn reaches_height(b: &crate::body::Body, stand_z: f64, t: &crate::world::ThingState, d: &ThingDef) -> bool {
    let rel_z = t.z - stand_z;
    if rel_z < -b.t.height.max(0.5) {
        return false;
    }
    let h = if t.tipped { d.radius * 2.0 } else { d.height };
    let can_tip = d.tips && !t.tipped && b.t.mass >= def().tip_kg && rel_z <= b.t.reach_top;
    let can_dig = d.dig && b.t.dig && rel_z <= b.t.reach_top;
    let can_climb = is_climber(b) && rel_z <= b.t.reach_top && h <= 2.0;
    can_tip || can_dig || can_climb || rel_z + h <= b.t.reach_top
}

/// whether body i can use thing k from where it is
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
    dx * dx + dy * dy <= lim * lim && reaches_height(b, b.z, t, d)
}

fn nearest_thing(sim: &Sim, i: usize, indices: impl Iterator<Item = usize>) -> Option<usize> {
    let p = sim.agents[i].body.p;
    indices
        .filter(|&k| reaches(sim, i, k))
        .min_by(|&a, &b| {
            let da = (p[0] - sim.things[a].p[0]).powi(2) + (p[1] - sim.things[a].p[1]).powi(2);
            let db = (p[0] - sim.things[b].p[0]).powi(2) + (p[1] - sim.things[b].p[1]).powi(2);
            da.total_cmp(&db)
        })
}

/// the lid strength this kind opens
fn opens(kind: &str) -> u8 {
    let o = &def().opens;
    o.get(kind).copied().unwrap_or(o["default"])
}

/// whether body i could get food out of thing k at all (lid it opens, or a bin it tips)
fn can_get(sim: &Sim, i: usize, k: usize) -> bool {
    let t = &sim.things[k];
    let d = sim.thing_defs[k];
    let b = &sim.agents[i].body;
    t.tipped || t.lid <= opens(&b.t.kind) || (d.tips && b.t.mass >= def().tip_kg)
}

fn nearest_drop(sim: &Sim, i: usize) -> Option<usize> {
    let b = &sim.agents[i].body;
    let lim = def().reach_m + b.t.radius;
    let lim2 = lim * lim;
    (0..sim.drops.len())
        .filter_map(|d| {
            let dx = b.p[0] - sim.drops[d].p[0];
            let dy = b.p[1] - sim.drops[d].p[1];
            let d2 = dx * dx + dy * dy;
            (d2 <= lim2).then_some((d, d2))
        })
        .min_by(|a, b_idx| a.1.total_cmp(&b_idx.1))
        .map(|(d, _)| d)
}

/// the best safe, reachable food target for body i: evaluates risk (remembered danger spots +
/// nearby threats), prefers home turf first, and expands across borders when local safe food is
/// scarce; falls back to the kingdom's seat cache when desperate or nothing wild is in reach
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
    let open_lim = a.body.t.smell;
    let wide_open_lim = open_lim * kd.cross_border_smell_mult;
    let closed_share = crate::senses::def().smell.indoor_share;
    let open_cap = opens(&a.body.t.kind);
    let can_tip_mass = a.body.t.mass >= def().tip_kg;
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
    for &k in &sim.food_things {
        let t = &sim.things[k];
        if t.food == 0 || t.indoor != a.body.indoor {
            continue;
        }
        let dx = p[0] - t.p[0];
        let dy = p[1] - t.p[1];
        let d2 = dx * dx + dy * dy;
        if d2 > wide_open_lim2 {
            continue;
        }
        let d = sim.thing_defs[k];
        if !(t.tipped || t.lid <= open_cap || (d.tips && can_tip_mass)) || !a.body.t.diet.iter().any(|x| *x == d.food) {
            continue;
        }
        let muffled = t.lid > 0 && !t.tipped;
        let dist = d2.sqrt();
        let local_lim = if muffled { open_lim * closed_share } else { open_lim };
        let wide = dist > local_lim;
        if wide && best_local.is_some() {
            continue;
        }
        let base_sc = dist + if wide { kd.rival_turf_penalty_m * 0.5 } else { 0.0 };
        let cur_best = if wide { &best_wide } else { &best_local };
        if cur_best.as_ref().is_some_and(|(bs, _)| base_sc >= *bs) {
            continue;
        }
        let stand_z = if t.indoor.is_some() { a.body.z } else { sim.solids.ground(t.p) };
        if reaches_height(&a.body, stand_z, t, d) && (t.indoor.is_some() || nav.as_deref_mut().is_none_or(|n| n.can_reach(&a.body, p, t.p))) {
            consider(&mut best_local, &mut best_wide, t.p, dist, muffled, Target::Thing(k));
        }
    }
    for (idx, dr) in sim.drops.iter().enumerate() {
        if a.body.t.diet.iter().any(|x| *x == dr.food) && (a.body.indoor.is_some() || nav.as_deref_mut().is_none_or(|n| n.can_reach(&a.body, p, dr.p))) {
            let dist = geom::dist(p, dr.p);
            consider(&mut best_local, &mut best_wide, dr.p, dist, false, Target::Drop(idx));
        }
    }
    if let Some((_, tgt)) = best_local {
        return Some(tgt);
    }
    // when local safe food is scarce: push across borders first if moderately hungry so scarcity
    // drives real border friction and allows seat larders to build up as emergency reserves;
    // draw from the seat cache when genuinely hungry (`desperate`) or when nothing lies in reach
    if !desperate {
        if let Some((_, tgt)) = best_wide {
            return Some(tgt);
        }
    }
    if let Some(k) = a.kingdom {
        if sim.kingdoms.get(k).is_some_and(|s| s.stash > 0)
            && sim.kingdom_seat(k).is_some_and(|seat| nav.as_deref_mut().is_none_or(|n| n.can_reach(&a.body, p, seat)))
        {
            return Some(Target::Stash);
        }
    }
    best_wide.map(|(_, tgt)| tgt)
}

/// the safest reachable water for body i: a water thing within physical reach height or the edge
/// of a pond or stream, scored with elementary risk assessment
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

/// tip thing k over (a loud knock; its lid no longer holds)
fn tip(sim: &mut Sim, i: usize, k: usize) -> bool {
    let d = sim.thing_defs[k];
    if !d.tips || sim.things[k].tipped || sim.agents[i].body.t.mass < def().tip_kg {
        return false;
    }
    sim.things[k].tipped = true;
    noise(sim, i, crate::senses::def().sound.knock, "bin_crash");
    let s = format!("{} the {} over", actor_verb(&sim.agents[i].name, "tip", "tips"), thing_label(&sim.things[k].kind));
    sim.note(s);
    true
}

/// body i gets at the food in thing k: within reach and off its cooldown, through the lid it opens
/// or by tipping the bin, rummaging or digging for it (each with its sound); a wild body leaves a
/// mess the household finds later
fn get_at(sim: &mut Sim, i: usize, k: usize, check_eat_cd: bool) -> bool {
    if !reaches(sim, i, k) || sim.things[k].food == 0 || (check_eat_cd && sim.now() < sim.agents[i].next_eat) {
        return false;
    }
    let kind = sim.agents[i].body.t.kind.clone();
    let t = &sim.things[k];
    let d = sim.thing_defs[k];
    let b = &sim.agents[i].body;
    let rel_z = t.z - b.z;
    let needs_tip = t.lid > opens(&kind) || (rel_z + d.height > b.t.reach_top && !is_climber(b) && !(d.dig && b.t.dig));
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
    }
    let wild = sim.agents[i].role.is_empty() && !sim.agents[i].body.t.person;
    if wild && sim.things[k].home.is_some() && !sim.things[k].mess {
        sim.things[k].mess = true;
        sim.mess_count += 1;
    }
    // a trap by the home's things holds a wild feeder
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

/// body i takes a portion from thing k into its cargo
pub fn carry_from_thing(sim: &mut Sim, i: usize, k: usize) -> bool {
    let a = &sim.agents[i];
    let most = def().cargo.get(&a.body.t.kind).copied().unwrap_or(def().cargo["default"]);
    if a.cargo >= most || !get_at(sim, i, k, false) {
        return false;
    }
    sim.things[k].food -= 1;
    sim.agents[i].cargo += 1;
    sim.agents[i].cargo_kcal = sim.thing_defs[k].kcal;
    true
}

/// body i picks up dropped food morsel d into its cargo
fn carry_from_drop(sim: &mut Sim, i: usize, d: usize) -> bool {
    let a = &sim.agents[i];
    let most = def().cargo.get(&a.body.t.kind).copied().unwrap_or(def().cargo["default"]);
    if a.cargo >= most || d >= sim.drops.len() {
        return false;
    }
    let dr = sim.drops.remove(d);
    sim.agents[i].cargo += 1;
    sim.agents[i].cargo_kcal = dr.kcal;
    true
}

/// body i eats dropped food morsel d
pub fn eat_drop(sim: &mut Sim, i: usize, d: usize) -> bool {
    if d >= sim.drops.len() || sim.now() < sim.agents[i].next_eat {
        return false;
    }
    if geom::dist(sim.agents[i].body.p, sim.drops[d].p) > def().reach_m + sim.agents[i].body.t.radius {
        return false;
    }
    let dr = sim.drops.remove(d);
    if let Some(giver) = dr.by.filter(|&id| id != sim.agents[i].id) {
        kingdom::adjust_trust(sim, i, giver, kingdom::def().gift_trust_gain);
        let gi = giver as usize;
        if sim.agents.get(gi).is_some_and(|g| g.kingdom.is_some() && g.kingdom == sim.agents[i].kingdom) {
            kingdom::award_prestige(sim, gi, 1);
        }
        if sim.player == Some(gi) {
            let eater = sim.agents[i].name.clone();
            let att = kingdom::attitude(sim, i, giver).label();
            sim.note(format!("{eater} eats the food you left [{att}]"));
        }
    }
    let next_eat = sim.now() + def().eat_cooldown_s;
    let a = &mut sim.agents[i];
    a.vitals.eat(&a.body.t, dr.kcal);
    a.next_eat = next_eat;
    if sim.watch && dr.by.is_none_or(|g| sim.player != Some(g as usize)) {
        let s = actor_verb(&sim.agents[i].name, "eat dropped food", "eats dropped food");
        sim.note(s);
    }
    true
}

/// body i eats a portion from thing k (see get_at)
pub fn eat(sim: &mut Sim, i: usize, k: usize) -> bool {
    if !get_at(sim, i, k, true) {
        return false;
    }
    let kcal = sim.thing_defs[k].kcal;
    sim.things[k].food -= 1;
    let next_eat = sim.now() + def().eat_cooldown_s;
    let a = &mut sim.agents[i];
    a.vitals.eat(&a.body.t, kcal);
    a.next_eat = next_eat;
    if sim.watch {
        let s = format!("{} from the {}", actor_verb(&sim.agents[i].name, "eat", "eats"), thing_label(&sim.things[k].kind));
        sim.note(s);
    }
    true
}

/// a household's person who comes within mess_m of a mess at one of its things finds it: the raid
/// counts against the home and the mess is cleared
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
        if sim.things[k].mess {
            sim.things[k].mess = false;
            sim.mess_count = sim.mess_count.saturating_sub(1);
        }
        let s = format!("{} finds a mess at {} {k}", sim.agents[i].name, sim.things[k].kind);
        sim.note(s);
        raid(sim, h);
    }
}

/// a home's things were raided: it counts the raid and takes the next steps of the ladder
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
            sim.note(format!("home {h} takes {} after {raids} raids", d.name));
        }
    }
}

/// food replenished gradually each day at the restock hour (keeping scarcity meaningful),
/// tipped bins stood up, and stale personal memories gently decayed
pub fn restock(sim: &mut Sim) {
    let day = sim.clock.day();
    if sim.last_restock_day == day || sim.clock.hour() < def().restock_hour {
        return;
    }
    sim.last_restock_day = day;
    let share = def().restock_share;
    let sparse_ground = sim.food_things.iter().filter(|&&idx| sim.things[idx].active && matches!(sim.things[idx].kind.as_str(), "shrub_forage" | "garden_bed")).count() > 16;
    let sparse_bins = sim.food_things.iter().filter(|&&idx| sim.things[idx].active && sim.things[idx].indoor.is_none() && sim.things[idx].kind == "home_bin").count() > 16;
    let sparse_bowls = sim.food_things.iter().filter(|&&idx| sim.things[idx].active && sim.things[idx].indoor.is_none() && sim.things[idx].kind == "pet_bowl").count() > 16;
    let ground_share = def().ground_forage_share;
    let bin_share = def().home_bin_share;
    for k in 0..sim.food_things.len() {
        let idx = sim.food_things[k];
        let max = sim.thing_defs[idx].portions;
        let t = &mut sim.things[idx];
        if !t.active || t.last_restock == day {
            continue;
        }
        t.last_restock = day;
        if max > 0 {
            if sparse_ground && matches!(t.kind.as_str(), "shrub_forage" | "garden_bed") {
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
    }
    kingdom::decay_memories(sim);
}

/// the player's blows and greetings on pets and wild animals around it: swipe, threaten, greet
fn blow(sim: &mut Sim, i: usize, c: &Command) {
    let bl = &def().blow;
    let me = sim.agents[i].body.clone();
    let my_kingdom = sim.agents[i].kingdom;
    let reach = if *c == Command::Swipe { bl.swipe_m } else { bl.threaten_m };
    if *c == Command::Threaten {
        let s = &crate::senses::def().sound;
        let db = s.vocal.get(&me.t.kind).copied().unwrap_or(s.vocal["default"]);
        noise(sim, i, db, "hiss");
    }
    let near: Vec<usize> = (0..sim.agents.len())
        .filter(|j| *j != i && sim.agents[*j].present && !sim.agents[*j].sheltered && !sim.agents[*j].body.t.person)
        .filter(|j| {
            let o = &sim.agents[*j].body;
            let to = geom::sub(o.p, me.p);
            geom::len(to) <= reach + o.t.radius && (*c != Command::Swipe || geom::angle_gap(geom::yaw_of(to), me.yaw).abs() <= bl.swipe_deg.to_radians())
        })
        .collect();
    for j in near {
        let same_kingdom = my_kingdom.is_some() && my_kingdom == sim.agents[j].kingdom;
        if *c == Command::Greet {
            if same_kingdom || sim.agents[j].role.is_empty() {
                kingdom::greet_kin(sim, i, j);
                sim.agents[j].mind.react = None;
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
        }
        let hit = match c {
            Command::Swipe => bl.swipe_nerve * kingdom::effective_mass(sim, i) / kingdom::effective_mass(sim, j).max(f64::EPSILON),
            Command::Threaten => bl.threaten_nerve,
            _ => -bl.threaten_nerve,
        };
        if *c == Command::Swipe {
            if same_kingdom {
                if let Some(k) = my_kingdom {
                    kingdom::exile_from(sim, i, k);
                }
            }
            kingdom::drop_food(sim, j, "knocked loose");
            let attacker_id = sim.agents[i].id;
            kingdom::adjust_trust(sim, j, attacker_id, -kingdom::def().grudge_trust_loss);
        }
        let o = &mut sim.agents[j];
        o.mind.nerve = (o.mind.nerve - hit).min(1.0);
        if o.mind.nerve < 0.0 {
            let is_pet = o.role == "dog" || o.role == "cat";
            kingdom::retreat_from(sim, j, i);
            if is_pet && sim.agents[i].kingdom.is_some() {
                kingdom::award_prestige(sim, i, 2);
            }
            let s = format!("{} {} off", actor_verb(&sim.agents[i].name, "send", "sends"), sim.agents[j].name);
            sim.note(s);
        } else if *c == Command::Greet {
            o.mind.react = None;
        } else if *c == Command::Swipe {
            let s = format!("{} at {} — it flinches back", actor_verb(&sim.agents[i].name, "swipe", "swipes"), sim.agents[j].name);
            sim.note(s);
        } else if *c == Command::Threaten {
            let s = format!("{} {}", actor_verb(&sim.agents[i].name, "threaten", "threatens"), sim.agents[j].name);
            sim.note(s);
        }
    }
}
