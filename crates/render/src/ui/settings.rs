//! Settings: key bindings, mouse sensitivity and inversion, field of view, interface scale, vsync
//! and fullscreen. Defaults come from defs (controls.toml keys, camera.toml, window.toml); the
//! settings screen (the `settings` key) changes them with the arrow keys and saves them to a file
//! beside the builds, read back at the next start. A key is named as the engine names it (KeyW,
//! ArrowUp, F12).

use crate::defs::Defs;
use anyhow::{anyhow, bail, Result};
use bevy::prelude::*;
use bevy::reflect::enums::{DynamicEnum, DynamicVariant};
use bevy::reflect::FromReflect;
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Settings {
    pub keys: BTreeMap<String, KeyCode>,
    pub sensitivity: f64,
    pub invert_y: bool,
    /// None: the command line's or the camera def's
    pub fov: Option<f64>,
    pub ui_scale: f64,
    pub vsync: bool,
    pub fullscreen: bool,
    /// the settings screen is open, and which line is chosen
    pub open: bool,
    pub line: usize,
    /// an action waiting for its new key
    pub binding: Option<String>,
}

/// the file's form
#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Saved {
    sensitivity: Option<f64>,
    invert_y: Option<bool>,
    fov: Option<f64>,
    ui_scale: Option<f64>,
    vsync: Option<bool>,
    fullscreen: Option<bool>,
    #[serde(default)]
    keys: BTreeMap<String, String>,
}

/// the settings the screen lists before the keys
const LINES: &[&str] = &["mouse sensitivity", "invert mouse Y", "field of view", "interface scale", "vsync", "fullscreen"];

/// the engine's key of that name
pub fn key_named(name: &str) -> Option<KeyCode> {
    KeyCode::from_reflect(&DynamicEnum::new(name, DynamicVariant::Unit))
}

pub fn key_name(k: KeyCode) -> String {
    format!("{k:?}")
}

/// where the settings are saved: beside the builds
pub fn file() -> PathBuf {
    map::defs::root().join("out").join("mapview_settings.toml")
}

impl Settings {
    pub fn defaults(d: &Defs) -> Result<Settings> {
        let mut keys = BTreeMap::new();
        for (action, name) in &d.controls.keys {
            keys.insert(action.clone(), key_named(name).ok_or_else(|| anyhow!("defs/render/controls.toml: {action} = {name} is not a key name"))?);
        }
        Ok(Settings { keys, sensitivity: 1.0, invert_y: false, fov: None, ui_scale: 1.0, vsync: d.window.vsync, fullscreen: false, open: false, line: 0, binding: None })
    }

    /// the defaults with what the file changes
    pub fn load(d: &Defs) -> Result<Settings> {
        let mut s = Settings::defaults(d)?;
        let f = file();
        if !f.is_file() {
            return Ok(s);
        }
        let saved: Saved = toml::from_str(&std::fs::read_to_string(&f)?).map_err(|e| anyhow!("reading {}: {e}", f.display()))?;
        s.sensitivity = saved.sensitivity.unwrap_or(s.sensitivity);
        s.invert_y = saved.invert_y.unwrap_or(s.invert_y);
        s.fov = saved.fov.or(s.fov);
        s.ui_scale = saved.ui_scale.unwrap_or(s.ui_scale);
        s.vsync = saved.vsync.unwrap_or(s.vsync);
        s.fullscreen = saved.fullscreen.unwrap_or(s.fullscreen);
        for (action, name) in saved.keys {
            if !s.keys.contains_key(&action) {
                bail!("{}: no action {action}", f.display());
            }
            s.keys.insert(action, key_named(&name).ok_or_else(|| anyhow!("{}: {name} is not a key name", f.display()))?);
        }
        Ok(s)
    }

    pub fn save(&self) -> Result<()> {
        let saved = Saved {
            sensitivity: Some(self.sensitivity),
            invert_y: Some(self.invert_y),
            fov: self.fov,
            ui_scale: Some(self.ui_scale),
            vsync: Some(self.vsync),
            fullscreen: Some(self.fullscreen),
            keys: self.keys.iter().map(|(a, k)| (a.clone(), key_name(*k))).collect(),
        };
        let f = file();
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&f, toml::to_string(&saved)?).map_err(|e| anyhow!("writing {}: {e}", f.display()))
    }

    /// the screen's lines: the settings, then one per action
    pub fn lines(&self, d: &Defs) -> Vec<(String, String)> {
        let fov = self.fov.unwrap_or(d.camera.fov);
        let values = [format!("{:.2}", self.sensitivity), self.invert_y.to_string(), format!("{fov:.0}"), format!("{:.2}", self.ui_scale), self.vsync.to_string(), self.fullscreen.to_string()];
        let mut v: Vec<(String, String)> = LINES.iter().map(|l| l.to_string()).zip(values).collect();
        for (a, k) in &self.keys {
            let shown = if self.binding.as_deref() == Some(a.as_str()) { "press a key".to_string() } else { key_name(*k) };
            v.push((format!("key: {a}"), shown));
        }
        v
    }

    /// Left / Right (`step` -1 or 1) changes the chosen line; on a key line Enter starts rebinding
    pub fn change(&mut self, step: f64, d: &Defs) {
        let u = &d.ui;
        // ranges are [least, most, step]
        let range = |v: f64, r: [f64; 3]| (v + step * r[2]).clamp(r[0], r[1]);
        match LINES.get(self.line).copied() {
            Some("mouse sensitivity") => self.sensitivity = range(self.sensitivity, u.sensitivity),
            Some("invert mouse Y") => self.invert_y = !self.invert_y,
            Some("field of view") => self.fov = Some(range(self.fov.unwrap_or(d.camera.fov), u.fov)),
            Some("interface scale") => self.ui_scale = range(self.ui_scale, u.ui_scale),
            Some("vsync") => self.vsync = !self.vsync,
            Some("fullscreen") => self.fullscreen = !self.fullscreen,
            _ => self.binding = self.keys.keys().nth(self.line - LINES.len()).cloned(),
        }
    }
}

/// the settings screen's keys: open and close, move between lines, change, rebind
pub fn keys(keys: Res<ButtonInput<KeyCode>>, defs: Res<Defs>, mut s: ResMut<Settings>, mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    let open_key = s.keys.get("settings").copied();
    if let Some(action) = s.binding.clone() {
        if let Some(k) = keys.get_just_pressed().next() {
            s.keys.insert(action, *k);
            s.binding = None;
            save(&s);
        }
        return;
    }
    if open_key.is_some_and(|k| keys.just_pressed(k)) {
        s.open = !s.open;
        return;
    }
    if !s.open {
        return;
    }
    let n = s.lines(&defs).len();
    if keys.just_pressed(KeyCode::ArrowDown) {
        s.line = (s.line + 1) % n;
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        s.line = (s.line + n - 1) % n;
    }
    let step = if keys.just_pressed(KeyCode::ArrowRight) || keys.just_pressed(KeyCode::Enter) {
        1.0
    } else if keys.just_pressed(KeyCode::ArrowLeft) {
        -1.0
    } else {
        return;
    };
    s.change(step, &defs);
    save(&s);
    if let Ok(mut w) = windows.single_mut() {
        apply(&s, &mut w);
    }
}

fn save(s: &Settings) {
    if let Err(e) = s.save() {
        eprintln!("settings not saved: {e:#}");
    }
}

/// the window follows the settings
pub fn apply(s: &Settings, w: &mut Window) {
    w.present_mode = if s.vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync };
    w.mode = if s.fullscreen { WindowMode::BorderlessFullscreen(MonitorSelection::Current) } else { WindowMode::Windowed };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_by_name_and_the_screen_changes_settings() {
        map::defs::init(&map::defs::test_root());
        let d = Defs::load().unwrap();
        assert_eq!(key_named("KeyW"), Some(KeyCode::KeyW));
        assert_eq!(key_named("F12"), Some(KeyCode::F12));
        assert_eq!(key_named("Nope"), None);
        assert_eq!(key_name(KeyCode::ShiftLeft), "ShiftLeft");
        let mut s = Settings::defaults(&d).unwrap();
        assert_eq!(s.keys["forward"], KeyCode::KeyW);
        s.line = 0;
        s.change(1.0, &d);
        assert!((s.sensitivity - (1.0 + d.ui.sensitivity[2])).abs() < 1e-9);
        s.line = 1;
        s.change(1.0, &d);
        assert!(s.invert_y);
        s.line = 2;
        s.change(-1.0, &d);
        assert_eq!(s.fov, Some(d.camera.fov - d.ui.fov[2]));
        // a key line starts rebinding its action
        s.line = LINES.len();
        s.change(1.0, &d);
        assert_eq!(s.binding.as_deref(), s.keys.keys().next().map(String::as_str));
        let saved = Saved { keys: [("forward".to_string(), "ArrowUp".to_string())].into(), ..Default::default() };
        assert!(toml::to_string(&saved).unwrap().contains("ArrowUp"));
    }
}
