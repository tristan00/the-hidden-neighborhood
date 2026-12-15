use crate::audio;
use crate::defs::Defs;
use anyhow::{anyhow, bail, Result};
use bevy::input::mouse::AccumulatedMouseScroll;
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
    pub volume: f64,
    pub ambient_volume: f64,
    pub sensitivity: f64,
    pub invert_y: bool,
    pub fov: Option<f64>,
    pub ui_scale: f64,
    pub vsync: bool,
    pub fullscreen: bool,
    pub head_bob: bool,
    pub open: bool,
    pub line: usize,
    pub scroll: usize,
    pub closed_frame: bool,
    pub binding: Option<String>,
    pub confirm_reset: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowValue {
    Slider { frac: f32, label: String, muted: bool },
    Toggle(bool),
    Key { key: String, conflict: String, binding: bool },
    Reset { label: String, armed: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingRow {
    pub label: String,
    pub value: RowValue,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Saved {
    volume: Option<f64>,
    ambient_volume: Option<f64>,
    sensitivity: Option<f64>,
    invert_y: Option<bool>,
    fov: Option<f64>,
    ui_scale: Option<f64>,
    vsync: Option<bool>,
    fullscreen: Option<bool>,
    head_bob: Option<bool>,
    #[serde(default)]
    keys: BTreeMap<String, String>,
}

pub const LINES: &[&str] = &[
    "Audio volume",
    "Ambient volume",
    "Mouse sensitivity",
    "Invert mouse Y",
    "Field of view",
    "Interface scale",
    "VSync",
    "Fullscreen",
    "Head bob",
];

pub const CATEGORIES: &[&str] = &["Audio", "Display", "Movement", "Camera & UI", "Play", "Reset"];

pub fn category_starts(ordered_keys: &[String]) -> [usize; 6] {
    let key_row = |name: &str, fallback: usize| {
        ordered_keys.iter().position(|k| k == name).map_or(fallback, |i| LINES.len() + i)
    };
    let move_start = key_row("forward", LINES.len());
    let cam_start = key_row("mode", move_start);
    let play_start = key_row("use", cam_start);
    let reset_start = LINES.len() + ordered_keys.len();
    [0, 2, move_start, cam_start, play_start, reset_start]
}

pub fn category_of(line: usize, ordered_keys: &[String]) -> usize {
    let starts = category_starts(ordered_keys);
    starts.iter().rposition(|&s| line >= s).unwrap_or(0)
}

pub fn action_label(action: &str) -> String {
    match action {
        "forward" => "Move forward".into(),
        "back" => "Move back".into(),
        "left" => "Strafe left".into(),
        "right" => "Strafe right".into(),
        "run" => "Run / fast fly".into(),
        "up" => "Fly up".into(),
        "down" => "Fly down".into(),
        "turn_left" => "Turn left".into(),
        "turn_right" => "Turn right".into(),
        "mode" => "Camera mode".into(),
        "fly" => "Toggle free fly".into(),
        "top" => "Top view".into(),
        "cutaway" => "Wall cutaway".into(),
        "view" => "Next viewpoint".into(),
        "markers" => "Viewpoint markers".into(),
        "help" => "Controls help".into(),
        "hud" => "Toggle HUD".into(),
        "settings" => "Open settings".into(),
        "map" => "Expand map".into(),
        "fullscreen" => "Toggle fullscreen".into(),
        "debug" => "Debug overlay".into(),
        "screenshot" => "Screenshot".into(),
        "mark" => "Place mark".into(),
        "record" => "Record video".into(),
        "use" => "Use / interact".into(),
        "knock" => "Knock over".into(),
        "carry" => "Carry / stash".into(),
        "kingdom" => "Kingdom / favor".into(),
        "call" => "Vocal call".into(),
        "swipe" => "Swipe / strike".into(),
        "greet" => "Greet".into(),
        "jump" => "Jump".into(),
        "drop" => "Drop carried".into(),
        "sneak" => "Sneak (hold)".into(),
        "sneak_toggle" => "Sneak (toggle)".into(),
        "pause" => "Pause menu".into(),
        "skip" => "Skip time".into(),
        "save" => "Quick save".into(),
        "load" => "Quick load".into(),
        "reach" => "Reachability overlay".into(),
        other => super::title_case(other),
    }
}

const KEY_ORDER: &[&str] = &[
    "forward", "back", "left", "right", "run", "up", "down", "turn_left", "turn_right",
    "mode", "fly", "top", "cutaway", "view", "markers",
    "help", "hud", "settings", "map", "fullscreen", "debug", "screenshot", "mark", "record",
    "use", "knock", "carry", "kingdom", "call", "swipe", "greet", "jump", "drop",
    "sneak", "sneak_toggle", "pause", "skip", "save", "load", "reach",
];

pub fn section_before(i: usize, ordered_keys: &[String]) -> Option<&'static str> {
    if i == 0 {
        return Some("AUDIO");
    }
    if i == 2 {
        return Some("CAMERA & DISPLAY");
    }
    if i >= LINES.len() {
        if i == LINES.len() + ordered_keys.len() {
            return Some("RESET");
        }
        let k = ordered_keys.get(i - LINES.len()).map(String::as_str);
        return match k {
            Some("forward") => Some("CONTROLS — MOVEMENT"),
            Some("mode") => Some("CONTROLS — CAMERA & INTERFACE"),
            Some("use") => Some("CONTROLS — PLAY"),
            _ => None,
        };
    }
    None
}

pub fn section_of(i: usize, ordered_keys: &[String]) -> &'static str {
    (0..=i).rev().find_map(|row| section_before(row, ordered_keys)).unwrap_or("SETTINGS")
}

pub fn slider_frac(value: f64, lo: f64, hi: f64) -> f32 {
    if hi > lo { ((value - lo) / (hi - lo)).clamp(0.0, 1.0) as f32 } else { 0.0 }
}

pub fn key_named(name: &str) -> Option<KeyCode> {
    KeyCode::from_reflect(&DynamicEnum::new(name, DynamicVariant::Unit))
}

pub fn key_name(k: KeyCode) -> String {
    format!("{k:?}")
}

pub fn key_label(k: KeyCode) -> String {
    match k {
        KeyCode::ShiftLeft => "Left Shift".into(),
        KeyCode::ShiftRight => "Right Shift".into(),
        KeyCode::ControlLeft => "Left Ctrl".into(),
        KeyCode::ControlRight => "Right Ctrl".into(),
        KeyCode::AltLeft => "Left Alt".into(),
        KeyCode::AltRight => "Right Alt".into(),
        KeyCode::ArrowUp => "Up".into(),
        KeyCode::ArrowDown => "Down".into(),
        KeyCode::ArrowLeft => "Left".into(),
        KeyCode::ArrowRight => "Right".into(),
        KeyCode::Escape => "Esc".into(),
        KeyCode::Backquote => "`".into(),
        KeyCode::Minus => "-".into(),
        KeyCode::Equal => "=".into(),
        KeyCode::BracketLeft => "[".into(),
        KeyCode::BracketRight => "]".into(),
        KeyCode::Backslash => "\\".into(),
        KeyCode::Semicolon => ";".into(),
        KeyCode::Quote => "'".into(),
        KeyCode::Comma => ",".into(),
        KeyCode::Period => ".".into(),
        KeyCode::Slash => "/".into(),
        KeyCode::NumpadAdd => "Num +".into(),
        KeyCode::NumpadSubtract => "Num -".into(),
        KeyCode::NumpadMultiply => "Num *".into(),
        KeyCode::NumpadDivide => "Num /".into(),
        _ => {
            let s = key_name(k);
            if let Some(r) = s.strip_prefix("Key").or_else(|| s.strip_prefix("Digit")) {
                r.to_string()
            } else if let Some(r) = s.strip_prefix("Numpad") {
                format!("Num {r}")
            } else {
                s
            }
        }
    }
}

pub fn file() -> PathBuf {
    map::defs::root().join("out").join("mapview_settings.toml")
}

impl Settings {
    pub fn label(&self, action: &str) -> String {
        self.keys.get(action).map(|k| key_label(*k)).unwrap_or_default()
    }

    pub fn defaults(d: &Defs) -> Result<Settings> {
        let mut keys = BTreeMap::new();
        for (action, name) in &d.controls.keys {
            keys.insert(action.clone(), key_named(name).ok_or_else(|| anyhow!("defs/render/controls.toml: {action} = {name} is not a key name"))?);
        }
        Ok(Settings {
            keys,
            volume: d.audio.volume as f64,
            ambient_volume: d.audio.ambient_volume as f64,
            sensitivity: 1.0,
            invert_y: false,
            fov: None,
            ui_scale: 1.0,
            vsync: d.window.vsync,
            fullscreen: false,
            head_bob: true,
            open: false,
            line: 0,
            scroll: 0,
            closed_frame: false,
            binding: None,
            confirm_reset: false,
        })
    }

    pub fn load(d: &Defs) -> Result<Settings> {
        let mut s = Settings::defaults(d)?;
        let f = file();
        if !f.is_file() {
            return Ok(s);
        }
        let saved: Saved = toml::from_str(&std::fs::read_to_string(&f)?).map_err(|e| anyhow!("reading {}: {e}", f.display()))?;
        s.volume = saved.volume.unwrap_or(s.volume).clamp(d.ui.volume[0], d.ui.volume[1]);
        s.ambient_volume = saved.ambient_volume.unwrap_or(s.ambient_volume).clamp(d.ui.volume[0], d.ui.volume[1]);
        s.sensitivity = saved.sensitivity.unwrap_or(s.sensitivity).clamp(d.ui.sensitivity[0], d.ui.sensitivity[1]);
        s.invert_y = saved.invert_y.unwrap_or(s.invert_y);
        s.fov = saved.fov.or(s.fov).map(|v| v.clamp(d.ui.fov[0], d.ui.fov[1]));
        s.ui_scale = saved.ui_scale.unwrap_or(s.ui_scale).clamp(d.ui.ui_scale[0], d.ui.ui_scale[1]);
        s.vsync = saved.vsync.unwrap_or(s.vsync);
        s.fullscreen = saved.fullscreen.unwrap_or(s.fullscreen);
        s.head_bob = saved.head_bob.unwrap_or(s.head_bob);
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
            volume: Some(self.volume),
            ambient_volume: Some(self.ambient_volume),
            sensitivity: Some(self.sensitivity),
            invert_y: Some(self.invert_y),
            fov: self.fov,
            ui_scale: Some(self.ui_scale),
            vsync: Some(self.vsync),
            fullscreen: Some(self.fullscreen),
            head_bob: Some(self.head_bob),
            keys: self.keys.iter().map(|(a, k)| (a.clone(), key_name(*k))).collect(),
        };
        let f = file();
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&f, toml::to_string(&saved)?).map_err(|e| anyhow!("writing {}: {e}", f.display()))
    }

    pub fn ordered_keys(&self) -> Vec<String> {
        let mut out: Vec<String> = KEY_ORDER.iter().filter(|k| self.keys.contains_key(**k)).map(|k| (*k).to_string()).collect();
        for k in self.keys.keys() {
            if !out.contains(k) {
                out.push(k.clone());
            }
        }
        out
    }

    pub fn conflicts(&self, action: &str) -> Vec<String> {
        let Some(&code) = self.keys.get(action) else { return vec![] };
        let allowed_pair = |a: &str, b: &str| matches!((a, b), ("up", "jump") | ("jump", "up"));
        self.keys
            .iter()
            .filter(|(a, &k)| a.as_str() != action && k == code && !allowed_pair(action, a))
            .map(|(a, _)| action_label(a))
            .collect()
    }

    pub fn rows(&self, d: &Defs) -> Vec<SettingRow> {
        let u = &d.ui;
        let fov = self.fov.unwrap_or(d.camera.fov);
        let vol_row = |label: &str, v: f64| SettingRow {
            label: label.into(),
            value: RowValue::Slider {
                frac: slider_frac(v, u.volume[0], u.volume[1]),
                label: if v <= 0.001 { "Muted".into() } else { format!("{:.0}%", v * 100.0) },
                muted: v <= 0.001,
            },
        };
        let mut out = vec![
            vol_row(LINES[0], self.volume),
            vol_row(LINES[1], self.ambient_volume),
            SettingRow {
                label: LINES[2].into(),
                value: RowValue::Slider {
                    frac: slider_frac(self.sensitivity, u.sensitivity[0], u.sensitivity[1]),
                    label: format!("{:.2}", self.sensitivity),
                    muted: false,
                },
            },
            SettingRow { label: LINES[3].into(), value: RowValue::Toggle(self.invert_y) },
            SettingRow {
                label: LINES[4].into(),
                value: RowValue::Slider {
                    frac: slider_frac(fov, u.fov[0], u.fov[1]),
                    label: format!("{fov:.0}°"),
                    muted: false,
                },
            },
            SettingRow {
                label: LINES[5].into(),
                value: RowValue::Slider {
                    frac: slider_frac(self.ui_scale, u.ui_scale[0], u.ui_scale[1]),
                    label: format!("{:.2}x", self.ui_scale),
                    muted: false,
                },
            },
            SettingRow { label: LINES[6].into(), value: RowValue::Toggle(self.vsync) },
            SettingRow { label: LINES[7].into(), value: RowValue::Toggle(self.fullscreen) },
            SettingRow { label: LINES[8].into(), value: RowValue::Toggle(self.head_bob) },
        ];
        for a in self.ordered_keys() {
            let Some(&k) = self.keys.get(&a) else { continue };
            let binding = self.binding.as_deref() == Some(a.as_str());
            let conflict = if binding {
                String::new()
            } else {
                let c = self.conflicts(&a);
                if c.is_empty() { String::new() } else { format!("also: {}", c.join(", ")) }
            };
            out.push(SettingRow {
                label: action_label(&a),
                value: RowValue::Key {
                    key: if binding { "Press a key (Esc cancels)".into() } else { key_label(k) },
                    conflict,
                    binding,
                },
            });
        }
        out.push(SettingRow {
            label: "Reset all to defaults".into(),
            value: RowValue::Reset {
                label: if self.confirm_reset { "Enter again to confirm".into() } else { "Enter".into() },
                armed: self.confirm_reset,
            },
        });
        out
    }

    pub fn row_count(&self) -> usize {
        LINES.len() + self.keys.len() + 1
    }

    pub fn open_modal(&mut self, d: &Defs) {
        self.open = true;
        self.confirm_reset = false;
        let n = self.row_count();
        self.keep_visible(n, d.ui.settings_visible.max(1));
    }

    pub fn keep_visible(&mut self, total: usize, visible: usize) {
        let vis = visible.max(1).min(total.max(1));
        if self.line < self.scroll {
            self.scroll = self.line;
        } else if self.line >= self.scroll + vis {
            self.scroll = self.line + 1 - vis;
        }
        self.scroll = self.scroll.min(total.saturating_sub(vis));
    }

    pub fn change(&mut self, step: f64, enter: bool, d: &Defs) -> bool {
        let u = &d.ui;
        let range = |v: f64, r: [f64; 3]| (v + step * r[2]).clamp(r[0], r[1]);
        let nudge = |slot: &mut f64, r: [f64; 3]| {
            let next = range(*slot, r);
            if (next - *slot).abs() <= 1e-9 {
                return false;
            }
            *slot = next;
            true
        };
        match self.line {
            0 => return nudge(&mut self.volume, u.volume),
            1 => return nudge(&mut self.ambient_volume, u.volume),
            2 => return nudge(&mut self.sensitivity, u.sensitivity),
            3 => self.invert_y = !self.invert_y,
            4 => {
                let cur = self.fov.unwrap_or(d.camera.fov);
                let next = range(cur, u.fov);
                if self.fov.is_some() && (next - cur).abs() <= 1e-9 {
                    return false;
                }
                self.fov = Some(next);
            }
            5 => return nudge(&mut self.ui_scale, u.ui_scale),
            6 => self.vsync = !self.vsync,
            7 => self.fullscreen = !self.fullscreen,
            8 => self.head_bob = !self.head_bob,
            _ => {
                if step <= 0.0 {
                    self.confirm_reset = false;
                    return false;
                }
                let idx = self.line - LINES.len();
                let ordered = self.ordered_keys();
                if let Some(action) = ordered.get(idx).cloned() {
                    self.binding = Some(action);
                } else if enter {
                    if !self.confirm_reset {
                        self.confirm_reset = true;
                        return true;
                    }
                    if let Ok(mut def) = Settings::defaults(d) {
                        def.open = self.open;
                        def.line = self.line;
                        def.scroll = self.scroll;
                        *self = def;
                    }
                } else {
                    return false;
                }
            }
        }
        true
    }

    pub fn reset_selected(&mut self, d: &Defs) -> bool {
        let Ok(def) = Settings::defaults(d) else { return false };
        let reset_f64 = |slot: &mut f64, target: f64| {
            if (*slot - target).abs() <= 1e-9 {
                return false;
            }
            *slot = target;
            true
        };
        let reset_eq = |slot: &mut bool, target: bool| {
            if *slot == target {
                return false;
            }
            *slot = target;
            true
        };
        match self.line {
            0 => return reset_f64(&mut self.volume, def.volume),
            1 => return reset_f64(&mut self.ambient_volume, def.ambient_volume),
            2 => return reset_f64(&mut self.sensitivity, def.sensitivity),
            3 => return reset_eq(&mut self.invert_y, def.invert_y),
            4 => {
                if self.fov == def.fov {
                    return false;
                }
                self.fov = def.fov;
                return true;
            }
            5 => return reset_f64(&mut self.ui_scale, def.ui_scale),
            6 => return reset_eq(&mut self.vsync, def.vsync),
            7 => return reset_eq(&mut self.fullscreen, def.fullscreen),
            8 => return reset_eq(&mut self.head_bob, def.head_bob),
            _ => {}
        }
        let ordered = self.ordered_keys();
        let Some(action) = ordered.get(self.line - LINES.len()) else { return false };
        let Some(&def_key) = def.keys.get(action) else { return false };
        if self.keys.get(action) == Some(&def_key) {
            return false;
        }
        self.keys.insert(action.clone(), def_key);
        true
    }

    pub fn is_slider(line: usize) -> bool {
        matches!(line, 0 | 1 | 2 | 4 | 5)
    }

    pub fn set_slider_frac(&mut self, frac: f64, d: &Defs) -> bool {
        let u = &d.ui;
        let f = frac.clamp(0.0, 1.0);
        let snap = |r: [f64; 3]| -> f64 {
            let raw = r[0] + (r[1] - r[0]) * f;
            let step = r[2].max(1e-9);
            let steps = ((raw - r[0]) / step).round();
            (r[0] + steps * step).clamp(r[0], r[1])
        };
        let assign = |slot: &mut f64, next: f64| -> bool {
            if (next - *slot).abs() <= 1e-9 {
                return false;
            }
            *slot = next;
            true
        };
        match self.line {
            0 => assign(&mut self.volume, snap(u.volume)),
            1 => assign(&mut self.ambient_volume, snap(u.volume)),
            2 => assign(&mut self.sensitivity, snap(u.sensitivity)),
            4 => {
                let cur = self.fov.unwrap_or(d.camera.fov);
                let next = snap(u.fov);
                if self.fov.is_some() && (next - cur).abs() <= 1e-9 {
                    return false;
                }
                self.fov = Some(next);
                true
            }
            5 => assign(&mut self.ui_scale, snap(u.ui_scale)),
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct KeyRepeat {
    key: Option<KeyCode>,
    timer: f64,
}

impl KeyRepeat {
    pub fn pulse(&mut self, keys: &ButtonInput<KeyCode>, candidates: &[KeyCode], dt: f64) -> Option<KeyCode> {
        for &k in candidates {
            if keys.just_pressed(k) {
                self.key = Some(k);
                self.timer = 0.32;
                return Some(k);
            }
        }
        if let Some(held) = self.key {
            if keys.pressed(held) {
                self.timer -= dt;
                if self.timer <= 0.0 {
                    self.timer = 0.065;
                    return Some(held);
                }
            } else {
                self.key = None;
            }
        }
        None
    }
}

#[derive(Component, Clone, Copy)]
pub struct RowSlot(pub usize);

#[derive(Component, Clone, Copy)]
pub struct SliderTrack(pub usize);

#[derive(Component, Clone, Copy)]
pub struct CategoryTab(pub usize);

#[derive(Component)]
pub struct ScrollRail;

#[derive(bevy::ecs::system::SystemParam)]
pub struct SettingsGeo<'w, 's> {
    rows: Query<'w, 's, (&'static RowSlot, &'static ComputedNode, &'static bevy::ui::UiGlobalTransform)>,
    sliders: Query<'w, 's, (&'static SliderTrack, &'static ComputedNode, &'static bevy::ui::UiGlobalTransform), Without<RowSlot>>,
    tabs: Query<'w, 's, (&'static CategoryTab, &'static ComputedNode, &'static bevy::ui::UiGlobalTransform), (Without<RowSlot>, Without<SliderTrack>)>,
    rail: Query<'w, 's, (&'static ComputedNode, &'static bevy::ui::UiGlobalTransform), (With<ScrollRail>, Without<RowSlot>, Without<SliderTrack>, Without<CategoryTab>)>,
    cards: Query<'w, 's, (&'static ComputedNode, &'static bevy::ui::UiGlobalTransform), (With<super::hud::ModalCard>, Without<RowSlot>, Without<SliderTrack>, Without<CategoryTab>, Without<ScrollRail>)>,
    close_btns: Query<'w, 's, (&'static ComputedNode, &'static bevy::ui::UiGlobalTransform), (With<super::hud::ModalClose>, Without<RowSlot>, Without<SliderTrack>, Without<CategoryTab>, Without<ScrollRail>, Without<super::hud::ModalCard>)>,
}

pub fn node_hovered(cursor: Option<Vec2>, node: &ComputedNode, at: &bevy::ui::UiGlobalTransform) -> bool {
    cursor.is_some_and(|p| node.contains_point(*at, p))
}

pub fn track_frac(p: Vec2, node: &ComputedNode, at: &bevy::ui::UiGlobalTransform) -> f64 {
    let w = node.size.x.max(1.0);
    let left = at.translation.x - w * 0.5;
    ((p.x - left) / w).clamp(0.0, 1.0) as f64
}

pub fn rail_frac(p: Vec2, node: &ComputedNode, at: &bevy::ui::UiGlobalTransform) -> f64 {
    let h = node.size.y.max(1.0);
    let top = at.translation.y - h * 0.5;
    ((p.y - top) / h).clamp(0.0, 1.0) as f64
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    mut s: ResMut<Settings>,
    mut help: Option<ResMut<super::hud::Help>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    geo: SettingsGeo,
    mut sound: MessageWriter<audio::Play>,
    mut repeat: Local<KeyRepeat>,
    mut scroll_acc: Local<f64>,
    mut dragging_slider: Local<Option<usize>>,
    mut dragging_rail: Local<bool>,
) {
    s.closed_frame = false;
    let open_key = s.keys.get("settings").copied();
    let help_key = s.keys.get("help").copied();
    let fs_key = s.keys.get("fullscreen").copied();
    let cursor = windows.single().ok().and_then(|w| w.physical_cursor_position());
    let over_card = geo.cards.iter().any(|(n, at)| n.size.x > 0.0 && n.size.y > 0.0 && node_hovered(cursor, n, at));
    let over_close = geo.close_btns.iter().any(|(n, at)| n.size.x > 0.0 && n.size.y > 0.0 && node_hovered(cursor, n, at));
    if let Some(action) = s.binding.clone() {
        *dragging_slider = None;
        *dragging_rail = false;
        if keys.just_pressed(KeyCode::Escape) {
            s.binding = None;
            s.closed_frame = true;
            sound.write(audio::Play::ui("ui_close"));
            return;
        }
        if let Some(k) = keys.get_just_pressed().next() {
            s.keys.insert(action, *k);
            s.binding = None;
            save(&s);
            sound.write(audio::Play::ui("click"));
        }
        return;
    }
    let close_settings = |s: &mut Settings, scroll_acc: &mut f64, dragging_slider: &mut Option<usize>, dragging_rail: &mut bool| {
        s.open = false;
        s.confirm_reset = false;
        *scroll_acc = 0.0;
        *dragging_slider = None;
        *dragging_rail = false;
    };
    if open_key.is_some_and(|k| keys.just_pressed(k)) {
        if s.open {
            close_settings(&mut s, &mut scroll_acc, &mut dragging_slider, &mut dragging_rail);
        } else {
            *scroll_acc = 0.0;
            *dragging_slider = None;
            *dragging_rail = false;
            s.open_modal(&defs);
            if let Some(h) = help.as_mut() {
                h.0 = false;
            }
        }
        sound.write(audio::Play::ui(if s.open { "ui_open" } else { "ui_close" }));
        return;
    }
    if s.open && help_key.is_some_and(|k| keys.just_pressed(k)) {
        close_settings(&mut s, &mut scroll_acc, &mut dragging_slider, &mut dragging_rail);
        if let Some(h) = help.as_mut() {
            h.0 = true;
        }
        s.closed_frame = true;
        sound.write(audio::Play::ui("ui_open"));
        return;
    }
    if !s.open
        && help.as_ref().is_some_and(|h| h.0)
        && (keys.just_pressed(KeyCode::Escape) || (buttons.just_pressed(MouseButton::Left) && cursor.is_some() && (!over_card || over_close)))
    {
        if let Some(h) = help.as_mut() {
            h.0 = false;
        }
        s.closed_frame = true;
        sound.write(audio::Play::ui("ui_close"));
        return;
    }
    if !s.open {
        repeat.key = None;
        *dragging_slider = None;
        *dragging_rail = false;
        if fs_key.is_some_and(|k| keys.just_pressed(k)) {
            s.fullscreen = !s.fullscreen;
            save(&s);
            if let Ok(mut w) = windows.single_mut() {
                apply(&s, &mut w);
            }
            sound.write(audio::Play::ui(if s.fullscreen { "ui_open" } else { "ui_close" }));
        }
        return;
    }
    if keys.just_pressed(KeyCode::Escape) || (buttons.just_pressed(MouseButton::Left) && cursor.is_some() && (!over_card || over_close)) {
        close_settings(&mut s, &mut scroll_acc, &mut dragging_slider, &mut dragging_rail);
        s.closed_frame = true;
        sound.write(audio::Play::ui("ui_close"));
        return;
    }
    let dt = time.delta_secs_f64().min(0.1);
    let n = s.row_count();
    let vis = defs.ui.settings_visible.max(1).min(n.max(1));
    let top = s.scroll.min(n.saturating_sub(vis));
    let prev_line = s.line;
    if !buttons.pressed(MouseButton::Left) {
        *dragging_slider = None;
        *dragging_rail = false;
    }
    let left_click = buttons.just_pressed(MouseButton::Left);
    let right_click = buttons.just_pressed(MouseButton::Right);
    let mut rail_handled = false;
    if let Some(p) = cursor {
        if let Ok((rn, rat)) = geo.rail.single() {
            if rn.size.y > 0.0 && (*dragging_rail || (left_click && rn.contains_point(*rat, p))) {
                *dragging_rail = true;
                rail_handled = true;
                let max_scroll = n.saturating_sub(vis);
                let next_scroll = (rail_frac(p, rn, rat) * max_scroll as f64).round() as usize;
                let next_scroll = next_scroll.min(max_scroll);
                if next_scroll != s.scroll {
                    s.scroll = next_scroll;
                    s.line = s.line.clamp(s.scroll, (s.scroll + vis - 1).min(n.saturating_sub(1)));
                    s.confirm_reset = false;
                    sound.write(audio::Play::ui_soft("ui_tick", 0.45));
                }
            }
        }
    }
    let mut tab_handled = rail_handled;
    if !rail_handled && left_click {
        let ordered = s.ordered_keys();
        let starts = category_starts(&ordered);
        for (CategoryTab(idx), node, at) in &geo.tabs {
            if node.size.y > 0.0 && node_hovered(cursor, node, at) {
                if let Some(&target) = starts.get(*idx) {
                    s.line = target.min(n.saturating_sub(1));
                    s.scroll = s.line.min(n.saturating_sub(vis));
                    s.confirm_reset = false;
                    tab_handled = true;
                    sound.write(audio::Play::ui_soft("ui_tick", 0.65));
                    break;
                }
            }
        }
    }
    if !tab_handled && keys.just_pressed(KeyCode::Tab) {
        let ordered = s.ordered_keys();
        let starts = category_starts(&ordered);
        let cur_cat = category_of(s.line, &ordered);
        let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
        let next_cat = if shift { (cur_cat + starts.len() - 1) % starts.len() } else { (cur_cat + 1) % starts.len() };
        s.line = starts[next_cat].min(n.saturating_sub(1));
        s.scroll = s.line.min(n.saturating_sub(vis));
        s.confirm_reset = false;
        sound.write(audio::Play::ui_soft("ui_tick", 0.65));
        return;
    }
    let mut slider_handled = tab_handled;
    if !tab_handled && left_click {
        if let Some(p) = cursor {
            for (SliderTrack(slot), node, at) in &geo.sliders {
                if node.size.x > 0.0 && node.size.y > 0.0 && node.contains_point(*at, p) {
                    let target = top + *slot;
                    if target < n && Settings::is_slider(target) {
                        s.line = target;
                        s.keep_visible(n, vis);
                        *dragging_slider = Some(target);
                        slider_handled = true;
                        if s.set_slider_frac(track_frac(p, node, at), &defs) {
                            save(&s);
                            sound.write(audio::Play::ui_soft("ui_tick", 0.7));
                        }
                        break;
                    }
                }
            }
        }
    } else if !tab_handled {
        if let (Some(target), Some(p)) = (*dragging_slider, cursor) {
            if target >= top && target < top + vis {
                let want_slot = target - top;
                if let Some((_, node, at)) = geo.sliders.iter().find(|(SliderTrack(sl), _, _)| *sl == want_slot) {
                    s.line = target;
                    slider_handled = true;
                    if s.set_slider_frac(track_frac(p, node, at), &defs) {
                        save(&s);
                        sound.write(audio::Play::ui_soft("ui_tick", 0.55));
                    }
                }
            }
        }
    }
    let mut clicked_step: Option<(f64, bool)> = None;
    if !slider_handled && (left_click || right_click) {
        for (RowSlot(slot), node, at) in &geo.rows {
            if node.size.y > 0.0 && node_hovered(cursor, node, at) {
                let target = top + *slot;
                if target < n {
                    s.line = target;
                    s.keep_visible(n, vis);
                    clicked_step = Some(if right_click { (-1.0, false) } else { (1.0, true) });
                    break;
                }
            }
        }
    }
    let rep = repeat.pulse(&keys, &[KeyCode::ArrowDown, KeyCode::ArrowUp, KeyCode::ArrowRight, KeyCode::ArrowLeft], dt);
    *scroll_acc += crate::camera::zoom::scroll_steps(&scroll);
    let mut wheel_steps: i64 = 0;
    while *scroll_acc >= 0.5 {
        *scroll_acc -= 0.5;
        wheel_steps += 1;
    }
    while *scroll_acc <= -0.5 {
        *scroll_acc += 0.5;
        wheel_steps -= 1;
    }
    if rep == Some(KeyCode::ArrowDown) {
        s.line = (s.line + 1) % n;
    } else if rep == Some(KeyCode::ArrowUp) {
        s.line = (s.line + n - 1) % n;
    } else if wheel_steps < 0 {
        s.line = (s.line + (-wheel_steps) as usize).min(n.saturating_sub(1));
    } else if wheel_steps > 0 {
        s.line = s.line.saturating_sub(wheel_steps as usize);
    }
    if keys.just_pressed(KeyCode::PageDown) {
        s.line = (s.line + vis).min(n - 1);
    }
    if keys.just_pressed(KeyCode::PageUp) {
        s.line = s.line.saturating_sub(vis);
    }
    if keys.just_pressed(KeyCode::Home) {
        s.line = 0;
    }
    if keys.just_pressed(KeyCode::End) {
        s.line = n.saturating_sub(1);
    }
    if s.line != prev_line {
        s.keep_visible(n, vis);
        s.confirm_reset = false;
        sound.write(audio::Play::ui_soft("ui_tick", 0.55));
    }
    if (keys.just_pressed(KeyCode::Backspace) || keys.just_pressed(KeyCode::Delete)) && s.reset_selected(&defs) {
        save(&s);
        if let Ok(mut w) = windows.single_mut() {
            apply(&s, &mut w);
        }
        sound.write(audio::Play::ui("click"));
        return;
    }
    let enter = keys.just_pressed(KeyCode::Enter) || clicked_step.is_some_and(|(_, e)| e);
    let fresh_lr = keys.just_pressed(KeyCode::ArrowRight) || keys.just_pressed(KeyCode::ArrowLeft) || clicked_step.is_some();
    let step = if let Some((st, _)) = clicked_step {
        st
    } else if keys.just_pressed(KeyCode::Enter) || rep == Some(KeyCode::ArrowRight) {
        1.0
    } else if rep == Some(KeyCode::ArrowLeft) {
        -1.0
    } else {
        return;
    };
    let is_slider = Settings::is_slider(s.line);
    if !enter && !fresh_lr && !is_slider {
        return;
    }
    if s.change(step, enter, &defs) {
        save(&s);
        if let Ok(mut w) = windows.single_mut() {
            apply(&s, &mut w);
        }
        sound.write(audio::Play::ui(if is_slider { "ui_tick" } else { "click" }));
    } else if fresh_lr && is_slider {
        sound.write(audio::Play::ui_soft("ui_deny", 0.45));
    }
}

fn save(s: &Settings) {
    if let Err(e) = s.save() {
        eprintln!("settings not saved: {e:#}");
    }
}

pub fn apply(s: &Settings, w: &mut Window) {
    w.present_mode = if s.vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync };
    w.mode = if s.fullscreen { WindowMode::BorderlessFullscreen(MonitorSelection::Current) } else { WindowMode::Windowed };
}
