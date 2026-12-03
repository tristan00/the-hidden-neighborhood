use mechanics::actions::{self, ActionSlot, WorldAction};
use mechanics::game::Game;
use mechanics::Command;

use crate::devlevel::DevWorld;
use crate::prefs::Act;

fn act_to_slot(act: Act) -> Option<ActionSlot> {
    Some(match act {
        Act::Use => ActionSlot::Primary,
        Act::Knock => ActionSlot::Disrupt,
        Act::Carry => ActionSlot::Carry,
        Act::Call => ActionSlot::Vocal,
        Act::Swipe => ActionSlot::Swipe,
        _ => return None,
    })
}

pub(super) fn resolve_act(game: &Game, act: Act) -> Option<WorldAction> {
    actions::resolve(game.play(), act_to_slot(act)?)
}

pub fn primary_hint(game: &Game) -> Option<&'static str> {
    actions::resolve(game.play(), ActionSlot::Primary).map(|a| a.key_hint)
}

pub fn vocal_hint(game: &Game) -> &'static str {
    actions::resolve(game.play(), ActionSlot::Vocal).map_or("Hiss", |a| a.key_hint)
}

pub fn hostile_pet_near(game: &Game) -> bool {
    actions::hostile_pet_near(game.play())
}

pub fn pet_standoff_near(game: &Game) -> bool {
    actions::pet_standoff_near(game.play())
}

pub(super) fn act_cmd(w: &mut DevWorld, cmd: Command) {
    let _ = w.game.act_cmd(cmd);
}
