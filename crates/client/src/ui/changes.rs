
use mechanics::{Event, EventKind};
use mechanics::dens::DenEvent;
use mechanics::sabotage::SabotageEvent;
use mechanics::schemes::SchemeEvent;

const SURNAMES: [&str; 24] = [
    "Hendersons", "Okafors", "Brannigans", "Patels", "Kowalskis", "Nguyens", "Fitzgeralds", "Moreaus", "Andersons", "Haddads", "Burkes",
    "Santoses", "Whitlocks", "Yamadas", "Papadopouloses", "Murphys", "Lindqvists", "Abernathys", "Chens", "Delacroixs", "Thompsons",
    "Osmans", "Rosenbergs", "Campbells",
];

pub fn household_name(household: usize) -> String {
    let base = SURNAMES[household % SURNAMES.len()];
    if household < SURNAMES.len() {
        format!("the {base}")
    } else {
        format!("the {base} at no. {}", household + 1)
    }
}

pub fn changes(events: &[Event], max: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for e in events {
        let line = match &e.kind {
            EventKind::DefenceAdded { household, place, defence } => {
                format!("{} put up {} at the {}", household_name(*household), defence.label(), place.label())
            }
            EventKind::Den(DenEvent::Discovered { household, .. }) => format!("{} found a den of yours", household_name(*household)),
            EventKind::Den(DenEvent::Cleared { method, .. }) => format!("a den of yours was cleared ({})", method.label()),
            EventKind::Scheme(SchemeEvent::Incident { household: Some(h), .. }) => {
                format!("{} saw the mess and will remember it", household_name(*h))
            }
            EventKind::Sabotage(SabotageEvent::Sweep { household }) => format!("pest control came round {}", household_name(*household)),
            EventKind::Sabotage(SabotageEvent::Meeting { attendees }) => format!("the street held a meeting ({attendees} came)"),
            EventKind::Sabotage(SabotageEvent::MovedOut { household, .. }) => format!("{} moved out", household_name(*household)),
            _ => continue,
        };
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    if lines.len() > max {
        let more = lines.len() - max;
        lines.truncate(max);
        lines.push(format!("and {more} more"));
    }
    lines
}

pub fn changes_text(events: &[Event]) -> String {
    let lines = changes(events, 5);
    if lines.is_empty() {
        return "The humans changed nothing. Yet.".to_string();
    }
    let mut s = String::from("Since you last slept, the humans:");
    for l in lines {
        s += &format!("\n  - {l}");
    }
    s
}
