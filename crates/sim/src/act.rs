//! Actions on things and bodies: the player's commands (with a text form for logs and the agent
//! API), the controller (jump buffer and coyote time), eating from the game layer's things with
//! reach, lids and tipping, drinking, knocking, the player's blows on pets, daily restocking, and
//! households taking defences after raids. Values in `defs/sim/act.toml`.

use crate::body::nav::Walker;
use crate::body::{Gait, Intent, Mode};
use crate::geom::{self, Pt};
use crate::mind::Target;
use crate::senses::Senses;
use crate::world::{Noise, Sim};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub reach_m: f64,
    pub restock_hour: f64,
    pub opens: BTreeMap<String, u8>,
    pub tip_kg: f64,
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
    #[serde(default)]
    pub bed: bool,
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
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/act")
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
    /// skip ahead to when the player's kind is out
    Skip,
}

impl Command {
    pub fn text(&self) -> String {
        match self {
            Command::Steer { dir, gait } => format!("steer {} {} {}", dir[0], dir[1], gait.name()),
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
        Command::Drop => sim.controls.drop = true,
        Command::Eat => {
            if let Some(k) = nearest_thing(sim, i, |t| !t.food.is_empty()) {
                eat(sim, i, k);
            }
        }
        Command::Drink => {
            let water = nearest_thing(sim, i, |t| t.water).is_some() || sim.solids.water.iter().any(|r| geom::ring_closest(sim.agents[i].body.p, r).1 <= def().reach_m);
            if water {
                sim.agents[i].vitals.drink();
            }
        }
        Command::Knock => {
            if let Some(k) = nearest_thing(sim, i, |t| t.tips) {
                tip(sim, i, k);
            }
        }
        Command::Swipe | Command::Threaten | Command::Greet => blow(sim, i, c),
        Command::Vocal => {
            let s = &crate::senses::def().sound;
            let b = &sim.agents[i].body;
            let db = s.vocal.get(&b.t.kind).copied().unwrap_or(s.vocal["default"]);
            let n = Noise { p: b.p, indoor: b.indoor, db, t: now, by: sim.agents[i].id };
            sim.noises.push(n);
        }
        Command::Skip => {
            let day = crate::clock::Clock::day_secs();
            sim.skip(day, |s| s.player.is_some_and(|p| s.agents[p].body.t.active_at(s.clock.sun())));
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
    let it = Intent { dir: sim.controls.dir, gait: sim.controls.gait, jump: pressed, drop: sim.controls.drop };
    if pressed && b.mode == Mode::Ground {
        sim.controls.jump_at = None;
    }
    sim.controls.drop = false;
    it
}

/// whether body i can use thing k from where it is: within reach, and the top not above what it
/// gets onto
fn reaches(sim: &Sim, i: usize, k: usize) -> bool {
    let b = &sim.agents[i].body;
    let t = &sim.things[k];
    let d = &def().thing[&t.kind];
    geom::dist(b.p, t.p) <= def().reach_m + d.radius + b.t.radius && d.height + t.z <= b.t.reach_top
}

fn nearest_thing(sim: &Sim, i: usize, f: impl Fn(&ThingDef) -> bool) -> Option<usize> {
    (0..sim.things.len()).filter(|k| f(&def().thing[&sim.things[*k].kind]) && reaches(sim, i, *k)).min_by(|a, b| {
        let p = sim.agents[i].body.p;
        geom::dist(p, sim.things[*a].p).total_cmp(&geom::dist(p, sim.things[*b].p))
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
    let d = &def().thing[&t.kind];
    let b = &sim.agents[i].body;
    t.tipped || t.lid <= opens(&b.t.kind) || (d.tips && b.t.mass >= def().tip_kg)
}

/// the nearest thing body i smells with food it eats, can get into and its kingdom does not shun
pub fn find_food(sim: &Sim, i: usize) -> Option<usize> {
    let a = &sim.agents[i];
    let now = sim.now();
    let shunned = |k: usize| a.kingdom.and_then(|g| sim.shun[g].get(&k)).is_some_and(|u| *u > now);
    (0..sim.things.len())
        .filter(|k| {
            let t = &sim.things[*k];
            let d = &def().thing[&t.kind];
            t.food > 0
                && a.body.t.diet.iter().any(|x| *x == d.food)
                && d.height + t.z <= a.body.t.reach_top
                && Senses::smells(&a.body.t, a.body.p, t.p, t.lid > 0 && !t.tipped)
                && can_get(sim, i, *k)
                && !shunned(*k)
        })
        .min_by(|x, y| geom::dist(a.body.p, sim.things[*x].p).total_cmp(&geom::dist(a.body.p, sim.things[*y].p)))
}

/// the nearest water for body i: a water thing or the edge of a pond or stream
pub fn find_water(sim: &Sim, i: usize) -> Option<Target> {
    let p = sim.agents[i].body.p;
    let thing = (0..sim.things.len()).filter(|k| def().thing[&sim.things[*k].kind].water).map(|k| (geom::dist(p, sim.things[k].p), Target::Thing(k)));
    let edge = sim.solids.water.iter().map(|r| {
        let (q, d, _) = geom::ring_closest(p, r);
        (d, Target::Point(q))
    });
    thing.chain(edge).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
}

fn noise(sim: &mut Sim, i: usize, db: f64) {
    let b = &sim.agents[i].body;
    let n = Noise { p: b.p, indoor: b.indoor, db, t: sim.now(), by: sim.agents[i].id };
    sim.noises.push(n);
}

/// tip thing k over (a loud knock; its lid no longer holds)
fn tip(sim: &mut Sim, i: usize, k: usize) -> bool {
    let d = &def().thing[&sim.things[k].kind];
    if !d.tips || sim.things[k].tipped || sim.agents[i].body.t.mass < def().tip_kg {
        return false;
    }
    sim.things[k].tipped = true;
    noise(sim, i, crate::senses::def().sound.knock);
    let s = format!("{} tips {} {k}", sim.agents[i].name, sim.things[k].kind);
    sim.note(s);
    true
}

/// body i eats a portion from thing k: within reach, through the lid it opens or by tipping the bin
pub fn eat(sim: &mut Sim, i: usize, k: usize) -> bool {
    if !reaches(sim, i, k) || sim.things[k].food == 0 {
        return false;
    }
    let kind = sim.agents[i].body.t.kind.clone();
    let t = &sim.things[k];
    if !t.tipped && t.lid > opens(&kind) && !tip(sim, i, k) {
        return false;
    }
    if sim.things[k].lid > 0 && !sim.things[k].tipped {
        noise(sim, i, crate::senses::def().sound.lid);
    }
    let d = &def().thing[&sim.things[k].kind];
    sim.things[k].food -= 1;
    let t = sim.agents[i].body.t.clone();
    sim.agents[i].vitals.eat(&t, d.kcal);
    let s = format!("{} eats from {} {k}", sim.agents[i].name, sim.things[k].kind);
    sim.note(s);
    let wild = sim.agents[i].role.is_empty() && !t.person;
    if let (true, Some(h)) = (wild, sim.things[k].home) {
        raid(sim, h);
    }
    true
}

/// a home's things were raided: it counts the raid and takes the next steps of the ladder
fn raid(sim: &mut Sim, h: usize) {
    let Some(home) = sim.homes.get_mut(h) else { return };
    home.raids += 1;
    let raids = home.raids;
    for d in &def().defence {
        if raids >= d.after && !sim.homes[h].defences.contains(&d.name) {
            sim.homes[h].defences.push(d.name.clone());
            if let Some(l) = d.lid {
                for t in sim.things.iter_mut().filter(|t| t.home == Some(h) && t.lid > 0) {
                    t.lid = t.lid.max(l);
                }
            }
            sim.note(format!("home {h} takes {} after {raids} raids", d.name));
        }
    }
}

/// food put out again each day at the restock hour, and tipped bins stood up
pub fn restock(sim: &mut Sim) {
    let day = sim.clock.day();
    if sim.clock.hour() < def().restock_hour {
        return;
    }
    for t in &mut sim.things {
        if t.last_restock == day {
            continue;
        }
        t.last_restock = day;
        t.food = def().thing[&t.kind].portions;
        t.tipped = false;
    }
}

/// the player's blows on the pets around it: swipe, threaten, greet
fn blow(sim: &mut Sim, i: usize, c: &Command) {
    let bl = &def().blow;
    let me = sim.agents[i].body.clone();
    let reach = if *c == Command::Swipe { bl.swipe_m } else { bl.threaten_m };
    let near: Vec<usize> = (0..sim.agents.len())
        .filter(|j| *j != i && sim.agents[*j].present && !sim.agents[*j].role.is_empty())
        .filter(|j| {
            let o = &sim.agents[*j].body;
            let to = geom::sub(o.p, me.p);
            geom::len(to) <= reach + o.t.radius && (*c != Command::Swipe || geom::angle_gap(geom::yaw_of(to), me.yaw).abs() <= bl.swipe_deg.to_radians())
        })
        .collect();
    for j in near {
        let hit = match c {
            Command::Swipe => bl.swipe_nerve * me.t.mass / sim.agents[j].body.t.mass,
            Command::Threaten => bl.threaten_nerve,
            _ => -bl.threaten_nerve,
        };
        let o = &mut sim.agents[j];
        o.mind.nerve = (o.mind.nerve - hit).min(1.0);
        if o.mind.nerve < 0.0 {
            // it gives up and goes home
            let home = o.home.map(|h| sim.layer.homes[h].door).unwrap_or(o.base);
            o.mind.react = None;
            o.mind.act = None;
            o.mind.walker = Some(Walker::new(home, Gait::Run));
            o.mind.nerve = 1.0;
            let s = format!("{} sends {} off", sim.agents[i].name, sim.agents[j].name);
            sim.note(s);
        } else if *c == Command::Greet {
            o.mind.react = None;
        }
    }
}
