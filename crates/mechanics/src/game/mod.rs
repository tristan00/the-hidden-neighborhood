use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use crate::{ActionLog, Command, Play, Recorder, SimConfig};
use place::{PlaceSpec, PlanSpec};
use sim::map::{MapData, Vec2};
use sim::motion::Paths;
use sim::species::Species;

mod nav;
pub mod scenarios;

pub use nav::Nav;
pub use scenarios::{ScenarioInfo, SCENARIOS};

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
        let slug: String = self.place.to_arg().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        format!("{slug}_{}_{}", self.species.name(), self.seed)
    }

    pub fn level(&self) -> Result<(MapData, sim::humans::TownPlan), String> {
        self.level_with(&place::Pipeline::default())
    }

    pub fn level_with(&self, pipe: &place::Pipeline) -> Result<(MapData, sim::humans::TownPlan), String> {
        let mut plan = PlanSpec::life_at(self.species.active_hours().start_hour());
        plan.residents = self.residents;
        pipe.level(&self.place, self.size_m, self.seed, &plan).map(|(m, g)| (m, g.plan))
    }
}

pub struct Game {
    pub spec: GameSpec,
    pub(crate) rec: Recorder,
    pub paused: bool,
    queue: VecDeque<Command>,
    drive: nav::Drive,
    nav: Nav,
    paths: Option<Arc<Paths>>,
    saves: BTreeMap<String, Recorder>,
}

impl Game {
    pub fn start(spec: GameSpec) -> Result<Game, String> {
        Game::start_with(spec, &place::Pipeline::default())
    }

    pub fn start_with(spec: GameSpec, pipe: &place::Pipeline) -> Result<Game, String> {
        Self::start_at(spec, pipe, None)
    }

    pub fn start_at(spec: GameSpec, pipe: &place::Pipeline, hour: Option<u32>) -> Result<Game, String> {
        let mut plan = PlanSpec::life_at(hour.unwrap_or_else(|| spec.species.active_hours().start_hour()));
        plan.residents = spec.residents;
        let (map, g) = pipe.level(&spec.place, spec.size_m, spec.seed, &plan)?;
        let play = Play::new(SimConfig { seed: spec.seed, species: spec.species }, map, g.plan)?;
        Game::of(spec, play)
    }

    pub fn of(spec: GameSpec, play: Play) -> Result<Game, String> {
        let rec = Recorder::new(play).map_err(|e| e.to_string())?;
        Ok(Game { spec, rec, paused: false, queue: VecDeque::new(), drive: nav::Drive::Idle, nav: Nav::Idle, paths: None, saves: BTreeMap::new() })
    }

    pub fn play(&self) -> &Play {
        self.rec.sim()
    }

    pub fn play_mut(&mut self) -> &mut Play {
        self.rec.sim_mut_unlogged()
    }

    pub fn log(&self) -> &ActionLog {
        self.rec.log()
    }

    pub fn route(&self) -> Vec<Vec2> {
        self.drive.route()
    }

    pub fn nav(&self) -> Nav {
        self.nav
    }

    pub fn me(&self) -> Vec2 {
        let sh = &self.play().world().shared;
        sh.bodies[&sh.player].pos
    }

    pub fn frozen(&self) -> bool {
        self.paused || self.play().is_over()
    }

    pub fn act_cmd(&mut self, c: Command) -> Result<(), String> {
        if matches!(c, Command::Move { .. } | Command::Steer { .. }) {
            self.drive = nav::Drive::Idle;
            self.nav = Nav::Idle;
        }
        self.queue.push_back(c);
        Ok(())
    }

    pub fn tick(&mut self) -> Result<u64, String> {
        self.tick_with(&[])
    }

    pub fn tick_with(&mut self, typed: &[Command]) -> Result<u64, String> {
        if typed.iter().any(|c| matches!(c, Command::Move { .. } | Command::Steer { .. })) {
            self.drive = nav::Drive::Idle;
            self.nav = Nav::Idle;
        }
        let mut cmds: Vec<Command> = self.queue.drain(..).collect();
        cmds.extend_from_slice(typed);
        if let Some(m) = self.steer() {
            if !cmds.iter().any(|c| matches!(c, Command::Move { .. } | Command::Steer { .. })) {
                cmds.push(m);
            }
        }
        self.rec.step(&cmds).map_err(|e| e.to_string())
    }

    pub fn save_dir() -> PathBuf {
        area::data_dir().join("saves")
    }

    pub fn save(&mut self, name: &str) -> Result<Option<PathBuf>, String> {
        self.saves.insert(name.into(), self.rec.clone());
        let dir = Game::save_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let log_path = dir.join(format!("{name}.log"));
        std::fs::write(&log_path, self.rec.log().to_text()).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{name}.spec")), self.spec.to_text()).map_err(|e| e.to_string())?;
        Ok(Some(log_path))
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
                return Err(format!("save '{name}' no longer replays at tick {t}"));
            }
        }
        Ok(game)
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
