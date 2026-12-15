//! Long watches over the game layer's own bodies (its households and its kingdoms' animals), headless:
//! the kingdom watch logs every animal's activity changes with periodic summaries (GAM244); the
//! week runs several seeds in parallel, each fast-forwarded to the hour it watches every day and
//! run live for a while there (GAM194).

use super::def;
use super::scenario::{spec, start_at};
use crate::world::Sim;
use anyhow::Result;
use map::game::GameLayer;
use map::schema::Map;
use std::collections::BTreeMap;
use std::sync::Arc;

/// what the bodies present are doing: activity name -> count
fn doing(sim: &Sim, wild: bool) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for a in sim.agents.iter().filter(|a| a.present && (a.den.is_some() == wild)) {
        *m.entry(a.mind.activity().map_or("none".to_string(), |x| x.name.clone())).or_insert(0) += 1;
    }
    m
}

/// the kingdoms' animals from their dens, from local midnight: every activity change logged, a
/// summary each summary_s
pub fn kingdoms(map: &Arc<Map>, layer: &Arc<GameLayer>, lines: &mut Vec<String>) -> Result<bool> {
    let sc = &def().scenario;
    let mut sp = spec(map, true, vec![]);
    sp.bare = false;
    let mut sim = Sim::new(Arc::clone(map), Arc::clone(layer), sp)?;
    sim.watch = true;
    let animals = sim.agents.iter().filter(|a| a.den.is_some()).count();
    let starts: Vec<_> = sim.agents.iter().map(|a| a.body.p).collect();
    let mut next = sim.now() + sc.summary_s;
    let end = sim.now() + sc.kingdom_s;
    while sim.now() < end {
        sim.step(&[]);
        if sim.now() >= next {
            lines.push(format!("{:.0} min: animals {:?}", (sim.now() - (end - sc.kingdom_s)) / (crate::clock::Clock::hour_secs() / map::units::MIN_PER_HOUR), doing(&sim, true)));
            next += sc.summary_s;
        }
    }
    let moved = sim.agents.iter().zip(&starts).filter(|(a, s)| a.den.is_some() && crate::geom::dist(a.body.p, **s) > 1.0).count();
    let sheltered = sim.agents.iter().filter(|a| a.den.is_some() && a.sheltered).count();
    lines.push(format!("{animals} animals of {} kingdoms from their dens: {moved} went out, {sheltered} sheltered in dens ({} active marks, {} drops)", layer.kingdoms.len(), sim.marks.len(), sim.drops.len()));
    for (k, (kg, st)) in layer.kingdoms.iter().zip(&sim.kingdoms).enumerate() {
        let contested = crate::kingdom::seat_contested(&sim, k)
            .map(|rk| format!(" [seat contested by {}]", crate::kingdom::name_of(&sim.layer, rk)))
            .unwrap_or_default();
        let ruler = crate::kingdom::ruler_of(&sim, k)
            .map(|r| format!("{} ({})", r.name, r.body.t.kind))
            .unwrap_or_else(|| "none".into());
        lines.push(format!(
            "  #{} kingdom {} (ruler: {ruler}): {} members, influence {}, stash {}, marks {} ({} active, {} overmarks), standoffs {}, skirmishes {}, rallies {}, raids {}, gatherings {}, seats_claimed {}, dangers {}{contested}",
            crate::kingdom::rank_of(&sim, k),
            kg.name,
            kg.members,
            st.influence,
            st.stash,
            st.marks_placed,
            crate::kingdom::active_marks_of(&sim, k),
            st.overmarks,
            st.standoffs,
            st.skirmishes,
            st.rallies,
            st.raids,
            st.gatherings,
            st.seats_claimed,
            st.dangers.len(),
        ));
    }
    if !sim.chronicle.is_empty() {
        lines.push(format!("chronicle ({} events):", sim.chronicle.len()));
        for e in &sim.chronicle {
            lines.push(format!("  {} [{}] {}", e.utc, e.kind, e.text));
        }
    }
    lines.extend(sim.journal.iter().cloned());
    Ok(animals > 0 && moved > 0)
}

/// week_runs seeds in parallel, each over week_days days: fast-forward to week_hour, run live for
/// week_live_s, and count who is home, out of the neighbourhood and abroad
pub fn week(map: &Arc<Map>, layer: &Arc<GameLayer>, lines: &mut Vec<String>) -> Result<bool> {
    let sc = &def().scenario;
    let runs: Vec<Result<Vec<String>>> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..sc.week_runs)
            .map(|seed| {
                let map = Arc::clone(map);
                let layer = Arc::clone(layer);
                s.spawn(move || -> Result<Vec<String>> {
                    let mut sp = spec(&map, false, vec![]);
                    sp.bare = false;
                    sp.seed = seed;
                    sp.start = start_at(&map, map::units::NOON_HOUR);
                    let mut sim = Sim::new(map, layer, sp)?;
                    let mut out = vec![];
                    for day in 0..sc.week_days {
                        let target = day as f64 * crate::clock::Clock::day_secs() + sc.week_hour * crate::clock::Clock::hour_secs();
                        let to = target - sim.now();
                        sim.skip(to.max(0.0), |_| false);
                        let end = sim.now() + sc.week_live_s;
                        while sim.now() < end {
                            sim.step(&[]);
                        }
                        let people: Vec<_> = sim.agents.iter().filter(|a| a.body.t.person).collect();
                        let wild_awake = sim.agents.iter().filter(|a| a.den.is_some() && a.present && !crate::kingdom::is_asleep(&sim, a.id as usize)).count();
                        let (inside, away) = (people.iter().filter(|a| a.present && a.body.indoor.is_some()).count(), people.iter().filter(|a| !a.present).count());
                        out.push(format!("seed {seed} day {day} weekday {} {:02.0}h: {} people ({inside} indoors, {away} away), {wild_awake} wild awake; doing {:?}", sim.clock.weekday(), sim.clock.hour(), people.len(), doing(&sim, false)));
                    }
                    Ok(out)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("a week run panicked")))).collect()
    });
    let mut ok = true;
    for r in runs {
        match r {
            Ok(v) => lines.extend(v),
            Err(e) => {
                ok = false;
                lines.push(format!("{e:#}"));
            }
        }
    }
    Ok(ok && (!layer.homes.is_empty() || !layer.visitors.is_empty() || !layer.animals.is_empty()))
}
