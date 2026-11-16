//! "What the humans changed": the part of the den summary card that lists how the neighbourhood
//! answered since you last slept (a brick on the bin lid, a new motion light, pest control, a
//! neighbourhood meeting). Pure functions over the sim journal; households get a stable surname so
//! the notes read like the player's own handwritten log ("the Hendersons put a brick on the bin lid").

use sim::core::{Event, EventKind};
use sim::dens::DenEvent;
use sim::sabotage::SabotageEvent;
use sim::schemes::SchemeEvent;

const SURNAMES: [&str; 24] = [
    "Hendersons", "Okafors", "Brannigans", "Patels", "Kowalskis", "Nguyens", "Fitzgeralds", "Moreaus", "Andersons", "Haddads", "Burkes",
    "Santoses", "Whitlocks", "Yamadas", "Papadopouloses", "Murphys", "Lindqvists", "Abernathys", "Chens", "Delacroixs", "Thompsons",
    "Osmans", "Rosenbergs", "Campbells",
];

/// The household's name as the player writes it: "the Hendersons". Stable for a household index.
pub fn household_name(household: usize) -> String {
    let base = SURNAMES[household % SURNAMES.len()];
    if household < SURNAMES.len() {
        format!("the {base}")
    } else {
        format!("the {base} at no. {}", household + 1)
    }
}

/// One line per distinct thing the humans changed in `events`, in the order it happened (at most `max`
/// lines, then "and N more"). Empty when the humans did nothing.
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

/// The card section: "Since you last slept, the humans:" and one line each, or a calm line when nothing changed.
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

#[cfg(test)]
mod tests {
    use super::*;
    use sim::humans::defence::{Defence, Place};

    fn ev(kind: EventKind) -> Event {
        Event { tick: 0, kind }
    }

    #[test]
    fn households_have_stable_distinct_names() {
        assert_eq!(household_name(0), household_name(0));
        let names: std::collections::BTreeSet<_> = (0..60).map(household_name).collect();
        assert_eq!(names.len(), 60);
    }

    #[test]
    fn card_lists_what_the_humans_changed_once_each() {
        let d = EventKind::DefenceAdded { household: 0, place: Place::Bin, defence: Defence::BinBrick };
        let events = vec![ev(d.clone()), ev(EventKind::Ate { kind: sim::survival::FoodKind::Bin }), ev(d), ev(EventKind::Sabotage(SabotageEvent::Meeting { attendees: 4 }))];
        let text = changes_text(&events);
        assert!(text.contains("the Hendersons put up a brick on the bin lid at the bin"), "{text}");
        assert_eq!(text.matches("brick").count(), 1);
        assert!(text.contains("meeting"));
        assert_eq!(changes_text(&[]), "The humans changed nothing. Yet.");
    }

    #[test]
    fn long_lists_are_cut_with_a_count() {
        let events: Vec<Event> = (0..9).map(|h| ev(EventKind::Sabotage(SabotageEvent::Sweep { household: h }))).collect();
        let lines = changes(&events, 5);
        assert_eq!(lines.len(), 6);
        assert_eq!(lines[5], "and 4 more");
    }
}
