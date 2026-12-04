use bevy::prelude::*;
use mechanics::survival::Cargo;

use crate::devlevel::DevWorld;
use crate::play::PlayUi;
use crate::prefs::{Act, Prefs};
use crate::screen::AppPhase;
use crate::ui::style::{text, INK};
use crate::ui::widgets::{column, round, row};
use crate::Settings;

fn place(left: Option<f32>, right: Option<f32>, top: Option<f32>, bottom: Option<f32>, mut base: Node) -> Node {
    base.position_type = PositionType::Absolute;
    if let Some(v) = left { base.left = Val::Px(v); }
    if let Some(v) = right { base.right = Val::Px(v); }
    if let Some(v) = top { base.top = Val::Px(v); }
    if let Some(v) = bottom { base.bottom = Val::Px(v); }
    base
}

const EDGE: f32 = 16.0;
const BG: Color = Color::srgba(0.04, 0.045, 0.06, 0.72);
const TRACK: Color = Color::srgba(1.0, 1.0, 1.0, 0.14);
const HP_COL: Color = Color::srgb(0.86, 0.30, 0.28);
const STAM_COL: Color = Color::srgb(0.92, 0.90, 0.82);
const FOOD_COL: Color = Color::srgb(0.88, 0.66, 0.28);
const HYDR_COL: Color = Color::srgb(0.32, 0.68, 0.90);
const CARGO_FOOD: Color = Color::srgb(0.92, 0.68, 0.30);
const CARGO_BED: Color = Color::srgb(0.55, 0.78, 0.42);
const BAR_W: f32 = 96.0;
const BAR_H: f32 = 7.0;

#[derive(Component)]
pub struct HudRoot;
#[derive(Component)]
struct TopReadout;
#[derive(Component, Clone, Copy)]
enum Bar {
    Health,
    Stamina,
    Satiety,
    Hydration,
}
#[derive(Component)]
struct CargoDot;
#[derive(Component)]
struct BottomZone;
#[derive(Component)]
struct HurtFlash;

#[derive(Resource)]
struct FpsMeter {
    smooth_dt: f32,
    since_draw: f32,
    shown_fps: u32,
}

impl Default for FpsMeter {
    fn default() -> Self {
        Self { smooth_dt: 1.0 / 60.0, since_draw: 0.0, shown_fps: 60 }
    }
}

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        let on = |s: Res<Settings>| s.game;
        app.init_resource::<FpsMeter>()
            .add_systems(OnEnter(AppPhase::World), spawn.in_set(crate::sandbox::WorldEnter::After).run_if(on))
            .add_systems(
                Update,
                (hide, update_top, update_vitals, update_bottom, update_hurt_flash)
                    .run_if(in_state(AppPhase::World))
                    .run_if(on)
                    .run_if(resource_exists::<DevWorld>),
            );
    }
}

fn spawn(mut commands: Commands) {
    commands
        .spawn((
            HudRoot,
            Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
            GlobalZIndex(10),
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
                    border_radius: round(),
                    ..place(Some(EDGE), None, Some(EDGE), None, row(10.0))
                },
                BackgroundColor(BG),
            ))
            .with_child((TopReadout, Text::new("60 FPS  22:00"), text(13.0, INK)));

            root.spawn((
                Node {
                    align_items: AlignItems::Center,
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
                    border_radius: round(),
                    ..place(Some(EDGE), None, None, Some(EDGE), row(10.0))
                },
                BackgroundColor(BG),
            ))
            .with_children(|r| {
                r.spawn(column(6.0)).with_children(|c| {
                    for (bar, col) in [(Bar::Health, HP_COL), (Bar::Stamina, STAM_COL), (Bar::Satiety, FOOD_COL), (Bar::Hydration, HYDR_COL)] {
                        c.spawn((
                            Node { width: Val::Px(BAR_W), height: Val::Px(BAR_H), border_radius: round(), ..default() },
                            BackgroundColor(TRACK),
                        ))
                        .with_child((
                            bar,
                            Node { width: Val::Percent(100.0), height: Val::Percent(100.0), border_radius: round(), ..default() },
                            BackgroundColor(col),
                        ));
                    }
                });
                r.spawn((
                    CargoDot,
                    Node { width: Val::Px(12.0), height: Val::Px(12.0), border_radius: round(), ..default() },
                    BackgroundColor(CARGO_FOOD),
                    Visibility::Hidden,
                ));
            });

            root.spawn((
                HurtFlash,
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    border: UiRect::all(Val::Px(26.0)),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                BorderColor::all(Color::NONE),
            ));

            root.spawn((
                BottomZone,
                Node {
                    width: Val::Percent(100.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..place(Some(0.0), None, None, Some(EDGE + 2.0), row(8.0))
                },
            ));
        });
}

fn hide(ui: Res<PlayUi>, mm: Res<crate::minimap::Minimap>, mut q: Query<&mut Visibility, With<HudRoot>>) {
    let vis = if ui.covered() || mm.big { Visibility::Hidden } else { Visibility::Inherited };
    for mut v in &mut q {
        v.set_if_neq(vis);
    }
}

fn update_top(
    time: Res<Time>,
    w: Res<DevWorld>,
    mut meter: ResMut<FpsMeter>,
    mut q: Query<&mut Text, With<TopReadout>>,
    mut last: Local<(u32, u8, u8)>,
) {
    let dt = time.delta_secs().clamp(0.0005, 0.25);
    meter.smooth_dt = meter.smooth_dt * 0.9 + dt * 0.1;
    meter.since_draw += dt;
    if meter.since_draw >= 0.25 {
        meter.since_draw = 0.0;
        meter.shown_fps = (1.0 / meter.smooth_dt).round() as u32;
    }
    let clk = &w.sim().world().shared.clock;
    let mins = ((clk.seconds_of_day() / 60) % 60) as u8;
    let key = (meter.shown_fps, clk.hour() as u8, mins);
    if *last == key {
        return;
    }
    *last = key;
    if let Ok(mut t) = q.single_mut() {
        **t = format!("{} FPS   {:02}:{:02}", key.0, key.1, key.2);
    }
}

fn update_vitals(
    w: Res<DevWorld>,
    mut bars: Query<(&Bar, &mut Node)>,
    mut cargo: Query<(&mut Visibility, &mut BackgroundColor), With<CargoDot>>,
) {
    let sv = &w.sim().modules.survival;
    for (bar, mut node) in &mut bars {
        let pct = match bar {
            Bar::Health => sv.health,
            Bar::Stamina => sv.stamina,
            Bar::Satiety => 1.0 - sv.hunger,
            Bar::Hydration => 1.0 - sv.thirst,
        }
        .clamp(0.0, 1.0)
            * 100.0;
        let next = Val::Percent((pct * 2.0).round() * 0.5);
        if node.width != next {
            node.width = next;
        }
    }
    if let Ok((mut vis, mut bg)) = cargo.single_mut() {
        match sv.cargo {
            Some((c, _)) => {
                vis.set_if_neq(Visibility::Inherited);
                bg.0 = if c == Cargo::Food { CARGO_FOOD } else { CARGO_BED };
            }
            None => {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    }
}

fn update_hurt_flash(
    time: Res<Time>,
    mut ui: ResMut<PlayUi>,
    mut q: Query<(&mut BackgroundColor, &mut BorderColor), With<HurtFlash>>,
) {
    if ui.hurt_flash > 0.0 {
        ui.hurt_flash = (ui.hurt_flash - time.delta_secs() * 2.8).max(0.0);
    }
    let a = ui.hurt_flash;
    if let Ok((mut bg, mut border)) = q.single_mut() {
        bg.0 = if a > 0.01 { Color::srgba(0.80, 0.12, 0.10, a * 0.14) } else { Color::NONE };
        *border = BorderColor::all(if a > 0.01 { Color::srgba(0.92, 0.16, 0.12, a * 0.42) } else { Color::NONE });
    }
}

fn spawn_pill(parent: &mut ChildSpawnerCommands, key: String, hint: &'static str) {
    parent
        .spawn((
            Node { align_items: AlignItems::Center, padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)), border_radius: round(), ..row(8.0) },
            BackgroundColor(BG),
        ))
        .with_children(|c| {
            c.spawn((
                Node { padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)), border_radius: round(), ..default() },
                BackgroundColor(INK),
            ))
            .with_child((Text::new(key), text(12.0, Color::BLACK)));
            c.spawn((Text::new(hint), text(14.0, INK)));
        });
}

fn update_bottom(
    mut commands: Commands,
    w: Res<DevWorld>,
    ui: Res<PlayUi>,
    mm: Res<crate::minimap::Minimap>,
    prefs: Res<Prefs>,
    root: Query<(Entity, Ref<BottomZone>)>,
    mut last: Local<Option<Vec<(String, &'static str)>>>,
) {
    let Ok((container, tag)) = root.single() else { return };
    let mut next: Vec<(String, &'static str)> = Vec::new();
    if !ui.covered() && !mm.big {
        if let Some(act) = crate::play::primary_hint(&w.game) {
            next.push((prefs.bind(Act::Use).label(), act));
        }
        if crate::play::hostile_pet_near(&w.game) {
            next.push((prefs.bind(Act::Swipe).label(), "Swipe"));
        }
        if crate::play::pet_standoff_near(&w.game) {
            next.push((prefs.bind(Act::Call).label(), crate::play::vocal_hint(&w.game)));
        }
    }
    if last.as_ref() == Some(&next) && !tag.is_added() {
        return;
    }
    *last = Some(next.clone());
    commands.entity(container).despawn_related::<Children>().with_children(|r| {
        for (key, hint) in next {
            spawn_pill(r, key, hint);
        }
    });
}
