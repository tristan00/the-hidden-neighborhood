
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;

use bevy::prelude::*;
use sim::map::{dist_to_way, point_in_polygon, MapData, Vec2 as MapVec2};

use crate::drive::Driver;
use crate::sandbox::SandboxMap;
use crate::ui::style::{text, SMALL_SIZE};

pub struct MarksPlugin;

impl Plugin for MarksPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Marks>().add_systems(Startup, spawn_toast).add_systems(Update, (trail, mark).run_if(resource_exists::<Driver>));
    }
}

pub const MARK_KEY: KeyCode = KeyCode::F4;

#[derive(Resource)]
struct Marks {
    dir: PathBuf,
    next: u32,
    trail_t: f32,
    trail_started: bool,
    toast_until: f32,
}

impl Default for Marks {
    fn default() -> Self {
        let dir = area_describer::data_dir().join("marks");
        let next = std::fs::read_to_string(dir.join("marks.md")).map_or(1, |t| t.matches("\n## Mark ").count() as u32 + 1);
        Marks { dir, next, trail_t: 0.0, trail_started: false, toast_until: 0.0 }
    }
}

#[derive(Component)]
struct Toast;

fn spawn_toast(mut commands: Commands) {
    commands.spawn((
        Node { position_type: PositionType::Absolute, top: Val::Px(12.0), left: Val::Percent(42.0), padding: UiRect::all(Val::Px(8.0)), ..default() },
        BackgroundColor(Color::srgba(0.05, 0.08, 0.12, 0.85)),
        Visibility::Hidden,
        GlobalZIndex(50),
        children![(Text::new(""), text(SMALL_SIZE, Color::WHITE), Toast)],
    ));
}

fn trail(time: Res<Time>, driver: Res<Driver>, mut marks: ResMut<Marks>) {
    marks.trail_t += time.delta_secs();
    if marks.trail_t < 1.0 {
        return;
    }
    marks.trail_t = 0.0;
    let _ = std::fs::create_dir_all(&marks.dir);
    let path = marks.dir.join("trail.csv");
    let fresh = !marks.trail_started;
    marks.trail_started = true;
    let file = if fresh { std::fs::File::create(&path) } else { std::fs::OpenOptions::new().append(true).open(&path) };
    if let Ok(mut f) = file {
        let d = &driver.0;
        if fresh {
            let _ = writeln!(f, "t_s,x_m,y_m,z_m,place,mode");
        }
        let p = d.pos();
        let _ = writeln!(f, "{:.1},{:.2},{:.2},{:.2},{},{:?}", time.elapsed_secs(), p.x, p.y, d.body.pos.z, d.place.name(), d.body.mode);
    }
}

#[allow(clippy::too_many_arguments)]
fn mark(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    driver: Res<Driver>,
    map: Res<SandboxMap>,
    mut marks: ResMut<Marks>,
    mut commands: Commands,
    mut toast: Query<(&mut Text, &ChildOf), With<Toast>>,
    mut vis: Query<&mut Visibility>,
) {
    let now = time.elapsed_secs();
    if keys.just_pressed(MARK_KEY) {
        let n = marks.next;
        marks.next += 1;
        let _ = std::fs::create_dir_all(&marks.dir);
        let shot = marks.dir.join(format!("mark-{n}.png"));
        let report = report(n, &driver.0, &map.0, now, &shot);
        let path = marks.dir.join("marks.md");
        let fresh = !path.exists();
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            if fresh {
                let _ = writeln!(f, "# Marks (F4 in the sandbox)\n");
            }
            let _ = write!(f, "{report}");
        }
        commands.spawn(bevy::render::view::screenshot::Screenshot::primary_window()).observe(bevy::render::view::screenshot::save_to_disk(shot));
        let p = driver.0.pos();
        println!("sandbox: mark {n} at {:.1}, {:.1} (written to {})", p.x, p.y, path.display());
        for (mut t, parent) in &mut toast {
            **t = format!("Mark {n} saved at {:.1}, {:.1}", p.x, p.y);
            if let Ok(mut v) = vis.get_mut(parent.parent()) {
                *v = Visibility::Inherited;
            }
        }
        marks.toast_until = now + 2.5;
    } else if marks.toast_until > 0.0 && now > marks.toast_until {
        marks.toast_until = 0.0;
        for (_, parent) in &mut toast {
            if let Ok(mut v) = vis.get_mut(parent.parent()) {
                *v = Visibility::Hidden;
            }
        }
    }
}

fn d2(a: MapVec2, b: MapVec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn to_poly(p: MapVec2, poly: &[MapVec2]) -> f32 {
    if point_in_polygon(p, poly) {
        return 0.0;
    }
    sim::map::dist_to_boundary(poly, p)
}

fn lat_lon(map: &MapData, p: MapVec2) -> Option<(f64, f64)> {
    let rest = map.name.strip_prefix("area_")?;
    let (lat, lon) = rest.split_once('_')?;
    let (lat0, lon0): (f64, f64) = (lat.parse().ok()?, lon.parse().ok()?);
    let ky = 6_371_008.8 * std::f64::consts::PI / 180.0;
    let kx = ky * lat0.to_radians().cos();
    Some((lat0 + (p.y as f64 - map.height as f64 / 2.0) / ky, lon0 + (p.x as f64 - map.width as f64 / 2.0) / kx))
}

fn report(n: u32, d: &sim::motion::Driver, m: &MapData, now: f32, shot: &std::path::Path) -> String {
    let p = d.pos();
    let mut s = String::new();
    let _ = writeln!(s, "\n## Mark {n}\n");
    let _ = writeln!(s, "- when: {now:.0} s into the session; map {} ({:.0} x {:.0} m)", m.name, m.width, m.height);
    let ll = lat_lon(m, p).map_or(String::new(), |(a, b)| format!(" (lat {a:.6}, lon {b:.6})"));
    let _ = writeln!(s, "- where: {:.1}, {:.1} m{ll}, {:.2} m up; place {}, mode {:?}", p.x, p.y, d.body.pos.z, d.place.name(), d.body.mode);
    let _ = writeln!(s, "- animal: {} ({})", d.me().who.name, d.me().who.species);
    let _ = writeln!(s, "- underfoot: {:?}", m.surface_at(p).kind);
    let _ = writeln!(s, "- screenshot: {}", shot.display());
    if let Some((w, dd)) = m.roads.iter().map(|w| (w, dist_to_way(p, w))).min_by(|a, b| a.1.total_cmp(&b.1)) {
        let _ = writeln!(s, "- nearest street: {} ({}), {:.1} m to its centre line, {:.1} m wide", w.name.as_deref().unwrap_or("unnamed"), if w.service { "service" } else { "road" }, dd, w.width);
    }
    let lots: Vec<(usize, f32)> = m.lots.iter().enumerate().map(|(i, l)| (i, to_poly(p, &l.outline))).filter(|(_, dd)| *dd <= 15.0).collect();
    match lots.iter().find(|(_, dd)| *dd == 0.0) {
        Some((i, _)) => {
            let l = &m.lots[*i];
            let area = sim::map::signed_area(&l.outline).abs();
            let _ = writeln!(s, "- lot: #{i}, {area:.0} m2, {} storeys, built {}, {}", l.storeys, l.year_built, if l.residential { "residential" } else { "not residential" });
        }
        None => {
            let _ = writeln!(s, "- lot: none here ({} within 15 m)", lots.len());
        }
    }
    let areas: Vec<String> = m.areas.iter().filter(|a| point_in_polygon(p, &a.polygon)).map(|a| format!("{:?} ({:.0} m2)", a.kind, sim::map::signed_area(&a.polygon).abs())).collect();
    let _ = writeln!(s, "- in areas: {}", if areas.is_empty() { "none".to_string() } else { areas.join(", ") });
    let mut bs: Vec<(usize, f32)> = m.buildings.iter().enumerate().map(|(i, b)| (i, to_poly(p, &b.footprint))).filter(|(_, dd)| *dd <= 20.0).collect();
    bs.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (i, dd) in bs.iter().take(4) {
        let b = &m.buildings[*i];
        let _ = writeln!(s, "- building #{i}: {dd:.1} m away, {:?}, {:.0} m2, {:.1} m tall, {} storeys", b.kind, sim::map::signed_area(&b.footprint).abs(), b.height, b.storeys);
    }
    let mut fs: Vec<(usize, f32)> = m
        .fences
        .iter()
        .enumerate()
        .map(|(i, f)| (i, f.points.windows(2).map(|w| sim::map::dist_seg(p, w[0], w[1])).fold(f32::MAX, f32::min)))
        .filter(|(_, dd)| *dd <= 10.0)
        .collect();
    fs.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (i, dd) in fs.iter().take(6) {
        let f = &m.fences[*i];
        let len: f32 = f.points.windows(2).map(|w| d2(w[0], w[1])).sum();
        let _ = writeln!(s, "- fence #{i}: {dd:.1} m away, {:?} {:.1} m high, {len:.1} m long, from {:?}", f.material, f.height, f.source);
    }
    let ys: Vec<String> = m
        .yard_objects
        .iter()
        .map(|y| (y, to_poly(p, &y.outline)))
        .filter(|(_, dd)| *dd <= 12.0)
        .map(|(y, dd)| format!("{:?} {dd:.1} m ({:?})", y.kind, y.source))
        .collect();
    let _ = writeln!(s, "- yard objects within 12 m: {}", if ys.is_empty() { "none".to_string() } else { ys.join("; ") });
    let ps: Vec<String> = m.props.iter().filter(|q| d2(q.pos, p) <= 8.0).map(|q| format!("{:?} {:.1} m", q.kind, d2(q.pos, p))).collect();
    let _ = writeln!(s, "- props within 8 m: {}", if ps.is_empty() { "none".to_string() } else { ps.join("; ") });
    let _ = writeln!(s, "- note: (say what is wrong here)");
    s
}
