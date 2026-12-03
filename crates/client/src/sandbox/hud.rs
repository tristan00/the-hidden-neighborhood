use bevy::prelude::*;
use sim::map::{MapData, Vec2 as MapVec2};
use sim::species::Species;

use crate::camera::FollowCamera;
use crate::drive::{self, Driver};
use crate::ui::style::{panel, panel_border, text, INK, INK_DIM, PANEL_BG, SMALL_SIZE, TEXT_SIZE, WARN};
use crate::Settings;

use super::{SandboxMap, SandboxPlayer, SandboxView, ScriptRun};

const KEYS_LINE: &str = "Mouse look  WASD move  Shift run  Ctrl sneak  Space jump/climb  Wheel zoom\nEsc menu  M map  Tab switch  G reach  L ledger  F3 detail  F4 mark  F10/F12 capture";
const FREE_CAM_BANNER: &str = "FREE CAMERA  -  WASD fly, Space/Ctrl up/down, F returns, C cycles";
const OVERLAY_PERIOD_S: f32 = 0.2;

#[derive(Component)]
pub(super) struct DebugOverlay;

#[derive(Component)]
pub(super) struct FreeCamBanner;

#[derive(Component)]
struct HudPanel;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum HudLine {
    Who,
    Verdict,
    Keys,
    Legend,
}

fn hud_node() -> Node {
    let mut n = panel();
    n.left = Val::Px(8.0);
    n.top = Val::Px(8.0);
    n.max_width = Val::Px(840.0);
    n
}

pub(super) fn spawn_hud(commands: &mut Commands, settings: &Settings, view: &SandboxView) {
    if !settings.game {
        commands
            .spawn((HudPanel, hud_node(), BackgroundColor(PANEL_BG), panel_border()))
            .with_children(|p| {
                p.spawn((HudLine::Who, Text::new(""), text(TEXT_SIZE, INK)));
                p.spawn((HudLine::Verdict, Text::new(""), text(SMALL_SIZE, WARN)));
                p.spawn((HudLine::Legend, Text::new(""), text(SMALL_SIZE, INK_DIM)));
                p.spawn((HudLine::Keys, Text::new(KEYS_LINE), text(SMALL_SIZE - 1.0, INK_DIM)));
            });
    }
    commands.spawn((
        DebugOverlay,
        Node { position_type: PositionType::Absolute, left: Val::Px(8.0), top: Val::Px(116.0), padding: UiRect::all(Val::Px(6.0)), ..default() },
        BackgroundColor(PANEL_BG),
        if view.debug { Visibility::Inherited } else { Visibility::Hidden },
        children![(Text::new(""), text(SMALL_SIZE, INK))],
    ));
    commands.spawn((
        FreeCamBanner,
        Node { position_type: PositionType::Absolute, bottom: Val::Px(8.0), width: Val::Percent(100.0), justify_content: JustifyContent::Center, ..default() },
        if view.free_cam() { Visibility::Inherited } else { Visibility::Hidden },
        children![(
            Node { padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)), ..default() },
            BackgroundColor(PANEL_BG),
            children![(Text::new(FREE_CAM_BANNER), text(TEXT_SIZE, WARN))],
        )],
    ));
}

pub fn overlay_text(fps: f32, pos: MapVec2, map: &MapData, species: Species, free_cam: Option<Vec3>) -> String {
    let cam = match free_cam {
        Some(c) => format!("camera FREE, {:.1} m up", c.y),
        None => "camera follow".to_string(),
    };
    format!("{}  {:.0} fps\npos {:.1}, {:.1} m\nmap {:.0} x {:.0} m ({})\n{cam}", species.data_id(), fps, pos.x, pos.y, map.width, map.height, map.name)
}

pub fn detail_text(d: &Driver) -> String {
    let t = d.traits();
    let mut s = format!(
        "{} | {:.1} kg, squeeze {:.1} cm, take-off {:.2} m/s, run {:.1} m/s, hop-up {:.2} m\nmode {:?}, place {}, z {:.2} m",
        d.me().who.name, t.mass_kg, t.squeeze_cm, t.take_off_ms, t.run_ms, t.hop_up_m(), d.body.mode, d.place.name(), d.body.pos.z
    );
    for l in d.log.iter().rev().take(6).rev() {
        s.push('\n');
        s.push_str(l);
    }
    s
}

pub fn who_line(d: &Driver) -> String {
    format!("{}  |  {}  |  {}", d.me().who.name, d.me().who.species.replace('_', " "), d.place.name())
}

#[allow(clippy::type_complexity)]
pub(super) fn update_hud(
    driver: Res<Driver>,
    view: Res<SandboxView>,
    reach: Res<crate::reach_view::ReachState>,
    script: Option<Res<ScriptRun>>,
    settings: Res<Settings>,
    mut lines: Query<(&HudLine, &mut Text, &mut TextColor)>,
) {
    for (line, mut text, mut colour) in &mut lines {
        match line {
            HudLine::Who => {
                let want = who_line(&driver);
                if text.0 != want {
                    text.0 = want;
                }
            }
            HudLine::Verdict => {
                let fresh = driver.shown.as_ref().filter(|s| driver.clock - s.at <= drive::VERDICT_SHOWN_S);
                let want = fresh.map_or(String::new(), |s| s.text.clone());
                if text.0 != want {
                    text.0 = want;
                }
                let col = if fresh.is_none_or(|s| s.allowed) { Color::srgb(0.6, 0.95, 0.6) } else { WARN };
                if colour.0 != col {
                    colour.0 = col;
                }
            }
            HudLine::Legend => {
                let want = match (&script, reach.on) {
                    (Some(s), _) if !s.script.finished => format!("script: {}", s.script.leg().map_or("done", |l| l.stage)),
                    (_, true) => format!("reach view: blue = {} can get there, red = cannot", driver.me().who.name),
                    _ => crate::indoor::store_line(driver.world.map(), driver.pos(), driver.body.pos.z, settings.hour.unwrap_or(crate::lighting::DEFAULT_HOUR)).unwrap_or_default(),
                };
                if text.0 != want {
                    text.0 = want;
                }
            }
            HudLine::Keys => {
                let want = format!("{KEYS_LINE}  C camera: {}", view.mode.label());
                if text.0 != want {
                    text.0 = want;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update_overlay(
    time: Res<Time<Real>>,
    view: Res<SandboxView>,
    map: Res<SandboxMap>,
    settings: Res<Settings>,
    driver: Res<Driver>,
    player: Query<&SandboxPlayer>,
    cam: Query<&Transform, With<FollowCamera>>,
    mut banner: Query<&mut Visibility, (With<FreeCamBanner>, Without<DebugOverlay>)>,
    mut root: Query<(&mut Visibility, &Children), With<DebugOverlay>>,
    mut texts: Query<&mut Text>,
    mut fps: Local<f32>,
    mut acc: Local<f32>,
) {
    if let Ok(mut v) = banner.single_mut() {
        v.set_if_neq(if view.free_cam() { Visibility::Inherited } else { Visibility::Hidden });
    }
    let (Ok((mut vis, kids)), Ok(p)) = (root.single_mut(), player.single()) else { return };
    vis.set_if_neq(if view.debug { Visibility::Inherited } else { Visibility::Hidden });
    if !view.debug {
        *acc = OVERLAY_PERIOD_S;
        return;
    }
    let inst = 1.0 / time.delta_secs().max(1e-4);
    *fps = if *fps == 0.0 { inst } else { *fps + (inst - *fps) * 0.1 };
    *acc += time.delta_secs();
    if *acc < OVERLAY_PERIOD_S {
        return;
    }
    *acc = 0.0;
    let species = Species::ALL.into_iter().find(|s| s.data_id() == driver.me().who.species).unwrap_or(settings.species);
    let free = view.free_cam().then(|| cam.single().map(|c| c.translation).unwrap_or(Vec3::ZERO));
    let want = format!("{}\n{}\ncamera mode: {}", overlay_text(*fps, p.pos, &map.0, species, free), detail_text(&driver), view.mode.label());
    for kid in kids.iter() {
        if let Ok(mut t) = texts.get_mut(kid) {
            if t.0 != want {
                t.0 = want.clone();
            }
        }
    }
}
