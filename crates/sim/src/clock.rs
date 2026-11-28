
use crate::core::hash::{Hasher, StateHash};
use crate::core::SimError;

pub const TICKS_PER_HOUR: u32 = 72_000;
pub const TICKS_PER_DAY: u32 = TICKS_PER_HOUR * 24;
pub const SUNSET_HOUR: u32 = 20;
pub const SUNRISE_HOUR: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveHours {
    start: u32,
    end: u32,
}

impl ActiveHours {
    pub fn new(start: u32, end: u32) -> Result<ActiveHours, SimError> {
        if start >= 24 || end >= 24 || start == end {
            return Err(SimError::InvalidCommand(format!(
                "active hours need distinct hours below 24, got {start}..{end}"
            )));
        }
        Ok(ActiveHours { start, end })
    }
    pub fn start_hour(&self) -> u32 {
        self.start
    }
    pub fn end_hour(&self) -> u32 {
        self.end
    }
    pub fn contains_hour(&self, hour: u32) -> bool {
        if self.start < self.end {
            hour >= self.start && hour < self.end
        } else {
            hour >= self.start || hour < self.end
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clock {
    pub day: u32,
    pub tick_of_day: u32,
}

impl Clock {
    pub fn at_seconds(seconds: u32) -> Clock {
        let s = seconds % 86_400;
        Clock { day: 1 + seconds / 86_400, tick_of_day: s * (TICKS_PER_HOUR / 3600) }
    }

    pub fn seconds_of_day(&self) -> u32 {
        self.tick_of_day / (TICKS_PER_HOUR / 3600)
    }

    pub fn starting_at_hour(hour: u32) -> Clock {
        assert!(hour < 24);
        Clock { day: 1, tick_of_day: hour * TICKS_PER_HOUR }
    }

    pub fn advance(&mut self) {
        self.tick_of_day += 1;
        if self.tick_of_day >= TICKS_PER_DAY {
            self.tick_of_day = 0;
            self.day += 1;
        }
    }

    pub fn hour(&self) -> u32 {
        self.tick_of_day / TICKS_PER_HOUR
    }

    pub fn hour_f32(&self) -> f32 {
        self.tick_of_day as f32 / TICKS_PER_HOUR as f32
    }

    pub fn is_night(&self) -> bool {
        let h = self.hour();
        h >= SUNSET_HOUR || h < SUNRISE_HOUR
    }

    pub fn is_active(&self, hours: ActiveHours) -> bool {
        hours.contains_hour(self.hour())
    }

    pub fn ticks_until_active(&self, hours: ActiveHours) -> u32 {
        if self.is_active(hours) {
            return 0;
        }
        let start = hours.start_hour() * TICKS_PER_HOUR;
        (start + TICKS_PER_DAY - self.tick_of_day) % TICKS_PER_DAY
    }

    pub fn skip_to_active(&mut self, hours: ActiveHours) -> u32 {
        let n = self.ticks_until_active(hours);
        let total = self.tick_of_day + n;
        self.day += total / TICKS_PER_DAY;
        self.tick_of_day = total % TICKS_PER_DAY;
        n
    }
}

impl StateHash for Clock {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u32(self.day);
        h.write_u32(self.tick_of_day);
    }
}
