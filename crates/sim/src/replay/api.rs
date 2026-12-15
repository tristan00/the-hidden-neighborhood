//! The game as a JSON-lines API (SRC190): one request a line on the input, one answer a line on the
//! output, so an agent (or a test) can drive the game without a window.
//!
//! - `{"op":"stage","spec":{...}}` starts a run on the map and game layer from a world::Spec
//! - `{"op":"step","ticks":N,"commands":["jump", "steer 1 0 walk", ...]}` gives the commands (act.rs
//!   Command::parse) and steps N ticks
//! - `{"op":"observe"}` answers the clock and every body as the renderer sees it (world::View)
//! - `{"op":"debug"}` answers the player's place, held controls, action slots and the journal's tail
//!
//! Scripted presses (GAM308): `press` lines "SECS:COMMAND" (sim --press 2.5:jump) give a command
//! when the run's clock has passed SECS since its start.

use crate::act::{self, Command};
use crate::world::{Sim, Spec};
use anyhow::{bail, Context, Result};
use map::game::GameLayer;
use map::schema::Map;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Stage { spec: Spec },
    Step {
        #[serde(default = "one")]
        ticks: usize,
        #[serde(default)]
        commands: Vec<String>,
    },
    Observe,
    Debug,
}

fn one() -> usize {
    1
}

/// a press of the script: at this many seconds after the start, this command
#[derive(Clone, Debug, PartialEq)]
pub struct Press {
    pub at_s: f64,
    pub command: Command,
}

impl Press {
    /// "SECS:COMMAND", e.g. "2.5:jump" or "0:steer 1 0 run"
    pub fn parse(s: &str) -> Result<Press> {
        let (t, c) = s.split_once(':').with_context(|| format!("a press is SECS:COMMAND, not {s:?}"))?;
        let at_s: f64 = t.trim().parse().with_context(|| format!("press time {t:?}"))?;
        if !at_s.is_finite() || at_s < 0.0 {
            bail!("press time must be a non-negative number: {s:?}");
        }
        Ok(Press { at_s, command: Command::parse(c.trim())? })
    }
}

/// the commands of the script due by now (since `start`), each given once: `next` is the first not given
pub fn due(presses: &[Press], start: f64, now: f64, next: &mut usize) -> Vec<Command> {
    let mut out = vec![];
    while *next < presses.len() && start + presses[*next].at_s <= now {
        out.push(presses[*next].command.clone());
        *next += 1;
    }
    out
}

/// a new run on the map and game layer from a spec
fn stage(map: &Map, layer: &GameLayer, spec: Spec) -> Result<(Sim, Value)> {
    let s = Sim::new(map.clone(), layer.clone(), spec)?;
    let v = json!({"ok": true, "t": s.now(), "bodies": s.agents.len()});
    Ok((s, v))
}

/// what a request does to a staged run
fn on_run(sim: &mut Sim, r: Request) -> Result<Value> {
    Ok(match r {
        Request::Step { ticks, commands } => {
            let cmds: Vec<Command> = commands.iter().map(|c| Command::parse(c)).collect::<Result<_>>()?;
            for k in 0..ticks {
                sim.step(if k == 0 { &cmds } else { &[] });
            }
            json!({"ok": true, "t": sim.now()})
        }
        Request::Observe => json!({"ok": true, "t": sim.now(), "utc": sim.clock.utc(), "bodies": sim.views()}),
        Request::Debug => {
            let i = sim.player;
            let slots: Vec<Value> = i.map(|i| act::actions(sim, i).into_iter().map(|(slot, c, why)| json!({"slot": slot, "command": c.text(), "why": why})).collect()).unwrap_or_default();
            let tail: Vec<&String> = sim.journal.iter().rev().take(super::def().journal_tail).collect();
            let kingdoms: Vec<Value> = sim
                .layer
                .kingdoms
                .iter()
                .zip(&sim.kingdoms)
                .enumerate()
                .map(|(k, (kg, st))| {
                    json!({
                        "name": kg.name,
                        "rank": crate::kingdom::rank_of(sim, k),
                        "ruler": crate::kingdom::ruler_of(sim, k).map(|r| format!("{} ({})", r.name, r.body.t.kind)),
                        "members": kg.members,
                        "stash": st.stash,
                        "influence": st.influence,
                        "active_marks": crate::kingdom::active_marks_of(sim, k),
                        "marks": st.marks_placed,
                        "overmarks": st.overmarks,
                        "standoffs": st.standoffs,
                        "skirmishes": st.skirmishes,
                        "rallies": st.rallies,
                        "raids": st.raids,
                        "gatherings": st.gatherings,
                        "seats_claimed": st.seats_claimed,
                        "danger_spots": st.dangers.len(),
                        "seat_contested": crate::kingdom::seat_contested(sim, k).map(|rk| crate::kingdom::name_of(&sim.layer, rk)),
                    })
                })
                .collect();
            let turf = i.map(|i| crate::kingdom::turf_label(sim, sim.agents[i].body.p, sim.agents[i].kingdom));
            let chronicle: Vec<&crate::kingdom::ChronicleEntry> = sim.chronicle.iter().rev().take(super::def().journal_tail).collect();
            let sheltered = sim.agents.iter().filter(|a| a.den.is_some() && a.sheltered).count();
            json!({
                "ok": true,
                "t": sim.now(),
                "player": i,
                "place": i.map(|i| act::place(sim, i)),
                "kingdom": i.and_then(|i| sim.agents[i].kingdom).map(|k| crate::kingdom::name_of(&sim.layer, k)),
                "turf": turf,
                "controls": {"dir": sim.controls.dir, "gait": sim.controls.gait.map(|g| g.name()), "drop": sim.controls.drop},
                "slots": slots,
                "kingdoms": kingdoms,
                "active_marks": sim.marks.len(),
                "active_tracks": sim.tracks.len(),
                "dropped_food": sim.drops.len(),
                "sheltered_animals": sheltered,
                "chronicle": chronicle,
                "journal": tail,
            })
        }
        Request::Stage { .. } => unreachable!("stage is answered before a run exists"),
    })
}

/// serve requests from `input` until it ends, answering each on `out`; a bad request is answered
/// with {"ok":false,"error":...} and the run goes on
pub fn serve(map: &Map, layer: &GameLayer, input: impl BufRead, mut out: impl Write) -> Result<()> {
    let mut sim: Option<Sim> = None;
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Request>(&line) {
            Err(e) => json!({"ok": false, "error": format!("bad request: {e}")}),
            Ok(Request::Stage { spec }) => match stage(map, layer, spec) {
                Ok((s, v)) => {
                    sim = Some(s);
                    v
                }
                Err(e) => json!({"ok": false, "error": format!("{e:#}")}),
            },
            Ok(r) => match sim.as_mut() {
                None => json!({"ok": false, "error": "no run staged: send {\"op\":\"stage\",...} first"}),
                Some(s) => on_run(s, r).unwrap_or_else(|e| json!({"ok": false, "error": format!("{e:#}")})),
            },
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
