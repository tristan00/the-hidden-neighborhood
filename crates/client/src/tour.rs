use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use sim::map::Vec2 as MapVec2;

use crate::drive::Driver;
use crate::sandbox::{yaw_for_heading, SandboxView};
use crate::Settings;

const SETTLE_S: f32 = 0.6;
const START_S: f32 = 4.0;

#[derive(Default)]
pub struct Stop {
    spot: usize,
    bearing: usize,
    at: Option<usize>,
    since: f32,
}

pub fn tour(mut commands: Commands, settings: Res<Settings>, time: Res<Time>, driver: Option<ResMut<Driver>>, mut view: ResMut<SandboxView>, mut stop: Local<Stop>, mut exit: MessageWriter<AppExit>) {
    let (Some("tour"), Some(dir), Some(mut driver)) = (settings.script.as_deref(), settings.screenshot_dir(), driver) else { return };
    let now = time.elapsed_secs();
    if now < START_S {
        return;
    }
    let Some(spot) = settings.spots.get(stop.spot) else {
        if now - stop.since > 1.0 {
            exit.write(AppExit::Success);
        }
        return;
    };
    let Some(deg) = spot.bearings_deg.get(stop.bearing) else {
        *stop = Stop { spot: stop.spot + 1, bearing: 0, at: None, since: now };
        return;
    };
    if stop.at != Some(stop.spot) {
        if let Err(e) = driver.teleport(spot.at) {
            println!("sandbox: tour: spot {} ({:.1}, {:.1}) cannot be stood on: {e}", stop.spot, spot.at.x, spot.at.y);
            *stop = Stop { spot: stop.spot + 1, bearing: 0, at: None, since: now };
            return;
        }
        stop.at = Some(stop.spot);
        stop.since = now;
    }
    let (s, c) = deg.to_radians().sin_cos();
    driver.face_to(c.atan2(s));
    view.yaw = yaw_for_heading(MapVec2::new(s, c));
    if now - stop.since > SETTLE_S {
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(dir.join(format!("{:03}_{deg:03.0}.png", stop.spot))));
        stop.bearing += 1;
        stop.since = now;
    }
}
