use std::path::PathBuf;

use bevy::app::AppExit;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};

use crate::Settings;

const SAVE_DEBOUNCE_S: f32 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    Key(KeyCode),
    Mouse(MouseButton),
}

impl Bind {
    pub fn label(self) -> String {
        match self {
            Bind::Mouse(MouseButton::Left) => "LMB".into(),
            Bind::Mouse(MouseButton::Right) => "RMB".into(),
            Bind::Mouse(MouseButton::Middle) => "MMB".into(),
            Bind::Mouse(MouseButton::Back) => "Mouse 4".into(),
            Bind::Mouse(_) => "Mouse 5".into(),
            Bind::Key(k) => {
                let s = format!("{k:?}");
                let s = s.strip_prefix("Key").or_else(|| s.strip_prefix("Digit")).unwrap_or(&s);
                s.replace("Left", " L").replace("Right", " R").replace("Control", "Ctrl").trim().to_string()
            }
        }
    }

    fn word(self) -> String {
        match self {
            Bind::Key(k) => format!("{k:?}"),
            Bind::Mouse(m) => format!("Mouse{m:?}"),
        }
    }

    fn parse(s: &str) -> Option<Bind> {
        MICE.into_iter().map(Bind::Mouse).chain(KEYS.iter().copied().map(Bind::Key)).find(|b| b.word() == s)
    }
}

const MICE: [MouseButton; 5] = [MouseButton::Left, MouseButton::Right, MouseButton::Middle, MouseButton::Back, MouseButton::Forward];

macro_rules! keys {
    ($($k:ident)+) => { pub const KEYS: &[KeyCode] = &[$(KeyCode::$k),+]; };
}
keys!(KeyA KeyB KeyC KeyD KeyE KeyF KeyG KeyH KeyI KeyJ KeyK KeyL KeyM KeyN KeyO KeyP KeyQ KeyR KeyS KeyT KeyU KeyV KeyW KeyX KeyY KeyZ
    Digit0 Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Space Tab CapsLock Backquote Minus Equal Comma Period Slash Semicolon Quote BracketLeft BracketRight Backslash
    ShiftLeft ShiftRight ControlLeft ControlRight AltLeft AltRight ArrowUp ArrowDown ArrowLeft ArrowRight Insert Delete Home End PageUp PageDown F1 F2 F5 F6 F7 F8 F9 F10 F12);

macro_rules! acts {
    ($($act:ident $label:literal $group:literal $bind:expr;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Act { $($act),+ }

        pub const ACTS: &[(Act, &str, &str, Bind)] = &[$((Act::$act, $label, $group, $bind)),+];
    };
}

use Bind::{Key as K, Mouse as M};

acts! {
    Forward "Forward" "Move" K(KeyCode::KeyW);
    Back "Back" "Move" K(KeyCode::KeyS);
    Left "Left" "Move" K(KeyCode::KeyA);
    Right "Right" "Move" K(KeyCode::KeyD);
    Run "Run" "Move" K(KeyCode::ShiftLeft);
    Sneak "Sneak" "Move" K(KeyCode::ControlLeft);
    Jump "Jump" "Move" K(KeyCode::Space);
    Use "Use" "Act" K(KeyCode::KeyE);
    Carry "Carry" "Act" K(KeyCode::KeyR);
    Knock "Tip / Sabotage" "Act" K(KeyCode::KeyF);
    Call "Chatter / Lure" "Act" K(KeyCode::KeyQ);
    Sense "Animal senses" "Act" K(KeyCode::KeyC);
    Bite "Bite" "Act" M(MouseButton::Left);
    Claw "Claw" "Act" M(MouseButton::Right);
    Feed "Feed" "Act" K(KeyCode::KeyG);
    Recruit "Recruit" "Act" K(KeyCode::KeyY);
    Follow "Follow" "Squad orders" K(KeyCode::Digit1);
    Stay "Stay" "Squad orders" K(KeyCode::Digit2);
    Attack "Attack" "Squad orders" K(KeyCode::Digit3);
    Decoy "Decoy" "Squad orders" K(KeyCode::Digit4);
    Escape "Pull out" "Squad orders" K(KeyCode::Digit5);
    Shelter "Shelter" "Interface" K(KeyCode::Tab);
    Map "Map" "Interface" K(KeyCode::KeyM);
    View "Camera" "Interface" K(KeyCode::KeyV);
    Recentre "Look ahead" "Interface" M(MouseButton::Middle);
    Save "Quick save" "Interface" K(KeyCode::F5);
    Load "Quick load" "Interface" K(KeyCode::F9);
    Screenshot "Screenshot" "Interface" K(KeyCode::F12);
    Video "Record video" "Interface" K(KeyCode::F10);
}

#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Prefs {
    pub sensitivity: f32,
    pub invert_y: bool,
    pub follow: bool,
    pub fov: f32,
    pub ui: f32,
    pub fullscreen: bool,
    pub vsync: bool,
    pub toggle_run: bool,
    pub toggle_sneak: bool,
    pub binds: Vec<Bind>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            sensitivity: 1.0,
            invert_y: false,
            follow: false,
            fov: 60.0,
            ui: 1.0,
            fullscreen: true,
            vsync: true,
            toggle_run: false,
            toggle_sneak: false,
            binds: ACTS.iter().map(|a| a.3).collect(),
        }
    }
}

fn file() -> PathBuf {
    area::data_dir().join("settings.txt")
}

fn write_prefs(prefs: &Prefs) {
    let saved = std::fs::create_dir_all(area::data_dir()).and_then(|()| std::fs::write(file(), prefs.to_text()));
    if let Err(e) = saved {
        eprintln!("urban_life: settings: {e}");
    }
}

impl Prefs {
    pub fn bind(&self, a: Act) -> Bind {
        self.binds[a as usize]
    }

    pub fn rebind(&mut self, a: Act, b: Bind) -> Option<Act> {
        let old = self.binds[a as usize];
        let other = self.binds.iter().position(|x| *x == b).filter(|i| *i != a as usize);
        if let Some(i) = other {
            self.binds[i] = old;
        }
        self.binds[a as usize] = b;
        other.map(|i| ACTS[i].0)
    }

    fn to_text(&self) -> String {
        let mut s = format!("sensitivity {}\nfov {}\nui {}\n", self.sensitivity, self.fov, self.ui);
        for (k, v) in [("invert_y", self.invert_y), ("follow", self.follow), ("fullscreen", self.fullscreen), ("vsync", self.vsync), ("toggle_run", self.toggle_run), ("toggle_sneak", self.toggle_sneak)] {
            s += &format!("{k} {v}\n");
        }
        for (a, ..) in ACTS {
            s += &format!("bind.{a:?} {}\n", self.bind(*a).word());
        }
        s
    }

    fn parse(text: &str) -> Prefs {
        let mut p = Prefs::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once(' ')) {
            let num = |lo: f32, hi: f32, now: f32| v.parse::<f32>().ok().filter(|x| x.is_finite()).map_or(now, |x| x.clamp(lo, hi));
            match k {
                "sensitivity" => p.sensitivity = num(0.2, 3.0, p.sensitivity),
                "fov" => p.fov = num(45.0, 90.0, p.fov),
                "ui" => p.ui = num(0.7, 1.5, p.ui),
                "invert_y" => p.invert_y = v == "true",
                "follow" => p.follow = v == "true",
                "fullscreen" => p.fullscreen = v == "true",
                "vsync" => p.vsync = v == "true",
                "toggle_run" => p.toggle_run = v == "true",
                "toggle_sneak" => p.toggle_sneak = v == "true",
                _ => {
                    let act = k.strip_prefix("bind.").and_then(|n| ACTS.iter().find(|a| format!("{:?}", a.0) == n));
                    if let (Some(a), Some(b)) = (act, Bind::parse(v)) {
                        p.binds[a.0 as usize] = b;
                    }
                }
            }
        }
        p
    }
}

#[derive(SystemParam)]
pub struct Binds<'w> {
    pub prefs: Res<'w, Prefs>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    mouse: Res<'w, ButtonInput<MouseButton>>,
    covered: Res<'w, Covered>,
}

impl Binds<'_> {
    pub fn open(&self) -> bool {
        !self.covered.0
    }

    pub fn pressed(&self, a: Act) -> bool {
        match self.prefs.bind(a) {
            Bind::Key(k) => self.keys.pressed(k),
            Bind::Mouse(m) => self.mouse.pressed(m),
        }
    }

    pub fn just_pressed(&self, a: Act) -> bool {
        match self.prefs.bind(a) {
            Bind::Key(k) => self.keys.just_pressed(k),
            Bind::Mouse(m) => self.mouse.just_pressed(m),
        }
    }

    pub fn any_key(&self) -> bool {
        self.keys.get_just_pressed().next().is_some()
    }

    pub fn fresh(&self) -> Option<Bind> {
        let key = self.keys.get_just_pressed().copied().find(|k| KEYS.contains(k)).map(Bind::Key);
        key.or_else(|| self.mouse.get_just_pressed().copied().find(|m| MICE.contains(m)).map(Bind::Mouse))
    }
}

#[derive(Resource, Default)]
struct PendingSave(Option<f32>);

pub struct PrefsPlugin;

impl Plugin for PrefsPlugin {
    fn build(&self, app: &mut App) {
        let scripted = app.world().resource::<Settings>().scripted();
        let saved = if scripted { None } else { std::fs::read_to_string(file()).ok() };
        app.insert_resource(saved.map_or_else(Prefs::default, |t| Prefs::parse(&t)))
            .init_resource::<Covered>()
            .init_resource::<PendingSave>()
            .add_systems(Update, (fit_window, apply, store))
            .add_systems(Last, flush);
    }
}

#[derive(Resource, Default)]
pub struct Covered(pub bool);

pub const UI_SIZE: Vec2 = Vec2::new(1280.0, 800.0);

fn fit_window(windows: Query<&Window>, prefs: Res<Prefs>, covered: Res<Covered>, mut scale: ResMut<UiScale>) {
    let Ok(w) = windows.single() else { return };
    let fit = ((w.width() / UI_SIZE.x).min(w.height() / UI_SIZE.y) * if covered.0 { 1.0 } else { prefs.ui }).max(0.1);
    if scale.0 != fit {
        scale.0 = fit;
    }
}

fn apply(prefs: Res<Prefs>, settings: Res<Settings>, mut window: Query<&mut Window, With<PrimaryWindow>>) {
    if !prefs.is_changed() || settings.scripted() {
        return;
    }
    if let Ok(mut w) = window.single_mut() {
        let mode = if prefs.fullscreen { WindowMode::BorderlessFullscreen(MonitorSelection::Current) } else { WindowMode::Windowed };
        if w.mode != mode {
            w.mode = mode;
        }
        let present = if prefs.vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync };
        if w.present_mode != present {
            w.present_mode = present;
        }
    }
}

fn store(prefs: Res<Prefs>, settings: Res<Settings>, time: Res<Time<Real>>, mut pending: ResMut<PendingSave>) {
    if settings.scripted() {
        return;
    }
    let now = time.elapsed_secs();
    if prefs.is_changed() && !prefs.is_added() {
        pending.0 = Some(now + SAVE_DEBOUNCE_S);
    }
    if pending.0.is_some_and(|at| now >= at) {
        pending.0 = None;
        write_prefs(&prefs);
    }
}

fn flush(mut exits: MessageReader<AppExit>, prefs: Res<Prefs>, settings: Res<Settings>, mut pending: ResMut<PendingSave>) {
    if exits.read().next().is_some() && !settings.scripted() && pending.0.take().is_some() {
        write_prefs(&prefs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_swaps_keep_keys_unique() {
        let mut p = Prefs { sensitivity: 1.5, invert_y: true, fov: 75.0, ..default() };
        p.rebind(Act::Jump, Bind::Key(KeyCode::KeyE));
        assert_eq!(p.bind(Act::Use), Bind::Key(KeyCode::Space));
        assert_eq!(Prefs::parse(&p.to_text()), p);
        assert!(ACTS.iter().all(|a| Bind::parse(&a.3.word()) == Some(a.3)));
    }

    #[test]
    fn bad_settings_fall_back() {
        assert_eq!(Prefs::parse("sensitivity nan\nfov x\nbind.Jump Nope\nrubbish"), Prefs::default());
        assert_eq!(Prefs::parse("fov 500").fov, 90.0);
        assert!(!Prefs::default().follow);
    }
}
