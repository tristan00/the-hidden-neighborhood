//! The readout in the window's corner: what is here (position, latitude and longitude, the street,
//! the lot, the building with its storeys, year and use), the camera mode, the render time and the
//! sun, frames per second; the debug overlay (triangles, draw calls, exposure); notices; and the
//! settings screen. The window's title names the place too.

use super::settings::Settings;
use super::UiDef;
use crate::camera::controls::View;
use crate::camera::{Cam, Mode};
use crate::defs::Defs;
use crate::light::{Conditions, Lighting};
use crate::stream::stats::Stats;
use crate::TheMap;
use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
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

#[derive(Resource, Default)]
pub struct Debug(pub bool);

pub fn text(d: &UiDef, s: &str) -> impl Bundle {
    (Text::new(s), TextFont { font_size: FontSize::Px(d.font_size as f32), ..default() }, TextColor(Color::srgb_u8(d.text[0], d.text[1], d.text[2])))
}

pub fn panel(d: &UiDef) -> BackgroundColor {
    BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], (d.panel_alpha * u8::MAX as f64) as u8))
}

pub fn spawn(mut commands: Commands, defs: Res<Defs>) {
    let d = &defs.ui;
    let m = Val::Px(d.margin as f32);
    commands.spawn((Node { position_type: PositionType::Absolute, left: m, top: m, padding: UiRect::all(m), ..default() }, panel(d), text(d, ""), Readout));
    // the settings screen: centred over the whole window, hidden until opened
    let whole = Node { position_type: PositionType::Absolute, left: Val::Px(0.0), right: Val::Px(0.0), top: Val::Px(0.0), bottom: Val::Px(0.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, display: Display::None, ..default() };
    commands.spawn((whole, Screen)).with_children(|c| {
        c.spawn((Node { padding: UiRect::all(m), ..default() }, panel(d), text(d, ""), ScreenText));
    });
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    view: Res<View>,
    map: Res<TheMap>,
    defs: Res<Defs>,
    settings: Res<Settings>,
    lighting: Res<Lighting>,
    conditions: Res<Conditions>,
    stats: Res<Stats>,
    diag: Res<DiagnosticsStore>,
    notice: Res<Notice>,
    debug: Res<Debug>,
    time: Res<Time<Real>>,
    mut readout: Query<&mut Text, (With<Readout>, Without<ScreenText>)>,
    mut screen: Query<&mut Node, With<Screen>>,
    mut screen_text: Query<&mut Text, (With<ScreenText>, Without<Readout>)>,
    mut window: Query<&mut Window>,
) {
    let c = &view.cam;
    let h = here(&map.0, c.x, c.y);
    let eye = c.eye(defs.camera.top_height);
    let fps = diag.get(&FrameTimeDiagnosticsPlugin::FPS).and_then(|f| f.smoothed()).unwrap_or(0.0);
    let mut lines = vec![
        format!("{} · {}", map.0.meta.label, mode_name(c, view.mode)),
        format!("x {:.1} y {:.1} z {:.1} m · bearing {:.0} · {:.6}, {:.6}", c.x, c.y, eye[2], c.yaw, h.lat, h.lon),
    ];
    lines.extend([h.street.clone(), h.lot.clone(), h.building.clone()].into_iter().filter(|s| !s.is_empty()));
    let l = &*lighting;
    lines.push(format!("day {} · {:.2} h solar · {} · sun {:.1} up · {:.0} fps", conditions.time.day, conditions.time.hour(map.0.meta.lon), conditions.weather.name, l.elevation, fps));
    if debug.0 {
        lines.push(stats.line(&defs.stream));
        lines.push(format!("daylight {:.0} lux · EV100 {:.2} · lamps {}", l.daylight_lux, l.ev100, if l.lamps_on { "on" } else { "off" }));
    }
    if time.elapsed_secs_f64() < notice.until {
        lines.push(notice.text.clone());
    }
    for mut t in &mut readout {
        t.0 = lines.join("\n");
    }
    if let Ok(mut w) = window.single_mut() {
        let title = [map.0.meta.label.as_str(), &h.street, &h.lot, mode_name(c, view.mode)].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        if w.title != title {
            w.title = title;
        }
    }
    for mut node in &mut screen {
        node.display = if settings.open { Display::Flex } else { Display::None };
    }
    if settings.open {
        let rows: Vec<String> = settings.lines(&defs).iter().enumerate().map(|(i, (k, v))| format!("{} {k}: {v}", if i == settings.line { ">" } else { " " })).collect();
        for mut t in &mut screen_text {
            t.0 = format!("settings (arrows change, Enter rebinds)\n{}", rows.join("\n"));
        }
    }
}

pub fn toggle_debug(keys: Res<ButtonInput<KeyCode>>, settings: Res<Settings>, mut debug: ResMut<Debug>) {
    if settings.keys.get("debug").is_some_and(|k| keys.just_pressed(*k)) {
        debug.0 = !debug.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::{Building, Lot, Street};

    #[test]
    fn names_what_is_here() {
        map::defs::init(&map::defs::test_root());
        let mut map = Map::default();
        map.meta.lat = 45.0;
        map.meta.lon = 4.0;
        map.streets.push(Street { name: "Test Street".into(), class: "residential".into(), line: vec![[-50.0, 0.0], [50.0, 0.0]], ..Default::default() });
        let ring = vec![vec![[0.0, 5.0], [20.0, 5.0], [20.0, 25.0], [0.0, 25.0], [0.0, 5.0]]];
        map.lots.push(Lot { id: 7, rings: ring.clone(), land_use: "HOUSE".into(), ..Default::default() });
        map.buildings.push(Building { id: 3, kind: "house".into(), rings: ring, levels: 2.0, eave: 6.0, year: Some(1931), ..Default::default() });
        let h = here(&map, 10.0, 10.0);
        assert_eq!(h.street, "Test Street");
        assert_eq!(h.lot, "lot 7 HOUSE");
        assert!(h.building.contains("building 3 house: 2 storeys") && h.building.contains("1931"), "{}", h.building);
        assert!((h.lat - 45.0).abs() < 1e-3 && h.lat > 45.0 && h.lon > 4.0);
        assert_eq!(here(&map, 100.0, 100.0).lot, "");
        assert_eq!(mode_name(&Cam::at(0.0, 0.0, 0.0, 0.0, 1.6), Mode::Third), "third person");
    }
}
