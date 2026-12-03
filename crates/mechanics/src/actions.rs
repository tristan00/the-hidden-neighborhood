use crate::combat::Strike;
use crate::diplomacy::Deal;
use crate::features::thing_food_kind;
use crate::profile::Cargo;
use crate::squad::{SquadsState, TaskKind};
use crate::survival::{Rules, SurvivalState, UseTarget};
use crate::tuning::tuning;
use crate::{Command, Play};
use sim::humans::{HumansState, JobKind, ThingKind};
use sim::map::MapData;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionSlot {
    Primary,
    Disrupt,
    Carry,
    Vocal,
    Bite,
    Claw,
    Feed,
    Recruit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldAction {
    pub slot: ActionSlot,
    pub command: Command,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InteractPlan {
    World(UseTarget),
    Squad,
}

impl InteractPlan {
    fn label(self) -> String {
        match self {
            InteractPlan::World(UseTarget::Food(k)) => format!("Eat: {}", k.name()),
            InteractPlan::World(UseTarget::Water(k)) => format!("Drink: {}", k.name()),
            InteractPlan::Squad => "Eat".into(),
        }
    }
}

pub(crate) fn interact_plan(map: &MapData, rules: &Rules, humans: &HumansState, sh: &sim::Shared, sv: &SurvivalState, squads: &SquadsState) -> Option<InteractPlan> {
    if sv.ended.is_some() {
        return None;
    }
    let me = sh.bodies.get(&sh.player)?.pos;
    if let Ok(target) = sv.preview_use(map, rules, humans, me) {
        return Some(InteractPlan::World(target));
    }
    squads.can_eat(sh, sv, rules).then_some(InteractPlan::Squad)
}

fn nearby_thing_job(play: &Play) -> Option<(Command, String)> {
    let sh = &play.world().shared;
    let h = &play.world().modules.humans;
    let sv = &play.modules.survival;
    let rules = play.rules();
    let player = sh.player;
    let me = sh.bodies.get(&player)?.pos;
    let hungry = sv.hunger >= rules.tuning.sources.full_below;
    let mut best: Option<(f32, Command, String)> = None;
    for (i, t) in h.plan.things.iter().enumerate() {
        if !thing_food_kind(t.kind).is_some_and(|k| rules.can_eat(k)) {
            continue;
        }
        let d = me.dist(t.pos);
        if d > t.radius_m + sim::humans::REACH_M {
            continue;
        }
        let tid = i as u32;
        if !sv.food.iter().find(|s| s.thing == Some(tid)).is_none_or(|s| s.stock > 0) {
            continue;
        }
        let ok = |k: JobKind| h.check_job(sh, player, tid, k).is_ok();
        let picked = match t.kind {
            ThingKind::TrashCan if !h.things[i].open && ok(JobKind::Lift) => Some((Command::Job { thing: tid, kind: JobKind::Lift }, "Lift bin lid".into())),
            ThingKind::TrashCan if hungry && ok(JobKind::Rummage) => Some((Command::Job { thing: tid, kind: JobKind::Rummage }, "Rummage bin".into())),
            ThingKind::Dumpster if hungry && ok(JobKind::Rummage) => Some((Command::Job { thing: tid, kind: JobKind::Rummage }, "Rummage dumpster".into())),
            ThingKind::Compost if hungry && ok(JobKind::Dig) => Some((Command::Job { thing: tid, kind: JobKind::Dig }, "Dig compost".into())),
            ThingKind::Compost if hungry && ok(JobKind::Rummage) => Some((Command::Job { thing: tid, kind: JobKind::Rummage }, "Rummage compost".into())),
            ThingKind::Bbq if hungry && ok(JobKind::Rummage) => Some((Command::Job { thing: tid, kind: JobKind::Rummage }, "Scavenge grill".into())),
            ThingKind::PetBowl if hungry && ok(JobKind::Eat) => Some((Command::Job { thing: tid, kind: JobKind::Eat }, "Eat pet bowl".into())),
            ThingKind::RaisedBed | ThingKind::Pot if hungry && ok(JobKind::Dig) => Some((Command::Job { thing: tid, kind: JobKind::Dig }, format!("Dig {}", t.kind.name()))),
            ThingKind::RaisedBed | ThingKind::Pot if hungry && ok(JobKind::Eat) => Some((Command::Eat { thing: tid }, format!("Eat {}", t.kind.name()))),
            _ => None,
        };
        if let Some((cmd, label)) = picked {
            if best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, cmd, label));
            }
        }
    }
    best.map(|(_, c, l)| (c, l))
}

pub fn can_interact(play: &Play) -> Option<String> {
    let (m, w) = (&play.modules, play.world());
    interact_plan(play.map(), play.rules(), &w.modules.humans, &w.shared, &m.survival, &m.squads).map(InteractPlan::label)
}

fn resolve_primary(play: &Play) -> Option<(Command, String)> {
    let (m, w) = (&play.modules, play.world());
    let (sh, humans) = (&w.shared, &w.modules.humans);
    let me = sh.bodies.get(&sh.player)?.pos;
    let here = m.squads.squad_at(me);
    for (cmd, label) in [(Command::Join, here.map_or_else(String::new, |s| format!("Join {}", s.name))), (Command::Deposit, "Hand in".into()), (Command::Gift, "Give food".into())] {
        if play.check(&cmd).is_ok() {
            return Some((cmd, label));
        }
    }
    let plan = interact_plan(play.map(), play.rules(), humans, sh, &m.survival, &m.squads);
    if matches!(plan, Some(InteractPlan::World(UseTarget::Water(_)))) && m.survival.thirst > m.survival.hunger && m.survival.thirst >= play.rules().tuning.sources.full_below {
        return Some((Command::Interact, plan.unwrap().label()));
    }
    if let Some(job) = nearby_thing_job(play) {
        return Some(job);
    }
    if let Some(plan) = plan {
        return Some((Command::Interact, plan.label()));
    }
    if let Some(s) = here {
        for (deal, label) in [(Deal::Alliance, "Propose alliance"), (Deal::Merge, "Propose merger")] {
            let cmd = Command::Propose { deal, squad: s.id };
            if play.check(&cmd).is_ok() {
                return Some((cmd, label.into()));
            }
        }
    }
    None
}

fn resolve_disrupt(play: &Play) -> Option<(Command, String)> {
    let sh = &play.world().shared;
    let h = &play.world().modules.humans;
    let player = sh.player;
    let me = sh.bodies.get(&player)?.pos;
    if let Some((_, i, label)) = h
        .plan
        .things
        .iter()
        .enumerate()
        .filter(|(i, _)| h.check_knock(sh, player, *i as u32).is_ok())
        .map(|(i, t)| (me.dist(t.pos), i as u32, format!("Tip {}", t.kind.name())))
        .min_by(|a, b| a.0.total_cmp(&b.0))
    {
        return Some((Command::Knock { thing: i }, label));
    }
    let preferred = play.modules.squads.my_task().and_then(|t| match t.kind {
        TaskKind::Sabotage { kind, household } => Some((kind, household)),
        _ => None,
    });
    let (kind, household) = play.modules.sabotage.best_for_player(sh, play.map(), h, &play.modules.indoors, preferred)?;
    Some((Command::Sabotage { kind, household }, kind.label().into()))
}

fn resolve_carry(play: &Play) -> Option<(Command, String)> {
    let (m, sh) = (&play.modules, &play.world().shared);
    if m.indoors.check_take(sh, play.map(), &m.squads).is_ok() {
        return Some((Command::Collect, "Take pantry food".into()));
    }
    let label = match m.squads.collect_target(sh, play.map(), &m.survival, play.rules()).ok()? {
        (Cargo::Material, _, _) => "Carry bedding".into(),
        (Cargo::Food, Some(i), _) => format!("Carry: {}", m.survival.food[i].kind.name()),
        (Cargo::Food, None, _) => "Carry food".into(),
    };
    Some((Command::Collect, label))
}

fn resolve_aimed(play: &Play, slot: ActionSlot) -> Option<(Command, String)> {
    let (m, sh, t) = (&play.modules, &play.world().shared, tuning());
    let me = sh.bodies.get(&sh.player)?.pos;
    let reach = match slot {
        ActionSlot::Bite | ActionSlot::Claw => t.combat.reach_m,
        ActionSlot::Feed | ActionSlot::Recruit => t.lead.near_m,
        _ => return None,
    };
    let who = m.crew.nearest(sh, me, reach, |a| match slot {
        ActionSlot::Recruit => a.squad.is_none(),
        ActionSlot::Bite | ActionSlot::Claw => !m.squads.mine.zip(a.squad).is_some_and(|(mine, theirs)| m.squads.allied(mine, theirs)),
        _ => true,
    })?.id;
    let (cmd, label) = match slot {
        ActionSlot::Bite => (Command::Attack { strike: Strike::Bite, who }, "Bite"),
        ActionSlot::Claw => (Command::Attack { strike: Strike::Claw, who }, "Claw"),
        ActionSlot::Feed => (Command::Feed { who }, "Feed"),
        ActionSlot::Recruit => (Command::Recruit { who }, "Recruit"),
        _ => return None,
    };
    play.check(&cmd).is_ok().then(|| (cmd, label.into()))
}

pub fn resolve(play: &Play, slot: ActionSlot) -> Option<WorldAction> {
    if play.is_over() {
        return None;
    }
    let (command, label) = match slot {
        ActionSlot::Primary => resolve_primary(play)?,
        ActionSlot::Disrupt => resolve_disrupt(play)?,
        ActionSlot::Carry => resolve_carry(play)?,
        ActionSlot::Vocal => (Command::Chatter, "Chatter".into()),
        ActionSlot::Bite | ActionSlot::Claw | ActionSlot::Feed | ActionSlot::Recruit => resolve_aimed(play, slot)?,
    };
    Some(WorldAction { slot, command, label })
}

pub fn prompts(play: &Play) -> Vec<WorldAction> {
    if play.is_over() {
        return Vec::new();
    }
    let (m, sh) = (&play.modules, &play.world().shared);
    let me = sh.bodies.get(&sh.player).map(|b| b.pos);
    let has_foe = me.is_some_and(|pos| {
        m.crew.nearest(sh, pos, tuning().combat.reach_m, |a| m.squads.hostile(m.squads.mine, a.squad) || m.combat.fights.iter().any(|f| f.who == a.id)).is_some()
    });
    let mut slots = vec![ActionSlot::Primary, ActionSlot::Disrupt, ActionSlot::Carry];
    if has_foe {
        slots.extend([ActionSlot::Bite, ActionSlot::Claw]);
    }
    slots.extend([ActionSlot::Feed, ActionSlot::Recruit]);
    slots.into_iter().filter_map(|s| resolve(play, s)).collect()
}
