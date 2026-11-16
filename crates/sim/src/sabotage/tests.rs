use super::*;
use crate::clock::Clock;
use crate::core::command::Command;
use crate::dens::DenState;
use crate::map::test_map;
use crate::species::Species;
use crate::step::{Sim, SimConfig};

fn sim() -> Sim {
    Sim::new(SimConfig { seed: 11, species: Species::Raccoon }, test_map()).unwrap()
}

fn goto(sim: &mut Sim, p: Vec2) {
    let w = sim.world_mut();
    let id = w.shared.player;
    w.shared.bodies.get_mut(&id).unwrap().pos = p;
    w.modules.humans.prev_player = Some(p);
}

fn goto_home(sim: &mut Sim, i: usize) {
    let p = home_pos(sim, i);
    goto(sim, p);
}

fn set_clock(sim: &mut Sim, day: u32, hour: u32) {
    sim.world_mut().shared.clock = Clock { day, tick_of_day: hour * TICKS_PER_HOUR };
}

fn st(sim: &Sim) -> &SabotageState {
    &sim.world().modules.sabotage
}

fn events(sim: &Sim) -> Vec<SabotageEvent> {
    sim.world()
        .shared
        .journal
        .iter()
        .filter_map(|e| if let EventKind::Sabotage(s) = &e.kind { Some(s.clone()) } else { None })
        .collect()
}

fn home_pos(sim: &Sim, i: usize) -> Vec2 {
    sim.world().modules.humans.households[i].center
}

/// One evening of mischief at household `i`: every scheme once (noise only works after dark, so the
/// clock is put at 22:00). Stops early if the household gives up.
fn evening(sim: &mut Sim, day: u32, i: usize) {
    // A day has passed since the last evening's schemes (the tick count is not tied to the staged clock).
    sim.world_mut().shared.tick += 2 * COOLDOWN_TICKS;
    set_clock(sim, day, 22);
    goto_home(sim, i);
    for kind in SabotageKind::ALL {
        if !st(sim).homes[i].is_resident() {
            break;
        }
        sim.step(&[Command::Sabotage { kind, household: i as u32 }]).unwrap();
    }
}

/// Evenings of sabotage, each followed by a new morning, until household `i` leaves. Returns the next day.
fn drive_out(s: &mut Sim, i: usize, mut day: u32) -> u32 {
    while st(s).homes[i].is_resident() {
        assert!(day < 60, "household {i} never left; tolerance {}", st(s).homes[i].tolerance);
        evening(s, day, i);
        day += 1;
        set_clock(s, day, 8);
        s.step(&[]).unwrap();
    }
    day
}

#[test]
fn repeated_sabotage_drives_a_household_out_and_its_home_overgrows() {
    let mut s = sim();
    let i = 0;
    let (people, pets) = {
        let h = &s.world().modules.humans;
        (
            h.humans.iter().filter(|p| p.household == i).count() as u32,
            h.pets.iter().filter(|p| p.household == i).count() as u32,
        )
    };
    assert!(people > 0);
    assert!(st(&s).homes[i].tolerance > 0);
    let day = drive_out(&mut s, i, 5);
    assert_eq!(st(&s).homes[i].tolerance, 0);
    assert!(matches!(st(&s).homes[i].status, Status::Left { .. }));
    // They left, with their pets, unharmed.
    assert!(events(&s).contains(&SabotageEvent::MovedOut { household: i, people, pets }));
    let h = &s.world().modules.humans;
    assert!(h.humans.iter().all(|p| p.household != i) && h.pets.iter().all(|p| p.household != i));
    // The home is a den nobody can discover or clear.
    let den = s.world().modules.dens.dens.iter().find(|d| d.pos == home_pos(&s, i)).expect("home became a den");
    assert_eq!((den.state, den.household), (DenState::Owned, None));
    let first_radius = den.territory_radius().unwrap();
    assert!(!st(&s).is_overgrown(i, s.world().shared.clock.day), "not overgrown the day they leave");
    // Days pass: it overgrows and its territory spreads.
    for d in 0..10 {
        set_clock(&mut s, day + d, 9);
        s.step(&[]).unwrap();
    }
    let today = s.world().shared.clock.day;
    assert!(st(&s).is_overgrown(i, today));
    let den = s.world().modules.dens.dens.iter().find(|d| d.pos == home_pos(&s, i)).unwrap();
    assert_eq!(den.state, DenState::Owned, "never discovered or cleared");
    assert!(den.territory_radius().unwrap() > first_radius, "territory spreads");
    let c = home_pos(&s, i);
    let (cx, cy) = ((c.x / crate::dens::CELL_M) as i32, (c.y / crate::dens::CELL_M) as i32);
    let cells = s.world().modules.dens.territory(s.map());
    assert!(cells.iter().any(|t| (t.cx, t.cy) == (cx, cy)), "the home's cell is territory");
    assert!(events(&s).iter().any(|e| matches!(e, SabotageEvent::Overgrown { household, .. } if *household == i)));
}

#[test]
fn humans_counter_escalate_with_sweeps_and_a_meeting() {
    let mut s = sim();
    let n = s.world().modules.humans.households.len();
    assert!(n >= 2, "test map has several households");
    set_clock(&mut s, 5, 22);
    for i in 0..2 {
        goto_home(&mut s, i);
        for kind in [SabotageKind::GnawLights, SabotageKind::DigLawn, SabotageKind::BlockDrain] {
            s.step(&[Command::Sabotage { kind, household: i as u32 }]).unwrap();
        }
    }
    let before: Vec<u32> = (0..2).map(|i| st(&s).homes[i].tolerance).collect();
    assert_eq!(st(&s).street_incidents, 6);
    // Next morning: pest control sweeps both homes and the street meets.
    set_clock(&mut s, 6, 8);
    s.step(&[]).unwrap();
    let ev = events(&s);
    for i in 0..2 {
        assert!(ev.contains(&SabotageEvent::Sweep { household: i }), "sweep at {i}");
        assert!(st(&s).homes[i].tolerance > before[i], "patience restored");
        assert_eq!(st(&s).homes[i].nests, 0);
        assert!(st(&s).homes[i].watch >= 2, "sweep and meeting raise vigilance");
    }
    assert!(ev.iter().any(|e| matches!(e, SabotageEvent::Meeting { attendees } if *attendees as usize == n)));
    assert_eq!(st(&s).meetings, 1);
    assert_eq!(st(&s).street_incidents, 0);
    // The same scheme now does less damage.
    assert!(st(&s).damage_for(0, SabotageKind::AtticNest) < SabotageKind::AtticNest.damage());
    // A sweep clears the nest.
    set_clock(&mut s, 6, 22);
    goto_home(&mut s, 0);
    s.step(&[Command::Sabotage { kind: SabotageKind::AtticNest, household: 0 }]).unwrap();
    assert_eq!(st(&s).homes[0].nests, 1);
}

#[test]
fn a_second_meeting_waits_out_the_gap() {
    let mut s = sim();
    evening(&mut s, 5, 0);
    set_clock(&mut s, 6, 8);
    s.step(&[]).unwrap();
    assert_eq!(st(&s).meetings, 1);
    // More trouble the same night; the next morning is inside the gap: no second meeting yet.
    set_clock(&mut s, 6, 22);
    goto_home(&mut s, 1);
    for kind in SabotageKind::ALL {
        s.step(&[Command::Sabotage { kind, household: 1 }]).unwrap();
        if !st(&s).homes[1].is_resident() {
            break;
        }
    }
    set_clock(&mut s, 6 + MEETING_GAP_DAYS - 1, 8);
    s.step(&[]).unwrap();
    assert_eq!(st(&s).meetings, 1, "no meeting inside the gap");
    set_clock(&mut s, 6 + MEETING_GAP_DAYS, 8);
    s.step(&[]).unwrap();
    assert_eq!(st(&s).meetings, 2, "the street meets again once the gap has passed");
}

#[test]
fn bad_sabotage_commands_fail_with_explicit_errors_and_change_nothing() {
    let mut s = sim();
    let kind = SabotageKind::GnawLights;
    // Out of reach.
    goto(&mut s, Vec2::new(0.5, 0.5));
    assert!(dist(Vec2::new(0.5, 0.5), home_pos(&s, 0)) > REACH);
    let h0 = s.state_hash();
    let e = s.step(&[Command::Sabotage { kind, household: 0 }]).unwrap_err();
    assert!(matches!(&e, SimError::InvalidCommand(m) if m.contains("get within")), "{e:?}");
    assert_eq!(s.state_hash(), h0, "a rejected command changes nothing");
    assert!(matches!(s.step(&[Command::Sabotage { kind, household: 999 }]), Err(SimError::InvalidCommand(_))));
    goto_home(&mut s, 0);
    // Night noise needs the dark.
    set_clock(&mut s, 5, 12);
    let e = s.step(&[Command::Sabotage { kind: SabotageKind::NightNoise, household: 0 }]).unwrap_err();
    assert!(matches!(&e, SimError::InvalidCommand(m) if m.contains("after dark")), "{e:?}");
    // Cooldown.
    s.step(&[Command::Sabotage { kind, household: 0 }]).unwrap();
    let e = s.step(&[Command::Sabotage { kind, household: 0 }]).unwrap_err();
    assert!(matches!(&e, SimError::InvalidCommand(m) if m.contains("wait")), "{e:?}");
    // Two in one tick.
    let e = s
        .step(&[
            Command::Sabotage { kind: SabotageKind::DigLawn, household: 0 },
            Command::Sabotage { kind: SabotageKind::BlockDrain, household: 0 },
        ])
        .unwrap_err();
    assert!(matches!(e, SimError::InvalidCommand(_)));
    // Takeover too early (with more than the holdouts left).
    if s.world().modules.humans.households.len() > HOLDOUTS {
        let e = s.step(&[Command::Takeover]).unwrap_err();
        assert!(matches!(&e, SimError::InvalidCommand(m) if m.contains("hold out")), "{e:?}");
    }
    // A household that left cannot be sabotaged again.
    s.world_mut().modules.sabotage.homes[0].status = Status::Left { day: 1 };
    set_clock(&mut s, 9, 22);
    let e = s.step(&[Command::Sabotage { kind: SabotageKind::DigLawn, household: 0 }]).unwrap_err();
    assert!(matches!(&e, SimError::InvalidCommand(m) if m.contains("already left")), "{e:?}");
}

#[test]
fn a_scripted_run_reaches_and_wins_the_takeover() {
    let mut s = sim();
    let n = s.world().modules.humans.households.len();
    let mut day = 5;
    // Drive households out until only the holdouts are left.
    for i in 0..n.saturating_sub(HOLDOUTS) {
        day = drive_out(&mut s, i, day);
    }
    assert!(st(&s).residents() <= HOLDOUTS);
    let last = (0..n).find(|&i| st(&s).homes[i].is_resident()).expect("a holdout remains");
    goto_home(&mut s, last);
    s.step(&[Command::Takeover]).unwrap();
    assert!(matches!(st(&s).takeover, Takeover::Underway { .. }));
    let mut ticks = 0;
    while !s.is_over() {
        s.step(&[]).unwrap();
        ticks += 1;
        assert!(ticks <= TAKEOVER_TICKS, "takeover never finished");
    }
    assert_eq!(st(&s).takeover, Takeover::Won);
    assert_eq!(st(&s).residents(), 0);
    assert!(events(&s).contains(&SabotageEvent::TakeoverWon));
    let end = s.world().modules.survival.ended.as_ref().unwrap();
    assert_eq!(end.outcome, crate::survival::RunOutcome::Takeover);
    assert_eq!(s.step(&[]), Err(SimError::RunOver));
}

#[test]
fn takeover_stalls_while_the_player_is_away() {
    let mut s = sim();
    let n = s.world().modules.humans.households.len();
    for i in HOLDOUTS..n {
        s.world_mut().modules.sabotage.homes[i].status = Status::Left { day: 1 };
    }
    goto_home(&mut s, 0);
    s.step(&[Command::Takeover]).unwrap();
    let far = Vec2::new(s.map().width - 0.5, s.map().height - 0.5);
    let remaining: Vec<usize> = (0..n).filter(|&i| st(&s).homes[i].is_resident()).collect();
    if remaining.iter().all(|&i| dist(far, home_pos(&s, i)) > TAKEOVER_RADIUS) {
        goto(&mut s, far);
        let p0 = st(&s).takeover;
        for _ in 0..50 {
            s.step(&[]).unwrap();
        }
        assert_eq!(st(&s).takeover, p0, "no progress without the player nearby");
    }
}

#[test]
fn sabotage_commands_round_trip_through_the_log() {
    use crate::core::log::{ActionLog, Recorder};
    let mut rec = Recorder::new(sim()).unwrap();
    rec.step(&[]).unwrap();
    let mut text = rec.log().to_text();
    text.insert_str(text.find("\nh ").unwrap() + 1, "c 0 sabotage lawn 0\nc 0 takeover\n");
    let log = ActionLog::parse(&text).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(log.commands.iter().any(|(_, c)| *c == Command::Sabotage { kind: SabotageKind::DigLawn, household: 0 }));
    assert!(log.commands.iter().any(|(_, c)| *c == Command::Takeover));
    let again = ActionLog::parse(&log.to_text()).unwrap();
    assert_eq!(again.commands, log.commands);
    assert!(ActionLog::parse(&text.replace("sabotage lawn", "sabotage sharpen")).is_err());
}

// ----- nothing ever harms a human or a pet ---------------------------------------------------------------

/// Word starts that would describe hurting somebody. None may appear in what the player reads or in the
/// module's code (comments aside: the contract text says what is *not* done).
const HARM_WORDS: [&str; 14] = [
    "poison", "kill", "hurt", "bite", "attack", "injur", "wound", "trap", "harm", "sting", "scratch", "maul", "bleed", "slay",
];

fn assert_gentle(text: &str) {
    for token in text.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
        for w in HARM_WORDS {
            assert!(!token.starts_with(w), "{w:?} in {text:?}");
        }
    }
}

#[test]
fn no_sabotage_text_or_code_mentions_harming_anyone() {
    for k in SabotageKind::ALL {
        assert_gentle(k.label());
        assert_gentle(k.blurb());
        assert_gentle(k.word());
        assert!(k.damage() > 0, "every scheme costs patience, nothing else");
    }
    let src = include_str!("../sabotage.rs");
    let code = src.split("#[cfg(test)]").next().unwrap();
    for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
        assert_gentle(line);
    }
    // The client's sabotage panel is held to the same standard.
    let ui = include_str!("../../../client/src/ui/sabotage.rs");
    for line in ui.split("#[cfg(test)]").next().unwrap().lines().filter(|l| !l.trim_start().starts_with("//")) {
        assert_gentle(line);
    }
}

#[test]
fn sabotage_and_the_replies_never_hurt_a_person_or_pet() {
    let mut s = sim();
    let n = s.world().modules.humans.households.len();
    let health0 = s.world().modules.survival.health;
    let (people0, pets0) = {
        let h = &s.world().modules.humans;
        (h.humans.len(), h.pets.len())
    };
    let mut day = 5;
    for i in 0..n {
        day = drive_out(&mut s, i, day);
    }
    assert_eq!(st(&s).residents(), 0);
    // Everyone left, and every person and pet is accounted for as leaving.
    let (mut people, mut pets) = (0, 0);
    for e in events(&s) {
        if let SabotageEvent::MovedOut { people: a, pets: b, .. } = e {
            people += a as usize;
            pets += b as usize;
        }
    }
    assert_eq!((people, pets), (people0, pets0), "everyone left together with their pets");
    // The player was never caught, ill or hurt; sweeps and meetings only touch tolerance and watch.
    for e in &s.world().shared.journal {
        assert!(
            !matches!(e.kind, EventKind::PlayerCaught { .. } | EventKind::Captured { .. } | EventKind::AilmentGained { .. }),
            "{e:?}"
        );
    }
    assert!(s.world().modules.survival.health >= health0 - 0.2);
}

#[test]
fn sabotage_state_is_hashed_and_deterministic() {
    let run = || {
        let mut s = sim();
        goto_home(&mut s, 0);
        set_clock(&mut s, 5, 22);
        let mut hs = Vec::new();
        for kind in SabotageKind::ALL {
            hs.push(s.step(&[Command::Sabotage { kind, household: 0 }]).unwrap());
        }
        set_clock(&mut s, 6, 8);
        hs.push(s.step(&[]).unwrap());
        hs
    };
    let (a, b) = (run(), run());
    assert_eq!(a, b);
    assert!(a.windows(2).all(|w| w[0] != w[1]), "each step changes the hash");
}

#[test]
fn the_won_takeover_gives_a_rewilded_map_and_a_flyover() {
    use super::epilogue::{ending_note, flyover, rewilded, FLYOVER_SECONDS};
    let mut s = sim();
    assert!(rewilded(&s).is_none(), "no epilogue before the end");
    let n = s.world().modules.humans.households.len();
    let mut day = 5;
    for i in 0..n.saturating_sub(HOLDOUTS) {
        day = drive_out(&mut s, i, day);
    }
    let last = (0..n).find(|&i| st(&s).homes[i].is_resident()).unwrap();
    goto_home(&mut s, last);
    s.step(&[Command::Takeover]).unwrap();
    while !s.is_over() {
        s.step(&[]).unwrap();
    }
    let r = rewilded(&s).expect("epilogue after the takeover");
    assert_eq!(r.homes.len(), n, "every home stands empty");
    assert!(!r.cells.is_empty(), "territory has spread");
    assert!(ending_note(&s).is_none());
    let (a, b) = (flyover(s.map(), 0.0), flyover(s.map(), FLYOVER_SECONDS));
    assert!(b.eye.2 > a.eye.2, "the flyover rises");
    assert_eq!(flyover(s.map(), 1e9), b);
    assert_eq!(flyover(s.map(), f32::NAN), a);
}

#[test]
fn a_season_ending_without_takeover_has_its_own_ending() {
    use super::epilogue::{ending_note, rewilded};
    let mut s = sim();
    drive_out(&mut s, 0, 5);
    set_clock(&mut s, 61, 12);
    s.step(&[]).unwrap();
    let end = s.world().modules.survival.ended.as_ref().expect("season over");
    assert_eq!(end.outcome, crate::survival::RunOutcome::SeasonComplete);
    assert!(rewilded(&s).is_none(), "no rewilded flyover without a takeover");
    let note = ending_note(&s).expect("a season note");
    assert!(note.contains("holding out") || note.contains("unmoved") || note.contains("empty"), "{note}");
}
