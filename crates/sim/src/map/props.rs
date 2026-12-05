use super::{AreaKind, Cover, FixtureKind, LeafCycle, LeafType, MapData, Source, TreeGenus, Vec2};

pub fn is_fruit_tree(map: &MapData, prop_idx: usize) -> bool {
    let Some(prop) = map.props.get(prop_idx) else { return false };
    if prop.kind != PropKind::Tree {
        return false;
    }
    let rec = map.trees.iter().find(|t| t.prop as usize == prop_idx);
    if let Some(t) = rec {
        if let Some(g) = t.genus {
            return matches!(
                g,
                TreeGenus::Prunus
                    | TreeGenus::Sorbus
                    | TreeGenus::Malus
                    | TreeGenus::Pyrus
                    | TreeGenus::Ficus
                    | TreeGenus::Juglans
                    | TreeGenus::Quercus
                    | TreeGenus::Corylus
                    | TreeGenus::Olea
                    | TreeGenus::Fagus
                    | TreeGenus::Aesculus
                    | TreeGenus::Crataegus
                    | TreeGenus::Cornus
                    | TreeGenus::Celtis
                    | TreeGenus::Ilex
                    | TreeGenus::Phoenix
            );
        }
        if t.palm || t.leaf_type == Some(LeafType::Needleleaved) {
            return false;
        }
        if t.height_m > 10.5 {
            return false;
        }
    }
    let c = map.footing(prop.pos).cover;
    if c.carriageway() || matches!(c, Cover::Sidewalk | Cover::Paved | Cover::Drive | Cover::Bay) {
        return false;
    }
    let in_garden = map.areas.iter().any(|a| matches!(a.kind, AreaKind::Yard | AreaKind::Park | AreaKind::Wood) && a.contains(prop.pos));
    if !in_garden {
        return false;
    }
    let qx = (prop.pos.x * 2.0).round() as i32 as u32;
    let qy = (prop.pos.y * 2.0).round() as i32 as u32;
    let mut h = qx.wrapping_mul(0x9E37_79B1) ^ qy.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    (h >> 16) % 100 < 16
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    pub prop: u32,
    pub height_m: f32,
    pub trunk_radius_m: f32,
    pub crown_radius_m: f32,
    pub lowest_branch_m: f32,
    pub palm: bool,
    pub source: Source,
    pub height_measured: bool,
    pub leaf_type: Option<LeafType>,
    pub leaf_cycle: Option<LeafCycle>,
    pub genus: Option<TreeGenus>,
    pub species: Option<String>,
    pub hollow_m: Option<f32>,
    pub nest: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Bin,
    Dumpster,
    Bench,
    Tree,
    Streetlamp,
    Compost,
    Hedge,
    Hydrant,
    Mailbox,
    PostBox,
    UtilityPole,
    StreetSign,
    StopSign,
    GiveWaySign,
    TrafficLight,
    SpeedLimitSign,
    SpeedZoneSign,
    GreaseTrap,
    PalletStack,
    CrateStack,
    ExhaustVent,
    FallenLog,
    RockPile,
    Burrow,
    Fixture(FixtureKind),
}

impl PropKind {
    pub fn fixture(self) -> Option<FixtureKind> {
        Some(match self {
            PropKind::Fixture(k) => k,
            PropKind::Bench => FixtureKind::Bench,
            PropKind::Streetlamp => FixtureKind::StreetLight,
            PropKind::Hydrant => FixtureKind::Hydrant,
            PropKind::PostBox => FixtureKind::PostBox,
            PropKind::UtilityPole => FixtureKind::UtilityPole,
            PropKind::StreetSign => FixtureKind::StreetNameSign,
            PropKind::StopSign => FixtureKind::StopSign,
            PropKind::GiveWaySign => FixtureKind::GiveWay,
            PropKind::SpeedLimitSign => FixtureKind::SpeedLimit,
            PropKind::SpeedZoneSign => FixtureKind::SpeedZone,
            PropKind::TrafficLight => FixtureKind::TrafficSignals,
            PropKind::Bin
            | PropKind::Dumpster
            | PropKind::Compost
            | PropKind::Mailbox
            | PropKind::Tree
            | PropKind::Hedge
            | PropKind::GreaseTrap
            | PropKind::PalletStack
            | PropKind::CrateStack
            | PropKind::ExhaustVent
            | PropKind::FallenLog
            | PropKind::RockPile
            | PropKind::Burrow => return None,
        })
    }

    pub fn solid_box(self) -> Option<(f32, f32, f32)> {
        match self {
            PropKind::Bin => Some((0.64, 0.8, 1.03)),
            PropKind::Dumpster => Some((3.2, 1.46, 1.42)),
            PropKind::Compost => Some((1.04, 1.04, 0.8)),
            PropKind::Mailbox => Some((0.22, 0.46, 1.2)),
            PropKind::GreaseTrap => Some((0.92, 0.72, 1.1)),
            PropKind::PalletStack => Some((1.22, 1.02, 0.78)),
            PropKind::CrateStack => Some((0.94, 0.74, 0.88)),
            PropKind::ExhaustVent => Some((0.64, 0.54, 2.5)),
            PropKind::FallenLog => Some((2.4, 0.56, 0.52)),
            PropKind::RockPile => Some((1.55, 1.25, 0.82)),
            PropKind::Burrow => None,
            k => fixture_size(k.fixture()?, None),
        }
    }

    pub(super) fn code(self) -> u8 {
        match self {
            PropKind::Bin => 0,
            PropKind::Dumpster => 1,
            PropKind::Bench => 2,
            PropKind::Tree => 3,
            PropKind::Streetlamp => 4,
            PropKind::Compost => 6,
            PropKind::Hedge => 8,
            PropKind::Hydrant => 9,
            PropKind::Mailbox => 10,
            PropKind::PostBox => 11,
            PropKind::UtilityPole => 12,
            PropKind::StreetSign => 13,
            PropKind::StopSign => 14,
            PropKind::GiveWaySign => 15,
            PropKind::TrafficLight => 16,
            PropKind::SpeedLimitSign => 17,
            PropKind::SpeedZoneSign => 18,
            PropKind::GreaseTrap => 19,
            PropKind::PalletStack => 20,
            PropKind::CrateStack => 21,
            PropKind::ExhaustVent => 22,
            PropKind::FallenLog => 23,
            PropKind::RockPile => 24,
            PropKind::Burrow => 25,
            PropKind::Fixture(k) => 64 + k as u8,
        }
    }
}

pub fn fixture_size(kind: FixtureKind, detail: Option<&FixtureDetail>) -> Option<(f32, f32, f32)> {
    use FixtureKind::*;
    let model = detail.and_then(|d| d.model.as_deref()).unwrap_or("");
    let (l, w, h) = match kind {
        Manhole | Drain | UnmarkedCrossing | KerbRamp | TrafficCalming | TurningCircle | MiniRoundabout => return None,
        StreetLight => (0.26, 0.26, 4.6),
        UtilityPole => (0.3, 0.3, 9.0),
        TrafficSignals => (0.32, 0.32, 3.4),
        Pole | TrafficSign | StreetNameSign | StopSign | GiveWay | SpeedLimit | SpeedZone | Crossing => (0.08, 0.08, 2.6),
        Flagpole => (0.14, 0.14, 8.0),
        Mast => (0.7, 0.7, 18.0),
        Camera => (0.24, 0.24, 4.6),
        Bollard => (0.2, 0.2, 1.0),
        Gate if model == "kissing_gate" => (2.0, 1.1, 1.35),
        Gate => (2.8, 0.16, 1.35),
        LiftGate => (4.2, 0.4, 1.15),
        CycleBarrier => (2.4, 1.5, 1.05),
        BusStop | TramStop => (0.3, 0.16, 2.8),
        Shelter => (3.6, 1.5, 2.45),
        Bench => (1.7, 0.6, 0.48),
        PicnicTable => (1.8, 1.74, 0.77),
        WasteBin => (0.6, 0.6, 1.1),
        Recycling => (4.2, 1.1, 1.6),
        GritBin => (1.04, 0.72, 0.85),
        PostBox => (0.56, 0.5, 1.45),
        Hydrant => (0.36, 0.32, 0.8),
        PhoneBox => (0.9, 0.9, 2.5),
        CycleStand if model == "locker" => (3.26, 2.0, 1.3),
        CycleStand => (1.7, 0.6, 0.85),
        ChargingPoint => (0.4, 0.36, 1.55),
        TicketMachine => (0.34, 0.3, 2.0),
        ParkingMeter => (0.18, 0.14, 1.4),
        InformationBoard if model.contains("guidepost") => (0.1, 0.1, 2.4),
        InformationBoard => (1.5, 0.12, 2.3),
        Billboard => (3.8, 0.35, 3.6),
        VendingMachine => (1.0, 0.86, 1.86),
        DrinkingFountain => (0.64, 0.64, 1.0),
        Fountain => (4.4, 4.4, 0.6),
        Memorial if model == "stolperstein" => return None,
        Memorial if model.contains("war") => (2.2, 2.2, 4.0),
        Artwork | Memorial => (1.0, 1.0, 2.2),
        Cabinet => (0.96, 0.5, 1.3),
        Transformer => (2.7, 2.3, 2.2),
        Defibrillator => (0.44, 0.26, 1.9),
        Planter => (1.14, 1.14, 0.56),
        Toilets => (3.4, 2.4, 2.9),
        FitnessEquipment => (2.4, 1.1, 1.7),
        PlayEquipment => match model {
            "swing" => (4.0, 2.0, 2.4),
            "basket_swing" => (3.2, 2.0, 2.6),
            "slide" => (0.8, 3.9, 2.2),
            "climbing_frame" => (4.4, 3.2, 2.6),
            "seesaw" => (3.0, 0.64, 0.9),
            "springer" => (1.2, 0.56, 1.0),
            "roundabout" => (2.04, 2.04, 0.85),
            "sandpit" => (4.2, 3.7, 0.28),
            "zipline" => (14.6, 2.6, 3.0),
            "skate_ramp" => (8.0, 3.6, 1.2),
            "goal" => (5.1, 1.4, 2.1),
            "basketball_hoop" => (0.3, 2.3, 3.6),
            "table_tennis" => (2.74, 1.6, 0.8),
            "bandstand" => (7.0, 7.0, 1.0),
            "balance_beam" => (2.8, 0.2, 0.44),
            _ => (4.4, 3.2, 2.6),
        },
    };
    let (l, w) = detail.and_then(|d| d.size).map_or((l, w), |s| (s.x, s.y));
    Some((l, w, detail.and_then(|d| d.height_m).unwrap_or(h)))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub kind: PropKind,
    pub pos: Vec2,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FixtureDetail {
    pub prop: u32,
    pub height_m: Option<f32>,
    pub speed_limit_kph: Option<u16>,
    pub model: Option<String>,
    pub text: Option<String>,
    pub crossing: Option<area::Crossing>,
    pub colour: Option<[u8; 3]>,
    pub size: Option<Vec2>,
    pub facing: Option<Vec2>,
    pub recorded: bool,
}

impl MapData {
    pub fn facing_of(&self, p: Vec2) -> Option<Vec2> {
        self.prop_facing.iter().find(|(q, _)| q.dist(p) < 0.05).map(|(_, f)| *f)
    }

    pub fn detail_of(&self, prop: usize) -> Option<&FixtureDetail> {
        self.fixture_details.iter().find(|d| d.prop as usize == prop)
    }

    pub fn prop_size(&self, prop: usize) -> Option<(f32, f32, f32)> {
        match self.props[prop].kind {
            PropKind::Fixture(k) => fixture_size(k, self.detail_of(prop)),
            k => k.solid_box(),
        }
    }
}
