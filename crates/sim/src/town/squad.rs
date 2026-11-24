//! Orders to the squad. In this dev level a squad member is perfectly obedient: it takes an order the tick it is
//! given and carries it out to the letter (trust, earshot and mishearing are the main game's `calls` module). The
//! town decides where a member wants to be ([`MateGoal`]); the client moves its body there with the same
//! controller the player's animal has.

use crate::map::Vec2;

use super::run::{Town, REACH_Z_M, TICKS_PER_SECOND};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// Stay close to the player.
    Follow,
    /// Wait at a spot, keeping still.
    Stay { at: Vec2 },
    /// Run to `lure_at`, call and show itself until someone gives chase, then run to `flee_to` (leading the chaser
    /// away) and lie low there until nobody is after it; then come back to the player.
    Decoy { lure_at: Vec2, flee_to: Vec2 },
}

/// Where a squad member wants to go this tick and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MateGoal {
    pub to: Vec2,
    pub run: bool,
    pub sneak: bool,
    /// Close enough: stand still.
    pub still: bool,
    /// What it is doing, for the HUD.
    pub doing: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    ToLure,
    Luring,
    Fleeing,
    LyingLow,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MateState {
    pub critter: u8,
    pub order: Order,
    pub phase: Phase,
    since: u64,
    next_call: u64,
    quiet_since: Option<u64>,
}

/// Arrived within this many metres of a goal.
const ARRIVE_M: f32 = 0.6;
/// Seconds between alarm calls while luring.
const CALL_EVERY_S: f32 = 1.5;
/// Seconds nobody must be after it before a decoy comes back.
const QUIET_S: f32 = 2.0;
/// A chaser this close sends a decoy on the ground running again.
const EVADE_M: f32 = 7.0;
/// A decoy lying low waits until nobody is this close.
const WATCH_M: f32 = 12.0;
/// A follower keeps about this far from the player.
const FOLLOW_M: f32 = 1.5;

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

impl MateState {
    pub fn new(critter: u8) -> MateState {
        MateState { critter, order: Order::Follow, phase: Phase::Idle, since: 0, next_call: 0, quiet_since: None }
    }

    pub fn take(&mut self, order: Order, tick: u64) {
        self.order = order;
        self.since = tick;
        self.phase = match order {
            Order::Decoy { .. } => Phase::ToLure,
            _ => Phase::Idle,
        };
        self.quiet_since = None;
        self.next_call = tick;
    }

    fn me(&self, town: &Town) -> Option<Vec2> {
        town.critters.iter().find(|c| c.id == self.critter).map(|c| c.pos)
    }

    /// Feet above the ground (up a fence or a tree: out of a person's reach).
    fn up(&self, town: &Town) -> f32 {
        town.critters.iter().find(|c| c.id == self.critter).map_or(0.0, |c| c.z_ground)
    }

    /// Advance the order. Returns (calls this tick, order finished this tick).
    pub fn step(&mut self, town: &Town) -> (bool, bool) {
        let Some(me) = self.me(town) else { return (false, false) };
        let tick = town.tick;
        let Order::Decoy { lure_at, flee_to } = self.order else { return (false, false) };
        let chased = town.chased_by(self.critter).is_some();
        match self.phase {
            Phase::ToLure => {
                if chased {
                    self.phase = Phase::Fleeing;
                } else if dist(me, lure_at) <= ARRIVE_M {
                    self.phase = Phase::Luring;
                    self.since = tick;
                }
                (false, false)
            }
            Phase::Luring => {
                if chased {
                    self.phase = Phase::Fleeing;
                    return (false, false);
                }
                let call = tick >= self.next_call;
                if call {
                    self.next_call = tick + (CALL_EVERY_S * TICKS_PER_SECOND as f32) as u64;
                }
                (call, false)
            }
            Phase::Fleeing => {
                // Arrived means up out of reach (on the fence top it ran for), or, where there is nothing to climb,
                // a few seconds at the spot.
                if dist(me, flee_to) <= ARRIVE_M {
                    let at = *self.quiet_since.get_or_insert(tick);
                    if self.up(town) > REACH_Z_M || (tick - at) as f32 / TICKS_PER_SECOND as f32 > 3.0 {
                        self.phase = Phase::LyingLow;
                        self.quiet_since = None;
                    }
                } else {
                    self.quiet_since = None;
                }
                (false, false)
            }
            Phase::LyingLow => {
                // Down only once nobody is after it or standing near (a person shooing it at the fence foot).
                let near = town.residents.iter().enumerate().any(|(r, s)| town.outdoors(r) && dist(s.pos, me) < WATCH_M);
                if chased || near {
                    self.quiet_since = None;
                    return (false, false);
                }
                let q = *self.quiet_since.get_or_insert(tick);
                if (tick - q) as f32 / TICKS_PER_SECOND as f32 >= QUIET_S {
                    self.order = Order::Follow;
                    self.phase = Phase::Idle;
                    return (false, true);
                }
                (false, false)
            }
            Phase::Idle => (false, false),
        }
    }

    /// On the ground with a chaser closing in: run straight away from them.
    fn evade(&self, town: &Town, me: Vec2) -> Option<MateGoal> {
        if self.up(town) > REACH_Z_M {
            return None;
        }
        let r = town.chased_by(self.critter)? as usize;
        let c = town.residents[r].pos;
        let d = dist(me, c);
        if d > EVADE_M {
            return None;
        }
        let away = Vec2::new((me.x - c.x) / d.max(1e-3), (me.y - c.y) / d.max(1e-3));
        Some(MateGoal { to: Vec2::new(me.x + away.x * 8.0, me.y + away.y * 8.0), run: true, sneak: false, still: false, doing: "running off" })
    }

    pub fn goal(&self, town: &Town) -> MateGoal {
        let me = self.me(town).unwrap_or(Vec2::new(0.0, 0.0));
        let player = town.critters.iter().find(|c| c.id == 0).map_or(me, |c| c.pos);
        let still = |to: Vec2, doing| MateGoal { to, run: false, sneak: false, still: true, doing };
        match (self.order, self.phase) {
            (Order::Decoy { lure_at, .. }, Phase::ToLure) => MateGoal { to: lure_at, run: true, sneak: false, still: false, doing: "running in to draw them off" },
            (Order::Decoy { lure_at, .. }, Phase::Luring) => {
                // Showing itself: small hops on the spot are a walk to the spot.
                if dist(me, lure_at) > ARRIVE_M {
                    MateGoal { to: lure_at, run: false, sneak: false, still: false, doing: "calling" }
                } else {
                    still(lure_at, "calling")
                }
            }
            (Order::Decoy { flee_to, .. }, Phase::Fleeing) => {
                // On to the flee point, unless that is back toward a chaser closing in: then straight away from them.
                let to_flee = Vec2::new(flee_to.x - me.x, flee_to.y - me.y);
                match self.evade(town, me) {
                    Some(g) if (g.to.x - me.x) * to_flee.x + (g.to.y - me.y) * to_flee.y < 0.2 * 8.0 * to_flee.x.hypot(to_flee.y) => g,
                    _ => MateGoal { to: flee_to, run: true, sneak: false, still: false, doing: "leading the chase away" },
                }
            }
            (Order::Decoy { .. }, Phase::LyingLow) => match self.evade(town, me) {
                Some(g) => g,
                None => still(me, "lying low"),
            },
            (Order::Stay { at }, _) => {
                if dist(me, at) > ARRIVE_M {
                    MateGoal { to: at, run: false, sneak: false, still: false, doing: "going to wait" }
                } else {
                    still(at, "waiting")
                }
            }
            _ => {
                if dist(me, player) > FOLLOW_M * 2.0 {
                    MateGoal { to: player, run: dist(me, player) > 8.0, sneak: dist(me, player) <= 8.0, still: false, doing: "following" }
                } else {
                    still(me, "following")
                }
            }
        }
    }
}
