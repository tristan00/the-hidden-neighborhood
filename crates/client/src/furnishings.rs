use bevy::prelude::*;
use sim::humans::{Growing, ThingKind};
use crate::flora::leaves::LeafGeo;
use crate::flora::plant::{clump, Plant};
use crate::geom::Geo;
use crate::kit::Kit;
use crate::paint::candy;
use crate::props;
use crate::surface::Surface;

#[derive(Component)]
pub(crate) struct ThingView { i: usize, leaves: Entity, shown: (u8, u8, bool, bool) }

pub fn transform(t: &sim::humans::Thing, map: &sim::map::MapData, knocked: bool) -> Transform {
    let mut pose = Transform::from_translation(crate::geom::to_bevy(t.pos, map.thing_base(t))).with_rotation(Quat::from_rotation_y(t.facing.x.atan2(-t.facing.y)));
    if knocked {
        pose.rotation *= Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        pose.translation.y += t.radius_m * 0.9;
    }
    pose
}

pub fn spawn(commands: &mut Commands, meshes: &mut Assets<Mesh>, world: &crate::scene::IndoorMat, leaf: &crate::flora::leaves::LeafMat, play: &mechanics::Play) {
    let h = &play.world().modules.humans;
    for (i, t) in h.plan.things.iter().enumerate() {
        let state = &h.things[i];
        let (shape, growth) = mesh(t, state.seeds, state.plant, state.open);
        let leaves = commands.spawn((MeshMaterial3d(leaf.0.clone()), Transform::default(), Visibility::default())).id();
        if !growth.is_empty() {
            commands.entity(leaves).insert(Mesh3d(meshes.add(growth.into_mesh())));
        }
        commands.spawn((Mesh3d(meshes.add(shape.into_mesh())), MeshMaterial3d(world.world.clone()), transform(t, play.map(), state.knocked), ThingView { i, leaves, shown: (state.seeds, (state.plant * 4.0).ceil() as u8, state.knocked, state.open) })).add_child(leaves);
    }
}

pub fn sync(mut commands: Commands, dev: Option<Res<crate::devlevel::DevWorld>>, mut meshes: ResMut<Assets<Mesh>>, mut query: Query<(&mut ThingView, &Mesh3d, &mut Transform)>) {
    let Some(play) = dev.as_ref().map(|d| d.sim()) else { return; };
    let h = &play.world().modules.humans;
    for (mut view, handle, mut pose) in &mut query {
        let (thing, state) = (&h.plan.things[view.i], &h.things[view.i]);
        let next = (state.seeds, (state.plant * 4.0).ceil() as u8, state.knocked, state.open);
        if next == view.shown { continue; }
        if next.0 != view.shown.0 || next.1 != view.shown.1 || next.3 != view.shown.3 {
            let (shape, growth) = mesh(thing, state.seeds, state.plant, state.open);
            let _ = meshes.insert(handle.0.id(), shape.into_mesh());
            if growth.is_empty() {
                commands.entity(view.leaves).remove::<Mesh3d>();
            } else {
                commands.entity(view.leaves).insert(Mesh3d(meshes.add(growth.into_mesh())));
            }
        }
        if next.2 != view.shown.2 { *pose = transform(thing, play.map(), next.2); }
        view.shown = next;
    }
}

pub fn mesh(t: &sim::humans::Thing, seeds: u8, plant: f32, open: bool) -> (Geo, LeafGeo) {
    let (mut g, mut leaf) = (Geo::default(), LeafGeo::default());
    let mut k = Kit::new(&mut g, Vec3::ZERO, 0.0);
    let (r, h) = (t.radius_m, t.height_m);
    let soil = h * if t.kind == ThingKind::RaisedBed { 1.0 } else { 0.88 };
    if matches!(t.kind, ThingKind::Pot | ThingKind::RaisedBed | ThingKind::GardenBed | ThingKind::Planter) {
        k.paint(candy(226, 206, 156), Surface::Plain, 0.0);
        for s in 0..seeds {
            let a = s as f32 * 2.399 + t.look as f32 * 0.37;
            k.ball(Vec3::new(a.cos(), 0.0, a.sin()) * r * (0.2 + 0.5 * ((s as f32 * 0.61) % 1.0)) + Vec3::Y * (soil + 0.01), Vec3::new(0.016, 0.009, 0.011));
        }
        if plant > 0.0 && t.growing != Growing::Nothing {
            let kind = match t.growing {
                Growing::Plant => [Plant::Daisy, Plant::Rose, Plant::Fern, Plant::Lavender][(t.look % 4) as usize],
                _ => Plant::Herb,
            };
            for j in 0..if t.kind == ThingKind::Pot { 2 } else { 9 } {
                let a = j as f32 * 2.399 + t.look as f32;
                let off = if t.kind == ThingKind::Pot { 0.15 } else { 0.7 * ((j as f32 + 0.5) / 9.0).sqrt() };
                let tall = if t.growing == Growing::Seedlings { 0.12 } else { 0.18 + r * 0.9 };
                clump(&mut leaf, kind, Vec3::new(a.cos() * r * off, soil, a.sin() * r * off), tall.min(0.5) * plant, (t.look + 1) as u8 % 8, t.look * 31 + j);
            }
        }
    }
    match t.kind {
        ThingKind::Pot => props::pot(&mut k, Vec3::ZERO, r, h, [candy(176, 94, 62), candy(160, 82, 56), candy(118, 120, 126), candy(62, 74, 78)][(t.look % 4) as usize]),
        ThingKind::RaisedBed if t.from_yard.is_none() => props::planter(&mut k, r * 1.5, h),
        ThingKind::RaisedBed | ThingKind::GardenBed => {}
        ThingKind::Planter if t.from_prop.is_none() => props::planter(&mut k, r * 1.4, h),
        ThingKind::Planter | ThingKind::StreetBin | ThingKind::GreaseTrap => {}
        ThingKind::TrashCan => {
            let col = [candy(44, 78, 54), candy(58, 60, 62), candy(38, 70, 122), candy(96, 68, 46)][(t.look % 4) as usize];
            props::wheelie(&mut k, h, col, crate::paint::shade(col, 0.8), open);
        }
        ThingKind::RecyclingBin if t.from_prop.is_none() => {
            props::wheelie(&mut k, h, candy(38, 86, 152), candy(28, 66, 122), open);
        }
        ThingKind::RecyclingBin => {}
        ThingKind::FoodCaddy => props::food_caddy(&mut k, open),
        ThingKind::Compost => props::compost(&mut k, r * 1.6, h),
        ThingKind::CompostTumbler => props::compost_tumbler(&mut k, open),
        ThingKind::Dumpster => props::dumpster(&mut k, Vec3::new(r * 2.0, h, r * 1.1), candy(52, 92, 62)),
        ThingKind::BirdFeeder => props::bird_feeder(&mut k, h),
        ThingKind::BirdBath => props::bird_bath(&mut k, h),
        ThingKind::ChickenCoop => props::chicken_coop(&mut k),
        ThingKind::Wheelbarrow => props::wheelbarrow(&mut k),
        ThingKind::GardenBike => props::garden_bike(&mut k, t.look),
        ThingKind::GardenHose => props::garden_hose(&mut k),
        ThingKind::PatioUmbrella => props::patio_umbrella(&mut k, h, t.look),
        ThingKind::GardenChair => props::chair(&mut k, r * 1.4, h, t.look),
        ThingKind::GardenTable => props::table(&mut k, r, h, t.look),
        ThingKind::Bbq => props::bbq(&mut k, r.max(0.25), h.max(0.8), t.look % 2 == 1),
        ThingKind::PetBowl => props::bowls(&mut k),
        ThingKind::Kennel => props::kennel(&mut k, (r * 1.6).max(0.7), h.max(0.7)),
        ThingKind::WashingLine => props::airer(&mut k, r.max(1.0), h.max(1.8)),
    }
    (g, leaf)
}
