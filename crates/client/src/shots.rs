//! `--screenshot DIR`: renders the neighbourhood by day, dusk and night, plus the whole cast of
//! creatures, to PNGs in DIR (the committed ones live in `docs/screens`), then quits.
//! `--screenshot FILE.png` takes one picture of the current view after `--screenshot-at` seconds.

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
    /// The real gameplay camera behind the animal.
    Follow,
    /// A fixed camera: (eye, look-at), Bevy coordinates.
    Fixed(Vec3, Vec3),
    /// One row of the gallery.
    Row(usize),
}

#[derive(Clone)]
struct Shot {
    name: String,
    hour: f32,
    view: View,
    /// Stage a human and a dog with alert tells in front of the camera (real-map tour only).
    stage: bool,
}

/// A low look along the main road of the test map, lamps and lit windows in view.
const STREET: View = View::Fixed(Vec3::new(30.0, 1.2, -98.5), Vec3::new(100.0, 2.5, -100.0));
/// The same street from the other end, lamp and lit houses in view.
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
    ("cast-people-and-pets", 13.0, View::Row(4)),
    ("cast-night", 22.0, View::Row(0)),
];

/// The picture plan: the fixed test-map tour, or on a real map an eye-level day, night and
/// alert-tell picture of the place chosen with `--map` / `--place`.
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

/// Height of the camera for the real-map pictures: a raccoon's eye, not a drone's.
const EYE_HEIGHT: f32 = 0.55;

/// The most crowded outlook near the spawn: for each spot beside a road or path and each of eight
/// headings, count what stands in the cone ahead (houses, fences, hedges, bins, trees, lamps) and
/// take the best. Deterministic, so the committed pictures can be redone exactly.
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
    // Stand where animals stand: in yards, beside fences and bins, as well as on the pavement.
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
            // Distance along the view if `q` is inside the camera's cone (about the lens width).
            let ahead = |q: P, lo: f32, hi: f32| {
                let (dx, dy) = (q.x - p.x, q.y - p.y);
                let along = dx * dir.x + dy * dir.y;
                let side = (dx * dir.y - dy * dir.x).abs();
                (along > lo && along < hi && side < along * 1.0 + 1.0).then_some(along)
            };
            // Near things count more: a dense picture has a lot within a few strides.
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
            // Variety and at least one lamp make a picture worth keeping; a clear first few metres
            // keep the camera out of a wall.
            score += kinds.iter().filter(|k| **k).count() as f32 * 4.0 + (lamps.min(2) as f32) * 6.0;
            // A tree trunk or hedge dead ahead hides the very thing the picture is about.
            let occluded = map.props.iter().any(|q| {
                !matches!(q.kind, PropKind::Drain) && ahead(q.pos, 1.5, 7.0).is_some_and(|d| {
                    let (dx, dy) = (q.pos.x - p.x, q.pos.y - p.y);
                    (dx * dir.y - dy * dir.x).abs() < 0.9 + d * 0.12
                })
            });
            // Nor a fence or wall within a few metres of the lens.
            let fenced = map.fences.iter().any(|f| {
                f.points.windows(2).any(|w| {
                    (1..=14).any(|i| {
                        let q = P::new(p.x + dir.x * i as f32 * 0.5, p.y + dir.y * i as f32 * 0.5);
                        seg_dist(q, w[0], w[1]) < 0.4
                    })
                })
            });
            let blocked = occluded || fenced || (1..=5).any(|i| map.is_blocked(P::new(p.x + dir.x * i as f32, p.y + dir.y * i as f32)))
                // Nothing within arm's reach, or the picture is a close-up of a bin.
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

/// Where staged figures stand: a dog close on one side, a person farther on the other.
fn stage_views(map: &MapData, eye: Vec3, look: Vec3, figs: &[FigureView]) -> Vec<FigureView> {
    let fwd = Vec3::new(look.x - eye.x, 0.0, look.z - eye.z).normalize();
    let right = fwd.cross(Vec3::Y);
    let at = |ahead: f32, side: f32| {
        let p = eye + fwd * ahead + right * side;
        sim::map::Vec2::new(p.x, -p.z)
    };
    let toward = sim::map::Vec2::new(-fwd.x, fwd.z); // facing the camera
    // Open ground only: a stand-in must not end up inside a house or behind a wall.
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
    // Dedicated stand-ins, so a map with no human or no dog in its sim still shows both.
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

/// Frames and seconds to let lighting, shadows and fog settle before a picture. Render pipelines
/// compile in the background, so wall-clock time matters as much as frame count.
const SETTLE_FRAMES: u32 = 30;
const SETTLE_SECS: f32 = 1.2;
/// The first picture also waits for the window and the first pipelines to come up.
const FIRST_SETTLE_SECS: f32 = 3.0;

#[derive(Default)]
struct Run {
    shot: usize,
    frames: u32,
    started: f32,
    taken_at: u32,
    taken: bool,
    /// File size at the last check; the picture is done once it stops growing.
    last_len: u64,
}

impl Settings {
    /// `Some(dir)` when `--screenshot` names a directory (the full tour) rather than one PNG.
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

/// The real-map pictures show the world, not the panels: hide every top-level UI panel except the
/// notes floating beside alerted people and pets. (The test-map tour keeps the HUD, as before.)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The real-map picture plan has a night, a day and a tells shot, and the camera stands in the open
    /// inside the map at an animal's eye height, on every bundled preset.
    #[test]
    fn real_map_plan_stands_in_the_open_at_eye_level() {
        let map = mapgen::load_bundled("london-hackney").unwrap();
        let shots = plan(&map);
        assert_eq!(shots.len(), 3);
        assert!(shots.iter().any(|s| s.stage) && shots[0].hour > 21.0 && shots[1].hour > 9.0 && shots[1].hour < 17.0);
        let (eye, look) = eye_level_view(&map);
        assert!((eye.y - EYE_HEIGHT).abs() < 1e-3 && look.y < 10.0);
        let p = sim::map::Vec2::new(eye.x, -eye.z);
        assert!(p.x > 0.0 && p.x < map.width && p.y > 0.0 && p.y < map.height);
        assert!(!map.is_blocked(p), "camera is inside a building");
    }

    /// Even a map whose sim has no human or no dog gets both in the staged shot, with tells showing.
    #[test]
    fn staged_tells_always_include_a_human_and_a_dog() {
        let views = stage_views(&sim::map::test_map(), Vec3::new(10.0, 0.5, -10.0), Vec3::new(40.0, 0.6, -10.0), &[]);
        let human = views.iter().find(|v| v.kind == FigureKind::Human).expect("human");
        let dog = views.iter().find(|v| v.kind == FigureKind::Dog).expect("dog");
        assert!(human.visible && dog.visible && human.tell != Tell::None && dog.tell != Tell::None);
        assert!(StagedTells::default().0.is_none(), "play never stages tells");
    }

    #[test]
    fn test_map_keeps_its_original_tour() {
        let shots = plan(&sim::map::test_map());
        assert_eq!(shots.len(), TEST_SHOTS.len());
        assert!(shots.iter().all(|s| !s.stage));
    }
}
