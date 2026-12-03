
use std::sync::OnceLock;
use std::f32::consts::PI;

use bevy::prelude::*;

use crate::creature::{self, bird, limb, quad};
use crate::engine::gait::{Gait, Kind, Pose, Skeleton};

use sim::species::SpeciesDb;

use crate::people::{self, Figure};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pet {
    Labrador,
    Terrier,
    Tabby,
    BlackCat,
}

impl Pet {
    pub const ALL: [Pet; 4] = [Pet::Labrador, Pet::Terrier, Pet::Tabby, Pet::BlackCat];
    pub fn label(self) -> &'static str {
        match self {
            Pet::Labrador => "labrador",
            Pet::Terrier => "terrier",
            Pet::Tabby => "tabby cat",
            Pet::BlackCat => "black cat",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelKind<'a> {
    Species(&'a str),
    Person(Figure),
    Pet(Pet),
    Built(&'a str, Build),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Build {
    pub girth: f32,
    pub leg: f32,
    pub head: f32,
    pub torso: f32,
}

impl Build {
    pub const ADULT: Build = Build { girth: 1.0, leg: 1.0, head: 1.0, torso: 1.0 };

    pub fn of(bcs: u8, youth: f32) -> Build {
        let cond = bcs.clamp(1, 9) as f32 - 5.0;
        let girth = if cond >= 0.0 { 1.0 + 0.07 * cond } else { 1.0 + 0.06 * cond };
        let youth = youth.clamp(0.0, 1.0);
        Build { girth, leg: 1.0 + 0.12 * youth, head: 1.0 + 0.25 * youth, torso: (1.0 + 0.45 * (girth - 1.0)) * (1.0 - 0.1 * youth) }
    }
}

pub fn model_size_m(kind: ModelKind, species_length_cm: Option<f32>) -> f32 {
    match kind {
        ModelKind::Species(_) | ModelKind::Built(..) => species_length_cm.unwrap_or(50.0) / 100.0,
        ModelKind::Person(f) => f.height(),
        ModelKind::Pet(Pet::Labrador) => 0.95,
        ModelKind::Pet(Pet::Terrier) => 0.5,
        ModelKind::Pet(_) => 0.45,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Eat,
    Work,
    Rear,
    Crouch,
    Hiss,
    Growl,
    Coil,
    Swipe,
    Bite,
    Flinch,
    Recover,
    Flee,
    Curl,
    PlayDead,
    Spray,
    Threaten,
    Friendly,
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ActionAnim {
    pub oneshot: Option<(Gesture, f32, f32)>,
    pub held: Option<Gesture>,
    pub held_t: f32,
    pub held_w: f32,
    pub held_seen: bool,
}

impl ActionAnim {
    pub fn trigger(&mut self, kind: Gesture, duration: f32) {
        self.oneshot = Some((kind, 0.0, duration));
    }

    pub fn hold(&mut self, kind: Gesture) {
        if self.held != Some(kind) {
            self.held = Some(kind);
            self.held_t = 0.0;
        }
        self.held_seen = true;
    }

    fn advance(&mut self, dt: f32) {
        if let Some((_, ref mut el, dur)) = self.oneshot {
            *el += dt;
            if *el >= dur {
                self.oneshot = None;
            }
        }
        if self.held.is_some() {
            self.held_t += dt;
            if self.held_seen {
                self.held_w = (self.held_w + dt * 7.0).min(1.0);
            } else {
                self.held_w = (self.held_w - dt * 6.0).max(0.0);
                if self.held_w <= 0.0 {
                    self.held = None;
                    self.held_t = 0.0;
                }
            }
        }
        self.held_seen = false;
    }
}

#[derive(Component, Default)]
pub struct Locomotion {
    pub phase: f32,
    pub pace: f32,
    pub sneak: f32,
    pub flying: bool,
}

#[derive(Component, Default)]
pub struct Rig {
    pub body: Option<Entity>,
    pub bones: Vec<Entity>,
    pub air: Option<Entity>,
    pub tail: Vec<quad::Link>,
    pub skeleton: Option<Skeleton>,
}

impl Rig {
    pub fn skeleton(&self) -> Option<Skeleton> {
        self.skeleton
    }

    pub fn paws(&self) -> Vec<(Entity, Vec3)> {
        self.skeleton.iter().flat_map(|s| s.legs).enumerate().map(|(i, r)| (self.bones[limb::leg_bone(i, limb::TOES) as usize], Vec3::NEG_Y * r.ball.y)).collect()
    }
}

pub fn species_has_model(id: &str) -> bool {
    creature::known(id)
}

pub fn species_db() -> &'static SpeciesDb {
    static DB: OnceLock<SpeciesDb> = OnceLock::new();
    DB.get_or_init(|| {
        SpeciesDb::load(include_str!("../../../assets/data/species.ron")).expect("assets/data/species.ron is valid")
    })
}

pub fn species_length_m(id: &str) -> f32 {
    species_db().species.iter().find(|s| s.id == id).map_or(0.5, |s| s.length_cm / 100.0)
}

pub fn spawn_model(
    commands: &mut Commands,
    kind: ModelKind,
    size_m: f32,
    at: Transform,
    name: &str,
) -> Option<Entity> {
    let (animal, build) = match kind {
        ModelKind::Person(f) => return Some(people::spawn(commands, f, at, name)),
        ModelKind::Species(id) => (id, Build::ADULT),
        ModelKind::Built(id, b) => (id, b),
        ModelKind::Pet(p) => (p.label(), Build::ADULT),
    };
    if !creature::known(animal) {
        return None;
    }
    let animal = animal.to_string();
    let root = commands.spawn((Name::new(name.to_string()), at.with_scale(Vec3::splat(size_m)), Visibility::default(), Locomotion::default(), ActionAnim::default())).id();
    commands.queue(move |world: &mut World| creature::dress(world, root, &animal, build, size_m));
    Some(root)
}

fn turn(parts: &mut Query<&mut Transform>, e: Entity, q: Quat) {
    if let Ok(mut tr) = parts.get_mut(e) {
        tr.rotation = q;
    }
}

fn apply_gait(rig: &Rig, body: Entity, scale: f32, pose: &Pose, parts: &mut Query<&mut Transform>) {
    let (bp, br) = pose.body_in_root();
    if let Ok(mut tr) = parts.get_mut(body) {
        tr.translation = bp / scale;
        tr.rotation = br;
    }
    let bone = |b: u16| rig.bones[b as usize];
    for (i, (leg, r)) in pose.legs.iter().zip(rig.skeleton.iter().flat_map(|s| &s.legs)).enumerate() {
        for part in [limb::HIP, limb::UPPER] {
            if let Ok(mut tr) = parts.get_mut(bone(limb::leg_bone(i, part))) {
                tr.translation = r.hip + leg.root / scale;
            }
        }
        for (k, q) in leg.bones.into_iter().enumerate() {
            turn(parts, bone(limb::leg_bone(i, k as u16)), q);
        }
    }
    for (b, share) in [(quad::NECK, 0.45), (quad::HEAD, 0.55)] {
        turn(parts, bone(b), Quat::from_euler(EulerRot::YXZ, pose.head.x * share, pose.head.y * share, pose.head.z * share));
    }
    turn(parts, bone(quad::JAW), Quat::IDENTITY);
    for (b, yaw, arch, roll) in [(quad::PELVIS, -0.3, 0.7, 1.0), (quad::SPINE, 0.5, -1.0, -0.6), (quad::CHEST, 0.3, 0.3, -0.8)] {
        turn(parts, bone(b), Quat::from_euler(EulerRot::YXZ, pose.spine.x * yaw, pose.spine.y * arch, pose.spine.z * roll));
    }
    for (b, s) in [(quad::CHEST, 1.0 + pose.breath), (quad::NECK, 1.0 / (1.0 + pose.breath))] {
        if let Ok(mut tr) = parts.get_mut(bone(b)) {
            tr.scale = Vec3::new(s, s, 1.0);
        }
    }
    for (i, ear) in pose.ears.iter().enumerate() {
        turn(parts, bone(quad::EAR + i as u16), Quat::from_rotation_x(-ear.clamp(-0.35, 0.35)));
    }
    let free = pose.kind == Kind::Swim || pose.frame_pitch > 0.2;
    let mut at = pose.body_pos / scale;
    let mut turned = pose.body_rot;
    for (i, (bend, link)) in pose.tail.iter().zip(&rig.tail).enumerate() {
        at += turned * link.seat;
        let sway = Quat::from_rotation_y(bend.x) * Quat::from_rotation_x(-bend.y * link.swing);
        let slope = turned * sway * link.reach / link.reach.length();
        let least = if free { -1.0 } else { ((link.clear - at.y) / link.reach.length()).clamp(-0.9, 0.9) };
        let q = sway * Quat::from_rotation_x(slope.y.asin() - slope.y.max(least).asin());
        turn(parts, bone(quad::TAIL + i as u16), q);
        turned *= q;
    }
}

fn apply_action(rig: &Rig, body: Entity, anim: &ActionAnim, parts: &mut Query<&mut Transform>) {
    let (kind, u, env, t) = if let Some((k, el, dur)) = anim.oneshot {
        if dur <= 0.0 || el >= dur {
            return;
        }
        let u = (el / dur).clamp(0.0, 1.0);
        let env = (u * 5.0).min(1.0) * ((1.0 - u) * 3.0).min(1.0);
        (k, u, env, el)
    } else if let Some(k) = anim.held {
        if anim.held_w <= 0.001 {
            return;
        }
        (k, 0.5, anim.held_w, anim.held_t)
    } else {
        return;
    };
    let mul = |parts: &mut Query<&mut Transform>, b: u16, q: Quat| {
        if let Some(&e) = rig.bones.get(b as usize) {
            if let Ok(mut tr) = parts.get_mut(e) {
                tr.rotation *= q;
            }
        }
    };
    match kind {
        Gesture::Eat => {
            let chew = (t * 14.0).sin();
            mul(parts, quad::CHEST, Quat::from_rotation_x(-0.12 * env));
            mul(parts, quad::NECK, Quat::from_rotation_x((-0.45 + 0.08 * chew) * env));
            mul(parts, quad::HEAD, Quat::from_rotation_x((-0.38 + 0.12 * chew) * env));
            mul(parts, quad::JAW, Quat::from_rotation_x(-(0.18 + 0.16 * chew.abs()) * env));
        }
        Gesture::Work => {
            let dig = (t * 16.0).sin();
            mul(parts, quad::CHEST, Quat::from_rotation_x((-0.14 + 0.05 * dig) * env));
            mul(parts, quad::NECK, Quat::from_rotation_x(-0.34 * env));
            mul(parts, quad::HEAD, Quat::from_rotation_x((-0.26 + 0.08 * dig) * env));
            mul(parts, limb::leg_bone(0, limb::UPPER), Quat::from_rotation_x(-0.45 * dig.max(0.0) * env));
            mul(parts, limb::leg_bone(1, limb::UPPER), Quat::from_rotation_x(-0.45 * (-dig).max(0.0) * env));
        }
        Gesture::Rear => {
            let up = (u * PI).sin() * env;
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y += 0.12 * up;
                tr.rotation *= Quat::from_rotation_x(0.42 * up);
            }
            for i in 0..2 {
                mul(parts, limb::leg_bone(i, limb::UPPER), Quat::from_rotation_x(-0.7 * up));
            }
        }
        Gesture::Crouch => {
            let creep = (t * 6.0).sin() * 0.04;
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y -= 0.09 * env;
            }
            mul(parts, quad::SPINE, Quat::from_rotation_x(0.12 * env));
            mul(parts, quad::NECK, Quat::from_rotation_x(-0.24 * env));
            mul(parts, quad::HEAD, Quat::from_rotation_x(0.18 * env));
            for i in 0..2 { mul(parts, quad::EAR + i, Quat::from_rotation_x(0.18 * env)); }
            if !rig.tail.is_empty() {
                mul(parts, quad::TAIL, Quat::from_euler(EulerRot::YXZ, (t * 5.0).sin() * 0.28 * env, 0.25 * env + creep, 0.0));
            }
        }
        Gesture::Hiss => {
            let sway = (t * 8.0).sin() * 0.06;
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y += 0.07 * env;
            }
            mul(parts, quad::SPINE, Quat::from_euler(EulerRot::YXZ, sway * env, -0.52 * env, 0.0));
            mul(parts, quad::PELVIS, Quat::from_rotation_x(0.32 * env));
            mul(parts, quad::CHEST, Quat::from_rotation_x(0.24 * env));
            mul(parts, quad::HEAD, Quat::from_rotation_x(-0.20 * env));
            mul(parts, quad::JAW, Quat::from_rotation_x(-(0.44 + 0.08 * (t * 18.0).sin()) * env));
            for i in 0..2 { mul(parts, quad::EAR + i, Quat::from_rotation_x(0.45 * env)); }
            if !rig.tail.is_empty() {
                mul(parts, quad::TAIL, Quat::from_rotation_x(-0.55 * env));
            }
        }
        Gesture::Growl => {
            let tense = (t * 26.0).sin() * 0.03;
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y -= 0.04 * env;
                tr.rotation *= Quat::from_rotation_x(-0.08 * env);
            }
            mul(parts, quad::NECK, Quat::from_euler(EulerRot::YXZ, tense * env, -0.22 * env, 0.0));
            mul(parts, quad::HEAD, Quat::from_rotation_x(0.16 * env));
            mul(parts, quad::JAW, Quat::from_rotation_x(-(0.30 + 0.06 * (t * 20.0).sin()) * env));
            for i in 0..2 { mul(parts, quad::EAR + i, Quat::from_rotation_x(0.28 * env)); }
            if !rig.tail.is_empty() {
                mul(parts, quad::TAIL, Quat::from_rotation_x(-0.32 * env));
            }
        }
        Gesture::Coil => {
            let tremor = (t * 30.0).sin() * 0.03;
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y -= 0.11 * env;
                tr.translation.z += 0.10 * env;
                tr.rotation *= Quat::from_rotation_x(0.14 * env);
            }
            mul(parts, quad::SPINE, Quat::from_rotation_x(-0.28 * env));
            mul(parts, quad::NECK, Quat::from_euler(EulerRot::YXZ, tremor * env, -0.26 * env, 0.0));
            mul(parts, quad::JAW, Quat::from_rotation_x(-0.36 * env));
            mul(parts, limb::leg_bone(1, limb::UPPER), Quat::from_rotation_x(-0.65 * env));
            for i in 0..2 { mul(parts, quad::EAR + i, Quat::from_rotation_x(0.48 * env)); }
        }
        Gesture::Swipe => {
            let slash = (u * PI).sin() * env;
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y += 0.09 * slash;
                tr.translation.z -= 0.14 * slash;
                tr.rotation *= Quat::from_euler(EulerRot::YXZ, 0.28 * slash, 0.20 * slash, 0.0);
            }
            mul(parts, quad::SPINE, Quat::from_rotation_y(-0.32 * slash));
            mul(parts, quad::JAW, Quat::from_rotation_x(-0.34 * slash));
            mul(parts, limb::leg_bone(1, limb::UPPER), Quat::from_euler(EulerRot::YXZ, -0.45 * slash, -0.95 * slash, 0.30 * slash));
            mul(parts, limb::leg_bone(1, limb::LOWER), Quat::from_rotation_x(0.60 * slash));
        }
        Gesture::Bite => {
            let snap = (if u < 0.25 { -0.5 * (u / 0.25) } else { ((1.0 - (u - 0.25) / 0.75) * PI).sin() }) * env;
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.z -= 0.18 * snap;
                tr.rotation *= Quat::from_rotation_x(-0.16 * snap);
            }
            mul(parts, quad::NECK, Quat::from_rotation_x(-0.36 * snap));
            mul(parts, quad::HEAD, Quat::from_rotation_x(-0.30 * snap));
            mul(parts, quad::JAW, Quat::from_rotation_x(-(0.52 * (1.0 - u)).max(0.05) * env));
            for i in 0..2 { mul(parts, quad::EAR + i, Quat::from_rotation_x(0.32 * env)); }
        }
        Gesture::Flinch => {
            let hit = (u * PI).sin() * env;
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.z += 0.16 * hit;
                tr.translation.y += 0.06 * hit;
                tr.rotation *= Quat::from_euler(EulerRot::YXZ, 0.22 * hit, 0.24 * hit, 0.22 * (t * 26.0).sin() * hit);
            }
            mul(parts, quad::HEAD, Quat::from_rotation_x(0.36 * hit));
            mul(parts, quad::JAW, Quat::from_rotation_x(-0.32 * hit));
            for i in 0..2 { mul(parts, quad::EAR + i, Quat::from_rotation_x(0.45 * hit)); }
        }
        Gesture::Recover => {
            let pant = (t * 10.0).sin();
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y -= 0.06 * env;
            }
            mul(parts, quad::NECK, Quat::from_rotation_x((-0.26 + 0.04 * pant) * env));
            mul(parts, quad::HEAD, Quat::from_rotation_x(-0.12 * env));
            mul(parts, quad::JAW, Quat::from_rotation_x(-(0.20 + 0.12 * pant.abs()) * env));
        }
        Gesture::Flee => {
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y -= 0.05 * env;
            }
            for i in 0..2 { mul(parts, quad::EAR + i, Quat::from_rotation_x(0.55 * env)); }
            if !rig.tail.is_empty() {
                mul(parts, quad::TAIL, Quat::from_rotation_x(0.65 * env));
            }
        }
        Gesture::Curl => {
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y -= 0.14 * env;
                tr.rotation *= Quat::from_rotation_x(-0.22 * env);
            }
            mul(parts, quad::SPINE, Quat::from_rotation_x(-0.72 * env));
            mul(parts, quad::PELVIS, Quat::from_rotation_x(-0.58 * env));
            mul(parts, quad::CHEST, Quat::from_rotation_x(-0.45 * env));
            mul(parts, quad::NECK, Quat::from_rotation_x(-0.65 * env));
            mul(parts, quad::HEAD, Quat::from_rotation_x(-0.55 * env));
            for i in 0..4 {
                mul(parts, limb::leg_bone(i, limb::UPPER), Quat::from_rotation_x(0.75 * env));
            }
        }
        Gesture::PlayDead => {
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y -= 0.16 * env;
                tr.rotation *= Quat::from_rotation_z(1.42 * env);
            }
            mul(parts, quad::NECK, Quat::from_rotation_x(-0.25 * env));
            mul(parts, quad::JAW, Quat::from_rotation_x(-0.42 * env));
            for i in 0..4 {
                mul(parts, limb::leg_bone(i, limb::UPPER), Quat::from_rotation_x(0.32 * env));
            }
        }
        Gesture::Spray => {
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y += 0.08 * env;
                tr.rotation *= Quat::from_rotation_x(-0.34 * env);
            }
            mul(parts, quad::PELVIS, Quat::from_rotation_x(0.52 * env));
            if !rig.tail.is_empty() {
                mul(parts, quad::TAIL, Quat::from_rotation_x(-1.05 * env));
            }
        }
        Gesture::Threaten => {
            let puff = (u * PI).sin() * env;
            if let Ok(mut tr) = parts.get_mut(body) {
                tr.translation.y += 0.14 * puff;
                tr.rotation *= Quat::from_rotation_x(0.36 * puff);
            }
            mul(parts, quad::SPINE, Quat::from_rotation_x(-0.30 * puff));
            mul(parts, quad::NECK, Quat::from_rotation_x(0.22 * puff));
            mul(parts, quad::JAW, Quat::from_rotation_x(-0.40 * puff));
            for i in 0..2 { mul(parts, limb::leg_bone(i, limb::UPPER), Quat::from_rotation_x(-0.55 * puff)); }
        }
        Gesture::Friendly => {
            let wag = (t * 11.0).sin();
            mul(parts, quad::NECK, Quat::from_euler(EulerRot::YXZ, 0.14 * wag * env, 0.12 * env, 0.0));
            mul(parts, quad::HEAD, Quat::from_rotation_z(0.18 * env));
            if !rig.tail.is_empty() {
                mul(parts, quad::TAIL, Quat::from_euler(EulerRot::YXZ, 0.45 * wag * env, -0.42 * env, 0.0));
            }
        }
    }
}

pub fn animate_creatures(
    time: Res<Time>,
    mut creatures: Query<(&Rig, &Locomotion, Option<&Gait>, Option<&mut ActionAnim>)>,
    mut parts: Query<&mut Transform>,
    mut shown: Query<&mut Visibility>,
) {
    let dt = time.delta_secs();
    let t = time.elapsed_secs();
    for (rig, a, gait, mut anim) in &mut creatures {
        if let Some(ref mut an) = anim {
            an.advance(dt);
        }
        let Some(body) = rig.body else { continue };
        let pace = a.pace.min(1.3);
        let bob = (a.phase * 2.0).sin().abs() * 0.03 * pace;
        let mut drop = 0.08 * a.sneak;
        if let Some(sk) = rig.skeleton {
            if let Some((g, pose)) = gait.and_then(|g| g.pose.as_ref().map(|p| (g, p))) {
                apply_gait(rig, body, g.scale, pose, &mut parts);
                if let Some(ref an) = anim {
                    apply_action(rig, body, an, &mut parts);
                }
                continue;
            }
            for (i, r) in sk.legs.iter().enumerate() {
                let phase = a.phase + if i == 0 || i == 3 { 0.0 } else { PI };
                let up = phase.cos().max(0.0) * pace;
                let paw = r.ball * Vec3::new(1.0, 0.0, 1.0) + Vec3::new(0.0, up * r.l1 * 0.3 + drop - bob, phase.sin() * r.l1 * 0.6 * pace);
                for (k, q) in r.solve(Vec3::ZERO, paw, Quat::IDENTITY, (up < 0.1) as u8 as f32, 0.0, 1.5, 0.0).bones.into_iter().enumerate() {
                    turn(&mut parts, rig.bones[limb::leg_bone(i, k as u16) as usize], q);
                }
            }
            turn(&mut parts, rig.bones[quad::HEAD as usize], Quat::from_rotation_x((t * 0.9).sin() * 0.04 - 0.1 * a.sneak));
            turn(&mut parts, rig.bones[quad::JAW as usize], Quat::IDENTITY);
            for (i, &e) in rig.bones[quad::TAIL as usize..].iter().take(rig.tail.len()).enumerate() {
                turn(&mut parts, e, Quat::from_rotation_y((t * 1.7 + a.phase - i as f32 * 0.5).sin() * 0.09));
            }
        } else {
            if let Some(mut v) = rig.air.and_then(|e| shown.get_mut(e).ok()) {
                v.set_if_neq(if a.flying { Visibility::Inherited } else { Visibility::Hidden });
            }
            bird::animate(a, t + (body.index_u32() % 3) as f32, &rig.bones, &mut parts);
            drop = bob;
        }
        if let Ok(mut tr) = parts.get_mut(body) {
            tr.translation.y = bob - drop;
        }
    }
}
