//! Sound: adaptive music and the sound effects of the neighbourhood.
//!
//! Every sample is computed by `synth.rs` at start-up (self-made, no recordings; see ATTRIBUTION.md).
//!
//! * **Music** is four looping layers (night bed, tension drone, heartbeat pulse, chase hats and stabs).
//!   Their volumes follow [`Tension`](crate::feel::Tension): in a quiet street you hear crickets and a
//!   low pad; when a scheme heats up the drone swells in, then the heartbeat, then the chase.
//! * **Effects** answer the journal and the figures on screen: bin lids, dog barks and cat hisses, a
//!   person's shout in their own voice (`ui/tells.rs`), screen doors, sprinklers, porch lights, stingers.
//!
//! F9 mutes everything; `PEST_HEIST_MUTE=1` starts muted. No audio device is not an error: the game is
//! simply silent.

use std::num::NonZero;
use std::sync::Arc;

use bevy::audio::{AddAudioSource, AudioPlayer, AudioSink, AudioSinkPlayback, Decodable, PlaybackSettings, Volume};
use bevy::prelude::*;
use sim::core::EventKind;
use sim::humans::{Alert, Tell};
use sim::schemes::SchemeEvent;
use sim::World as SimWorld;

use crate::feel::{Beats, Tension};
use crate::session::Session;
use crate::synth::{self, Sfx};
use crate::ui::humans::{figures, FigureKind};
use crate::ui::tells;
use crate::Settings;

/// Mono PCM computed in code, playable as a Bevy audio source.
#[derive(Asset, TypePath, Clone)]
pub struct Pcm(Arc<Vec<f32>>);

impl Decodable for Pcm {
    type Decoder = rodio::buffer::SamplesBuffer;

    fn decoder(&self) -> Self::Decoder {
        rodio::buffer::SamplesBuffer::new(NonZero::new(1).unwrap(), NonZero::new(synth::RATE).unwrap(), self.0.to_vec())
    }
}

pub struct AudioFeelPlugin;

impl Plugin for AudioFeelPlugin {
    fn build(&self, app: &mut App) {
        let muted = std::env::var_os("PEST_HEIST_MUTE").is_some();
        app.add_audio_source::<Pcm>()
            .insert_resource(Mute(muted))
            .add_systems(Startup, start_audio)
            .add_systems(Update, (toggle_mute, drive_music, play_effects).chain());
    }
}

#[derive(Resource)]
pub struct Mute(pub bool);

#[derive(Resource)]
struct Sounds {
    sfx: Vec<(Sfx, Handle<Pcm>)>,
}

impl Sounds {
    fn get(&self, s: Sfx) -> Option<&Handle<Pcm>> {
        self.sfx.iter().find(|(k, _)| *k == s).map(|(_, h)| h)
    }
}

#[derive(Component)]
struct MusicLayer(usize);

/// Master level of everything (the mix is built with headroom; this is the one knob).
const MASTER: f32 = 0.7;

fn start_audio(mut commands: Commands, mut pcm: ResMut<Assets<Pcm>>, settings: Res<Settings>, mut mute: ResMut<Mute>) {
    if settings.screenshot.is_some() || settings.headless || settings.replay.is_some() && settings.demo {
        mute.0 = true;
    }
    for (i, l) in synth::LAYERS.into_iter().enumerate() {
        let h = pcm.add(Pcm(Arc::new(synth::layer(l))));
        commands.spawn((AudioPlayer::<Pcm>(h), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0)), MusicLayer(i), Name::new(format!("music {l:?}"))));
    }
    let mut sfx = Vec::new();
    for s in synth::ALL_SFX.into_iter().chain([Sfx::Note]) {
        sfx.push((s, pcm.add(Pcm(Arc::new(synth::sfx(s))))));
    }
    commands.insert_resource(Sounds { sfx });
}

fn toggle_mute(keys: Res<ButtonInput<KeyCode>>, mut mute: ResMut<Mute>) {
    if keys.just_pressed(KeyCode::F9) {
        mute.0 = !mute.0;
    }
}

fn smooth(x: f32, lo: f32, hi: f32) -> f32 {
    let k = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// Gain of each music layer (`synth::LAYERS` order) at tension `level`: the bed shrinks a little as the
/// others take over, then drone, heartbeat and chase come in one after another.
pub fn layer_gains(level: f32) -> [f32; 4] {
    [0.55 - 0.25 * smooth(level, 0.3, 1.0), 0.55 * smooth(level, 0.05, 0.4), 0.6 * smooth(level, 0.35, 0.65), 0.55 * smooth(level, 0.68, 0.92)]
}

fn drive_music(tension: Res<Tension>, mute: Res<Mute>, time: Res<Time<Real>>, mut sinks: Query<(&mut AudioSink, &MusicLayer)>) {
    let gains = layer_gains(tension.level);
    let k = 1.0 - (-6.0 * time.delta_secs()).exp();
    for (mut sink, layer) in &mut sinks {
        let want = if mute.0 { 0.0 } else { gains[layer.0] * MASTER };
        let now = sink.volume().to_linear();
        sink.set_volume(Volume::Linear(now + (want - now) * k));
    }
}

fn distance(world: &SimWorld, at: sim::map::Vec2) -> f32 {
    let you = world.shared.bodies.get(&world.shared.player).map_or(at, |b| b.pos);
    ((at.x - you.x).powi(2) + (at.y - you.y).powi(2)).sqrt()
}

/// Louder when close: full inside 6 m, fading to a faint murmur by 70 m.
pub fn falloff(distance: f32) -> f32 {
    (1.0 - (distance - 6.0).max(0.0) / 64.0).clamp(0.08, 1.0)
}

/// Remembered between frames so that sounds fire on *changes*.
#[derive(Default)]
struct Memory {
    seen: usize,
    visible: Vec<(sim::EntityId, bool)>,
    bins: Vec<bool>,
    /// When each shouting/barking figure may make its next noise (real seconds).
    next_noise: Vec<(sim::EntityId, f32)>,
    started: bool,
}

#[allow(clippy::too_many_arguments)]
fn play_effects(
    mut commands: Commands,
    session: Res<Session>,
    sounds: Option<Res<Sounds>>,
    mute: Res<Mute>,
    time: Res<Time<Real>>,
    mut beats: ResMut<Beats>,
    mut mem: Local<Memory>,
) {
    let Some(sounds) = sounds else { return };
    let w = session.sim().world();
    let now = time.elapsed_secs();
    let mut play = |s: Sfx, level: f32| {
        if mute.0 || level <= 0.01 {
            return;
        }
        if let Some(h) = sounds.get(s) {
            commands.spawn((AudioPlayer::<Pcm>(h.clone()), PlaybackSettings::DESPAWN.with_volume(Volume::Linear((level * MASTER).min(1.0)))));
        }
    };
    let views = figures(w);

    // The first frame only learns the state of the world; it makes no noise.
    if !mem.started {
        mem.started = true;
        mem.seen = w.shared.journal.len();
        mem.visible = views.iter().map(|f| (f.id, f.visible)).collect();
        mem.bins = w.modules.humans.households.iter().map(|h| h.bin_out).collect();
        return;
    }

    // Journal events.
    let start = mem.seen.min(w.shared.journal.len());
    for e in &w.shared.journal[start..] {
        match &e.kind {
            EventKind::Scheme(s) => match s {
                SchemeEvent::WorkStarted { .. } => play(Sfx::BinLid, 0.8),
                SchemeEvent::Hauling { .. } => play(Sfx::BinLid, 0.5),
                SchemeEvent::Stinger { level, .. } => {
                    play(Sfx::Stinger(*level), 0.6 + 0.12 * *level as f32);
                    match level {
                        1 => play(Sfx::PorchClick, 0.6),
                        2 => play(Sfx::ScreenDoor, 0.7),
                        _ => {}
                    }
                }
                SchemeEvent::Succeeded { .. } => play(Sfx::Success, 0.7),
                SchemeEvent::Blown { .. } => play(Sfx::Caught, 0.8),
                _ => {}
            },
            EventKind::Captured { .. } | EventKind::PlayerCaught { .. } => play(Sfx::Caught, 0.9),
            EventKind::Rested(_) => play(Sfx::Note, 0.6),
            EventKind::DefenceAdded { place, .. } => {
                use sim::humans::defence::Place;
                match place {
                    Place::Bin => play(Sfx::BinLid, 0.6),
                    Place::Garden => play(Sfx::Sprinkler, 0.5),
                    Place::PetDoor => play(Sfx::ScreenDoor, 0.6),
                    Place::Den => play(Sfx::PorchClick, 0.6),
                }
            }
            _ => {}
        }
    }
    mem.seen = w.shared.journal.len();

    // People stepping through doors: a screen door squeak and slap.
    for f in views.iter().filter(|f| f.kind == FigureKind::Human) {
        if let Some((_, was)) = mem.visible.iter().find(|(id, _)| *id == f.id) {
            if *was != f.visible {
                play(Sfx::ScreenDoor, 0.7 * falloff(distance(w, f.pos)));
            }
        }
    }
    mem.visible = views.iter().map(|f| (f.id, f.visible)).collect();

    // Bins going out to the kerb and back in.
    for (i, hh) in w.modules.humans.households.iter().enumerate() {
        if mem.bins.get(i).is_some_and(|was| *was != hh.bin_out) {
            if let Some(p) = hh.bin_pos() {
                play(Sfx::BinLid, 0.8 * falloff(distance(w, p)));
            }
        }
    }
    mem.bins = w.modules.humans.households.iter().map(|h| h.bin_out).collect();

    // A garden sprinkler on its timer, somewhere near a house.
    if w.shared.tick % (53 * sim::TICKS_PER_SECOND as u64) == 0 {
        let near = w.modules.humans.households.iter().map(|h| distance(w, h.yard)).fold(f32::MAX, f32::min);
        if near < 60.0 {
            play(Sfx::Sprinkler, 0.5 * falloff(near));
        }
    }

    // Anyone shouting or barking keeps at it, in their own voice, every couple of seconds.
    let mut keep = Vec::new();
    for f in &views {
        let (sfx, every) = match (f.kind, f.tell) {
            (FigureKind::Dog, Tell::Barking) => (Sfx::Bark(tells::voice(f.id, f.kind)), 1.6),
            (FigureKind::Cat, Tell::Hissing) => (Sfx::Hiss, 4.0),
            (FigureKind::Human, Tell::Shouting) => (Sfx::Shout(tells::voice(f.id, f.kind)), 2.4),
            _ => continue,
        };
        if !f.visible || f.alert != Alert::Chasing {
            continue;
        }
        let due = mem.next_noise.iter().find(|(id, _)| *id == f.id).map_or(0.0, |(_, t)| *t);
        let next = if now >= due {
            play(sfx, 0.9 * falloff(distance(w, f.pos)));
            now + every
        } else {
            due
        };
        keep.push((f.id, next));
    }
    mem.next_noise = keep;

    if std::mem::take(&mut beats.near_miss_pending) {
        play(Sfx::NearMiss, 0.9);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_brings_layers_in_one_after_another() {
        let quiet = layer_gains(0.0);
        assert!(quiet[0] > 0.4 && quiet[1] == 0.0 && quiet[2] == 0.0 && quiet[3] == 0.0);
        let warm = layer_gains(0.3);
        assert!(warm[1] > 0.3 && warm[2] == 0.0);
        let hot = layer_gains(0.6);
        assert!(hot[2] > 0.3 && hot[3] == 0.0);
        let blown = layer_gains(1.0);
        assert!(blown[3] > 0.5 && blown[0] < quiet[0]);
        // Every layer is monotonic except the bed, which ducks.
        for l in 1..4 {
            let mut last = 0.0;
            for i in 0..=20 {
                let g = layer_gains(i as f32 / 20.0)[l];
                assert!(g >= last);
                last = g;
            }
        }
    }

    #[test]
    fn effects_fade_with_distance() {
        assert_eq!(falloff(2.0), 1.0);
        assert!(falloff(30.0) < falloff(10.0));
        assert!(falloff(500.0) >= 0.08);
    }

    #[test]
    fn pcm_decodes_to_the_synth_samples() {
        use rodio::Source;
        let d = Pcm(Arc::new(vec![0.0, 0.5, -0.5])).decoder();
        assert_eq!(d.sample_rate().get(), synth::RATE);
        assert_eq!(d.channels().get(), 1);
        assert_eq!(d.collect::<Vec<_>>(), vec![0.0, 0.5, -0.5]);
    }
}
