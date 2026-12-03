use mechanics::actions::{self, ActionSlot, WorldAction};
use mechanics::game::Game;
use mechanics::{Command, EntityId};

use crate::devlevel::DevWorld;
use crate::prefs::Act;

use super::{dist, PlayUi};

fn act_to_slot(act: Act) -> Option<ActionSlot> {
    Some(match act {
        Act::Use => ActionSlot::Primary,
        Act::Knock => ActionSlot::Disrupt,
        Act::Carry => ActionSlot::Carry,
        Act::Call => ActionSlot::Vocal,
        Act::Bite => ActionSlot::Bite,
        Act::Claw => ActionSlot::Claw,
        Act::Feed => ActionSlot::Feed,
        Act::Recruit => ActionSlot::Recruit,
        _ => return None,
    })
}

fn slot_to_act(slot: ActionSlot) -> Act {
    match slot {
        ActionSlot::Primary => Act::Use,
        ActionSlot::Disrupt => Act::Knock,
        ActionSlot::Carry => Act::Carry,
        ActionSlot::Vocal => Act::Call,
        ActionSlot::Bite => Act::Bite,
        ActionSlot::Claw => Act::Claw,
        ActionSlot::Feed => Act::Feed,
        ActionSlot::Recruit => Act::Recruit,
    }
}

pub(super) fn resolve_act(game: &Game, act: Act) -> Option<WorldAction> {
    actions::resolve(game.play(), act_to_slot(act)?)
}

pub(super) fn nearest_squadmate(game: &Game, within: f32) -> Option<EntityId> {
    let p = game.play();
    let mine = p.modules.squads.mine?;
    let me = game.me();
    p.modules
        .crew
        .animals
        .iter()
        .filter(|a| a.squad == Some(mine))
        .filter_map(|a| p.world().shared.bodies.get(&a.id).map(|b| (a.id, dist(b.pos, me))))
        .filter(|(_, d)| *d <= within)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

pub fn prompts(game: &Game) -> Vec<(Act, String)> {
    let p = game.play();
    let m = &p.modules;
    let mut out: Vec<(Act, String)> = actions::prompts(p).into_iter().map(|a| (slot_to_act(a.slot), a.label)).collect();
    if game.in_shelter() {
        let pos = out.iter().position(|(a, _)| !matches!(a, Act::Use | Act::Knock | Act::Carry)).unwrap_or(out.len());
        out.insert(pos, (Act::Shelter, "Den & Pack".into()));
    }
    let leads = m.squads.my_squad().is_some_and(|s| s.leader == p.world().shared.player || m.ops.ops.iter().any(|o| o.leader == p.world().shared.player && !o.phase.is_over()));
    if leads && nearest_squadmate(game, mechanics::tuning::tuning().calls.voice_m / 4.0).is_some() {
        out.push((Act::Follow, "1 Follow | 2 Stay | 3 Strike | 4 Lure | 5 Scatter".into()));
    }
    out
}

pub(super) fn act_cmd(w: &mut DevWorld, ui: &mut PlayUi, cmd: Command, now: f32) {
    if let Err(e) = w.game.act_cmd(cmd) {
        ui.say(e, now);
    }
}
