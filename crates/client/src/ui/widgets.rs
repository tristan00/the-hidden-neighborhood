#![allow(deprecated)]

use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

use super::style::*;

pub const BTN: Color = Color::srgb(0.11, 0.12, 0.17);
pub const BTN_HOVER: Color = Color::srgb(0.17, 0.18, 0.25);
pub const BTN_PICKED: Color = Color::srgb(0.26, 0.21, 0.15);
pub const BTN_OFF: Color = Color::srgb(0.07, 0.08, 0.12);
pub const PANEL: Color = Color::srgb(0.06, 0.07, 0.105);
pub const AMBER: Color = Color::srgb(0.85, 0.62, 0.30);
pub const AMBER_HOVER: Color = Color::srgb(0.95, 0.72, 0.38);
pub const RADIUS: Val = Val::Px(4.0);

pub type Kids<'a> = ChildSpawnerCommands<'a>;

#[derive(Component)]
#[require(Interaction, Outline = Outline { width: Val::Px(2.0), offset: Val::Px(2.0), color: Color::NONE }, bevy::ui::FocusPolicy = bevy::ui::FocusPolicy::Block)]
pub struct Btn {
    pub base: Color,
    pub hover: Color,
    pub live: bool,
}

#[derive(Resource, Default)]
pub struct Nav {
    pub arrows: bool,
    pub tab: bool,
    pub at: Option<Vec2>,
    pub focus: Option<Entity>,
    pub nudge: f32,
}

#[derive(Component)]
pub struct Nudged;

pub struct NavPlugin;

impl Plugin for NavPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Nav>().add_systems(PreUpdate, navigate.after(bevy::ui::UiSystems::Focus)).add_systems(Update, hover);
    }
}

fn hover(mut q: Query<(&Interaction, &Btn, &mut BackgroundColor), Changed<Interaction>>) {
    for (i, b, mut bg) in &mut q {
        bg.0 = if *i == Interaction::None { b.base } else { b.hover };
    }
}

fn step(here: Vec2, all: &[(Entity, Vec2)], dir: Vec2) -> Option<(Entity, Vec2)> {
    let cost = |p: Vec2| {
        let d = p - here;
        let along = d.dot(dir);
        (along > 2.0).then_some(along + 3.0 * d.perp_dot(dir).abs())
    };
    all.iter().filter_map(|b| Some((cost(b.1)?, *b))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|b| b.1)
}

#[allow(clippy::too_many_arguments)]
fn navigate(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut nav: ResMut<Nav>,
    roots: Query<&GlobalZIndex>,
    added_roots: Query<(), Added<GlobalZIndex>>,
    parents: Query<&ChildOf>,
    nudged: Query<(), With<Nudged>>,
    mut q: Query<(Entity, &Btn, &UiGlobalTransform, &InheritedVisibility, &mut Interaction, &mut Outline)>,
) {
    if nav.nudge != 0.0 {
        nav.nudge = 0.0;
    }
    let mouse_click = mouse.get_just_pressed().next().is_some();
    let nav_key = keys.get_just_pressed().any(|k| matches!(k, KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::Tab | KeyCode::Enter));
    let disabled = !nav.arrows && !nav.tab;
    if (disabled || mouse_click) && nav.at.is_none() && nav.focus.is_none() {
        return;
    }
    if !nav_key && !mouse_click && !disabled && !nav.is_changed() && added_roots.is_empty() {
        let valid = match (nav.at, nav.focus) {
            (None, None) => true,
            (Some(_), Some(e)) => q.get(e).is_ok_and(|(_, b, _, vis, _, o)| b.live && vis.get() && o.color == AMBER),
            _ => false,
        };
        if valid {
            return;
        }
    }
    if disabled || mouse_click {
        nav.at = None;
    }
    let layer = |e: Entity| parents.iter_ancestors(e).last().and_then(|r| roots.get(r).ok()).map_or(0, |z| z.0);
    let shown: Vec<(Entity, Vec2, i32)> = q.iter().filter(|b| b.1.live && b.3.get()).map(|b| (b.0, b.2.translation, layer(b.0))).collect();
    let top = shown.iter().map(|b| b.2).max().unwrap_or(0);
    let mut all: Vec<(Entity, Vec2)> = shown.iter().filter(|b| b.2 == top).map(|b| (b.0, b.1)).collect();
    all.sort_by(|a, b| (a.1.y.round(), a.1.x).partial_cmp(&(b.1.y.round(), b.1.x)).expect("finite layout"));
    let mut now = nav.at.and_then(|at| all.iter().copied().min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at))));
    let mut press = false;
    for k in keys.get_just_pressed() {
        let dir = match k {
            KeyCode::ArrowUp => Vec2::NEG_Y,
            KeyCode::ArrowDown => Vec2::Y,
            KeyCode::ArrowLeft => Vec2::NEG_X,
            KeyCode::ArrowRight => Vec2::X,
            KeyCode::Tab if nav.tab => {
                let back = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
                let i = now.and_then(|n| all.iter().position(|b| b.0 == n.0));
                let n = all.len().max(1);
                now = all.get(i.map_or(if back { n - 1 } else { 0 }, |i| if back { (i + n - 1) % n } else { (i + 1) % n })).copied();
                continue;
            }
            KeyCode::Enter => {
                if keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) {
                    continue;
                }
                press = now.is_some();
                continue;
            }
            _ => continue,
        };
        if dir.x != 0.0 && now.is_some_and(|n| nudged.contains(n.0)) {
            nav.nudge = dir.x;
        } else if nav.arrows {
            now = now.map_or(all.first().copied(), |n| step(n.1, &all, dir).or(Some(n)));
        }
    }
    let next = (now.map(|n| n.1), now.map(|n| n.0));
    if (nav.at, nav.focus) != next {
        (nav.at, nav.focus) = next;
    }
    for (e, _, _, _, mut i, mut o) in &mut q {
        let on = now.is_some_and(|n| n.0 == e);
        let c = if on { AMBER } else { Color::NONE };
        if o.color != c {
            o.color = c;
        }
        if on && press {
            *i = Interaction::Pressed;
        }
    }
}

pub fn pressed<A: Component + Clone>(q: &Query<(&Interaction, &Btn, &A), Changed<Interaction>>) -> Vec<A> {
    q.iter().filter(|(i, b, _)| b.live && **i == Interaction::Pressed).map(|(_, _, a)| a.clone()).collect()
}

pub fn column(gap: f32) -> Node {
    Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(gap), ..default() }
}

pub fn row(gap: f32) -> Node {
    Node { column_gap: Val::Px(gap), row_gap: Val::Px(gap), ..default() }
}

pub fn cover() -> Node {
    Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..column(16.0) }
}

pub fn window(wide: f32, tall: f32) -> (Node, BackgroundColor) {
    (Node { width: Val::Px(wide), height: Val::Px(tall), padding: UiRect::all(Val::Px(24.0)), border_radius: BorderRadius::all(Val::Px(8.0)), ..column(14.0) }, BackgroundColor(PANEL))
}

pub fn round() -> BorderRadius {
    BorderRadius::all(RADIUS)
}

pub fn clip(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => format!("{}...", s[..i].trim_end()),
        None => s.to_string(),
    }
}

pub fn button_colors(primary: bool, live: bool) -> (Color, Color, Color) {
    if !live {
        (BTN_OFF, BTN_OFF, INK_DIM.with_alpha(0.4))
    } else if primary {
        (AMBER, AMBER_HOVER, Color::BLACK)
    } else {
        (BTN, BTN_HOVER, INK)
    }
}

pub fn btn_bundle(primary: bool, live: bool, grow: f32) -> (Node, BackgroundColor, Btn) {
    let (base, hover, _) = button_colors(primary, live);
    (
        Node { flex_grow: grow, padding: UiRect::axes(Val::Px(18.0), Val::Px(10.0)), justify_content: JustifyContent::Center, border_radius: round(), ..default() },
        BackgroundColor(base),
        Btn { base, hover, live },
    )
}

pub fn choice_bundle(width: Val, picked: bool, live: bool) -> (Node, BackgroundColor, BorderColor, Btn) {
    let base = if picked { BTN_PICKED } else { BTN };
    (
        Node { width, flex_shrink: 0.0, padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)), border: UiRect::left(Val::Px(3.0)), border_radius: round(), ..column(1.0) },
        BackgroundColor(base),
        BorderColor::all(if picked { AMBER } else { Color::NONE }),
        Btn { base, hover: if live { BTN_HOVER } else { base }, live },
    )
}

pub fn button<A: Component>(p: &mut Kids, label: &str, a: A, primary: bool, live: bool, grow: f32) {
    let (_, _, ink) = button_colors(primary, live);
    let mut e = p.spawn(btn_bundle(primary, live, grow));
    if live {
        e.insert(a);
    }
    e.with_child((Text::new(label), text(TEXT_SIZE, ink)));
}

pub fn choice<A: Component>(p: &mut Kids, width: Val, a: A, picked: bool, live: bool, title: &str, sub: Option<&str>) {
    let mut e = p.spawn(choice_bundle(width, picked, live));
    if live {
        e.insert(a);
    }
    e.with_children(|b| {
        b.spawn((Text::new(title), text(15.0, if live { INK } else { INK_DIM })));
        if let Some(s) = sub.filter(|s| !s.is_empty()) {
            b.spawn((Text::new(s), text(13.0, INK_DIM)));
        }
    });
}

pub fn kv_row(p: &mut Kids, name: &str, status: &str, ink: Color) {
    p.spawn(Node { justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center, ..row(16.0) }).with_children(|line| {
        line.spawn((Text::new(name), text(SMALL_SIZE, ink)));
        line.spawn((Node { flex_shrink: 0.0, ..default() }, Text::new(status), text(SMALL_SIZE, ink)));
    });
}
