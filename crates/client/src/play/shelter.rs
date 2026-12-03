#![allow(deprecated)]

use bevy::prelude::*;
use mechanics::game::Game;
use mechanics::ops::{templates, Phase, Role};
use mechanics::profile::Domain;
use mechanics::tuning::tuning;
use mechanics::{Command, EntityId};
use sim::map::Vec2 as MapVec2;

use crate::devlevel::DevWorld;
use crate::ui::style::{text, INK, INK_DIM};
use crate::ui::widgets::*;
use crate::Settings;

use super::{can_load, dist, Overlay, PlayUi, Press};

const MENU_W: f32 = 860.0;
const MENU_H: f32 = 620.0;
pub(super) const PAGE_ROWS: usize = 9;

pub(super) struct Row {
    pub title: String,
    pub detail: String,
    pub options: Vec<(String, Command)>,
    pub risky: bool,
}

impl Row {
    pub(super) fn key(&self) -> String {
        format!("{}|{:?}", self.title, self.options.first().map(|o| std::mem::discriminant(&o.1)))
    }

    fn note(title: impl Into<String>, detail: impl Into<String>) -> Row {
        Row { title: title.into(), detail: detail.into(), options: Vec::new(), risky: false }
    }
}

fn many(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn bearing(from: MapVec2, to: MapVec2) -> String {
    const POINTS: [&str; 8] = ["E", "NE", "N", "NW", "W", "SW", "S", "SE"];
    let turn = (to.y - from.y).atan2(to.x - from.x) / std::f32::consts::FRAC_PI_4;
    format!("{:.0} m {}", dist(from, to), POINTS[(turn.round() as i32).rem_euclid(8) as usize])
}

pub(super) fn tabs(game: &Game) -> Vec<(&'static str, Vec<Row>)> {
    let p = game.play();
    let (m, sh) = (&p.modules, &p.world().shared);
    let wake = sh.species.active_hours();
    let put = |list: &mut Vec<Row>, title: String, detail: String, options: Vec<(String, Command)>| {
        let options: Vec<(String, Command)> = options.into_iter().filter(|o| p.check(&o.1).is_ok()).collect();
        if !options.is_empty() {
            list.push(Row { title, detail, options, risky: false });
        }
    };
    let one = |cmd: Command| vec![(String::new(), cmd)];
    let squad = m.squads.my_squad().filter(|s| dist(s.hq, game.me()) <= tuning().nav.den_mouth_m);
    let mut shelter = Vec::new();
    if let Some(s) = squad {
        shelter.push(Row::note(s.name.clone(), format!("{:.1} kg food, {:.1} kg bedding", s.food_kg, s.materials_kg)));
    }
    shelter.push(if game.is_active() {
        Row::note("Sleep", format!("After {:02}:00", wake.end_hour()))
    } else {
        Row { options: one(Command::SkipToActive), ..Row::note(format!("Sleep until {:02}:00", wake.start_hour()), "") }
    });
    let Some(s) = squad else { return vec![("Shelter", shelter)] };
    if let Some(label) = mechanics::actions::can_interact(p) {
        shelter.push(Row { options: one(Command::Interact), ..Row::note(if label == "Eat" { "Eat: stash" } else { &label }, "") });
    }
    put(&mut shelter, "Hand in".into(), m.squads.me.cargo.map_or_else(String::new, |(c, kg)| format!("{kg:.1} kg {}", c.word())), one(Command::Deposit));
    let name = |id: EntityId| if id == sh.player { "You".to_string() } else { m.crew.animal(id).map_or("?".into(), |a| a.name.clone()) };
    let far = |v: MapVec2| bearing(s.hq, v);
    let crew_of = |t: &mechanics::ops::Template| t.slots.iter().map(|(r, n)| many(*n as usize, r.word())).collect::<Vec<_>>().join(", ");
    let open = || m.squads.tasks.iter().filter(|t| t.squad == s.id && t.who.is_none());

    let (mut tasks, mut ops, mut crew, mut rivals) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    if let Some(t) = m.squads.my_task() {
        tasks.push(Row::note(format!("Yours: {}", game.task_text(t)), far(t.place)));
        put(&mut tasks, "Drop it".into(), String::new(), one(Command::DropTask));
    }
    for t in open() {
        put(&mut tasks, game.task_text(t), far(t.place), one(Command::TakeTask { id: t.id }));
    }
    for op in m.ops.ops.iter().filter(|o| o.squad == s.id && !o.phase.is_over()) {
        let t = op.template();
        put(&mut ops, format!("Join: {}", t.name), crew_of(t), one(Command::JoinOp { id: op.id }));
        put(&mut ops, format!("Lead: {}", t.name), crew_of(t), one(Command::LeadOp { id: op.id }));
        if op.leader == sh.player && op.phase == Phase::Planned {
            let open_slots: Vec<String> = t.slots.iter().map(|(r, _)| (op.open_slots(*r) as usize, r.word())).filter(|o| o.0 > 0).map(|(n, w)| many(n, w)).collect();
            ops.push(Row::note(t.name.clone(), if open_slots.is_empty() { "Ready".to_string() } else { format!("Needs {}", open_slots.join(", ")) }));
            for id in s.members.iter().copied().chain(op.partner.and_then(|x| m.squads.squad(x)).into_iter().flat_map(|x| x.members.iter().copied())) {
                let now = op.parts.iter().find(|x| x.who == id).map_or("no role", |x| x.role.word());
                let roles = Role::ALL.iter().copied().map(Some).chain([None]).map(|r| (r.map_or("no role", Role::word).to_string(), Command::AssignRole { who: id, role: r })).filter(|o| o.0 != now).collect();
                let before = ops.len();
                put(&mut ops, name(id), now.into(), roles);
                if ops.len() == before {
                    let open = t.slots.iter().find(|(r, _)| op.open_slots(*r) > 0).map(|s| s.0);
                    let why = p.check(&Command::AssignRole { who: id, role: open }).err().map_or_else(|| now.to_string(), |e| e.to_string());
                    ops.push(Row::note(name(id), why));
                }
            }
            match p.check(&Command::StartOp) {
                Ok(()) => put(&mut ops, format!("Start: {}", t.name), String::new(), one(Command::StartOp)),
                Err(e) => ops.push(Row::note(format!("Start: {}", t.name), e.to_string())),
            }
            put(&mut ops, "Invite".into(), String::new(), m.squads.squads.iter().filter(|o| o.id != s.id && op.partner != Some(o.id) && m.squads.known.contains(&o.id)).map(|o| (o.name.clone(), Command::Invite { squad: o.id })).collect());
        }
        put(&mut ops, format!("Call off: {}", t.name), String::new(), one(Command::CancelOp { id: op.id }));
    }
    crew.push(Row::note("You", format!("{}, cred {:.0} of 100", m.squads.rank(sh, &m.crew, sh.player).word(), m.squads.me.cred)));
    for id in s.members.iter().copied().filter(|w| *w != sh.player) {
        let leads: Vec<&str> = s.leads.iter().filter(|l| l.1 == id).map(|l| l.0.word()).collect();
        let duty = s.duty.get(&id).map(|d| d.word()).filter(|d| !leads.contains(d));
        let lead = (!leads.is_empty()).then(|| format!("leads {}", leads.join(" and ")));
        let about = [(s.leader == id).then(|| "squad leader".to_string()), lead, duty.map(|d| format!("works on {d}"))].into_iter().flatten().collect::<Vec<_>>().join(", ");
        let moves = s.leads.iter().filter(|(d, _)| s.duty.get(&id) != Some(d)).map(|(d, _)| (d.word().to_string(), Command::Allocate { who: id, domain: *d })).collect();
        put(&mut crew, format!("Move {}", name(id)), about.clone(), moves);
        let up = s.leads.iter().filter(|l| l.1 != id).map(|(d, _)| (d.word().to_string(), Command::Appoint { domain: *d, who: id })).collect();
        put(&mut crew, format!("Promote {}", name(id)), about.clone(), up);
        if s.leader != sh.player {
            crew.push(Row::note(name(id), about));
        }
    }
    put(&mut crew, "Lead".into(), "Take over an initiative".into(), Domain::ALL.iter().map(|d| (d.name().to_string(), Command::LeadInitiative { domain: *d })).collect());
    for d in Domain::ALL.iter().copied() {
        let now = s.quota[d as usize];
        put(&mut crew, format!("{} tasks", d.name()), format!("Now {now} open at once"), (1..5).map(|k| (now + k) % 5).map(|n| (n.to_string(), Command::Quota { domain: d, n })).collect());
        if !s.runs(sh.player, d) || !s.leads.iter().any(|(x, _)| *x == d) {
            continue;
        }
        let mut options = m.squads.options(p.map(), &m.survival, &p.world().modules.humans, &m.sabotage, &m.crew, sh, s.id as usize, d);
        options.sort_by(|a, b| dist(a.1, s.hq).total_cmp(&dist(b.1, s.hq)));
        let posts = options.into_iter().take(6).map(|(kind, at)| (format!("{}, {}", game.kind_text(kind), far(at)), Command::PostTask { domain: d, x_dm: (at.x * 10.0) as i32, y_dm: (at.y * 10.0) as i32 })).collect();
        put(&mut tasks, format!("Post {} task", d.word()), String::new(), posts);
        for t in open().filter(|t| t.kind.domain() == d) {
            let hands = s.members.iter().map(|w| (name(*w), Command::AssignTask { id: t.id, who: *w })).collect();
            put(&mut tasks, format!("Assign: {}", game.task_text(t)), far(t.place), hands);
            put(&mut tasks, format!("Cancel: {}", game.task_text(t)), far(t.place), one(Command::CancelTask { id: t.id }));
        }
        for (ti, t) in templates().iter().enumerate().filter(|(_, t)| t.domain == d) {
            let target = t.target.nearest(p.map(), &p.world().modules.humans, s.hq, tuning().squad.range_m);
            let held = m.squads.holds.iter().filter(|(_, h)| h.0 != s.id).filter_map(|(loc, _)| m.squads.loc_pos(&m.survival, *loc)).min_by(|a, b| dist(*a, s.hq).total_cmp(&dist(*b, s.hq)));
            if let Some(at) = if d == Domain::Territory { held } else { target } {
                let cmd = Command::PostOp { template: ti as u8, x_dm: (at.x * 10.0) as i32, y_dm: (at.y * 10.0) as i32 };
                put(&mut ops, format!("Plan: {}", t.name), format!("{}, {}", far(at), crew_of(t)), one(cmd));
            }
        }
    }
    for (title, cmd) in [("Give up your initiative", Command::Relinquish), ("Take over the squad", Command::LeadSquad), ("Leave the squad", Command::Leave)] {
        put(&mut crew, title.into(), String::new(), one(cmd));
    }
    for r in crew.iter_mut().chain(&mut ops) {
        r.risky = r.options.iter().any(|o| matches!(o.1, Command::Relinquish | Command::LeadSquad | Command::Leave | Command::CancelOp { .. }));
    }
    for o in m.squads.squads.iter().filter(|o| o.id != s.id && o.is_live() && m.squads.known.contains(&o.id)) {
        let tie = if m.squads.allied(s.id, o.id) { "Ally" } else if m.squads.hostile(Some(s.id), Some(o.id)) { "Hostile" } else { "Neutral" };
        rivals.push(Row::note(o.name.clone(), format!("{tie}, {}", far(o.hq))));
    }
    for (list, empty, how) in [(&mut tasks, "No open tasks", ""), (&mut ops, "No operations", "Lead an initiative to plan one"), (&mut rivals, "No squads found", "Explore to find them")] {
        if list.is_empty() {
            list.push(Row::note(empty, how));
        }
    }
    vec![("Shelter", shelter), ("Tasks", tasks), ("Operations", ops), ("Squad", crew), ("Rivals", rivals)]
}

pub(super) fn row_index(ui: &PlayUi, slot: usize) -> Option<usize> {
    let tab = ui.tab.min(ui.tabs.len().saturating_sub(1));
    let rows = &ui.tabs.get(tab)?.1;
    let pages = rows.len().div_ceil(PAGE_ROWS).max(1);
    let page = ui.page.min(pages - 1);
    let idx = page * PAGE_ROWS + slot;
    (idx < rows.len()).then_some(idx)
}

pub(super) fn choose(w: &mut DevWorld, ui: &mut PlayUi, slot: usize, now: f32) -> bool {
    let Some(i) = row_index(ui, slot) else { return false };
    let tab = ui.tab.min(ui.tabs.len().saturating_sub(1));
    let Some(r) = ui.tabs.get(tab).and_then(|t| t.1.get(i)) else { return false };
    let Some(cmd) = r.options.get(ui.picks.get(&r.key()).copied().unwrap_or(0) % r.options.len().max(1)).map(|(_, c)| *c) else { return false };
    ui.dirty = true;
    if r.risky && ui.sure != Some(cmd) {
        ui.sure = Some(cmd);
        return false;
    }
    ui.sure = None;
    ui.picks.clear();
    super::actions::act_cmd(w, ui, cmd, now);
    if let Err(e) = w.game.tick() {
        ui.say(e, now);
    }
    ui.tabs = tabs(&w.game);
    true
}

#[derive(Component)]
pub(super) struct OverlayRoot;

fn spawn_pause(root: &mut Kids, game: Option<&Game>, dead: bool) {
    if let Some(g) = game.filter(|_| dead) {
        let how = g.play().modules.survival.ended.as_ref().map_or_else(String::new, |e| format!("You {}", e.cause.note()));
        root.spawn((Text::new(how), text(34.0, INK)));
    }
    root.spawn(Node { width: Val::Px(260.0), ..column(10.0) }).with_children(|c| {
        if !dead {
            button(c, "Resume", Press::Resume, true, true, 0.0);
            button(c, "Settings", Press::Settings, false, true, 0.0);
            if game.is_some() {
                button(c, "Save", Press::Save, false, true, 0.0);
            }
        }
        if let Some(g) = game {
            let loads = can_load(g);
            button(c, "Load", Press::Load, dead && loads, loads, 0.0);
        }
        let save = game.is_some() && !dead;
        button(c, if save { "Save, main menu" } else { "Main menu" }, Press::MainMenu, false, true, 0.0);
        button(c, if save { "Save, quit" } else { "Quit" }, Press::Quit, false, true, 0.0);
    });
}

fn spawn_shelter(root: &mut Kids, ui: &PlayUi) {
    if ui.tabs.is_empty() { return; }
    let tab = ui.tab.min(ui.tabs.len() - 1);
    let rows = &ui.tabs[tab].1;
    let pages = rows.len().div_ceil(PAGE_ROWS).max(1);
    let page = ui.page.min(pages - 1);
    root.spawn(window(MENU_W, MENU_H)).with_children(|w| {
        w.spawn(row(8.0)).with_children(|t| {
            for (i, (label, _)) in ui.tabs.iter().enumerate() { choice(t, Val::Px(130.0), Press::Tab(i), i == tab, true, label, None); }
        });
        w.spawn(Node { flex_grow: 1.0, ..column(5.0) }).with_children(|c| {
            for (slot, r) in rows.iter().skip(page * PAGE_ROWS).take(PAGE_ROWS).enumerate() {
                c.spawn(Node { align_items: AlignItems::Stretch, ..row(6.0) }).with_children(|line| {
                    let (pick, sure) = if r.options.is_empty() { ("", false) } else {
                        let at = ui.picks.get(&r.key()).copied().unwrap_or(0) % r.options.len();
                        (r.options[at].0.as_str(), ui.sure == Some(r.options[at].1))
                    };
                    let (title, detail) = (clip(&r.title, 84), clip(if sure { "Press again to confirm" } else { &r.detail }, 100));
                    line.spawn(Node { flex_grow: 1.0, flex_basis: Val::Px(0.0), ..default() }).with_children(|b| {
                        if !r.options.is_empty() && pick.is_empty() {
                            choice(b, Val::Percent(100.0), Press::Row(slot), sure, true, &title, Some(&detail));
                        } else {
                            b.spawn(Node { padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)), ..column(1.0) }).with_children(|n| {
                                n.spawn((Text::new(&title), text(15.0, INK)));
                                if !detail.is_empty() { n.spawn((Text::new(&detail), text(13.0, INK_DIM))); }
                            });
                        }
                    });
                    if !pick.is_empty() {
                        if r.options.len() > 1 { button(line, "<", Press::Turn(slot, -1), false, true, 0.0); }
                        line.spawn(Node { width: Val::Px(240.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() }).with_child((Text::new(clip(pick, 50)), text(13.0, AMBER)));
                        if r.options.len() > 1 { button(line, ">", Press::Turn(slot, 1), false, true, 0.0); }
                        button(line, "Apply", Press::Row(slot), false, true, 0.0);
                    }
                });
            }
        });
        w.spawn(Node { justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center, ..row(8.0) }).with_children(|r| {
            if pages > 1 {
                r.spawn(Node { align_items: AlignItems::Center, ..row(8.0) }).with_children(|p| {
                    button(p, "<", Press::Page(-1), false, page > 0, 0.0);
                    p.spawn((Text::new(format!("{} / {pages}", page + 1)), text(14.0, INK_DIM)));
                    button(p, ">", Press::Page(1), false, page + 1 < pages, 0.0);
                });
            }
            button(r, "Close", Press::Resume, true, true, 0.0);
        });
    });
}

pub(super) fn sync_overlay(mut commands: Commands, w: Option<Res<DevWorld>>, args: Res<Settings>, mut ui: ResMut<PlayUi>, roots: Query<Entity, With<OverlayRoot>>) {
    if !ui.dirty { return; }
    ui.dirty = false;
    for e in &roots { commands.entity(e).despawn(); }
    if !ui.covered() { ui.tabs.clear(); return; }
    let game = w.as_deref().filter(|_| args.game).map(|w| &w.game);
    if ui.overlay == Overlay::Shelter && ui.tabs.is_empty() {
        if let Some(g) = game {
            ui.tabs = tabs(g);
        }
    }
    commands.spawn((OverlayRoot, cover(), GlobalZIndex(40), BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)), bevy::ui::FocusPolicy::Block)).with_children(|root| match ui.overlay {
        Overlay::Shelter => spawn_shelter(root, &ui),
        Overlay::Pause => spawn_pause(root, game, false),
        Overlay::Dead => spawn_pause(root, game, true),
        Overlay::None => {}
    });
}
