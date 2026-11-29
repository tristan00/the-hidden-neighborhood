

use std::fmt;

use crate::command::Command;
use crate::core::SimError;
use sim::species::Species;
use crate::Play;

pub const LOG_VERSION: u32 = 3;
const MAGIC: &str = "urban-life-log";

#[derive(Clone, Debug, PartialEq)]
pub struct ActionLog {
    pub seed: u64,
    pub species: Species,
    pub map_hash: u64,
    pub plan_hash: u64,
    pub plan_note: String,
    pub commands: Vec<(u64, Command)>,
    pub hashes: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LogError {
    Parse { line: usize, msg: String },
    Invalid(String),
}

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LogError::Parse { line, msg } => write!(f, "log line {line}: {msg}"),
            LogError::Invalid(m) => write!(f, "invalid log: {m}"),
        }
    }
}
impl std::error::Error for LogError {}

impl ActionLog {
    pub fn ticks(&self) -> u64 {
        self.hashes.len() as u64
    }

    pub fn check(&self) -> Result<(), LogError> {
        let mut prev = 0;
        for (t, c) in &self.commands {
            if *t < prev {
                return Err(LogError::Invalid(format!("command ticks go backwards at tick {t}")));
            }
            if *t >= self.ticks() {
                return Err(LogError::Invalid(format!(
                    "command at tick {t} but log has only {} ticks",
                    self.ticks()
                )));
            }
            c.validate().map_err(|e| LogError::Invalid(e.to_string()))?;
            prev = *t;
        }
        Ok(())
    }

    pub fn to_text(&self) -> String {
        let mut s = format!(
            "{MAGIC} {LOG_VERSION}\nseed {}\nspecies {}\nmap_hash {:016x}\nplan_hash {:016x}\nplan {}\nticks {}\n",
            self.seed,
            self.species.name(),
            self.map_hash,
            self.plan_hash,
            if self.plan_note.is_empty() { "-" } else { self.plan_note.as_str() },
            self.hashes.len()
        );
        for (t, c) in &self.commands {
            s.push_str(&format!("c {t} {}\n", c.words()));
        }
        for h in &self.hashes {
            s.push_str(&format!("h {h:016x}\n"));
        }
        s
    }

    pub fn parse(text: &str) -> Result<ActionLog, LogError> {
        let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim())).filter(|(_, l)| !l.is_empty());
        let err = |line: usize, msg: &str| LogError::Parse { line, msg: msg.to_string() };

        let (ln, first) = lines.next().ok_or_else(|| err(1, "empty log"))?;
        if first != format!("{MAGIC} {LOG_VERSION}") {
            return Err(err(ln, &format!("expected header '{MAGIC} {LOG_VERSION}'")));
        }
        let mut header = |key: &str| -> Result<(usize, String), LogError> {
            let (ln, l) = lines.next().ok_or_else(|| err(0, &format!("missing '{key}' line")))?;
            match l.split_once(' ') {
                Some((k, v)) if k == key => Ok((ln, v.trim().to_string())),
                _ => Err(err(ln, &format!("expected '{key} <value>'"))),
            }
        };
        let (ln, v) = header("seed")?;
        let seed = v.parse::<u64>().map_err(|_| err(ln, "bad seed"))?;
        let (ln, v) = header("species")?;
        let species = Species::parse(&v).ok_or_else(|| err(ln, "unknown species"))?;
        let (ln, v) = header("map_hash")?;
        let map_hash = u64::from_str_radix(&v, 16).map_err(|_| err(ln, "bad map_hash"))?;
        let (ln, v) = header("plan_hash")?;
        let plan_hash = u64::from_str_radix(&v, 16).map_err(|_| err(ln, "bad plan_hash"))?;
        let (_, v) = header("plan")?;
        let plan_note = if v == "-" { String::new() } else { v };
        let (ln, v) = header("ticks")?;
        let ticks = v.parse::<usize>().map_err(|_| err(ln, "bad tick count"))?;

        let mut commands = Vec::new();
        let mut hashes = Vec::new();
        for (ln, l) in lines {
            let parts: Vec<&str> = l.split_whitespace().collect();
            match parts.as_slice() {
                ["c", t, words @ ..] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    commands.push((t, Command::parse(words).ok_or_else(|| err(ln, "unrecognised command"))?));
                }
                ["h", h] => hashes.push(u64::from_str_radix(h, 16).map_err(|_| err(ln, "bad hash"))?),
                _ => return Err(err(ln, "unrecognised line")),
            }
        }
        if hashes.len() != ticks {
            return Err(LogError::Invalid(format!(
                "header says {ticks} ticks but {} hashes present",
                hashes.len()
            )));
        }
        let log = ActionLog { seed, species, map_hash, plan_hash, plan_note, commands, hashes };
        log.check()?;
        Ok(log)
    }
}

#[derive(Clone)]
pub struct Recorder {
    sim: Play,
    log: ActionLog,
}

impl Recorder {
    pub fn new(sim: Play) -> Result<Recorder, SimError> {
        let species = sim.world().shared.species;
        if sim.tick() != 0 {
            return Err(SimError::InvalidCommand("recording must start at tick 0".into()));
        }
        let log = ActionLog {
            seed: sim.seed(),
            species,
            map_hash: sim.map_hash(),
            plan_hash: sim.plan_hash(),
            plan_note: String::new(),
            commands: Vec::new(),
            hashes: Vec::new(),
        };
        Ok(Recorder { sim, log })
    }

    pub fn sim(&self) -> &Play {
        &self.sim
    }

    pub fn sim_mut_unlogged(&mut self) -> &mut Play {
        &mut self.sim
    }

    pub fn step(&mut self, commands: &[Command]) -> Result<u64, SimError> {
        let tick = self.sim.tick();
        let h = self.sim.step(commands)?;
        self.log.commands.extend(commands.iter().map(|c| (tick, *c)));
        self.log.hashes.push(h);
        Ok(h)
    }

    pub fn log(&self) -> &ActionLog {
        &self.log
    }

    pub fn set_plan_note(&mut self, note: &str) {
        self.log.plan_note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    }

    pub fn finish(self) -> (Play, ActionLog) {
        (self.sim, self.log)
    }
}
