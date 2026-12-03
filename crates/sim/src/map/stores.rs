use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use serde::Deserialize;

use super::Source;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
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

#[derive(Deserialize)]
struct StoreRow {
    category: StoreCategory,
    name: String,
    serves_food: bool,
    sells_food: bool,
    dumpsters: usize,
    hours: Option<(u16, u16)>,
    days: Option<[(u16, u16); 7]>,
    tags: BTreeMap<String, Vec<String>>,
}

struct StoreMeta {
    name: &'static str,
    serves_food: bool,
    sells_food: bool,
    dumpsters: usize,
    hours: Hours,
}

struct StoreDb {
    meta: Vec<StoreMeta>,
    tags: HashMap<(&'static str, &'static str), StoreCategory>,
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

static STORE_DB: LazyLock<StoreDb> = LazyLock::new(|| {
    let rows: Vec<StoreRow> = serde_json::from_str(include_str!("../../../../assets/data/stores.json")).expect("valid assets/data/stores.json");
    let mut meta: Vec<Option<StoreMeta>> = (0..=StoreCategory::Other as usize).map(|_| None).collect();
    let mut tags = HashMap::new();
    for r in rows {
        let hours = match (r.days, r.hours) {
            (Some(days), _) => Hours { days },
            (_, Some((o, c))) => Hours::every_day(o, c),
            _ => Hours::every_day(600, 1260),
        };
        for (k, vs) in r.tags {
            let ks = leak(k);
            for v in vs {
                tags.insert((ks, leak(v)), r.category);
            }
        }
        meta[r.category as usize] = Some(StoreMeta {
            name: leak(r.name),
            serves_food: r.serves_food,
            sells_food: r.sells_food,
            dumpsters: r.dumpsters,
            hours,
        });
    }
    StoreDb { meta: meta.into_iter().map(|m| m.expect("all StoreCategory rows present")).collect(), tags }
});

impl StoreCategory {
    fn meta(self) -> &'static StoreMeta {
        &STORE_DB.meta[self as usize]
    }

    pub fn from_tag(key: &str, value: &str) -> StoreCategory {
        STORE_DB.tags.get(&(key, value)).copied().unwrap_or(StoreCategory::Other)
    }

    pub fn name(self) -> &'static str {
        self.meta().name
    }

    pub fn serves_food(self) -> bool {
        self.meta().serves_food
    }

    pub fn sells_food(self) -> bool {
        self.meta().sells_food
    }

    pub fn dumpsters(self) -> usize {
        self.meta().dumpsters
    }

    pub fn default_hours(self) -> Hours {
        self.meta().hours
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
