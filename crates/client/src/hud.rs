use bevy::prelude::*;
use mechanics::game::Game;

use crate::devlevel::DevWorld;
use crate::play::{dist, PlayUi};
use crate::prefs::{Act, Prefs};
use crate::screen::AppPhase;
use crate::ui::icons::{Icon, Icons};
use crate::ui::style::{text, INK, SMALL_SIZE};
use crate::ui::widgets::{column, round, row, AMBER};
use crate::Settings;

const EDGE: f32 = 18.0;
const GAUGE: f32 = 42.0;
const SHADE: Color = Color::srgba(0.03, 0.035, 0.06, 0.72);
const LOW: Color = Color::srgb(0.95, 0.30, 0.22);
const HOSTILE: Color = Color::srgb(0.98, 0.42, 0.32);
const TOASTS: usize = 4;
const NEAR_M: f32 = 4.0;
const TOAST_TOP: f32 = 66.0;
const PROMPTS: usize = 5;

#[derive(Component)]
pub struct HudRoot;
#[derive(Component, Clone, Copy, PartialEq)]
enum Gauge { Health, Food, Water, Rest, Warmth, Notice, Stir }
#[derive(Component)]
struct GaugeBox(Gauge);
#[derive(Component)]
struct GaugeClip(Gauge);
#[derive(Component)]
struct GaugeIcon(Gauge);
#[derive(Component)]
struct Breath;
#[derive(Component)]
struct Prompts;
#[derive(Component)]
struct Toasts;
#[derive(Component, Clone, Copy, PartialEq)]
enum Line { Goal, Range, Clock, Ground, Cargo, Ails, Chase, Senses }

impl Gauge {
    fn tag(self) -> &'static str {
        match self { Gauge::Health => "HP", Gauge::Food => "Food", Gauge::Water => "Water", Gauge::Rest => "Rest", Gauge::Warmth => "Warm", Gauge::Notice => "Alert", Gauge::Stir => "Stir" }
    }
    fn icon(self) -> Icon {
        match self { Gauge::Health => Icon::Heart, Gauge::Food => Icon::Food, Gauge::Water => Icon::Drop, Gauge::Rest => Icon::Moon, Gauge::Warmth => Icon::Flame, Gauge::Notice | Gauge::Stir => Icon::Eye }
    }
    fn rises(self) -> bool { matches!(self, Gauge::Notice | Gauge::Stir) }
    fn level(self, g: &Game) -> f32 {
        let m = &g.play().modules;
        let sv = &m.survival;
        match self {
            Gauge::Health => sv.health,
            Gauge::Food => 1.0 - sv.hunger,
            Gauge::Water => 1.0 - sv.thirst,
            Gauge::Rest => 1.0 - sv.fatigue,
            Gauge::Warmth => sv.warmth,
            Gauge::Notice => m.awareness.at(g.me()),
            Gauge::Stir => m.indoors.inside.and_then(|i| i.household).and_then(|h| m.indoors.stir.get(&h)).copied().unwrap_or(0.0),
        }
        .clamp(0.0, 1.0)
    }
    fn shown(self, g: &Game) -> bool {
        match self { Gauge::Notice => self.level(g) > 0.02, Gauge::Stir => g.play().modules.indoors.inside.is_some_and(|i| i.household.is_some()), _ => true }
    }
}

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        let playing = |s: Res<Settings>| s.game;
        app.init_resource::<Icons>()
            .add_systems(OnEnter(AppPhase::World), spawn.in_set(crate::sandbox::WorldEnter::After).run_if(playing))
            .add_systems(Update, (gauges, lines, prompts, toasts, hide).after(crate::play::refresh).run_if(in_state(AppPhase::World)).run_if(playing).run_if(resource_exists::<DevWorld>));
    }
}

fn place(left: Option<f32>, right: Option<f32>, top: Option<f32>, bottom: Option<f32>, node: Node) -> Node {
    let v = |o: Option<f32>| o.map_or(Val::Auto, Val::Px);
    Node { position_type: PositionType::Absolute, left: v(left), right: v(right), top: v(top), bottom: v(bottom), ..node }
}

fn gauge(p: &mut ChildSpawnerCommands, icons: &Icons, g: Gauge) {
    let at = Node { position_type: PositionType::Absolute, left: Val::Px(6.0), bottom: Val::Px(6.0), width: Val::Px(GAUGE - 16.0), height: Val::Px(GAUGE - 16.0), ..default() };
    p.spawn((GaugeBox(g), Node { align_items: AlignItems::Center, ..column(2.0) })).with_children(|col| {
        col.spawn((Node { width: Val::Px(GAUGE), height: Val::Px(GAUGE), border: UiRect::all(Val::Px(2.0)), border_radius: BorderRadius::MAX, ..default() }, BackgroundColor(SHADE), BorderColor::all(Color::NONE))).with_children(|b| {
            b.spawn((at.clone(), icons.node(g.icon(), INK.with_alpha(0.16))));
            b.spawn((GaugeClip(g), Node { position_type: PositionType::Absolute, bottom: Val::Px(0.0), width: Val::Percent(100.0), height: Val::Percent(100.0), overflow: Overflow::clip(), ..default() }))
                .with_child((GaugeIcon(g), at, icons.node(g.icon(), INK)));
        });
        col.spawn((Text::new(g.tag()), text(10.5, INK.with_alpha(0.8))));
    });
}

fn spawn(mut commands: Commands, icons: Res<Icons>) {
    let line = |l: Line, size: f32, c: Color| (l, Text::new(""), text(size, c), TextShadow { offset: Vec2::splat(1.5), color: Color::BLACK.with_alpha(0.8) });
    commands.spawn((HudRoot, GlobalZIndex(25), Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() })).with_children(|hud| {
        hud.spawn(place(Some(EDGE), None, Some(EDGE), None, Node { align_items: AlignItems::FlexStart, ..column(8.0) })).with_children(|c| {
            c.spawn((Node { max_width: Val::Px(520.0), align_items: AlignItems::Center, padding: UiRect::axes(Val::Px(12.0), Val::Px(7.0)), border_radius: round(), ..row(12.0) }, BackgroundColor(SHADE))).with_children(|c| {
                c.spawn(line(Line::Goal, 17.0, INK));
                c.spawn((Node { flex_shrink: 0.0, ..default() }, line(Line::Range, 15.0, AMBER)));
            });
        });
        hud.spawn((Node { padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)), border_radius: round(), ..place(None, Some(EDGE), None, Some(EDGE), default()) }, BackgroundColor(SHADE))).with_child(line(Line::Senses, 13.0, AMBER));
        hud.spawn((Toasts, place(Some(EDGE), None, Some(TOAST_TOP), None, column(4.0))));
        hud.spawn(place(None, Some(EDGE), Some(crate::minimap::SMALL_PX + EDGE + 8.0), None, Node { align_items: AlignItems::Center, justify_content: JustifyContent::FlexEnd, ..row(8.0) })).with_children(|c| {
            c.spawn(line(Line::Ground, SMALL_SIZE, HOSTILE));
            gauge(c, &icons, Gauge::Notice);
            c.spawn((Node { padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)), border_radius: round(), ..default() }, BackgroundColor(SHADE))).with_child(line(Line::Clock, 17.0, INK));
        });
        hud.spawn(place(Some(EDGE), None, None, Some(EDGE), column(8.0))).with_children(|c| {
            c.spawn(line(Line::Ails, SMALL_SIZE, HOSTILE));
            c.spawn(Node { align_items: AlignItems::Center, ..row(8.0) }).with_children(|r| {
                for g in [Gauge::Health, Gauge::Food, Gauge::Water, Gauge::Rest, Gauge::Warmth] { gauge(r, &icons, g); }
                r.spawn(line(Line::Cargo, 15.0, INK));
            });
            c.spawn((Node { width: Val::Px(GAUGE * 5.0 + 32.0), height: Val::Px(4.0), ..default() }, BackgroundColor(Color::NONE))).with_child((Breath, Node { width: Val::Percent(100.0), height: Val::Percent(100.0), border_radius: round(), ..default() }, BackgroundColor(INK)));
        });
        hud.spawn(Node { width: Val::Percent(100.0), align_items: AlignItems::Center, ..place(Some(0.0), None, Some(EDGE), None, column(6.0)) }).with_children(|c| {
            gauge(c, &icons, Gauge::Stir);
            c.spawn(line(Line::Chase, 26.0, HOSTILE));
        });
        hud.spawn((Prompts, Node { width: Val::Percent(100.0), justify_content: JustifyContent::Center, ..place(Some(0.0), None, None, Some(EDGE + 60.0), row(22.0)) }));
    });
}

fn hide(ui: Res<PlayUi>, mut q: Query<&mut Visibility, Or<(With<crate::minimap::Frame>, With<HudRoot>)>>) {
    let vis = if ui.covered() { Visibility::Hidden } else { Visibility::Inherited };
    for mut v in &mut q { v.set_if_neq(vis); }
}

#[allow(clippy::type_complexity)]
fn gauges(
    time: Res<Time>,
    w: Res<DevWorld>,
    mut boxes: Query<(&GaugeBox, &mut Node), (Without<GaugeClip>, Without<Breath>)>,
    mut clips: Query<(&GaugeClip, &mut Node), Without<Breath>>,
    mut icons: Query<(&GaugeIcon, &mut ImageNode)>,
    mut breath: Query<(&mut Node, &mut BackgroundColor), With<Breath>>,
) {
    let g = &w.game;
    let beat = 0.6 + 0.4 * (time.elapsed_secs() * 5.0).sin();
    for (b, mut n) in &mut boxes {
        let d = if b.0.shown(g) { Display::Flex } else { Display::None };
        if n.display != d { n.display = d; }
    }
    for (c, mut n) in &mut clips {
        let h = Val::Percent((8.0 + (GAUGE - 16.0) * c.0.level(g)) / GAUGE * 100.0);
        if n.height != h { n.height = h; }
    }
    for (i, mut img) in &mut icons {
        let risk = if i.0.rises() { i.0.level(g) } else { 1.0 - i.0.level(g) };
        let col = if risk > 0.75 { LOW.with_alpha(beat) } else if risk > 0.5 { AMBER } else { INK };
        if img.color != col { img.color = col; }
    }
    for (mut n, mut bg) in &mut breath {
        let v = g.play().modules.survival.stamina;
        let width = Val::Percent(v.clamp(0.0, 1.0) * 100.0);
        if n.width != width { n.width = width; }
        let col = if v < 0.99 { INK.with_alpha(0.85) } else { Color::NONE };
        if bg.0 != col { bg.0 = col; }
    }
}

fn lines(w: Res<DevWorld>, ui: Res<PlayUi>, prefs: Res<Prefs>, mut q: Query<(&Line, &mut Text)>) {
    let (g, p) = (&w.game, w.game.play());
    let (m, sh) = (&p.modules, &p.world().shared);
    let (goal, target) = g.objective();
    for (l, mut t) in &mut q {
        let s = match l {
            Line::Goal => goal.clone(),
            Line::Range => target.map(|at| dist(at, g.me())).filter(|d| *d > NEAR_M).map_or_else(String::new, |d| format!("{d:.0} m")),
            Line::Clock => format!("{:02}:{:02}", sh.clock.hour(), (sh.clock.hour_f32().fract() * 60.0) as u32),
            Line::Ground => m.squads.dominant(g.me()).filter(|(s, _)| m.squads.hostile(m.squads.mine, Some(*s))).map_or_else(String::new, |_| "Hostile ground".into()),
            Line::Cargo => m.squads.me.cargo.map_or_else(String::new, |(c, kg)| format!("{kg:.1} kg {}", c.word())),
            Line::Ails => m.survival.ailments.iter().map(|a| a.kind.name()).collect::<Vec<_>>().join("  "),
            Line::Chase => m.indoors.chase.map_or_else(String::new, |c| format!("GET OUT  {}", c.1.saturating_sub(p.tick()) / 20)),
            Line::Senses => if ui.senses { format!("SENSES ON | [{}] off | [{}] chatter", prefs.bind(Act::Sense).label(), prefs.bind(Act::Call).label()) } else { format!("[{}] Senses | [{}] Chatter", prefs.bind(Act::Sense).label(), prefs.bind(Act::Call).label()) },
        };
        if **t != s { **t = s; }
    }
}

fn prompts(mut commands: Commands, w: Res<DevWorld>, ui: Res<PlayUi>, mm: Res<crate::minimap::Minimap>, prefs: Res<Prefs>, root: Query<(Entity, Ref<Prompts>)>, mut last: Local<Vec<(String, String)>>) {
    let Ok((container, tag)) = root.single() else { return };
    let want: Vec<(String, String)> = if ui.covered() || mm.big {
        Vec::new()
    } else {
        crate::play::prompts(&w.game).into_iter().take(PROMPTS).map(|(a, l)| (if a == Act::Follow { format!("{}-{}", prefs.bind(a).label(), prefs.bind(Act::Escape).label()) } else { prefs.bind(a).label() }, l)).collect()
    };
    if *last == want && !tag.is_added() { return; }
    *last = want.clone();
    commands.entity(container).despawn_related::<Children>().with_children(|r| {
        for (k, l) in want {
            r.spawn((Node { align_items: AlignItems::Center, padding: UiRect::axes(Val::Px(12.0), Val::Px(7.0)), border_radius: round(), ..row(9.0) }, BackgroundColor(SHADE))).with_children(|c| {
                c.spawn((Node { min_width: Val::Px(26.0), padding: UiRect::axes(Val::Px(7.0), Val::Px(3.0)), justify_content: JustifyContent::Center, border: UiRect::bottom(Val::Px(2.0)), border_radius: round(), ..default() }, BackgroundColor(INK), BorderColor::all(crate::ui::style::INK_DIM)))
                    .with_child((Text::new(k), text(13.0, Color::BLACK)));
                c.spawn((Text::new(l), text(16.0, INK)));
            });
        }
    });
}

fn toasts(mut commands: Commands, ui: Res<PlayUi>, mut root: Query<(Entity, Ref<Toasts>, &mut Node)>, mut last: Local<(bool, Vec<String>)>) {
    let Ok((container, tag, mut node)) = root.single_mut() else { return };
    let covered = ui.covered();
    let shown: Vec<String> = ui.toasts[ui.toasts.len().saturating_sub(if covered { 1 } else { TOASTS })..].iter().map(|t| t.0.clone()).collect();
    if last.0 == covered && last.1 == shown && !tag.is_added() { return; }
    if last.0 != covered {
        *node = if covered { Node { width: Val::Percent(100.0), align_items: AlignItems::Center, ..place(Some(0.0), None, None, Some(EDGE), column(4.0)) } } else { place(Some(EDGE), None, Some(TOAST_TOP), None, column(4.0)) };
    }
    *last = (covered, shown.clone());
    commands.entity(container).despawn_related::<Children>().with_children(|r| {
        for msg in shown {
            r.spawn((Node { max_width: Val::Px(360.0), padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)), border: UiRect::left(Val::Px(2.0)), ..default() }, BackgroundColor(SHADE), BorderColor::all(AMBER)))
                .with_child((Text::new(msg), text(SMALL_SIZE, INK)));
        }
    });
}
