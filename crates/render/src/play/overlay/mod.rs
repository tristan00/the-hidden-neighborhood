mod cues;
mod kingdom;
mod spawn;
mod update;
#[cfg(test)]
mod tests;

use super::{actions, party_member_counts, pause_items, FxKind, PauseItem, Play};
use crate::audio;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::ui::hud::{clean_place_label, format_hour, Help, HudVisible};
use crate::ui::minimap::{sidebar_width, Plan};
use crate::ui::settings::{node_hovered, Settings};
use crate::ui::{
    format_date, hud_suppressed, kingdom_color, scroll_node, set_bc, set_bg, set_disp, set_tc,
    set_text, text_color, title_case, UiFonts, ViewportSize, COL_ACCENT, COL_DANGER, COL_MUTED,
    COL_OK, COL_ROW_HOVER, COL_ROW_SELECTED, COL_WARN,
};
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

pub use cues::cues;
pub use kingdom::{kingdom_panel, ordered_known_kingdoms};
pub use spawn::spawn;
pub use update::update;

const MAX_ACTION_PROMPTS: usize = 8;
const MAX_PAUSE_ROWS: usize = 7;
const MAX_KINGDOM_SLOTS: usize = 12;
const MAX_CARD_ACTIONS: usize = 5;

pub fn action_accent(slot: &str, cmd: &sim::act::Command, hint: &str) -> Color {
    use sim::act::Command;
    match cmd {
        Command::Swipe | Command::Threaten => COL_DANGER,
        Command::Carry if hint.starts_with("steal ") || hint.starts_with("raid ") || hint.starts_with("Raid ") => COL_DANGER,
        Command::Knock | Command::Carry | Command::PickUp(_) | Command::Drop => COL_WARN,
        Command::Eat
        | Command::Stash(_)
        | Command::ClaimDen
        | Command::Build
        | Command::Greet
        | Command::JoinKingdom(_)
        | Command::AcceptQuest(_) => COL_OK,
        Command::Skip | Command::LeaveKingdom => COL_MUTED,
        _ => match slot {
            "swipe" => COL_DANGER,
            "knock" | "carry" | "drop" => COL_WARN,
            "use" | "greet" => COL_OK,
            _ => COL_ACCENT,
        },
    }
}

fn standing_label(cred: i32, join_cred: i32, exiled: bool) -> &'static str {
    if exiled {
        "Exiled"
    } else if cred >= join_cred {
        "Trusted"
    } else if cred > 0 {
        "Familiar"
    } else {
        "Stranger"
    }
}


#[derive(Component)]
pub struct PauseCard;

#[derive(Component)]
pub struct PauseClose;

#[derive(Component, Clone, Copy)]
pub struct PauseRow(pub usize);

#[derive(Component, Clone, Copy)]
pub struct ActionRow(pub usize);

#[derive(Component, Clone, Copy)]
pub struct KingdomActionBtn(pub usize, pub usize);

#[derive(Component, Clone, Copy)]
pub struct BandGroupBtn(pub sim::kingdom::PartyGroup);

#[derive(Component, Clone, Copy)]
pub struct BandMoveBtn(pub usize);

#[derive(Component, Clone, Copy)]
pub struct BandFormBtn(pub sim::kingdom::Formation);

#[derive(Component, Clone, Copy)]
pub struct BandStanceBtn(pub sim::kingdom::Stance);

pub struct MoveOrderSpec {
    pub action: &'static str,
    pub short: &'static str,
    pub code: u64,
}

pub const BAND_MOVE_SPECS: [MoveOrderSpec; 8] = [
    MoveOrderSpec { action: "party_move_here", short: "Move", code: 0 },
    MoveOrderSpec { action: "party_follow", short: "Follow", code: 1 },
    MoveOrderSpec { action: "party_advance", short: "Advance", code: 2 },
    MoveOrderSpec { action: "band_charge", short: "Charge", code: 3 },
    MoveOrderSpec { action: "band_hold", short: "Hold", code: 4 },
    MoveOrderSpec { action: "band_fallback", short: "Fallback", code: 5 },
    MoveOrderSpec { action: "band_flank", short: "Flank", code: 6 },
    MoveOrderSpec { action: "band_loot", short: "Loot", code: 7 },
];

pub fn format_player_identity(name: &str, kind: &str) -> String {
    let sp = title_case(kind);
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("you") || trimmed.eq_ignore_ascii_case(&sp) {
        sp
    } else {
        format!("{trimmed} · {sp}")
    }
}

fn skill_bar_color(skill: sim::skills::Skill) -> Color {
    match skill {
        sim::skills::Skill::Athletics => Color::srgb_u8(110, 206, 245),
        sim::skills::Skill::Strength => Color::srgb_u8(236, 134, 92),
        sim::skills::Skill::Climbing => Color::srgb_u8(142, 214, 132),
        sim::skills::Skill::Stealth => Color::srgb_u8(164, 152, 240),
        sim::skills::Skill::Foraging => Color::srgb_u8(238, 198, 92),
        sim::skills::Skill::Construction => Color::srgb_u8(122, 214, 196),
        sim::skills::Skill::Combat => Color::srgb_u8(236, 98, 98),
    }
}

pub fn card_actions(s: &sim::Sim, k: usize) -> Vec<(String, sim::act::Command, Color)> {
    use sim::act::Command;
    use sim::kingdom::{self, CampaignKind, Diplomacy, Rank};
    let Some(p) = s.player else { return vec![] };
    let a = &s.agents[p];
    if a.body.t.person || k >= s.kingdoms.len() {
        return vec![];
    }
    let mut out = Vec::new();
    if kingdom::can_join(s, p, k) {
        out.push(("Join".into(), Command::JoinKingdom(k), COL_OK));
    }
    if a.kingdom == Some(k) {
        out.push(("Leave".into(), Command::LeaveKingdom, COL_MUTED));
    }
    if let Some(my_k) = a.kingdom.filter(|&mk| mk != k) {
        if kingdom::can_start(s, p, CampaignKind::Skirmish, k) {
            out.push(("Skirmish".into(), Command::StartCampaign { kind: CampaignKind::Skirmish, target: k }, COL_DANGER));
        }
        if kingdom::can_start(s, p, CampaignKind::Raid, k) {
            out.push(("Raid".into(), Command::StartCampaign { kind: CampaignKind::Raid, target: k }, COL_WARN));
        }
        if a.rank == Rank::Ruler {
            let cur = kingdom::diplomacy_of(s, my_k, k);
            for (st, lbl, col) in [
                (Diplomacy::Peace, "Peace", COL_OK),
                (Diplomacy::Tense, "Tense", COL_WARN),
                (Diplomacy::War, "War", COL_DANGER),
            ] {
                if st != cur {
                    out.push((lbl.into(), Command::SetDiplomacy { target: k, state: st }, col));
                }
            }
        }
    }
    out.truncate(MAX_CARD_ACTIONS);
    out
}

struct KingdomSlotEntities {
    card: Entity,
    swatch: Entity,
    name: Entity,
    you_pill: Entity,
    dip_pill: Entity,
    dip_text: Entity,
    stats: Entity,
    actions_row: Entity,
    action_btns: [(Entity, Entity); MAX_CARD_ACTIONS],
}

#[derive(Resource)]
pub struct OverlayHandles {
    vitals_root: Entity,
    subtitle_wrap: Entity,
    subtitle_pill: Entity,
    subtitle_text: Entity,
    vital_icons: [Entity; 4],
    trend_arrows: [Entity; 4],
    bar_tracks: [Entity; 4],
    bars: [Entity; 4],
    bar_trails: [Entity; 4],
    state_icons_row: Entity,
    sneak_icon: Entity,
    cargo: Entity,
    cargo_icon: Entity,
    cargo_text: Entity,
    suspicion_wrap: Entity,
    suspicion_arc: Entity,
    suspicion_eye: Entity,
    flash: Entity,
    threat_edges: [Entity; 4],
    screen: Entity,
    screen_title: Entity,
    screen_sub: Entity,
    screen_close: Entity,
    screen_footer: Entity,
    pause_rows: [(Entity, Entity, Entity, Entity); MAX_PAUSE_ROWS],
    prompt_layer: Entity,
    actions: [(Entity, Entity, Entity, Entity, Entity); MAX_ACTION_PROMPTS],
    kingdom_panel: Entity,
    kingdom_sub: Entity,
    player_banner: Entity,
    char_name: Entity,
    char_rank_pill: Entity,
    char_rank_text: Entity,
    char_meta: Entity,
    player_banner_text: Entity,
    skill_bars: [(Entity, Entity, Entity); 7],
    kingdom_slots: Vec<KingdomSlotEntities>,
    chronicle_block: Entity,
    chronicle_text: Entity,
    tactical_dock: Entity,
    tactical_summary: Entity,
    band_group_btns: [(Entity, Entity, Entity); 3],
    band_move_btns: [(Entity, Entity, Entity); 8],
    band_form_key: Entity,
    band_form_btns: [(Entity, Entity); 4],
    band_stance_key: Entity,
    band_stance_btns: [(Entity, Entity); 2],
}

pub fn vitals(v: &sim::mind::needs::Vitals) -> [(&'static str, f64); 4] {
    [("Health", v.health), ("Stamina", v.stamina), ("Fed", 1.0 - v.hunger), ("Watered", 1.0 - v.thirst)]
}

pub fn classify_damage(
    drop: f64,
    now: f64,
    hurt_acc: &mut f64,
    last_attrition_at: &mut f64,
) -> Option<(f64, f32)> {
    if drop <= 0.0 {
        return None;
    }
    if drop >= 0.015 {
        *hurt_acc = 0.0;
        return Some(((drop * 4.5).clamp(0.45, 1.0), 0.85));
    }
    *hurt_acc += drop;
    if *hurt_acc >= 0.05 && now - *last_attrition_at >= 5.0 {
        *hurt_acc = 0.0;
        *last_attrition_at = now;
        return Some((0.35, 0.35));
    }
    None
}

