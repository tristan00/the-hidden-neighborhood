use super::Play;
use crate::camera::{from_bevy, to_bevy};
use crate::ui::hud::{Help, HudVisible};
use crate::ui::minimap::Plan;
use crate::ui::settings::Settings;
use crate::ui::{hud_suppressed, UiFonts};
use bevy::prelude::*;

const TAG_SLOTS: usize = 5;
const TAG_M: f64 = 12.0;
const TAG_LIFT_M: f64 = 0.3;
const TAG_FONT_PX: f32 = 12.5;
const TAG_CHAR_PX: f32 = 6.6;

#[derive(Component)]
pub struct NameTag(usize);

pub fn neighbours(sim: &sim::world::Sim, max: usize) -> Vec<(usize, [f64; 3])> {
    let Some(me) = sim.player else { return vec![] };
    let a = &sim.agents[me];
    let mut near: Vec<(f64, usize, [f64; 3])> = sim
        .agents
        .iter()
        .enumerate()
        .filter(|&(j, o)| {
            j != me
                && o.present
                && !o.sheltered
                && o.role.is_empty()
                && !o.body.t.person
                && !o.name.is_empty()
                && o.vitals.health > 0.0
                && o.body.indoor == a.body.indoor
        })
        .map(|(j, o)| (sim::geom::dist(o.body.p, a.body.p), j, [o.body.p[0], o.body.p[1], o.body.z + o.body.t.height + TAG_LIFT_M]))
        .filter(|&(d, j, _)| d <= TAG_M && sim.can_interact_agent(me, j, false))
        .collect();
    near.sort_by(|x, y| x.0.total_cmp(&y.0));
    near.into_iter().take(max).map(|(_, j, p)| (j, p)).collect()
}

pub fn camera_can_see(
    sim: &sim::world::Sim,
    walls: Option<&crate::camera::collide::Solids>,
    cam_pos: [f64; 3],
    agent_idx: usize,
) -> bool {
    let Some(o) = sim.agents.get(agent_idx) else { return false };
    let body_z = o.body.z + o.body.t.height * 0.5;
    let body_p = [o.body.p[0], o.body.p[1], body_z];
    if !sim.solids.opaque_clear([cam_pos[0], cam_pos[1]], cam_pos[2], o.body.p, body_z) {
        return false;
    }
    if let Some(w) = walls {
        if let Some(t) = w.ray(cam_pos, body_p) {
            if t < 0.96 {
                return false;
            }
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
pub fn tags(
    mut commands: Commands,
    play: Res<Play>,
    fonts: Option<Res<UiFonts>>,
    settings: Res<Settings>,
    hud: Option<Res<HudVisible>>,
    help: Option<Res<Help>>,
    plan: Option<Res<Plan>>,
    walls: Option<Res<crate::camera::controls::Walls>>,
    cams: Query<(&Camera, &GlobalTransform), (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    windows: Query<&Window>,
    defs: Res<crate::defs::Defs>,
    mut q: Query<(&NameTag, &mut Node, &mut Text, &mut Visibility)>,
) {
    if q.is_empty() {
        let Some(fonts) = fonts else { return };
        for k in 0..TAG_SLOTS {
            commands.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    padding: UiRect::axes(Val::Px(6.0), Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba_u8(8, 12, 18, 120)),
                Text::new(""),
                fonts.font_regular(TAG_FONT_PX),
                TextColor(Color::srgba_u8(236, 232, 214, 230)),
                Visibility::Hidden,
                Pickable::IGNORE,
                NameTag(k),
                DespawnOnExit(crate::AppState::Playing),
            ));
        }
        return;
    }
    let hidden = play.paused || hud_suppressed(hud.as_deref(), &settings, help.as_deref(), plan.as_deref(), Some(&play));
    let shown = if hidden { vec![] } else { neighbours(&play.rec.sim, TAG_SLOTS) };
    let cam = cams.iter().next();
    let ui_scale = settings.ui_scale.max(0.25) as f32;
    let (win_w, win_h) = windows
        .iter()
        .next()
        .map(|w| (w.width() as f64, w.height() as f64))
        .unwrap_or((1280.0, 720.0));
    let ui_w = win_w as f32 / ui_scale;
    let ui_h = win_h as f32 / ui_scale;
    let (mx, my, ms) = crate::ui::minimap::rect(win_w, win_h, ui_scale as f64, false, false, &defs.ui);
    let (mx, my, ms) = (mx as f32, my as f32, ms as f32);
    let walls_ref = walls.as_ref().map(|w| &w.0);
    for (tag, mut node, mut text, mut vis) in &mut q {
        let spot = shown.get(tag.0).and_then(|&(j, p)| {
            let (c, gt) = cam?;
            let cam_s = from_bevy(gt.translation());
            if !camera_can_see(&play.rec.sim, walls_ref, cam_s, j) {
                return None;
            }
            match c.world_to_viewport(gt, to_bevy(p)) {
                Ok(vp) => Some((j, vp / ui_scale)),
                Err(_) => None,
            }
        });
        let Some((j, at)) = spot else {
            if *vis != Visibility::Hidden {
                *vis = Visibility::Hidden;
            }
            continue;
        };
        let name = &play.rec.sim.agents[j].name;
        let w = name.chars().count() as f32 * TAG_CHAR_PX + 12.0;
        let left = (at.x - w * 0.5).round();
        let top = (at.y - 20.0).round();
        let h = 20.0;
        let out_of_view = left < 4.0 || top < 4.0 || left + w > ui_w - 4.0 || top + h > ui_h - 4.0;
        let hits_minimap = left + w > mx - 8.0 && left < mx + ms + 8.0 && top + h > my - 8.0 && top < my + ms + 28.0;
        if out_of_view || hits_minimap {
            if *vis != Visibility::Hidden {
                *vis = Visibility::Hidden;
            }
            continue;
        }
        if text.0 != *name {
            text.0 = name.clone();
        }
        let (lx, ty) = (Val::Px(left), Val::Px(top));
        if node.left != lx || node.top != ty {
            (node.left, node.top) = (lx, ty);
        }
        if *vis != Visibility::Inherited {
            *vis = Visibility::Inherited;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn(kind: &str, at: [f64; 2], name: &str) -> sim::world::Spawn {
        sim::world::Spawn { kind: kind.into(), at, age: 2.0, name: name.into(), goal: None, gait: None }
    }

    #[test]
    fn name_tags_mark_the_nearest_wild_neighbours_only() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let spec = sim::Spec {
            start: "2026-09-20 20:30:00".into(),
            seed: 4,
            bare: true,
            player: Some(spawn("eurasian_badger", [0.0, 0.0], "you")),
            spawns: vec![
                spawn("european_hedgehog", [4.0, 1.0], "Moss"),
                spawn("brown_rat", [-7.0, 2.0], "Pine"),
                spawn("brown_rat", [30.0, 0.0], "Far"),
                spawn("person", [2.0, -2.0], "Walker"),
            ],
            ..sim::Spec::default()
        };
        let mut s = sim::Sim::new(map::schema::Map::default(), map::game::GameLayer::default(), spec).expect("sim");
        let names = |s: &sim::world::Sim, max: usize| neighbours(s, max).into_iter().map(|(j, _)| s.agents[j].name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&s, TAG_SLOTS), vec!["Moss".to_string(), "Pine".to_string()]);
        assert_eq!(names(&s, 1), vec!["Moss".to_string()]);
        let moss = s.agents.iter().position(|a| a.name == "Moss").expect("moss");
        s.agents[moss].sheltered = true;
        assert_eq!(names(&s, TAG_SLOTS), vec!["Pine".to_string()]);
    }

    #[test]
    fn opaque_panel_fence_blocks_nameplate_los_even_with_partial_see_through() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let map = map::schema::Map {
            meta: map::schema::Meta { half_size: 20.0, ..map::schema::Meta::default() },
            barriers: vec![map::schema::Barrier {
                kind: "fence".into(),
                form: "panel".into(),
                height: 2.0,
                see_through: Some(0.28),
                line: vec![[2.0, -4.0], [2.0, 4.0]],
                ..map::schema::Barrier::default()
            }],
            ..map::schema::Map::default()
        };
        let spec = sim::Spec {
            start: "2026-09-20 20:30:00".into(),
            seed: 4,
            bare: true,
            player: Some(spawn("eurasian_badger", [0.0, 0.0], "you")),
            spawns: vec![spawn("european_hedgehog", [4.0, 0.0], "Sorrel")],
            ..sim::Spec::default()
        };
        let s = sim::Sim::new(map, map::game::GameLayer::default(), spec).expect("sim");
        assert!(neighbours(&s, TAG_SLOTS).is_empty());
        let sorrel = s.agents.iter().position(|a| a.name == "Sorrel").expect("sorrel");
        assert!(!camera_can_see(&s, None, [-1.0, 0.0, 0.6], sorrel));
        assert!(camera_can_see(&s, None, [2.5, 0.0, 0.6], sorrel));
    }

    #[test]
    fn hedge_blocks_nameplate_los_even_with_partial_see_through() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let map = map::schema::Map {
            meta: map::schema::Meta { half_size: 20.0, ..map::schema::Meta::default() },
            barriers: vec![map::schema::Barrier {
                kind: "hedge".into(),
                form: "hedge".into(),
                height: 2.23,
                see_through: Some(0.71),
                line: vec![[2.0, -4.0], [2.0, 4.0]],
                ..map::schema::Barrier::default()
            }],
            ..map::schema::Map::default()
        };
        let spec = sim::Spec {
            start: "2026-09-20 20:30:00".into(),
            seed: 4,
            bare: true,
            player: Some(spawn("eurasian_badger", [0.0, 0.0], "you")),
            spawns: vec![spawn("grey_squirrel", [4.0, 0.0], "Moss")],
            ..sim::Spec::default()
        };
        let s = sim::Sim::new(map, map::game::GameLayer::default(), spec).expect("sim");
        assert!(neighbours(&s, TAG_SLOTS).is_empty());
        let moss = s.agents.iter().position(|a| a.name == "Moss").expect("moss");
        assert!(!camera_can_see(&s, None, [-1.0, 0.0, 0.6], moss));
        assert!(camera_can_see(&s, None, [2.5, 0.0, 0.6], moss));
    }
}
