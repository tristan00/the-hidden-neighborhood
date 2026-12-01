use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use crate::crew::dist;
use crate::ops::{Phase, Stage};
use crate::squad::{Task, TaskKind};
use crate::{ActionLog, Command, Gait, Play, Recorder, SimConfig};
use place::{PlaceSpec, PlanSpec};
use sim::map::{MapData, Vec2};
use sim::motion::Paths;
use sim::species::Species;

pub const ARRIVE_M: f32 = 0.8;
pub const DEN_MOUTH_M: f32 = 1.5;
const WAYPOINT_M: f32 = 0.6;
const DOOR_M: f32 = 0.25;
const HOP_M: f32 = 0.2;
const HOP_FROM_M: f32 = 1.0;
const HOP_EVERY: u64 = 12;
const STUCK_JUMP: u32 = 40;
const SIDESTEP_TICKS: u32 = 15;
const SIDESTEPS: [f32; 8] = [0.0, 0.0, 60.0, -60.0, 100.0, -100.0, 150.0, 0.0];
const STUCK_GIVE_UP: u32 = 240;
const REPLAN_TICKS: u64 = 400;
const GOAL_SNAP_M: f32 = 6.0;
const REPLAY_REPORT: usize = 500;
const PROGRESS_M: f32 = 0.15;

#[derive(Clone, Debug, PartialEq)]
pub struct GameSpec {
    pub place: PlaceSpec,
    pub size_m: f64,
    pub seed: u64,
    pub species: Species,
    pub residents: Option<usize>,
}

impl GameSpec {
    pub fn to_text(&self) -> String {
        let residents = self.residents.map_or("all".to_string(), |n| n.to_string());
        format!("place {}\nsize {}\nseed {}\nspecies {}\nresidents {residents}\n", self.place.to_arg(), self.size_m, self.seed, self.species.name())
    }

    pub fn parse(text: &str) -> Result<GameSpec, String> {
        let fields: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.trim().split_once(' ')).collect();
        let get = |k: &str| fields.get(k).copied().ok_or_else(|| format!("game spec: missing '{k}'"));
        let num = |k: &str| get(k).and_then(|v| v.parse::<f64>().map_err(|_| format!("game spec: bad {k}")));
        Ok(GameSpec {
            place: PlaceSpec::parse(get("place")?)?,
            size_m: num("size")?,
            seed: num("seed")? as u64,
            species: Species::parse(get("species")?).ok_or("game spec: unknown species")?,
            residents: get("residents")?.parse().ok(),
        })
    }

    pub fn slot(&self) -> String {
        format!("{}_{}_{}_{}", self.place.to_arg().replace([':', ',', '.'], "-"), self.size_m, self.species.name(), self.seed)
    }

    fn plan_spec(&self) -> PlanSpec {
        PlanSpec { residents: self.residents, ..PlanSpec::life_at(self.species.active_hours().start_hour()) }
    }

    pub fn level(&self) -> Result<(MapData, sim::humans::TownPlan), String> {
        let plan = self.plan_spec();
        let (mut map, g) = match &self.place {
            PlaceSpec::LatLon { lat, lon } => {
                let (mut map, area) = place::at(*lat, *lon, self.size_m, self.seed)?;
                let g = place::plan(&mut map, *lat, *lon, mapgen::surveyed_lots(&area), &plan, self.seed)?;
                (map, g)
            }
            preset => place::level(preset, self.seed, &plan)?,
        };
        map.build_index();
        Ok((map, g.plan))
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Drive {
    Idle,
    Dir { x: i16, y: i16, gait: Gait },
    Goto { to: Vec2, level: Option<usize>, gait: Gait, path: Vec<Way>, planned: u64, best: f32, stuck: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Way {
    at: Vec2,
    up: Option<f32>,
    fine: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Idle,
    Moving,
    Arrived,
    Blocked,
}

impl Nav {
    pub fn word(self) -> &'static str {
        match self {
            Nav::Idle => "idle",
            Nav::Moving => "moving",
            Nav::Arrived => "arrived",
            Nav::Blocked => "blocked",
        }
    }
}

pub struct Game {
    pub spec: GameSpec,
    pub paused: bool,
    rec: Recorder,
    queue: VecDeque<Command>,
    drive: Drive,
    nav: Nav,
    saves: BTreeMap<String, Recorder>,
    staged: bool,
    paths: Option<Arc<Paths>>,
}

fn house(map: &MapData, p: Vec2) -> Option<&sim::map::Interior> {
    map.interiors.iter().find(|it| sim::map::point_in_polygon(p, &map.buildings[it.building as usize].footprint))
}

fn plan(p: &Play, paths: &Paths, me: Vec2, to: Vec2, level: Option<usize>) -> Option<Vec<Way>> {
    let (map, w) = (p.map(), p.world());
    let outdoors = |b: Vec2| Some(paths.find(me, b, GOAL_SNAP_M)?.into_iter().map(|(at, over)| Way { at, up: over.map(|h| map.ground_height(at) + h), fine: false }).collect::<Vec<_>>());
    let here = p.modules.indoors.inside.map(|i| (i.building as usize, i.level as usize));
    let there = level.and_then(|l| house(map, to).map(|it| (it.building as usize, l)));
    let route = |b: usize, from: Option<(Vec2, usize)>, goal: Option<(Vec2, usize)>| {
        let d = w.shared.movers.drivers.get(&w.shared.player)?;
        Some(sim::motion::indoors::route(&w.shared.movers.world, d.traits(), b, from, goal)?.into_iter().map(|(at, z)| Way { at, up: Some(z), fine: true }).collect::<Vec<_>>())
    };
    match (here, there) {
        (Some((a, la)), Some((b, lb))) if a == b => route(a, Some((me, la)), Some((to, lb))).or_else(|| route(a, Some((me, la)), None)),
        (Some((a, la)), _) => route(a, Some((me, la)), None).or_else(|| outdoors(to)),
        (None, Some((b, lb))) => route(b, None, Some((to, lb))).and_then(|r| Some(outdoors(r[0].at)?.into_iter().chain(r).collect())),
        (None, None) => outdoors(to),
    }
}

fn left(me: Vec2, z: f32, path: &[Way]) -> f32 {
    path.first().map_or(0.0, |w| dist(me, w.at) + w.up.filter(|_| w.fine).map_or(0.0, |u| (u - z).abs()))
        + path.windows(2).map(|w| dist(w[0].at, w[1].at)).sum::<f32>()
}

fn axes(from: Vec2, to: Vec2) -> (i16, i16) {
    let d = dist(from, to).max(1e-3);
    (((to.x - from.x) / d * 1000.0) as i16, ((to.y - from.y) / d * 1000.0) as i16)
}

impl Game {
    pub fn start(spec: GameSpec) -> Result<Game, String> {
        let (map, plan) = spec.level()?;
        let play = Play::new(SimConfig { seed: spec.seed, species: spec.species }, map, plan).map_err(|e| e.to_string())?;
        Game::of(spec, play)
    }

    pub fn of(spec: GameSpec, play: Play) -> Result<Game, String> {
        let mut rec = Recorder::new(play).map_err(|e| e.to_string())?;
        rec.set_plan_note(&spec.plan_spec().to_note());
        Ok(Game { spec, paused: false, rec, queue: VecDeque::new(), drive: Drive::Idle, nav: Nav::Idle, saves: BTreeMap::new(), staged: false, paths: None })
    }

    pub fn reset(&mut self) -> Result<(), String> {
        *self = Game { paused: self.paused, ..Game::start(self.spec.clone())? };
        Ok(())
    }

    pub fn play(&self) -> &Play {
        self.rec.sim()
    }

    pub fn log(&self) -> &ActionLog {
        self.rec.log()
    }

    pub fn route(&self) -> Vec<Vec2> {
        match &self.drive {
            Drive::Goto { path, .. } => path.iter().map(|w| w.at).collect(),
            _ => Vec::new(),
        }
    }

    pub fn nav(&self) -> Nav {
        self.nav
    }

    pub fn me(&self) -> Vec2 {
        let sh = &self.play().world().shared;
        sh.bodies[&sh.player].pos
    }

    pub fn is_active(&self) -> bool {
        let sh = &self.play().world().shared;
        sh.clock.is_active(sh.species.active_hours())
    }

    pub fn in_shelter(&self) -> bool {
        let p = self.play();
        let dens = p.modules.dens.dens.iter().filter(|d| d.is_usable()).map(|d| d.mouth);
        dens.chain(p.modules.squads.my_squad().map(|s| s.hq)).any(|at| dist(at, self.me()) <= DEN_MOUTH_M)
    }

    pub fn frozen(&self) -> bool {
        self.paused || self.play().is_over()
    }

    pub fn act(&mut self, words: &str) -> Result<(), String> {
        if self.play().is_over() {
            return Err("your run is over".into());
        }
        let w: Vec<&str> = words.split_whitespace().collect();
        let num = |s: &str| s.parse::<f32>().map_err(|_| format!("'{s}' is not a number"));
        let gait = |s: Option<&&str>| s.map_or(Ok(Gait::Walk), |g| Gait::parse(g).ok_or_else(|| format!("unknown gait '{g}'")));
        match w.as_slice() {
            ["stop"] => (self.drive, self.nav) = (Drive::Idle, Nav::Idle),
            ["go", x, y, rest @ ..] => {
                let (x, y) = axes(Vec2::new(0.0, 0.0), Vec2::new(num(x)?, num(y)?));
                self.drive = Drive::Dir { x, y, gait: gait(rest.first())? };
            }
            ["goto", x, y, rest @ ..] => {
                let to = Vec2::new(num(x)?, num(y)?);
                let level = rest.get(1).map(|l| l.parse::<usize>().map_err(|_| format!("'{l}' is not a level"))).transpose()?;
                let indoors = level.is_some() && house(self.play().map(), to).is_some();
                let to = if indoors { to } else { self.paths().snap(to, GOAL_SNAP_M).ok_or_else(|| format!("there is no ground to stand on near ({:.0}, {:.0})", to.x, to.y))? };
                self.drive = Drive::Goto { to, level, gait: gait(rest.first())?, path: Vec::new(), planned: 0, best: f32::MAX, stuck: 0 };
                self.nav = Nav::Moving;
            }
            ["rest"] | ["skip"] if self.is_active() => return Err("you can only sleep through the day once your active hours are over".into()),
            ["rest"] => self.queue.push_back(Command::SkipToActive),
            _ => {
                let c = Command::parse(&w).ok_or_else(|| format!("unknown action '{words}'"))?;
                self.play().check(&c).map_err(|e| e.to_string())?;
                self.queue.push_back(c);
            }
        }
        Ok(())
    }

    fn paths(&mut self) -> Arc<Paths> {
        let sh = &self.rec.sim().world().shared;
        let d = &sh.movers.drivers[&sh.player];
        let made = || Arc::new(Paths::build(&sh.movers.world, d.traits(), &d.body.shape, &sh.movers.fixed));
        self.paths.get_or_insert_with(made).clone()
    }

    fn steer(&mut self) -> Option<Command> {
        let (me, tick) = (self.me(), self.play().tick());
        if matches!(self.drive, Drive::Goto { stuck, .. } if (stuck + 1) % (STUCK_JUMP * 2) == 0) {
            self.paths = None;
        }
        let paths = matches!(self.drive, Drive::Goto { .. }).then(|| self.paths());
        let Game { drive, rec, nav, queue, .. } = self;
        match drive {
            Drive::Idle => None,
            Drive::Dir { x, y, gait } => Some(Command::Move { x: *x, y: *y, gait: *gait }),
            Drive::Goto { to, level, gait, path, planned, best, stuck } => {
                let inside = rec.sim().modules.indoors.inside;
                if dist(me, *to) <= ARRIVE_M && level.is_none_or(|l| inside.is_some_and(|i| i.level as usize == l)) {
                    *nav = Nav::Arrived;
                    *drive = Drive::Idle;
                    return None;
                }
                *stuck += 1;
                if *stuck >= STUCK_GIVE_UP {
                    *nav = Nav::Blocked;
                    *drive = Drive::Idle;
                    return None;
                }
                if *stuck % STUCK_JUMP == 0 {
                    queue.push_back(Command::Jump);
                }
                let z = rec.sim().world().shared.bodies[&rec.sim().world().shared.player].z;
                let reached = |path: &[Way]| path.first().is_some_and(|w| dist(me, w.at) <= if w.fine { DOOR_M } else { WAYPOINT_M } && w.up.is_none_or(|up| !w.fine || (up - z).abs() <= 0.7));
                if path.is_empty() || tick >= *planned + REPLAN_TICKS || *stuck % (STUCK_JUMP * 2) == 0 || path.len() == 1 && reached(path) {
                    *planned = tick;
                    *path = plan(rec.sim(), &paths.expect("made for a goto"), me, *to, *level).filter(|p| !p.is_empty()).unwrap_or_else(|| vec![Way { at: *to, up: None, fine: false }]);
                    *best = left(me, z, path);
                }
                while path.len() > 1 && reached(path) {
                    path.remove(0);
                }
                if left(me, z, path) < *best - PROGRESS_M {
                    *best = left(me, z, path);
                    *stuck = 0;
                }
                if path[0].up.is_some_and(|up| up - z > HOP_M && dist(me, path[0].at) <= HOP_FROM_M) && tick % HOP_EVERY == 0 {
                    queue.push_back(Command::Jump);
                }
                let turn = if path[0].fine { 0.0 } else { SIDESTEPS[(*stuck / SIDESTEP_TICKS) as usize % SIDESTEPS.len()].to_radians() };
                let (x, y) = axes(me, path[0].at);
                let (x, y) = (x as f32 * turn.cos() - y as f32 * turn.sin(), x as f32 * turn.sin() + y as f32 * turn.cos());
                Some(Command::Move { x: x as i16, y: y as i16, gait: *gait })
            }
        }
    }

    pub fn tick(&mut self) -> Result<u64, String> {
        self.tick_with(&[])
    }

    pub fn tick_with(&mut self, typed: &[Command]) -> Result<u64, String> {
        let mut cmds: Vec<Command> = Vec::new();
        let slot = |c: &Command| match c {
            Command::Interact => 1,
            Command::Call { .. } => 2,
            c if c.is_action() => 3,
            _ => 0,
        };
        while let Some(c) = self.queue.front().copied() {
            if slot(&c) != 0 && cmds.iter().any(|d| slot(d) == slot(&c)) || cmds.contains(&c) {
                break;
            }
            self.queue.pop_front();
            if self.play().check(&c).is_ok() {
                cmds.push(c);
            }
        }
        let resting = cmds.contains(&Command::SkipToActive);
        let moved = typed.iter().any(|c| c.steers());
        if moved {
            self.drive = Drive::Idle;
            self.nav = Nav::Idle;
        }
        let steered = self.steer().filter(|_| !moved);
        for c in typed.iter().copied().chain(steered) {
            let same = cmds.iter().any(|d| std::mem::discriminant(d) == std::mem::discriminant(&c));
            if !same && !((resting || !self.is_active()) && c.steers()) {
                cmds.push(c);
            }
        }
        self.rec.step(&cmds).map_err(|e| e.to_string())
    }

    pub fn task_text(&self, t: &Task) -> String {
        self.kind_text(t.kind)
    }

    pub fn kind_text(&self, kind: TaskKind) -> String {
        let p = self.play();
        match kind {
            TaskKind::Forage { source } => format!("Forage: {}", p.modules.survival.food[source as usize].kind.name()),
            TaskKind::Observe { household } => format!("Watch house {household}"),
            TaskKind::Survey { household } => format!("Survey house {household}: {} rooms", crate::indoors::SURVEY_ROOMS),
            TaskKind::Larder { household } => format!("Raid the kitchen of house {household}"),
            TaskKind::Sabotage { kind, household } => format!("{}: house {household}", kind.label()),
            TaskKind::Gather { prop } => format!("Bedding: {}", format!("{:?}", p.map().props[prop as usize].kind).to_lowercase()),
            TaskKind::Watch { .. } => "Hold the lookout".into(),
            TaskKind::Claim { source } => format!("Claim: {}", p.modules.survival.food[source as usize].kind.name()),
            TaskKind::Envoy { squad } => format!("Gift to {}", p.modules.squads.squads[squad as usize].name),
            TaskKind::Recruit { who } => format!("Recruit {}", p.modules.crew.animal(who).map_or("the loner", |a| a.name.as_str())),
        }
    }

    pub fn objective(&self) -> (String, Option<Vec2>) {
        let p = self.play();
        let (m, sh) = (&p.modules, &p.world().shared);
        if !self.is_active() && !p.is_over() {
            let home = m.squads.my_squad().map(|s| s.hq);
            return (format!("Shelter until {:02}:00", sh.species.active_hours().start_hour()), home);
        }
        let Some(squad) = m.squads.my_squad() else {
            let text = if p.is_over() {
                "Over"
            } else if m.survival.hunger >= 0.5 || m.survival.thirst >= 0.5 {
                "Find food and water"
            } else if !m.dens.dens.iter().any(|d| d.is_usable()) {
                "Find shelter"
            } else {
                "Explore"
            };
            return (text.into(), None);
        };
        if let Some(op) = m.ops.of(sh.player) {
            let name = &op.template().name;
            let part = op.part(sh.player);
            return match (op.phase, part.map(|x| x.stage)) {
                (Phase::Planned, _) if op.leader == sh.player => (format!("{name}: assign roles"), Some(squad.hq)),
                (Phase::Planned, _) => (format!("{name}: wait at home"), Some(squad.hq)),
                (_, Some(Stage::Hauling)) => (format!("{name}: haul it home"), Some(squad.hq)),
                (_, Some(Stage::Heading)) => (format!("{name}: take your {} post", part.expect("has a part").role.word()), op.post_of(p.map(), sh.player)),
                (_, Some(_)) => (format!("{name}: hold your {} post", part.expect("has a part").role.word()), op.post_of(p.map(), sh.player)),
                (_, None) => (format!("{name}: oversee"), Some(op.target)),
            };
        }
        match m.squads.my_task() {
            Some(t) if t.progress > 0 && m.squads.me.cargo.is_some() => (format!("{}: hand it in", self.task_text(t)), Some(squad.hq)),
            Some(t) => (self.task_text(t), Some(t.place)),
            None if m.squads.me.cargo.is_some() => ("Hand in at home".into(), Some(squad.hq)),
            None => ("Take a task at home".into(), Some(squad.hq)),
        }
    }

    pub fn save_dir() -> PathBuf {
        area_describer::data_dir().join("saves")
    }

    pub fn save(&mut self, name: &str) -> Result<Option<PathBuf>, String> {
        self.saves.insert(name.to_string(), self.rec.clone());
        if self.staged {
            return Ok(None);
        }
        let dir = Game::save_dir();
        let path = dir.join(format!("{name}.log"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, self.rec.log().to_text()).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{name}.spec")), self.spec.to_text()).map_err(|e| e.to_string())?;
        Ok(Some(path))
    }

    pub fn stage(&mut self, words: &str) -> Result<(), String> {
        use crate::profile::{Attr, Cargo, Domain, Skill};
        let w: Vec<&str> = words.split_whitespace().collect();
        let f = |s: &str| s.parse::<f32>().map_err(|_| format!("'{s}' is not a number"));
        let n = |s: &str| s.parse::<u32>().map_err(|_| format!("'{s}' is not a whole number"));
        let p = self.rec.sim_mut_unlogged();
        let player = p.world().shared.player;
        let squad = |p: &Play, s: &str| n(s).and_then(|i| p.modules.squads.squad(i).map(|s| s.id).ok_or_else(|| format!("there is no squad {i}")));
        match w.as_slice() {
            ["teleport", x, y] => {
                let at = Vec2::new(f(x)?, f(y)?);
                let sh = &mut p.world_mut_unlogged().shared;
                let at = sh.movers.place(player, at)?;
                sh.bodies.get_mut(&player).expect("the player has a body").pos = at;
            }
            ["cred", v] => p.modules.squads.me.cred = f(v)?,
            ["xp", d, v] => p.modules.squads.me.xp[Domain::parse(d).ok_or("unknown domain")? as usize] = f(v)?,
            ["skill", k, v] => p.modules.squads.me.skills[Skill::parse(k).ok_or("unknown skill")? as usize] = f(v)?,
            ["attr", k, v] => p.modules.squads.me.attrs[Attr::parse(k).ok_or("unknown attribute")? as usize] = f(v)?,
            ["notoriety", v] => p.modules.squads.me.notoriety = f(v)?,
            ["cargo", k, v] => p.modules.squads.me.cargo = Some((Cargo::parse(k).ok_or("unknown cargo")?, f(v)?)),
            ["need", "hunger", v] => p.modules.survival.hunger = f(v)?,
            ["need", "thirst", v] => p.modules.survival.thirst = f(v)?,
            ["need", "health", v] => p.modules.survival.health = f(v)?,
            ["enlist", s] => {
                let id = squad(p, s)?;
                let sq = &mut p.modules.squads;
                sq.mine = Some(id);
                sq.squads[id as usize].members.push(player);
            }
            ["relation", a, b, v] => {
                let (a, b, v) = (squad(p, a)?, squad(p, b)?, f(v)?);
                p.modules.squads.relations.insert((a.min(b), a.max(b)), v);
            }
            ["ally", a, b] => {
                let (a, b) = (squad(p, a)?, squad(p, b)?);
                p.modules.squads.allies.push((a.min(b), a.max(b)));
            }
            ["stash", s, kg] => {
                let (id, kg) = (squad(p, s)?, f(kg)?);
                p.modules.squads.squads[id as usize].food_kg = kg;
            }
            ["map", s, h] => {
                let (id, h) = (squad(p, s)?, n(h)?);
                p.modules.squads.squads[id as usize].mapped.push(h);
            }
            ["scout", s, h] => {
                let (id, h) = (squad(p, s)?, n(h)?);
                p.modules.squads.squads[id as usize].scouted.push(h);
            }
            ["awareness", x, y, v] => p.modules.awareness.raise(Vec2::new(f(x)?, f(y)?), f(v)?),
            ["health", who, v] => p.modules.crew.animal_mut(crate::EntityId(n(who)?)).ok_or("no such animal")?.health = f(v)?,
            ["animal_cred", who, v] => p.modules.crew.animal_mut(crate::EntityId(n(who)?)).ok_or("no such animal")?.profile.cred = f(v)?,
            ["evict", h] => p.evict(n(h)? as usize)?,
            ["skip", hours] => p.skip_hours(f(hours)?),
            _ => return Err(format!("unknown staging '{words}'")),
        }
        self.staged = true;
        Ok(())
    }

    pub fn load(name: &str) -> Result<Game, String> {
        let dir = Game::save_dir();
        let read = |ext: &str| std::fs::read_to_string(dir.join(format!("{name}.{ext}"))).map_err(|e| format!("save '{name}': {e}"));
        let log = ActionLog::parse(&read("log")?).map_err(|e| e.to_string())?;
        let mut game = Game::start(GameSpec::parse(&read("spec")?)?)?;
        let mut next = 0;
        for (t, hash) in log.hashes.iter().enumerate() {
            if t % REPLAY_REPORT == 0 {
                sim::progress::at(sim::progress::Phase::Replay, t as f32 / log.hashes.len() as f32);
            }
            let end = next + log.commands[next..].iter().take_while(|(at, _)| *at == t as u64).count();
            let cmds: Vec<Command> = log.commands[next..end].iter().map(|(_, c)| *c).collect();
            next = end;
            if game.rec.step(&cmds).map_err(|e| e.to_string())? != *hash {
                return Err(format!("save '{name}' no longer replays: state differs at tick {t}"));
            }
        }
        Ok(game)
    }

    pub fn restore(&mut self, name: &str) -> Result<(), String> {
        match self.saves.get(name) {
            Some(rec) => self.rec = rec.clone(),
            None => {
                let saves = std::mem::take(&mut self.saves);
                *self = Game { saves, ..Game::load(name)? };
            }
        }
        self.queue.clear();
        self.drive = Drive::Idle;
        self.nav = Nav::Idle;
        Ok(())
    }
}
