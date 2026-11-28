
use std::path::PathBuf;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};

use crate::camera::CameraOverride;
use crate::geom::to_bevy;
use crate::session::Session;
use crate::ui::humans::{figures, FigureKind, FigureView, StagedTells, TellLabel, STAGE_DOG, STAGE_HUMAN};
use sim::humans::{Alert, Tell};
use sim::map::{MapData, PropKind};
use crate::gallery;
use crate::lighting::PinnedHour;
use crate::Settings;

#[derive(Clone, Copy)]
enum View {
    Follow,
    Fixed(Vec3, Vec3),
    Row(usize),
}

#[derive(Clone)]
struct Shot {
    name: String,
    hour: f32,
    view: View,
    stage: bool,
}

const STREET: View = View::Fixed(Vec3::new(30.0, 1.2, -98.5), Vec3::new(100.0, 2.5, -100.0));
const CORNER: View = View::Fixed(Vec3::new(66.0, 1.2, -92.0), Vec3::new(30.0, 2.5, -118.0));

const TEST_SHOTS: &[(&str, f32, View)] = &[
    ("street-day", 13.0, STREET),
    ("street-dusk", 19.6, CORNER),
    ("street-night", 22.0, STREET),
    ("follow-day", 13.0, View::Follow),
    ("follow-night", 22.0, View::Follow),
    ("cast-mammals-1", 13.0, View::Row(0)),
    ("cast-mammals-2", 13.0, View::Row(1)),
    ("cast-birds-1", 13.0, View::Row(2)),
    ("cast-birds-2", 13.0, View::Row(3)),
    ("cast-people-1", 13.0, View::Row(4)),
    ("cast-people-2", 13.0, View::Row(5)),
    ("cast-pets", 13.0, View::Row(6)),
    ("cast-night", 22.0, View::Row(0)),
];

fn plan(map: &MapData) -> Vec<Shot> {
    if map.name == mapgen::TEST_MAP_NAME {
        return TEST_SHOTS.iter().map(|&(n, hour, view)| Shot { name: n.into(), hour, view, stage: false }).collect();
    }
    let (eye, look) = eye_level_view(map);
    let name = &map.name;
    vec![
        Shot { name: format!("{name}-night"), hour: 22.5, view: View::Fixed(eye, look), stage: false },
        Shot { name: format!("{name}-day"), hour: 13.0, view: View::Fixed(eye, look), stage: false },
        Shot { name: format!("{name}-tells-night"), hour: 22.5, view: View::Fixed(eye, look), stage: true },
    ]
}

const EYE_HEIGHT: f32 = 0.55;

fn eye_level_view(map: &MapData) -> (Vec3, Vec3) {
    use sim::map::Vec2 as P;
    let mut spots: Vec<P> = vec![map.spawn];
    for w in map.roads.iter().chain(&map.paths).chain(&map.alleys) {
        for seg in w.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt().max(0.01);
            let (nx, ny) = (-(b.y - a.y) / len, (b.x - a.x) / len);
            let off = w.width * 0.5 + 2.2;
            let mut d = 0.0;
            while d < len {
                let t = d / len;
                let m = P::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                for side in [-1.0, 1.0] {
                    spots.push(P::new(m.x + nx * off * side, m.y + ny * off * side));
                }
                d += 18.0;
            }
        }
    }
    for a in map.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Yard && a.polygon.len() >= 3) {
        let n = a.polygon.len() as f32;
        spots.push(P::new(a.polygon.iter().map(|q| q.x).sum::<f32>() / n, a.polygon.iter().map(|q| q.y).sum::<f32>() / n));
    }
    for pr in map.props.iter().filter(|p| matches!(p.kind, PropKind::Bin | PropKind::Hedge | PropKind::Deck | PropKind::Tree)) {
        spots.push(P::new(pr.pos.x + 1.6, pr.pos.y - 1.2));
    }
    for f in &map.fences {
        if let Some(q) = f.points.first() {
            spots.push(P::new(q.x + 1.0, q.y + 1.0));
        }
    }
    let near = |p: P, q: P| ((p.x - q.x).powi(2) + (p.y - q.y).powi(2)).sqrt();
    let mut best = (f32::MIN, map.spawn, 0.0_f32);
    for &p in &spots {
        if near(p, map.spawn) > 320.0 || map.is_blocked(p) {
            continue;
        }
        for k in 0..8 {
            let yaw = k as f32 * std::f32::consts::FRAC_PI_4;
            let dir = P::new(yaw.cos(), yaw.sin());
            let ahead = |q: P, lo: f32, hi: f32| {
                let (dx, dy) = (q.x - p.x, q.y - p.y);
                let along = dx * dir.x + dy * dir.y;
                let side = (dx * dir.y - dy * dir.x).abs();
                (along > lo && along < hi && side < along * 1.0 + 1.0).then_some(along)
            };
            let near_w = |d: f32| 1.0 / (1.0 + d / 9.0);
            let mut score = 0.0;
            for b in &map.buildings {
                let c = P::new(
                    b.footprint.iter().map(|q| q.x).sum::<f32>() / b.footprint.len() as f32,
                    b.footprint.iter().map(|q| q.y).sum::<f32>() / b.footprint.len() as f32,
                );
                if let Some(d) = ahead(c, 5.0, 45.0) {
                    score += 4.0 * near_w(d);
                }
            }
            let (mut lamps, mut kinds) = (0, [false; 9]);
            for pr in &map.props {
                if let Some(d) = ahead(pr.pos, 1.5, 30.0) {
                    let w = match pr.kind {
                        PropKind::Streetlamp => {
                            lamps += 1;
                            1.0
                        }
                        PropKind::Tree | PropKind::Hedge | PropKind::Deck => 5.0,
                        PropKind::Drain => 0.0,
                        _ => 4.0,
                    };
                    kinds[pr.kind as usize % 9] = true;
                    score += w * near_w(d);
                }
            }
            for f in &map.fences {
                for q in f.points.iter() {
                    if let Some(d) = ahead(*q, 1.5, 30.0) {
                        score += 4.0 * near_w(d);
                    }
                }
            }
            score += kinds.iter().filter(|k| **k).count() as f32 * 4.0 + (lamps.min(2) as f32) * 6.0;
            let occluded = map.props.iter().any(|q| {
                !matches!(q.kind, PropKind::Drain) && ahead(q.pos, 1.5, 7.0).is_some_and(|d| {
                    let (dx, dy) = (q.pos.x - p.x, q.pos.y - p.y);
                    (dx * dir.y - dy * dir.x).abs() < 0.9 + d * 0.12
                })
            });
            let fenced = map.fences.iter().any(|f| {
                f.points.windows(2).any(|w| {
                    (1..=14).any(|i| {
                        let q = P::new(p.x + dir.x * i as f32 * 0.5, p.y + dir.y * i as f32 * 0.5);
                        seg_dist(q, w[0], w[1]) < 0.4
                    })
                })
            });
            let blocked = occluded || fenced || (1..=5).any(|i| map.is_blocked(P::new(p.x + dir.x * i as f32, p.y + dir.y * i as f32)))
                || map.props.iter().any(|q| near(q.pos, p) < 2.6)
                || (0..8).any(|j| {
                    let a = j as f32 * std::f32::consts::FRAC_PI_4;
                    map.is_blocked(P::new(p.x + a.cos() * 2.2, p.y + a.sin() * 2.2))
                });
            if !blocked && score > best.0 {
                best = (score, p, yaw);
            }
        }
    }
    let (_, p, yaw) = best;
    let eye = to_bevy(p, EYE_HEIGHT);
    let look = eye + Vec3::new(yaw.cos(), 0.12, -yaw.sin()) * 30.0;
    (eye, look)
}

fn seg_dist(p: sim::map::Vec2, a: sim::map::Vec2, b: sim::map::Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-6 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
    ((p.x - (a.x + dx * t)).powi(2) + (p.y - (a.y + dy * t)).powi(2)).sqrt()
}

fn stage_views(map: &MapData, eye: Vec3, look: Vec3, figs: &[FigureView]) -> Vec<FigureView> {
    let fwd = Vec3::new(look.x - eye.x, 0.0, look.z - eye.z).normalize();
    let right = fwd.cross(Vec3::Y);
    let at = |ahead: f32, side: f32| {
        let p = eye + fwd * ahead + right * side;
        sim::map::Vec2::new(p.x, -p.z)
    };
    let toward = sim::map::Vec2::new(-fwd.x, fwd.z);
    let clear = |p: sim::map::Vec2| {
        (0..8).all(|j| {
            let a = j as f32 * std::f32::consts::FRAC_PI_4;
            !map.is_blocked(sim::map::Vec2::new(p.x + a.cos() * 0.9, p.y + a.sin() * 0.9))
        }) && !map.is_blocked(p)
    };
    let spot = |ahead: &[f32], side: &[f32], default: (f32, f32)| {
        ahead
            .iter()
            .flat_map(|&a| side.iter().map(move |&s| (a, s)))
            .find(|&(a, s)| clear(at(a, s)))
            .unwrap_or(default)
    };
    let h = spot(&[5.8, 5.0, 6.6, 4.4, 7.4, 8.4], &[2.0, 1.2, 2.8, 0.4, 3.6], (5.8, 2.0));
    let d = spot(&[3.4, 2.8, 4.0, 2.4, 4.6], &[-1.5, -0.8, -2.2, -3.0], (3.4, -1.5));
    let _ = figs;
    vec![
        FigureView {
            id: STAGE_HUMAN,
            kind: FigureKind::Human,
            pos: at(h.0, h.1),
            heading: toward,
            tell: Tell::Looking,
            alert: Alert::Searching,
            visible: true,
        },
        FigureView {
            id: STAGE_DOG,
            kind: FigureKind::Dog,
            pos: at(d.0, d.1),
            heading: toward,
            tell: Tell::Barking,
            alert: Alert::Chasing,
            visible: true,
        },
    ]
}

const SETTLE_FRAMES: u32 = 30;
const SETTLE_SECS: f32 = 1.2;
const FIRST_SETTLE_SECS: f32 = 3.0;

#[derive(Default)]
struct Run {
    shot: usize,
    frames: u32,
    started: f32,
    taken_at: u32,
    taken: bool,
    last_len: u64,
}

impl Settings {
    pub fn screenshot_dir(&self) -> Option<&PathBuf> {
        self.screenshot.as_ref().filter(|p| p.extension().is_none())
    }
}

pub struct ShotsPlugin;

impl Plugin for ShotsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (single_shot, tour)).add_systems(
            PostUpdate,
            hide_panels.before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
        );
    }
}

fn hide_panels(
    settings: Res<Settings>,
    session: Res<Session>,
    mut roots: Query<&mut Visibility, (With<Node>, Without<ChildOf>, Without<TellLabel>)>,
) {
    if settings.screenshot_dir().is_none() || session.sim().map().name == mapgen::TEST_MAP_NAME {
        return;
    }
    for mut v in &mut roots {
        *v = Visibility::Hidden;
    }
}

pub(crate) fn single_shot(settings: Res<Settings>, time: Res<Time>, mut commands: Commands, mut done: Local<bool>) {
    if let (Some(path), false) = (&settings.screenshot, *done) {
        if settings.screenshot_dir().is_none() && time.elapsed_secs() >= settings.screenshot_at {
            *done = true;
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
        }
    }
}

fn tour(
    settings: Res<Settings>,
    time: Res<Time>,
    mut run: Local<Run>,
    mut commands: Commands,
    mut hour: ResMut<PinnedHour>,
    mut forced: ResMut<CameraOverride>,
    mut exit: MessageWriter<AppExit>,
    session: Res<Session>,
    mut stage: ResMut<StagedTells>,
    mut shots: Local<Vec<Shot>>,
) {
    let Some(dir) = settings.screenshot_dir() else { return };
    if shots.is_empty() {
        *shots = plan(session.sim().map());
    }
    let Some(shot) = shots.get(run.shot).cloned() else {
        exit.write(AppExit::Success);
        return;
    };
    let path = dir.join(format!("{}.png", shot.name));
    if run.frames == 0 {
        std::fs::create_dir_all(dir).ok();
        let _ = std::fs::remove_file(&path);
        run.started = time.elapsed_secs();
        hour.0 = Some(shot.hour);
        stage.0 = match (shot.stage, shot.view) {
            (true, View::Fixed(eye, look)) => Some(stage_views(session.sim().map(), eye, look, &figures(session.sim().world()))),
            _ => None,
        };
        forced.0 = match shot.view {
            View::Follow => None,
            View::Fixed(eye, look) => Some(Transform::from_translation(eye).looking_at(look, Vec3::Y)),
            View::Row(i) => Some(gallery::row_pose(i)),
        };
    }
    run.frames += 1;
    let wait = if run.shot == 0 { FIRST_SETTLE_SECS } else { SETTLE_SECS };
    let ready = run.frames >= SETTLE_FRAMES && time.elapsed_secs() - run.started >= wait;
    if ready && !run.taken {
        run.taken = true;
        run.taken_at = run.frames;
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
    }
    if run.taken && run.frames > run.taken_at + 4 {
        let len = path.metadata().map_or(0, |m| m.len());
        if len > 0 && len == run.last_len {
            println!("screenshot {}", path.display());
            *run = Run { shot: run.shot + 1, ..default() };
        } else {
            run.last_len = len;
        }
    }
}
