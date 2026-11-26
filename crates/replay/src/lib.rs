//! Replay an action log against the sim and verify every per-tick state hash.

use std::fmt;

pub mod soak;

use sim::{ActionLog, Command, LogError, Sim, SimConfig, SimError};

#[derive(Clone, Debug, PartialEq)]
pub enum ReplayError {
    Log(LogError),
    Sim(SimError),
    /// The supplied map is not the one the log was recorded on.
    MapMismatch { expected: u64, actual: u64 },
    /// The supplied people's plan is not the one the log was recorded with.
    PlanMismatch { expected: u64, actual: u64 },
    /// A command was rejected by the sim at this tick.
    CommandFailed { tick: u64, error: SimError },
    /// The state diverged from the recording.
    HashMismatch { tick: u64, expected: u64, actual: u64 },
    /// Reading or writing the log file failed.
    Io(String),
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReplayError::Log(e) => write!(f, "{e}"),
            ReplayError::Sim(e) => write!(f, "{e}"),
            ReplayError::MapMismatch { expected, actual } => write!(
                f,
                "map hash mismatch: log {expected:016x}, supplied map {actual:016x}"
            ),
            ReplayError::PlanMismatch { expected, actual } => write!(
                f,
                "plan hash mismatch: log {expected:016x}, supplied plan {actual:016x}"
            ),
            ReplayError::CommandFailed { tick, error } => {
                write!(f, "tick {tick}: command rejected: {error}")
            }
            ReplayError::HashMismatch { tick, expected, actual } => write!(
                f,
                "tick {tick}: state hash mismatch: log {expected:016x}, replay {actual:016x}"
            ),
            ReplayError::Io(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for ReplayError {}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplayReport {
    pub ticks: u64,
    pub final_hash: Option<u64>,
}

/// Replay `log` on `map` with its people's `plan`, comparing the hash after every tick. Stops at the first divergence.
pub fn replay(log: &ActionLog, map: sim::map::MapData, plan: sim::humans::TownPlan) -> Result<ReplayReport, ReplayError> {
    log.check().map_err(ReplayError::Log)?;
    let mut sim = Sim::new(SimConfig { seed: log.seed, species: log.species }, map, plan)
        .map_err(ReplayError::Sim)?;
    if sim.map_hash() != log.map_hash {
        return Err(ReplayError::MapMismatch { expected: log.map_hash, actual: sim.map_hash() });
    }
    if sim.plan_hash() != log.plan_hash {
        return Err(ReplayError::PlanMismatch { expected: log.plan_hash, actual: sim.plan_hash() });
    }
    let mut next = 0usize; // index into log.commands
    for (tick, expected) in log.hashes.iter().enumerate() {
        let tick = tick as u64;
        let start = next;
        while next < log.commands.len() && log.commands[next].0 == tick {
            next += 1;
        }
        let cmds: Vec<Command> = log.commands[start..next].iter().map(|(_, c)| *c).collect();
        let actual = sim
            .step(&cmds)
            .map_err(|error| ReplayError::CommandFailed { tick, error })?;
        if actual != *expected {
            return Err(ReplayError::HashMismatch { tick, expected: *expected, actual });
        }
    }
    Ok(ReplayReport { ticks: log.ticks(), final_hash: log.hashes.last().copied() })
}

pub fn load_log(path: &str) -> Result<ActionLog, ReplayError> {
    let text = std::fs::read_to_string(path).map_err(|e| ReplayError::Io(format!("{path}: {e}")))?;
    ActionLog::parse(&text).map_err(ReplayError::Log)
}

pub fn save_log(path: &str, log: &ActionLog) -> Result<(), ReplayError> {
    std::fs::write(path, log.to_text()).map_err(|e| ReplayError::Io(format!("{path}: {e}")))
}
