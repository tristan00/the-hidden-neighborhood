use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;

use crate::devlevel::DevWorld;
use crate::pointer::Pointer;
use crate::prefs::{Act, Binds};
use crate::Settings;

const LOOK_RATE: f32 = 0.0025;
const KEY_LOOK_RATE: f32 = 1.8;
const ZOOM_RATE: f32 = 0.12;

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct Controls {
    pub wish: Vec2,
    pub run: bool,
    pub sneak: bool,
    pub jump: bool,
    pub jump_held: bool,
    pub look: Vec2,
    pub zoom: f32,
    pub recentre: bool,
}

impl Controls {
    pub fn read(b: &Binds, playing: bool, held: &Held, keys: &ButtonInput<KeyCode>, motion: Vec2, scroll: f32, dt: f32) -> Controls {
        let axis = |pos: Act, neg: Act| b.pressed(pos) as i32 as f32 - b.pressed(neg) as i32 as f32;
        let turn = if playing { 0.0 } else { keys.pressed(KeyCode::KeyQ) as i32 as f32 - keys.pressed(KeyCode::KeyE) as i32 as f32 };
        let tilt = if b.prefs.invert_y { -1.0 } else { 1.0 };
        Controls {
            wish: Vec2::new(axis(Act::Right, Act::Left), axis(Act::Forward, Act::Back)).clamp_length_max(1.0),
            run: held.is(0),
            sneak: held.is(1),
            jump: b.just_pressed(Act::Jump),
            jump_held: b.pressed(Act::Jump),
            look: -motion * Vec2::new(1.0, tilt) * LOOK_RATE * b.prefs.sensitivity + Vec2::X * turn * KEY_LOOK_RATE * dt,
            zoom: scroll * ZOOM_RATE,
            recentre: b.just_pressed(Act::Recentre),
        }
    }

    pub fn heading(&self, yaw: f32) -> MapVec2 {
        let (s, c) = yaw.sin_cos();
        MapVec2::new(c * self.wish.x - s * self.wish.y, s * self.wish.x + c * self.wish.y)
    }
}

#[derive(Clone, Copy)]
struct Key {
    just: bool,
    down: bool,
    toggles: bool,
}

#[derive(Default)]
pub struct Held {
    on: [bool; 2],
    last: usize,
}

impl Held {
    fn press(&mut self, keys: [Key; 2]) {
        for (k, key) in keys.into_iter().enumerate() {
            self.on[k] = if key.toggles { self.on[k] ^ key.just } else { key.down };
            if key.just && self.on[k] {
                self.last = k;
                self.on[1 - k] &= !keys[1 - k].toggles;
            }
        }
    }

    fn is(&self, k: usize) -> bool {
        self.on[k] && !(self.on[1 - k] && self.last != k)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn read(
    binds: Binds,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    pointer: Res<Pointer>,
    settings: Res<Settings>,
    dev: Option<Res<DevWorld>>,
    mut held: Local<Held>,
    mut controls: ResMut<Controls>,
) {
    if !(binds.open() && (pointer.captured || !settings.presses.is_empty())) {
        (*controls, *held) = (Controls::default(), Held::default());
        return;
    }
    let key = |a: Act, toggles: bool| Key { just: binds.just_pressed(a), down: binds.pressed(a), toggles };
    held.press([key(Act::Run, binds.prefs.toggle_run), key(Act::Sneak, binds.prefs.toggle_sneak)]);
    *controls = Controls::read(&binds, dev.is_some_and(|d| d.playing), &held, &keys, motion.delta, scroll.delta.y, time.delta_secs());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_of_run_and_sneak_pressed_wins_and_stays() {
        let mut h = Held::default();
        let (up, down, tap) = (Key { just: false, down: false, toggles: false }, Key { just: false, down: true, toggles: false }, Key { just: true, down: true, toggles: false });
        h.press([tap, up]);
        h.press([down, tap]);
        for _ in 0..5 {
            assert_eq!((h.is(0), h.is(1)), (false, true));
            h.press([down, down]);
        }
        h.press([down, up]);
        assert_eq!((h.is(0), h.is(1)), (true, false));
        h.press([up, tap]);
        h.press([tap, down]);
        for _ in 0..5 {
            assert_eq!((h.is(0), h.is(1)), (true, false));
            h.press([down, down]);
        }
        let t = |just: bool| Key { just, down: just, toggles: true };
        let mut h = Held::default();
        h.press([t(true), t(false)]);
        h.press([t(false), t(true)]);
        h.press([t(false), t(false)]);
        assert_eq!((h.is(0), h.is(1)), (false, true));
        h.press([t(false), t(true)]);
        assert_eq!((h.is(0), h.is(1)), (false, false));
    }
}
