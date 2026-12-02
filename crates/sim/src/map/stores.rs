
use super::Source;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreCategory {
    Supermarket,
    Convenience,
    FastFood,
    Restaurant,
    Cafe,
    Bakery,
    IceCream,
    Bar,
    Alcohol,
    Pharmacy,
    Hardware,
    PetStore,
    Clothing,
    Department,
    Electronics,
    Furniture,
    Books,
    Sports,
    Bank,
    Fuel,
    Other,
}

impl StoreCategory {
    pub fn from_tag(key: &str, value: &str) -> StoreCategory {
        use StoreCategory::*;
        match (key, value) {
            ("shop", "supermarket" | "grocery" | "greengrocer" | "butcher" | "deli" | "wholesale" | "food" | "health_food" | "frozen_food" | "seafood") => Supermarket,
            ("shop", "convenience" | "kiosk" | "newsagent" | "variety_store" | "general") => Convenience,
            ("shop", "bakery" | "pastry" | "confectionery" | "chocolate" | "doughnut") => Bakery,
            ("shop", "alcohol" | "wine" | "beverages") => Alcohol,
            ("shop", "chemist" | "pharmacy" | "nutrition_supplements" | "cosmetics" | "medical_supply") => Pharmacy,
            ("amenity", "pharmacy") => Pharmacy,
            ("shop", "hardware" | "doityourself" | "garden_centre" | "trade" | "paint" | "building_materials" | "tool_hire" | "car_parts" | "tyres") => Hardware,
            ("shop", "pet" | "pet_grooming") => PetStore,
            ("amenity", "veterinary") => PetStore,
            ("shop", "clothes" | "shoes" | "fashion" | "boutique" | "jewelry" | "bag" | "fabric" | "tailor" | "bridal") => Clothing,
            ("shop", "department_store" | "mall" | "second_hand" | "charity" | "gift" | "houseware" | "interior_decoration" | "toys" | "craft" | "party") => Department,
            ("shop", "electronics" | "mobile_phone" | "computer" | "telecommunication" | "hifi" | "appliance" | "video_games") => Electronics,
            ("shop", "furniture" | "bed" | "kitchen" | "carpet" | "lighting") => Furniture,
            ("shop", "books" | "stationery" | "copyshop" | "music" | "musical_instrument" | "art") => Books,
            ("shop", "sports" | "outdoor" | "bicycle" | "golf" | "fishing") => Sports,
            ("amenity", "fast_food" | "food_court") => FastFood,
            ("amenity", "restaurant") => Restaurant,
            ("amenity", "cafe") => Cafe,
            ("amenity", "ice_cream") | ("shop", "ice_cream") => IceCream,
            ("amenity", "bar" | "pub" | "biergarten" | "nightclub") => Bar,
            ("amenity", "bank" | "bureau_de_change") => Bank,
            ("amenity", "fuel") | ("shop", "gas") => Fuel,
            _ => Other,
        }
    }

    pub fn name(self) -> &'static str {
        use StoreCategory::*;
        match self {
            Supermarket => "supermarket",
            Convenience => "convenience store",
            FastFood => "fast food",
            Restaurant => "restaurant",
            Cafe => "cafe",
            Bakery => "bakery",
            IceCream => "ice cream",
            Bar => "bar",
            Alcohol => "liquor store",
            Pharmacy => "pharmacy",
            Hardware => "hardware store",
            PetStore => "pet store",
            Clothing => "clothing store",
            Department => "department store",
            Electronics => "electronics store",
            Furniture => "furniture store",
            Books => "bookshop",
            Sports => "sports store",
            Bank => "bank",
            Fuel => "gas station",
            Other => "shop",
        }
    }

    pub fn serves_food(self) -> bool {
        use StoreCategory::*;
        matches!(self, FastFood | Restaurant | Cafe | Bakery | IceCream | Bar)
    }

    pub fn sells_food(self) -> bool {
        use StoreCategory::*;
        matches!(self, Supermarket | Convenience | Alcohol | Fuel)
    }

    pub fn dumpsters(self) -> usize {
        use StoreCategory::*;
        match self {
            Supermarket => 3,
            FastFood | Restaurant | Bakery => 2,
            Bank => 0,
            _ => 1,
        }
    }

    pub fn default_hours(self) -> Hours {
        use StoreCategory::*;
        let h = |a: u16, b: u16| Hours::every_day(a * 60, b * 60);
        match self {
            Supermarket => h(7, 22),
            Convenience | Fuel => h(6, 23),
            FastFood => h(6, 23),
            Restaurant => h(11, 22),
            Cafe | Bakery => h(6, 18),
            IceCream => h(12, 22),
            Bar => Hours::every_day(16 * 60, 26 * 60),
            Bank => Hours { days: [(540, 1020), (540, 1020), (540, 1020), (540, 1020), (540, 1020), (540, 780), (0, 0)] },
            _ => h(10, 21),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hours {
    pub days: [(u16, u16); 7],
}

impl Hours {
    pub fn every_day(open: u16, close: u16) -> Hours {
        Hours { days: [(open, close); 7] }
    }
    pub const ALWAYS: Hours = Hours { days: [(0, 1440); 7] };

    pub fn open_at(&self, day: usize, minute: u16) -> bool {
        let (o, c) = self.days[day % 7];
        if c > o && minute >= o && minute < c.min(1440) {
            return true;
        }
        let (po, pc) = self.days[(day + 6) % 7];
        pc > 1440 && pc > po && minute < pc - 1440
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    pub building: u32,
    pub name: String,
    pub brand: String,
    pub brand_wikidata: String,
    pub category: StoreCategory,
    pub hours: Hours,
    pub hours_known: bool,
    pub source: Source,
    pub brand_colour: Option<[u8; 3]>,
    pub secondary_colour: Option<[u8; 3]>,
    pub cuisine: Option<String>,
    pub entrance: Option<super::Vec2>,
    pub drive_through: bool,
    pub outdoor_seating: bool,
    pub takeaway: bool,
}
