use super::{Area, AreaKind, Building, BuildingKind, DrainNode, DrainNodeKind, DrainPipe, DrainPipeKind, Fence, MapData, Prop, PropKind, Underpass, Vec2, Way, KERB_M};

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
    vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
}

pub fn test_map() -> MapData {
    let house = |x0, y0, x1, y1| Building::new(BuildingKind::House, rect(x0, y0, x1, y1), 7.0);
    let yard = |x0, y0, x1, y1| Area::new(AreaKind::Yard, rect(x0, y0, x1, y1));
    let bin = |x, y| Prop { kind: PropKind::Bin, pos: Vec2::new(x, y) };
    MapData {
        name: "test-map".to_string(),
        width: 200.0,
        height: 200.0,
        spawn: Vec2::new(100.0, 60.0),
        buildings: vec![
            house(20.0, 70.0, 34.0, 84.0),
            house(44.0, 70.0, 58.0, 84.0),
            house(130.0, 70.0, 144.0, 84.0),
            house(20.0, 116.0, 34.0, 130.0),
            house(44.0, 116.0, 58.0, 130.0),
            house(130.0, 116.0, 144.0, 130.0),
            Building::new(BuildingKind::Shop, rect(160.0, 116.0, 180.0, 132.0), 5.0),
            Building::new(BuildingKind::Shed, rect(24.0, 56.0, 28.0, 60.0), 2.5),
        ],
        roads: vec![
            Way::new(vec![Vec2::new(0.0, 100.0), Vec2::new(200.0, 100.0)], 8.0),
            Way::new(vec![Vec2::new(100.0, 100.0), Vec2::new(100.0, 200.0)], 6.0),
        ],
        paths: vec![
            Way::new(vec![Vec2::new(100.0, 96.0), Vec2::new(100.0, 40.0), Vec2::new(70.0, 20.0)], 1.5),
            Way { points: vec![Vec2::new(76.0, 24.0), Vec2::new(114.0, 24.0)], width: 2.2, drawn: true, bridge: true, deck_elevation_m: Some(2.05), ..Default::default() },
        ],
        kerb_m: KERB_M,
        lat_lon: (43.67, -79.40),
        areas: vec![
            yard(16.0, 40.0, 62.0, 68.0),
            yard(126.0, 40.0, 148.0, 68.0),
            yard(16.0, 132.0, 62.0, 150.0),
            yard(126.0, 132.0, 148.0, 150.0),
            Area::new(AreaKind::Park, rect(70.0, 10.0, 125.0, 38.0)),
            Area::new(AreaKind::Water, vec![Vec2::new(90.0, 18.0), Vec2::new(105.0, 16.0), Vec2::new(108.0, 26.0), Vec2::new(95.0, 30.0)]),
        ],
        fences: vec![
            Fence::new(vec![Vec2::new(16.0, 40.0), Vec2::new(62.0, 40.0), Vec2::new(62.0, 68.0)], 1.8),
            Fence::new(vec![Vec2::new(126.0, 40.0), Vec2::new(148.0, 40.0), Vec2::new(148.0, 68.0)], 1.2),
        ],
        props: vec![
            bin(36.0, 72.0),
            bin(60.0, 72.0),
            bin(146.0, 72.0),
            bin(36.0, 118.0),
            Prop { kind: PropKind::Dumpster, pos: Vec2::new(158.0, 134.0) },
            Prop { kind: PropKind::Bench, pos: Vec2::new(80.0, 14.0) },
            Prop { kind: PropKind::Tree, pos: Vec2::new(115.0, 30.0) },
            Prop { kind: PropKind::Streetlamp, pos: Vec2::new(96.0, 104.5) },
            Prop { kind: PropKind::Streetlamp, pos: Vec2::new(40.0, 95.5) },
        ],
        drain_nodes: vec![
            DrainNode { kind: DrainNodeKind::CurbInlet, pos: Vec2::new(108.0, 96.12), facing: Vec2::new(0.0, 1.0), surface_z: -0.12, invert_z: -0.74, radius_m: 0.45, aperture_w_cm: 85.0, aperture_h_cm: 13.5, recorded: false },
            DrainNode { kind: DrainNodeKind::CurbInlet, pos: Vec2::new(82.0, 96.12), facing: Vec2::new(0.0, 1.0), surface_z: -0.12, invert_z: -0.72, radius_m: 0.45, aperture_w_cm: 85.0, aperture_h_cm: 13.5, recorded: false },
            DrainNode { kind: DrainNodeKind::GrateInlet, pos: Vec2::new(108.0, 103.85), facing: Vec2::new(0.0, -1.0), surface_z: -0.12, invert_z: -0.74, radius_m: 0.42, aperture_w_cm: 6.5, aperture_h_cm: 38.0, recorded: false },
            DrainNode { kind: DrainNodeKind::Junction, pos: Vec2::new(104.5, 100.0), facing: Vec2::new(-1.0, 0.0), surface_z: -0.05, invert_z: -0.84, radius_m: 0.55, aperture_w_cm: 0.0, aperture_h_cm: 0.0, recorded: false },
            DrainNode { kind: DrainNodeKind::Junction, pos: Vec2::new(78.5, 100.0), facing: Vec2::new(-1.0, 0.0), surface_z: -0.05, invert_z: -0.94, radius_m: 0.55, aperture_w_cm: 0.0, aperture_h_cm: 0.0, recorded: false },
            DrainNode { kind: DrainNodeKind::Outfall, pos: Vec2::new(78.5, 88.0), facing: Vec2::new(0.0, -1.0), surface_z: 0.0, invert_z: -1.02, radius_m: 0.42, aperture_w_cm: 84.0, aperture_h_cm: 84.0, recorded: false },
        ],
        drain_pipes: vec![
            DrainPipe { kind: DrainPipeKind::Lateral, from: 0, to: 3, radius_m: 0.26, from_z: -0.74, to_z: -0.84 },
            DrainPipe { kind: DrainPipeKind::Lateral, from: 2, to: 3, radius_m: 0.26, from_z: -0.74, to_z: -0.84 },
            DrainPipe { kind: DrainPipeKind::Trunk, from: 3, to: 4, radius_m: 0.40, from_z: -0.84, to_z: -0.94 },
            DrainPipe { kind: DrainPipeKind::Lateral, from: 1, to: 4, radius_m: 0.26, from_z: -0.72, to_z: -0.94 },
            DrainPipe { kind: DrainPipeKind::Trunk, from: 4, to: 5, radius_m: 0.42, from_z: -0.94, to_z: -1.02 },
        ],
        underpasses: vec![
            Underpass { a: Vec2::new(87.5, 21.7), b: Vec2::new(87.5, 26.3), half_width_m: 1.6, floor_a_z: 0.0, floor_b_z: 0.0, clear_h_m: 1.8 },
        ],
        ..Default::default()
    }
}
