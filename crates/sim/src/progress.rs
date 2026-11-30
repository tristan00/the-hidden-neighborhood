use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Streets,
    Yards,
    Doors,
    Rooms,
    People,
    Replay,
    World,
    Window,
}

impl Phase {
    pub const ALL: [Phase; 8] = [Phase::Streets, Phase::Yards, Phase::Doors, Phase::Rooms, Phase::People, Phase::Replay, Phase::World, Phase::Window];
}

type Sink = Box<dyn Fn(Phase, f32)>;

thread_local! {
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
}

pub fn listen(sink: impl Fn(Phase, f32) + 'static) {
    SINK.set(Some(Box::new(sink)));
}

pub fn at(phase: Phase, share: f32) {
    SINK.with_borrow(|s| {
        if let Some(s) = s {
            s(phase, share);
        }
    });
}
