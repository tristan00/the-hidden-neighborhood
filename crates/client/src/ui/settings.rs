#![allow(deprecated)]

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::style::*;
use super::widgets::*;
use crate::prefs::{Act, Binds, Prefs, ACTS};

const WIDE: f32 = 860.0;
const TALL: f32 = 746.0;
const TRACK: f32 = 240.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Page { #[default] Keys, Camera, Display }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Range { Sensitivity, Fov, Ui }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flag { InvertY, Follow, Fullscreen, Vsync, ToggleRun, ToggleSneak }

impl Range {
    fn bounds(self) -> (f32, f32, f32) {
        match self { Range::Sensitivity => (0.2, 3.0, 0.05), Range::Fov => (45.0, 90.0, 1.0), Range::Ui => (0.7, 1.5, 0.05) }
    }
    fn val(self, p: &Prefs) -> f32 {
        match self { Range::Sensitivity => p.sensitivity, Range::Fov => p.fov, Range::Ui => p.ui }
    }
    fn val_mut(self, p: &mut Prefs) -> &mut f32 {
        match self { Range::Sensitivity => &mut p.sensitivity, Range::Fov => &mut p.fov, Range::Ui => &mut p.ui }
    }
    fn share(self, p: &Prefs) -> f32 { let (lo, hi, _) = self.bounds(); (self.val(p) - lo) / (hi - lo) }
    fn figure(self, p: &Prefs) -> String {
        match self { Range::Sensitivity => format!("{:.2}", p.sensitivity), Range::Fov => format!("{:.0}", p.fov), Range::Ui => format!("{:.0}%", p.ui * 100.0) }
    }
}

impl Flag {
    fn get(self, p: &Prefs) -> bool {
        match self { Flag::InvertY => p.invert_y, Flag::Follow => p.follow, Flag::Fullscreen => p.fullscreen, Flag::Vsync => p.vsync, Flag::ToggleRun => p.toggle_run, Flag::ToggleSneak => p.toggle_sneak }
    }
    fn of(self, p: &mut Prefs) -> &mut bool {
        match self { Flag::InvertY => &mut p.invert_y, Flag::Follow => &mut p.follow, Flag::Fullscreen => &mut p.fullscreen, Flag::Vsync => &mut p.vsync, Flag::ToggleRun => &mut p.toggle_run, Flag::ToggleSneak => &mut p.toggle_sneak }
    }
}

#[derive(Component, Clone, Debug)]
enum Press { Page(Page), Flip(Flag), Rebind(Act), Reset, Close }
#[derive(Component)]
pub(crate) struct SettingsRoot;
#[derive(Component)]
struct Slider(Range);
#[derive(Component)]
enum SliderPart { Fill(Range), Knob(Range), Value(Range) }

#[derive(Resource, Default)]
pub struct SettingsUi {
    pub open: bool,
    page: Page,
    waiting: Option<Act>,
    swapped: Option<Act>,
    armed: bool,
    refused: bool,
    deaf: bool,
    drag: Option<Range>,
    dirty: bool,
    slide_dirty: bool,
}

impl SettingsUi {
    pub fn show(&mut self) { *self = SettingsUi { open: true, dirty: true, ..default() }; }
    pub fn hide(&mut self) { (self.open, self.dirty) = (false, true); }
    pub fn page(&mut self, name: &str) {
        self.page = match name { "camera" => Page::Camera, "display" => Page::Display, _ => Page::Keys };
        self.dirty = true;
    }
}

pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(NavPlugin)
            .init_resource::<SettingsUi>()
            .add_systems(PostUpdate, (capture, clicks, slide, sync_ui, sync_sliders).chain().before(bevy::ui::UiSystems::Prepare));
    }
}

fn capture(mut binds: ParamSet<(Binds, ResMut<Prefs>)>, input: Res<ButtonInput<KeyCode>>, mut ui: ResMut<SettingsUi>, mut nav: ResMut<Nav>) {
    let Some(act) = ui.waiting.filter(|_| ui.open) else {
        if ui.open && input.just_pressed(KeyCode::Escape) { ui.hide(); }
        return;
    };
    let (fresh, any) = (binds.p0().fresh(), binds.p0().any_key());
    if !std::mem::replace(&mut ui.armed, true) { return; }
    nav.at = None;
    if input.just_pressed(KeyCode::Escape) {
        (ui.waiting, ui.dirty) = (None, true);
    } else if let Some(b) = fresh {
        ui.swapped = binds.p1().rebind(act, b);
        (ui.waiting, ui.refused, ui.dirty, ui.deaf) = (None, false, true, true);
    } else if any {
        (ui.refused, ui.dirty) = (true, true);
    }
}

fn clicks(q: Query<(&Interaction, &Btn, &Press), Changed<Interaction>>, mouse: Res<ButtonInput<MouseButton>>, mut ui: ResMut<SettingsUi>, mut prefs: ResMut<Prefs>) {
    if ui.deaf {
        ui.deaf = mouse.get_pressed().next().is_some();
        return;
    }
    if ui.waiting.is_some() { return; }
    for a in pressed(&q) {
        (ui.dirty, ui.swapped) = (true, None);
        match a {
            Press::Page(p) => ui.page = p,
            Press::Flip(f) => { let b = f.of(&mut prefs); *b = !*b; }
            Press::Rebind(a) => (ui.waiting, ui.armed, ui.refused) = (Some(a), false, false),
            Press::Reset => {
                let fresh = Prefs::default();
                match ui.page {
                    Page::Keys => (prefs.binds, prefs.toggle_run, prefs.toggle_sneak) = (fresh.binds, fresh.toggle_run, fresh.toggle_sneak),
                    Page::Camera => (prefs.sensitivity, prefs.invert_y, prefs.follow, prefs.fov) = (fresh.sensitivity, fresh.invert_y, fresh.follow, fresh.fov),
                    Page::Display => (prefs.fullscreen, prefs.vsync, prefs.ui) = (fresh.fullscreen, fresh.vsync, fresh.ui),
                }
            }
            Press::Close => ui.hide(),
        }
    }
}

fn slide(mouse: Res<ButtonInput<MouseButton>>, nav: Res<Nav>, q: Query<(Entity, &Slider, &RelativeCursorPosition)>, mut ui: ResMut<SettingsUi>, mut prefs: ResMut<Prefs>) {
    if !ui.open || !mouse.pressed(MouseButton::Left) { ui.drag = None; }
    if !ui.open { return; }
    for (e, Slider(r), at) in &q {
        if mouse.just_pressed(MouseButton::Left) && at.cursor_over { ui.drag = Some(*r); }
        let (lo, hi, step) = r.bounds();
        let v = r.val_mut(&mut prefs);
        let next = if nav.nudge != 0.0 && nav.focus == Some(e) {
            (*v + nav.nudge * step).clamp(lo, hi)
        } else if let Some(n) = at.normalized.filter(|_| ui.drag == Some(*r)) {
            ((lo + (hi - lo) * (n.x + 0.5).clamp(0.0, 1.0)) / step).round() * step
        } else {
            continue;
        };
        if next != *v {
            *v = next;
            ui.slide_dirty = true;
        }
    }
}

fn line(p: &mut Kids, label: &str, control: impl FnOnce(&mut Kids)) {
    p.spawn(Node { justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center, min_height: Val::Px(33.0), ..default() }).with_children(|r| {
        r.spawn((Text::new(label), text(16.0, INK)));
        control(r);
    });
}

fn slider(p: &mut Kids, prefs: &Prefs, label: &str, r: Range) {
    let share = r.share(prefs);
    line(p, label, |c| {
        c.spawn(Node { align_items: AlignItems::Center, ..row(14.0) }).with_children(|c| {
            c.spawn((Slider(r), Nudged, Btn { base: Color::NONE, hover: Color::NONE, live: true }, BackgroundColor(Color::NONE), RelativeCursorPosition::default(), Node { width: Val::Px(TRACK), height: Val::Px(22.0), align_items: AlignItems::Center, ..default() })).with_children(|t| {
                t.spawn((Node { width: Val::Percent(100.0), height: Val::Px(6.0), border_radius: round(), ..default() }, BackgroundColor(BTN_HOVER)))
                    .with_child((SliderPart::Fill(r), Node { width: Val::Percent(100.0 * share), height: Val::Percent(100.0), border_radius: round(), ..default() }, BackgroundColor(AMBER)));
                t.spawn((SliderPart::Knob(r), Node { position_type: PositionType::Absolute, left: Val::Px(TRACK * share - 8.0), width: Val::Px(16.0), height: Val::Px(16.0), border_radius: BorderRadius::MAX, ..default() }, BackgroundColor(INK)));
            });
            c.spawn(Node { width: Val::Px(52.0), justify_content: JustifyContent::FlexEnd, ..default() }).with_child((SliderPart::Value(r), Text::new(r.figure(prefs)), text(16.0, AMBER)));
        });
    });
}

fn switch(p: &mut Kids, prefs: &Prefs, label: &str, f: Flag) {
    let on = f.get(prefs);
    let (base, hover) = if on { (AMBER, AMBER_HOVER) } else { (BTN_HOVER, BTN_PICKED) };
    line(p, label, |c| {
        c.spawn((Press::Flip(f), Btn { base, hover, live: true }, Node { width: Val::Px(48.0), height: Val::Px(26.0), padding: UiRect::all(Val::Px(3.0)), justify_content: if on { JustifyContent::FlexEnd } else { JustifyContent::FlexStart }, border_radius: BorderRadius::MAX, ..default() }, BackgroundColor(base)))
            .with_child((Node { width: Val::Px(20.0), height: Val::Px(20.0), border_radius: BorderRadius::MAX, ..default() }, BackgroundColor(INK)));
    });
}

fn keys_page(p: &mut Kids, ui: &SettingsUi, prefs: &Prefs) {
    p.spawn(Node { justify_content: JustifyContent::SpaceBetween, ..row(36.0) }).with_children(|cols| {
        for groups in [&["Move", "Squad orders"][..], &["Act", "Interface"]] {
            cols.spawn(Node { flex_grow: 1.0, flex_basis: Val::Px(0.0), ..column(1.0) }).with_children(|c| {
                for g in groups {
                    c.spawn((Node { margin: UiRect::top(Val::Px(6.0)), ..default() }, Text::new(*g), text(13.0, AMBER)));
                    for (act, label, ..) in ACTS.iter().filter(|a| a.2 == *g) {
                        let listening = ui.waiting == Some(*act);
                        let base = if listening { AMBER } else if ui.swapped == Some(*act) { BTN_PICKED } else { BTN };
                        let caption = if listening { if ui.refused { "Not this key" } else { "Press a key" }.into() } else { prefs.bind(*act).label() };
                        line(c, label, |c| {
                            c.spawn((Press::Rebind(*act), Btn { base, hover: if listening { AMBER } else { BTN_HOVER }, live: true }, Node { width: Val::Px(124.0), padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)), justify_content: JustifyContent::Center, border_radius: round(), ..default() }, BackgroundColor(base)))
                                .with_child((Text::new(caption), text(14.0, if listening { Color::BLACK } else { INK })));
                        });
                    }
                }
            });
        }
    });
}

fn sync_ui(mut commands: Commands, mut ui: ResMut<SettingsUi>, prefs: Res<Prefs>, roots: Query<Entity, With<SettingsRoot>>) {
    if !ui.dirty && !(ui.open && prefs.is_changed() && !ui.slide_dirty && ui.drag.is_none()) { return; }
    ui.dirty = false;
    for e in &roots { commands.entity(e).despawn(); }
    if !ui.open { return; }
    commands.spawn((SettingsRoot, crate::screen::Persistent, cover(), GlobalZIndex(60), BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)), bevy::ui::FocusPolicy::Block)).with_children(|root| {
        root.spawn(window(WIDE, TALL)).with_children(|w| {
            w.spawn(row(8.0)).with_children(|tabs| {
                for (page, label) in [(Page::Keys, "Controls"), (Page::Camera, "Camera"), (Page::Display, "Display")] {
                    choice(tabs, Val::Px(130.0), Press::Page(page), ui.page == page, true, label, None);
                }
            });
            w.spawn(Node { flex_grow: 1.0, ..column(4.0) }).with_children(|b| match ui.page {
                Page::Keys => { keys_page(b, &ui, &prefs); switch(b, &prefs, "Toggle run", Flag::ToggleRun); switch(b, &prefs, "Toggle sneak", Flag::ToggleSneak); }
                Page::Camera => { slider(b, &prefs, "Mouse sensitivity", Range::Sensitivity); switch(b, &prefs, "Invert vertical", Flag::InvertY); switch(b, &prefs, "Turn with the animal", Flag::Follow); slider(b, &prefs, "Field of view", Range::Fov); }
                Page::Display => { switch(b, &prefs, "Fullscreen", Flag::Fullscreen); switch(b, &prefs, "V-sync", Flag::Vsync); slider(b, &prefs, "Interface size", Range::Ui); }
            });
            w.spawn(Node { justify_content: JustifyContent::SpaceBetween, ..row(8.0) }).with_children(|r| {
                button(r, "Defaults", Press::Reset, false, true, 0.0);
                button(r, "Done", Press::Close, true, true, 0.0);
            });
        });
    });
}

fn sync_sliders(mut ui: ResMut<SettingsUi>, prefs: Res<Prefs>, mut parts: Query<(&SliderPart, &mut Node, Option<&mut Text>)>) {
    if !ui.slide_dirty { return; }
    ui.slide_dirty = false;
    for (part, mut n, txt) in &mut parts {
        match *part {
            SliderPart::Fill(r) => n.width = Val::Percent(100.0 * r.share(&prefs)),
            SliderPart::Knob(r) => n.left = Val::Px(TRACK * r.share(&prefs) - 8.0),
            SliderPart::Value(r) => if let Some(mut t) = txt { t.0 = r.figure(&prefs); },
        }
    }
}
