//! Screenshots and marks in the window. The screenshot key saves the window to the captures folder
//! (defs/render/window.toml) under the map's build directory; the mark key adds a numbered note to
//! the marks file there (time, position, latitude and longitude, street, lot, building) with a
//! screenshot of its own: the quickest way to flag what looks wrong. A failed save is shown, never
//! dropped.

use super::hud::{here, Notice};
use super::settings::Settings;
use crate::camera::controls::View;
use crate::defs::Defs;
use crate::TheMap;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use std::path::{Path, PathBuf};

/// the build directory the map was read from
#[derive(Resource)]
pub struct MapDir(pub PathBuf);

/// the next free number for a file `stem-N.png` in `dir`
pub fn next(dir: &Path, stem: &str) -> usize {
    (1..).find(|n| !dir.join(format!("{stem}-{n}.png")).exists()).unwrap_or(1)
}

/// a mark's note, numbered
pub fn note(n: usize, map: &map::schema::Map, x: f64, y: f64, when: &str) -> String {
    let h = here(map, x, y);
    let mut s = format!("## {n}\n- {when}\n- x {x:.1}, y {y:.1} ({:.6}, {:.6})\n", h.lat, h.lon);
    for line in [h.street, h.lot, h.building] {
        if !line.is_empty() {
            s.push_str(&format!("- {line}\n"));
        }
    }
    s.push_str(&format!("- ![mark {n}](mark-{n}.png)\n\n"));
    s
}

#[allow(clippy::too_many_arguments)]
pub fn keys(keys: Res<ButtonInput<KeyCode>>, settings: Res<Settings>, defs: Res<Defs>, dir: Res<MapDir>, map: Res<TheMap>, view: Res<View>, conditions: Res<crate::light::Conditions>, time: Res<Time<Real>>, mut notice: ResMut<Notice>, mut commands: Commands) {
    let pressed = |a: &str| settings.keys.get(a).is_some_and(|k| keys.just_pressed(*k));
    let (shot, mark) = (pressed("screenshot"), pressed("mark"));
    if !shot && !mark {
        return;
    }
    let out = dir.0.join(&defs.window.captures);
    let until = time.elapsed_secs_f64() + defs.ui.notice_s;
    if let Err(e) = std::fs::create_dir_all(&out) {
        *notice = Notice { text: format!("cannot make {}: {e}", out.display()), until };
        return;
    }
    let (stem, n) = if mark { ("mark", next(&out, "mark")) } else { ("shot", next(&out, "shot")) };
    let png = out.join(format!("{stem}-{n}.png"));
    if mark {
        let when = format!("day {}, {:.2} h solar, {}", conditions.time.day, conditions.time.hour(map.0.meta.lon), conditions.weather.name);
        let text = note(n, &map.0, view.cam.x, view.cam.y, &when);
        let file = out.join(&defs.ui.marks_file);
        let old = std::fs::read_to_string(&file).unwrap_or_default();
        if let Err(e) = std::fs::write(&file, old + &text) {
            *notice = Notice { text: format!("mark not saved: {e}"), until };
            return;
        }
    }
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(png.clone()));
    *notice = Notice { text: format!("saved {}", png.display()), until };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_notes() {
        map::defs::init(&map::defs::test_root());
        let dir = std::env::temp_dir().join(format!("mapview_marks_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(next(&dir, "mark"), 1);
        std::fs::write(dir.join("mark-1.png"), b"x").unwrap();
        assert_eq!(next(&dir, "mark"), 2);
        let mut m = map::schema::Map::default();
        m.meta.lat = 45.0;
        let s = note(2, &m, 1.0, 2.0, "day 1");
        assert!(s.starts_with("## 2\n") && s.contains("x 1.0, y 2.0") && s.contains("mark-2.png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
