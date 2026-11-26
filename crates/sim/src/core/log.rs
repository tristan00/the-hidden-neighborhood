//! Action log: seed, species, map hash, the people's plan (its hash, and a note saying how to make it again),
//! every command with its tick, and the state hash after every tick. Plain text so it diffs and survives version
//! changes.
//!
//! ```text
//! urban-life-log 2
//! seed 42
//! species raccoon
//! map_hash 0123456789abcdef
//! plan_hash 0123456789abcdef
//! plan when=2026-05-16T14:00 residents=all stage=life
//! ticks 3
//! c 0 move 1000 0 run
//! c 2 skip
//! c 3 use
//! h 00000000deadbeef      (one per tick, `ticks` lines)
//! ```
//! File IO is the caller's job (sim does none): use `to_text` / `parse`.

use std::fmt;

use crate::core::command::{Command, Gait};
use crate::core::SimError;
use crate::species::Species;
use crate::step::Sim;

pub const LOG_VERSION: u32 = 2;
const MAGIC: &str = "urban-life-log";

#[derive(Clone, Debug, PartialEq)]
pub struct ActionLog {
    pub seed: u64,
    pub species: Species,
    pub map_hash: u64,
    /// The people's plan the sim was built with, and how to make it again (the caller's words: the sim only
    /// carries it; `replay` reads it to regenerate the plan).
    pub plan_hash: u64,
    pub plan_note: String,
    /// `(tick, command)` in the order applied; ticks are non-decreasing.
    pub commands: Vec<(u64, Command)>,
    /// `hashes[i]` is the state hash after stepping tick `i`.
    pub hashes: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LogError {
    /// Malformed text: 1-based line number and what is wrong.
    Parse { line: usize, msg: String },
    /// Structurally valid text with inconsistent content.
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

    /// Check internal consistency: command ticks non-decreasing and within `ticks`.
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
            match c {
                Command::Move { x, y, gait } => {
                    s.push_str(&format!("c {t} move {x} {y} {}\n", gait.as_str()))
                }
                Command::SkipToActive => s.push_str(&format!("c {t} skip\n")),
                Command::Jump => s.push_str(&format!("c {t} jump\n")),
                Command::Eat { thing } => s.push_str(&format!("c {t} eat {thing}\n")),
                Command::StopEating => s.push_str(&format!("c {t} stop_eating\n")),
                Command::Job { thing, kind } => s.push_str(&format!("c {t} job {} {thing}\n", kind.word())),
                Command::Knock { thing } => s.push_str(&format!("c {t} knock {thing}\n")),
                Command::Chatter => s.push_str(&format!("c {t} chatter\n")),
                Command::Interact => s.push_str(&format!("c {t} use\n")),
                Command::Share => s.push_str(&format!("c {t} share\n")),
                Command::Promise => s.push_str(&format!("c {t} promise\n")),
                Command::AssignRole { who, role } => {
                    s.push_str(&format!("c {t} role {} {}
", who.0, role.map_or("-", |r| r.word())))
                }
                Command::Pitch { template, target_x_dm, target_y_dm, escape_x_dm, escape_y_dm, signal } => s.push_str(&format!(
                    "c {t} pitch {template} {target_x_dm} {target_y_dm} {escape_x_dm} {escape_y_dm} {}
",
                    signal.word()
                )),
                Command::SplitLoot { mode } => s.push_str(&format!("c {t} split {}
", mode.word())),
                Command::Sabotage { kind, household } => s.push_str(&format!("c {t} sabotage {} {household}
", kind.word())),
                Command::Takeover => s.push_str(&format!("c {t} takeover
")),
                Command::Call { kind, who, x_dm, y_dm, relay } => {
                    let who = who.map_or("-".to_string(), |w| w.0.to_string());
                    s.push_str(&format!("c {t} call {} {who} {x_dm} {y_dm} {}\n", kind.word(), *relay as u8))
                }
            }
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
                ["c", t, "move", x, y, g] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    let x = x.parse::<i16>().map_err(|_| err(ln, "bad x"))?;
                    let y = y.parse::<i16>().map_err(|_| err(ln, "bad y"))?;
                    let gait = Gait::parse(g).ok_or_else(|| err(ln, "bad gait"))?;
                    commands.push((t, Command::Move { x, y, gait }));
                }
                ["c", t, "skip"] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    commands.push((t, Command::SkipToActive));
                }
                ["c", t, word @ ("jump" | "stop_eating" | "chatter")] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    commands.push((t, match *word {
                        "jump" => Command::Jump,
                        "stop_eating" => Command::StopEating,
                        _ => Command::Chatter,
                    }));
                }
                ["c", t, "job", kind, thing] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    let thing = thing.parse::<u32>().map_err(|_| err(ln, "bad thing"))?;
                    let kind = crate::humans::JobKind::parse(kind).ok_or_else(|| err(ln, "bad job"))?;
                    commands.push((t, Command::Job { thing, kind }));
                }
                ["c", t, word @ ("eat" | "knock"), thing] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    let thing = thing.parse::<u32>().map_err(|_| err(ln, "bad thing"))?;
                    commands.push((t, if *word == "eat" { Command::Eat { thing } } else { Command::Knock { thing } }));
                }
                ["c", t, "use"] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    commands.push((t, Command::Interact));
                }
                ["c", t, word @ ("share" | "promise")] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    commands.push((t, if *word == "share" { Command::Share } else { Command::Promise }));
                }
                ["c", t, "call", kind, who, x, y, relay] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    let kind = crate::calls::CallKind::parse(kind).ok_or_else(|| err(ln, "bad call kind"))?;
                    let who = match *who {
                        "-" => None,
                        w => Some(crate::EntityId(w.parse::<u32>().map_err(|_| err(ln, "bad animal id"))?)),
                    };
                    let x_dm = x.parse::<i32>().map_err(|_| err(ln, "bad x"))?;
                    let y_dm = y.parse::<i32>().map_err(|_| err(ln, "bad y"))?;
                    let relay = match *relay {
                        "0" => false,
                        "1" => true,
                        _ => return Err(err(ln, "bad relay flag")),
                    };
                    commands.push((t, Command::Call { kind, who, x_dm, y_dm, relay }));
                }
                ["c", t, "role", who, role] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    let who = crate::EntityId(who.parse::<u32>().map_err(|_| err(ln, "bad animal id"))?);
                    let role = match *role {
                        "-" => None,
                        r => Some(crate::schemes::SchemeRole::parse(r).ok_or_else(|| err(ln, "bad role"))?),
                    };
                    commands.push((t, Command::AssignRole { who, role }));
                }
                ["c", t, "pitch", tpl, tx, ty, ex, ey, sig] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    let template = tpl.parse::<u8>().map_err(|_| err(ln, "bad template"))?;
                    let num = |v: &str| v.parse::<i32>().map_err(|_| err(ln, "bad place"));
                    let signal = crate::schemes::Signal::parse(sig).ok_or_else(|| err(ln, "bad signal"))?;
                    commands.push((
                        t,
                        Command::Pitch { template, target_x_dm: num(tx)?, target_y_dm: num(ty)?, escape_x_dm: num(ex)?, escape_y_dm: num(ey)?, signal },
                    ));
                }
                ["c", t, "split", mode] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    let mode = crate::loot::SplitMode::parse(mode).ok_or_else(|| err(ln, "bad split mode"))?;
                    commands.push((t, Command::SplitLoot { mode }));
                }
                ["c", t, "sabotage", kind, hh] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    let kind = crate::sabotage::SabotageKind::parse(kind).ok_or_else(|| err(ln, "bad sabotage kind"))?;
                    let household = hh.parse::<u32>().map_err(|_| err(ln, "bad household"))?;
                    commands.push((t, Command::Sabotage { kind, household }));
                }
                ["c", t, "takeover"] => {
                    if !hashes.is_empty() {
                        return Err(err(ln, "command after hash lines"));
                    }
                    let t = t.parse::<u64>().map_err(|_| err(ln, "bad tick"))?;
                    commands.push((t, Command::Takeover));
                }
                ["h", h] => {
                    hashes.push(u64::from_str_radix(h, 16).map_err(|_| err(ln, "bad hash"))?)
                }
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

/// Wraps a `Sim`, recording every successfully stepped tick into an `ActionLog`.
/// A failed step records nothing (the sim is unchanged).
pub struct Recorder {
    sim: Sim,
    log: ActionLog,
}

impl Recorder {
    /// Start recording from a freshly built sim (tick 0).
    pub fn new(sim: Sim) -> Result<Recorder, SimError> {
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

    pub fn sim(&self) -> &Sim {
        &self.sim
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

    /// Say how the plan was made, so a replay can make it again (`replay` reads it).
    pub fn set_plan_note(&mut self, note: &str) {
        self.log.plan_note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    }

    pub fn finish(self) -> (Sim, ActionLog) {
        (self.sim, self.log)
    }
}
