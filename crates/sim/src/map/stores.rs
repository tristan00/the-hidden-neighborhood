//! Stores: the businesses in buildings, branded where the data names the chain. A building can hold several (a
//! mall, a strip of shops under one roof). What a store is (its category) decides its interior, its food, its
//! bins and dumpsters and how its front looks; its opening hours decide when its doors stand open.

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
    /// From an OSM-style `key=value` tag (`shop=supermarket`, `amenity=fast_food`).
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

    /// Food is cooked or served here: a kitchen at the back, tables at the front, a lot of waste.
    pub fn serves_food(self) -> bool {
        use StoreCategory::*;
        matches!(self, FastFood | Restaurant | Cafe | Bakery | IceCream | Bar)
    }

    /// Food is sold on shelves here.
    pub fn sells_food(self) -> bool {
        use StoreCategory::*;
        matches!(self, Supermarket | Convenience | Alcohol | Fuel)
    }

    /// Dumpsters behind the store: food places fill more, and more often.
    pub fn dumpsters(self) -> usize {
        use StoreCategory::*;
        match self {
            Supermarket => 3,
            FastFood | Restaurant | Bakery => 2,
            Bank => 0,
            _ => 1,
        }
    }

    /// Hours when nothing says otherwise (minutes from midnight, every day).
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

/// Opening hours for a week, Monday first: (open, close) in minutes from midnight; close past 1440 runs into the
/// next morning; (0, 0) is closed all day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hours {
    pub days: [(u16, u16); 7],
}

impl Hours {
    pub fn every_day(open: u16, close: u16) -> Hours {
        Hours { days: [(open, close); 7] }
    }
    pub const ALWAYS: Hours = Hours { days: [(0, 1440); 7] };

    /// Whether it is open on `day` (0 = Monday) at `minute` past midnight: in that day's hours, or in the
    /// previous day's hours that run past midnight.
    pub fn open_at(&self, day: usize, minute: u16) -> bool {
        let (o, c) = self.days[day % 7];
        if c > o && minute >= o && minute < c.min(1440) {
            return true;
        }
        let (po, pc) = self.days[(day + 6) % 7];
        pc > 1440 && pc > po && minute < pc - 1440
    }
}

/// A business in building `building`.
#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    pub building: u32,
    /// What it is called (the branch's name; often the brand's).
    pub name: String,
    /// The chain, or empty for an independent.
    pub brand: String,
    /// Wikidata id of the brand (`Q38076` style), or empty.
    pub brand_wikidata: String,
    pub category: StoreCategory,
    pub hours: Hours,
    /// The hours came from the data (else they are the category's defaults).
    pub hours_known: bool,
    pub source: Source,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_run_past_midnight() {
        let bar = StoreCategory::Bar.default_hours();
        assert!(bar.open_at(2, 23 * 60));
        assert!(bar.open_at(3, 60), "1 am Thursday is still Wednesday night");
        assert!(!bar.open_at(3, 3 * 60));
        assert!(Hours::ALWAYS.open_at(6, 1439));
        let bank = StoreCategory::Bank.default_hours();
        assert!(!bank.open_at(6, 600), "closed on Sunday");
        assert!(bank.open_at(0, 600));
    }

    #[test]
    fn categories_from_tags() {
        assert_eq!(StoreCategory::from_tag("shop", "supermarket"), StoreCategory::Supermarket);
        assert_eq!(StoreCategory::from_tag("amenity", "fast_food"), StoreCategory::FastFood);
        assert!(StoreCategory::FastFood.serves_food() && !StoreCategory::Books.serves_food());
    }
}
