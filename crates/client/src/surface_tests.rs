//! The animal on every kind of surface: its rendered feet must rest on the rendered surface.
//!
//! "Rendered" means the actual triangles `world_mesh::build` makes (the highest upward-facing one over the
//! point, ignoring decoration smaller than 0.02 m2) and the lowest vertex of the actual model the sandbox
//! spawns, not the numbers either was built from. The height the sandbox places the animal at comes from
//! `sim::map::surface_height`; if the drawn kerb, deck, fence, roof, step or road moves away from it, this fails.

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use sim::map::{Prop, PropKind, SurfaceKind, Vec2 as MapVec2, WayKind};
use sim::species::Species;

use crate::geom::to_bevy;
use crate::models::{self, ModelKind};
use crate::sandbox;
use crate::world_mesh::{self, StaticWorld, CHUNK};

const PRESETS: [&str; 2] = ["london-hackney", "newyork-parkslope"];
/// Rendered feet may hang this far above the rendered surface, and never below it (1 mm of float slack).
const ABOVE_M: f32 = 0.02;
const BELOW_M: f32 = 0.001;
/// Triangles smaller than this are decoration (grass blades, litter), not floor.
const MIN_FLOOR_AREA: f32 = 0.02;

type Map = sim::map::MapData;

fn preset(name: &str) -> Map {
    let mut m = mapgen::load_bundled(name).unwrap_or_else(|e| panic!("{name}: {e}"));
    m.build_index();
    m
}

/// Highest rendered floor over `p`, searching the chunk it is in and its neighbours.
fn rendered_surface(world: &StaticWorld, p: MapVec2, max_y: f32) -> Option<f32> {
    let b = to_bevy(p, 0.0);
    let (kx, ky) = ((p.x / CHUNK).floor() as i32, (p.y / CHUNK).floor() as i32);
    let mut best = world.ground.top_at(b.x, b.z, MIN_FLOOR_AREA, max_y);
    for dx in -1..=1 {
        for dy in -1..=1 {
            if let Some(l) = world.chunks.get(&(kx + dx, ky + dy)) {
                for g in [&l.solid, &l.flat] {
                    if let Some(y) = g.top_at(b.x, b.z, MIN_FLOOR_AREA, max_y) {
                        best = Some(best.map_or(y, |m: f32| m.max(y)));
                    }
                }
            }
        }
    }
    best
}

/// A clear patch of open ground: ground all round within 4.5 m, nothing built, planted or parked there.
fn open_ground(map: &Map, skip: usize) -> MapVec2 {
    let mut found = 0;
    let mut y = 12.0;
    while y < map.height - 12.0 {
        let mut x = 12.0;
        while x < map.width - 12.0 {
            let p = MapVec2::new(x, y);
            let clear = (0..16).all(|k| {
                let a = k as f32 / 16.0 * std::f32::consts::TAU;
                let q = MapVec2::new(p.x + a.cos() * 4.5, p.y + a.sin() * 4.5);
                !map.is_blocked(q) && map.surface_at(q).kind == SurfaceKind::Ground
            }) && map.surface_at(p).kind == SurfaceKind::Ground
                && !map.props.iter().any(|pr| (pr.pos.x - x).hypot(pr.pos.y - y) < 6.0)
                && !map.fences.iter().any(|f| f.points.iter().any(|q| (q.x - x).hypot(q.y - y) < 6.0));
            if clear {
                if found == skip {
                    return p;
                }
                found += 1;
            }
            x += 6.0;
        }
        y += 6.0;
    }
    panic!("{}: no clear open ground", map.name);
}

/// Mid-point of a long kerb run with no props near.
fn kerb_point(map: &Map) -> MapVec2 {
    for kind in [WayKind::Road, WayKind::Alley] {
        for (wi, w) in map.ways(kind).iter().enumerate() {
            for si in 0..w.points.len() - 1 {
                for (side, s0, s1) in sim::map::kerb_runs(map, kind, wi, si) {
                    if s1 - s0 < 4.0 {
                        continue;
                    }
                    let (a, b) = (w.points[si], w.points[si + 1]);
                    let len = (b.x - a.x).hypot(b.y - a.y);
                    let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
                    let (s, off) = ((s0 + s1) * 0.5, side * (w.width * 0.5 + sim::map::KERB_HALF_WIDTH));
                    let p = MapVec2::new(a.x + ux * s - uy * off, a.y + uy * s + ux * off);
                    if map.in_bounds(p) && !map.props.iter().any(|pr| (pr.pos.x - p.x).hypot(pr.pos.y - p.y) < 2.0) {
                        return p;
                    }
                }
            }
        }
    }
    panic!("{}: no kerb", map.name);
}

fn fence_top_point(map: &Map) -> MapVec2 {
    for f in &map.fences {
        for s in f.points.windows(2) {
            let len = (s[1].x - s[0].x).hypot(s[1].y - s[0].y);
            if len >= 4.0 {
                return MapVec2::new((s[0].x + s[1].x) * 0.5, (s[0].y + s[1].y) * 0.5);
            }
        }
    }
    panic!("{}: no fence of 4 m", map.name);
}

/// A point on a roof clear of the chimney, rooftop unit and vent.
fn roof_point(map: &Map, pitched: bool) -> MapVec2 {
    for (bi, b) in map.buildings.iter().enumerate().filter(|(_, b)| sim::map::pitched_roof(b).is_some() == pitched) {
        let boxes: Vec<_> = crate::roof_dress::plan(b, bi).pieces.iter().map(|c| (c.centre, c.size)).collect();
        let n = b.footprint.len() as f32;
        let c = MapVec2::new(b.footprint.iter().map(|p| p.x).sum::<f32>() / n, b.footprint.iter().map(|p| p.y).sum::<f32>() / n);
        for v in &b.footprint {
            for t in [0.5, 0.65, 0.8] {
                let p = MapVec2::new(c.x + (v.x - c.x) * t, c.y + (v.y - c.y) * t);
                if !point_in(p, &b.footprint) || (p.x - c.x).hypot(p.y - c.y) < 2.4 || boxes.iter().any(|(bc, bs)| (p.x - bc.x).abs() < bs.x * 0.5 + 0.6 && (-p.y - bc.z).abs() < bs.z * 0.5 + 0.6) {
                    continue;
                }
                if let Some(r) = sim::map::pitched_roof(b) {
                    // Off the ridge, where the chimney stands.
                    let (r0, r1) = r.ridge_ends();
                    let (dx, dy) = (r1.x - r0.x, r1.y - r0.y);
                    let lat = ((p.x - r0.x) * -dy + (p.y - r0.y) * dx) / dx.hypot(dy);
                    if lat.abs() < 0.9 {
                        continue;
                    }
                }
                return p;
            }
        }
    }
    panic!("{}: no roof sample", map.name);
}

fn point_in(p: MapVec2, poly: &[MapVec2]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Lowest vertex of the model the sandbox spawns for `species`, relative to its root, at rest.
fn lowest_local_y(species: Species) -> f32 {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), TransformPlugin)).init_asset::<Mesh>().init_asset::<StandardMaterial>();
    let id = species.data_id();
    let size = models::species_length_m(id);
    app.world_mut()
        .run_system_once(move |mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>| {
            models::spawn_model(&mut commands, &mut meshes, &mut mats, ModelKind::Species(id), size, Transform::IDENTITY, "t")
                .expect("model");
        })
        .unwrap();
    app.update();
    let w = app.world_mut();
    let mut low = f32::MAX;
    let handles: Vec<(Handle<Mesh>, GlobalTransform)> =
        w.query::<(&Mesh3d, &GlobalTransform)>().iter(w).map(|(m, g)| (m.0.clone(), *g)).collect();
    assert!(!handles.is_empty(), "{id}: no meshes");
    let meshes = w.resource::<Assets<Mesh>>();
    for (h, g) in handles {
        let mesh = meshes.get(&h).expect("mesh");
        let pos = mesh.attribute(Mesh::ATTRIBUTE_POSITION).and_then(|a| a.as_float3()).expect("positions");
        for p in pos {
            low = low.min(g.transform_point(Vec3::from(*p)).y);
        }
    }
    low
}

struct Sample {
    what: &'static str,
    kind: SurfaceKind,
    p: MapVec2,
}

/// One sample of each surface type (ground, kerb, deck, fence top, flat and pitched roof) on `map` (a deck is added to a clear patch of ground).
fn samples(map: &mut Map) -> Vec<Sample> {
    let ground = open_ground(map, 0);
    let deck = open_ground(map, 3);
    map.props.push(Prop { kind: PropKind::Deck, pos: deck });
    map.build_index();
    vec![
        Sample { what: "ground", kind: SurfaceKind::Ground, p: ground },
        Sample { what: "kerb", kind: SurfaceKind::Kerb, p: kerb_point(map) },
        Sample { what: "deck", kind: SurfaceKind::Deck, p: deck },
        Sample { what: "fence top", kind: SurfaceKind::FenceTop, p: fence_top_point(map) },
        Sample { what: "flat roof", kind: SurfaceKind::Roof, p: roof_point(map, false) },
        Sample { what: "pitched roof", kind: SurfaceKind::Roof, p: roof_point(map, true) },
    ]
}

#[test]
fn feet_rest_on_every_surface_type_on_two_presets() {
    let low: Vec<(Species, f32)> = Species::ALL.iter().map(|&s| (s, lowest_local_y(s))).collect();
    for (s, l) in &low {
        println!("{:>12}: lowest vertex {:+.4} m from the root", s.data_id(), l);
    }
    let mut checked = 0;
    for name in PRESETS {
        let mut map = preset(name);
        let samples = samples(&mut map);
        let world = world_mesh::build(&map);
        for s in &samples {
            let stand = sandbox::feet_height(&map, s.p);
            let kind = map.surface_at(s.p).kind;
            assert_eq!(kind, s.kind, "{name}: {} at {:?} is a {kind:?}", s.what, s.p);
            let floor = rendered_surface(&world, s.p, f32::MAX).unwrap_or_else(|| panic!("{name}: nothing rendered at the {}", s.what));
            for (sp, lowest) in &low {
                let feet = stand + lowest;
                let gap = feet - floor;
                println!("{name:>18} {:>12} {:>12}: surface {floor:.3}, feet {feet:.3}, gap {:+.1} cm", s.what, sp.data_id(), gap * 100.0);
                assert!(
                    gap >= -BELOW_M && gap <= ABOVE_M,
                    "{name}: {} on the {} at {:?}: feet at {feet:.3} m, rendered surface {floor:.3} m ({:+.1} cm)",
                    sp.data_id(),
                    s.what,
                    s.p,
                    gap * 100.0
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 2 * 6 * Species::ALL.len());
}

/// Door steps and the road/kerb/pavement tiers agree with what is drawn too.
#[test]
fn road_tiers_and_door_steps_match_the_drawn_floor() {
    for name in PRESETS {
        let map = preset(name);
        let world = world_mesh::build(&map);
        let mut seen = std::collections::BTreeSet::new();
        // Steps: the middle of the first few doors.
        for b in map.buildings.iter().take(60) {
            if let Some(d) = sim::map::door_of(b, &map.roads) {
                let p = d.step_centre();
                if map.surface_at(p).kind != SurfaceKind::Step {
                    continue; // a wall, fence or kerb is nearer: covered elsewhere
                }
                let floor = rendered_surface(&world, p, map.surface_height(p) + 0.5).expect("step drawn");
                assert!((map.surface_height(p) - floor).abs() < 0.001, "{name}: step at {p:?}: {} vs {floor}", map.surface_height(p));
                seen.insert("step");
            }
        }
        // Road, pavement and kerb along the first road's first segment.
        for (wi, w) in map.roads.iter().enumerate().take(10) {
            let (a, b) = (w.points[0], w.points[1]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            if len < 12.0 {
                continue;
            }
            let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
            for lat in [0.0, w.width * 0.5 + 0.09, w.width * 0.5 + 1.0] {
                let p = MapVec2::new(a.x + ux * len * 0.5 - uy * lat, a.y + uy * len * 0.5 + ux * lat);
                if !map.in_bounds(p) || map.is_blocked(p) {
                    continue;
                }
                let kind = map.surface_at(p).kind;
                let Some(floor) = rendered_surface(&world, p, map.surface_height(p) + 0.5) else { continue };
                // Only compare where the tier is the whole floor (not a prop or junction mouth).
                if matches!(kind, SurfaceKind::Road | SurfaceKind::Kerb | SurfaceKind::Pavement) {
                    // Lane paint stands 5 mm proud of the tarmac.
                    assert!((map.surface_height(p) - floor).abs() < 0.006, "{name}: road {wi} {kind:?} at {p:?}: {} vs {floor}", map.surface_height(p));
                    seen.insert(match kind {
                        SurfaceKind::Road => "road",
                        SurfaceKind::Kerb => "kerb",
                        _ => "pavement",
                    });
                }
            }
        }
        assert!(["road", "kerb", "pavement"].iter().all(|k| seen.contains(k)), "{name}: only checked {seen:?}");
    }
}

/// Prints sandbox repro positions on the 300 m London map: `cargo test -p pest_heist print_repro_positions -- --ignored --nocapture`.
#[test]
#[ignore]
fn print_repro_positions() {
    let mut map = mapgen::load_bundled_sized("london-hackney", mapgen::fill::DEFAULT_SEED, 300.0, std::path::Path::new("../../cache")).unwrap();
    map.build_index();
    let mut n = 0;
    for b in &map.buildings {
        if let Some(d) = sim::map::door_of(b, &map.roads) {
            let c = d.step_centre();
            if map.surface_at(c).kind == SurfaceKind::Step && n < 4 {
                // Heading (degrees clockwise from north) that looks at the door from outside.
                let heading = (-d.out.x).atan2(-d.out.y).to_degrees();
                println!("step: --at {:.2},{:.2} (door wall at {:.2},{:.2}) heading {:.0}", c.x, c.y, d.at.x, d.at.y, heading);
                n += 1;
            }
        }
    }
    println!("kerb: {:?}", kerb_point(&map));
    println!("fence top: {:?}", fence_top_point(&map));
}
