//! Renders the `MapData` as a stylised low-poly night diorama: cool moonlight, warm window
//! glow, sodium streetlamps. Static; built once at startup from the sim's map.

use bevy::light::GlobalAmbientLight;
use bevy::prelude::*;
use sim::map::{AreaKind, BuildingKind, MapData, PropKind, Vec2 as MapVec2};

use crate::geom::{signed_area, to_bevy, Geo};
use crate::session::Session;

pub struct ScenePlugin;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ClearColor(Color::srgb(0.04, 0.05, 0.10)))
            .insert_resource(GlobalAmbientLight {
                color: Color::srgb(0.70, 0.76, 1.0),
                brightness: 220.0,
                ..default()
            })
            .add_systems(Startup, build_scene);
    }
}

fn mat(mats: &mut Assets<StandardMaterial>, r: u8, g: u8, b: u8) -> Handle<StandardMaterial> {
    mats.add(StandardMaterial {
        base_color: Color::srgb_u8(r, g, b),
        perceptual_roughness: 0.95,
        ..default()
    })
}

fn building_colour(kind: BuildingKind) -> (u8, u8, u8) {
    match kind {
        BuildingKind::House => (150, 112, 96),
        BuildingKind::Terrace => (146, 104, 90),
        BuildingKind::School => (160, 130, 110),
        BuildingKind::Apartments => (132, 120, 128),
        BuildingKind::Shop => (176, 140, 92),
        BuildingKind::Restaurant => (170, 100, 90),
        BuildingKind::Shed => (110, 90, 70),
        BuildingKind::Garage => (120, 118, 114),
        BuildingKind::Other => (130, 126, 122),
    }
}

/// Cheap deterministic hash of a position, for visual variety only (never touches the sim).
fn vary(x: f32, y: f32, salt: u32) -> u32 {
    let mut h = (x * 7.3) as i32 as u32 ^ ((y * 13.1) as i32 as u32).rotate_left(11) ^ salt.wrapping_mul(0x9E37_79B9);
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^ (h >> 15)
}

fn build_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    session: Res<Session>,
) {
    let map: &MapData = session.sim().map();

    // Moonlight: cool, from the south-west, casting long soft shadows.
    commands.spawn((
        DirectionalLight {
            color: Color::srgb(0.80, 0.86, 1.0),
            illuminance: 5500.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-40.0, 60.0, 30.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    // --- ground & areas (flat layers, lowest first) ---
    let ground = mat(&mut mats, 52, 78, 50);
    let big = 600.0;
    let mut g = Geo::default();
    g.polygon(
        &[
            MapVec2::new(-big, -big),
            MapVec2::new(map.width + big, -big),
            MapVec2::new(map.width + big, map.height + big),
            MapVec2::new(-big, map.height + big),
        ],
        -0.04,
    );
    commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(ground)));

    for (kind, colour, y) in [
        (AreaKind::Park, (66, 118, 56), -0.02),
        (AreaKind::Yard, (88, 128, 58), 0.0),
        (AreaKind::Water, (40, 74, 128), 0.02),
    ] {
        let mut g = Geo::default();
        for a in map.areas.iter().filter(|a| a.kind == kind) {
            g.polygon(&a.polygon, y);
        }
        if !g.is_empty() {
            let m = if kind == AreaKind::Water {
                mats.add(StandardMaterial {
                    base_color: Color::srgb_u8(colour.0, colour.1, colour.2),
                    perceptual_roughness: 0.2,
                    metallic: 0.1,
                    ..default()
                })
            } else {
                mat(&mut mats, colour.0, colour.1, colour.2)
            };
            commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(m)));
        }
    }
    let mut g = Geo::default();
    for w in &map.paths {
        g.strip(&w.points, w.width, 0.03);
    }
    if !g.is_empty() {
        let m = mat(&mut mats, 150, 134, 106);
        commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(m)));
    }
    let mut g = Geo::default();
    for w in &map.roads {
        g.strip(&w.points, w.width, 0.02);
    }
    if !g.is_empty() {
        let m = mat(&mut mats, 54, 56, 66);
        commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(m)));
    }
    // Dashed road centre lines.
    let line = mat(&mut mats, 196, 184, 120);
    let dash = meshes.add(Cuboid::new(1.6, 0.02, 0.14));
    for w in &map.roads {
        for seg in w.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len = (dx * dx + dy * dy).sqrt();
            let rot = Quat::from_rotation_y((-(-dy)).atan2(dx)); // bevy dir = (dx, 0, -dy)
            let mut d = 1.0;
            while d + 1.6 < len {
                let p = MapVec2::new(a.x + dx / len * d, a.y + dy / len * d);
                commands.spawn((
                    Mesh3d(dash.clone()),
                    MeshMaterial3d(line.clone()),
                    Transform::from_translation(to_bevy(p, 0.045)).with_rotation(rot),
                ));
                d += 4.0;
            }
        }
    }

    // --- buildings ---
    let window_on = mats.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.8, 0.45),
        emissive: LinearRgba::rgb(5.0, 3.0, 0.9),
        ..default()
    });
    let window_off = mat(&mut mats, 40, 46, 66);
    let window_mesh = meshes.add(Cuboid::new(1.0, 1.2, 0.06));
    for b in &map.buildings {
        let (r, g_, bl) = building_colour(b.kind);
        let mut g = Geo::default();
        g.prism(&b.footprint, 0.0, b.height);
        commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(mat(&mut mats, r, g_, bl))));
        spawn_windows(&mut commands, b.footprint.as_slice(), b.height, &window_on, &window_off, &window_mesh);
    }

    // --- fences ---
    let fence = mat(&mut mats, 120, 96, 70);
    for f in &map.fences {
        for seg in f.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-3 {
                continue;
            }
            let mid = MapVec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
            commands.spawn((
                Mesh3d(meshes.add(Cuboid::new(len, f.height, 0.1))),
                MeshMaterial3d(fence.clone()),
                Transform::from_translation(to_bevy(mid, f.height * 0.5))
                    .with_rotation(Quat::from_rotation_y(dy.atan2(dx))), // x axis -> (cos, 0, -sin)
            ));
        }
    }

    // --- props ---
    for p in &map.props {
        spawn_prop(&mut commands, &mut meshes, &mut mats, p.kind, p.pos);
    }
}

fn spawn_windows(
    commands: &mut Commands,
    poly: &[MapVec2],
    height: f32,
    on: &Handle<StandardMaterial>,
    off: &Handle<StandardMaterial>,
    mesh: &Handle<Mesh>,
) {
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let rows: &[f32] = if height > 5.5 { &[1.9, 4.6] } else { &[1.8] };
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 3.0 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let (ox, oy) = (uy * s, -ux * s); // outward, sim coords
        let n = (len / 3.2).floor().max(1.0) as i32;
        for k in 0..n {
            let d = len * (k as f32 + 0.5) / n as f32;
            for &h in rows {
                let c = MapVec2::new(a.x + ux * d + ox * 0.03, a.y + uy * d + oy * 0.03);
                if h > height - 0.8 {
                    continue;
                }
                let lit = vary(c.x, c.y + h, 1) % 100 < 55;
                commands.spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(if lit { on.clone() } else { off.clone() }),
                    Transform::from_translation(to_bevy(c, h))
                        .with_rotation(Quat::from_rotation_y(uy.atan2(ux))),
                ));
            }
        }
    }
}

fn spawn_prop(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    kind: PropKind,
    pos: MapVec2,
) {
    let at = |y: f32| Transform::from_translation(to_bevy(pos, y));
    match kind {
        PropKind::Bin => {
            let m = mat(mats, 52, 92, 66);
            commands.spawn((Mesh3d(meshes.add(Cuboid::new(0.7, 1.0, 0.7))), MeshMaterial3d(m), at(0.5)));
            let lid = mat(mats, 36, 66, 48);
            commands.spawn((Mesh3d(meshes.add(Cuboid::new(0.78, 0.08, 0.78))), MeshMaterial3d(lid), at(1.04)));
        }
        PropKind::Dumpster => {
            let m = mat(mats, 40, 78, 64);
            commands.spawn((Mesh3d(meshes.add(Cuboid::new(3.0, 1.5, 1.4))), MeshMaterial3d(m), at(0.75)));
        }
        PropKind::Bench => {
            let m = mat(mats, 126, 90, 58);
            commands.spawn((Mesh3d(meshes.add(Cuboid::new(1.6, 0.08, 0.5))), MeshMaterial3d(m.clone()), at(0.45)));
            commands.spawn((
                Mesh3d(meshes.add(Cuboid::new(1.6, 0.45, 0.07))),
                MeshMaterial3d(m),
                Transform::from_translation(to_bevy(pos, 0.72) + Vec3::Z * 0.22),
            ));
        }
        PropKind::Tree => {
            let trunk = mat(mats, 92, 66, 48);
            let leaves = mat(mats, 46, 96, 62);
            commands.spawn((Mesh3d(meshes.add(Cylinder::new(0.25, 2.6))), MeshMaterial3d(trunk), at(1.3)));
            commands.spawn((Mesh3d(meshes.add(Sphere::new(2.0))), MeshMaterial3d(leaves), at(4.2)));
        }
        PropKind::Streetlamp => {
            let pole = mat(mats, 60, 62, 70);
            commands.spawn((Mesh3d(meshes.add(Cylinder::new(0.07, 4.6))), MeshMaterial3d(pole), at(2.3)));
            let glow = mats.add(StandardMaterial {
                base_color: Color::srgb(1.0, 0.7, 0.3),
                emissive: LinearRgba::rgb(14.0, 7.0, 1.5),
                ..default()
            });
            commands.spawn((Mesh3d(meshes.add(Sphere::new(0.25))), MeshMaterial3d(glow), at(4.7)));
            commands.spawn((
                PointLight {
                    color: Color::srgb(1.0, 0.72, 0.38),
                    intensity: 900_000.0,
                    range: 30.0,
                    shadow_maps_enabled: false,
                    ..default()
                },
                at(4.5),
            ));
        }
        PropKind::Drain => {
            let m = mat(mats, 20, 22, 28);
            commands.spawn((Mesh3d(meshes.add(Cuboid::new(0.8, 0.02, 0.5))), MeshMaterial3d(m), at(0.05)));
        }
        PropKind::Compost => {
            let m = mat(mats, 70, 50, 34);
            commands.spawn((Mesh3d(meshes.add(Cuboid::new(1.0, 0.8, 1.0))), MeshMaterial3d(m), at(0.4)));
        }
        PropKind::Deck => {
            let m = mat(mats, 134, 100, 66);
            commands.spawn((Mesh3d(meshes.add(Cuboid::new(3.5, 0.3, 3.0))), MeshMaterial3d(m), at(0.15)));
        }
        PropKind::Hedge => {
            let m = mat(mats, 38, 84, 48);
            commands.spawn((Mesh3d(meshes.add(Cuboid::new(2.0, 1.4, 0.8))), MeshMaterial3d(m), at(0.7)));
        }
    }
}
