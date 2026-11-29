use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::ui::RelativeCursorPosition;
use bevy::window::PrimaryWindow;
use sim::map::Vec2 as MapVec2;

use crate::drive::Driver;
use crate::pointer::Pointer;
use crate::sandbox::SandboxMap;
use crate::ui::style::{panel_border, text, INK, SMALL_SIZE};

const SMALL_PX: f32 = 240.0;
const SMALL_SPAN_M: f32 = 170.0;
const BIG_SHARE: f32 = 0.85;
const ARROW_PX: usize = 28;

const PALETTE: [[u8; 3]; 40] = [
    [46, 58, 44],
    [58, 86, 52],
    [66, 92, 58],
    [52, 92, 140],
    [96, 96, 102],
    [86, 82, 78],
    [140, 128, 104],
    [60, 50, 50],
    [178, 142, 112],
    [168, 128, 118],
    [150, 130, 150],
    [198, 172, 98],
    [198, 142, 92],
    [122, 152, 172],
    [140, 132, 124],
    [150, 150, 150],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [0, 0, 0],
    [74, 100, 64],
    [80, 180, 210],
    [150, 146, 136],
    [122, 122, 126],
    [138, 104, 70],
    [52, 96, 48],
    [96, 72, 48],
    [30, 30, 36],
    [110, 80, 50],
    [40, 90, 44],
    [150, 155, 160],
    [60, 150, 190],
    [170, 90, 80],
    [44, 84, 46],
    [150, 120, 90],
];

#[derive(Component)]
pub struct Frame;

#[derive(Component)]
struct MapImage;

#[derive(Component)]
struct Arrow;

#[derive(Component)]
struct GoalDot;

#[derive(Resource, Default)]
struct Minimap {
    big: bool,
    was_captured: bool,
}

pub struct MinimapPlugin;

impl Plugin for MinimapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Minimap>()
            .add_systems(Startup, spawn)
            .add_systems(Update, (toggle, click.before(crate::sandbox::drive_player), layout.after(crate::sandbox::drive_player)).run_if(resource_exists::<Driver>));
    }
}

fn image(w: usize, h: usize, data: Vec<u8>) -> Image {
    Image::new(
        Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

fn arrow_pixels() -> Vec<u8> {
    let n = ARROW_PX as f32;
    let shape = |s: f32| -> Vec<(f32, f32)> {
        [(0.5, 0.08), (0.9, 0.92), (0.5, 0.72), (0.1, 0.92)].iter().map(|&(x, y)| (0.5 + (x - 0.5) * s, 0.55 + (y - 0.55) * s)).collect()
    };
    let (inner, outer) = (shape(0.8), shape(1.0));
    let inside = |poly: &[(f32, f32)], x: f32, y: f32| {
        let mut c = false;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                c = !c;
            }
        }
        c
    };
    let mut px = vec![0u8; ARROW_PX * ARROW_PX * 4];
    for y in 0..ARROW_PX {
        for x in 0..ARROW_PX {
            let (u, v) = ((x as f32 + 0.5) / n, (y as f32 + 0.5) / n);
            let c = if inside(&inner, u, v) { [255, 214, 90, 255] } else if inside(&outer, u, v) { [20, 16, 12, 255] } else { [0; 4] };
            px[(y * ARROW_PX + x) * 4..][..4].copy_from_slice(&c);
        }
    }
    px
}

fn spawn(mut commands: Commands, mut images: ResMut<Assets<Image>>, map: Res<SandboxMap>) {
    let (w, h, idx) = mapgen::png::plan_pixels(&map.0);
    let rgba = idx.iter().flat_map(|&i| {
        let c = PALETTE[(i as usize).min(PALETTE.len() - 1)];
        [c[0], c[1], c[2], 255]
    });
    let plan = images.add(image(w, h, rgba.collect()));
    let arrow = images.add(image(ARROW_PX, ARROW_PX, arrow_pixels()));
    let abs = |size: f32| Node { position_type: PositionType::Absolute, width: Val::Px(size), height: Val::Px(size), ..default() };
    commands.spawn((
        Frame,
        Node { position_type: PositionType::Absolute, top: Val::Px(10.0), right: Val::Px(10.0), width: Val::Px(SMALL_PX), height: Val::Px(SMALL_PX), border: UiRect::all(Val::Px(2.0)), overflow: Overflow::clip(), ..default() },
        BackgroundColor(Color::srgb(0.1, 0.12, 0.1)),
        panel_border(),
        RelativeCursorPosition::default(),
        GlobalZIndex(20),
        children![
            (MapImage, ImageNode::new(plan), Node { position_type: PositionType::Absolute, ..default() }),
            (GoalDot, Node { border_radius: BorderRadius::MAX, ..abs(9.0) }, BackgroundColor(Color::srgb(1.0, 0.85, 0.3)), Visibility::Hidden),
            (Arrow, ImageNode::new(arrow), abs(ARROW_PX as f32), UiTransform::default()),
            (Node { position_type: PositionType::Absolute, top: Val::Px(2.0), left: Val::Percent(48.0), ..default() }, Text::new("N"), text(SMALL_SIZE, INK)),
        ],
    ));
}

fn toggle(keys: Res<ButtonInput<KeyCode>>, mut mm: ResMut<Minimap>, mut pointer: ResMut<Pointer>) {
    if !keys.just_pressed(KeyCode::KeyM) {
        return;
    }
    mm.big = !mm.big;
    if mm.big {
        mm.was_captured = pointer.captured;
        pointer.captured = false;
    } else {
        pointer.captured = mm.was_captured;
    }
}

fn view(mm: &Minimap, map: &SandboxMap, window: &Window, me: MapVec2) -> (f32, f32, MapVec2) {
    if mm.big {
        let size = window.width().min(window.height()) * BIG_SHARE;
        (size, size / map.0.width.max(map.0.height), MapVec2::new(map.0.width / 2.0, map.0.height / 2.0))
    } else {
        (SMALL_PX, SMALL_PX / SMALL_SPAN_M, me)
    }
}

fn click(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mm: Res<Minimap>,
    map: Res<SandboxMap>,
    driver: Res<Driver>,
    window: Query<&Window, With<PrimaryWindow>>,
    frame: Query<&RelativeCursorPosition, With<Frame>>,
    mut pointer: ResMut<Pointer>,
) {
    let (Ok(w), Ok(rel)) = (window.single(), frame.single()) else { return };
    if pointer.captured || !mouse.just_pressed(MouseButton::Left) || !rel.cursor_over {
        return;
    }
    let Some(n) = rel.normalized else { return };
    let (size, ppm, centre) = view(&mm, &map, w, driver.pos());
    let at = MapVec2::new((centre.x + n.x * size / ppm).clamp(0.0, map.0.width), (centre.y - n.y * size / ppm).clamp(0.0, map.0.height));
    pointer.go(at, keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
}

#[allow(clippy::type_complexity)]
fn layout(
    mm: Res<Minimap>,
    map: Res<SandboxMap>,
    driver: Res<Driver>,
    pointer: Res<Pointer>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut frame: Query<&mut Node, (With<Frame>, Without<MapImage>, Without<Arrow>, Without<GoalDot>)>,
    mut img: Query<&mut Node, (With<MapImage>, Without<Arrow>, Without<GoalDot>)>,
    mut arrow: Query<(&mut Node, &mut UiTransform), (With<Arrow>, Without<GoalDot>)>,
    mut dot: Query<(&mut Node, &mut Visibility), With<GoalDot>>,
) {
    let (Ok(w), Ok(mut f), Ok(mut i), Ok((mut a, mut turn)), Ok((mut d, mut dv))) = (window.single(), frame.single_mut(), img.single_mut(), arrow.single_mut(), dot.single_mut()) else { return };
    let me = driver.pos();
    let (size, ppm, centre) = view(&mm, &map, w, me);
    f.width = Val::Px(size);
    f.height = Val::Px(size);
    (f.left, f.top, f.right) = if mm.big { (Val::Px((w.width() - size) / 2.0), Val::Px((w.height() - size) / 2.0), Val::Auto) } else { (Val::Auto, Val::Px(10.0), Val::Px(10.0)) };
    let px = |p: MapVec2| Vec2::new(size / 2.0 + (p.x - centre.x) * ppm, size / 2.0 - (p.y - centre.y) * ppm);
    let origin = px(MapVec2::new(0.0, map.0.height));
    i.left = Val::Px(origin.x);
    i.top = Val::Px(origin.y);
    i.width = Val::Px(map.0.width * ppm);
    i.height = Val::Px(map.0.height * ppm);
    let at = px(me);
    a.left = Val::Px(at.x - ARROW_PX as f32 / 2.0);
    a.top = Val::Px(at.y - ARROW_PX as f32 / 2.0);
    turn.rotation = Rot2::radians(std::f32::consts::FRAC_PI_2 - driver.body.heading);
    *dv = if pointer.shown().is_some() { Visibility::Inherited } else { Visibility::Hidden };
    if let Some(g) = pointer.shown() {
        let at = px(g);
        d.left = Val::Px(at.x - 4.5);
        d.top = Val::Px(at.y - 4.5);
    }
}
