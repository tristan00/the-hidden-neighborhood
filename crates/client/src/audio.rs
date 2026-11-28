
use std::num::NonZero;
use std::sync::Arc;

use bevy::audio::{AddAudioSource, AudioPlayer, AudioSink, AudioSinkPlayback, Decodable, PlaybackSettings, Volume};
use bevy::prelude::*;
use mechanics::EventKind;
use sim::humans::{Alert, Tell};
use mechanics::schemes::SchemeEvent;
use sim::World as SimWorld;

use crate::feel::{Beats, Tension};
use crate::session::Session;
use crate::synth::{self, Sfx};
use crate::ui::humans::{figures, FigureKind};
use crate::ui::tells;
use crate::Settings;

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
        let muted = std::env::var_os("URBAN_LIFE_MUTE").is_some();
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

pub fn falloff(distance: f32) -> f32 {
    (1.0 - (distance - 6.0).max(0.0) / 64.0).clamp(0.08, 1.0)
}

#[derive(Default)]
struct Memory {
    seen: usize,
    visible: Vec<(sim::EntityId, bool)>,
    bins: Vec<bool>,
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

    if !mem.started {
        mem.started = true;
        mem.seen = session.sim().journal().len();
        mem.visible = views.iter().map(|f| (f.id, f.visible)).collect();
        mem.bins = w.modules.humans.households.iter().map(|h| h.bin_out).collect();
        return;
    }

    let start = mem.seen.min(session.sim().journal().len());
    for e in &session.sim().journal()[start..] {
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
    mem.seen = session.sim().journal().len();

    for f in views.iter().filter(|f| f.kind == FigureKind::Human) {
        if let Some((_, was)) = mem.visible.iter().find(|(id, _)| *id == f.id) {
            if *was != f.visible {
                play(Sfx::ScreenDoor, 0.7 * falloff(distance(w, f.pos)));
            }
        }
    }
    mem.visible = views.iter().map(|f| (f.id, f.visible)).collect();

    for (i, hh) in w.modules.humans.households.iter().enumerate() {
        if mem.bins.get(i).is_some_and(|was| *was != hh.bin_out) {
            if let Some(p) = hh.bin_pos() {
                play(Sfx::BinLid, 0.8 * falloff(distance(w, p)));
            }
        }
    }
    mem.bins = w.modules.humans.households.iter().map(|h| h.bin_out).collect();

    if w.shared.tick % (53 * sim::TICKS_PER_SECOND as u64) == 0 {
        let near = w.modules.humans.households.iter().map(|h| distance(w, h.yard)).fold(f32::MAX, f32::min);
        if near < 60.0 {
            play(Sfx::Sprinkler, 0.5 * falloff(near));
        }
    }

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
