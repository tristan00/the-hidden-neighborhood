use sim::map::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventKind {
    Ate,
    Drank,
    Opened { thing: u32 },
    Knocked { thing: u32 },
    Grabbed { is_mat: bool },
    Dropped { is_mat: bool, at: Vec2 },
    Chattered,
    Defended(sim::humans::DefenseKind),
    Swiped { hit: bool, counter: bool },
    Greeted,
    Hurt { heavy: bool },
    TakenIndoor { kg: f32 },
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub tick: u64,
    pub kind: EventKind,
}
