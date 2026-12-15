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

#[derive(Clone, Debug, PartialEq)]
pub struct Press {
    pub at_s: f64,
    pub command: Command,
}

impl Press {
    pub fn parse(s: &str) -> Result<Press> {
        let (t, c) = s.split_once(':').with_context(|| format!("a press is SECS:COMMAND, not {s:?}"))?;
        let at_s: f64 = t.trim().parse().with_context(|| format!("press time {t:?}"))?;
        if !at_s.is_finite() || at_s < 0.0 {
            bail!("press time must be a non-negative number: {s:?}");
        }
        Ok(Press { at_s, command: Command::parse(c.trim())? })
    }
}

pub fn due(presses: &[Press], start: f64, now: f64, next: &mut usize) -> Vec<Command> {
    let mut out = vec![];
    while *next < presses.len() && start + presses[*next].at_s <= now {
        out.push(presses[*next].command.clone());
        *next += 1;
    }
    out
}

fn stage(map: &Map, layer: &GameLayer, spec: Spec) -> Result<(Sim, Value)> {
    let s = Sim::new(map.clone(), layer.clone(), spec)?;
    let v = json!({"ok": true, "t": s.now(), "bodies": s.agents.len()});
    Ok((s, v))
}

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
                        "cred": crate::kingdom::cred_of(sim, k),
                        "standoffs": st.standoffs,
                        "skirmishes": st.skirmishes,
                        "rallies": st.rallies,
                        "raids": st.raids,
                        "gatherings": st.gatherings,
                        "danger_spots": st.dangers.len(),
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
                "rank": i.map(|i| sim.agents[i].rank.name()),
                "place": i.map(|i| act::place(sim, i)),
                "kingdom": i.and_then(|i| sim.agents[i].kingdom).map(|k| crate::kingdom::name_of(&sim.layer, k)),
                "turf": turf,
                "controls": {"dir": sim.controls.dir, "gait": sim.controls.gait.map(|g| g.name()), "drop": sim.controls.drop},
                "slots": slots,
                "kingdoms": kingdoms,
                "campaigns": sim.campaigns,
                "border_shifts": sim.border_shifts.len(),
                "active_quest": sim.active_quest,
                "water_sources": sim.water_things.len() + sim.solids.water.len(),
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
