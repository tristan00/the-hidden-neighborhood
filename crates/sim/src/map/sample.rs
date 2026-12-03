use super::{Area, AreaKind, Building, BuildingKind, Fence, MapData, Prop, PropKind, Vec2, Way, KERB_M};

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
        paths: vec![Way::new(vec![Vec2::new(100.0, 96.0), Vec2::new(100.0, 40.0), Vec2::new(70.0, 20.0)], 1.5)],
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
            Prop { kind: PropKind::Drain, pos: Vec2::new(104.0, 96.0) },
        ],
        ..Default::default()
    }
}
