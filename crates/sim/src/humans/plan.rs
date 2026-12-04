
use crate::map::Vec2;

use super::grid::WalkGrid;

pub const DAY_S: u32 = 86_400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Season {
    #[default]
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calendar {
    pub year: i32,
    pub day_of_year: u16,
    pub weekday: u8,
    pub start_s: u32,
    pub season: Season,
}

impl Default for Calendar {
    fn default() -> Calendar {
        Calendar { year: 2026, day_of_year: 1, weekday: 1, start_s: 0, season: Season::Spring }
    }
}

impl Calendar {
    pub fn weekday_after(&self, day: u32) -> u8 {
        ((self.weekday as u32 - 1 + day) % 7 + 1) as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Daylight {
    pub sunrise_s: u32,
    pub sunset_s: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub lot: Option<u32>,
    pub outline: Vec<Vec2>,
    pub home: u32,
    pub front_door: Vec2,
    pub back_door: Option<Vec2>,
    pub kerb: Vec2,
    pub garage: Option<u32>,
    pub driveway: Option<u32>,
    pub things: Vec<u32>,
    pub yard_objects: Vec<u32>,
    pub front_objects: u32,
    pub back_objects: u32,
    pub score: f32,
    pub added: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThingKind {
    Pot,
    RaisedBed,
    GardenBed,
    Planter,
    TrashCan,
    StreetBin,
    RecyclingBin,
    FoodCaddy,
    Dumpster,
    Compost,
    CompostTumbler,
    GardenChair,
    GardenTable,
    Bbq,
    PetBowl,
    Kennel,
    WashingLine,
    BirdFeeder,
    BirdBath,
    ChickenCoop,
    GreaseTrap,
    Wheelbarrow,
    GardenBike,
    GardenHose,
    PatioUmbrella,
}

impl ThingKind {
    pub fn name(self) -> &'static str {
        match self {
            ThingKind::Pot => "plant pot",
            ThingKind::RaisedBed => "raised bed",
            ThingKind::GardenBed => "garden bed",
            ThingKind::Planter => "planter",
            ThingKind::TrashCan => "trash can",
            ThingKind::StreetBin => "street bin",
            ThingKind::RecyclingBin => "recycling bin",
            ThingKind::FoodCaddy => "food caddy",
            ThingKind::Dumpster => "dumpster",
            ThingKind::Compost => "compost bin",
            ThingKind::CompostTumbler => "compost tumbler",
            ThingKind::GardenChair => "garden chair",
            ThingKind::GardenTable => "garden table",
            ThingKind::Bbq => "barbecue",
            ThingKind::PetBowl => "pet bowl",
            ThingKind::Kennel => "kennel",
            ThingKind::WashingLine => "washing line",
            ThingKind::BirdFeeder => "bird feeder",
            ThingKind::BirdBath => "bird bath",
            ThingKind::ChickenCoop => "chicken coop",
            ThingKind::GreaseTrap => "grease trap",
            ThingKind::Wheelbarrow => "wheelbarrow",
            ThingKind::GardenBike => "bicycle",
            ThingKind::GardenHose => "garden hose",
            ThingKind::PatioUmbrella => "patio umbrella",
        }
    }
    pub fn knockable(self) -> bool {
        matches!(
            self,
            ThingKind::Pot | ThingKind::TrashCan | ThingKind::FoodCaddy | ThingKind::GardenChair | ThingKind::PetBowl | ThingKind::BirdFeeder | ThingKind::GardenBike
        )
    }
    pub fn has_lid(self) -> bool {
        matches!(self, ThingKind::TrashCan | ThingKind::FoodCaddy | ThingKind::RecyclingBin | ThingKind::CompostTumbler)
    }
    pub fn is_bin(self) -> bool {
        matches!(self, ThingKind::TrashCan | ThingKind::FoodCaddy | ThingKind::RecyclingBin)
    }
    pub fn is_plant_food(self) -> bool {
        matches!(self, ThingKind::Pot | ThingKind::RaisedBed | ThingKind::GardenBed | ThingKind::Planter)
    }
    pub fn is_diggable(self) -> bool {
        self.is_plant_food() || self == ThingKind::Compost
    }
    pub fn is_rummageable(self) -> bool {
        matches!(
            self,
            ThingKind::TrashCan
                | ThingKind::Compost
                | ThingKind::Dumpster
                | ThingKind::StreetBin
                | ThingKind::RecyclingBin
                | ThingKind::FoodCaddy
                | ThingKind::CompostTumbler
                | ThingKind::GreaseTrap
                | ThingKind::ChickenCoop
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Growing {
    Nothing,
    Seedlings,
    Plant,
    Vegetables,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub kind: ThingKind,
    pub pos: Vec2,
    pub facing: Vec2,
    pub radius_m: f32,
    pub height_m: f32,
    pub property: Option<u32>,
    pub seeds: u8,
    pub growing: Growing,
    pub from_prop: Option<u32>,
    pub from_yard: Option<u32>,
    pub look: u32,
}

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
    pub look: u32,
    pub from_yard: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GarageDoor {
    pub building: u32,
    pub a: Vec2,
    pub b: Vec2,
    pub height_m: f32,
    pub open_s: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Senses {
    pub vision_m: f32,
    pub focus_deg: f32,
    pub near_deg: f32,
    pub side_deg: f32,
    pub hearing: f32,
    pub head_turn_deg: f32,
}

impl Senses {
    pub fn adult() -> Senses {
        Senses { vision_m: 32.0, focus_deg: 30.0, near_deg: 60.0, side_deg: 95.0, hearing: 1.0, head_turn_deg: 75.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Commuter,
    Retiree,
    HomeWorker,
    ShiftWorker,
    Child,
    Student,
    Carer,
    Staff,
    Shopper,
    Pedestrian,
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
            Role::Staff => "staff",
            Role::Shopper => "shopper",
            Role::Pedestrian => "pedestrian",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tendencies {
    pub watchful: f32,
    pub territorial: f32,
    pub curious: f32,
    pub gardener: f32,
    pub tidy: f32,
    pub chronotype_min: i16,
}

impl Tendencies {
    pub fn average() -> Tendencies {
        Tendencies { watchful: 0.5, territorial: 0.5, curious: 0.5, gardener: 0.3, tidy: 0.5, chronotype_min: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chases {
    Never,
    Always,
    UpTo { length_m: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reflexes {
    pub alert_gain: f32,
    pub look_s: f32,
    pub rise_s: f32,
    pub investigates: bool,
    pub investigates_from_indoors: bool,
    pub investigate_m: f32,
    pub investigate_s: f32,
    pub chases: Chases,
    pub reach_z_m: f32,
    pub chase_lost_s: f32,
    pub chase_max_s: f32,
    pub chase_max_m: f32,
    pub shoo_s: f32,
    pub shooed_calm_s: f32,
    pub caught_calm_s: f32,
    pub vigilant_s: f32,
    pub vigilant_gain: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DefenceStep {
    pub place: super::defence::Place,
    pub after: u32,
    pub defence: super::defence::Defence,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HouseholdPlan {
    pub property: u32,
    pub residents: Vec<u32>,
    pub pets: Vec<u32>,
    pub source: String,
    pub resolve: u32,
    pub defences: Vec<DefenceStep>,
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

#[derive(Clone, Debug, PartialEq)]
pub struct PetPlan {
    pub name: String,
    pub kind: PetKind,
    pub household: u32,
    pub property: u32,
    pub height_m: f32,
    pub length_m: f32,
    pub walk_mps: f32,
    pub run_mps: f32,
    pub senses: Senses,
    pub smell_m: f32,
    pub tendencies: Tendencies,
    pub reflexes: Reflexes,
    pub look: u32,
    pub plan: Vec<Act>,
    pub start_act: usize,
    pub start_pos: Vec2,
    pub start_facing: Vec2,
    pub start_inside: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoutePoint {
    pub p: Vec2,
    pub v_max: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DriveEnd {
    Away,
    Park(Parking),
    Wait,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ActKind {
    Walk { path: Vec<Vec2>, inside: Option<u32> },
    Stay { pos: Vec2, facing: Vec2, inside: Option<u32>, room: Option<String> },
    Sit { seat: u32, glances: Vec<Glance> },
    OpenGarage { door: u32 },
    CloseGarage { door: u32 },
    EnterCar { car: u32 },
    ExitCar { car: u32 },
    Drive { car: u32, route: Vec<RoutePoint>, end: DriveEnd },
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glance {
    pub after_s: f32,
    pub yaw_deg: f32,
    pub hold_s: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    pub at_s: u32,
    pub kind: ActKind,
    pub why: String,
    pub asleep: bool,
}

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
    pub household: u32,
    pub age: u8,
    pub role: Role,
    pub tendencies: Tendencies,
    pub reflexes: Reflexes,
    pub car: Option<u32>,
    pub senses: Senses,
    pub height_m: f32,
    pub walk_mps: f32,
    pub run_mps: f32,
    pub look: u32,
    pub plan: Vec<Act>,
    pub start_act: usize,
    pub start_pos: Vec2,
    pub start_facing: Vec2,
    pub start_posture: StartPosture,
    pub start_inside: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleKind {
    Car,
    DeliveryVan,
    Bus,
    Tram,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrafficFlow {
    pub route: Vec<RoutePoint>,
    pub headway_s: f32,
    pub phase_s: f32,
    pub length_m: f32,
    pub width_m: f32,
    pub vehicle: VehicleKind,
    pub look: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TownPlan {
    pub calendar: Calendar,
    pub latitude: f64,
    pub longitude: f64,
    pub daylight: Vec<Daylight>,
    pub properties: Vec<Property>,
    pub things: Vec<Thing>,
    pub households: Vec<HouseholdPlan>,
    pub residents: Vec<Resident>,
    pub pets: Vec<PetPlan>,
    pub cars: Vec<Car>,
    pub traffic: Vec<TrafficFlow>,
    pub garage_doors: Vec<GarageDoor>,
    pub lamps: Vec<Vec2>,
    pub grid: WalkGrid,
    pub notes: Vec<String>,
}

impl TownPlan {
    pub fn daylight_on(&self, day: u32) -> Daylight {
        self.daylight.get(day as usize).or(self.daylight.last()).copied().unwrap_or(Daylight { sunrise_s: 6 * 3600, sunset_s: 20 * 3600 })
    }
}
