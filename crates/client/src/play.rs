#![allow(deprecated)]

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::mpsc::Receiver;
use std::sync::Mutex;

use bevy::app::AppExit;
use bevy::prelude::*;
use mechanics::api::Request;
use mechanics::awareness::AttentionEvent;
use mechanics::calls::CallKind;
use mechanics::combat::{CombatEvent, REACH_M};
use mechanics::game::{Game, GameSpec};
use mechanics::indoors::IndoorEvent;
use mechanics::ops::{templates, OpEvent, Phase, Role};
use mechanics::profile::Domain;
use mechanics::squad::{SquadEvent, TaskFail, COLLECT_REACH_M, RANGE_M};
use mechanics::survival::UseTarget;
use mechanics::{Command, EntityId, EventKind, Play};
use sim::map::Vec2 as MapVec2;

use crate::devlevel::DevWorld;
use crate::drive::Driver;
use crate::minimap::{Fog, MapMarks};
use crate::prefs::{Act, Binds};
use crate::ui::icons::Icon;
use crate::ui::settings::{SettingsPlugin, SettingsUi};
use crate::ui::style::{text, INK, INK_DIM};
use crate::ui::widgets::*;
use crate::Settings;

const TOAST_SECS: f32 = 5.0;
const NOTICE_M: f32 = 40.0;
const AT_HOME_M: f32 = 6.0;
const MENU_W: f32 = 860.0;
const MENU_H: f32 = 620.0;
const PAGE_ROWS: usize = 9;
const ORDERS: [(Act, &str); 5] = [(Act::Follow, "follow"), (Act::Stay, "stay"), (Act::Attack, "attack"), (Act::Decoy, "decoy"), (Act::Escape, "escape")];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Overlay {
    #[default]
    None,
    Pause,
    Shelter,
    Dead,
}

#[derive(Component, Clone, Debug)]
enum Press {
    Resume,
    Settings,
    Save,
    Load,
    MainMenu,
    Quit,
    Tab(usize),
    Row(usize),
    Turn(usize, i32),
    Page(i32),
}

#[derive(Component)]
struct OverlayRoot;

#[derive(Resource, Default)]
pub struct PlayUi {
    overlay: Overlay,
    tab: usize,
    page: usize,
    picks: BTreeMap<String, usize>,
    sure: Option<String>,
    seen: usize,
    dirty: bool,
    pub toasts: Vec<(String, f32)>,
}

impl PlayUi {
    pub fn covered(&self) -> bool {
        self.overlay != Overlay::None
    }

    fn open(&mut self, o: Overlay) {
        *self = PlayUi { overlay: o, seen: self.seen, dirty: true, toasts: std::mem::take(&mut self.toasts), ..default() };
    }

    fn say(&mut self, what: impl Into<String>, now: f32) {
        self.toasts.push((what.into(), now + TOAST_SECS));
    }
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
    crate::boot::write_preview(&settings, &map);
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
    let fog = Fog::load(&map, settings.load.as_deref());
    app.add_plugins(crate::screen::plugins("Urban Life", &settings));
    app.insert_resource(fog);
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
            .add_plugins((SettingsPlugin, crate::hud::HudPlugin))
            .add_systems(Update, ((serve_api, keys, clicks, shade).chain().before(crate::controls::read).before(crate::minimap::toggle), (refresh, rebuild).chain().after(crate::sandbox::drive_player)));
    }
}

pub fn dist(a: MapVec2, b: MapVec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub fn allowed(p: &Play, words: &str) -> bool {
    Command::parse(&words.split_whitespace().collect::<Vec<_>>()).is_some_and(|c| p.check(&c).is_ok())
}

fn spaced(name: &str) -> String {
    name.chars().enumerate().flat_map(|(i, c)| (i > 0 && c.is_uppercase()).then_some(' ').into_iter().chain(c.to_lowercase())).collect()
}

fn nearest_animal(game: &Game, within: f32, pick: impl Fn(&mechanics::crew::CrewAnimal) -> bool) -> Option<EntityId> {
    let (p, me) = (game.play(), game.me());
    let near = p.modules.crew.animals.iter().filter(|a| pick(a)).filter_map(|a| p.world().shared.bodies.get(&a.id).map(|b| (a.id, dist(b.pos, me))));
    near.filter(|(_, d)| *d <= within).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
}

pub fn interact(game: &Game) -> Option<(String, String)> {
    let p = game.play();
    let m = &p.modules;
    let here = m.squads.squad_at(game.me());
    let joins = here.map_or_else(String::new, |s| format!("Join {}", s.name));
    let offers = [("join", joins), ("deposit", "Hand in".to_string()), ("gift", "Give food".to_string())];
    let offer = offers.into_iter().find(|(w, _)| allowed(p, w)).map(|(w, l)| (w.to_string(), l));
    let deal = |d: &str, s: &mechanics::squad::Squad, label: &str| Some((format!("propose {d} {}", s.id), label.to_string())).filter(|o| allowed(p, &o.0));
    offer
        .or_else(|| {
            let found = m.survival.preview_use(p.map(), p.rules(), game.me()).ok().map(|t| match t {
                UseTarget::Food(k) => format!("Eat: {}", k.name()),
                UseTarget::Water(k) => format!("Drink: {}", k.name()),
            });
            let eat = m.survival.hunger >= p.rules().tuning.sources.full_below && (m.squads.at_own_hq(&p.world().shared) || m.squads.me.cargo.is_some());
            found.or_else(|| eat.then(|| "Eat".to_string())).map(|l| ("use".to_string(), l))
        })
        .or_else(|| here.and_then(|s| deal("alliance", s, "Propose alliance").or_else(|| deal("merge", s, "Propose merger"))))
}

pub fn haul(game: &Game) -> Option<String> {
    let p = game.play();
    let near = p.modules.survival.food.iter().filter(|f| f.stock > 0 && dist(f.pos, game.me()) <= COLLECT_REACH_M).min_by(|a, b| dist(a.pos, game.me()).total_cmp(&dist(b.pos, game.me())));
    allowed(p, "collect").then(|| near.map_or("Carry bedding".to_string(), |f| format!("Carry: {}", f.kind.name())))
}

const AIMED: [(Act, &str, f32); 4] = [(Act::Bite, "bite", REACH_M), (Act::Claw, "claw", REACH_M), (Act::Feed, "feed", mechanics::lead::NEAR_M), (Act::Recruit, "recruit", mechanics::lead::NEAR_M)];

fn aim(game: &Game, verb: &str, reach: f32) -> Option<String> {
    let id = nearest_animal(game, reach, |a| verb != "recruit" || a.squad.is_none())?;
    Some(format!("{verb} {}", id.0)).filter(|w| allowed(game.play(), w))
}

pub fn prompts(game: &Game) -> Vec<(Act, String)> {
    let p = game.play();
    let m = &p.modules;
    let mut out: Vec<(Act, String)> = interact(game).map(|(_, l)| (Act::Use, l)).into_iter().collect();
    out.extend(haul(game).map(|l| (Act::Carry, l)));
    if game.in_shelter() {
        out.push((Act::Shelter, "Enter shelter".into()));
    }
    let foe = nearest_animal(game, REACH_M, |a| m.squads.hostile(m.squads.mine, a.squad) || m.combat.fights.iter().any(|f| f.who == a.id));
    for (act, verb, reach) in AIMED {
        let fits = if matches!(act, Act::Bite | Act::Claw) { foe.is_some() } else { true };
        if fits && aim(game, verb, reach).is_some() {
            out.push((act, format!("{}{}", verb[..1].to_uppercase(), &verb[1..])));
        }
    }
    let leads = m.squads.my_squad().is_some_and(|s| s.leader == p.world().shared.player || m.ops.ops.iter().any(|o| o.leader == p.world().shared.player && !o.phase.is_over()));
    if leads && nearest_animal(game, mechanics::calls::VOICE_M / 4.0, |a| m.squads.mine.is_some() && a.squad == m.squads.mine).is_some() {
        out.push((Act::Follow, "Orders".into()));
    }
    out
}

fn many(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn bearing(from: MapVec2, to: MapVec2) -> String {
    const POINTS: [&str; 8] = ["E", "NE", "N", "NW", "W", "SW", "S", "SE"];
    let turn = (to.y - from.y).atan2(to.x - from.x) / std::f32::consts::FRAC_PI_4;
    format!("{:.0} m {}", dist(from, to), POINTS[(turn.round() as i32).rem_euclid(8) as usize])
}

struct Row {
    title: String,
    detail: String,
    options: Vec<(String, String)>,
    risky: bool,
}

impl Row {
    fn key(&self) -> String {
        let verb = self.options.first().and_then(|o| o.1.rsplit_once(' ')).map_or("", |w| w.0);
        format!("{}|{verb}", self.title)
    }

    fn note(title: impl Into<String>, detail: impl Into<String>) -> Row {
        Row { title: title.into(), detail: detail.into(), options: Vec::new(), risky: false }
    }
}

fn tabs(game: &Game) -> Vec<(&'static str, Vec<Row>)> {
    let p = game.play();
    let (m, sh) = (&p.modules, &p.world().shared);
    let wake = sh.species.active_hours();
    let put = |list: &mut Vec<Row>, title: String, detail: String, options: Vec<(String, String)>| {
        let options: Vec<(String, String)> = options.into_iter().filter(|o| allowed(p, &o.1)).collect();
        if !options.is_empty() {
            list.push(Row { title, detail, options, risky: false });
        }
    };
    let one = |words: String| vec![(String::new(), words)];
    let squad = m.squads.my_squad().filter(|s| dist(s.hq, game.me()) <= mechanics::game::DEN_MOUTH_M);
    let mut shelter = Vec::new();
    if let Some(s) = squad {
        shelter.push(Row::note(s.name.clone(), format!("{:.1} kg food, {:.1} kg bedding", s.food_kg, s.materials_kg)));
    }
    shelter.push(if game.is_active() { Row::note("Sleep", format!("After {:02}:00", wake.end_hour())) } else { Row { options: one("rest".into()), ..Row::note(format!("Sleep until {:02}:00", wake.start_hour()), "") } });
    let Some(s) = squad else { return vec![("Shelter", shelter)] };
    if let Some((_, label)) = interact(game).filter(|(w, _)| w == "use") {
        shelter.push(Row { options: one("use".into()), ..Row::note(if label == "Eat" { "Eat: stash" } else { &label }, "") });
    }
    put(&mut shelter, "Hand in".into(), m.squads.me.cargo.map_or_else(String::new, |(c, kg)| format!("{kg:.1} kg {}", c.word())), one("deposit".into()));
    let name = |id: EntityId| if id == sh.player { "You".to_string() } else { m.crew.animal(id).map_or("?".into(), |a| a.name.clone()) };
    let dm = |v: MapVec2| format!("{} {}", (v.x * 10.0) as i32, (v.y * 10.0) as i32);
    let far = |v: MapVec2| bearing(s.hq, v);
    let crew_of = |t: &mechanics::ops::Template| t.slots.iter().map(|(r, n)| many(*n as usize, r.word())).collect::<Vec<_>>().join(", ");
    let open = || m.squads.tasks.iter().filter(|t| t.squad == s.id && t.who.is_none());

    let (mut tasks, mut ops, mut crew, mut rivals) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    if let Some(t) = m.squads.my_task() {
        tasks.push(Row::note(format!("Yours: {}", game.task_text(t)), far(t.place)));
        put(&mut tasks, "Drop it".into(), String::new(), one("drop".into()));
    }
    for t in open() {
        put(&mut tasks, game.task_text(t), far(t.place), one(format!("task {}", t.id)));
    }
    for op in m.ops.ops.iter().filter(|o| o.squad == s.id && !o.phase.is_over()) {
        let t = op.template();
        put(&mut ops, format!("Join: {}", t.name), crew_of(t), one(format!("join_op {}", op.id)));
        put(&mut ops, format!("Lead: {}", t.name), crew_of(t), one(format!("lead_op {}", op.id)));
        if op.leader == sh.player && op.phase == Phase::Planned {
            let open: Vec<String> = t.slots.iter().map(|(r, _)| (op.open_slots(*r) as usize, r.word())).filter(|o| o.0 > 0).map(|(n, w)| many(n, w)).collect();
            ops.push(Row::note(t.name.clone(), if open.is_empty() { "Ready".to_string() } else { format!("Needs {}", open.join(", ")) }));
            for id in s.members.iter().copied().chain(op.partner.and_then(|x| m.squads.squad(x)).into_iter().flat_map(|x| x.members.iter().copied())) {
                let now = op.parts.iter().find(|x| x.who == id).map_or("no role", |x| x.role.word());
                let roles = Role::ALL.iter().copied().map(Some).chain([None]).map(|r| (r.map_or("no role", Role::word).to_string(), Command::AssignRole { who: id, role: r }.words())).filter(|o| o.0 != now).collect();
                let before = ops.len();
                put(&mut ops, name(id), now.into(), roles);
                if ops.len() == before {
                    let open = t.slots.iter().find(|(r, _)| op.open_slots(*r) > 0).map(|s| s.0);
                    let why = p.check(&Command::AssignRole { who: id, role: open }).err().map_or_else(|| now.to_string(), |e| e.to_string());
                    ops.push(Row::note(name(id), why));
                }
            }
            match p.check(&Command::StartOp) {
                Ok(()) => put(&mut ops, format!("Start: {}", t.name), String::new(), one("start_op".into())),
                Err(e) => ops.push(Row::note(format!("Start: {}", t.name), e.to_string())),
            }
            put(&mut ops, "Invite".into(), String::new(), m.squads.squads.iter().filter(|o| o.id != s.id && op.partner != Some(o.id) && m.squads.known.contains(&o.id)).map(|o| (o.name.clone(), format!("invite {}", o.id))).collect());
        }
        put(&mut ops, format!("Call off: {}", t.name), String::new(), one(format!("cancel_op {}", op.id)));
    }
    crew.push(Row::note("You", format!("{}, cred {:.0} of 100", m.squads.rank(sh, &m.crew, sh.player).word(), m.squads.me.cred)));
    for id in s.members.iter().copied().filter(|w| *w != sh.player) {
        let leads: Vec<&str> = s.leads.iter().filter(|l| l.1 == id).map(|l| l.0.word()).collect();
        let duty = s.duty.get(&id).map(|d| d.word()).filter(|d| !leads.contains(d));
        let lead = (!leads.is_empty()).then(|| format!("leads {}", leads.join(" and ")));
        let about = [(s.leader == id).then(|| "squad leader".to_string()), lead, duty.map(|d| format!("works on {d}"))].into_iter().flatten().collect::<Vec<_>>().join(", ");
        let moves = s.leads.iter().filter(|(d, _)| s.duty.get(&id) != Some(d)).map(|(d, _)| (d.word().to_string(), format!("allocate {} {}", id.0, d.word()))).collect();
        put(&mut crew, format!("Move {}", name(id)), about.clone(), moves);
        let up = s.leads.iter().filter(|l| l.1 != id).map(|(d, _)| (d.word().to_string(), format!("appoint {} {}", d.word(), id.0))).collect();
        put(&mut crew, format!("Promote {}", name(id)), about.clone(), up);
        if s.leader != sh.player {
            crew.push(Row::note(name(id), about));
        }
    }
    put(&mut crew, "Lead".into(), "Take over an initiative".into(), Domain::ALL.iter().map(|d| (d.name().to_string(), format!("lead_initiative {}", d.word()))).collect());
    for d in Domain::ALL.iter().copied() {
        let now = s.quota[d as usize];
        put(&mut crew, format!("{} tasks", d.name()), format!("Now {now} open at once"), (1..5).map(|k| (now + k) % 5).map(|n| (n.to_string(), format!("quota {} {n}", d.word()))).collect());
        if !s.runs(sh.player, d) || !s.leads.iter().any(|(x, _)| *x == d) {
            continue;
        }
        let mut options = m.squads.options(p.map(), &m.survival, &p.world().modules.humans, &m.sabotage, &m.crew, sh, s.id as usize, d);
        options.sort_by(|a, b| dist(a.1, s.hq).total_cmp(&dist(b.1, s.hq)));
        let posts = options.into_iter().take(6).map(|(kind, at)| (format!("{}, {}", game.kind_text(kind), far(at)), format!("post {} {}", d.word(), dm(at)))).collect();
        put(&mut tasks, format!("Post {} task", d.word()), String::new(), posts);
        for t in open().filter(|t| t.kind.domain() == d) {
            let hands = s.members.iter().map(|w| (name(*w), format!("assign {} {}", t.id, w.0))).collect();
            put(&mut tasks, format!("Assign: {}", game.task_text(t)), far(t.place), hands);
            put(&mut tasks, format!("Cancel: {}", game.task_text(t)), far(t.place), one(format!("cancel {}", t.id)));
        }
        for (ti, t) in templates().iter().enumerate().filter(|(_, t)| t.domain == d) {
            let target = t.target.nearest(p.map(), &p.world().modules.humans, s.hq, RANGE_M);
            let held = m.squads.holds.iter().filter(|(_, h)| h.0 != s.id).filter_map(|(loc, _)| m.squads.loc_pos(&m.survival, *loc)).min_by(|a, b| dist(*a, s.hq).total_cmp(&dist(*b, s.hq)));
            if let Some(at) = if d == Domain::Territory { held } else { target } {
                let words = Command::PostOp { template: ti as u8, x_dm: (at.x * 10.0) as i32, y_dm: (at.y * 10.0) as i32 }.words();
                put(&mut ops, format!("Plan: {}", t.name), format!("{}, {}", far(at), crew_of(t)), one(words));
            }
        }
    }
    for (title, words) in [("Give up your initiative", "relinquish"), ("Take over the squad", "lead_squad"), ("Leave the squad", "leave")] {
        put(&mut crew, title.into(), String::new(), one(words.into()));
    }
    for r in crew.iter_mut().chain(&mut ops) {
        r.risky = r.options.iter().any(|o| ["relinquish", "lead_squad", "leave"].contains(&o.1.as_str()) || o.1.starts_with("cancel_op"));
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

fn act(w: &mut DevWorld, ui: &mut PlayUi, words: &str, now: f32) {
    if let Err(e) = w.game.act(words) {
        ui.say(e, now);
    }
}

fn save_or_load(w: &mut DevWorld, ui: &mut PlayUi, driver: &mut Driver, fog: &mut Fog, save: bool, now: f32) -> bool {
    let name = w.game.spec.slot();
    let note = if save { w.game.save(&name).map(|_| "Saved") } else { w.game.restore(&name).map(|_| "Loaded") };
    let ok = note.is_ok();
    if ok {
        if save {
            fog.save(&name);
        } else {
            *fog = Fog::load(w.sim().map(), Some(&name));
        }
        driver.0 = w.player_driver().clone();
    }
    ui.say(note.map_or_else(|e| e, str::to_string), now);
    ok
}

fn can_load(game: &Game) -> bool {
    Game::save_dir().join(format!("{}.log", game.spec.slot())).is_file()
}

fn choose(w: &mut DevWorld, ui: &mut PlayUi, i: usize, now: f32) -> bool {
    let list = tabs(&w.game);
    let Some(r) = list.get(ui.tab).and_then(|t| t.1.get(i)) else { return false };
    let Some((_, words)) = r.options.get(ui.picks.get(&r.key()).copied().unwrap_or(0) % r.options.len().max(1)) else { return false };
    ui.dirty = true;
    if r.risky && ui.sure.as_ref() != Some(words) {
        ui.sure = Some(words.clone());
        return false;
    }
    ui.sure = None;
    ui.picks.clear();
    act(w, ui, words, now);
    if let Err(e) = w.game.tick() {
        ui.say(e, now);
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn keys(binds: Binds, input: Res<ButtonInput<KeyCode>>, time: Res<Time>, settings: Res<SettingsUi>, mm: Res<crate::minimap::Minimap>, mut w: ResMut<DevWorld>, mut ui: ResMut<PlayUi>, mut driver: ResMut<Driver>, mut fog: ResMut<Fog>) {
    let now = time.elapsed_secs();
    if settings.open {
        return;
    }
    if w.sim().is_over() && ui.overlay != Overlay::Dead {
        ui.open(Overlay::Dead);
    }
    if input.just_pressed(KeyCode::Escape) && ui.overlay != Overlay::Dead && !mm.big {
        let next = if ui.covered() { Overlay::None } else { Overlay::Pause };
        ui.open(next);
    }
    if binds.just_pressed(Act::Shelter) && matches!(ui.overlay, Overlay::None | Overlay::Shelter) {
        match (ui.overlay, w.game.in_shelter()) {
            (Overlay::Shelter, _) => ui.open(Overlay::None),
            (_, true) => ui.open(Overlay::Shelter),
            _ => ui.say("Only in a shelter", now),
        }
    }
    if ui.overlay == Overlay::Shelter && !w.game.in_shelter() {
        ui.open(Overlay::None);
    }
    w.resting = ui.overlay == Overlay::Shelter;
    if ui.covered() || mm.big {
        return;
    }
    if binds.just_pressed(Act::Use) {
        match interact(&w.game) {
            Some((words, _)) => act(&mut w, &mut ui, &words, now),
            None => ui.say("Nothing here", now),
        }
    }
    if binds.just_pressed(Act::Carry) {
        match haul(&w.game) {
            Some(_) => act(&mut w, &mut ui, "collect", now),
            None => ui.say("Nothing to carry", now),
        }
    }
    let mine = w.sim().modules.squads.mine;
    for (key, verb, reach) in AIMED {
        if binds.just_pressed(key) {
            match aim(&w.game, verb, reach) {
                Some(words) => act(&mut w, &mut ui, &words, now),
                None if matches!(key, Act::Feed | Act::Recruit) => ui.say(format!("No one to {verb}"), now),
                None => {}
            }
        }
    }
    for (key, call) in ORDERS {
        if !binds.just_pressed(key) {
            continue;
        }
        let kind = CallKind::parse(call).expect("order keys name calls");
        let me = w.game.me();
        let who = nearest_animal(&w.game, mechanics::calls::VOICE_M, |a| mine.is_some() && a.squad == mine).filter(|_| kind.is_directed());
        let place = if kind.has_place() { ((me.x * 10.0) as i32, (me.y * 10.0) as i32) } else { (0, 0) };
        match (kind.is_directed(), who) {
            (true, None) => ui.say("No squad mate in earshot", now),
            _ => act(&mut w, &mut ui, &Command::Call { kind, who, x_dm: place.0, y_dm: place.1 }.words(), now),
        }
    }
    for (key, save) in [(Act::Save, true), (Act::Load, false)] {
        if binds.just_pressed(key) {
            save_or_load(&mut w, &mut ui, &mut driver, &mut fog, save, now);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn clicks(q: Query<(&Interaction, &Press), Changed<Interaction>>, time: Res<Time>, mut settings: ResMut<SettingsUi>, mut w: ResMut<DevWorld>, mut ui: ResMut<PlayUi>, mut driver: ResMut<Driver>, mut fog: ResMut<Fog>, mut nav: ResMut<Nav>, mut exit: MessageWriter<AppExit>) {
    let now = time.elapsed_secs();
    if settings.open {
        return;
    }
    for a in pressed(&q) {
        match a {
            Press::Resume => ui.open(Overlay::None),
            Press::Settings => settings.show(),
            Press::Save => {
                save_or_load(&mut w, &mut ui, &mut driver, &mut fog, true, now);
            }
            Press::Load => {
                save_or_load(&mut w, &mut ui, &mut driver, &mut fog, false, now);
                ui.open(Overlay::None);
            }
            Press::MainMenu | Press::Quit if !w.sim().is_over() && !save_or_load(&mut w, &mut ui, &mut driver, &mut fog, true, now) => {}
            Press::MainMenu => {
                let menu = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--menu").spawn());
                match menu {
                    Ok(_) => {
                        exit.write(AppExit::Success);
                    }
                    Err(e) => ui.say(e.to_string(), now),
                }
            }
            Press::Quit => {
                exit.write(AppExit::Success);
            }
            Press::Tab(i) => (ui.tab, ui.page, ui.sure, ui.dirty) = (i, 0, None, true),
            Press::Row(i) => {
                if choose(&mut w, &mut ui, i, now) {
                    nav.at = None;
                }
            }
            Press::Turn(i, d) => {
                let key = tabs(&w.game).get(ui.tab).and_then(|t| t.1.get(i)).map(|r| (r.key(), r.options.len()));
                if let Some((title, n)) = key {
                    let at = ui.picks.entry(title).or_insert(0);
                    *at = (*at as i32 + d).rem_euclid(n.max(1) as i32) as usize;
                    (ui.sure, ui.dirty) = (None, true);
                }
            }
            Press::Page(d) => (ui.page, ui.dirty) = ((ui.page as i32 + d).max(0) as usize, true),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn shade(ui: Res<PlayUi>, settings: Res<SettingsUi>, mm: Res<crate::minimap::Minimap>, args: Res<Settings>, window: Query<&Window>, mut pointer: ResMut<crate::pointer::Pointer>, mut covered: ResMut<crate::prefs::Covered>, mut nav: ResMut<Nav>) {
    covered.0 = ui.covered() || settings.open;
    nav.arrows = covered.0;
    let focused = window.single().is_ok_and(|w| w.focused);
    pointer.captured = focused && !ui.covered() && !settings.open && !mm.big && !args.scripted();
}

fn rebuild(mut commands: Commands, w: Res<DevWorld>, mut ui: ResMut<PlayUi>, roots: Query<Entity, With<OverlayRoot>>) {
    if !ui.dirty {
        return;
    }
    ui.dirty = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
    if !ui.covered() {
        return;
    }
    commands.spawn((OverlayRoot, cover(), GlobalZIndex(40), BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)), bevy::ui::FocusPolicy::Block)).with_children(|root| match ui.overlay {
        Overlay::Shelter => shelter_menu(root, &w.game, &ui),
        _ => pause_menu(root, &w.game, ui.overlay == Overlay::Dead),
    });
}

fn pause_menu(root: &mut Kids, game: &Game, dead: bool) {
    if dead {
        let how = game.play().modules.survival.ended.as_ref().map_or_else(String::new, |e| format!("You {}", e.cause.note()));
        root.spawn((Text::new(how), text(34.0, INK)));
    }
    let loads = can_load(game);
    root.spawn(Node { width: Val::Px(260.0), ..column(10.0) }).with_children(|c| {
        if !dead {
            button(c, "Resume", Press::Resume, true, true, 0.0);
            button(c, "Settings", Press::Settings, false, true, 0.0);
            button(c, "Save", Press::Save, false, true, 0.0);
        }
        button(c, "Load", Press::Load, dead && loads, loads, 0.0);
        button(c, if dead { "Main menu" } else { "Save, main menu" }, Press::MainMenu, false, true, 0.0);
        button(c, if dead { "Quit" } else { "Save, quit" }, Press::Quit, false, true, 0.0);
    });
}

fn note(p: &mut Kids, title: &str, detail: &str) {
    p.spawn(Node { padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)), ..column(1.0) }).with_children(|n| {
        n.spawn((Text::new(clip(title, 84)), text(15.0, INK)));
        if !detail.is_empty() {
            n.spawn((Text::new(clip(detail, 100)), text(13.0, INK_DIM)));
        }
    });
}

fn shelter_row(c: &mut Kids, r: &Row, i: usize, ui: &PlayUi) {
    if r.options.is_empty() {
        note(c, &r.title, &r.detail);
        return;
    }
    let at = ui.picks.get(&r.key()).copied().unwrap_or(0) % r.options.len();
    let (pick, words) = &r.options[at];
    let sure = ui.sure.as_ref() == Some(words);
    let detail = if sure { "Press again to confirm" } else { &r.detail };
    c.spawn(Node { align_items: AlignItems::Stretch, ..row(6.0) }).with_children(|line| {
        let title = line.spawn(Node { flex_grow: 1.0, flex_basis: Val::Px(0.0), ..default() }).id();
        line.commands().entity(title).with_children(|b| {
            if pick.is_empty() {
                choice(b, Some(Press::Row(i)), sure, Val::Percent(100.0), &clip(&r.title, 84), &clip(detail, 96));
            } else {
                note(b, &r.title, detail);
            }
        });
        if !pick.is_empty() {
            if r.options.len() > 1 {
                button(line, "<", Press::Turn(i, -1), false, true, 0.0);
            }
            line.spawn(Node { width: Val::Px(240.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() }).with_child((Text::new(clip(pick, 50)), text(13.0, AMBER)));
            if r.options.len() > 1 {
                button(line, ">", Press::Turn(i, 1), false, true, 0.0);
            }
            button(line, "Apply", Press::Row(i), false, true, 0.0);
        }
    });
}

fn shelter_menu(root: &mut Kids, game: &Game, ui: &PlayUi) {
    let list = tabs(game);
    let tab = ui.tab.min(list.len() - 1);
    let rows = &list[tab].1;
    let pages = rows.len().div_ceil(PAGE_ROWS).max(1);
    let page = ui.page.min(pages - 1);
    root.spawn(window(MENU_W, MENU_H)).with_children(|w| {
        w.spawn(row(8.0)).with_children(|t| {
            for (i, (label, _)) in list.iter().enumerate() {
                choice(t, Some(Press::Tab(i)), i == tab, Val::Px(130.0), label, "");
            }
        });
        w.spawn(Node { flex_grow: 1.0, ..column(5.0) }).with_children(|c| {
            for (i, r) in rows.iter().enumerate().skip(page * PAGE_ROWS).take(PAGE_ROWS) {
                shelter_row(c, r, i, ui);
            }
        });
        w.spawn(Node { justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center, ..row(8.0) }).with_children(|r| {
            r.spawn(Node { align_items: AlignItems::Center, ..row(8.0) }).with_children(|r| {
                if pages > 1 {
                    button(r, "<", Press::Page(-1), false, page > 0, 0.0);
                    r.spawn((Text::new(format!("{} / {pages}", page + 1)), text(14.0, INK_DIM)));
                    button(r, ">", Press::Page(1), false, page + 1 < pages, 0.0);
                }
            });
            button(r, "Close", Press::Resume, true, true, 0.0);
        });
    });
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
    let whom = |id: EntityId| if id == player { "you".to_string() } else { who(id) };
    let verb = |id: EntityId, v: &str| match (id == player, v.ends_with('s')) {
        (true, _) => v.to_string(),
        (_, true) => format!("{v}es"),
        _ => format!("{v}s"),
    };
    let ours = |id: u32| mine == Some(id);
    let spot = |id: EntityId| p.world().shared.bodies.get(&id).map(|b| b.pos);
    let near = |id: EntityId| spot(id).zip(spot(player)).is_some_and(|(a, b)| dist(a, b) <= NOTICE_M);
    let op = |id: u32| m.ops.op(id).filter(|o| ours(o.squad)).map(|o| o.template().name.clone());
    Some(match e {
        EventKind::Squad(SquadEvent::Joined { squad: s }) => format!("Joined {}", squad(*s)),
        EventKind::Squad(SquadEvent::TaskDone { who: w, .. }) if *w == player => "Task done".into(),
        EventKind::Squad(SquadEvent::TaskFailed { who: w, why, .. }) if *w == player => match why {
            TaskFail::Dropped => "Task dropped",
            TaskFail::Expired => "Task expired",
            TaskFail::Scared => "Task lost: scared off",
            TaskFail::NothingThere => "Task lost: nothing there",
            TaskFail::Unreachable => "Task lost: no way there",
        }
        .into(),
        EventKind::Squad(SquadEvent::Collected { cargo, .. }) => format!("Carrying {}", cargo.word()),
        EventKind::Squad(SquadEvent::Deposited { who: w, cargo, kg }) if *w == player => format!("Handed in {kg:.1} kg {}", cargo.word()),
        EventKind::Squad(SquadEvent::AteStash { overdrawn: true, .. }) => "Eating more than you bring in".into(),
        EventKind::Squad(SquadEvent::Found { squad: s }) if !ours(*s) => format!("Found {}", squad(*s)),
        EventKind::Squad(SquadEvent::CanLead { domain }) => format!("Can lead: {}", domain.word()),
        EventKind::Squad(SquadEvent::InitiativeLed { squad: s, domain, who: w }) if ours(*s) => format!("{} {} {}", who(*w), verb(*w, "lead"), domain.word()),
        EventKind::Squad(SquadEvent::SquadLed { squad: s, who: w }) if ours(*s) => format!("{} {} the squad", who(*w), verb(*w, "lead")),
        EventKind::Squad(SquadEvent::Recruited { who: w, squad: s }) if ours(*s) => format!("{} joined", who(*w)),
        EventKind::Squad(SquadEvent::RecruitRefused { who: w }) => format!("{} not convinced", who(*w)),
        EventKind::Squad(SquadEvent::Deserted { who: w, squad: s }) if ours(*s) => format!("{} left, hungry", who(*w)),
        EventKind::Squad(SquadEvent::Allied { a, b }) if ours(*a) || ours(*b) => format!("Allied: {} and {}", squad(*a), squad(*b)),
        EventKind::Squad(SquadEvent::Absorbed { into, from }) if ours(*into) || ours(*from) => format!("{} joined {}", squad(*from), squad(*into)),
        EventKind::Squad(SquadEvent::Relation { a, b, now }) if ours(*a) || ours(*b) => format!("{} and {}: {now:+.1}", squad(*a), squad(*b)),
        EventKind::Op(OpEvent::Posted { id, .. }) => format!("Planned: {}", op(*id)?),
        EventKind::Op(OpEvent::Started { id }) => format!("Started: {}", op(*id)?),
        EventKind::Op(OpEvent::WorkStarted { id }) => format!("{}: in place", op(*id)?),
        EventKind::Op(OpEvent::Alarm { id, by }) => format!("{}: alarm from {}", op(*id)?, who(*by)),
        EventKind::Op(OpEvent::Bailed { id, who: w, why, .. }) => format!("{}: {} {}", op(*id)?, who(*w), why.note()),
        EventKind::Op(OpEvent::Hauling { id, kg, .. }) => format!("{}: hauling {kg:.1} kg", op(*id)?),
        EventKind::Op(OpEvent::Succeeded { id, kg }) => format!("{}: {kg:.1} kg", op(*id)?),
        EventKind::Op(OpEvent::Blown { id }) => format!("{}: blown", op(*id)?),
        EventKind::Op(OpEvent::Aborted { id, .. }) => format!("{}: called off", op(*id)?),
        EventKind::Combat(CombatEvent::Confronted { who: w, by }) if *w == player => format!("{} confronts you", who(*by)),
        EventKind::Combat(CombatEvent::Hit { by, on, strike, .. }) if *by == player || *on == player => format!("{} {} {}", who(*by), verb(*by, strike.word()), whom(*on)),
        EventKind::Combat(CombatEvent::Missed { by, on }) if *by == player || *on == player => format!("{} {} {}", who(*by), verb(*by, "miss"), whom(*on)),
        EventKind::Combat(CombatEvent::Fled { who: w }) if near(*w) => format!("{} {}", who(*w), verb(*w, "flee")),
        EventKind::Combat(CombatEvent::Died { who: w, .. }) if near(*w) => "An animal died".into(),
        EventKind::Attention(AttentionEvent::Recorded { .. }) => "Caught on camera".into(),
        EventKind::Attention(AttentionEvent::SearchStarted) if spot(player).is_some_and(|at| m.awareness.at(at) > 0.2) => "People are searching".into(),
        EventKind::Indoor(IndoorEvent::Stirred { .. }) => "Someone stirs".into(),
        EventKind::Indoor(IndoorEvent::Seen { by, .. }) => format!("{} saw you", who(*by)),
        EventKind::Indoor(IndoorEvent::Escaped { .. }) => "You got out".into(),
        EventKind::Indoor(IndoorEvent::Took { from, kg }) => format!("Took {kg:.1} kg from the {}", spaced(&format!("{from:?}"))),
        EventKind::Indoor(IndoorEvent::Mapped { .. }) => "House mapped".into(),
        EventKind::Captured { cause, days, .. } => format!("Caught by {}: {days} days lost", cause.name()),
        EventKind::AilmentGained { ailment } => ailment.name().into(),
        EventKind::ExposureWarning { stage } => stage.note().into(),
        EventKind::TrickLearned { trick } => format!("Trick: {trick}"),
        EventKind::UseFailed { why } => why.note(),
        EventKind::CallFailed { why } => why.note().into(),
        EventKind::Sabotage(mechanics::sabotage::SabotageEvent::MovedOut { .. }) => "A household moved out".into(),
        EventKind::Sabotage(mechanics::sabotage::SabotageEvent::Rewilded { .. }) => "A garden is growing wild".into(),
        _ => return None,
    })
}

pub fn refresh(time: Res<Time>, w: Res<DevWorld>, mut ui: ResMut<PlayUi>, mut marks: ResMut<MapMarks>, mut pointer: ResMut<crate::pointer::Pointer>) {
    let now = time.elapsed_secs();
    let journal = w.sim().journal();
    let fresh: Vec<String> = journal[ui.seen.min(journal.len())..].iter().filter_map(|e| describe(w.sim(), &e.kind)).collect();
    ui.seen = journal.len();
    for t in fresh {
        ui.say(t, now);
    }
    ui.toasts.retain(|t| t.1 > now);
    let m = &w.sim().modules;
    let target = w.game.objective().1;
    pointer.mark = target.filter(|at| dist(*at, w.game.me()) > AT_HOME_M).filter(|_| m.squads.task.is_some() || m.ops.of(w.player()).is_some());
    let squads = m.squads.squads.iter().filter(|s| s.is_live() && m.squads.known.contains(&s.id));
    marks.0 = squads
        .map(|s| if m.squads.mine == Some(s.id) { (s.hq, Icon::Home, AMBER) } else { (s.hq, Icon::Paw, if m.squads.hostile(m.squads.mine, Some(s.id)) { Color::srgb(0.95, 0.35, 0.28) } else { INK }) })
        .chain(m.dens.dens.iter().filter(|d| d.is_usable()).map(|d| (d.mouth, Icon::Moon, INK)))
        .chain(pointer.mark.map(|at| (at, Icon::Target, AMBER)))
        .filter(|mark| dist(mark.0, w.game.me()) > AT_HOME_M)
        .collect();
}
