use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use crate::ops::{Phase, Stage};
use crate::squad::{Task, TaskKind};
use crate::tuning::tuning;
use crate::{ActionLog, Command, Gait, Play, Recorder, SimConfig};
use place::{PlaceSpec, PlanSpec};
use sim::map::{MapData, Vec2};
use sim::motion::Paths;
use sim::species::Species;

mod nav;
mod stage;

pub use nav::Nav;

const REPLAY_REPORT: usize = 500;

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
        self.level_with(&place::Pipeline::default())
    }

    pub fn level_with(&self, pipe: &place::Pipeline) -> Result<(MapData, sim::humans::TownPlan), String> {
        let plan = self.plan_spec();
        let (map, g) = pipe.level(&self.place, self.size_m, self.seed, &plan)?;
        Ok((map, g.plan))
    }
}

pub struct Game {
    pub spec: GameSpec,
    pub paused: bool,
    rec: Recorder,
    queue: VecDeque<Command>,
    drive: nav::Drive,
    nav: Nav,
    saves: BTreeMap<String, Recorder>,
    staged: bool,
    paths: Option<Arc<Paths>>,
}

impl Game {
    pub fn start(spec: GameSpec) -> Result<Game, String> {
        Game::start_with(spec, &place::Pipeline::default())
    }

    pub fn start_with(spec: GameSpec, pipe: &place::Pipeline) -> Result<Game, String> {
        let (map, plan) = spec.level_with(pipe)?;
        let play = Play::new(SimConfig { seed: spec.seed, species: spec.species }, map, plan).map_err(|e| e.to_string())?;
        Game::of(spec, play)
    }

    pub fn of(spec: GameSpec, play: Play) -> Result<Game, String> {
        let mut rec = Recorder::new(play).map_err(|e| e.to_string())?;
        rec.set_plan_note(&spec.plan_spec().to_note());
        Ok(Game { spec, paused: false, rec, queue: VecDeque::new(), drive: nav::Drive::Idle, nav: Nav::Idle, saves: BTreeMap::new(), staged: false, paths: None })
    }

    pub fn reset(&mut self) -> Result<(), String> {
        *self = Game { paused: self.paused, ..Game::start(self.spec.clone())? };
        Ok(())
    }

    pub fn play(&self) -> &Play { self.rec.sim() }
    pub fn log(&self) -> &ActionLog { self.rec.log() }
    pub fn route(&self) -> Vec<Vec2> { self.drive.route() }
    pub fn nav(&self) -> Nav { self.nav }
    pub fn me(&self) -> Vec2 { let sh = &self.play().world().shared; sh.bodies[&sh.player].pos }
    pub fn is_active(&self) -> bool { let sh = &self.play().world().shared; sh.clock.is_active(sh.species.active_hours()) }
    pub fn frozen(&self) -> bool { self.paused || self.play().is_over() }

    pub fn in_shelter(&self) -> bool {
        let (p, me, mouth) = (self.play(), self.me(), tuning().nav.den_mouth_m);
        p.modules.dens.dens.iter().filter(|d| d.is_usable()).map(|d| d.mouth).chain(p.modules.squads.my_squad().map(|s| s.hq)).any(|at| at.dist(me) <= mouth)
    }

    pub fn act_cmd(&mut self, c: Command) -> Result<(), String> {
        if self.play().is_over() { return Err("your run is over".into()); }
        if c == Command::SkipToActive && self.is_active() {
            return Err("you can only sleep through the day once your active hours are over".into());
        }
        self.play().check(&c).map_err(|e| e.to_string())?;
        self.queue.push_back(c);
        Ok(())
    }

    pub fn house_label(&self, household: u32) -> String {
        let p = self.play();
        let Some(hh) = p.world().modules.humans.households.get(household as usize) else { return "a nearby house".into() };
        let street = p
            .map()
            .roads
            .iter()
            .filter_map(|w| w.name.as_deref().map(|n| (n, sim::map::dist_to_way(hh.door, w))))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, d)| *d < 40.0)
            .map(|(n, _)| n);
        street.map_or_else(|| "nearby house".into(), |s| format!("house on {s}"))
    }

    pub fn act(&mut self, words: &str) -> Result<(), String> {
        let w: Vec<&str> = words.split_whitespace().collect();
        let num = |s: &str| s.parse::<f32>().map_err(|_| format!("'{s}' is not a number"));
        let gait = |s: Option<&&str>| s.map_or(Ok(Gait::Walk), |g| Gait::parse(g).ok_or_else(|| format!("unknown gait '{g}'")));
        match w.as_slice() {
            ["stop"] => {
                if self.play().is_over() { return Err("your run is over".into()); }
                (self.drive, self.nav) = (nav::Drive::Idle, Nav::Idle);
                Ok(())
            }
            ["go", x, y, rest @ ..] => {
                if self.play().is_over() { return Err("your run is over".into()); }
                self.set_dir(Vec2::new(num(x)?, num(y)?), gait(rest.first())?);
                Ok(())
            }
            ["goto", x, y, rest @ ..] => {
                if self.play().is_over() { return Err("your run is over".into()); }
                let level = rest.get(1).map(|l| l.parse::<usize>().map_err(|_| format!("'{l}' is not a level"))).transpose()?;
                self.set_goto(Vec2::new(num(x)?, num(y)?), level, gait(rest.first())?)
            }
            ["rest"] => self.act_cmd(Command::SkipToActive),
            _ => {
                let c = Command::parse(&w).ok_or_else(|| format!("unknown action '{words}'"))?;
                self.act_cmd(c)
            }
        }
    }

    pub fn tick(&mut self) -> Result<u64, String> { self.tick_with(&[]) }

    pub fn tick_with(&mut self, typed: &[Command]) -> Result<u64, String> {
        let mut cmds: Vec<Command> = Vec::new();
        let slot = |c: &Command| match c { Command::Interact => 1, Command::Call { .. } => 2, c if c.is_action() => 3, _ => 0 };
        while let Some(c) = self.queue.front().copied() {
            if slot(&c) != 0 && cmds.iter().any(|d| slot(d) == slot(&c)) || cmds.contains(&c) { break; }
            self.queue.pop_front();
            if self.play().check(&c).is_ok() { cmds.push(c); }
        }
        let resting = cmds.contains(&Command::SkipToActive);
        let moved = typed.iter().any(|c| c.steers());
        if moved { (self.drive, self.nav) = (nav::Drive::Idle, Nav::Idle); }
        let steered = self.steer().filter(|_| !moved);
        for c in typed.iter().copied().chain(steered) {
            let same = cmds.iter().any(|d| std::mem::discriminant(d) == std::mem::discriminant(&c));
            if !same && !((resting || !self.is_active()) && c.steers()) { cmds.push(c); }
        }
        self.rec.step(&cmds).map_err(|e| e.to_string())
    }

    pub fn task_text(&self, t: &Task) -> String { self.kind_text(t.kind) }

    pub fn kind_text(&self, kind: TaskKind) -> String {
        let p = self.play();
        match kind {
            TaskKind::Forage { source } => format!("Forage: {}", p.modules.survival.food[source as usize].kind.name()),
            TaskKind::Observe { household } => format!("Watch {}", self.house_label(household)),
            TaskKind::Survey { household } => format!("Survey {}: {} rooms", self.house_label(household), tuning().indoors.survey_rooms),
            TaskKind::Larder { household } => format!("Raid kitchen at {}", self.house_label(household)),
            TaskKind::Sabotage { kind, household } => format!("{}: {}", kind.label(), self.house_label(household)),
            TaskKind::Gather { prop } => format!("Bedding: {}", format!("{:?}", p.map().props[prop as usize].kind).to_lowercase()),
            TaskKind::Watch { .. } => "Hold the lookout".into(),
            TaskKind::Claim { source } => format!("Claim: {}", p.modules.survival.food[source as usize].kind.name()),
            TaskKind::Envoy { squad } => format!("Gift to {}", p.modules.squads.squads[squad as usize].name),
            TaskKind::Recruit { who } => format!("Recruit {}", p.modules.crew.animal(who).map_or("the loner", |a| a.name.as_str())),
        }
    }

    pub fn objective(&self) -> (String, Option<Vec2>) {
        let p = self.play();
        let (m, sh, me) = (&p.modules, &p.world().shared, self.me());
        if !self.is_active() && !p.is_over() {
            let home = m.squads.my_squad().map(|s| s.hq).or_else(|| m.dens.dens.iter().find(|d| d.is_usable()).map(|d| d.mouth));
            return (format!("Shelter until {:02}:00", sh.species.active_hours().start_hour()), home);
        }
        let Some(squad) = m.squads.my_squad() else {
            if p.is_over() { return ("Over".into(), None); }
            if m.survival.hunger >= 0.45 {
                let food = m.survival.food.iter().filter(|f| f.stock > 0 && p.rules().can_eat(f.kind)).map(|f| f.pos).min_by(|a, b| a.dist(me).total_cmp(&b.dist(me)));
                return ("Forage for food".into(), food);
            }
            if m.survival.thirst >= 0.45 {
                let water = m.survival.water.iter().filter(|w| w.stock > 0).map(|w| w.pos).min_by(|a, b| a.dist(me).total_cmp(&b.dist(me)));
                return ("Find water".into(), water);
            }
            if !m.dens.dens.iter().any(|d| d.is_usable()) {
                return ("Find shelter (pause inside to claim)".into(), m.dens.nearest_shelter(p.map(), me, p.rules()));
            }
            let hq = m.squads.squads.iter().filter(|s| s.is_live() && s.species == sh.species as usize).map(|s| s.hq).min_by(|a, b| a.dist(me).total_cmp(&b.dist(me)));
            return ("Explore the neighborhood".into(), hq);
        };
        if let Some(op) = m.ops.of(sh.player) {
            let (name, part) = (&op.template().name, op.part(sh.player));
            return match (op.phase, part.map(|x| x.stage)) {
                (Phase::Planned, _) if op.leader == sh.player => (format!("{name}: assign roles"), Some(squad.hq)),
                (Phase::Planned, _) => (format!("{name}: wait at home"), Some(squad.hq)),
                (_, Some(Stage::Hauling)) => (format!("{name}: haul it home"), Some(squad.hq)),
                (_, Some(Stage::Heading)) => (format!("{name}: take your {} post", part.expect("part").role.word()), op.post_of(p.map(), sh.player)),
                (_, Some(_)) => (format!("{name}: hold your {} post", part.expect("part").role.word()), op.post_of(p.map(), sh.player)),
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
        area::data_dir().join("saves")
    }

    pub fn save(&mut self, name: &str) -> Result<Option<PathBuf>, String> {
        self.saves.insert(name.to_string(), self.rec.clone());
        if self.staged { return Ok(None); }
        let dir = Game::save_dir();
        let path = dir.join(format!("{name}.log"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, self.rec.log().to_text()).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{name}.spec")), self.spec.to_text()).map_err(|e| e.to_string())?;
        Ok(Some(path))
    }

    pub fn load(name: &str) -> Result<Game, String> {
        Game::load_with(name, &place::Pipeline::default())
    }

    pub fn load_with(name: &str, pipe: &place::Pipeline) -> Result<Game, String> {
        let dir = Game::save_dir();
        let read = |ext: &str| std::fs::read_to_string(dir.join(format!("{name}.{ext}"))).map_err(|e| format!("save '{name}': {e}"));
        let log = ActionLog::parse(&read("log")?).map_err(|e| e.to_string())?;
        let mut game = Game::start_with(GameSpec::parse(&read("spec")?)?, pipe)?;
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
        self.restore_with(name, &place::Pipeline::default())
    }

    pub fn restore_with(&mut self, name: &str, pipe: &place::Pipeline) -> Result<(), String> {
        match self.saves.get(name) {
            Some(rec) => self.rec = rec.clone(),
            None => {
                let saves = std::mem::take(&mut self.saves);
                *self = Game { saves, ..Game::load_with(name, pipe)? };
            }
        }
        self.queue.clear();
        (self.drive, self.nav) = (nav::Drive::Idle, Nav::Idle);
        Ok(())
    }
}
