use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver, Sender};

use serde_json::{json, Value};

use crate::crew::dist;
use crate::game::{Game, GameSpec, Nav};
use crate::ops::{templates, Op, Role};
use crate::squad::Loc;
use crate::profile::{Attr, Domain, Profile, Skill};
use crate::squad::{def_of, Squad, TaskKind};
use crate::{Command, EntityId, Play};
use sim::humans::Presence;
use sim::map::Vec2;
use sim::species::{species_db, Species};

pub const SENSE_M: f32 = 45.0;
pub const DEFAULT_PORT: u16 = 7878;
const MAX_STEP: u64 = 400_000;

pub type Request = (String, Sender<String>);

pub fn listen(port: u16) -> std::io::Result<Receiver<Request>> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let (tx, rx) = channel::<Request>();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let Ok(mut out) = stream.try_clone() else { return };
                for line in BufReader::new(stream).lines().map_while(Result::ok).filter(|l| !l.trim().is_empty()) {
                    let (reply, answer) = channel();
                    if tx.send((line, reply)).is_err() {
                        return;
                    }
                    let Ok(text) = answer.recv() else { return };
                    if writeln!(out, "{text}").is_err() {
                        return;
                    }
                }
            });
        }
    });
    Ok(rx)
}

fn v2(p: Vec2) -> Value {
    json!([(p.x as f64 * 10.0).round() / 10.0, (p.y as f64 * 10.0).round() / 10.0])
}

fn r2(v: f32) -> Value {
    json!((v as f64 * 100.0).round() / 100.0)
}

fn profile(p: &Profile, carry_kg: f32) -> Value {
    let named = |names: Vec<&'static str>, values: &[f32]| Value::Object(names.into_iter().zip(values).map(|(n, v)| (n.to_string(), r2(*v))).collect());
    json!({
        "attributes": named(Attr::ALL.iter().map(|a| a.word()).collect(), &p.attrs),
        "skills": named(Skill::ALL.iter().map(|a| a.word()).collect(), &p.skills),
        "experience": named(Domain::ALL.iter().map(|a| a.word()).collect(), &p.xp),
        "cred": r2(p.cred),
        "notoriety": r2(p.notoriety),
        "cargo": p.cargo.map(|(c, kg)| json!({"kind": c.word(), "kg": r2(kg)})),
        "capacity_kg": r2(p.capacity_kg(carry_kg)),
        "can_lead": Domain::ALL.iter().filter(|d| p.can_lead(**d)).map(|d| d.word()).collect::<Vec<_>>(),
    })
}

fn name_of(p: &Play, who: EntityId) -> String {
    if who == p.world().shared.player {
        "you".into()
    } else {
        p.modules.crew.animal(who).map_or_else(|| format!("#{}", who.0), |a| a.name.clone())
    }
}

fn op_view(g: &Game, op: &Op) -> Value {
    let p = g.play();
    let t = op.template();
    json!({
        "id": op.id,
        "name": t.name,
        "domain": t.domain.word(),
        "blurb": t.blurb,
        "phase": op.phase.name(),
        "leader": {"id": op.leader.0, "name": name_of(p, op.leader)},
        "target": v2(op.target),
        "heat": r2(op.heat),
        "slots": Role::ALL.iter().filter(|r| t.slots_for(**r) > 0).map(|r| json!({"role": r.word(), "total": t.slots_for(*r), "open": op.open_slots(*r)})).collect::<Vec<_>>(),
        "parts": op.parts.iter().map(|x| json!({"id": x.who.0, "name": name_of(p, x.who), "role": x.role.word(), "stage": x.stage.name()})).collect::<Vec<_>>(),
        "can_join": p.check(&Command::JoinOp { id: op.id }).is_ok(),
        "can_lead": p.check(&Command::LeadOp { id: op.id }).is_ok(),
    })
}

fn squad_view(g: &Game, s: &Squad, full: bool) -> Value {
    let p = g.play();
    let (m, sh) = (&p.modules, &p.world().shared);
    let mut v = json!({
        "id": s.id,
        "name": s.name,
        "species": species_db().species[s.species].name,
        "species_id": species_db().species[s.species].id,
        "active_hours": [species_db().species[s.species].active.start_hour(), species_db().species[s.species].active.end_hour()],
        "headquarters": v2(s.hq),
        "members": s.members.len(),
        "mine": m.squads.mine == Some(s.id),
    });
    if full {
        let hour = sh.clock.hour();
        let members: Vec<Value> = s
            .members
            .iter()
            .map(|id| {
                let a = m.crew.animal(*id);
                json!({
                    "id": id.0,
                    "name": name_of(p, *id),
                    "rank": m.squads.rank(sh, &m.crew, *id).word(),
                    "cred": r2(a.map_or(m.squads.me.cred, |a| a.profile.cred)),
                    "doing": a.map(|a| a.activity.name()),
                    "awake": a.is_none_or(|a| a.is_awake(hour)),
                    "health": r2(a.map_or(m.survival.health, |a| a.health)),
                    "bond": r2(m.squads.bond(sh.player, *id)),
                    "duty": s.duty.get(id).map(|d| d.word()),
                    "takes_orders": p.can_order(*id),
                })
            })
            .collect();
        let tasks: Vec<Value> = m
            .squads
            .tasks
            .iter()
            .filter(|t| t.squad == s.id)
            .map(|t| json!({"id": t.id, "domain": t.kind.domain().word(), "text": g.task_text(t), "action": task_action(t.kind), "place": v2(t.place), "taken_by": t.who.map(|w| name_of(p, w))}))
            .collect();
        let extra = json!({
            "leader": name_of(p, s.leader),
            "initiatives": s.leads.iter().map(|(d, w)| json!({
                "domain": d.word(), "name": d.name(), "leader": name_of(p, *w), "quota": s.quota[*d as usize],
                "manpower": s.duty.iter().filter(|(_, x)| *x == d).map(|(w, _)| name_of(p, *w)).collect::<Vec<_>>(),
                "can_lead": p.check(&Command::LeadInitiative { domain: *d }).is_ok(),
            })).collect::<Vec<_>>(),
            "can_lead_squad": p.check(&Command::LeadSquad).is_ok(),
            "strength": r2(m.squads.strength(sh, &m.crew, s.id)),
            "outposts": s.outposts.iter().map(|o| v2(*o)).collect::<Vec<_>>(),
            "relations": m.squads.squads.iter().filter(|o| o.id != s.id && o.is_live()).map(|o| json!({
                "squad": o.id, "name": o.name, "relation": r2(m.squads.relation(s.id, o.id)), "allied": m.squads.allied(s.id, o.id), "hostile": m.squads.hostile(Some(s.id), Some(o.id)),
            })).collect::<Vec<_>>(),
            "stash_food_kg": r2(s.food_kg),
            "stash_materials_kg": r2(s.materials_kg),
            "rest_quality": r2(s.rest_quality()),
            "scouted_households": s.scouted,
            "mapped_households": s.mapped,
            "roster": members,
            "tasks": tasks,
            "operations": m.ops.ops.iter().filter(|o| o.squad == s.id && !o.phase.is_over()).map(|o| op_view(g, o)).collect::<Vec<_>>(),
        });
        v.as_object_mut().expect("object").extend(extra.as_object().expect("object").clone());
    }
    v
}

fn task_action(kind: TaskKind) -> &'static str {
    match kind {
        TaskKind::Forage { .. } | TaskKind::Gather { .. } | TaskKind::Larder { .. } => "collect",
        TaskKind::Observe { .. } | TaskKind::Watch { .. } | TaskKind::Claim { .. } => "stay",
        TaskKind::Survey { .. } => "explore",
        TaskKind::Sabotage { .. } => "sabotage",
        TaskKind::Envoy { .. } => "gift",
        TaskKind::Recruit { .. } => "recruit",
    }
}

pub fn my_squad(g: &Game) -> Value {
    g.play().modules.squads.my_squad().map_or(Value::Null, |s| squad_view(g, s, true))
}

pub fn observe(g: &Game) -> Value {
    let p = g.play();
    let (m, w) = (&p.modules, p.world());
    let (sh, humans, sv) = (&w.shared, &w.modules.humans, &m.survival);
    let me = g.me();
    let near = |q: Vec2| dist(q, me) <= SENSE_M;
    let body = |id: EntityId| sh.bodies.get(&id).map(|b| b.pos).filter(|q| near(*q));
    let (objective, target) = g.objective();
    let can: Vec<&str> = ["use", "collect", "deposit", "join", "leave", "drop", "start_op", "gift", "relinquish", "lead_squad"]
        .into_iter()
        .filter(|w| match *w {
            "use" => sv.preview_use(p.map(), p.rules(), me).is_ok() || (sv.hunger >= p.rules().tuning.sources.full_below && (m.squads.at_own_hq(sh) || m.squads.me.cargo.is_some())),
            w => Command::parse(&[w]).is_some_and(|c| p.check(&c).is_ok()),
        })
        .collect();
    json!({
        "time": {"tick": p.tick(), "day": sh.clock.day, "hour": r2(sh.clock.hour_f32()), "night": sh.clock.is_night(), "active_hours": g.is_active(), "frozen": g.frozen()},
        "me": {
            "species": sh.species.name(),
            "pos": v2(me),
            "z": r2(sh.bodies[&sh.player].z),
            "nav": g.nav().word(),
            "route": g.route().into_iter().take(8).map(v2).collect::<Vec<_>>(),
            "health": r2(sv.health), "hunger": r2(sv.hunger), "thirst": r2(sv.thirst), "fatigue": r2(sv.fatigue), "warmth": r2(sv.warmth), "stamina": r2(sv.stamina),
            "ailments": sv.ailments.iter().map(|a| a.kind.name()).collect::<Vec<_>>(),
            "in_shelter": g.in_shelter(),
            "rank": m.squads.rank(sh, &m.crew, sh.player).word(),
            "profile": profile(&m.squads.me, def_of(sh.species).carry_kg),
            "tricks": m.tricks.known.iter().map(|k| k.id.clone()).collect::<Vec<_>>(),
            "dead": sv.ended.as_ref().map(|e| e.cause.note()),
        },
        "objective": {"text": objective, "target": target.map(v2)},
        "can": can,
        "task": m.squads.my_task().map(|t| json!({
            "id": t.id, "text": g.task_text(t), "action": task_action(t.kind), "place": v2(t.place), "progress": t.progress,
            "words": match t.kind {
                TaskKind::Sabotage { kind, household } => Some(Command::Sabotage { kind, household }.words()),
                TaskKind::Recruit { who } => Some(Command::Recruit { who }.words()),
                _ => None,
            },
        })),
        "operation": m.ops.of(sh.player).map(|o| {
            let mut v = op_view(g, o);
            v["my_post"] = json!(o.post_of(p.map(), sh.player).map(v2));
            v
        }),
        "squad": m.squads.my_squad().map(|s| json!({"id": s.id, "name": s.name, "headquarters": v2(s.hq), "at_headquarters": m.squads.at_own_hq(sh)})),
        "awareness_here": r2(m.awareness.at(me)),
        "indoors": m.indoors.inside.map(|i| {
            let it = p.map().interior_of(i.building as usize);
            let home: Vec<&sim::humans::Human> = humans.humans.iter().filter(|x| Some(x.household as u32) == i.household && x.presence == Presence::Indoors).collect();
            json!({
                "building": i.building, "level": i.level, "household": i.household,
                "room": i.room.and_then(|r| it.map(|it| format!("{:?}", it.rooms[r as usize].kind).to_lowercase())),
                "rooms_seen": m.indoors.rooms_seen.len(),
                "residents_home": home.len(),
                "residents_awake": home.iter().filter(|x| !humans.plan.residents[x.resident as usize].plan.get(x.life.act).is_some_and(|a| a.asleep)).count(),
                "stir": r2(i.household.and_then(|h| m.indoors.stir.get(&h)).copied().unwrap_or(0.0)),
                "seen_ticks_left": m.indoors.chase.map(|c| c.1.saturating_sub(p.tick())),
                "stashes": m.indoors.stashes(p.map()).map(|(_, s, left)| json!({"kind": format!("{:?}", s.kind).to_lowercase(), "pos": v2(s.pos), "z": r2(s.z), "left_kg": r2(left)})).collect::<Vec<_>>(),
            })
        }),
        "territory_here": m.squads.dominant(me).map(|(squad, margin)| json!({"squad": squad, "name": m.squads.squads[squad as usize].name, "margin": r2(margin), "hostile": m.squads.hostile(m.squads.mine, Some(squad))})),
        "fights": m.combat.fights.iter().filter(|f| f.foe == sh.player).map(|f| json!({"id": f.who.0, "name": name_of(p, f.who)})).collect::<Vec<_>>(),
        "near": {
            "food": sv.food.iter().filter(|s| near(s.pos)).map(|s| json!({"kind": s.kind.name(), "pos": v2(s.pos), "stock": s.stock, "edible": p.rules().can_eat(s.kind)})).collect::<Vec<_>>(),
            "water": sv.water.iter().filter(|s| near(s.pos)).map(|s| json!({"kind": s.kind.name(), "pos": v2(s.pos)})).collect::<Vec<_>>(),
            "headquarters": m.squads.squads.iter().filter(|s| s.is_live() && near(s.hq)).map(|s| squad_view(g, s, false)).collect::<Vec<_>>(),
            "lookouts": m.squads.points.iter().enumerate().filter(|(_, q)| near(**q)).map(|(i, q)| json!({"pos": v2(*q), "held_by": m.squads.holds.get(&Loc::Point(i as u32)).map(|h| h.0)})).collect::<Vec<_>>(),
            "cameras": m.awareness.cameras.iter().filter_map(|i| humans.households.get(*i)).filter(|h| near(h.door)).map(|h| v2(h.door)).collect::<Vec<_>>(),
            "animals": m.crew.animals.iter().filter_map(|a| body(a.id).map(|q| json!({
                "id": a.id.0, "name": a.name, "species": a.def().name, "pos": v2(q), "doing": a.activity.name(), "health": r2(a.health),
                "hostile": m.squads.hostile(m.squads.mine, a.squad), "bond": r2(m.squads.bond(sh.player, a.id)),
                "squad": a.squad.and_then(|id| m.squads.squad(id)).map(|s| s.name.clone()),
            }))).collect::<Vec<_>>(),
            "people": humans.humans.iter().filter(|h| h.presence == Presence::Outside).filter_map(|h| body(h.id).map(|q| json!({"id": h.id.0, "pos": v2(q), "alert": format!("{:?}", h.mind.alert).to_lowercase(), "household": h.household}))).collect::<Vec<_>>(),
            "pets": humans.pets.iter().filter(|h| h.presence == Presence::Outside).filter_map(|h| body(h.id).map(|q| json!({"id": h.id.0, "kind": format!("{:?}", h.kind).to_lowercase(), "pos": v2(q), "alert": format!("{:?}", h.mind.alert).to_lowercase()}))).collect::<Vec<_>>(),
        },
    })
}

pub fn debug(g: &Game) -> Value {
    let p = g.play();
    let (m, w) = (&p.modules, p.world());
    json!({
        "hash": format!("{:016x}", p.state_hash()),
        "map": {"width": p.map().width, "height": p.map().height, "region": p.map().region},
        "vigilance": r2(w.modules.humans.vigilance),
        "awareness": m.awareness.cells.iter().map(|((x, y), v)| json!([x, y, r2(*v)])).collect::<Vec<_>>(),
        "households": {"total": m.sabotage.homes.len(), "resident": m.sabotage.residents()},
        "food": m.survival.food.iter().map(|f| json!({"kind": f.kind.name(), "pos": v2(f.pos), "stock": f.stock, "edible": p.rules().can_eat(f.kind)})).collect::<Vec<_>>(),
        "water": m.survival.water.iter().map(|f| json!({"kind": f.kind.name(), "pos": v2(f.pos)})).collect::<Vec<_>>(),
        "targets": templates().iter().filter(|t| t.domain != Domain::Territory).flat_map(|t| t.target.spots(p.map(), &w.modules.humans).into_iter().map(|q| json!({"kind": t.target.name(), "pos": v2(q)}))).collect::<Vec<_>>(),
        "homes": w.modules.humans.households.iter().enumerate().map(|(i, h)| {
            let (rooms, loot) = m.squads.way(p.map(), &w.modules.humans, i);
            let it = p.map().interior_of(h.building);
            let me = w.shared.movers.drivers.get(&w.shared.player).filter(|_| !rooms.is_empty());
            let ways = me.map_or(Vec::new(), |d| sim::motion::indoors::ways_in(&w.shared.movers.world, d.traits(), h.building));
            json!({
                "ways_in": ways.iter().map(|ps| json!({"kind": ps.kind.name(), "outside": v2(ps.a), "up_m": r2(ps.bottom_z - p.map().ground_height(ps.a))})).collect::<Vec<_>>(),
                "id": i, "pos": v2(h.center), "door": v2(h.door), "resident": m.sabotage.homes[i].is_resident(), "can_enter": rooms.len() >= crate::indoors::SURVEY_ROOMS, "can_loot": !loot.is_empty(),
                "rooms": it.map(|it| rooms.iter().map(|r| &it.rooms[*r as usize]).map(|r| json!({"kind": format!("{:?}", r.kind).to_lowercase(), "level": r.level, "pos": v2(sim::humans::nav::centroid(&r.outline))})).collect::<Vec<_>>()),
                "stashes": it.map(|it| loot.iter().map(|k| &it.stashes[*k as usize]).map(|s| json!({"kind": format!("{:?}", s.kind).to_lowercase(), "level": s.level, "pos": v2(s.pos), "z": r2(s.z)})).collect::<Vec<_>>()),
            })
        }).collect::<Vec<_>>(),
        "lookouts": m.squads.points.iter().map(|q| v2(*q)).collect::<Vec<_>>(),
        "time": {"tick": p.tick(), "day": w.shared.clock.day, "hour": r2(w.shared.clock.hour_f32())},
        "people_outside": w.modules.humans.humans.iter().filter(|h| h.presence == Presence::Outside).count(),
        "squads": m.squads.squads.iter().filter(|s| s.is_live()).map(|s| squad_view(g, s, true)).collect::<Vec<_>>(),
        "fights": m.combat.fights.iter().map(|f| json!([f.who.0, f.foe.0])).collect::<Vec<_>>(),
        "cameras": m.awareness.cameras,
        "patrols": m.awareness.patrols,
        "rewilded": m.sabotage.homes.iter().enumerate().filter(|(_, h)| !h.is_resident()).map(|(i, h)| json!([i, h.rewild])).collect::<Vec<_>>(),
        "animals": m.crew.animals.iter().map(|a| json!({
            "id": a.id.0, "name": a.name, "species": a.def().id, "squad": a.squad, "doing": a.activity.name(), "hunger": r2(a.hunger), "health": r2(a.health),
            "pos": w.shared.bodies.get(&a.id).map(|b| v2(b.pos)), "profile": profile(&a.profile, a.def().carry_kg),
        })).collect::<Vec<_>>(),
    })
}

pub fn territory(g: &Game) -> Value {
    let m = &g.play().modules;
    json!({
        "cell_m": crate::territory::CELL_M,
        "cells": m.squads.influence.iter().map(|((x, y), (squad, margin))| json!([x, y, squad, r2(*margin)])).collect::<Vec<_>>(),
        "holds": m.squads.holds.iter().filter_map(|(loc, (squad, day))| m.squads.loc_pos(&m.survival, *loc).map(|q| json!({"pos": v2(q), "lookout": matches!(loc, Loc::Point(_)), "squad": squad, "day": day}))).collect::<Vec<_>>(),
        "squads": m.squads.squads.iter().filter(|s| s.is_live()).map(|s| json!({"id": s.id, "name": s.name, "headquarters": v2(s.hq)})).collect::<Vec<_>>(),
    })
}

fn template_list() -> Value {
    templates()
        .iter()
        .map(|t| json!({
            "id": t.id, "name": t.name, "domain": t.domain.word(), "target": t.target.name(), "blurb": t.blurb, "night_only": t.night_only, "loot_kg": t.loot_kg,
            "slots": t.slots.iter().map(|(r, n)| json!([r.word(), n])).collect::<Vec<_>>(),
            "steps": t.steps.iter().map(|(r, n)| json!([r.word(), n])).collect::<Vec<_>>(),
        }))
        .collect()
}

pub fn events(g: &Game, since: usize) -> Value {
    let journal = g.play().journal();
    let list: Vec<Value> = journal[since.min(journal.len())..]
        .iter()
        .map(|e| {
            let text = format!("{:?}", e.kind);
            let kind = text.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_string();
            json!({"tick": e.tick, "type": kind, "text": text})
        })
        .collect();
    json!({"next": journal.len(), "events": list})
}

fn spec_of(req: &Value) -> Result<GameSpec, String> {
    let text = |k: &str, d: &str| req.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
    let species = text("species", "raccoon");
    Ok(GameSpec {
        place: place::PlaceSpec::parse(&text("place", &format!("preset:{}", mapgen::TEST_MAP_NAME)))?,
        size_m: req.get("size").and_then(Value::as_f64).unwrap_or(area_describer::DEFAULT_SIZE_M),
        seed: req.get("seed").and_then(Value::as_u64).unwrap_or(1),
        species: Species::parse(&species).ok_or_else(|| format!("unknown species '{species}'"))?,
        residents: req.get("residents").and_then(Value::as_u64).map(|n| n as usize),
    })
}

fn run(g: &mut Game, req: &Value) -> Result<Value, String> {
    let cmd = req.get("cmd").and_then(Value::as_str).ok_or("request needs a 'cmd'")?;
    let name = || req.get("name").and_then(Value::as_str).unwrap_or("quick").to_string();
    Ok(match cmd {
        "reset" => {
            g.reset()?;
            observe(g)
        }
        "pause" | "resume" => {
            g.paused = cmd == "pause";
            json!({"paused": g.paused})
        }
        "act" => {
            g.act(req.get("do").and_then(Value::as_str).ok_or("act needs 'do': the action words")?)?;
            json!({})
        }
        "step" => {
            let from = g.play().journal().len();
            let ticks = req.get("ticks").and_then(Value::as_u64).unwrap_or(1).min(MAX_STEP);
            let until = req.get("until").and_then(Value::as_str);
            let mut failed = None;
            for _ in 0..ticks {
                if g.play().is_over() || (until == Some("arrived") && g.nav() != Nav::Moving) {
                    break;
                }
                if let Err(e) = g.tick() {
                    failed = Some(e);
                    break;
                }
            }
            let mut v = events(g, from);
            v["tick"] = json!(g.play().tick());
            v["nav"] = json!(g.nav().word());
            v["over"] = json!(g.play().is_over());
            v["error"] = json!(failed);
            v
        }
        "observe" => observe(g),
        "squad" => my_squad(g),
        "territory" => territory(g),
        "templates" => template_list(),
        "events" => events(g, req.get("since").and_then(Value::as_u64).unwrap_or(0) as usize),
        "debug" => debug(g),
        "stage" => {
            g.stage(req.get("do").and_then(Value::as_str).ok_or("stage needs 'do': the staging words")?)?;
            json!({})
        }
        "check" => {
            let words = req.get("do").and_then(Value::as_str).ok_or("check needs 'do': the action words")?;
            let c = Command::parse(&words.split_whitespace().collect::<Vec<_>>()).ok_or_else(|| format!("unknown action '{words}'"))?;
            json!({"allowed": g.play().check(&c).map_err(|e| e.to_string()).err().map_or(json!(true), |e| json!(e))})
        }
        "save" => json!({"file": g.save(&name())?.map(|p| p.display().to_string())}),
        "restore" => {
            g.restore(&name())?;
            observe(g)
        }
        other => return Err(format!("unknown cmd '{other}'")),
    })
}

fn reply(result: Result<Value, String>) -> String {
    match result {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(error) => json!({"ok": false, "error": error}),
    }
    .to_string()
}

fn parse(line: &str) -> Result<Value, String> {
    serde_json::from_str::<Value>(line).map_err(|e| format!("bad JSON: {e}"))
}

pub fn handle_running(game: &mut Game, line: &str) -> String {
    reply(parse(line).and_then(|req| run(game, &req)))
}

pub fn handle(game: &mut Option<Game>, line: &str) -> String {
    reply(parse(line).and_then(|req| {
        if req.get("cmd").and_then(Value::as_str) == Some("start") {
            let g = game.insert(Game::start(spec_of(&req)?)?);
            return Ok(json!({"spec": g.spec.to_text(), "observation": observe(g)}));
        }
        if req.get("cmd").and_then(Value::as_str) == Some("load") {
            let g = game.insert(Game::load(req.get("name").and_then(Value::as_str).unwrap_or("quick"))?);
            return Ok(observe(g));
        }
        run(game.as_mut().ok_or("no game is running; send {\"cmd\":\"start\"} first")?, &req)
    }))
}
