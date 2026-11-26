//! What phase 2 of the map generation (`mapgen::gamify`) hands the town: properties and what stands on them, the
//! people with every step of their week already worked out (paths walked, routes driven, when to sit down and where
//! to look), cars, garage doors, the things an animal can meddle with, and the grids the people walk and see over.
//! Nothing here is decided at run time; the sim (`crate::humans`) only carries it out and reacts to the animals.

use crate::map::Vec2;

use super::grid::WalkGrid;

/// Seconds in a day.
pub const DAY_S: u32 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    pub fn name(self) -> &'static str {
        match self {
            Season::Spring => "spring",
            Season::Summer => "summer",
            Season::Autumn => "autumn",
            Season::Winter => "winter",
        }
    }
}

/// When the plan starts, in the place's local time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calendar {
    pub year: i32,
    /// 1 = 1 January.
    pub day_of_year: u16,
    /// Day of the week of the start day: 1 = Monday .. 7 = Sunday.
    pub weekday: u8,
    /// Seconds after local midnight on the start day.
    pub start_s: u32,
    pub season: Season,
}

impl Calendar {
    /// Day of the week (1 = Monday) `day` days after the start day.
    pub fn weekday_after(&self, day: u32) -> u8 {
        ((self.weekday as u32 - 1 + day) % 7 + 1) as u8
    }
}

/// Sunrise and sunset of one day, seconds after local midnight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Daylight {
    pub sunrise_s: u32,
    pub sunset_s: u32,
}

/// One home and its lot.
#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    /// Index into `MapData::lots`, when the home has a lot.
    pub lot: Option<u32>,
    /// The lot's outline (or a box round the home where there is none).
    pub outline: Vec<Vec2>,
    /// Index into `MapData::buildings`: the house.
    pub home: u32,
    /// Outside the front door, and outside the back (garden) door when the house has one.
    pub front_door: Vec2,
    pub back_door: Option<Vec2>,
    /// Where the front path meets the pavement.
    pub kerb: Vec2,
    /// The garage door, when the home has a garage.
    pub garage: Option<u32>,
    /// Index into `MapData::yard_objects`: the driveway.
    pub driveway: Option<u32>,
    /// The things (`TownPlan::things`) that belong to it.
    pub things: Vec<u32>,
    /// Indices into `MapData::yard_objects` inside the lot, and how many of them stand in front of / behind the house.
    pub yard_objects: Vec<u32>,
    pub front_objects: u32,
    pub back_objects: u32,
    /// How completely the sources describe this home (see `mapgen::gamify::score`): higher is better.
    pub score: f32,
    /// What the gamify stage added because no source showed it (names, for the report).
    pub added: Vec<String>,
}

/// What a thing is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThingKind {
    /// A plant pot (terracotta or plastic) with soil, sometimes seeds sown in it, sometimes a plant.
    Pot,
    /// A timber raised bed (from the map's `YardKind::RaisedBed`).
    RaisedBed,
    /// A wheelie bin or trash can.
    TrashCan,
    Dumpster,
    Compost,
    /// A garden chair or lounger a person sits on.
    GardenChair,
    /// A small garden table.
    GardenTable,
    /// A kettle or gas barbecue on the patio: grease, scraps on the grill after a cook-out.
    Bbq,
    /// A pet's food and water bowls by the back door.
    PetBowl,
    /// A dog's kennel in the back yard.
    Kennel,
    /// A rotary washing line (a line between posts in North America).
    WashingLine,
}

impl ThingKind {
    pub fn name(self) -> &'static str {
        match self {
            ThingKind::Pot => "plant pot",
            ThingKind::RaisedBed => "raised bed",
            ThingKind::TrashCan => "trash can",
            ThingKind::Dumpster => "dumpster",
            ThingKind::Compost => "compost bin",
            ThingKind::GardenChair => "garden chair",
            ThingKind::GardenTable => "garden table",
            ThingKind::Bbq => "barbecue",
            ThingKind::PetBowl => "pet bowl",
            ThingKind::Kennel => "kennel",
            ThingKind::WashingLine => "washing line",
        }
    }
    /// Whether an animal can knock it over.
    pub fn knockable(self) -> bool {
        matches!(self, ThingKind::Pot | ThingKind::TrashCan | ThingKind::GardenChair | ThingKind::PetBowl)
    }
}

/// What is growing in a pot or bed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Growing {
    Nothing,
    /// Seedlings just up.
    Seedlings,
    /// Herbs or flowers.
    Plant,
    /// Tomatoes, beans, lettuce.
    Vegetables,
}

/// An object people own and animals can meddle with.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub kind: ThingKind,
    pub pos: Vec2,
    /// Which way it faces (a chair: the way its sitter looks).
    pub facing: Vec2,
    /// Footprint radius and height, metres.
    pub radius_m: f32,
    pub height_m: f32,
    /// The property it belongs to.
    pub property: Option<u32>,
    /// Seeds lying in the soil, visible and edible.
    pub seeds: u8,
    pub growing: Growing,
    /// Where it came from: an index into `MapData::props` or `MapData::yard_objects`, or nothing (gamify added it).
    pub from_prop: Option<u32>,
    pub from_yard: Option<u32>,
    /// Colour and shape variation for the client.
    pub look: u32,
}

/// Where a car is kept.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Parking {
    Garage { door: u32, pos: Vec2, heading: Vec2 },
    Driveway { pos: Vec2, heading: Vec2 },
    Street { pos: Vec2, heading: Vec2 },
}

impl Parking {
    pub fn pos(&self) -> Vec2 {
        match *self {
            Parking::Garage { pos, .. } | Parking::Driveway { pos, .. } | Parking::Street { pos, .. } => pos,
        }
    }
    pub fn heading(&self) -> Vec2 {
        match *self {
            Parking::Garage { heading, .. } | Parking::Driveway { heading, .. } | Parking::Street { heading, .. } => heading,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Parking::Garage { .. } => "garage",
            Parking::Driveway { .. } => "driveway",
            Parking::Street { .. } => "street",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Car {
    pub property: u32,
    pub parking: Parking,
    pub length_m: f32,
    pub width_m: f32,
    /// Colour and body (sedan, SUV, pickup) for the client.
    pub look: u32,
    /// Index into `MapData::yard_objects` when the map's photo showed this car (gamify takes it off the map: it moves).
    pub from_yard: Option<u32>,
}

/// An up-and-over or roller garage door: the opening in the garage wall from `a` to `b`.
#[derive(Clone, Debug, PartialEq)]
pub struct GarageDoor {
    pub building: u32,
    pub a: Vec2,
    pub b: Vec2,
    pub height_m: f32,
    /// Seconds from shut to open.
    pub open_s: f32,
}

/// What a person is like: what they see and hear and how fast they move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Senses {
    /// How far they would see a cat-sized animal in daylight, metres.
    pub vision_m: f32,
    /// Half-angles of the sharp centre of the view, the near periphery and the far periphery, degrees.
    pub focus_deg: f32,
    pub near_deg: f32,
    pub side_deg: f32,
    /// Multiplies every sound's radius.
    pub hearing: f32,
    /// How far the head turns from the body either way, degrees.
    pub head_turn_deg: f32,
}

impl Senses {
    /// An adult with ordinary eyes and ears.
    pub fn adult() -> Senses {
        Senses { vision_m: 32.0, focus_deg: 30.0, near_deg: 60.0, side_deg: 95.0, hearing: 1.0, head_turn_deg: 75.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Drives to work on weekdays.
    Commuter,
    /// At home most of the day, gardens.
    Retiree,
    /// Works from home, out for errands.
    HomeWorker,
    /// Works evenings and nights.
    ShiftWorker,
    /// At school on school days (walked or driven there by a parent, or old enough to walk), plays outside after.
    Child,
    /// Classes at odd hours, out late.
    Student,
    /// Looks after the home and small children: in and out all day.
    Carer,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Commuter => "commuter",
            Role::Retiree => "retiree",
            Role::HomeWorker => "home worker",
            Role::ShiftWorker => "shift worker",
            Role::Child => "child",
            Role::Student => "student",
            Role::Carer => "carer",
        }
    }
}

/// How a person lives and how they take to animals, beyond what they can see and hear. Every value is 0..1 unless
/// said otherwise. Mapgen draws them per person (from the household and the place); the sim reads them, so two
/// people in the same spot react differently.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tendencies {
    /// How quickly what they see and hear adds up to noticing: multiplies the rate awareness builds.
    pub watchful: f32,
    /// How much an animal in their yard bothers them. Low: they watch it or shoo it from where they stand. High: they
    /// chase, and they put up defences sooner after raids.
    pub territorial: f32,
    /// How readily they leave what they are doing to go and look at a noise.
    pub curious: f32,
    /// Share of free time spent in the garden.
    pub gardener: f32,
    /// Bins in promptly, nothing left out overnight, food never left on the deck.
    pub tidy: f32,
    /// Minutes their day runs ahead (+) or behind (-) the role's usual times.
    pub chronotype_min: i16,
}

impl Tendencies {
    /// Middling in everything.
    pub fn average() -> Tendencies {
        Tendencies { watchful: 0.5, territorial: 0.5, curious: 0.5, gardener: 0.3, tidy: 0.5, chronotype_min: 0 }
    }
}

/// The people (and animals) of one home.
#[derive(Clone, Debug, PartialEq)]
pub struct HouseholdPlan {
    /// Index into `TownPlan::properties`.
    pub property: u32,
    /// Indices into `TownPlan::residents` and `TownPlan::pets`.
    pub residents: Vec<u32>,
    pub pets: Vec<u32>,
    /// Where the household's size came from (a census table for the place, a regional prior), for the report.
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetKind {
    Dog,
    Cat,
}

impl PetKind {
    pub fn name(self) -> &'static str {
        match self {
            PetKind::Dog => "dog",
            PetKind::Cat => "cat",
        }
    }
}

/// A household's dog or cat. Its plan uses the same acts as a person's (`Walk`, `Stay`, `Away` = shut indoors).
#[derive(Clone, Debug, PartialEq)]
pub struct PetPlan {
    pub name: String,
    pub kind: PetKind,
    pub household: u32,
    pub property: u32,
    /// Shoulder height and body length, metres.
    pub height_m: f32,
    pub length_m: f32,
    pub walk_mps: f32,
    pub run_mps: f32,
    pub senses: Senses,
    /// How far it smells an animal downwind, metres.
    pub smell_m: f32,
    pub tendencies: Tendencies,
    pub look: u32,
    pub plan: Vec<Act>,
    pub start_act: usize,
    pub start_pos: Vec2,
    pub start_facing: Vec2,
    pub start_inside: Option<u32>,
}

/// One point of a drive and the speed allowed on the way to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoutePoint {
    pub p: Vec2,
    pub v_max: f32,
}

/// How a drive ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DriveEnd {
    /// Off the edge of the map: the car and the people in it are away.
    Away,
    /// Parked.
    Park(Parking),
    /// Stopped with the engine running (waiting for a garage door); the next act drives on.
    Wait,
}

/// One step of a person's plan. Every walk is a path already found; every drive a route already planned.
#[derive(Clone, Debug, PartialEq)]
pub enum ActKind {
    /// Walk the points in turn. `inside`: the walk is inside that building (its rooms and doors).
    Walk { path: Vec<Vec2>, inside: Option<u32> },
    /// Stand (or potter) at `pos`, facing `facing`, until the next act; `inside` as for `Walk`.
    Stay { pos: Vec2, facing: Vec2, inside: Option<u32>, room: Option<String> },
    /// Sit on the chair `seat` (a thing) until the next act, glancing round as `glances` says.
    Sit { seat: u32, glances: Vec<Glance> },
    OpenGarage { door: u32 },
    CloseGarage { door: u32 },
    /// Get into / out of the car (standing beside its door).
    EnterCar { car: u32 },
    ExitCar { car: u32 },
    Drive { car: u32, route: Vec<RoutePoint>, end: DriveEnd },
    /// Off the map (at work, at the shops) until the next act.
    Away,
}

impl ActKind {
    pub fn label(&self) -> &'static str {
        match self {
            ActKind::Walk { .. } => "walk",
            ActKind::Stay { .. } => "stay",
            ActKind::Sit { .. } => "sit",
            ActKind::OpenGarage { .. } => "open garage",
            ActKind::CloseGarage { .. } => "close garage",
            ActKind::EnterCar { .. } => "get in car",
            ActKind::ExitCar { .. } => "get out of car",
            ActKind::Drive { .. } => "drive",
            ActKind::Away => "away",
        }
    }
}

/// A glance while sitting: `after_s` seconds into the cycle the head turns to `yaw_deg` (+ left) for `hold_s`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glance {
    pub after_s: f32,
    pub yaw_deg: f32,
    pub hold_s: f32,
}

/// One act with the earliest time it may start, seconds after the plan starts. Acts run in order; an act waits for
/// its time, and one that is late (the person was busy chasing a squirrel) runs as soon as the one before it ends.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    pub at_s: u32,
    pub kind: ActKind,
    /// What the person is doing, for people reading the plan ("weeding", "off to work").
    pub why: String,
}

/// Where a person is when the plan starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StartPosture {
    Standing,
    Sitting { seat: u32 },
    InCar { car: u32 },
    Away,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Resident {
    pub name: String,
    pub property: u32,
    /// Index into `TownPlan::households`.
    pub household: u32,
    pub age: u8,
    pub role: Role,
    pub tendencies: Tendencies,
    pub car: Option<u32>,
    pub senses: Senses,
    pub height_m: f32,
    pub walk_mps: f32,
    pub run_mps: f32,
    /// Colour and clothes for the client.
    pub look: u32,
    pub plan: Vec<Act>,
    /// The act running at the start, where the person is, and whether they are indoors.
    pub start_act: usize,
    pub start_pos: Vec2,
    pub start_facing: Vec2,
    pub start_posture: StartPosture,
    pub start_inside: Option<u32>,
}

/// Everything the town runs.
#[derive(Clone, Debug, PartialEq)]
pub struct TownPlan {
    pub calendar: Calendar,
    pub latitude: f64,
    pub longitude: f64,
    /// Sunrise and sunset of each day from the start day on.
    pub daylight: Vec<Daylight>,
    pub properties: Vec<Property>,
    pub things: Vec<Thing>,
    /// One per lived-in home; every resident and pet belongs to one.
    pub households: Vec<HouseholdPlan>,
    pub residents: Vec<Resident>,
    pub pets: Vec<PetPlan>,
    pub cars: Vec<Car>,
    pub garage_doors: Vec<GarageDoor>,
    /// Streetlamps: lit pools at night.
    pub lamps: Vec<Vec2>,
    pub grid: WalkGrid,
    /// Each stage's notes, for the report.
    pub notes: Vec<String>,
}

impl TownPlan {
    /// Sunrise/sunset on the `day`th day after the start (the last one known repeats).
    pub fn daylight_on(&self, day: u32) -> Daylight {
        self.daylight.get(day as usize).or(self.daylight.last()).copied().unwrap_or(Daylight { sunrise_s: 6 * 3600, sunset_s: 20 * 3600 })
    }
}
