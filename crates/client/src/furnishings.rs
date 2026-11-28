use bevy::prelude::*;
use sim::humans::{Growing, ThingKind};
use crate::geom::{Geo, rgb};

#[derive(Component)]
pub(crate) struct ThingView { i: usize, shown: (u8, u8, bool) }

pub fn transform(t: &sim::humans::Thing, map: &sim::map::MapData, knocked: bool) -> Transform {
    let mut pose = Transform::from_translation(crate::geom::to_bevy(t.pos, map.thing_base(t))).with_rotation(Quat::from_rotation_y(t.facing.x.atan2(-t.facing.y)));
    if knocked {
        pose.rotation *= Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        pose.translation.y += t.radius_m * 0.9;
    }
    pose
}

pub fn spawn(commands: &mut Commands, meshes: &mut Assets<Mesh>, mats: &mut Assets<StandardMaterial>, play: &mechanics::Play) {
    let h = &play.world().modules.humans;
    let material = mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.9, ..default() });
    for (i, t) in h.plan.things.iter().enumerate() {
        let state = &h.things[i];
        let shape = mesh(t, state.seeds, state.plant);
        commands.spawn((Mesh3d(meshes.add(shape.into_mesh())), MeshMaterial3d(material.clone()), transform(t, play.map(), state.knocked), ThingView { i, shown: (state.seeds, (state.plant * 4.0).ceil() as u8, state.knocked) }));
    }
}

pub fn sync(session: Option<Res<crate::session::Session>>, dev: Option<Res<crate::devlevel::DevWorld>>, mut meshes: ResMut<Assets<Mesh>>, mut query: Query<(&mut ThingView, &Mesh3d, &mut Transform)>) {
    let play = session.as_ref().map(|s| s.sim()).or_else(|| dev.as_ref().map(|d| &d.sim));
    let Some(play) = play else { return; };
    let h = &play.world().modules.humans;
    for (mut view, handle, mut pose) in &mut query {
        let (thing, state) = (&h.plan.things[view.i], &h.things[view.i]);
        let next = (state.seeds, (state.plant * 4.0).ceil() as u8, state.knocked);
        if next == view.shown { continue; }
        if next.0 != view.shown.0 || next.1 != view.shown.1 { let _ = meshes.insert(handle.0.id(), mesh(thing, state.seeds, state.plant).into_mesh()); }
        if next.2 != view.shown.2 { *pose = transform(thing, play.map(), next.2); }
        view.shown = next;
    }
}

fn pot_geo(g: &mut Geo, look: u32, seeds: u8, growing: Growing, plant: f32, h: f32, r: f32) {
    let terracotta = [rgb(186, 98, 64), rgb(170, 86, 58), rgb(120, 120, 126), rgb(64, 70, 66)][(look % 4) as usize];
    g.colour(terracotta);
    g.lathe(Vec3::ZERO, &[(r * 0.72, 0.0), (r * 0.98, h * 0.85), (r * 1.06, h * 0.86), (r * 1.06, h), (r * 0.95, h)], 10);
    g.colour(rgb(70, 48, 34));
    g.lathe(Vec3::new(0.0, h * 0.86, 0.0), &[(r * 0.95, 0.0), (r * 0.95, 0.012), (0.0, 0.013)], 10);
    g.colour(rgb(236, 222, 180));
    for k in 0..seeds {
        let a = k as f32 * 2.399 + look as f32 * 0.37;
        let rr = r * (0.25 + 0.55 * ((k as f32 * 0.61) % 1.0));
        g.blob(Vec3::new(a.cos() * rr, h * 0.88, a.sin() * rr), Vec3::new(0.018, 0.01, 0.012), 5);
    }
    let green = rgb(84, 150, 70);
    match growing {
        Growing::Seedlings if plant > 0.0 => {
            g.colour(green);
            for k in 0..3 {
                let a = k as f32 * 2.1 + 0.4;
                g.taper(Vec3::new(a.cos() * r * 0.4, h * 0.87, a.sin() * r * 0.4), Vec3::Y, 0.06 * plant, 0.008, 0.004, 4);
                g.blob(Vec3::new(a.cos() * r * 0.4, h * 0.87 + 0.06 * plant, a.sin() * r * 0.4), Vec3::new(0.022, 0.006, 0.014), 5);
            }
        }
        Growing::Plant | Growing::Vegetables if plant > 0.0 => {
            g.colour(if growing == Growing::Plant { rgb(110, 160, 80) } else { green });
            g.blob(Vec3::new(0.0, h + 0.12 * plant, 0.0), Vec3::new(r * 1.1, 0.16 * plant, r * 1.1), 7);
            if growing == Growing::Plant {
                g.colour(rgb(220, 90, 120));
                for k in 0..4 {
                    let a = k as f32 * 1.57 + 0.3;
                    g.blob(Vec3::new(a.cos() * r * 0.6, h + 0.2 * plant, a.sin() * r * 0.6), Vec3::splat(0.03), 5);
                }
            }
        }
        _ => {}
    }
}

pub fn mesh(t: &sim::humans::Thing, seeds: u8, plant: f32) -> Geo {
    let mut g = Geo::default();
    match t.kind {
        ThingKind::Pot => pot_geo(&mut g, t.look, seeds, t.growing, plant, t.height_m, t.radius_m),
        ThingKind::RaisedBed => {
            let top = t.height_m;
            g.colour(rgb(236, 222, 180));
            for k in 0..seeds {
                let a = k as f32 * 2.399;
                let rr = t.radius_m * 0.6 * ((k as f32 * 0.37) % 1.0);
                g.blob(Vec3::new(a.cos() * rr, top + 0.01, a.sin() * rr), Vec3::new(0.02, 0.01, 0.014), 5);
            }
            if plant > 0.0 {
                g.colour(rgb(80, 150, 70));
                for k in 0..6 {
                    let a = k as f32 * 1.05;
                    let rr = t.radius_m * 0.5;
                    g.blob(Vec3::new(a.cos() * rr, top + 0.1 * plant, a.sin() * rr), Vec3::new(0.12, 0.1 * plant, 0.12), 6);
                }
            }
        }
        ThingKind::TrashCan => {
            g.colour([rgb(40, 70, 50), rgb(60, 60, 64), rgb(40, 60, 110), rgb(110, 80, 40)][(t.look % 4) as usize]);
            g.cuboid(Vec3::new(0.0, t.height_m * 0.47, 0.0), Vec3::new(0.56, t.height_m * 0.94, 0.6), 0.0);
            g.colour(rgb(30, 34, 32));
            g.cuboid(Vec3::new(0.0, t.height_m * 0.97, 0.02), Vec3::new(0.6, 0.06, 0.66), 0.0);
        }
        ThingKind::Compost | ThingKind::Dumpster => {
            g.colour(if t.kind == ThingKind::Compost { rgb(40, 50, 40) } else { rgb(50, 90, 60) });
            let s = t.radius_m * 1.6;
            g.cuboid(Vec3::new(0.0, t.height_m * 0.5, 0.0), Vec3::new(s, t.height_m, s), 0.0);
        }
        ThingKind::GardenChair => {
            let h = t.height_m;
            let w = t.radius_m * 1.4;
            let style = t.look % 3;
            let colour = [rgb(150, 110, 70), rgb(220, 222, 211), rgb(68, 76, 73)][style as usize];
            g.paint(colour, if style == 0 { crate::surface::Surface::Boards } else { crate::surface::Surface::Plain }, 0.0);
            for slat in 0..5 {
                let x = w * ((slat as f32 + 0.5) / 5.0 - 0.5);
                g.cuboid(Vec3::new(x, h * 0.46, 0.0), Vec3::new(w * 0.17, 0.035, w * 0.85), 0.0);
                g.cuboid(Vec3::new(x, h * 0.76, w * 0.4), Vec3::new(w * 0.15, h * 0.43, 0.035), 0.0);
            }
            for side in [-1.0, 1.0] {
                g.cuboid(Vec3::new(side * w * 0.45, h * 0.67, 0.0), Vec3::new(0.045, 0.035, w * 0.85), 0.0);
                for z in [-w * 0.35, w * 0.35] {
                    g.cuboid(Vec3::new(side * w * 0.4, h * 0.3, z), Vec3::new(0.035, h * 0.6, 0.035), 0.0);
                }
            }
        }
        ThingKind::GardenTable => {
            let (h, r) = (t.height_m, t.radius_m);
            if t.look % 3 == 0 {
                g.paint(rgb(150, 110, 70), crate::surface::Surface::Boards, 0.0);
                for slat in 0..5 {
                    g.cuboid(Vec3::new(r * 1.4 * ((slat as f32 + 0.5) / 5.0 - 0.5), h - 0.02, 0.0), Vec3::new(r * 0.25, 0.04, r * 1.2), 0.0);
                }
                for x in [-r * 0.55, r * 0.55] { for z in [-r * 0.45, r * 0.45] {
                    g.cuboid(Vec3::new(x, h * 0.5, z), Vec3::new(0.045, h, 0.045), 0.0);
                } }
            } else {
                g.colour(if t.look % 3 == 1 { rgb(220, 222, 211) } else { rgb(68, 76, 73) });
                g.lathe(Vec3::ZERO, &[(r * 0.6, 0.0), (0.035, 0.08), (0.035, h - 0.04), (r, h - 0.03), (r, h), (0.0, h)], 16);
            }
        }
        ThingKind::Bbq => {
            let h = t.height_m.max(0.8);
            let r = t.radius_m.max(0.25);
            g.colour(rgb(40, 40, 44));
            for k in 0..3 {
                let a = k as f32 * std::f32::consts::TAU / 3.0;
                g.taper(Vec3::new(a.cos() * r * 0.7, 0.0, a.sin() * r * 0.7), Vec3::new(-a.cos() * 0.15, 1.0, -a.sin() * 0.15).normalize(), h * 0.6, 0.015, 0.015, 4);
            }
            g.colour(rgb(30, 30, 32));
            g.lathe(Vec3::new(0.0, h * 0.55, 0.0), &[(0.0, 0.0), (r * 0.7, 0.03), (r, h * 0.2), (r, h * 0.25)], 12);
            g.colour(rgb(48, 48, 52));
            g.lathe(Vec3::new(0.0, h * 0.8, 0.0), &[(r, 0.0), (r * 0.9, h * 0.1), (r * 0.5, h * 0.18), (0.0, h * 0.2)], 12);
        }
        ThingKind::PetBowl => {
            for (x, c) in [(-0.11_f32, rgb(196, 198, 204)), (0.11, rgb(176, 180, 190))] {
                g.colour(c);
                g.lathe(Vec3::new(x, 0.0, 0.0), &[(0.0, 0.0), (0.07, 0.0), (0.1, 0.07), (0.09, 0.07), (0.0, 0.02)], 10);
            }
        }
        ThingKind::Kennel => {
            let w = (t.radius_m * 1.6).max(0.7);
            let h = t.height_m.max(0.7);
            g.colour(rgb(150, 105, 64));
            g.cuboid(Vec3::new(0.0, h * 0.32, 0.0), Vec3::new(w, h * 0.64, w * 1.2), 0.0);
            g.colour(rgb(120, 52, 40));
            let (y0, y1, hw, hl) = (h * 0.64, h, w * 0.6, w * 0.65);
            g.quad(Vec3::new(-hw, y0, -hl), Vec3::new(0.0, y1, -hl), Vec3::new(0.0, y1, hl), Vec3::new(-hw, y0, hl), Vec3::new(-1.0, 1.0, 0.0));
            g.quad(Vec3::new(hw, y0, -hl), Vec3::new(hw, y0, hl), Vec3::new(0.0, y1, hl), Vec3::new(0.0, y1, -hl), Vec3::new(1.0, 1.0, 0.0));
            g.colour(rgb(25, 20, 18));
            g.cuboid(Vec3::new(0.0, h * 0.24, -w * 0.61), Vec3::new(w * 0.45, h * 0.42, 0.02), 0.0);
        }
        ThingKind::WashingLine => {
            let h = t.height_m.max(1.8);
            let r = t.radius_m.max(1.0);
            g.colour(rgb(150, 154, 160));
            g.taper(Vec3::ZERO, Vec3::Y, h, 0.025, 0.02, 6);
            for k in 0..4 {
                let a = k as f32 * std::f32::consts::FRAC_PI_2 + 0.4;
                let tip = Vec3::new(a.cos() * r, h * 0.92, a.sin() * r);
                g.taper(Vec3::new(0.0, h * 0.97, 0.0), (tip - Vec3::new(0.0, h * 0.97, 0.0)).normalize(), r * 1.01, 0.012, 0.01, 4);
            }
            g.colour(rgb(230, 230, 226));
            for ring in [0.45_f32, 0.75, 1.0] {
                for k in 0..4 {
                    let (a0, a1) = (k as f32 * std::f32::consts::FRAC_PI_2 + 0.4, (k + 1) as f32 * std::f32::consts::FRAC_PI_2 + 0.4);
                    let p0 = Vec3::new(a0.cos() * r * ring, h * (0.97 - 0.05 * ring), a0.sin() * r * ring);
                    let p1 = Vec3::new(a1.cos() * r * ring, h * (0.97 - 0.05 * ring), a1.sin() * r * ring);
                    g.taper(p0, (p1 - p0).normalize(), (p1 - p0).length(), 0.004, 0.004, 3);
                }
            }
        }
    }
    g
}

