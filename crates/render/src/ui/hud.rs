//! The readout in the window's corner: what is here (place, street, lot, building, compass
//! direction, zoom/recording/cutaway/cursor state, time and fps), the debug overlay (coordinates,
//! triangles, draw calls, exposure), notices, and the centred modal overlay for settings and the
//! controls reference (F1). The window's title names the place too.

use super::cutaway::Cutaway;
use super::settings::Settings;
use super::video::Recording;
use super::UiDef;
use crate::audio;
use crate::camera::controls::View;
use crate::camera::zoom::Zoom;
use crate::camera::{Cam, Mode};
use crate::defs::Defs;
use crate::light::{Conditions, Lighting};
use crate::stream::stats::Stats;
use crate::TheMap;
use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use map::schema::Map;
use render_kit::plane::{inside, line_near};

/// what the map has where the camera stands
#[derive(Debug, Default, PartialEq)]
pub struct Here {
    pub lat: f64,
    pub lon: f64,
    pub street: String,
    pub lot: String,
    pub building: String,
}

pub fn here(map: &Map, x: f64, y: f64) -> Here {
    let p = [x, y];
    let (lat, lon) = map::proj::Proj::new(map.meta.lat, map.meta.lon).inv(geo::Coord { x, y });
    let street = map.streets.iter().filter(|s| !s.name.is_empty()).filter_map(|s| line_near(&s.line, p).map(|(d, _, _)| (d, &s.name))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, n)| n.clone()).unwrap_or_default();
    let lot = map.lots.iter().find(|l| inside(&l.rings, p)).map(|l| format!("lot {} {}", l.id, l.land_use.trim())).unwrap_or_default();
    let building = map
        .buildings
        .iter()
        .find(|b| inside(&b.rings, p))
        .map(|b| {
            let year = b.year.map(|y| format!(", built {y}")).unwrap_or_default();
            let used = if b.use_.is_empty() { String::new() } else { format!(", {}", b.use_) };
            format!("building {} {}: {} storeys, {} m{year}{used}", b.id, b.kind, b.levels, b.eave)
        })
        .unwrap_or_default();
    Here { lat, lon, street, lot, building }
}

pub fn mode_name(cam: &Cam, mode: Mode) -> &'static str {
    match (cam.top, mode) {
        (Some(_), _) => "top",
        (None, Mode::Walk) => "walk",
        (None, Mode::Third) => "third person",
        (None, Mode::Fly) => "fly",
    }
}

/// 8-point cardinal compass label for a bearing in degrees (0 = N, 90 = E)
pub fn compass(yaw: f64) -> &'static str {
    const DIRS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let idx = ((yaw.rem_euclid(360.0) + 22.5) / 45.0).floor() as usize % 8;
    DIRS[idx]
}

/// formats decimal hours (0..24) cleanly as HH:MM
pub fn format_hour(h: f64) -> String {
    let total_min = (h.rem_euclid(24.0) * 60.0).floor() as u32 % (24 * 60);
    format!("{:02}:{:02}", total_min / 60, total_min % 60)
}

/// a line shown for a while (saved screenshots and marks)
#[derive(Resource, Default)]
pub struct Notice {
    pub text: String,
    pub until: f64,
}

#[derive(Component)]
pub struct Readout;

#[derive(Component)]
pub struct Screen;

#[derive(Component)]
pub struct ScreenText;

#[derive(Component)]
pub struct Reticle;

#[derive(Resource, Default)]
pub struct Debug(pub bool);

#[derive(Resource, Default)]
pub struct Help(pub bool);

/// whether the corner HUD (readout, minimap, play bars) is shown; toggled by the `hud` key
#[derive(Resource)]
pub struct HudVisible(pub bool);

impl Default for HudVisible {
    fn default() -> Self {
        HudVisible(true)
    }
}

pub fn scrim() -> BackgroundColor {
    BackgroundColor(Color::srgba_u8(4, 6, 10, 128))
}

pub fn text(d: &UiDef, s: &str) -> impl Bundle {
    (Text::new(s), TextFont { font_size: FontSize::Px(d.font_size as f32), ..default() }, TextColor(Color::srgb_u8(d.text[0], d.text[1], d.text[2])))
}

pub fn panel(d: &UiDef) -> BackgroundColor {
    BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], (d.panel_alpha * u8::MAX as f64) as u8))
}

pub fn border(d: &UiDef) -> Color {
    Color::srgb_u8(d.border[0], d.border[1], d.border[2])
}

/// controls reference text built dynamically from the player's current bindings
pub fn help_text(s: &Settings, play_mode: bool) -> String {
    let k = |a: &str| s.label(a);
    let mut lines = vec![
        format!("controls (Esc or {} closes)", k("help")),
        format!("move: {}/{}/{}/{} · run: {} · fly up/down: {}/{}", k("forward"), k("left"), k("back"), k("right"), k("run"), k("up"), k("down")),
        format!("look: drag mouse (L/R) or double-click · top view: L-drag pan, R-drag rotate · turn: {}/{} · zoom: wheel (middle-click reset)", k("turn_left"), k("turn_right")),
        format!("camera: {} cycle · {} fly · {} top · {} cutaway · {}/Shift+{} viewpoints · {} markers", k("mode"), k("fly"), k("top"), k("cutaway"), k("view"), k("view"), k("markers")),
        format!("interface: {} or click map · {} settings · {} hide HUD · {} fullscreen · {} debug · {} shot · {} mark · {} record", k("map"), k("settings"), k("hud"), k("fullscreen"), k("debug"), k("screenshot"), k("mark"), k("record")),
    ];
    if play_mode {
        lines.push(format!("play: click ground/map move · 0-4 speed · Tab/Shift+Tab follow · {} pause · {}/{} save/load", k("pause"), k("save"), k("load")));
        lines.push(format!("actions: {} use · {} knock · {} carry · {} scent · {} call · {} swipe · {} greet · {} jump · {} sneak ({})", k("use"), k("knock"), k("carry"), k("scent"), k("call"), k("swipe"), k("greet"), k("jump"), k("sneak"), k("sneak_toggle")));
        lines.push(format!("world: {} drop · {} skip time · {} reach overlay", k("drop"), k("skip"), k("reach")));
    }
    lines.join("\n")
}

pub fn spawn(mut commands: Commands, defs: Res<Defs>) {
    let d = &defs.ui;
    let m = Val::Px(d.margin as f32);
    let b = UiRect::all(Val::Px(d.border_px as f32));
    commands.spawn((Node { position_type: PositionType::Absolute, left: m, top: m, max_width: Val::Percent(56.0), padding: UiRect::all(m), border: b, ..default() }, BorderColor::all(border(d)), panel(d), text(d, ""), GlobalZIndex(super::Z_HUD), Readout));
    // subtle center reticle shown only while mouse capture is locked
    let full = Node { position_type: PositionType::Absolute, left: Val::Px(0.0), right: Val::Px(0.0), top: Val::Px(0.0), bottom: Val::Px(0.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, display: Display::None, ..default() };
    commands.spawn((full.clone(), GlobalZIndex(super::Z_HUD), Reticle, Pickable::IGNORE)).with_children(|c| {
        c.spawn((
            Node { width: Val::Px(6.0), height: Val::Px(6.0), border: UiRect::all(Val::Px(1.0)), border_radius: BorderRadius::MAX, ..default() },
            BackgroundColor(Color::srgba_u8(245, 245, 240, 210)),
            BorderColor::all(Color::srgba_u8(10, 12, 16, 200)),
            Pickable::IGNORE,
        ));
    });
    // centred modal screen (settings or controls help) over a subtle dark scrim, hidden until opened
    commands.spawn((full, scrim(), GlobalZIndex(super::Z_MODAL), Screen)).with_children(|c| {
        c.spawn((Node { max_width: Val::Percent(92.0), padding: UiRect::all(m), border: b, ..default() }, BorderColor::all(border(d)), panel(d), text(d, ""), ScreenText));
    });
}

#[derive(SystemParam)]
pub struct HudState<'w> {
    view: Res<'w, View>,
    map: Res<'w, TheMap>,
    defs: Res<'w, Defs>,
    settings: Res<'w, Settings>,
    lighting: Res<'w, Lighting>,
    conditions: Res<'w, Conditions>,
    stats: Res<'w, Stats>,
    diag: Res<'w, DiagnosticsStore>,
    notice: Res<'w, Notice>,
    debug: Res<'w, Debug>,
    help: Res<'w, Help>,
    hud_visible: Res<'w, HudVisible>,
    cut: Res<'w, Cutaway>,
    rec: Res<'w, Recording>,
    plan: Option<Res<'w, super::minimap::Plan>>,
    zoom: Option<Res<'w, Zoom>>,
    play: Option<Res<'w, crate::play::Play>>,
    time: Res<'w, Time<Real>>,
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    s: HudState,
    mut cached_here: Local<Option<(f64, f64, Here)>>,
    mut readout: Query<(&mut Node, &mut Text), (With<Readout>, Without<ScreenText>, Without<Screen>, Without<Reticle>)>,
    mut reticle: Query<&mut Node, (With<Reticle>, Without<Readout>, Without<Screen>)>,
    mut screen: Query<&mut Node, (With<Screen>, Without<Readout>, Without<Reticle>)>,
    mut screen_text: Query<&mut Text, (With<ScreenText>, Without<Readout>)>,
    mut window: Query<&mut Window>,
) {
    let c = &s.view.cam;
    let refresh = cached_here.as_ref().is_none_or(|(hx, hy, _)| (c.x - hx).hypot(c.y - hy) >= 0.25);
    if refresh {
        *cached_here = Some((c.x, c.y, here(&s.map.0, c.x, c.y)));
    }
    let h = &cached_here.as_ref().unwrap().2;
    let eye = c.eye(s.defs.camera.top_height);
    let fps = s.diag.get(&FrameTimeDiagnosticsPlugin::FPS).and_then(|f| f.smoothed()).unwrap_or(0.0);
    let mut badges: Vec<String> = vec![s.map.0.meta.label.clone(), mode_name(c, s.view.mode).to_string(), format!("{} {:.0}°", compass(c.yaw), c.yaw)];
    if let Some(z) = s.zoom.as_ref().filter(|z| z.current > 1.02 && c.top.is_none()) {
        badges.push(format!("{:.1}x", z.current));
    }
    if s.cut.on && s.view.mode == Mode::Third && c.top.is_none() {
        badges.push("cutaway".into());
    }
    if s.settings.volume <= 0.001 {
        badges.push("muted".into());
    }
    if s.view.captured {
        badges.push("mouse locked".into());
    }
    if let Some(secs) = s.rec.elapsed(s.time.elapsed_secs_f64()) {
        let total = secs as u64;
        badges.push(format!("REC {}:{:02}", total / 60, total % 60));
    }
    let mut lines = vec![badges.join(" · ")];
    let place: Vec<String> = [h.street.clone(), h.lot.clone(), h.building.clone()].into_iter().filter(|x| !x.is_empty()).collect();
    if !place.is_empty() {
        lines.push(place.join(" · "));
    }
    let l = &*s.lighting;
    let (day, hour) = match s.play.as_ref() {
        Some(p) => (p.sim_day_of_year(), p.sim_hour()),
        None => (s.conditions.time.day, s.conditions.time.hour(s.map.0.meta.lon)),
    };
    lines.push(format!("day {day} · {} · {} · {:.0} fps", format_hour(hour), s.conditions.weather.name, fps));
    if s.debug.0 {
        lines.push(format!("x {:.1} y {:.1} z {:.1} m · {:.6}, {:.6} · sun {:.1}°", c.x, c.y, eye[2], h.lat, h.lon, l.elevation));
        lines.push(s.stats.line(&s.defs.stream));
        lines.push(format!("daylight {:.0} lux · EV100 {:.2} · lamps {}", l.daylight_lux, l.ev100, if l.lamps_on { "on" } else { "off" }));
    }
    if s.time.elapsed_secs_f64() < s.notice.until {
        lines.push(s.notice.text.clone());
    }
    lines.push(format!("{} controls · {} HUD · {} settings · {} map", s.settings.label("help"), s.settings.label("hud"), s.settings.label("settings"), s.settings.label("map")));
    let big_map = s.plan.as_ref().is_some_and(|p| p.big);
    let readout_str = lines.join("\n");
    let readout_disp = if s.hud_visible.0 && !big_map { Display::Flex } else { Display::None };
    for (mut n, mut t) in &mut readout {
        if n.display != readout_disp {
            n.display = readout_disp;
        }
        if t.0 != readout_str {
            t.0 = readout_str.clone();
        }
    }
    if let Ok(mut w) = window.single_mut() {
        let title = [s.map.0.meta.label.as_str(), &h.street, &h.lot, mode_name(c, s.view.mode)].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        if w.title != title {
            w.title = title;
        }
    }
    let show_screen = s.settings.open || s.help.0;
    let play_blocked = s.play.as_ref().is_some_and(|p| p.blocking_overlay());
    let show_reticle = s.hud_visible.0 && s.view.captured && c.top.is_none() && !show_screen && !big_map && !play_blocked;
    let ret_disp = if show_reticle { Display::Flex } else { Display::None };
    for mut node in &mut reticle {
        if node.display != ret_disp {
            node.display = ret_disp;
        }
    }
    let scr_disp = if show_screen { Display::Flex } else { Display::None };
    for mut node in &mut screen {
        if node.display != scr_disp {
            node.display = scr_disp;
        }
    }
    if s.settings.open {
        let all = s.settings.lines(&s.defs);
        let ordered = s.settings.ordered_keys();
        let vis = s.defs.ui.settings_visible.max(1).min(all.len().max(1));
        let top = s.settings.scroll.min(all.len().saturating_sub(vis));
        let end = (top + vis).min(all.len());
        let mut out = vec![format!("settings ({}/{} · arrows/wheel move · left/right adjust · Enter rebind · Del reset · Esc close)", s.settings.line + 1, all.len())];
        if top > 0 {
            out.push(format!("  ↑ {} more", top));
            if super::settings::section_before(top, &ordered).is_none() {
                out.push(format!("— {} —", super::settings::section_of(top, &ordered)));
            }
        }
        for (i, (k, v)) in all.iter().enumerate().skip(top).take(end - top) {
            if let Some(sec) = super::settings::section_before(i, &ordered) {
                out.push(format!("— {sec} —"));
            }
            out.push(format!("{} {k}: {v}", if i == s.settings.line { ">" } else { " " }));
        }
        if end < all.len() {
            out.push(format!("  ↓ {} more", all.len() - end));
        }
        let body = out.join("\n");
        for mut t in &mut screen_text {
            if t.0 != body {
                t.0 = body.clone();
            }
        }
    } else if s.help.0 {
        let txt = help_text(&s.settings, s.play.is_some());
        for mut t in &mut screen_text {
            if t.0 != txt {
                t.0 = txt.clone();
            }
        }
    }
}

pub fn toggle_debug(keys: Res<ButtonInput<KeyCode>>, settings: Res<Settings>, help: Res<Help>, mut debug: ResMut<Debug>, mut sound: MessageWriter<audio::Play>) {
    if !super::modal_open(&settings, Some(&help)) && settings.keys.get("debug").is_some_and(|k| keys.just_pressed(*k)) {
        debug.0 = !debug.0;
        sound.write(audio::Play::ui("click"));
    }
}

pub fn toggle_help(keys: Res<ButtonInput<KeyCode>>, settings: Res<Settings>, mut help: ResMut<Help>, mut sound: MessageWriter<audio::Play>) {
    if !settings.open && !settings.closed_frame && settings.keys.get("help").is_some_and(|k| keys.just_pressed(*k)) {
        help.0 = !help.0;
        sound.write(audio::Play::ui(if help.0 { "ui_open" } else { "ui_close" }));
    }
}

pub fn toggle_hud(keys: Res<ButtonInput<KeyCode>>, settings: Res<Settings>, help: Res<Help>, mut hud: ResMut<HudVisible>, mut sound: MessageWriter<audio::Play>) {
    if !super::modal_open(&settings, Some(&help)) && settings.keys.get("hud").is_some_and(|k| keys.just_pressed(*k)) {
        hud.0 = !hud.0;
        sound.write(audio::Play::ui("click"));
    }
}
