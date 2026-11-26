//! Street-name signs say the real names of the streets that meet at them (`MapData::sign_names`, from the map
//! source through the describer and mapgen). The sign's plate is drawn by `world_mesh`; its words are a small label
//! over the plate, in screen space, for the few signs near the camera that are in view and not hidden behind a
//! building. Works in the main game (the session's map), the sandbox and the dev levels (the sandbox's map).

use bevy::prelude::*;
use sim::map::{MapData, PropKind, Vec2 as MapVec2};

use crate::camera::FollowCamera;
use crate::geom::to_bevy;
use crate::ui::style::{text, SMALL_SIZE};

/// Signs farther than this from the camera are not labelled.
const LABEL_RANGE_M: f32 = 22.0;
/// At most this many labels at once (nearest first).
const MAX_LABELS: usize = 4;

pub struct SignLabelsPlugin;

impl Plugin for SignLabelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_labels).add_systems(Update, place_labels);
    }
}

#[derive(Component)]
struct SignLabel(usize);

fn spawn_labels(mut commands: Commands) {
    for i in 0..MAX_LABELS {
        commands.spawn((
            SignLabel(i),
            Node { position_type: PositionType::Absolute, padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)), ..default() },
            // The plate's colour: green in North America, blue on the Continent, white with black in Britain.
            BackgroundColor(Color::srgb(0.10, 0.36, 0.22)),
            Visibility::Hidden,
            GlobalZIndex(0),
            children![(Text::new(""), text(SMALL_SIZE, Color::WHITE))],
        ));
    }
}

/// The map in play: the session's (main game) or the sandbox's (sandbox and dev levels).
fn map_of<'a>(session: &'a Option<Res<crate::session::Session>>, sandbox: &'a Option<Res<crate::sandbox::SandboxMap>>) -> Option<&'a MapData> {
    session.as_ref().map(|s| s.sim().map()).or_else(|| sandbox.as_ref().map(|m| &m.0))
}

fn place_labels(
    session: Option<Res<crate::session::Session>>,
    sandbox: Option<Res<crate::sandbox::SandboxMap>>,
    camera: Query<(&Camera, &GlobalTransform), With<FollowCamera>>,
    mut labels: Query<(&SignLabel, &mut Node, &mut Visibility, &mut BackgroundColor, &Children)>,
    mut texts: Query<&mut Text>,
) {
    let Some(map) = map_of(&session, &sandbox) else { return };
    let Ok((cam, cam_tf)) = camera.single() else { return };
    let eye = cam_tf.translation();
    let eye_map = MapVec2::new(eye.x, -eye.z);
    // Signs with words on them, nearest first.
    let mut near: Vec<(f32, Vec3, &str)> = map
        .sign_names
        .iter()
        .filter(|(p, _)| map.props.iter().any(|q| q.kind == PropKind::StreetSign && (q.pos.x - p.x).hypot(q.pos.y - p.y) < 0.05))
        .map(|(p, n)| ((p.x - eye_map.x).hypot(p.y - eye_map.y), to_bevy(*p, 2.75), n.as_str()))
        .filter(|(d, at, _)| *d <= LABEL_RANGE_M && !hidden(map, eye, *at))
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let plate = match map.region.as_str() {
        "na_east" | "na_west" => Color::srgb(0.10, 0.36, 0.22),
        "uk_ireland" | "au_east" | "au_south" | "nz" => Color::srgb(0.95, 0.95, 0.93),
        _ => Color::srgb(0.12, 0.22, 0.55),
    };
    let ink = if matches!(map.region.as_str(), "uk_ireland" | "au_east" | "au_south" | "nz") { Color::srgb(0.05, 0.05, 0.05) } else { Color::WHITE };
    for (l, mut node, mut vis, mut bg, children) in &mut labels {
        *vis = Visibility::Hidden;
        let Some((_, at, name)) = near.get(l.0) else { continue };
        let Ok(p) = cam.world_to_viewport(cam_tf, *at) else { continue };
        node.left = Val::Px(p.x - 4.0 * name.chars().count() as f32);
        node.top = Val::Px(p.y - 18.0);
        bg.0 = plate;
        *vis = Visibility::Inherited;
        for c in children.iter() {
            if let Ok(mut t) = texts.get_mut(c) {
                **t = name.to_string();
            }
        }
        let _ = ink;
    }
}

/// Whether a building stands between the camera and the sign (sampled every metre on the map).
fn hidden(map: &MapData, eye: Vec3, at: Vec3) -> bool {
    let (a, b) = (MapVec2::new(eye.x, -eye.z), MapVec2::new(at.x, -at.z));
    let d = (b.x - a.x).hypot(b.y - a.y);
    let n = d.ceil() as usize;
    (1..n).any(|k| {
        let t = k as f32 / n as f32;
        let p = MapVec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        let y = eye.y + (at.y - eye.y) * t;
        map.buildings.iter().any(|bd| y < bd.height && sim::map::point_in_polygon(p, &bd.footprint))
    })
}
