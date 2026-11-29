use std::collections::BTreeMap;

use crate::crew::dist;
use crate::squad::{Loc, SquadEvent, SquadsState};
use crate::survival::SurvivalState;
use crate::world::Shared;
use crate::{Event, EventKind};
use sim::map::Vec2;

pub const CELL_M: f32 = 30.0;
pub const REFRESH_TICKS: u64 = 200;
pub const HOLD_DAYS: u32 = 2;
const HQ: (f32, f32) = (3.0, 90.0);
const OUTPOST: (f32, f32) = (2.0, 60.0);
const POINT: (f32, f32) = (2.0, 60.0);
const SOURCE: (f32, f32) = (1.0, 60.0);
const PRESENCE: (f32, f32) = (0.5, 30.0);
const TAKEN_RELATION: f32 = -0.05;

pub fn cell(p: Vec2) -> (i32, i32) {
    ((p.x / CELL_M).floor() as i32, (p.y / CELL_M).floor() as i32)
}

impl SquadsState {
    pub fn hold(&mut self, shared: &mut Shared, squad: u32, loc: Loc) {
        let before = self.holds.insert(loc, (squad, shared.clock.day)).map(|h| h.0);
        if before == Some(squad) {
            return;
        }
        let tick = shared.tick;
        shared.journal.push(Event { tick, kind: EventKind::Squad(SquadEvent::Held { squad, loc }) });
        if let Some(other) = before.filter(|o| !self.allied(*o, squad)) {
            self.relate(shared, squad, other, TAKEN_RELATION);
        }
    }

    pub fn loc_pos(&self, survival: &SurvivalState, loc: Loc) -> Option<Vec2> {
        match loc {
            Loc::Source(i) => survival.food.get(i as usize).map(|f| f.pos),
            Loc::Point(i) => self.points.get(i as usize).copied(),
        }
    }

    pub fn dominant(&self, p: Vec2) -> Option<(u32, f32)> {
        self.influence.get(&cell(p)).copied()
    }
}

pub fn refresh(state: &mut SquadsState, shared: &sim::Shared, survival: &SurvivalState) {
    let day = shared.clock.day;
    state.holds.retain(|_, (_, held)| day <= *held + HOLD_DAYS);
    let mut field: BTreeMap<(i32, i32), BTreeMap<u32, f32>> = BTreeMap::new();
    let mut add = |at: Vec2, squad: u32, (weight, radius): (f32, f32)| {
        let (c, r) = (cell(at), (radius / CELL_M).ceil() as i32);
        for cy in c.1 - r..=c.1 + r {
            for cx in c.0 - r..=c.0 + r {
                let centre = Vec2::new((cx as f32 + 0.5) * CELL_M, (cy as f32 + 0.5) * CELL_M);
                let w = weight * (1.0 - dist(centre, at) / radius);
                if w > 0.0 {
                    *field.entry((cx, cy)).or_default().entry(squad).or_insert(0.0) += w;
                }
            }
        }
    };
    for s in state.squads.iter().filter(|s| s.is_live()) {
        add(s.hq, s.id, HQ);
        for o in &s.outposts {
            add(*o, s.id, OUTPOST);
        }
        for m in &s.members {
            if let Some(b) = shared.bodies.get(m) {
                add(b.pos, s.id, PRESENCE);
            }
        }
    }
    for (loc, (squad, _)) in &state.holds {
        if let Some(p) = state.loc_pos(survival, *loc) {
            add(p, *squad, if matches!(loc, Loc::Point(_)) { POINT } else { SOURCE });
        }
    }
    state.influence = field
        .into_iter()
        .filter_map(|(c, by)| {
            let mut v: Vec<(u32, f32)> = by.into_iter().collect();
            v.sort_by(|a, b| b.1.total_cmp(&a.1));
            v.first().map(|top| (c, (top.0, top.1 - v.get(1).map_or(0.0, |x| x.1))))
        })
        .collect();
}
