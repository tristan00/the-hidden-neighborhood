use bevy::app::AppExit;
use bevy::prelude::*;

use crate::drive::{Driver, Script};
use crate::Settings;

use super::{BelowSurface, CameraAudit, SandboxView};

#[derive(Clone, Debug)]
pub struct Press {
    from: f32,
    to: f32,
    keys: Vec<KeyCode>,
    look: Vec2,
}

impl Press {
    pub fn parse(v: &str) -> Result<Press, String> {
        let bad = || format!("--press '{v}': expected SECS[-SECS]:KEY[+KEY...], KEY a letter, F3, TAB, SPACE, SHIFT, CONTROL, ESCAPE, ARROWUP... or LOOKx,y in pixels a second");
        let (at, names) = v.split_once(':').ok_or_else(bad)?;
        let (from, to) = at.split_once('-').unwrap_or((at, at));
        let mut p = Press { from: from.parse().map_err(|_| bad())?, to: to.parse().map_err(|_| bad())?, keys: Vec::new(), look: Vec2::ZERO };
        for k in names.split('+') {
            if let Some((x, y)) = k.strip_prefix("LOOK").and_then(|l| l.split_once(',')) {
                p.look = Vec2::new(x.parse().map_err(|_| bad())?, y.parse().map_err(|_| bad())?);
                continue;
            }
            let name = |c: &KeyCode| format!("{c:?}").trim_start_matches("Key").trim_end_matches("Left").to_uppercase();
            let extra = [KeyCode::Escape, KeyCode::Enter, KeyCode::F3, KeyCode::F4];
            p.keys.push(crate::prefs::KEYS.iter().chain(&extra).copied().find(|c| name(c) == k).ok_or_else(bad)?);
        }
        Ok(p)
    }
}

pub(super) fn fixed_capture_ui(mut roots: Query<&mut Visibility, (With<Node>, Without<ChildOf>)>) {
    for mut visibility in &mut roots {
        visibility.set_if_neq(Visibility::Hidden);
    }
}

pub(super) fn inject_presses(
    time: Res<Time>,
    settings: Res<Settings>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut motion: ResMut<bevy::input::mouse::AccumulatedMouseMotion>,
    mut held: Local<Vec<KeyCode>>,
    mut done: Local<Vec<bool>>,
) {
    let now = time.elapsed_secs();
    done.resize(settings.presses.len(), false);
    let mut down: Vec<KeyCode> = Vec::new();
    for (p, done) in settings.presses.iter().zip(done.iter_mut()) {
        if now >= p.from && (now < p.to || !*done) {
            down.extend(p.keys.iter().copied());
            motion.delta += p.look * time.delta_secs();
            *done = true;
        }
    }
    for k in held.iter().filter(|k| !down.contains(k)) {
        keys.release(*k);
    }
    for k in &down {
        keys.press(*k);
    }
    *held = down;
}

pub(super) fn scheduled_cams(
    settings: Res<Settings>,
    time: Res<Time>,
    driver: Option<Res<Driver>>,
    mut view: ResMut<SandboxView>,
    mut done: Local<Vec<usize>>,
) {
    let now = match (&settings.script, &driver) {
        (Some(_), Some(d)) => d.clock,
        _ => time.elapsed_secs(),
    };
    for (i, (t, mode)) in settings.cam_at.iter().enumerate() {
        if now >= *t && !done.contains(&i) {
            done.push(i);
            view.set_mode(*mode);
            println!("sandbox: camera {} at {now:.1} s", mode.label());
        }
    }
}

pub(super) fn report_below_surface(mut exits: MessageReader<AppExit>, below: Option<Res<BelowSurface>>) {
    if exits.read().next().is_some() {
        if let Some(below) = below {
            println!("sandbox: below-surface warnings: {}", below.frames);
        }
    }
}

pub(super) fn report_run(mut exits: MessageReader<AppExit>, driver: Option<Res<Driver>>, audit: Option<Res<CameraAudit>>) {
    if exits.read().next().is_some() {
        if let Some(d) = driver {
            println!("sandbox: run summary: {}", Script::summary(&d));
        }
        if let Some(audit) = audit {
            println!(
                "sandbox: camera inside a building or roof: {} of {} frames ({} within 10 cm of a wall, {} inside a hedge, fence, shrub, car, prop or tree, {} frames pulled in, turned or lifted to stay out)",
                audit.inside, audit.frames, audit.close, audit.in_scenery, audit.adjusted
            );
        }
    }
}
