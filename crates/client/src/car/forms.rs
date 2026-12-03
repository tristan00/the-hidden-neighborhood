use std::sync::LazyLock;

use serde::Deserialize;
use sim::map::{CarForm, CAR_FORMS};

use super::hull::Part;

#[derive(Clone, Copy, PartialEq, Deserialize)]
pub enum Rear {
    Boot,
    Hatch,
    Doors,
    Bed,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
pub enum Front {
    Slats,
    Mesh,
    Bars,
    Closed,
}

#[derive(Clone, Deserialize)]
pub struct Form {
    #[serde(skip)]
    body: usize,
    pub frame: f32,
    pub posts: Vec<(f32, f32, f32)>,
    pub back: (f32, f32, f32),
    pub rear: Rear,
    pub doors: (f32, f32, f32),
    pub shuts: Vec<f32>,
    pub bumpers: (f32, f32),
    pub lid: (f32, f32),
    pub lines: Vec<(f32, f32, f32)>,
    pub splits: Vec<f32>,
    pub flap: Option<(f32, f32, f32, f32)>,
    pub clad: f32,
    pub two_tone: bool,
    pub faces: Vec<(bool, Part, f32, Vec<(f32, f32)>)>,
    pub front: Front,
    pub wheel: u8,
    pub handles: Vec<(f32, f32)>,
    pub rows: Vec<f32>,
    pub plates: (f32, f32),
    pub tint: f32,
    pub chrome: bool,
}

#[derive(Deserialize)]
struct CarEntry {
    trim: Form,
}

#[derive(Deserialize)]
struct CarsFile {
    cars: Vec<CarEntry>,
}

pub static FORMS: LazyLock<Vec<Form>> = LazyLock::new(|| {
    let data: CarsFile = serde_json::from_str(include_str!("../../../../assets/data/cars.json")).expect("cars.json");
    data.cars
        .into_iter()
        .enumerate()
        .map(|(body, mut e)| {
            e.trim.body = body;
            e.trim
        })
        .collect()
});

impl std::ops::Deref for Form {
    type Target = CarForm;

    fn deref(&self) -> &CarForm {
        &CAR_FORMS[self.body]
    }
}
