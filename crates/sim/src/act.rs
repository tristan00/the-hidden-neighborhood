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
            ["carry"] => Command::Carry,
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
        Command::Drop => sim.controls.drop = true,
        Command::Eat => {
            if let Some(k) = nearest_thing(sim, i, |t| !t.food.is_empty()) {
                eat(sim, i, k);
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
            let a = &sim.agents[i];
            let most = def().cargo.get(&a.body.t.kind).copied().unwrap_or(def().cargo["default"]);
            if a.cargo < most {
                if let Some(k) = nearest_thing(sim, i, |t| !t.food.is_empty()) {
                    if get_at(sim, i, k) {
                        sim.things[k].food -= 1;
                        sim.agents[i].cargo += 1;
                        sim.agents[i].cargo_kcal = def().thing[&sim.things[k].kind].kcal;
                    }
                }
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
            let cue = match b.t.kind.as_str() {
                "dog" => "bark",
                "cat" => "hiss",
                _ => "chatter",
            };
            let n = Noise { p: b.p, indoor: b.indoor, db, t: now, by: sim.agents[i].id, cue };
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
    let mounting = sim.controls.blocked_at.is_some_and(|t| now - t >= c.mount_s);
    let dir = assist(sim, i, sim.controls.dir);
    let it = Intent { dir, gait: sim.controls.gait, jump: pressed || mounting, drop: sim.controls.drop };
    if pressed && sim.agents[i].body.mode == Mode::Ground {
        sim.controls.jump_at = None;
    }
    sim.controls.drop = false;
    it
}

/// what each of the player's action slots does where body i is now (GAM270): use (eat, else drink),
/// knock, carry, call (its kind's voice), swipe (a pet near, else threaten); each with a hint
pub fn actions(sim: &Sim, i: usize) -> Vec<(&'static str, Command, String)> {
    let mut v = vec![];
    let a = &sim.agents[i];
    let food = nearest_thing(sim, i, |t| !t.food.is_empty()).filter(|k| sim.things[*k].food > 0 && can_get(sim, i, *k));
    if let Some(k) = food {
        v.push(("use", Command::Eat, format!("eat from the {}", sim.things[k].kind)));
    } else if nearest_thing(sim, i, |t| t.water).is_some() || sim.solids.water.iter().any(|r| geom::ring_closest(a.body.p, r).1 <= def().reach_m) {
        v.push(("use", Command::Drink, "drink".into()));
    } else if a.cargo > 0 {
        v.push(("use", Command::Eat, "eat what it carries".into()));
    }
    if let Some(k) = nearest_thing(sim, i, |t| t.tips).filter(|k| !sim.things[*k].tipped && a.body.t.mass >= def().tip_kg) {
        v.push(("knock", Command::Knock, format!("knock the {} over", sim.things[k].kind)));
    }
    let most = def().cargo.get(&a.body.t.kind).copied().unwrap_or(def().cargo["default"]);
    if let (Some(k), true) = (food, a.cargo < most) {
        v.push(("carry", Command::Carry, format!("take a portion from the {}", sim.things[k].kind)));
    }
    v.push(("call", Command::Vocal, format!("call ({})", a.body.t.kind)));
    let bl = &def().blow;
    let pet = sim.agents.iter().enumerate().any(|(j, o)| j != i && o.present && !o.role.is_empty() && geom::dist(o.body.p, a.body.p) <= bl.threaten_m + o.body.t.radius);
    if pet {
        v.push(("swipe", Command::Swipe, "swipe at the pet".into()));
        v.push(("greet", Command::Greet, "sniff and greet the pet".into()));
    } else {
        v.push(("swipe", Command::Threaten, "threaten".into()));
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
    let doors = sim.map.buildings.iter().flat_map(|x| x.doors.iter().map(|d| d.p));
    let gates = sim.map.barriers.iter().flat_map(|x| x.gates.iter().map(|g| geom::along(&x.line, (g.from + g.to) * 0.5).0));
    let best = doors.chain(gates).map(|p| (p, geom::sub(p, b.p))).filter(|(_, v)| geom::len(*v) <= c.assist_m && geom::len(*v) > b.t.radius && geom::angle_gap(geom::yaw_of(*v), geom::yaw_of(dir)).abs() <= c.assist_deg.to_radians()).min_by(|x, y| geom::len(x.1).total_cmp(&geom::len(y.1)));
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

fn noise(sim: &mut Sim, i: usize, db: f64, cue: &'static str) {
    let b = &sim.agents[i].body;
    let n = Noise { p: b.p, indoor: b.indoor, db, t: sim.now(), by: sim.agents[i].id, cue };
    sim.noises.push(n);
}

/// tip thing k over (a loud knock; its lid no longer holds)
fn tip(sim: &mut Sim, i: usize, k: usize) -> bool {
    let d = &def().thing[&sim.things[k].kind];
    if !d.tips || sim.things[k].tipped || sim.agents[i].body.t.mass < def().tip_kg {
        return false;
    }
    sim.things[k].tipped = true;
    noise(sim, i, crate::senses::def().sound.knock, "bin_crash");
    let s = format!("{} tips {} {k}", sim.agents[i].name, sim.things[k].kind);
    sim.note(s);
    true
}

/// body i gets at the food in thing k: within reach and off its cooldown, through the lid it opens
/// or by tipping the bin, rummaging or digging for it (each with its sound); a wild body leaves a
/// mess the household finds later
fn get_at(sim: &mut Sim, i: usize, k: usize) -> bool {
    if !reaches(sim, i, k) || sim.things[k].food == 0 || sim.now() < sim.agents[i].next_eat {
        return false;
    }
    let kind = sim.agents[i].body.t.kind.clone();
    let t = &sim.things[k];
    if !t.tipped && t.lid > opens(&kind) && !tip(sim, i, k) {
        return false;
    }
    let s = &crate::senses::def().sound;
    let d = &def().thing[&sim.things[k].kind];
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
    if wild && sim.things[k].home.is_some() {
        sim.things[k].mess = true;
    }
    // a trap by the home's things holds a wild feeder
    let trap = sim.things[k].home.filter(|_| wild).and_then(|h| def().defence.iter().filter(|d| sim.homes[h].defences.contains(&d.name)).find_map(|d| d.trap_s));
    if let Some(t) = trap {
        let now = sim.now();
        sim.agents[i].mind.defence_until = now + t;
        let s = format!("{} is caught in a trap at {} {k}", sim.agents[i].name, sim.things[k].kind);
        sim.note(s);
    }
    true
}

/// body i eats a portion from thing k (see get_at)
pub fn eat(sim: &mut Sim, i: usize, k: usize) -> bool {
    if !get_at(sim, i, k) {
        return false;
    }
    let d = &def().thing[&sim.things[k].kind];
    sim.things[k].food -= 1;
    let t = sim.agents[i].body.t.clone();
    sim.agents[i].vitals.eat(&t, d.kcal);
    sim.agents[i].next_eat = sim.now() + def().eat_cooldown_s;
    let s = format!("{} eats from {} {k}", sim.agents[i].name, sim.things[k].kind);
    sim.note(s);
    true
}

/// a household's person who comes within mess_m of a mess at one of its things finds it: the raid
/// counts against the home and the mess is cleared
pub fn find_mess(sim: &mut Sim, i: usize) {
    let a = &sim.agents[i];
    let (Some(h), true) = (a.home, a.body.t.person) else { return };
    let p = a.body.p;
    let found: Vec<usize> = (0..sim.things.len()).filter(|k| sim.things[*k].mess && sim.things[*k].home == Some(h) && geom::dist(sim.things[*k].p, p) <= def().mess_m).collect();
    for k in found {
        sim.things[k].mess = false;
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
            if let Some(l) = d.lid {
                for t in sim.things.iter_mut().filter(|t| t.home == Some(h) && t.lid > 0) {
                    t.lid = t.lid.max(l);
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
                for a in sim.agents.iter_mut().filter(|a| a.den.is_some_and(|k| on_share(sim.layer.dens[k].p))) {
                    a.den = None;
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
