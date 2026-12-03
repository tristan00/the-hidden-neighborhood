use bevy::prelude::*;
use mechanics::{EntityId, EventKind};
use sim::humans::{DefenseKind, PeopleEvent, PetKind, Presence, Reaction, StrikeStage};

use crate::audio::{Audio, Sfx};
use crate::devlevel::{view::{CrewView, PetView}, DevWorld};
use crate::models::{ActionAnim, Gesture};
use crate::sandbox::{SandboxPlayer, SandboxView};

use super::{dist, PlayUi};

fn sound_for(e: &EventKind) -> Option<Sfx> {
    match e {
        EventKind::Knocked { .. } => Some(Sfx::BinCrash),
        EventKind::Opened { .. } => Some(Sfx::LidClank),
        EventKind::Ate => Some(Sfx::Eat),
        EventKind::Grabbed { .. } | EventKind::TakenIndoor { .. } => Some(Sfx::Rummage),
        EventKind::Dropped { is_mat: false, .. } => Some(Sfx::Toss),
        EventKind::Chattered => Some(Sfx::Chatter),
        EventKind::Defended(DefenseKind::Spraying) => Some(Sfx::Spray),
        EventKind::Swiped { hit: true, .. } => Some(Sfx::Impact),
        EventKind::Swiped { hit: false, .. } => Some(Sfx::Swipe),
        EventKind::Hurt { .. } => Some(Sfx::Impact),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn refresh(
    w: Res<DevWorld>,
    mut ui: ResMut<PlayUi>,
    audio: Option<Res<Audio>>,
    mut view: Option<ResMut<SandboxView>>,
    mut player_anim: Query<&mut ActionAnim, (With<SandboxPlayer>, Without<CrewView>, Without<PetView>)>,
    mut crew_anim: Query<(&CrewView, &mut ActionAnim), (Without<SandboxPlayer>, Without<PetView>)>,
    mut pet_anim: Query<(&PetView, &mut ActionAnim), (Without<SandboxPlayer>, Without<CrewView>)>,
) {
    let p = w.sim();
    let player_id = p.world().shared.player;
    let humans = &p.world().modules.humans;
    let journal = p.journal();
    let fresh = ui.seen.min(journal.len());
    let mut played: Vec<Sfx> = Vec::new();
    let mut play = |sfx: Sfx| {
        if let Some(a) = &audio {
            if !played.contains(&sfx) {
                a.play(sfx);
                played.push(sfx);
            }
        }
    };
    let mut jolt = |strength: f32| {
        if let Some(v) = view.as_deref_mut() {
            v.jolt = v.jolt.max(strength);
        }
    };
    for e in &journal[fresh..] {
        if let Some(sfx) = sound_for(&e.kind) {
            play(sfx);
        }
        let trigger_player = |g: Gesture, dur: f32, player_anim: &mut Query<&mut ActionAnim, (With<SandboxPlayer>, Without<CrewView>, Without<PetView>)>| {
            if let Ok(mut an) = player_anim.single_mut() {
                an.trigger(g, dur);
            }
        };
        match &e.kind {
            EventKind::Ate => trigger_player(Gesture::Eat, 0.36, &mut player_anim),
            EventKind::Grabbed { .. } | EventKind::TakenIndoor { .. } | EventKind::Dropped { .. } => {
                trigger_player(Gesture::Work, 0.34, &mut player_anim);
            }
            EventKind::Opened { .. } | EventKind::Knocked { .. } => {
                trigger_player(Gesture::Rear, 0.36, &mut player_anim);
            }
            EventKind::Chattered => trigger_player(Gesture::Threaten, 0.42, &mut player_anim),
            EventKind::Defended(DefenseKind::Spraying) => {
                trigger_player(Gesture::Spray, 0.65, &mut player_anim);
                jolt(0.35);
            }
            EventKind::Swiped { hit, counter } => {
                trigger_player(Gesture::Swipe, 0.32, &mut player_anim);
                if *hit {
                    jolt(if *counter { 0.65 } else { 0.40 });
                }
            }
            EventKind::Greeted => trigger_player(Gesture::Friendly, 0.55, &mut player_anim),
            EventKind::Hurt { heavy } => {
                trigger_player(Gesture::Flinch, 0.38, &mut player_anim);
                jolt(if *heavy { 1.0 } else { 0.65 });
                ui.hurt_flash = ui.hurt_flash.max(if *heavy { 1.0 } else { 0.72 });
            }
            _ => {}
        }
    }
    ui.seen = journal.len();

    if let Ok(mut an) = player_anim.single_mut() {
        match p.modules.survival.defense {
            DefenseKind::Curled => an.hold(Gesture::Curl),
            DefenseKind::PlayingDead => an.hold(Gesture::PlayDead),
            DefenseKind::Spraying => an.hold(Gesture::Spray),
            DefenseKind::None => {}
        }
    }

    let fresh_p = ui.seen_people.min(humans.events.len());
    let pet_kind = |id: EntityId| humans.pets.iter().find(|pet| pet.id == id).map(|pet| pet.kind);
    let me = w.game.me();
    for (_, ev) in &humans.events[fresh_p..] {
        let near = |id: EntityId| p.world().shared.bodies.get(&id).is_some_and(|b| dist(b.pos, me) <= 14.0);
        match *ev {
            PeopleEvent::Hissed { who } if near(who) => play(Sfx::CatHiss),
            PeopleEvent::Barked { who } if near(who) => play(Sfx::DogBark),
            PeopleEvent::PetTelegraph { who, .. } if near(who) => {
                play(if pet_kind(who) == Some(PetKind::Cat) { Sfx::CatHiss } else { Sfx::DogGrowl });
            }
            PeopleEvent::PetLunge { who, .. } if near(who) => {
                play(Sfx::Swipe);
                if let Some((_, mut an)) = pet_anim.iter_mut().find(|(pv, _)| pv.0 == who) {
                    an.trigger(if pet_kind(who) == Some(PetKind::Cat) { Gesture::Swipe } else { Gesture::Bite }, 0.30);
                }
            }
            PeopleEvent::PetWhiffed { who, .. } if near(who) => play(Sfx::Whiff),
            PeopleEvent::PetStruck { target, heavy, .. } => {
                if target == player_id {
                    play(Sfx::Impact);
                    jolt(if heavy { 1.0 } else { 0.65 });
                    ui.hurt_flash = ui.hurt_flash.max(if heavy { 1.0 } else { 0.72 });
                    if let Ok(mut an) = player_anim.single_mut() {
                        an.trigger(Gesture::Flinch, 0.38);
                    }
                } else if let Some((_, mut an)) = crew_anim.iter_mut().find(|(cv, _)| cv.0 == target) {
                    an.trigger(Gesture::Flinch, 0.38);
                }
            }
            PeopleEvent::PetHit { who, .. } => {
                play(if pet_kind(who) == Some(PetKind::Cat) { Sfx::CatYowl } else { Sfx::DogYelp });
                if let Some((_, mut an)) = pet_anim.iter_mut().find(|(pv, _)| pv.0 == who) {
                    an.trigger(Gesture::Flinch, 0.42);
                }
            }
            PeopleEvent::PetQuilled { who } => {
                play(Sfx::Quill);
                play(if pet_kind(who) == Some(PetKind::Cat) { Sfx::CatYowl } else { Sfx::DogYelp });
                jolt(0.45);
                if let Some((_, mut an)) = pet_anim.iter_mut().find(|(pv, _)| pv.0 == who) {
                    an.trigger(Gesture::Flinch, 0.50);
                }
            }
            PeopleEvent::PetSprayed { who } => {
                play(Sfx::Spray);
                play(if pet_kind(who) == Some(PetKind::Cat) { Sfx::CatYowl } else { Sfx::DogYelp });
                if let Some((_, mut an)) = pet_anim.iter_mut().find(|(pv, _)| pv.0 == who) {
                    an.trigger(Gesture::Flinch, 0.50);
                }
            }
            PeopleEvent::PetFled { who } if near(who) => {
                play(if pet_kind(who) == Some(PetKind::Cat) { Sfx::CatYowl } else { Sfx::DogYelp });
            }
            PeopleEvent::PetFed { who } if near(who) => play(Sfx::Eat),
            PeopleEvent::PetGreeted { who } if near(who) => {
                play(if pet_kind(who) == Some(PetKind::Cat) { Sfx::Purr } else { Sfx::DogPant });
            }
            _ => {}
        }
    }
    ui.seen_people = humans.events.len();
}

pub(super) fn draw_world_cues(w: Res<DevWorld>, ui: Res<PlayUi>, time: Res<Time>, mut gizmos: Gizmos) {
    if ui.covered() {
        return;
    }
    let p = w.sim();
    let map = p.map();
    let sh = &p.world().shared;
    let h = &p.world().modules.humans;
    let me = w.game.me();
    let near_r = 3.5;
    let breath = 0.8 + 0.2 * (time.elapsed_secs() * 2.5).sin();
    let ring = |gizmos: &mut Gizmos, pos: Vec3, radius: f32, col: Color| {
        gizmos.circle(Isometry3d::new(pos, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)), radius, col);
    };
    let fade = |d: f32| (1.0 - d / near_r).clamp(0.0, 1.0) * 0.32 * breath;

    for pet in &h.pets {
        if pet.presence == Presence::Away {
            continue;
        }
        let Some(body) = sh.bodies.get(&pet.id) else { continue };
        let d = dist(body.pos, me);
        if d > 8.0 {
            continue;
        }
        if let Reaction::Strike { dir, stage: StrikeStage::Windup, .. } = pet.life.reaction {
            let reach = if pet.kind == PetKind::Cat { 2.0 } else { 2.35 };
            let perp = sim::map::Vec2::new(-dir.y, dir.x);
            let a = 0.65 + 0.30 * (time.elapsed_secs() * 18.0).sin().abs();
            let col = Color::srgba(0.98, 0.34, 0.20, a);
            let pt = |p2: sim::map::Vec2| {
                let z = if pet.life.inside.is_some() { body.z } else { map.walking_height(p2) };
                crate::geom::to_bevy(p2, z + 0.06)
            };
            let origin = pt(body.pos);
            let left = pt(body.pos + dir * reach + perp * 0.58);
            let tip = pt(body.pos + dir * (reach + 0.22));
            let right = pt(body.pos + dir * reach - perp * 0.58);
            gizmos.line(origin, left, col);
            gizmos.line(origin, right, col);
            gizmos.line(left, tip, col);
            gizmos.line(right, tip, col);
            ring(&mut gizmos, origin, 0.42, col);
        }
    }

    for f in &h.dropped_food {
        let d = dist(f.pos, me);
        if d <= 8.0 {
            let a = (1.0 - d / 8.5).clamp(0.15, 0.65) * breath;
            ring(&mut gizmos, crate::geom::to_bevy(f.pos, f.z + 0.04), 0.28, Color::srgba(0.96, 0.80, 0.34, a));
        }
    }

    for (i, t) in h.plan.things.iter().enumerate() {
        let d = dist(t.pos, me);
        if d > near_r {
            continue;
        }
        let st = &h.things[i];
        let edible = mechanics::features::thing_food_kind(t.kind).is_some_and(|k| mechanics::survival::can_eat(sh.species, k));
        let has_goods = match t.kind {
            sim::humans::ThingKind::Pot | sim::humans::ThingKind::RaisedBed => st.seeds > 0 || st.plant > 0.0 || st.food > 0.0,
            sim::humans::ThingKind::TrashCan => !st.open || st.food > 0.0,
            _ => st.food > 0.0,
        };
        if !(edible && has_goods) && !t.kind.knockable() {
            continue;
        }
        let a = fade(d);
        let base_z = map.thing_base(t);
        ring(&mut gizmos, crate::geom::to_bevy(t.pos, base_z + 0.04), t.radius_m + 0.14, Color::srgba(0.98, 0.84, 0.42, a));
        if matches!(t.kind, sim::humans::ThingKind::Pot | sim::humans::ThingKind::RaisedBed) && (st.seeds > 0 || st.plant > 0.0) {
            ring(&mut gizmos, crate::geom::to_bevy(t.pos, base_z + t.height_m + 0.03), (t.radius_m * 0.85).max(0.12), Color::srgba(0.96, 0.90, 0.56, a * 1.1));
        }
    }

    for f in p.modules.survival.food.iter().filter(|f| f.stock > 0 && f.thing.is_none() && f.area.is_none() && mechanics::survival::can_eat(sh.species, f.kind)) {
        let d = dist(f.pos, me);
        if d <= near_r {
            ring(&mut gizmos, crate::geom::to_bevy(f.pos, map.walking_height(f.pos) + 0.05), f.radius.clamp(0.35, 0.85), Color::srgba(0.95, 0.80, 0.36, fade(d)));
        }
    }

    if p.modules.indoors.inside.is_some() {
        for (_, st, left) in p.modules.indoors.stashes(map) {
            let d = dist(st.pos, me);
            if left > 1e-3 && d <= near_r {
                ring(&mut gizmos, crate::geom::to_bevy(st.pos, st.z + 0.04), 0.35, Color::srgba(0.98, 0.82, 0.36, fade(d) * 1.2));
            }
        }
    }
}
