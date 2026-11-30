use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use sim::map::{LeafCycle, LeafType, TreeGenus};

use super::leaves::{Card, LeafGeo};
use super::sprig::Sprig;
use crate::paint::{candy, mix, shade};
use crate::tex::canvas::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TreeLook {
    Oak,
    Beech,
    Linden,
    Elm,
    Zelkova,
    Ash,
    Locust,
    Chestnut,
    Fruit,
    Hawthorn,
    Magnolia,
    Gum,
    Olive,
    LiveOak,
    Desert,
    Maple,
    Birch,
    Plane,
    Ginkgo,
    Pine,
    Cedar,
    Fir,
    Redwood,
    Cypress,
    Yew,
    Poplar,
    Willow,
    Blossom,
    Palm,
    FanPalm,
    Bush,
    Boxwood,
    Laurel,
    Rosebush,
    Flowering,
    Hydrangea,
    Juniper,
    Agave,
    Saguaro,
    HedgePrivet,
    HedgeBox,
    HedgeLaurel,
    HedgeYew,
    HedgeBeech,
    HedgeHawthorn,
}

use TreeLook as T;

#[derive(Clone, Copy)]
pub struct Home<'a> {
    pub country: &'a str,
    pub lat_lon: (f64, f64),
}

pub fn home(map: &sim::map::MapData) -> Home<'_> {
    Home { country: sim::map::country(map), lat_lon: map.lat_lon }
}

impl Home<'_> {
    pub fn arid(&self) -> bool {
        matches!(self.country, "US" | "CA") && self.lat_lon.0 < 36.0 && (-118.0..-102.0).contains(&self.lat_lon.1)
    }

    fn usual(&self, seed: u32) -> TreeLook {
        let (lat, lon) = self.lat_lon;
        let list: &[TreeLook] = match self.country {
            "US" | "CA" if self.arid() => &[T::Desert, T::Desert, T::Desert, T::Olive, T::Ash],
            "US" | "CA" if lat < 40.0 && lon < -118.0 => &[T::Olive, T::Gum, T::Plane, T::Zelkova, T::LiveOak, T::Fruit, T::Magnolia],
            "US" | "CA" if lon < -116.0 => &[T::Maple, T::Fir, T::Maple, T::Oak, T::Birch, T::Fir],
            "US" | "CA" => &[T::Oak, T::Maple, T::Linden, T::Oak, T::Maple, T::Elm, T::Locust, T::Ash],
            "GB" | "IE" => &[T::Linden, T::Oak, T::Ash, T::Maple, T::Birch, T::Chestnut, T::Beech, T::Plane],
            "NL" | "BE" => &[T::Linden, T::Elm, T::Ash, T::Plane, T::Birch, T::Willow, T::Maple, T::Linden],
            "FR" | "ES" | "IT" => &[T::Plane, T::Chestnut, T::Linden, T::Maple, T::Ash, T::Plane],
            _ => &[T::Linden, T::Maple, T::Oak, T::Chestnut, T::Birch, T::Ash, T::Beech],
        };
        list[seed as usize % list.len()]
    }
}

pub fn tree_look(t: Option<&sim::map::Tree>, home: Home, seed: u32) -> TreeLook {
    use TreeGenus as G;
    let Some(t) = t else { return home.usual(seed) };
    let named = |words: &[&str]| t.species.as_deref().is_some_and(|s| words.iter().any(|w| s.contains(w)));
    if t.palm {
        return if t.genus == Some(G::Washingtonia) || t.genus.is_none() && seed & 1 == 0 { T::FanPalm } else { T::Palm };
    }
    if named(&["astigiat", "olumnar", "yramidal"]) && t.leaf_type != Some(LeafType::Needleleaved) {
        return T::Poplar;
    }
    if named(&["Quercus ilex", "Quercus agrifolia", "Quercus virginiana", "Quercus suber"]) {
        return T::LiveOak;
    }
    if named(&["Pittosporum", "Arbutus", "Melaleuca", "Tristaniopsis", "Syzygium", "Callistemon", "Acacia", "Schinus", "Laurus", "Photinia"]) {
        return T::Olive;
    }
    if named(&["Amelanchier", "Cotoneaster", "Lagerstroemia", "Parrotia"]) {
        return T::Fruit;
    }
    let evergreen = t.leaf_cycle == Some(LeafCycle::Evergreen);
    match t.genus {
        Some(G::Quercus) if evergreen => T::LiveOak,
        Some(G::Quercus) => T::Oak,
        Some(G::Fagus | G::Carpinus) => T::Beech,
        Some(G::Tilia | G::Corylus | G::Catalpa | G::Paulownia) => T::Linden,
        Some(G::Ulmus | G::Celtis) => T::Elm,
        Some(G::Zelkova) => T::Zelkova,
        Some(G::Fraxinus | G::Juglans | G::Ailanthus | G::Koelreuteria) => T::Ash,
        Some(G::Robinia | G::Gleditsia) => T::Locust,
        Some(G::Aesculus) => T::Chestnut,
        Some(G::Malus | G::Pyrus | G::Sorbus | G::Cornus | G::Cercis | G::Alnus) => T::Fruit,
        Some(G::Crataegus) => T::Hawthorn,
        Some(G::Magnolia) => T::Magnolia,
        Some(G::Eucalyptus) => T::Gum,
        Some(G::Olea) => T::Olive,
        Some(G::Ilex | G::Ficus) => T::LiveOak,
        Some(G::Prosopis | G::Parkinsonia) => T::Desert,
        Some(G::Betula) => T::Birch,
        Some(G::Platanus) => T::Plane,
        Some(G::Acer | G::Liquidambar) => T::Maple,
        Some(G::Populus) => T::Poplar,
        Some(G::Ginkgo) => T::Ginkgo,
        Some(G::Cupressus | G::Thuja) => T::Cypress,
        Some(G::Taxus) => T::Yew,
        Some(G::Salix) => T::Willow,
        Some(G::Prunus) => T::Blossom,
        Some(G::Pinus) => T::Pine,
        Some(G::Cedrus) => T::Cedar,
        Some(G::Sequoia) => T::Redwood,
        Some(G::Picea | G::Abies | G::Larix) => T::Fir,
        Some(G::Washingtonia | G::Phoenix) => T::Palm,
        None if t.leaf_type == Some(LeafType::Needleleaved) => if seed & 3 == 0 { T::Pine } else { T::Fir },
        None if t.height_m < 5.0 => [T::Fruit, T::Zelkova, T::Blossom][seed as usize % 3],
        None => home.usual(seed),
    }
}

pub fn evergreen(t: Option<&sim::map::Tree>, look: TreeLook) -> bool {
    let usual = matches!(look, T::Pine | T::Cedar | T::Fir | T::Redwood | T::Cypress | T::Yew | T::Palm | T::FanPalm | T::Olive | T::LiveOak | T::Gum | T::Saguaro | T::Agave);
    t.and_then(|t| t.leaf_cycle).map_or(usual, |c| c == LeafCycle::Evergreen)
}

#[derive(Clone, Copy)]
struct Habit {
    low: f32,
    a: f32,
    b: f32,
    cluster: f32,
    count: usize,
    flat: f32,
    lai: f32,
    droop: f32,
    stems: usize,
    leader: f32,
    lift: f32,
    roll: f32,
    gaps: f32,
}

const DOME: Habit = Habit { low: 0.06, a: 0.42, b: 0.5, cluster: 0.23, count: 74, flat: 0.62, lai: 4.2, droop: 0.0, stems: 1, leader: 0.55, lift: 0.15, roll: 0.9, gaps: 0.14 };

impl TreeLook {
    pub fn palm(self) -> bool {
        matches!(self, T::Palm | T::FanPalm)
    }

    pub fn hedge(self) -> bool {
        self >= T::HedgePrivet
    }

    pub fn spire(self) -> bool {
        matches!(self, T::Fir | T::Redwood | T::Cypress | T::Poplar | T::Yew | T::Saguaro)
    }

    fn habit(self) -> Habit {
        match self {
            T::Oak => Habit { a: 0.4, b: 0.42, cluster: 0.25, count: 70, leader: 0.42, gaps: 0.2, ..DOME },
            T::Beech => Habit { a: 0.36, b: 0.5, count: 84, flat: 0.4, lift: 0.05, roll: 0.45, lai: 4.8, gaps: 0.08, ..DOME },
            T::Linden => Habit { a: 0.34, b: 0.66, cluster: 0.2, count: 88, leader: 0.82, lift: -0.15, lai: 4.8, gaps: 0.06, ..DOME },
            T::Elm => Habit { a: 0.9, b: 0.36, cluster: 0.22, count: 80, flat: 0.58, droop: 0.25, leader: 0.35, lift: -0.15, roll: 0.5, gaps: 0.2, ..DOME },
            T::Zelkova => Habit { a: 1.25, b: 0.3, cluster: 0.22, count: 76, flat: 0.6, leader: 0.25, stems: 3, lift: 0.3, roll: 0.5, gaps: 0.12, ..DOME },
            T::Ash => Habit { a: 0.6, b: 0.5, cluster: 0.21, count: 66, flat: 0.55, lai: 3.2, gaps: 0.28, ..DOME },
            T::Locust => Habit { a: 0.7, b: 0.45, cluster: 0.23, count: 60, flat: 0.52, lai: 3.2, leader: 0.5, lift: 0.0, roll: 0.5, gaps: 0.3, ..DOME },
            T::Chestnut => Habit { a: 0.3, b: 0.52, cluster: 0.24, count: 76, flat: 0.7, leader: 0.7, lai: 5.0, lift: 0.0, roll: 0.6, gaps: 0.05, ..DOME },
            T::Fruit | T::Hawthorn => Habit { a: 0.6, b: 0.5, cluster: 0.27, count: 54, leader: 0.3, stems: 2, lai: 3.8, ..DOME },
            T::Magnolia => Habit { a: 0.34, b: 0.6, cluster: 0.24, count: 64, leader: 0.75, lift: 0.4, lai: 4.4, ..DOME },
            T::Gum => Habit { a: 0.8, b: 0.55, cluster: 0.22, count: 30, flat: 0.6, lai: 2.0, droop: 0.25, leader: 0.6, lift: -0.9, gaps: 0.2, ..DOME },
            T::Olive => Habit { a: 0.5, b: 0.45, cluster: 0.24, count: 54, lai: 3.4, stems: 2, leader: 0.35, lift: 0.3, gaps: 0.2, ..DOME },
            T::LiveOak => Habit { a: 0.5, b: 0.4, cluster: 0.25, count: 70, flat: 0.55, lai: 5.0, stems: 2, leader: 0.35, gaps: 0.1, ..DOME },
            T::Desert => Habit { a: 0.9, b: 0.36, cluster: 0.24, count: 64, flat: 0.45, lai: 2.4, droop: 0.25, stems: 3, leader: 0.2, lift: -0.1, gaps: 0.22, ..DOME },
            T::Maple => Habit { a: 0.42, b: 0.6, cluster: 0.23, count: 84, leader: 0.6, lift: 0.0, roll: 0.6, lai: 4.8, gaps: 0.08, ..DOME },
            T::Birch => Habit { a: 0.4, b: 0.8, cluster: 0.23, count: 72, flat: 0.8, lai: 3.6, droop: 0.6, leader: 0.92, lift: -0.8, gaps: 0.2, ..DOME },
            T::Plane => Habit { a: 0.55, b: 0.48, cluster: 0.23, count: 76, flat: 0.55, leader: 0.5, lai: 3.8, gaps: 0.2, ..DOME },
            T::Ginkgo => Habit { a: 0.4, b: 0.7, cluster: 0.24, count: 52, flat: 0.6, leader: 0.85, lift: 0.4, lai: 3.2, gaps: 0.24, ..DOME },
            T::Pine => Habit { low: 0.12, a: 0.6, b: 0.4, cluster: 0.24, count: 46, flat: 0.45, lai: 3.4, leader: 0.82, lift: 0.5, roll: 1.2, gaps: 0.28, ..DOME },
            T::Cedar => Habit { low: 0.1, a: 0.45, b: 0.55, cluster: 0.28, count: 62, flat: 0.2, lai: 4.0, leader: 0.88, lift: 0.1, roll: 0.35, gaps: 0.16, ..DOME },
            T::Poplar => Habit { low: 0.02, a: 0.26, b: 0.42, cluster: 0.4, count: 84, flat: 1.3, lai: 4.2, leader: 0.95, lift: 0.8, gaps: 0.04, ..DOME },
            T::Willow => Habit { a: 0.6, b: 0.45, cluster: 0.26, count: 52, lai: 3.6, droop: 0.5, leader: 0.4, lift: -0.9, gaps: 0.1, ..DOME },
            T::Blossom => Habit { a: 0.8, b: 0.42, cluster: 0.26, count: 60, leader: 0.25, lift: 0.1, lai: 3.8, ..DOME },
            _ => DOME,
        }
    }

    pub fn bark(self) -> (Vec3, Sprig, f32) {
        let (c, layer, tile) = match self {
            T::Birch => (candy(200, 195, 184), Sprig::White, 1.25),
            T::Plane => (candy(168, 160, 132), Sprig::Mottle, 0.8),
            T::Gum => (candy(188, 176, 152), Sprig::Mottle, 1.1),
            T::Pine => (candy(140, 98, 72), Sprig::Plate, 0.7),
            T::Redwood => (candy(130, 82, 58), Sprig::Fibre, 0.7),
            T::Cedar | T::Fir => (candy(104, 90, 78), Sprig::Plate, 0.45),
            T::Cypress | T::Yew | T::Juniper => (candy(114, 84, 64), Sprig::Fibre, 0.45),
            T::Beech => (candy(138, 134, 124), Sprig::Smooth, 0.9),
            T::Blossom => (candy(108, 78, 66), Sprig::Smooth, 0.45),
            T::Zelkova | T::Magnolia | T::Fruit | T::Hawthorn => (candy(122, 112, 100), Sprig::Smooth, 0.6),
            T::Poplar | T::Ginkgo | T::Locust => (candy(120, 110, 98), Sprig::Furrow, 0.6),
            T::Linden | T::Maple => (candy(112, 102, 90), Sprig::Furrow, 0.45),
            T::Olive | T::Desert => (candy(104, 94, 82), Sprig::Furrow, 0.4),
            T::Palm | T::FanPalm => (candy(142, 126, 104), Sprig::Ringed, 0.9),
            T::Saguaro => (candy(104, 126, 78), Sprig::Skin, 0.9),
            T::Boxwood | T::Bush | T::Laurel | T::Rosebush | T::Flowering | T::Hydrangea => (candy(112, 94, 74), Sprig::Smooth, 0.3),
            _ => (candy(102, 90, 76), Sprig::Furrow, 0.55),
        };
        (c.to_linear().to_vec3(), layer, tile)
    }

    pub fn sprig(self) -> Sprig {
        let leafy = crate::season::now().leaves > 0.6;
        match self {
            T::Oak | T::LiveOak => Sprig::Oak,
            T::Beech => Sprig::Beech,
            T::Linden => Sprig::Linden,
            T::Elm | T::Zelkova => Sprig::Elm,
            T::Ash => Sprig::Ash,
            T::Locust => Sprig::Locust,
            T::Chestnut => Sprig::Chestnut,
            T::Maple => Sprig::Maple,
            T::Plane => Sprig::Plane,
            T::Birch => Sprig::Birch,
            T::Poplar => Sprig::Poplar,
            T::Ginkgo => Sprig::Ginkgo,
            T::Desert => Sprig::Mesquite,
            T::Pine => Sprig::Pine,
            T::Cedar => Sprig::Cedar,
            T::Fir => Sprig::Fir,
            T::Redwood | T::Yew => Sprig::Yew,
            T::Cypress | T::Juniper => Sprig::Cypress,
            T::Hawthorn => Sprig::Hawthorn,
            T::Fruit => Sprig::Cherry,
            T::Blossom if (80.0..125.0).contains(&crate::lighting::day_of_year()) => Sprig::Blossom,
            T::Blossom => Sprig::Cherry,
            T::Magnolia | T::Laurel => Sprig::Magnolia,
            T::Olive => Sprig::Olive,
            T::Gum => Sprig::Gum,
            T::Willow => Sprig::Willow,
            T::Palm => Sprig::Frond,
            T::FanPalm => Sprig::Fan,
            T::Boxwood | T::HedgeBox => Sprig::Box,
            T::HedgePrivet => Sprig::Privet,
            T::HedgeLaurel => Sprig::Magnolia,
            T::HedgeYew => Sprig::Yew,
            T::HedgeBeech => Sprig::Beech,
            T::HedgeHawthorn => Sprig::Hawthorn,
            T::Bush => Sprig::Privet,
            T::Rosebush if leafy => Sprig::Rose,
            T::Flowering if leafy => Sprig::Bloom,
            T::Hydrangea if leafy => Sprig::Hydrangea,
            T::Rosebush => Sprig::Privet,
            T::Flowering | T::Hydrangea => Sprig::Rhodo,
            T::Agave | T::Saguaro => Sprig::Agave,
        }
    }

    fn fall(self, variant: u32) -> Color {
        let of = |list: [Color; 3]| list[variant as usize % 3];
        match self {
            T::Maple => of([candy(208, 92, 36), candy(188, 54, 36), candy(218, 150, 48)]),
            T::Fruit | T::Blossom | T::Hawthorn => of([candy(196, 92, 44), candy(172, 60, 42), candy(206, 134, 52)]),
            T::Birch | T::Poplar | T::Elm | T::Linden | T::Ash | T::Locust | T::Ginkgo => of([candy(220, 180, 60), candy(206, 168, 66), candy(196, 152, 50)]),
            T::Zelkova => of([candy(176, 80, 46), candy(198, 120, 48), candy(160, 66, 44)]),
            _ => of([candy(168, 112, 54), candy(186, 134, 60), candy(142, 88, 48)]),
        }
    }

    pub fn litter(self, seed: u32) -> Vec3 {
        let c = match seed % 5 {
            0 | 1 => candy(112, 82, 54),
            2 => candy(140, 112, 66),
            3 => candy(96, 104, 54),
            _ => shade(self.fall(seed / 5), 0.8),
        };
        c.to_linear().to_vec3()
    }

    fn tint(self, variant: u32) -> Color {
        let of = |list: [Color; 3]| list[variant as usize % 3];
        match self {
            T::Pine => candy(84, 108, 62),
            T::Cedar => of([candy(94, 118, 94), candy(86, 112, 74), candy(98, 120, 98)]),
            T::Fir => of([candy(74, 98, 58), candy(88, 108, 78), candy(66, 92, 60)]),
            T::Redwood => candy(80, 106, 58),
            T::Yew | T::HedgeYew => candy(72, 98, 50),
            T::Cypress | T::Juniper => of([candy(78, 102, 58), candy(84, 108, 74), candy(70, 98, 54)]),
            T::Laurel | T::Magnolia | T::HedgeLaurel => candy(74, 106, 46),
            T::Boxwood | T::HedgeBox => of([candy(74, 102, 44), candy(84, 110, 50), candy(66, 96, 42)]),
            T::Bush | T::HedgePrivet => of([candy(86, 114, 54), candy(104, 126, 60), candy(72, 100, 56)]),
            T::Rosebush | T::Flowering => candy(76, 106, 54),
            T::Hydrangea => candy(92, 126, 58),
            T::Birch | T::Poplar => of([candy(112, 136, 62), candy(100, 128, 60), candy(116, 138, 70)]),
            T::Ash => of([candy(98, 126, 58), candy(106, 130, 62), candy(90, 118, 56)]),
            T::Locust => of([candy(122, 146, 66), candy(134, 152, 72), candy(112, 138, 62)]),
            T::Ginkgo => candy(128, 152, 74),
            T::Desert => of([candy(126, 142, 76), candy(116, 134, 82), candy(136, 148, 78)]),
            T::Olive => of([candy(118, 130, 98), candy(106, 122, 84), candy(124, 132, 104)]),
            T::LiveOak => of([candy(74, 100, 52), candy(82, 104, 58), candy(68, 94, 50)]),
            T::Gum => of([candy(118, 136, 100), candy(108, 126, 88), candy(122, 136, 108)]),
            T::Willow => candy(128, 150, 76),
            T::Chestnut => candy(78, 112, 48),
            T::HedgeBeech => candy(98, 128, 54),
            T::Beech => of([candy(96, 126, 54), candy(88, 118, 50), candy(92, 44, 48)]),
            T::Oak => of([candy(88, 116, 52), candy(96, 120, 56), candy(80, 108, 50)]),
            T::Plane => of([candy(106, 132, 62), candy(96, 124, 58), candy(112, 134, 66)]),
            T::Maple => of([candy(88, 120, 54), candy(82, 112, 52), candy(100, 126, 60)]),
            T::Agave => candy(134, 152, 134),
            T::Saguaro => candy(104, 126, 78),
            T::Palm | T::FanPalm => candy(98, 124, 60),
            _ => of([candy(88, 120, 54), candy(98, 126, 60), candy(80, 110, 54)]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub look: TreeLook,
    size: u8,
    ratio: u8,
    variant: u8,
    full: u8,
    autumn: u8,
}

const SIZES: [f32; 8] = [0.5, 0.9, 1.6, 3.0, 5.5, 9.0, 13.5, 20.0];
const RATIOS: [f32; 6] = [0.16, 0.28, 0.42, 0.62, 0.9, 1.4];

fn nearest(list: &[f32], v: f32) -> u8 {
    (0..list.len()).min_by(|&a, &b| (list[a] / v).ln().abs().total_cmp(&(list[b] / v).ln().abs())).unwrap_or(0) as u8
}

impl Key {
    pub fn new(look: TreeLook, tall: f32, r: f32, leaves: (f32, f32), seed: u32) -> Key {
        let size = nearest(&SIZES, tall);
        Key { look, size, ratio: nearest(&RATIOS, r / tall), variant: (seed % if size < 4 { 2 } else { 3 }) as u8, full: (leaves.0 * 4.0).round() as u8, autumn: (leaves.1 * 4.0).round() as u8 }
    }

    pub fn bare(&self) -> bool {
        self.full < 3
    }

    pub fn dims(&self) -> (f32, f32) {
        let tall = SIZES[self.size as usize];
        (tall, tall * RATIOS[self.ratio as usize])
    }
}

pub struct Model {
    pub near: LeafGeo,
    pub mid: LeafGeo,
    pub far: LeafGeo,
}

struct Limb {
    path: Vec<(Vec3, f32)>,
    rank: usize,
}

struct Puff {
    at: Vec3,
    size: f32,
    n: Vec3,
    ao: f32,
    flex: f32,
    rank: usize,
}

struct Grow {
    r: Rng,
    sprays: Vec<Card>,
    limbs: Vec<Limb>,
    puffs: Vec<Puff>,
    cores: Vec<(Vec3, Vec3)>,
    tall: f32,
    rad: f32,
    trunk: f32,
    sprig: Sprig,
    petal: u8,
    squash: u8,
    span: f32,
    tint: Vec3,
    fold: f32,
}

fn fan(k: usize, n: usize) -> Vec3 {
    let y = 1.0 - 2.0 * (k as f32 + 0.5) / n as f32;
    let a = k as f32 * 2.399963;
    let r = (1.0 - y * y).sqrt();
    Vec3::new(a.cos() * r, y, a.sin() * r)
}

impl Grow {
    fn wild(&mut self) -> Vec3 {
        Vec3::new(self.r.within(-1.0, 1.0), self.r.within(-1.0, 1.0), self.r.within(-1.0, 1.0))
    }

    fn limb(&mut self, from: Vec3, to: Vec3, r0: f32, r1: f32, lift: f32, rank: usize) -> Vec<(Vec3, f32)> {
        let n = [8, 6, 4, 3][rank.min(3)];
        let d = to - from;
        let kink = self.wild() * d.length() * 0.06;
        let path: Vec<(Vec3, f32)> = (0..=n).map(|i| {
            let t = i as f32 / n as f32;
            let bow = (t * PI).sin();
            (from + d * t + Vec3::Y * lift * bow * d.length() + kink * (t * TAU).sin(), r0 + (r1 - r0) * t.powf(0.75))
        }).collect();
        self.limbs.push(Limb { path: path.clone(), rank });
        path
    }

    fn spray(&mut self, at: Vec3, dir: Vec3, face: Vec3, roll: f32, long: f32, n: Vec3, ao: f32, flex: f32) {
        let dir = dir.normalize_or(Vec3::Y);
        let level = dir.cross(face).normalize_or(dir.any_orthonormal_vector());
        let side = Quat::from_axis_angle(dir, self.r.within(-roll, roll)) * level;
        let side = if self.r.f() < 0.5 { -side } else { side };
        let (tone, warm) = (self.r.within(0.8, 1.22), self.r.within(-0.12, 0.13));
        let tint = self.tint * tone * Vec3::new(1.0 + warm, 1.0, 1.0 - warm);
        self.sprays.push(Card { at, u: side * long * 0.5, v: dir * long, n, sprig: self.sprig, petal: self.petal, tint, ao, flex });
    }

    fn crown(&mut self, look: TreeLook) {
        let h = look.habit();
        self.squash = ((1.0 - h.flat.min(1.0)) * 7.0).round() as u8;
        let low = self.tall * h.low;
        let span = self.tall - low;
        let peak = h.a / (h.a + h.b);
        let widest = peak.powf(h.a) * (1.0 - peak).powf(h.b);
        let swell: Vec<(Vec3, f32)> = (0..6).map(|_| (self.wild().normalize_or(Vec3::X), self.r.within(-0.34, 0.22))).collect();
        let reach = |t: f32, d: Vec3| {
            let lumps: f32 = swell.iter().map(|(a, k)| k * a.dot(d).max(0.0).powi(2)).sum();
            (t.max(0.02).powf(h.a) * (1.0 - t).max(0.02).powf(h.b) / widest * (1.0 + lumps)).min(1.1)
        };
        let m = self.rad.min(span * 0.6);
        let count = ((h.count as f32 * (self.tall / 11.0).powf(0.4).clamp(0.45, 1.15) * (span / (2.0 * self.rad)).clamp(0.85, 1.7)) as usize).max(16);
        let mut tufts: Vec<(Vec3, f32)> = Vec::new();
        for k in 0..count {
            let t = ((k as f32 + self.r.f()) / count as f32).powf(0.85) * 0.94 + 0.04;
            let a = k as f32 * 2.399963 + self.r.within(-0.5, 0.5);
            let d = Vec3::new(a.cos(), 0.0, a.sin());
            let size = m * h.cluster * (self.r.within(0.62, 1.4)) * (1.1 - 0.35 * t) * (74.0 / count as f32).cbrt().max(0.82);
            let edge = (reach(t, (d + Vec3::Y * (t * 2.0 - 1.0)).normalize()) * self.rad - size * 0.7).max(0.0);
            let out = edge * (0.12 + 0.88 * self.r.f().powf(0.42));
            if self.r.f() < h.gaps && k > 3 && k + 4 < count {
                continue;
            }
            let y = (low + span * t).min(self.tall - size * h.flat);
            tufts.push((d * out + Vec3::Y * (y - out * h.droop * 0.25), size));
        }
        let mut stems: Vec<Vec<(Vec3, f32)>> = Vec::new();
        for s in 0..h.stems {
            let a = TAU * s as f32 / h.stems as f32 + self.r.f();
            let lean = if h.stems > 1 { Vec3::new(a.cos(), 0.0, a.sin()) * self.rad * 0.35 } else { self.wild() * self.rad * 0.08 };
            let r0 = self.trunk * if h.stems > 1 { 0.75 } else { 1.0 };
            stems.push(self.limb(Vec3::ZERO, Vec3::Y * self.tall * h.leader.max(0.3) + Vec3::new(lean.x, 0.0, lean.z), r0, r0 * 0.2, 0.0, 0));
        }
        let mains = 7 + count / 9;
        let trunks = stems.len();
        for k in 0..mains {
            let (tc, _) = tufts[(k * tufts.len() / mains + tufts.len() / (2 * mains)).min(tufts.len() - 1)];
            let trunk = &stems[k % trunks];
            let t = (tc.y / self.tall * 0.62).clamp(0.04, 0.85) / h.leader.max(0.3);
            let (from, r0) = trunk[(t * 8.0).min(7.0) as usize];
            let to = tc.lerp(from, 0.1);
            let path = self.limb(from, to, r0 * 0.5, (r0 * 0.12).max(0.008), 0.1 - h.droop * 0.12, 1);
            stems.push(path);
        }
        let area = PI * self.rad * self.rad * h.lai * (0.55 + 0.45 * (span / (2.0 * self.rad)).min(2.2));
        let want = area / (self.span * self.span * 0.26);
        let total = want.clamp(90.0, 13000.0);
        self.span *= (want / total).sqrt().clamp(0.7, 1.2);
        let bulk: f32 = tufts.iter().map(|t| t.1 * t.1).sum();
        for (ti, &(tc, tr)) in tufts.iter().enumerate() {
            let below = tc - Vec3::Y * tr * 0.4;
            let best = stems.iter().flat_map(|l| l.iter().skip(2)).filter(|p| p.0.y < tc.y + 0.2).min_by(|a, b| a.0.distance_squared(below).total_cmp(&b.0.distance_squared(below))).copied();
            let (from, r0) = best.unwrap_or((Vec3::Y * low, self.trunk * 0.3));
            let hub = if from.distance(tc) > 0.15 { self.limb(from, tc, (r0 * 0.55).min(0.015 + self.tall * 0.003), 0.005, 0.07, 2)[3].0 } else { from };
            let share = (total * tr * tr / bulk).max(4.0);
            let tips = ((share / 7.0).round() as usize).clamp(3, 12);
            let each = (share / tips as f32).round().max(1.0) as usize;
            let mut heart = Vec3::ZERO;
            for k in 0..tips {
                let d = (fan(k, tips) + self.wild() * 0.45).normalize() * Vec3::new(1.0, h.flat, 1.0);
                let tip = tc + d * tr * self.r.within(0.75, 1.1) - Vec3::Y * h.droop * tr * self.r.f() * 0.7;
                let path = self.limb(hub, tip, 0.008, 0.003, 0.05, 3);
                heart += tip / tips as f32;
                for s in 0..each {
                    let f = 0.3 + 0.7 * (s as f32 + self.r.f()) / each as f32;
                    let i = ((f * 3.0) as usize).min(2);
                    let at = path[i].0.lerp(path[i + 1].0, (f * 3.0 - i as f32).min(1.0)) + self.wild() * tr * 0.09;
                    let along = (path[i + 1].0 - path[i].0).normalize_or(Vec3::Y);
                    let out = (tip - tc).normalize_or(Vec3::Y);
                    let dir = along * 0.5 + out * 0.45 + self.wild() * 0.6 * Vec3::new(1.0, 0.7, 1.0) + Vec3::Y * h.lift * 1.3;
                    let (n, ao, deep) = self.crust(at, d, low, span, &reach);
                    let long = self.span * self.r.within(0.75, 1.2);
                    self.spray(at, dir, Vec3::Y + d * 0.6, h.roll, long, n, ao, 0.25 + 0.7 * deep);
                }
            }
            let balls = if self.tall > 7.0 { 8 } else { 5 };
            let pr = (tr * 0.5 * (h.lai / 4.2).sqrt()).max(self.span * 0.45);
            for k in 0..balls {
                let d = (fan(k, balls) + self.wild() * 0.25) * Vec3::new(1.0, h.flat, 1.0);
                let at = tc.lerp(heart, 0.5) + d * tr * self.r.within(0.25, 0.8) - Vec3::Y * h.droop * tr * 0.3;
                let (n, ao, deep) = self.crust(at, d, low, span, &reach);
                let size = pr * self.r.within(0.6, 1.15);
                self.puffs.push(Puff { at, size: size * if k == 0 { 1.3 } else { 1.0 }, n, ao, flex: 0.25 + 0.7 * deep, rank: if k == 0 { ti % 3 } else { 9 } });
            }
        }
    }

    fn crust(&self, at: Vec3, d: Vec3, low: f32, span: f32, reach: &impl Fn(f32, Vec3) -> f32) -> (Vec3, f32, f32) {
        let t = ((at.y - low) / span).clamp(0.0, 1.0);
        let side = Vec3::new(at.x, 0.0, at.z);
        let round = side.normalize_or(Vec3::Y);
        let deep = (side.length() / (reach(t, (round + Vec3::Y * (t * 2.0 - 1.0)).normalize()) * self.rad).max(0.1)).min(1.0).max(t * t);
        let ao = (0.45 + 0.55 * deep * deep) * (0.68 + 0.32 * t) * (0.76 + 0.24 * (d.y * 0.5 + 0.5));
        (d * 0.5 + round * 0.6 * side.length() / self.rad + Vec3::Y * (t * 1.1 - 0.12), ao, deep)
    }

    fn bush(&mut self, look: TreeLook) {
        let (n, m) = (if self.rad > 0.6 { 11 } else { 8 }, self.rad.min(self.tall));
        let mut puffs = vec![(Vec3::Y * self.tall * 0.5, m * 0.56)];
        for k in 0..n {
            let a = TAU * (k as f32 + self.r.f() * 0.5) / n as f32;
            let rp = m * self.r.within(0.34, 0.5);
            let out = (self.rad - rp).max(0.0) * self.r.within(0.75, 1.0);
            let y = (self.tall * if k % 2 == 0 { self.r.within(0.1, 0.3) } else { self.r.within(0.36, 0.64) }).clamp(rp * 0.55, (self.tall - rp * 0.9).max(rp * 0.6));
            puffs.push((Vec3::new(a.cos() * out, y, a.sin() * out), rp));
        }
        let top = m * self.r.within(0.36, 0.44);
        puffs.push((Vec3::new(self.r.within(-0.15, 0.15) * m, self.tall - top, self.r.within(-0.15, 0.15) * m), top));
        for &(c, rp) in &puffs.clone() {
            let path = self.limb(Vec3::new(c.x * 0.2, -0.05, c.z * 0.2), c, 0.012 + self.tall * 0.006, 0.005, 0.05, 1);
            for k in 0..3 {
                let d = (fan(k, 3) + self.wild() * 0.5).normalize();
                self.limb(path[4].0, c + d * rp * 0.8, 0.005, 0.003, 0.0, 3);
            }
            self.cores.push((c, Vec3::new(rp * 0.6, rp * 0.56, rp * 0.6)));
        }
        let clipped = look == T::Boxwood;
        let span = self.span.min(m * 0.45).max(0.14);
        let centre = Vec3::Y * self.tall * 0.42;
        let per = puffs.iter().map(|p| (4.0 * PI * p.1 * p.1 * if clipped { 3.0 } else { 2.3 } / (span * span)).clamp(14.0, 700.0)).collect::<Vec<_>>();
        let squeeze = (5200.0 / per.iter().sum::<f32>()).min(1.0);
        let grow = (1.0 / squeeze).sqrt();
        for (pi, &(pc, rp)) in puffs.iter().enumerate() {
            let count = (per[pi] * squeeze) as usize;
            for k in 0..count {
                let d = (fan(k, count) + self.wild() * 0.3).normalize();
                let at = pc + d * rp * self.r.within(0.55, 0.9) * Vec3::new(1.0, 0.9, 1.0);
                if at.y < 0.02 || puffs.iter().enumerate().any(|(j, &(qc, qr))| j != pi && at.distance(qc) < qr * 0.62) {
                    continue;
                }
                let e = (at - centre) / Vec3::new(self.rad, self.tall * 0.58, self.rad);
                let ao = (0.52 + 0.48 * ((e.length() - 0.3) / 0.6).clamp(0.0, 1.0)) * (0.66 + 0.34 * (at.y / self.tall).clamp(0.0, 1.0)) * (0.72 + 0.28 * (d.y * 0.5 + 0.5));
                let dir = d * 0.35 + Vec3::Y * 0.45 + self.wild() * if clipped { 1.1 } else { 0.8 };
                let long = span * grow * self.r.within(0.75, 1.2);
                self.spray(at, dir, d, 0.7, long, d * 0.8 + e * 0.7 + Vec3::Y * 0.18, ao, 0.2 + 0.4 * e.length().min(1.0));
            }
            for k in 0..5 {
                let d = (fan(k, 5) + self.wild() * 0.2).normalize();
                let at = pc + d * rp * 0.5;
                let ao = (0.5 + 0.5 * (at.y / self.tall).clamp(0.0, 1.0)) * (0.8 + 0.2 * d.y);
                self.puffs.push(Puff { at, size: rp * 0.62, n: d + (at - centre).normalize_or(Vec3::Y) + Vec3::Y * 0.3, ao, flex: 0.3, rank: if k == 0 { pi % 3 } else { 9 } });
            }
        }
    }

    fn fir(&mut self) {
        self.limb(Vec3::ZERO, Vec3::Y * self.tall * 0.98, self.trunk, 0.012, 0.0, 0);
        let whorls = (self.tall / 0.42).clamp(8.0, 40.0) as usize;
        let k = self.span;
        for w in 0..whorls {
            let t = (w as f32 + 0.3) / whorls as f32;
            let reach = self.rad * (1.0 - t).powf(0.8) * self.r.within(0.78, 1.04) + 0.1;
            let n = if reach > 1.0 { 8 } else { 6 };
            for b in 0..n {
                let a = TAU * (b as f32 + self.r.f() * 0.6) / n as f32 + w as f32 * 0.7;
                let d = Vec3::new(a.cos(), 0.0, a.sin());
                let (len, droop) = (reach * self.r.within(0.75, 1.06), 0.34 - t * 0.6 + self.r.within(-0.08, 0.08));
                let from = Vec3::Y * (self.tall * t);
                let dir = (d - Vec3::Y * droop).normalize();
                let path = self.limb(from, from + dir * len * 0.85 + Vec3::Y * len * 0.08, 0.006 + len * 0.008, 0.004, -0.05, 1);
                let side = Vec3::new(-d.z, 0.0, d.x);
                let steps = (len / (k * 0.24)).ceil().max(1.0) as usize;
                for s in 0..steps {
                    let f = (s as f32 + 0.4) / steps as f32;
                    let at = path[((f * 6.0) as usize).min(5)].0.lerp(path[((f * 6.0) as usize + 1).min(6)].0, (f * 6.0).fract());
                    let ao = (0.4 + 0.6 * f) * (0.72 + 0.28 * t);
                    let n = d * 0.8 + Vec3::Y * 0.7;
                    for q in [-1.0f32, 1.0] {
                        let long = k * (0.55 + 0.6 * (1.0 - f)) * self.r.within(0.8, 1.15);
                        let out = dir * 0.75 + side * q * 0.75 - Vec3::Y * self.r.within(0.0, 0.3);
                        self.spray(at, out, Vec3::Y + d * 0.4, 0.9, long.min(len * 0.9), n, ao, 0.15 + 0.4 * f);
                    }
                }
                self.spray(path[5].0, dir + Vec3::Y * 0.25, Vec3::Y, 0.5, (k * 0.9).min(len * 0.8), d + Vec3::Y * 0.5, 0.75 + 0.25 * t, 0.6);
                for (i, f) in [0.5f32, 0.95].into_iter().enumerate() {
                    let at = path[(f * 6.0) as usize].0 - Vec3::Y * len * 0.04;
                    let size = (len * [0.26, 0.17][i]).max(0.12);
                    self.puffs.push(Puff { at, size, n: d * 0.9 + Vec3::Y * 0.5, ao: (0.45 + 0.45 * f) * (0.7 + 0.3 * t), flex: 0.3, rank: if i == 1 && b % 2 == 0 { w % 3 } else { 9 } });
                }
            }
        }
        self.spray(Vec3::Y * self.tall * 0.93, Vec3::Y, Vec3::X, 1.5, self.tall * 0.07, Vec3::Y, 1.0, 0.5);
    }

    fn cypress(&mut self) {
        self.limb(Vec3::ZERO, Vec3::Y * self.tall * 0.8, self.trunk, 0.02, 0.0, 0);
        let wall = self.tall * self.rad * TAU * 0.7;
        let count = (wall * 2.6 / (self.span * self.span * 0.5)).clamp(60.0, 4200.0);
        let long = (wall * 2.6 / (count * 0.5)).sqrt().min(self.rad * 1.6);
        let lumps: Vec<(f32, f32)> = (0..5).map(|_| (self.r.f() * TAU, self.r.within(2.0, 7.0))).collect();
        let shell = |t: f32, a: f32| {
            let wave: f32 = lumps.iter().map(|(p, f)| (a * 2.0 + p + t * f).sin() * 0.035).sum();
            self.rad * (1.0 - t).powf(0.55) * (0.55 + 0.45 * (t * 9.0).min(1.0)) * (1.0 + wave)
        };
        let spots: Vec<(f32, f32, f32)> = (0..count as usize).map(|k| (((k as f32 + 0.5) / count).powf(1.15), k as f32 * 2.399963, 0.0)).collect();
        let radii: Vec<f32> = spots.iter().map(|&(t, a, _)| shell(t, a)).collect();
        let balls = ((wall / (self.rad * self.rad * 0.3)) as usize).clamp(14, 90);
        let inner: Vec<(f32, f32, f32)> = (0..balls).map(|k| { let (t, a) = ((k as f32 + 0.5) / balls as f32, k as f32 * 2.399963); (t, a, shell(t, a)) }).collect();
        for ((t, a, _), full) in spots.into_iter().zip(radii) {
            let w = full * self.r.within(0.62, 0.98);
            let d = Vec3::new(a.cos(), 0.0, a.sin());
            let dir = Vec3::Y + d * self.r.within(0.0, 0.45) + self.wild() * 0.18;
            let ao = (0.5 + 0.5 * (w / full.max(0.01))) * (0.72 + 0.28 * t);
            let at = d * (w - long * 0.1).max(0.0) + Vec3::Y * self.tall * t * 0.93;
            let stretch = long * self.r.within(0.8, 1.15) * (1.15 - 0.4 * t);
            self.spray(at, dir, d, 0.8, stretch, d + Vec3::Y * 0.3, ao, 0.15 + 0.3 * t);
        }
        for (k, (t, a, w)) in inner.into_iter().enumerate() {
            let d = Vec3::new(a.cos(), 0.0, a.sin());
            let size = (self.rad * 0.55 * (1.1 - 0.6 * t)).max(0.1);
            self.puffs.push(Puff { at: d * (w - size * 0.7).max(0.0) + Vec3::Y * (self.tall * t * 0.93 + size * 0.4), size, n: d + Vec3::Y * 0.3, ao: 0.6 + 0.35 * t, flex: 0.2, rank: k % 9 });
        }
    }

    fn hedge(&mut self) {
        let (len, half) = (super::plant::HEDGE, 0.4);
        let span = self.span.clamp(0.24, 0.36);
        let shape = |t: f32| half * (0.72 + 0.28 * (t * 3.5).min(1.0)) * (1.0 - 0.34 * ((t - 0.7) / 0.3).max(0.0).powi(2));
        let per = 3.2 / (span * span * 0.5);
        let area = len * (self.tall * 2.0 + half * 1.6);
        for k in 0..(area * per) as usize {
            let x = (k as f32 * 0.7549).fract() * len * 1.16 - len * 0.58;
            let s = (k as f32 * 0.5698).fract() * (self.tall * 2.0 + half * 1.6);
            let lump = 0.045 * ((x * 9.0).sin() + (s * 5.0 + x * 4.0).sin()) + 0.02 * (s * 23.0).sin();
            let (at, n) = if s < self.tall * 2.0 {
                let (t, side) = ((s % self.tall) / self.tall, if s < self.tall { 1.0 } else { -1.0 });
                if t < 0.1 && self.r.f() < 0.5 {
                    continue;
                }
                (Vec3::new(x, t * self.tall * 0.97, side * (shape(t) - span * 0.35 + lump)), Vec3::new(0.0, 0.25, side))
            } else {
                let z = (s - self.tall * 2.0) / (half * 1.6) * 2.0 - 1.0;
                (Vec3::new(x, self.tall - span * 0.45 + lump - 0.05 * z * z, z * half * 0.8), Vec3::new(0.0, 1.0, z * 0.5))
            };
            let dir = n * 0.35 + self.wild() + Vec3::Y * 0.4;
            let ao = (0.45 + 0.55 * (at.y / self.tall).min(1.0)) * self.r.within(0.72, 1.0);
            let long = span * self.r.within(0.7, 1.15) * if n.y > 0.9 && self.r.f() < 0.14 { 1.7 } else { 1.0 };
            self.spray(at - dir.normalize() * long * 0.4, dir, n, 0.6, long, n, ao, 0.1 + 0.1 * at.y);
        }
        for k in 0..5 {
            let foot = Vec3::new((k as f32 / 4.0 - 0.5) * len * 0.9 + self.r.within(-0.06, 0.06), -0.05, self.r.within(-0.14, 0.14));
            let top = foot + Vec3::new(self.r.within(-0.08, 0.08), self.tall * 0.6, self.r.within(-0.08, 0.08));
            let stem = self.limb(foot, top, 0.02, 0.01, 0.0, 1);
            for q in 0..3 {
                let d = self.wild() * Vec3::new(0.2, 0.0, 0.34);
                self.limb(stem[1 + q].0, stem[1 + q].0 + d + Vec3::Y * 0.12, 0.007, 0.004, 0.0, 3);
            }
        }
        let rows = (self.tall / 0.3).ceil().max(2.0) as usize;
        for j in 0..rows {
            let t = (j as f32 + 0.5) / rows as f32;
            for (x, side) in [(-0.25, 1.0), (0.25, 1.0), (-0.25, -1.0), (0.25, -1.0f32)] {
                self.puffs.push(Puff { at: Vec3::new(x * len, t * self.tall * 0.94, side * (shape(t) - 0.2)), size: 0.25, n: Vec3::new(0.0, 0.2, side), ao: 0.42 + 0.4 * t, flex: 0.1, rank: if j % 2 == 0 && x < 0.0 { 0 } else { 9 } });
            }
        }
        for (x, z) in [(-0.25, -0.12), (0.25, 0.12), (0.0, 0.0)] {
            self.puffs.push(Puff { at: Vec3::new(x * len, self.tall - 0.2, z), size: 0.25, n: Vec3::Y, ao: 0.85, flex: 0.1, rank: 9 });
        }
        for x in [-0.34, 0.0, 0.34] {
            self.cores.push((Vec3::new(x * len, self.tall * 0.54, 0.0), Vec3::new(0.25, self.tall * 0.4, 0.25)));
        }
    }

    fn rosette(&mut self) {
        for k in 0..26 {
            let (a, rise) = (k as f32 * 2.399963, 0.25 + 1.1 * (k as f32 / 26.0));
            let d = Vec3::new(a.cos(), 0.0, a.sin());
            let long = self.rad.max(self.tall) * self.r.within(0.85, 1.0);
            self.spray(d * 0.03, d + Vec3::Y * rise, Vec3::Y, 0.1, long, d + Vec3::Y, 0.5 + 0.5 * rise.min(1.0), 0.02);
        }
        self.puffs.push(Puff { at: Vec3::Y * self.tall * 0.4, size: self.rad * 0.7, n: Vec3::Y, ao: 0.8, flex: 0.0, rank: 0 });
    }

    fn saguaro(&mut self) {
        let r = (self.tall * 0.05).clamp(0.1, 0.3);
        let cap = |from: Vec3, to: Vec3, r: f32| (0..=8).map(|i| { let t = i as f32 / 8.0; (from.lerp(to, t), r * (1.0 - (t - 0.72).max(0.0).powi(2) * 11.0).max(0.12)) }).collect::<Vec<_>>();
        self.limbs.push(Limb { path: cap(Vec3::ZERO, Vec3::Y * self.tall, r), rank: 0 });
        for k in 0..3 {
            let a = k as f32 * 2.2 + self.r.f();
            let (d, y) = (Vec3::new(a.cos(), 0.0, a.sin()), self.tall * self.r.within(0.32, 0.55));
            let elbow = d * (r * 2.6) + Vec3::Y * (y + r);
            self.limbs.push(Limb { path: (0..=3).map(|i| { let t = i as f32 / 3.0; (Vec3::Y * y + (elbow - Vec3::Y * y) * t - Vec3::Y * (t * PI).sin() * r * 0.5, r * 0.6) }).collect(), rank: 0 });
            let top = self.tall * self.r.within(0.14, 0.34);
            self.limbs.push(Limb { path: cap(elbow - Vec3::Y * r * 0.3, elbow + Vec3::Y * top, r * 0.62), rank: 0 });
        }
    }
}

fn blob(l: &mut LeafGeo, c: Vec3, r: Vec3, card: &Card) {
    let path: Vec<(Vec3, f32)> = (0..=5).map(|i| { let a = (i as f32 / 5.0 - 0.5) * PI * 0.96; (c + Vec3::Y * r.y * a.sin(), r.x * a.cos()) }).collect();
    l.tube(&path, 8, card, r.x.max(0.1) * 2.0, |i, t| 1.0 + 0.12 * (t * TAU * 3.0 + i as f32 * 1.7).sin());
}

pub fn model(key: Key) -> Model {
    let (tall, rad) = key.dims();
    let (full, autumn) = (key.full as f32 / 4.0, key.autumn as f32 / 4.0);
    if key.look.palm() {
        return palm(key, rad);
    }
    let (bark, layer, tile) = key.look.bark();
    let sprig = key.look.sprig();
    let variant = key.variant as u32;
    let green = mix(key.look.tint(variant), candy(140, 168, 70), (1.0 - full) * 0.6 * (1.0 - autumn)).to_linear().to_vec3();
    let dull = |c: Vec3, k: f32| Vec3::splat(c.dot(Vec3::new(0.25, 0.65, 0.1))).lerp(c, k) * 0.92;
    let green = dull(green, 0.86);
    let falls = [0, 1].map(|k| dull(key.look.fall(variant + k).to_linear().to_vec3(), 0.74) * 0.85);
    let petal = match key.look { T::Blossom => 6, T::Hydrangea => [7, 1, 4][variant as usize % 3], _ => [1, 2, 4, 6, 3, 0][(variant + key.size as u32) as usize % 6] };
    let mut g = Grow { r: Rng(variant * 9001 + key.look as u32 * 777 + key.size as u32 * 31), sprays: Vec::new(), limbs: Vec::new(), puffs: Vec::new(), cores: Vec::new(), tall, rad, trunk: 0.035 + 0.011 * tall, sprig, petal, squash: 0, span: sprig.span().min(rad.max(tall * 0.2) * 0.62).max(0.16), tint: green, fold: 0.4 };
    match key.look {
        T::Fir | T::Redwood => { (g.fold, g.squash) = (-0.35, 4); g.fir() }
        T::Cypress | T::Juniper | T::Yew => g.cypress(),
        T::Bush | T::Boxwood | T::Laurel | T::Rosebush | T::Flowering | T::Hydrangea => g.bush(key.look),
        look if look.hedge() => g.hedge(),
        T::Agave => { g.fold = 0.7; g.rosette() }
        T::Saguaro => g.saguaro(),
        look => g.crown(look),
    }
    let bare = 4 - key.full as usize;
    let mut turn = Rng(variant + 5);
    let mut dress = |tint: Vec3, at: Vec3, k: usize| {
        let patch = 0.5 + 0.5 * (at.x * 1.1 + at.y * 0.9).sin() * (at.z * 1.2 - at.y * 0.5).cos();
        if k % 4 < bare { (Sprig::Twigs, bark * 1.1) } else { (sprig, tint.lerp(falls[0].lerp(falls[1], (patch * 0.7 + turn.f() * 0.5 - 0.35).clamp(0.0, 0.8)) * turn.within(0.65, 1.15), (autumn * 1.6 - 0.5 * patch - 0.35 * turn.f()).clamp(0.0, 1.0))) }
    };
    for (i, c) in g.sprays.iter_mut().enumerate() {
        (c.sprig, c.tint) = dress(c.tint, c.at, i);
        if c.sprig == Sprig::Twigs {
            (c.u, c.v, c.ao) = (c.u * 1.2, c.v * 1.2, 1.0);
        }
    }
    let mut k = 0;
    g.sprays.retain(|c| { k += 1; c.sprig != Sprig::Twigs || k % 5 < 2 });
    let sag = if key.look == T::Agave { 0.0 } else { 0.12 };
    let mut probe = LeafGeo::default();
    for c in &g.sprays {
        probe.spray(c, g.fold, sag);
    }
    let (reach, top) = probe.pos.iter().fold((0.01f32, 0.01f32), |(r, y), p| (r.max(p[0].hypot(p[2])), y.max(p[1])));
    let fit = if g.sprays.is_empty() || key.look.hedge() { Vec3::ONE } else { Vec3::new(rad / reach, tall / top, rad / reach) };
    let (mut near, mut mid, mut far) = (LeafGeo::default(), LeafGeo::default(), LeafGeo::default());
    let wood = Card { at: Vec3::ZERO, u: Vec3::ZERO, v: Vec3::ZERO, n: Vec3::Y, sprig: layer, petal: 0, tint: bark, ao: 0.8, flex: 0.0 };
    for l in &g.limbs {
        let path: Vec<(Vec3, f32)> = l.path.iter().map(|(p, r)| (*p * fit, *r)).collect();
        let smooth = |_: usize, _: f32| 1.0;
        near.tube(&path, [10, 7, 5, 3][l.rank.min(3)], &wood, tile, smooth);
        if l.rank < if key.bare() { 3 } else { 2 } {
            let rough: Vec<(Vec3, f32)> = path.iter().step_by(2).chain(if path.len() % 2 == 0 { path.last() } else { None }).copied().collect();
            mid.tube(&rough, [6, 4, 3][l.rank], &wood, tile, smooth);
        }
        if l.rank == 0 {
            let (a, b) = (path[0], path[path.len() - 1]);
            far.tube(&[a, b], 4, &wood, tile, smooth);
        }
    }
    let core = Card { sprig: Sprig::Thicket, tint: green * 0.9, ao: 0.75, ..wood };
    if !key.bare() {
        for (c, r) in &g.cores {
            blob(&mut near, *c * fit, *r * fit, &core);
        }
    }
    let fir = matches!(key.look, T::Fir | T::Redwood);
    for (i, c) in g.sprays.iter().enumerate() {
        let c = Card { at: c.at * fit, u: c.u * fit, v: c.v * fit, ..*c };
        near.spray(&c, g.fold, sag);
        let (every, grow) = if fir || matches!(key.look, T::Pine | T::Cedar) { (3, 1.6) } else { (3, 1.65) };
        if i % every == 0 {
            mid.card(&Card { at: c.at + c.v * 0.5, u: c.u * grow, v: c.v * grow * 0.5, ..c }, [0.0; 2], 1.0);
        }
    }
    let reachy = |p: &Puff| {
        let at = p.at * fit;
        let k = ((rad - p.size).max(0.0) / at.xz().length().max(0.01)).min(1.0);
        at * Vec3::new(k, 1.0, k)
    };
    for (i, p) in g.puffs.iter().enumerate() {
        let (kind, tint) = dress(g.tint * turn_tone(i), p.at, i);
        let at = reachy(p);
        let c = Card { at: at.with_y(at.y.min(tall - p.size * 0.8)), u: Vec3::ZERO, v: Vec3::ZERO, n: p.n, sprig: kind.canopy(), petal: match kind.canopy() { Sprig::CanopyBloom => petal, Sprig::CanopyNeedle | Sprig::CanopyBroad | Sprig::CanopyFine => g.squash, _ => 0 }, tint, ao: p.ao, flex: p.flex };
        if kind != Sprig::Twigs && !fir || i % 2 == 0 {
            mid.puff(&c, p.size * if fir { 1.1 } else { 1.0 });
        }
        if p.rank < 3 {
            far.puff(&Card { at: c.at * Vec3::new(0.94, 1.0, 0.94), ..c }, p.size * if g.cores.is_empty() { 1.9 } else { 1.5 });
        }
    }
    Model { near, mid, far }
}

fn turn_tone(i: usize) -> f32 {
    0.86 + 0.26 * ((i as f32 * 0.618).fract())
}

fn palm(key: Key, rad: f32) -> Model {
    let mut r = Rng(key.variant as u32 * 31 + 7);
    let fan = key.look == T::FanPalm;
    let tint = key.look.tint(0).to_linear().to_vec3() * 1.1;
    let (mut near, mut mid, mut far) = (LeafGeo::default(), LeafGeo::default(), LeafGeo::default());
    let count = if fan { 42 } else { 34 };
    for k in 0..count {
        let a = k as f32 * 2.399963 + r.within(-0.2, 0.2);
        let d = Vec3::new(a.cos(), 0.0, a.sin());
        let f = k as f32 / (count - 1) as f32;
        let rise = 1.3 - if fan { 2.6 } else { 1.9 } * f;
        let old = f > if fan { 0.74 } else { 0.88 };
        let sag = if fan { 0.25 } else { 0.75 };
        let half = rad * if fan { 0.36 } else { 0.2 };
        let rows: Vec<(Vec3, Vec3)> = (0..=8).map(|i| {
            let t = i as f32 / 8.0;
            let out = rad * (t - 0.14 * t * t) * if fan { (1.0 - 0.35 * rise.abs()).max(0.4) } else { 1.0 };
            (d * out + Vec3::Y * rad * (rise * t * 0.75 - t * t * (sag + 0.35 * rise.max(0.0))), Vec3::new(-d.z, 0.0, d.x) * half)
        }).collect();
        let c = Card { at: Vec3::ZERO, u: Vec3::ZERO, v: Vec3::ZERO, n: d * 0.6 + Vec3::Y * (0.6 + 0.4 * rise), sprig: key.look.sprig(), petal: 0, tint: if old { Vec3::new(0.26, 0.18, 0.09) } else { tint * r.within(0.8, 1.2) }, ao: if old { 0.55 } else { 0.95 - 0.35 * f }, flex: 0.8 };
        let fold = if fan { 0.15 } else { 0.55 };
        near.ribbon(&c, &rows, fold);
        let rough: Vec<(Vec3, Vec3)> = rows.iter().step_by(4).copied().collect();
        mid.ribbon(&c, &rough, fold);
        if k % 2 == 0 {
            far.ribbon(&c, &[(rows[0].0, rows[0].1 * 1.5), (rows[5].0, rows[5].1 * 1.5), (rows[8].0, rows[8].1)], fold);
        }
    }
    Model { near, mid, far }
}
