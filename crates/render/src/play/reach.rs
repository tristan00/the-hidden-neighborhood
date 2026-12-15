//! The reach overlay and roster ledger (GAM312), on the reach key: where the player's body can get
//! from where it stands, by the game's own rules (game/route/reach.rs: the walk grid's parts joined
//! by the route links the body can use), each route node marked reached or not by what it stands
//! on (ground, roof, fence top, tree); and a ledger of every body of the game (game/body.rs): its
//! mass-free measures (squeeze, hop, take-off jump, drop), what it climbs, and how much of the map
//! it reaches from the player's place (ground m2, roofs). Built when the key is first pressed.

use super::Play;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::ui::settings::Settings;
use anyhow::Result;
use bevy::prelude::*;
use game::grid::pass::Walker;
use game::grid::Grid;
use game::route::reach::Reach;
use map::game::GameLayer;
use map::schema::Map;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Resource, Default)]
pub struct Overlay {
    pub on: bool,
    /// per route node: reached by the player's body
    pub nodes: Vec<(Vec3, String, bool)>,
    pub ledger: Vec<String>,
}

#[derive(Component)]
pub struct Ledger;

/// one body's reach from a point: the route nodes it reaches, the ground cells, the roofs
pub struct Reached {
    pub nodes: Vec<bool>,
    pub cells: usize,
    pub roofs: usize,
}

pub fn reached(map: &Map, layer: &GameLayer, g: &Grid, private: &[bool], b: &game::body::Body, from: [f64; 2], snap: f64) -> Reached {
    let route = &layer.route;
    let w = Walker::new(g, b, map, private);
    let mut r = Reach::new(&w, route, snap);
    let Some(start) = game::path::nearest(&w, from, snap).and_then(|k| r.of_cell(k)) else { return Reached { nodes: vec![false; route.nodes.len()], cells: 0, roofs: 0 } };
    let nodes: Vec<bool> = (0..route.nodes.len()).map(|n| r.of_node(n) == start).collect();
    let cells = (0..g.f.len()).filter(|k| r.of_cell(*k) == Some(start)).count();
    let roofs: BTreeSet<&str> = route.nodes.iter().zip(&nodes).filter(|(n, on)| **on && n.kind == "roof").map(|(n, _)| n.from.as_str()).collect();
    Reached { nodes, cells, roofs: roofs.len() }
}

fn build(play: &Play, kind: &str) -> Result<Overlay> {
    let s = &play.rec.sim;
    let (map, layer) = (&s.map, &s.layer);
    let from = s.player.map(|i| s.agents[i].body.p).unwrap_or_default();
    let g = Grid::build(map)?;
    let private = game::access::private_lots(map)?;
    let snap = game::path::pd()?.snap;
    let bodies = game::body::all()?;
    let cell_m2 = g.f.cell * g.f.cell;
    let mut ledger = vec![];
    let mut mine = None;
    for (name, b) in &bodies {
        let r = reached(map, layer, &g, &private, b, from, snap);
        ledger.push(format!(
            "{name}: squeeze {:.2} m, hop {:.2} m, jump {:.1} m, drop {:.1} m, climbs {} -> ground {:.0} m2, {} roofs",
            b.width,
            b.hop,
            b.jump,
            b.drop,
            if b.climbs.is_empty() { "nothing".into() } else { b.climbs.join(", ") },
            r.cells as f64 * cell_m2,
            r.roofs
        ));
        if name == kind || sim::mind::traits::kind_for(name).as_deref() == Some(kind) {
            mine = Some(r);
        }
    }
    let mine = mine.ok_or_else(|| anyhow::anyhow!("no body {kind} in defs/game"))?;
    let nodes = layer.route.nodes.iter().zip(mine.nodes).map(|(n, on)| (to_bevy([n.p[0], n.p[1], n.z]), n.kind.clone(), on)).collect();
    Ok(Overlay { on: true, nodes, ledger })
}

pub fn spawn(mut commands: Commands, defs: Res<Defs>, fonts: Res<crate::ui::UiFonts>) {
    let d = &defs.ui;
    let m = Val::Px(d.margin as f32);
    let b = UiRect::all(Val::Px(d.border_px as f32));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: m,
            bottom: m,
            max_width: Val::Px(460.0),
            padding: UiRect::axes(Val::Px(14.0), Val::Px(10.0)),
            border: b,
            border_radius: BorderRadius::all(Val::Px(crate::ui::RADIUS_CARD)),
            display: Display::None,
            ..default()
        },
        crate::ui::card_border(d),
        crate::ui::panel_bg(d),
        Text::new(""),
        fonts.font_regular((d.font_size - 1.5).max(11.5) as f32),
        TextColor(crate::ui::text_color(d)),
        GlobalZIndex(crate::ui::Z_HUD),
        Ledger,
    ));
}

#[allow(clippy::too_many_arguments)]
pub fn keys(
    input: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    help: Option<Res<crate::ui::hud::Help>>,
    hud_visible: Option<Res<crate::ui::hud::HudVisible>>,
    plan: Option<Res<crate::ui::minimap::Plan>>,
    defs: Res<Defs>,
    play: Res<Play>,
    mut overlay: ResMut<Overlay>,
    mut ledger: Query<(&mut Node, &mut Text), With<Ledger>>,
    mut notice: ResMut<crate::ui::hud::Notice>,
    mut sound: MessageWriter<crate::audio::Play>,
    time: Res<Time<Real>>,
) {
    let modal = crate::ui::modal_open(&settings, help.as_deref()) || play.blocking_overlay();
    if !modal && settings.keys.get("reach").is_some_and(|k| input.just_pressed(*k)) {
        if overlay.on {
            overlay.on = false;
            sound.write(crate::audio::Play::ui("ui_close"));
        } else {
            let kind = play.rec.sim.player.map(|i| play.rec.sim.agents[i].body.t.kind.clone()).unwrap_or_default();
            match build(&play, &kind) {
                Ok(o) => {
                    *overlay = o;
                    sound.write(crate::audio::Play::ui("ui_open"));
                }
                Err(e) => {
                    sound.write(crate::audio::Play::ui("ui_deny"));
                    *notice = crate::ui::hud::Notice { text: format!("no reach: {e:#}"), until: time.elapsed_secs_f64() + defs.ui.notice_s };
                }
            }
        }
    }
    let show = overlay.on && !crate::ui::hud_suppressed(hud_visible.as_deref(), &settings, help.as_deref(), plan.as_deref(), Some(&play));
    let body = if show { overlay.ledger.join("\n") } else { String::new() };
    for (mut n, mut t) in &mut ledger {
        let want = if show { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
        if t.0 != body {
            t.0 = body.clone();
        }
    }
}

/// a plate over each route node: reached or not, coloured by what it stands on
pub fn draw(overlay: Res<Overlay>, defs: Res<Defs>, mut gizmos: Gizmos) {
    if !overlay.on {
        return;
    }
    let d = &defs.play;
    let colours: BTreeMap<&str, [f32; 3]> = d.reach_colours.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    for (p, kind, on) in &overlay.nodes {
        let c = colours.get(kind.as_str()).or(colours.get("other")).copied().unwrap_or([1.0; 3]);
        let k = if *on { 1.0 } else { d.reach_dim };
        let iso = Isometry3d::new(*p + Vec3::Y * d.reach_lift, Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2));
        gizmos.circle(iso, d.reach_plate, Color::srgb(c[0] * k, c[1] * k, c[2] * k));
        if !*on {
            gizmos.cross(iso, d.reach_plate, Color::srgb(c[0] * k, c[1] * k, c[2] * k));
        }
    }
}
