use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::ui::RelativeCursorPosition;
use bevy::window::PrimaryWindow;
use sim::map::Vec2 as MapVec2;

use crate::drive::Driver;
use crate::pointer::Pointer;
use crate::prefs::{Act, Binds};
use crate::sandbox::SandboxMap;
use crate::ui::icons::{Icon, Icons};
use crate::ui::style::{panel_border, text, INK, SMALL_SIZE};

pub const SMALL_PX: f32 = 200.0;
const SMALL_SPAN_M: f32 = 170.0;
const BIG_SHARE: f32 = 0.85;
const ARROW_PX: usize = 28;
const MARK_PX: f32 = 20.0;
const MARKS: usize = 32;
const FOG_M: f32 = 2.0;
const SEEN_M: f32 = 32.0;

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

#[derive(Component)]
struct FogImage;

#[derive(Component)]
struct Mark(usize);

#[derive(Resource, Default)]
pub struct Minimap {
    pub big: bool,
}

#[derive(Resource, Default)]
pub struct MapMarks(pub Vec<(MapVec2, Icon, Color)>);

#[derive(Resource)]
pub struct Fog {
    w: usize,
    h: usize,
    seen: Vec<bool>,
    dirty: bool,
    bounds_cache: Option<(MapVec2, MapVec2)>,
}

fn fog_file(save: &str) -> std::path::PathBuf {
    mechanics::game::Game::save_dir().join(format!("{save}.fog"))
}

impl Fog {
    pub fn load(map: &sim::map::MapData, save: Option<&str>) -> Fog {
        let (w, h) = ((map.width / FOG_M).ceil() as usize, (map.height / FOG_M).ceil() as usize);
        let bytes = save.and_then(|s| std::fs::read(fog_file(s)).ok()).filter(|b| b.len() == w * h);
        let seen: Vec<bool> = bytes.map_or_else(|| vec![false; w * h], |b| b.iter().map(|v| *v != 0).collect());
        let mut fog = Fog { w, h, seen, dirty: true, bounds_cache: None };
        fog.recompute_bounds();
        fog
    }

    pub fn save(&self, name: &str) {
        let _ = std::fs::write(fog_file(name), self.seen.iter().map(|v| *v as u8).collect::<Vec<_>>());
    }

    fn recompute_bounds(&mut self) {
        let mut b: Option<(MapVec2, MapVec2)> = None;
        for (i, &s) in self.seen.iter().enumerate() {
            if !s {
                continue;
            }
            let p = MapVec2::new((i % self.w) as f32 * FOG_M, (i / self.w) as f32 * FOG_M);
            b = Some(match b {
                None => (p, p),
                Some((lo, hi)) => (MapVec2::new(lo.x.min(p.x), lo.y.min(p.y)), MapVec2::new(hi.x.max(p.x), hi.y.max(p.y))),
            });
        }
        self.bounds_cache = b;
    }

    fn look(&mut self, at: MapVec2) {
        let r = (SEEN_M / FOG_M) as i32;
        let (cx, cy) = ((at.x / FOG_M) as i32, (at.y / FOG_M) as i32);
        for y in (cy - r).max(0)..(cy + r + 1).min(self.h as i32) {
            for x in (cx - r).max(0)..(cx + r + 1).min(self.w as i32) {
                if (x - cx).pow(2) + (y - cy).pow(2) <= r * r {
                    if !std::mem::replace(&mut self.seen[(y * self.w as i32 + x) as usize], true) {
                        self.dirty = true;
                        let p = MapVec2::new(x as f32 * FOG_M, y as f32 * FOG_M);
                        self.bounds_cache = Some(match self.bounds_cache {
                            None => (p, p),
                            Some((lo, hi)) => (MapVec2::new(lo.x.min(p.x), lo.y.min(p.y)), MapVec2::new(hi.x.max(p.x), hi.y.max(p.y))),
                        });
                    }
                }
            }
        }
    }

    fn bounds(&self) -> Option<(MapVec2, MapVec2)> {
        self.bounds_cache
    }

    fn write_rgba(&self, data: &mut [u8]) {
        let dark = |x: usize, y: usize| {
            let near = (y.saturating_sub(2)..(y + 3).min(self.h)).flat_map(|j| (x.saturating_sub(2)..(x + 3).min(self.w)).map(move |i| j * self.w + i));
            let (hidden, all) = near.fold((0, 0), |(a, b), i| (a + !self.seen[i] as u32, b + 1));
            (hidden * 255 / all) as u8
        };
        for (row_idx, y) in (0..self.h).rev().enumerate() {
            for x in 0..self.w {
                let i = (row_idx * self.w + x) * 4;
                data[i..i + 4].copy_from_slice(&[14, 16, 24, dark(x, y)]);
            }
        }
    }

    fn image(&self) -> Image {
        let mut px = vec![0u8; self.w * self.h * 4];
        self.write_rgba(&mut px);
        let mut img = Image::new(
            Extent3d { width: self.w as u32, height: self.h as u32, depth_or_array_layers: 1 },
            TextureDimension::D2,
            px,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        img.sampler = bevy::image::ImageSampler::linear();
        img
    }
}

pub struct MinimapPlugin;

impl Plugin for MinimapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Minimap>()
            .init_resource::<MapMarks>()
            .init_resource::<Icons>()
            .add_systems(OnEnter(crate::screen::AppPhase::World), spawn.in_set(crate::sandbox::WorldEnter::After))
            .add_systems(
                Update,
                (toggle, click.before(crate::sandbox::drive_player).run_if(crate::devlevel::not_playing), (layout, fog.run_if(resource_exists::<Fog>), marks).chain().after(crate::sandbox::drive_player))
                    .run_if(in_state(crate::screen::AppPhase::World))
                    .run_if(resource_exists::<Driver>),
            );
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

fn spawn(mut commands: Commands, mut images: ResMut<Assets<Image>>, map: Res<SandboxMap>, args: Res<crate::Settings>) {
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
        Node { position_type: PositionType::Absolute, width: Val::Px(SMALL_PX), height: Val::Px(SMALL_PX), border: UiRect::all(Val::Px(2.0)), border_radius: BorderRadius::all(Val::Px(8.0)), overflow: Overflow::clip(), ..default() },
        BackgroundColor(Color::srgb(0.1, 0.12, 0.1)),
        panel_border(),
        RelativeCursorPosition::default(),
        GlobalZIndex(20),
        if args.game { Visibility::Hidden } else { Visibility::Inherited },
        children![
            (MapImage, ImageNode::new(plan), Node { position_type: PositionType::Absolute, ..default() }, children![
                (FogImage, ImageNode::default(), Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() }, Visibility::Hidden)
            ]),
            (GoalDot, Node { border_radius: BorderRadius::MAX, ..abs(9.0) }, BackgroundColor(Color::srgb(1.0, 0.85, 0.3)), Visibility::Hidden),
            (Arrow, ImageNode::new(arrow), abs(ARROW_PX as f32), UiTransform::default()),
            (Node::default(), Children::spawn(SpawnIter((0..MARKS).map(|i| (Mark(i), Node { position_type: PositionType::Absolute, width: Val::Px(MARK_PX), height: Val::Px(MARK_PX), ..default() }, ImageNode::default(), Visibility::Hidden))))),
            (Node { position_type: PositionType::Absolute, top: Val::Px(4.0), left: Val::Percent(50.0), margin: UiRect::left(Val::Px(-5.0)), ..default() }, Text::new("N"), text(SMALL_SIZE, INK)),
        ],
    ));
}

pub fn toggle(binds: Option<Binds>, keys: Res<ButtonInput<KeyCode>>, covered: Option<Res<crate::prefs::Covered>>, mut mm: ResMut<Minimap>, mut pointer: ResMut<Pointer>) {
    let close = mm.big && keys.just_pressed(KeyCode::Escape);
    let flip = binds.map_or_else(|| keys.just_pressed(KeyCode::KeyM), |c| c.just_pressed(Act::Map));
    if (close || flip) && !covered.is_some_and(|c| c.0) {
        mm.big = !mm.big;
        pointer.captured = !mm.big;
    }
}

fn view(mm: &Minimap, map: &SandboxMap, fog: Option<&Fog>, window: Vec2, me: MapVec2) -> (f32, f32, MapVec2) {
    if mm.big {
        let size = window.x.min(window.y) * BIG_SHARE;
        let (lo, hi) = fog.and_then(Fog::bounds).unwrap_or((MapVec2::new(0.0, 0.0), MapVec2::new(map.0.width, map.0.height)));
        let span = (hi.x - lo.x).max(hi.y - lo.y).max(SMALL_SPAN_M) * 1.1;
        (size, size / span, MapVec2::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0))
    } else {
        (SMALL_PX, SMALL_PX / SMALL_SPAN_M, me)
    }
}

#[allow(clippy::too_many_arguments)]
fn click(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mm: Res<Minimap>,
    fog: Option<Res<Fog>>,
    map: Res<SandboxMap>,
    driver: Res<Driver>,
    scale: Res<UiScale>,
    window: Query<&Window, With<PrimaryWindow>>,
    frame: Query<&RelativeCursorPosition, With<Frame>>,
    mut pointer: ResMut<Pointer>,
) {
    let (Ok(w), Ok(rel)) = (window.single(), frame.single()) else { return };
    if pointer.captured || !mouse.just_pressed(MouseButton::Left) || !rel.cursor_over {
        return;
    }
    let Some(n) = rel.normalized else { return };
    let (size, ppm, centre) = view(&mm, &map, fog.as_deref(), w.size() / scale.0, driver.pos());
    let at = MapVec2::new((centre.x + n.x * size / ppm).clamp(0.0, map.0.width), (centre.y - n.y * size / ppm).clamp(0.0, map.0.height));
    pointer.go(at, keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
}

fn fog(
    mm: Res<Minimap>,
    args: Res<crate::Settings>,
    mut fog: ResMut<Fog>,
    driver: Res<Driver>,
    mut images: ResMut<Assets<Image>>,
    mut q: Query<(&mut ImageNode, &mut Visibility), With<FogImage>>,
) {
    fog.look(driver.pos());
    if (args.game && !mm.big) || !fog.dirty {
        return;
    }
    fog.dirty = false;
    let expect = fog.w * fog.h * 4;
    for (mut n, mut v) in &mut q {
        let updated = if let Some(mut img) = images.get_mut(&n.image) {
            if let Some(data) = img.data.as_mut().filter(|d| d.len() == expect) {
                fog.write_rgba(data);
                true
            } else {
                false
            }
        } else {
            false
        };
        if !updated {
            n.image = images.add(fog.image());
        }
        v.set_if_neq(Visibility::Inherited);
    }
}

#[allow(clippy::too_many_arguments)]
fn marks(mm: Res<Minimap>, args: Res<crate::Settings>, fog: Option<Res<Fog>>, map: Res<SandboxMap>, driver: Res<Driver>, scale: Res<UiScale>, list: Res<MapMarks>, icons: Res<Icons>, window: Query<&Window, With<PrimaryWindow>>, mut q: Query<(&Mark, &mut Node, &mut ImageNode, &mut Visibility)>) {
    if args.game && !mm.big {
        return;
    }
    let Ok(w) = window.single() else { return };
    let (size, ppm, centre) = view(&mm, &map, fog.as_deref(), w.size() / scale.0, driver.pos());
    for (m, mut n, mut img, mut v) in &mut q {
        let Some((at, icon, colour)) = list.0.get(m.0).copied() else {
            v.set_if_neq(Visibility::Hidden);
            continue;
        };
        let edge = size - MARK_PX;
        let put = |d: f32| Val::Px((size / 2.0 + d * ppm - MARK_PX / 2.0).clamp(2.0, edge - 4.0));
        let (l, t) = (put(at.x - centre.x), put(centre.y - at.y));
        if n.left != l {
            n.left = l;
        }
        if n.top != t {
            n.top = t;
        }
        let want = icons.node(icon, colour);
        if img.image != want.image || img.color != want.color {
            *img = want;
        }
        v.set_if_neq(Visibility::Inherited);
    }
}

fn set_val(dst: &mut Val, v: Val) {
    if *dst != v {
        *dst = v;
    }
}

#[allow(clippy::type_complexity)]
fn layout(
    mm: Res<Minimap>,
    args: Res<crate::Settings>,
    fog: Option<Res<Fog>>,
    map: Res<SandboxMap>,
    driver: Res<Driver>,
    pointer: Res<Pointer>,
    scale: Res<UiScale>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut frame: Query<(&mut Node, &mut Visibility), (With<Frame>, Without<MapImage>, Without<Arrow>, Without<GoalDot>)>,
    mut img: Query<&mut Node, (With<MapImage>, Without<Arrow>, Without<GoalDot>)>,
    mut arrow: Query<(&mut Node, &mut UiTransform), (With<Arrow>, Without<GoalDot>)>,
    mut dot: Query<(&mut Node, &mut Visibility), With<GoalDot>>,
) {
    let (Ok(w), Ok((mut f, mut fv)), Ok(mut i), Ok((mut a, mut turn)), Ok((mut d, mut dv))) = (window.single(), frame.single_mut(), img.single_mut(), arrow.single_mut(), dot.single_mut()) else { return };
    let show = !args.game || mm.big;
    fv.set_if_neq(if show { Visibility::Inherited } else { Visibility::Hidden });
    if !show {
        return;
    }
    let me = driver.pos();
    let room = w.size() / scale.0;
    let (size, ppm, centre) = view(&mm, &map, fog.as_deref(), room, me);
    set_val(&mut f.width, Val::Px(size));
    set_val(&mut f.height, Val::Px(size));
    let (fl, ft, fr) = if mm.big { (Val::Px((room.x - size) / 2.0), Val::Px((room.y - size) / 2.0), Val::Auto) } else { (Val::Auto, Val::Px(18.0), Val::Px(18.0)) };
    set_val(&mut f.left, fl);
    set_val(&mut f.top, ft);
    set_val(&mut f.right, fr);
    let px = |p: MapVec2| Vec2::new(size / 2.0 + (p.x - centre.x) * ppm, size / 2.0 - (p.y - centre.y) * ppm);
    let origin = px(MapVec2::new(0.0, map.0.height));
    set_val(&mut i.left, Val::Px(origin.x));
    set_val(&mut i.top, Val::Px(origin.y));
    set_val(&mut i.width, Val::Px(map.0.width * ppm));
    set_val(&mut i.height, Val::Px(map.0.height * ppm));
    let at = px(me);
    set_val(&mut a.left, Val::Px(at.x - ARROW_PX as f32 / 2.0));
    set_val(&mut a.top, Val::Px(at.y - ARROW_PX as f32 / 2.0));
    let rot = Rot2::radians(std::f32::consts::FRAC_PI_2 - driver.body.heading);
    if turn.rotation != rot {
        turn.rotation = rot;
    }
    dv.set_if_neq(if pointer.goal.is_some() { Visibility::Inherited } else { Visibility::Hidden });
    if let Some(g) = pointer.goal {
        let at = px(g.at);
        set_val(&mut d.left, Val::Px(at.x - 4.5));
        set_val(&mut d.top, Val::Px(at.y - 4.5));
    }
}
