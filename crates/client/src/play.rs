use std::process::ExitCode;
use std::sync::mpsc::Receiver;
use std::sync::Mutex;

use bevy::app::AppExit;
use bevy::prelude::*;
use mechanics::api::Request;
use mechanics::calls::CallKind;
use mechanics::combat::{CombatEvent, REACH_M};
use mechanics::game::{Game, GameSpec};
use mechanics::indoors::IndoorEvent;
use mechanics::ops::{templates, OpEvent, Phase, Role};
use mechanics::profile::Domain;
use mechanics::squad::{SquadEvent, RANGE_M};
use mechanics::{Command, EntityId, EventKind, Play};
use sim::map::Vec2 as MapVec2;

use crate::devlevel::DevWorld;
use crate::drive::Driver;
use crate::ui::style::{text, INK, PANEL_BG, SMALL_SIZE, TEXT_SIZE, WARN};
use crate::Settings;

const TOAST_SECS: f32 = 7.0;
const MENU_ROWS: usize = 22;
const ORDER_KEYS: [(KeyCode, &str); 5] = [(KeyCode::Digit1, "follow"), (KeyCode::Digit2, "stay"), (KeyCode::Digit3, "attack"), (KeyCode::Digit4, "decoy"), (KeyCode::Digit5, "escape")];
const HELP: &str = "F use or join   R carry   Tab squad   T sleep through the day   hold H to let time pass   B bite   N claw   G feed   Y recruit   1-5 orders   F5 save   F9 load";

#[derive(Component, Clone, Copy, PartialEq)]
enum Hud {
    Objective,
    Status,
    Prompt,
    Toast,
    Menu,
}

#[derive(Resource, Default)]
struct PlayUi {
    menu: bool,
    row: usize,
    seen: usize,
    toasts: Vec<(String, f32)>,
}

#[derive(Resource)]
struct ApiPort(Mutex<Receiver<Request>>);

pub fn run(mut settings: Settings) -> ExitCode {
    let (place, size) = match (&settings.place, settings.bbox) {
        (Some(p), _) => (p.clone(), area_describer::DEFAULT_SIZE_M),
        (None, Some(b)) => {
            let (lat, lon, h, _) = area_describer::bbox_square(b);
            (place::PlaceSpec::LatLon { lat, lon }, h)
        }
        (None, None) => (place::PlaceSpec::Preset(settings.map.clone()), area_describer::DEFAULT_SIZE_M),
    };
    let spec = GameSpec { place, size_m: if settings.size_given { settings.size as f64 } else { size }, seed: settings.seed, species: settings.species, residents: settings.residents_cap };
    let game = match settings.load.as_deref().map_or_else(|| Game::start(spec), Game::load) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("urban_life: new game: {e}");
            return ExitCode::FAILURE;
        }
    };
    let sh = &game.play().world().shared;
    let (map, player, at) = (game.play().map().clone(), Driver(sh.movers.drivers[&sh.player].clone()), game.me());
    settings.at = Some((at.x, at.y));
    println!("game: {} at {:.0},{:.0} on a {:.0} m map; {} squads", settings.species.name(), at.x, at.y, map.width, game.play().modules.squads.squads.len());
    let api = match settings.api_port.map(|port| mechanics::api::listen(port).map(|rx| (port, rx))).transpose() {
        Ok(api) => api,
        Err(e) => {
            eprintln!("urban_life: --api: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut world = DevWorld::new(game, None, None, None);
    world.playing = true;
    let mut app = App::new();
    app.add_plugins(crate::screen::plugins("Urban Life", &settings));
    crate::sandbox::configure(&mut app, map, settings);
    app.insert_resource(crate::sandbox::PresetDriver(Some(player))).insert_resource(world).add_plugins((crate::devlevel::view::LiveViewPlugin, PlayPlugin));
    if let Some((port, rx)) = api {
        println!("game: api listening on 127.0.0.1:{port}");
        app.insert_resource(ApiPort(Mutex::new(rx)));
    }
    match app.run() {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(_) => ExitCode::FAILURE,
    }
}

struct PlayPlugin;

impl Plugin for PlayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PlayUi>()
            .add_systems(Startup, spawn_hud.after(crate::sandbox::spawn_world))
            .add_systems(Update, ((serve_api, keys).chain().before(crate::sandbox::drive_player), (toasts, draw).chain().after(crate::sandbox::drive_player)));
    }
}

fn spawn_hud(mut commands: Commands, mut sandbox_hud: Query<&mut Visibility, With<crate::sandbox::HudPanel>>) {
    for mut v in &mut sandbox_hud {
        *v = Visibility::Hidden;
    }
    let at = |left: Val, top: Val, bottom: Val| Node { position_type: PositionType::Absolute, left, top, bottom, padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)), max_width: Val::Px(1080.0), ..default() };
    let px = Val::Px;
    commands.spawn((Hud::Objective, at(px(10.0), px(10.0), Val::Auto), BackgroundColor(PANEL_BG), Text::new(""), text(TEXT_SIZE, INK)));
    commands.spawn((Hud::Status, at(px(10.0), px(92.0), Val::Auto), BackgroundColor(PANEL_BG), Text::new(""), text(SMALL_SIZE, INK)));
    commands.spawn((Hud::Prompt, at(px(10.0), Val::Auto, px(10.0)), BackgroundColor(PANEL_BG), Text::new(""), text(SMALL_SIZE, INK)));
    commands.spawn((Hud::Toast, at(Val::Percent(34.0), px(10.0), Val::Auto), Text::new(""), text(TEXT_SIZE, WARN)));
    commands.spawn((Hud::Menu, at(Val::Percent(18.0), Val::Percent(17.0), Val::Auto), BackgroundColor(PANEL_BG), Visibility::Hidden, Text::new(""), text(SMALL_SIZE + 1.0, INK)));
}

fn dist(a: MapVec2, b: MapVec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn allowed(p: &Play, words: &str) -> bool {
    Command::parse(&words.split_whitespace().collect::<Vec<_>>()).is_some_and(|c| p.check(&c).is_ok())
}

fn nearest_animal(game: &Game, within: f32, pick: impl Fn(&mechanics::crew::CrewAnimal) -> bool) -> Option<EntityId> {
    let (p, me) = (game.play(), game.me());
    let near = p.modules.crew.animals.iter().filter(|a| pick(a)).filter_map(|a| p.world().shared.bodies.get(&a.id).map(|b| (a.id, dist(b.pos, me))));
    near.filter(|(_, d)| *d <= within).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
}

fn interact(game: &Game) -> Option<(&'static str, String)> {
    let p = game.play();
    let m = &p.modules;
    let here = m.squads.squad_at(game.me());
    [("join", "join"), ("deposit", "hand in what you carry"), ("gift", "give your food as a gift")]
        .into_iter()
        .find(|(w, _)| allowed(p, w))
        .map(|(w, label)| match here.filter(|_| w == "join") {
            Some(s) => {
                let hours = sim::species::species_db().species[s.species].active;
                (w, format!("join the {} (awake {}:00 to {}:00)", s.name, hours.start_hour(), hours.end_hour()))
            }
            None => (w, label.to_string()),
        })
        .or_else(|| {
            let eat = m.survival.hunger >= p.rules().tuning.sources.full_below && (m.squads.at_own_hq(&p.world().shared) || m.squads.me.cargo.is_some());
            (m.survival.preview_use(p.map(), p.rules(), game.me()).is_ok() || eat).then(|| ("use", "eat or drink".to_string()))
        })
}

fn rows(game: &Game) -> Vec<(String, Option<String>)> {
    let p = game.play();
    let (m, sh) = (&p.modules, &p.world().shared);
    let me = game.me();
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    let Some(s) = m.squads.my_squad() else {
        out.push(("You belong to no squad. Shelters with animals around them are headquarters: press F there to join.".into(), None));
        return out;
    };
    let name = |id: EntityId| if id == sh.player { "you".to_string() } else { m.crew.animal(id).map_or("?".into(), |a| a.name.clone()) };
    let dm = |v: MapVec2| format!("{} {}", (v.x * 10.0) as i32, (v.y * 10.0) as i32);
    out.push((format!("{}  -  led by {}  -  stash {:.1} kg food, {:.1} kg bedding  -  headquarters {:.0} m away", s.name, name(s.leader), s.food_kg, s.materials_kg, dist(s.hq, me)), None));
    out.push((format!("You: {}, cred {:.0}", m.squads.rank(sh, &m.crew, sh.player).word(), m.squads.me.cred), None));
    for (d, lead) in &s.leads {
        let hands: Vec<String> = s.duty.iter().filter(|(_, x)| *x == d).map(|(w, _)| name(*w)).collect();
        out.push((format!("  {} - led by {} - keeps {} tasks open - {}", d.name(), name(*lead), s.quota[*d as usize], hands.join(", ")), None));
    }
    if !m.squads.at_own_hq(sh) {
        out.push(("Tasks, operations and hand-ins are dealt with at headquarters. Open now:".into(), None));
        out.extend(m.squads.tasks.iter().filter(|t| t.squad == s.id && t.who.is_none()).map(|t| (format!("  {}", game.task_text(t)), None)));
        out.extend(m.ops.ops.iter().filter(|o| o.squad == s.id && o.phase == Phase::Planned).map(|o| (format!("  Operation: {} - {}", o.template().name, o.template().blurb), None)));
    }
    let mut row = |label: String, words: String| {
        if allowed(p, &words) {
            out.push((label, Some(words)));
        }
    };
    if let Some(t) = m.squads.my_task() {
        row(format!("Your task: {} ({:.0} m)  -  drop it", game.task_text(t), dist(t.place, me)), "drop".into());
    }
    row("Hand in what you carry".into(), "deposit".into());
    for t in m.squads.tasks.iter().filter(|t| t.squad == s.id && t.who.is_none()) {
        row(format!("Take task: {} ({:.0} m from here)", game.task_text(t), dist(t.place, me)), format!("task {}", t.id));
    }
    for op in m.ops.ops.iter().filter(|o| o.squad == s.id && !o.phase.is_over()) {
        let t = op.template();
        row(format!("Join operation: {} - {}", t.name, t.blurb), format!("join_op {}", op.id));
        row(format!("Lead operation: {}", t.name), format!("lead_op {}", op.id));
        if op.leader != sh.player {
            continue;
        }
        if op.phase == Phase::Planned {
            for id in s.members.iter().copied().chain(op.partner.and_then(|x| m.squads.squad(x)).into_iter().flat_map(|x| x.members.iter().copied())) {
                let now = op.parts.iter().find(|x| x.who == id).map(|x| x.role);
                let order: Vec<Option<Role>> = Role::ALL.iter().copied().map(Some).chain(std::iter::once(None)).collect();
                let from = order.iter().position(|r| *r == now).unwrap_or(order.len() - 1);
                let next = (1..=order.len()).map(|k| order[(from + k) % order.len()]).find(|r| *r != now && p.check(&Command::AssignRole { who: id, role: *r }).is_ok());
                if let Some(next) = next {
                    row(format!("  {}: {} -> {}", name(id), now.map_or("no role", Role::word), next.map_or("no role", Role::word)), Command::AssignRole { who: id, role: next }.words());
                }
            }
            row(format!("  Start {}", t.name), "start_op".into());
            for ally in m.squads.squads.iter().filter(|o| o.id != s.id && op.partner != Some(o.id)) {
                row(format!("  Invite the {} to join in", ally.name), format!("invite {}", ally.id));
            }
        }
        row(format!("  Call off {}", t.name), format!("cancel_op {}", op.id));
    }
    for d in Domain::ALL.iter().copied() {
        row(format!("Take over the {} initiative", d.name()), format!("lead_initiative {}", d.word()));
        if !s.runs(sh.player, d) || !s.leads.iter().any(|(x, _)| *x == d) {
            continue;
        }
        let mut options = m.squads.options(p.map(), &m.survival, &p.world().modules.humans, &m.sabotage, &m.crew, sh, s.id as usize, d);
        options.sort_by(|a, b| dist(a.1, s.hq).total_cmp(&dist(b.1, s.hq)));
        for (kind, at) in options.into_iter().take(3) {
            row(format!("Post {} task: {} ({:.0} m out)", d.word(), game.kind_text(kind), dist(at, s.hq)), format!("post {} {}", d.word(), dm(at)));
        }
        for t in m.squads.tasks.iter().filter(|t| t.squad == s.id && t.who.is_none() && t.kind.domain() == d) {
            if let Some(hand) = s.members.iter().find(|w| p.check(&Command::AssignTask { id: t.id, who: **w }).is_ok()) {
                row(format!("Give {} the task: {}", name(*hand), game.task_text(t)), format!("assign {} {}", t.id, hand.0));
            }
            row(format!("Cancel task: {}", game.task_text(t)), format!("cancel {}", t.id));
        }
        for (ti, t) in templates().iter().enumerate().filter(|(_, t)| t.domain == d) {
            let target = t.target.nearest(p.map(), &p.world().modules.humans, s.hq, RANGE_M);
            let held = m.squads.holds.iter().filter(|(_, h)| h.0 != s.id).filter_map(|(loc, _)| m.squads.loc_pos(&m.survival, *loc)).min_by(|a, b| dist(*a, s.hq).total_cmp(&dist(*b, s.hq)));
            if let Some(at) = if d == Domain::Territory { held } else { target } {
                let words = Command::PostOp { template: ti as u8, x_dm: (at.x * 10.0) as i32, y_dm: (at.y * 10.0) as i32 }.words();
                row(format!("Plan operation: {} ({:.0} m out) - {}", t.name, dist(at, s.hq), t.blurb), words);
            }
        }
    }
    row("Give up your initiative".into(), "relinquish".into());
    row("Take over the squad".into(), "lead_squad".into());
    if s.leader == sh.player {
        for d in Domain::ALL.iter().copied() {
            let n = s.quota[d as usize];
            row(format!("{}: keep {} tasks open instead of {n}", d.name(), (n + 1) % 5), format!("quota {} {}", d.word(), (n + 1) % 5));
        }
        let active: Vec<Domain> = s.leads.iter().map(|(d, _)| *d).collect();
        for id in s.members.iter().copied().filter(|w| *w != sh.player) {
            let now = s.duty.get(&id).and_then(|d| active.iter().position(|x| x == d));
            if let Some(next) = active.get(now.map_or(0, |i| (i + 1) % active.len())) {
                row(format!("Move {} to {}", name(id), next.name()), format!("allocate {} {}", id.0, next.word()));
                row(format!("Make {} the leader of {}", name(id), next.name()), format!("appoint {} {}", next.word(), id.0));
            }
        }
        for o in m.squads.squads.iter().filter(|o| o.id != s.id && o.is_live()) {
            let tie = if m.squads.allied(s.id, o.id) { "ally" } else if m.squads.hostile(Some(s.id), Some(o.id)) { "hostile" } else { "neutral" };
            out.push((format!("  {}: relations {:+.2} ({tie}), strength {:.1} to your {:.1}", o.name, m.squads.relation(s.id, o.id), m.squads.strength(sh, &m.crew, o.id), m.squads.strength(sh, &m.crew, s.id)), None));
        }
    }
    let mut row = |label: String, words: String| {
        if allowed(p, &words) {
            out.push((label, Some(words)));
        }
    };
    if let Some(theirs) = m.squads.squad_at(me).filter(|o| o.id != s.id) {
        row(format!("Propose an alliance to the {}", theirs.name), format!("propose alliance {}", theirs.id));
        row(format!("Propose that the {} join your squad", theirs.name), format!("propose merge {}", theirs.id));
    }
    row("Leave the squad".into(), "leave".into());
    out
}

fn keys(input: Res<ButtonInput<KeyCode>>, time: Res<Time>, mut w: ResMut<DevWorld>, mut ui: ResMut<PlayUi>, mut driver: ResMut<Driver>) {
    let now = time.elapsed_secs();
    let act = |w: &mut DevWorld, ui: &mut PlayUi, words: &str| {
        if let Err(e) = w.game.act(words) {
            ui.toasts.push((e, now + TOAST_SECS));
        }
    };
    if input.just_pressed(KeyCode::Tab) {
        ui.menu = !ui.menu;
        ui.row = 0;
        w.game.paused = ui.menu;
    }
    w.waiting = input.pressed(KeyCode::KeyH);
    if ui.menu {
        let list = rows(&w.game);
        let picks: Vec<usize> = list.iter().enumerate().filter(|(_, r)| r.1.is_some()).map(|(i, _)| i).collect();
        let at = picks.iter().position(|i| *i >= ui.row).unwrap_or(0);
        let step = input.just_pressed(KeyCode::ArrowDown) as i32 - input.just_pressed(KeyCode::ArrowUp) as i32;
        ui.row = picks.get((at as i32 + step).rem_euclid(picks.len().max(1) as i32) as usize).copied().unwrap_or(0);
        if input.just_pressed(KeyCode::Enter) {
            if let Some(words) = list.get(ui.row).and_then(|r| r.1.clone()) {
                act(&mut w, &mut ui, &words);
                w.game.paused = false;
                if let Err(e) = w.game.tick() {
                    ui.toasts.push((e, now + TOAST_SECS));
                }
                w.game.paused = true;
            }
        }
        return;
    }
    if input.just_pressed(KeyCode::KeyF) {
        match interact(&w.game) {
            Some((words, _)) => act(&mut w, &mut ui, words),
            None => ui.toasts.push(("Nothing to use here.".into(), now + TOAST_SECS)),
        }
    }
    for (key, words) in [(KeyCode::KeyR, "collect"), (KeyCode::KeyT, "rest")] {
        if input.just_pressed(key) {
            act(&mut w, &mut ui, words);
        }
    }
    let mine = w.sim().modules.squads.mine;
    let aimed = [
        (KeyCode::KeyB, "bite", REACH_M, None),
        (KeyCode::KeyN, "claw", REACH_M, None),
        (KeyCode::KeyG, "feed", mechanics::lead::NEAR_M, None),
        (KeyCode::KeyY, "recruit", mechanics::lead::NEAR_M, Some(None)),
    ];
    for (key, verb, reach, squad) in aimed {
        if input.just_pressed(key) {
            match nearest_animal(&w.game, reach, |a| squad.is_none_or(|s| a.squad == s)) {
                Some(id) => act(&mut w, &mut ui, &format!("{verb} {}", id.0)),
                None => ui.toasts.push((format!("Nobody close enough to {verb}."), now + TOAST_SECS)),
            }
        }
    }
    for (key, call) in ORDER_KEYS {
        if !input.just_pressed(key) {
            continue;
        }
        let kind = CallKind::parse(call).expect("order keys name calls");
        let me = w.game.me();
        let who = nearest_animal(&w.game, mechanics::calls::VOICE_M, |a| mine.is_some() && a.squad == mine).filter(|_| kind.is_directed());
        let place = if kind.has_place() { ((me.x * 10.0) as i32, (me.y * 10.0) as i32) } else { (0, 0) };
        match (kind.is_directed(), who) {
            (true, None) => ui.toasts.push(("No squad mate within earshot.".into(), now + TOAST_SECS)),
            _ => act(&mut w, &mut ui, &Command::Call { kind, who, x_dm: place.0, y_dm: place.1 }.words()),
        }
    }
    let saved = if input.just_pressed(KeyCode::F5) {
        Some(w.game.save("quick").map(|_| "Saved.".to_string()))
    } else if input.just_pressed(KeyCode::F9) {
        Some(w.game.restore("quick").map(|_| "Loaded.".to_string()))
    } else {
        None
    };
    if let Some(note) = saved {
        driver.0 = w.player_driver().clone();
        ui.toasts.push((note.unwrap_or_else(|e| e), now + TOAST_SECS));
    }
}

fn serve_api(port: Option<Res<ApiPort>>, mut w: ResMut<DevWorld>, mut driver: ResMut<Driver>) {
    let Some(port) = port else { return };
    let requests: Vec<Request> = port.0.lock().map(|rx| rx.try_iter().collect()).unwrap_or_default();
    for (line, reply) in requests {
        let _ = reply.send(mechanics::api::handle_running(&mut w.game, &line));
        driver.0 = w.player_driver().clone();
    }
}

fn describe(p: &Play, e: &EventKind) -> Option<String> {
    let m = &p.modules;
    let player = p.world().shared.player;
    let mine = m.squads.mine;
    let who = |id: EntityId| if id == player { "You".to_string() } else { m.crew.animal(id).map_or("Someone".into(), |a| a.name.clone()) };
    let squad = |id: u32| m.squads.squad(id).map_or("a squad".to_string(), |s| format!("the {}", s.name));
    let ours = |id: u32| mine == Some(id);
    let op = |id: u32| m.ops.op(id).filter(|o| ours(o.squad)).map(|o| o.template().name.clone());
    Some(match e {
        EventKind::Squad(SquadEvent::Joined { squad: s }) => format!("You joined {}. Press Tab for the squad.", squad(*s)),
        EventKind::Squad(SquadEvent::TaskDone { who: w, domain, .. }) if *w == player => format!("Task done. Cred {:.0}, {} experience {:.0}.", m.squads.me.cred, domain.word(), m.squads.me.xp[*domain as usize]),
        EventKind::Squad(SquadEvent::TaskFailed { who: w, why, .. }) if *w == player => format!("Task lost ({why:?})."),
        EventKind::Squad(SquadEvent::Collected { cargo, .. }) => format!("Carrying {:.2} kg of {}.", m.squads.me.cargo_kg(), cargo.word()),
        EventKind::Squad(SquadEvent::Deposited { who: w, cargo, kg }) if *w == player => format!("Handed in {kg:.2} kg of {}.", cargo.word()),
        EventKind::Squad(SquadEvent::AteStash { overdrawn: true, .. }) => "You are eating more from the stash than you bring in.".into(),
        EventKind::Squad(SquadEvent::CanLead { domain }) => format!("You have the standing to lead {} operations.", domain.word()),
        EventKind::Squad(SquadEvent::InitiativeLed { squad: s, domain, who: w }) if ours(*s) => format!("{} now leads {}.", who(*w), domain.name()),
        EventKind::Squad(SquadEvent::SquadLed { squad: s, who: w }) if ours(*s) => format!("{} now leads the squad.", who(*w)),
        EventKind::Squad(SquadEvent::Recruited { who: w, squad: s }) if ours(*s) => format!("{} joined the squad.", who(*w)),
        EventKind::Squad(SquadEvent::RecruitRefused { who: w }) => format!("{} is not convinced yet.", who(*w)),
        EventKind::Squad(SquadEvent::Deserted { who: w, squad: s }) if ours(*s) => format!("{} left the squad hungry.", who(*w)),
        EventKind::Squad(SquadEvent::Allied { a, b }) if ours(*a) || ours(*b) => format!("Alliance: {} and {}.", squad(*a), squad(*b)),
        EventKind::Squad(SquadEvent::Absorbed { into, from }) => format!("{} joined {}.", squad(*from), squad(*into)),
        EventKind::Squad(SquadEvent::Relation { a, b, now }) if ours(*a) || ours(*b) => format!("Relations between {} and {}: {now:+.2}.", squad(*a), squad(*b)),
        EventKind::Op(OpEvent::Posted { id, .. }) => format!("The squad is planning: {}. See Tab.", op(*id)?),
        EventKind::Op(OpEvent::Started { id }) => format!("{} is under way.", op(*id)?),
        EventKind::Op(OpEvent::WorkStarted { id }) => format!("{}: everyone is in place.", op(*id)?),
        EventKind::Op(OpEvent::Alarm { id, by }) => format!("{}: {} raises the alarm! (5 calls everyone out)", op(*id)?, who(*by)),
        EventKind::Op(OpEvent::Bailed { id, who: w, why, .. }) => format!("{}: {} {}.", op(*id)?, who(*w), why.note()),
        EventKind::Op(OpEvent::Hauling { id, kg, .. }) => format!("{}: {kg:.1} kg on its way home.", op(*id)?),
        EventKind::Op(OpEvent::Succeeded { id, kg }) => format!("{} pulled off: {kg:.1} kg for the stash.", op(*id)?),
        EventKind::Op(OpEvent::Blown { id }) => format!("{} was blown.", op(*id)?),
        EventKind::Op(OpEvent::Aborted { id, why }) => format!("{} called off: {}.", op(*id)?, why.note()),
        EventKind::Combat(CombatEvent::Confronted { who: w, by }) if *w == player => format!("{} confronts you: this is their ground.", who(*by)),
        EventKind::Combat(CombatEvent::Hit { by, on, strike, left, .. }) if *by == player || *on == player => format!("{} {} {} (health left {:.0}%).", who(*by), if *by == player { strike.word().to_string() } else { format!("{}s", strike.word()) }, who(*on).to_lowercase(), left * 100.0),
        EventKind::Combat(CombatEvent::Missed { by, on }) if *by == player || *on == player => format!("{} misses {}.", who(*by), who(*on).to_lowercase()),
        EventKind::Combat(CombatEvent::Fled { who: w }) => format!("{} runs for it.", who(*w)),
        EventKind::Combat(CombatEvent::Died { .. }) => "An animal has been killed.".into(),
        EventKind::Attention(a) => format!("People are taking notice: {a:?}."),
        EventKind::Indoor(IndoorEvent::Stirred { .. }) => "Someone in the house is stirring. Go quietly.".into(),
        EventKind::Indoor(IndoorEvent::Seen { by, .. }) => format!("{} has seen you in the house. Get out!", who(*by)),
        EventKind::Indoor(IndoorEvent::Escaped { .. }) => "You got out of the house.".into(),
        EventKind::Indoor(IndoorEvent::Took { from, kg }) => format!("Took {kg:.2} kg from the {}.", format!("{from:?}").to_lowercase()),
        EventKind::Indoor(IndoorEvent::Mapped { household, .. }) => format!("Your squad now knows the rooms of household {household}."),
        EventKind::Captured { cause, days, .. } => format!("Caught by {}. You wake {days} days later in the rubbish, hurt.", cause.name()),
        EventKind::AilmentGained { ailment } => format!("{}: {}.", ailment.name(), ailment.note()),
        EventKind::ExposureWarning { stage } => stage.note().into(),
        EventKind::TrickLearned { trick } => format!("Learned a trick: {trick}."),
        EventKind::UseFailed { why } => why.note(),
        EventKind::CallFailed { why } => why.note().into(),
        EventKind::Sabotage(mechanics::sabotage::SabotageEvent::MovedOut { household, .. }) => format!("Household {household} has moved out."),
        EventKind::Sabotage(mechanics::sabotage::SabotageEvent::Rewilded { household, stage }) => format!("The garden at household {household} is growing wild (stage {stage})."),
        _ => return None,
    })
}

fn toasts(time: Res<Time>, w: Res<DevWorld>, mut ui: ResMut<PlayUi>) {
    let now = time.elapsed_secs();
    let journal = w.sim().journal();
    let fresh: Vec<String> = journal[ui.seen.min(journal.len())..].iter().filter_map(|e| describe(w.sim(), &e.kind)).collect();
    ui.seen = journal.len();
    ui.toasts.extend(fresh.into_iter().map(|t| (t, now + TOAST_SECS)));
    ui.toasts.retain(|t| t.1 > now);
    let extra = ui.toasts.len().saturating_sub(5);
    ui.toasts.drain(..extra);
}

fn bar(v: f32) -> String {
    let n = (v.clamp(0.0, 1.0) * 10.0).round() as usize;
    format!("[{}{}]", "#".repeat(n), "-".repeat(10 - n))
}

fn draw(w: Res<DevWorld>, ui: Res<PlayUi>, mut pointer: ResMut<crate::pointer::Pointer>, mut q: Query<(&Hud, &mut Text, &mut Visibility)>) {
    let game = &w.game;
    let p = game.play();
    let (m, sh) = (&p.modules, &p.world().shared);
    let me = game.me();
    let (objective, target) = game.objective();
    pointer.mark = target;
    let sv = &m.survival;
    for (hud, mut t, mut vis) in &mut q {
        let s = match hud {
            Hud::Objective => match (target, &sv.ended) {
                (_, Some(end)) => format!("You {}. Your run is over. F9 loads your last save.", end.cause.note()),
                (Some(at), _) => format!("{objective}\n{:.0} m away (ring on the ground, dot on the map)", dist(at, me)),
                (None, _) => objective.clone(),
            },
            Hud::Status => {
                let ground = m.squads.dominant(me).map_or("nobody's ground".to_string(), |(s, _)| format!("{} ground{}", m.squads.squads[s as usize].name, if m.squads.hostile(m.squads.mine, Some(s)) { " (hostile)" } else { "" }));
                format!(
                    "Day {} {:02}:{:02}{}   {}   cred {:.0}   notoriety {:.0}%   people's attention here {:.0}%   {ground}",
                    sh.clock.day,
                    sh.clock.hour(),
                    (sh.clock.hour_f32().fract() * 60.0) as u32,
                    if game.frozen() { " (time frozen)" } else { "" },
                    m.squads.rank(sh, &m.crew, sh.player).word(),
                    m.squads.me.cred,
                    m.squads.me.notoriety * 100.0,
                    m.awareness.at(me) * 100.0
                )
            }
            Hud::Prompt => {
                let cargo = m.squads.me.cargo.map_or("nothing".to_string(), |(c, kg)| format!("{kg:.2} kg {}", c.word()));
                let ails: Vec<&str> = sv.ailments.iter().map(|a| a.kind.name()).collect();
                let now = interact(game).map_or(String::new(), |(_, label)| format!("F: {label}     "));
                let carry = if allowed(p, "collect") { "R: carry it off     " } else { "" };
                let house = m.indoors.inside.map_or(String::new(), |i| {
                    let room = i.room.and_then(|r| p.map().interior_of(i.building as usize).map(|it| format!("{:?}", it.rooms[r as usize].kind).to_lowercase()));
                    let stir = i.household.and_then(|h| m.indoors.stir.get(&h)).copied().unwrap_or(0.0);
                    let chase = m.indoors.chase.map_or(String::new(), |c| format!("   SEEN: get out within {} s", c.1.saturating_sub(p.tick()) / 20));
                    format!("Indoors: {}   people stirring {:.0}%{chase}
", room.unwrap_or_else(|| "between rooms".into()), stir * 100.0)
                });
                format!(
                    "health {}  food {}  water {}  rest {}  warmth {}   carrying {cargo}{}
{house}{now}{carry}
{HELP}",
                    bar(sv.health),
                    bar(1.0 - sv.hunger),
                    bar(1.0 - sv.thirst),
                    bar(1.0 - sv.fatigue),
                    bar(sv.warmth),
                    if ails.is_empty() { String::new() } else { format!("   {}", ails.join(", ")) }
                )
            }
            Hud::Toast => ui.toasts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join("\n"),
            Hud::Menu => {
                let list = rows(game);
                let first = ui.row.saturating_sub(MENU_ROWS / 2).min(list.len().saturating_sub(MENU_ROWS));
                let body: Vec<String> = list.iter().enumerate().skip(first).take(MENU_ROWS).map(|(i, (label, words))| format!("{} {label}", if i == ui.row && words.is_some() { ">" } else if words.is_some() { " " } else { "" })).collect();
                format!("SQUAD (time is frozen)   Up/Down choose   Enter do it   Tab close\n\n{}", body.join("\n"))
            }
        };
        if hud == &Hud::Menu {
            *vis = if ui.menu { Visibility::Inherited } else { Visibility::Hidden };
        }
        if **t != s {
            **t = s;
        }
    }
}
