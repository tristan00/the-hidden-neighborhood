use bevy::prelude::*;
use mechanics::awareness::AttentionEvent;
use mechanics::combat::CombatEvent;
use mechanics::indoors::IndoorEvent;
use mechanics::ops::OpEvent;
use mechanics::sabotage::SabotageEvent;
use mechanics::squad::{SquadEvent, TaskFail};
use mechanics::{EntityId, EventKind, Play};

use crate::audio::{Audio, Sfx};
use crate::devlevel::DevWorld;
use crate::minimap::MapMarks;
use crate::ui::icons::Icon;
use crate::ui::style::INK;
use crate::ui::widgets::AMBER;

use super::{dist, PlayUi, AT_HOME_M, NOTICE_M};

fn spaced(name: &str) -> String {
    name.chars().enumerate().flat_map(|(i, c)| (i > 0 && c.is_uppercase()).then_some(' ').into_iter().chain(c.to_lowercase())).collect()
}

fn describe(p: &Play, e: &EventKind) -> Option<String> {
    let m = &p.modules;
    let player = p.world().shared.player;
    let mine = m.squads.mine;
    let who = |id: EntityId| if id == player { "You".to_string() } else { m.crew.animal(id).map_or("Someone".into(), |a| a.name.clone()) };
    let squad = |id: u32| m.squads.squad(id).map_or("a squad".to_string(), |s| format!("the {}", s.name));
    let whom = |id: EntityId| if id == player { "you".to_string() } else { who(id) };
    let verb = |id: EntityId, v: &str| match (id == player, v.ends_with('s')) {
        (true, _) => v.to_string(),
        (_, true) => format!("{v}es"),
        _ => format!("{v}s"),
    };
    let ours = |id: u32| mine == Some(id);
    let spot = |id: EntityId| p.world().shared.bodies.get(&id).map(|b| b.pos);
    let near = |id: EntityId| spot(id).zip(spot(player)).is_some_and(|(a, b)| dist(a, b) <= NOTICE_M);
    let op = |id: u32| m.ops.op(id).filter(|o| ours(o.squad)).map(|o| o.template().name.clone());
    Some(match e {
        EventKind::Squad(SquadEvent::Joined { squad: s }) => format!("Joined {}", squad(*s)),
        EventKind::Squad(SquadEvent::TaskDone { who: w, .. }) if *w == player => "Task done".into(),
        EventKind::Squad(SquadEvent::TaskFailed { who: w, why, .. }) if *w == player => match why {
            TaskFail::Dropped => "Task dropped",
            TaskFail::Expired => "Task expired",
            TaskFail::Scared => "Task lost: scared off",
            TaskFail::NothingThere => "Task lost: nothing there",
            TaskFail::Unreachable => "Task lost: no way there",
        }
        .into(),
        EventKind::Squad(SquadEvent::Collected { cargo, .. }) => format!("Carrying {}", cargo.word()),
        EventKind::Squad(SquadEvent::Deposited { who: w, cargo, kg }) if *w == player => format!("Handed in {kg:.1} kg {}", cargo.word()),
        EventKind::Squad(SquadEvent::AteStash { overdrawn: true, .. }) => "Eating more than you bring in".into(),
        EventKind::Squad(SquadEvent::Found { squad: s }) if !ours(*s) => format!("Found {}", squad(*s)),
        EventKind::Squad(SquadEvent::CanLead { domain }) => format!("Can lead: {}", domain.word()),
        EventKind::Squad(SquadEvent::InitiativeLed { squad: s, domain, who: w }) if ours(*s) => format!("{} {} {}", who(*w), verb(*w, "lead"), domain.word()),
        EventKind::Squad(SquadEvent::SquadLed { squad: s, who: w }) if ours(*s) => format!("{} {} the squad", who(*w), verb(*w, "lead")),
        EventKind::Squad(SquadEvent::Recruited { who: w, squad: s }) if ours(*s) => format!("{} joined", who(*w)),
        EventKind::Squad(SquadEvent::RecruitRefused { who: w }) => format!("{} not convinced", who(*w)),
        EventKind::Squad(SquadEvent::Deserted { who: w, squad: s }) if ours(*s) => format!("{} left, hungry", who(*w)),
        EventKind::Squad(SquadEvent::Allied { a, b }) if ours(*a) || ours(*b) => format!("Allied: {} and {}", squad(*a), squad(*b)),
        EventKind::Squad(SquadEvent::Absorbed { into, from }) if ours(*into) || ours(*from) => format!("{} joined {}", squad(*from), squad(*into)),
        EventKind::Squad(SquadEvent::Relation { a, b, now }) if ours(*a) || ours(*b) => format!("{} and {}: {now:+.1}", squad(*a), squad(*b)),
        EventKind::Op(OpEvent::Posted { id, .. }) => format!("Planned: {}", op(*id)?),
        EventKind::Op(OpEvent::Started { id }) => format!("Started: {}", op(*id)?),
        EventKind::Op(OpEvent::WorkStarted { id }) => format!("{}: in place", op(*id)?),
        EventKind::Op(OpEvent::Alarm { id, by }) => format!("{}: alarm from {}", op(*id)?, who(*by)),
        EventKind::Op(OpEvent::Bailed { id, who: w, why, .. }) => format!("{}: {} {}", op(*id)?, who(*w), why.note()),
        EventKind::Op(OpEvent::Hauling { id, kg, .. }) => format!("{}: hauling {kg:.1} kg", op(*id)?),
        EventKind::Op(OpEvent::Succeeded { id, kg }) => format!("{}: {kg:.1} kg", op(*id)?),
        EventKind::Op(OpEvent::Blown { id }) => format!("{}: blown", op(*id)?),
        EventKind::Op(OpEvent::Aborted { id, .. }) => format!("{}: called off", op(*id)?),
        EventKind::Combat(CombatEvent::Confronted { who: w, by }) if *w == player => format!("{} confronts you", who(*by)),
        EventKind::Combat(CombatEvent::Hit { by, on, strike, .. }) if *by == player || *on == player => format!("{} {} {}", who(*by), verb(*by, strike.word()), whom(*on)),
        EventKind::Combat(CombatEvent::Missed { by, on }) if *by == player || *on == player => format!("{} {} {}", who(*by), verb(*by, "miss"), whom(*on)),
        EventKind::Combat(CombatEvent::Fled { who: w }) if near(*w) => format!("{} {}", who(*w), verb(*w, "flee")),
        EventKind::Combat(CombatEvent::Died { who: w, .. }) if near(*w) => "An animal died".into(),
        EventKind::Attention(AttentionEvent::Recorded { .. }) => "Caught on camera".into(),
        EventKind::Attention(AttentionEvent::SearchStarted) if spot(player).is_some_and(|at| m.awareness.at(at) > 0.2) => "People are searching".into(),
        EventKind::Indoor(IndoorEvent::Stirred { .. }) => "Someone stirs".into(),
        EventKind::Indoor(IndoorEvent::Seen { by, .. }) => format!("{} saw you", who(*by)),
        EventKind::Indoor(IndoorEvent::Escaped { .. }) => "You got out".into(),
        EventKind::Indoor(IndoorEvent::Took { from, kg }) => format!("Took {kg:.1} kg from the {}", spaced(&format!("{from:?}"))),
        EventKind::Indoor(IndoorEvent::Mapped { .. }) => "House mapped".into(),
        EventKind::Ate { kind } => format!("Ate from {}", kind.name()),
        EventKind::Drank { kind } => format!("Drank from {}", kind.name()),
        EventKind::Den(mechanics::dens::DenEvent::Claimed { shelter, .. }) => format!("Claimed den: {:?}", shelter),
        EventKind::Den(mechanics::dens::DenEvent::Improved { .. }) => "Den improved".into(),
        EventKind::Den(mechanics::dens::DenEvent::Discovered { .. }) => "Den discovered by people!".into(),
        EventKind::Den(mechanics::dens::DenEvent::Cleared { .. }) => "Den cleared".into(),
        EventKind::DefenceAdded { defence, .. } => format!("House added defence: {:?}", defence),
        EventKind::Captured { cause, days, .. } => format!("Caught by {}: {days} days lost", cause.name()),
        EventKind::AilmentGained { ailment } => ailment.name().into(),
        EventKind::ExposureWarning { stage } => stage.note().into(),
        EventKind::TrickLearned { trick } => {
            let pretty = trick.replace('_', " ");
            format!("Learned trick: {pretty}")
        }
        EventKind::UseFailed { why } => why.note(),
        EventKind::CallFailed { why } => why.note().into(),
        EventKind::Sabotage(SabotageEvent::MovedOut { .. }) => "A household moved out".into(),
        EventKind::Sabotage(SabotageEvent::Rewilded { .. }) => "A garden is growing wild".into(),
        _ => return None,
    })
}

fn event_sfx(p: &Play, e: &EventKind) -> Option<Sfx> {
    let player = p.world().shared.player;
    match e {
        EventKind::Knocked { .. } => Some(Sfx::BinCrash),
        EventKind::JobStarted { kind: sim::humans::JobKind::Lift } => Some(Sfx::LidClank),
        EventKind::JobStarted { .. } => Some(Sfx::Rummage),
        EventKind::Chattered => Some(Sfx::Chatter),
        EventKind::Ate { .. } | EventKind::Squad(SquadEvent::AteCargo { .. } | SquadEvent::AteStash { .. }) => Some(Sfx::Eat),
        EventKind::Drank { .. } => Some(Sfx::Drink),
        EventKind::Combat(CombatEvent::Hit { by, .. }) if *by == player => Some(Sfx::Bite),
        EventKind::Sabotage(SabotageEvent::Done { .. }) => Some(Sfx::Rummage),
        EventKind::Den(_) | EventKind::Squad(SquadEvent::TaskDone { .. }) | EventKind::Op(OpEvent::Succeeded { .. }) => Some(Sfx::Success),
        EventKind::TrickLearned { .. } => Some(Sfx::Trick),
        EventKind::Attention(AttentionEvent::SearchStarted) | EventKind::Indoor(IndoorEvent::Seen { .. }) | EventKind::Op(OpEvent::Alarm { .. }) => Some(Sfx::Alert),
        _ => None,
    }
}

pub fn refresh(
    time: Res<Time>,
    w: Res<DevWorld>,
    audio: Res<Audio>,
    mut ui: ResMut<PlayUi>,
    mut marks: ResMut<MapMarks>,
    mut pointer: ResMut<crate::pointer::Pointer>,
) {
    let now = time.elapsed_secs();
    let journal = w.sim().journal();
    let slice = &journal[ui.seen.min(journal.len())..];
    for e in slice {
        if let Some(s) = event_sfx(w.sim(), &e.kind) {
            audio.play(s);
        }
        if let Some(t) = describe(w.sim(), &e.kind) {
            ui.say(t, now);
        }
    }
    ui.seen = journal.len();
    ui.toasts.retain(|t| t.1 > now);
    let tick = w.sim().tick();
    if ui.last_tick == Some(tick) {
        return;
    }
    ui.last_tick = Some(tick);
    let m = &w.sim().modules;
    let target = w.game.objective().1;
    pointer.mark = target.filter(|at| dist(*at, w.game.me()) > AT_HOME_M);
    let squads = m.squads.squads.iter().filter(|s| s.is_live() && m.squads.known.contains(&s.id));
    marks.0 = squads
        .map(|s| if m.squads.mine == Some(s.id) { (s.hq, Icon::Home, AMBER) } else { (s.hq, Icon::Paw, if m.squads.hostile(m.squads.mine, Some(s.id)) { Color::srgb(0.95, 0.35, 0.28) } else { INK }) })
        .chain(m.dens.dens.iter().filter(|d| d.is_usable()).map(|d| (d.mouth, Icon::Moon, INK)))
        .chain(pointer.mark.map(|at| (at, Icon::Target, AMBER)))
        .filter(|mark| dist(mark.0, w.game.me()) > AT_HOME_M)
        .collect();
}

pub(super) fn draw_senses(w: Res<DevWorld>, ui: Res<PlayUi>, time: Res<Time>, mut gizmos: Gizmos) {
    if !ui.senses || ui.covered() {
        return;
    }
    let p = w.sim();
    let map = p.map();
    let me = w.game.me();
    let pulse = 0.65 + 0.35 * (time.elapsed_secs() * 3.5).sin();
    let scent_range = 32.0;
    for f in p.modules.survival.food.iter().filter(|f| f.stock > 0 && p.rules().can_eat(f.kind) && f.area.is_none() && dist(f.pos, me) <= scent_range) {
        let base = crate::geom::to_bevy(f.pos, map.terrain_height(f.pos) + 0.2);
        let col = Color::srgba(0.95, 0.78, 0.24, 0.75 * pulse);
        gizmos.line(base, base + Vec3::Y * (1.6 + 0.5 * pulse), col);
        gizmos.circle(Isometry3d::new(base + Vec3::Y * 0.1, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)), 0.55, col);
    }
    for d in p.modules.dens.dens.iter().filter(|d| d.is_usable() && dist(d.mouth, me) <= 50.0) {
        let base = crate::geom::to_bevy(d.mouth, map.terrain_height(d.mouth) + 0.2);
        let col = Color::srgba(0.35, 0.85, 0.65, 0.85 * pulse);
        gizmos.line(base, base + Vec3::Y * 2.4, col);
        gizmos.circle(Isometry3d::new(base + Vec3::Y * 0.1, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)), 1.0, col);
    }
    let h = &p.world().modules.humans;
    for human in h.humans.iter().filter(|x| x.life.inside.is_none()) {
        if let Some(b) = p.world().shared.bodies.get(&human.id) {
            if dist(b.pos, me) <= 40.0 {
                let base = crate::geom::to_bevy(b.pos, b.z + 0.12);
                let col = match human.mind.alert {
                    sim::humans::Alert::Chasing => Color::srgba(0.98, 0.25, 0.2, 0.9),
                    sim::humans::Alert::Searching | sim::humans::Alert::Curious => Color::srgba(0.98, 0.72, 0.2, 0.8),
                    sim::humans::Alert::Unaware => Color::srgba(0.9, 0.85, 0.7, 0.45),
                };
                gizmos.circle(Isometry3d::new(base, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)), 1.2 + 0.6 * pulse, col);
            }
        }
    }
}
