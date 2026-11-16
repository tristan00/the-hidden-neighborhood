//! Calls UI: the call wheel. You only ever *ask*; animals answer late, may mishear or forget, and the
//! better they trust you the better they do it. There is no direct control anywhere.
//!
//! Keys (read in `input.rs`): `1` warning, `2` come here, `3` escape route (towards where you face),
//! `4` send your most trusted nearby friend to scout ahead, `5` send them to food, `6` relay a scouting
//! request through the crew to a friend out of earshot. Each tier unlocks with neighbourhood cred
//! (signals: newcomer, directed requests: known face, relays: respected); the wheel shows what is locked.
//!
//! `plan_call` turns a choice into a sim `Command` (or says why it cannot); the sim then journals
//! everything that happens to the call, and a toast narrates it.

use bevy::prelude::*;
use sim::calls::{CallKind, Errand, SEND_MIN_TRUST, VOICE_M};
use sim::crew::CredTier;
use sim::map::Vec2 as MapVec2;
use sim::{Command, EventKind, Sim, World as SimWorld};

use super::style::*;
use crate::session::Session;

pub struct CallsUiPlugin;

impl Plugin for CallsUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CallToast>()
            .add_systems(Startup, spawn_panels)
            .add_systems(Update, (update_wheel, update_toast).chain());
    }
}

/// One slot of the call wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallChoice {
    Warning,
    Come,
    EscapeRoute,
    SendScout,
    SendForage,
    RelayScout,
}

impl CallChoice {
    pub const ALL: [CallChoice; 6] =
        [CallChoice::Warning, CallChoice::Come, CallChoice::EscapeRoute, CallChoice::SendScout, CallChoice::SendForage, CallChoice::RelayScout];

    pub fn key(self) -> &'static str {
        match self {
            CallChoice::Warning => "1",
            CallChoice::Come => "2",
            CallChoice::EscapeRoute => "3",
            CallChoice::SendScout => "4",
            CallChoice::SendForage => "5",
            CallChoice::RelayScout => "6",
        }
    }

    pub fn kind(self) -> CallKind {
        match self {
            CallChoice::Warning => CallKind::Warning,
            CallChoice::Come => CallKind::Come,
            CallChoice::EscapeRoute => CallKind::EscapeRoute,
            CallChoice::SendScout | CallChoice::RelayScout => CallKind::Send(Errand::Scout),
            CallChoice::SendForage => CallKind::Send(Errand::Forage),
        }
    }

    pub fn relayed(self) -> bool {
        self == CallChoice::RelayScout
    }

    pub fn label(self) -> &'static str {
        match self {
            CallChoice::Warning => "warning",
            CallChoice::Come => "come here",
            CallChoice::EscapeRoute => "escape route (where you face)",
            CallChoice::SendScout => "send a friend to scout ahead",
            CallChoice::SendForage => "send a friend to food",
            CallChoice::RelayScout => "relay: scout, through the crew",
        }
    }

    pub fn tier(self) -> CredTier {
        self.kind().tier(self.relayed())
    }
}

fn player(world: &SimWorld) -> Option<(MapVec2, MapVec2)> {
    world.shared.bodies.get(&world.shared.player).map(|b| (b.pos, b.heading))
}

fn dist(a: MapVec2, b: MapVec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn decimetres(p: MapVec2) -> (i32, i32) {
    ((p.x * 10.0).round() as i32, (p.y * 10.0).round() as i32)
}

/// Turn a choice into the command to send. `Err` says why the call cannot be made (shown to the player).
pub fn plan_call(sim: &Sim, choice: CallChoice) -> Result<Command, String> {
    let world = sim.world();
    let map = sim.map();
    let (me, heading) = player(world).ok_or("you are not on the map")?;
    let hour = world.shared.clock.hour();
    let ahead = |metres: f32| {
        MapVec2::new((me.x + heading.x * metres).clamp(0.5, map.width - 0.5), (me.y + heading.y * metres).clamp(0.5, map.height - 0.5))
    };
    let kind = choice.kind();
    let make = |who, place: Option<MapVec2>| {
        let (x_dm, y_dm) = place.map_or((0, 0), decimetres);
        Ok(Command::Call { kind, who, x_dm, y_dm, relay: choice.relayed() })
    };
    // Met, awake animals with where they are, nearest first.
    let mut friends: Vec<_> = world
        .modules
        .crew
        .animals
        .iter()
        .filter(|a| a.met && a.is_awake(hour))
        .filter_map(|a| world.shared.bodies.get(&a.id).map(|b| (a, dist(b.pos, me))))
        .collect();
    friends.sort_by(|x, y| x.1.total_cmp(&y.1).then(x.0.id.0.cmp(&y.0.id.0)));
    match choice {
        CallChoice::Warning | CallChoice::Come => make(None, None),
        CallChoice::EscapeRoute => make(None, Some(ahead(15.0))),
        CallChoice::SendScout | CallChoice::SendForage => {
            // The most trusting friend in earshot.
            let pick = friends
                .iter()
                .filter(|(_, d)| *d <= VOICE_M)
                .max_by(|x, y| x.0.trust.total_cmp(&y.0.trust).then(y.1.total_cmp(&x.1)))
                .ok_or("no animal you have met is within earshot")?;
            let a = pick.0;
            if choice == CallChoice::SendScout {
                return make(Some(a.id), Some(ahead(20.0)));
            }
            let diet = &a.def().diet;
            let spot = world
                .modules
                .crew
                .spots
                .iter()
                .filter(|s| s.items.iter().any(|d| diet.contains(d)))
                .min_by(|x, y| dist(x.pos, me).total_cmp(&dist(y.pos, me)))
                .ok_or_else(|| format!("{} knows of nowhere to eat", a.name))?;
            make(Some(a.id), Some(spot.pos))
        }
        CallChoice::RelayScout => {
            let pick = friends
                .iter()
                .filter(|(a, d)| *d > VOICE_M && a.trust >= SEND_MIN_TRUST)
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .ok_or("no friend you trust is out of earshot to relay to")?;
            make(Some(pick.0.id), Some(ahead(20.0)))
        }
    }
}

/// The call wheel's lines: what each key does and whether it is unlocked.
pub fn wheel_lines(world: &SimWorld) -> Vec<String> {
    let tier = world.modules.crew.tier();
    let mut v = vec!["Calls: you ask, they decide".to_string()];
    for c in CallChoice::ALL {
        let need = c.tier();
        if tier >= need {
            v.push(format!("[{}] {}", c.key(), c.label()));
        } else {
            v.push(format!("[{}] {}  (locked: need {})", c.key(), c.label(), need.name()));
        }
    }
    let flying = world.modules.calls.in_flight();
    if flying > 0 {
        v.push(format!("{flying} call(s) on their way"));
    }
    v
}

/// A toast for journal events about calls.
pub fn event_note(world: &SimWorld, kind: &EventKind) -> Option<String> {
    let name = |id: &sim::EntityId| world.modules.crew.animal(*id).map_or("someone".to_string(), |a| a.name.clone());
    match kind {
        EventKind::CallMade { recipients, relayed, hops, kind, .. } => Some(if *relayed {
            format!("You pass your call on through the crew ({} animal(s) on the way).", hops)
        } else if *recipients == 0 {
            "Nobody was in earshot.".to_string()
        } else if kind.is_directed() {
            "Your call carries to them.".to_string()
        } else {
            format!("Your call carries to {recipients} animal(s).")
        }),
        EventKind::CallFailed { why } => Some(why.note()),
        EventKind::CallLost { at } => Some(format!("{} did not pass your call on.", name(at))),
        EventKind::CallReceived { who, kind, outcome, delay_ticks, .. } => Some(format!(
            "{} {} ({}, {:.1} s later).",
            name(who),
            outcome.name(),
            kind.name(),
            *delay_ticks as f32 / sim::TICKS_PER_SECOND as f32
        )),
        EventKind::CallDone { who, kind, .. } => Some(format!("{} did it: {}.", name(who), kind.name())),
        EventKind::CallDropped { who, why, .. } => Some(format!("{} {}.", name(who), why.name())),
        EventKind::ScoutReport { who, people, dogs } => {
            Some(format!("{} saw {} {} and {} {}.", name(who), people, if *people == 1 { "person" } else { "people" }, dogs, if *dogs == 1 { "dog" } else { "dogs" }))
        }
        _ => None,
    }
}

#[derive(Component)]
struct WheelText;
#[derive(Component)]
struct ToastPanel;
#[derive(Component)]
struct ToastText;

#[derive(Resource, Default)]
struct CallToast {
    seen: usize,
    note: Option<(String, f32)>,
}

fn spawn_panels(mut commands: Commands) {
    commands
        .spawn((Node { left: Val::Px(16.0), bottom: Val::Px(110.0), ..panel() }, BackgroundColor(PANEL_BG), panel_border()))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE, INK), WheelText));
        });
    commands
        .spawn((
            Node { left: Val::Percent(50.0), bottom: Val::Px(250.0), margin: UiRect::left(Val::Px(-260.0)), width: Val::Px(520.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            Visibility::Hidden,
            ToastPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE + 2.0, INK), ToastText));
        });
}

fn update_wheel(session: Res<Session>, mut q: Query<&mut Text, With<WheelText>>) {
    if let Ok(mut t) = q.single_mut() {
        **t = wheel_lines(session.sim().world()).join("\n");
    }
}

fn update_toast(
    session: Res<Session>,
    time: Res<Time>,
    mut toast: ResMut<CallToast>,
    mut text_q: Query<&mut Text, With<ToastText>>,
    mut vis: Query<&mut Visibility, With<ToastPanel>>,
) {
    let w = session.sim().world();
    let now = time.elapsed_secs();
    let start = toast.seen.min(w.shared.journal.len());
    for e in &w.shared.journal[start..] {
        if let Some(n) = event_note(w, &e.kind) {
            toast.note = Some((n, now + 5.0));
        }
    }
    toast.seen = w.shared.journal.len();
    let shown = toast.note.as_ref().filter(|(_, until)| now < *until).map(|(n, _)| n.clone());
    if let Ok(mut v) = vis.single_mut() {
        *v = if shown.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    }
    if let Ok(mut t) = text_q.single_mut() {
        **t = shown.unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::species::Species;
    use sim::SimConfig;

    fn sim() -> Sim {
        Sim::new(SimConfig { seed: 7, species: Species::Raccoon }, sim::map::test_map()).unwrap()
    }

    /// A sim at noon with a trusted, met, awake friend 10 m from the player and another 60 m away that is
    /// also trusted, a bird in between to relay, and the given cred.
    fn staged(cred: f32) -> (Sim, sim::EntityId, sim::EntityId) {
        let mut s = sim();
        let w = s.world_mut_unlogged();
        w.shared.clock = sim::clock::Clock { day: 1, tick_of_day: 12 * sim::clock::TICKS_PER_HOUR };
        w.modules.humans.humans.clear();
        w.modules.humans.pets.clear();
        w.modules.crew.cred = cred;
        let me = w.shared.bodies[&w.shared.player].pos;
        let awake: Vec<usize> = (0..w.modules.crew.animals.len()).filter(|&i| w.modules.crew.animals[i].is_awake(12)).collect();
        let bird = awake.iter().copied().find(|&i| w.modules.crew.animals[i].is_bird()).expect("a bird is awake at noon");
        let others: Vec<usize> = awake.iter().copied().filter(|&i| i != bird).collect();
        let (near_i, far_i) = (others[0], others[1]);
        for &i in &awake {
            w.modules.crew.animals[i].met = true;
            w.modules.crew.animals[i].trust = 0.95;
        }
        let at = |dx: f32| MapVec2::new(me.x + dx, me.y);
        let ids = [(near_i, 10.0), (bird, 25.0), (far_i, 80.0)];
        for (i, dx) in ids {
            let id = w.modules.crew.animals[i].id;
            w.shared.bodies.get_mut(&id).unwrap().pos = at(dx);
        }
        // Park the rest away.
        for (k, a) in w.modules.crew.animals.iter().enumerate() {
            if !ids.iter().any(|(i, _)| *i == k) {
                w.shared.bodies.get_mut(&a.id).unwrap().pos = MapVec2::new(3.0 + k as f32, 195.0);
            }
        }
        for &i in &[near_i, bird, far_i] {
            let a = &mut w.modules.crew.animals[i];
            a.activity = sim::crew::Activity::Idle;
        }
        let (n, f) = (w.modules.crew.animals[near_i].id, w.modules.crew.animals[far_i].id);
        (s, n, f)
    }

    fn journal(s: &Sim) -> Vec<EventKind> {
        s.world().shared.journal.iter().map(|e| e.kind.clone()).collect()
    }

    #[test]
    fn every_choice_has_a_key_label_and_tier() {
        let keys: Vec<_> = CallChoice::ALL.iter().map(|c| c.key()).collect();
        assert_eq!(keys, ["1", "2", "3", "4", "5", "6"]);
        assert_eq!(CallChoice::Warning.tier(), CredTier::Newcomer);
        assert_eq!(CallChoice::SendScout.tier(), CredTier::Known);
        assert_eq!(CallChoice::RelayScout.tier(), CredTier::Respected);
        for c in CallChoice::ALL {
            assert!(!c.label().is_empty());
        }
    }

    #[test]
    fn the_wheel_grows_with_cred() {
        let locked = |cred| {
            let (s, _, _) = staged(cred);
            wheel_lines(s.world()).iter().filter(|l| l.contains("locked")).count()
        };
        assert_eq!(locked(0.0), 6);
        assert_eq!(locked(12.0), 3);
        assert_eq!(locked(30.0), 1);
        assert_eq!(locked(60.0), 0);
    }

    #[test]
    fn each_tier_is_usable_from_the_client() {
        // Signals at newcomer, directed requests at known face, relays at respected: plan the command, send it,
        // and see the sim take it (a call made, nothing failed).
        for (cred, choices) in [
            (12.0, vec![CallChoice::Warning, CallChoice::Come, CallChoice::EscapeRoute]),
            (30.0, vec![CallChoice::SendScout, CallChoice::SendForage]),
            (60.0, vec![CallChoice::RelayScout]),
        ] {
            for choice in choices {
                let (mut s, _, _) = staged(cred);
                let cmd = plan_call(&s, choice).unwrap_or_else(|e| panic!("{choice:?} at cred {cred}: {e}"));
                s.step(&[cmd]).unwrap_or_else(|e| panic!("{choice:?}: sim rejected {cmd:?}: {e}"));
                let ev = journal(&s);
                assert!(!ev.iter().any(|k| matches!(k, EventKind::CallFailed { .. })), "{choice:?} at cred {cred}: {ev:?}");
                let made = ev.iter().find(|k| matches!(k, EventKind::CallMade { .. })).unwrap_or_else(|| panic!("{choice:?}: no call made"));
                assert!(event_note(s.world(), made).is_some());
                if choice.relayed() {
                    assert!(matches!(made, EventKind::CallMade { relayed: true, .. }), "{made:?}");
                }
            }
        }
    }

    #[test]
    fn locked_tiers_say_so_and_calls_are_heard_and_narrated() {
        let (mut s, near, _) = staged(12.0);
        let cmd = plan_call(&s, CallChoice::SendScout).unwrap();
        s.step(&[cmd]).unwrap();
        let w = s.world();
        let note = journal(&s).iter().find_map(|k| event_note(w, k)).expect("a note");
        assert!(note.contains("known face"), "{note}");
        // A signal is heard, with delay, and narrated.
        let cmd = plan_call(&s, CallChoice::Come).unwrap();
        for _ in 0..200 {
            s.step(&[]).ok();
        }
        s.step(&[cmd]).unwrap();
        for _ in 0..200 {
            s.step(&[]).unwrap();
        }
        let w = s.world();
        let heard = journal(&s).into_iter().find(|k| matches!(k, EventKind::CallReceived { who, .. } if *who == near));
        let heard = heard.expect("the near friend heard it");
        assert!(event_note(w, &heard).unwrap().contains(" s later"));
    }

    #[test]
    fn calls_that_cannot_be_planned_say_why() {
        let (s, _, _) = staged(60.0);
        // Nobody met in earshot: forget everyone.
        let mut s2 = s;
        for a in s2.world_mut_unlogged().modules.crew.animals.iter_mut() {
            a.met = false;
        }
        for c in [CallChoice::SendScout, CallChoice::SendForage, CallChoice::RelayScout] {
            let e = plan_call(&s2, c).unwrap_err();
            assert!(!e.is_empty());
        }
        assert!(plan_call(&s2, CallChoice::Warning).is_ok(), "signals need no friend");
    }
}
