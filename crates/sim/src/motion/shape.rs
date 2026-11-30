use super::traits::Traits;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub front: f32,
    pub back: f32,
    pub r: f32,
    pub height: f32,
    pub slim: f32,
    pub crouch: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub ahead: f32,
    pub behind: f32,
    pub r: f32,
    pub height: f32,
}

const MAMMALS: [(&str, [f32; 4]); 11] = [
    ("raccoon", [0.517, 0.503, 0.166, 0.551]),
    ("red_fox", [0.586, 0.44, 0.105, 0.637]),
    ("brown_rat", [0.51, 0.516, 0.154, 0.396]),
    ("virginia_opossum", [0.561, 0.466, 0.155, 0.425]),
    ("brushtail_possum", [0.504, 0.511, 0.168, 0.511]),
    ("stone_marten", [0.539, 0.472, 0.104, 0.356]),
    ("grey_squirrel", [0.457, 0.554, 0.158, 0.502]),
    ("striped_skunk", [0.499, 0.512, 0.173, 0.465]),
    ("european_hedgehog", [0.496, 0.547, 0.23, 0.442]),
    ("eurasian_badger", [0.517, 0.503, 0.175, 0.426]),
    ("common_ringtail_possum", [0.524, 0.503, 0.195, 0.537]),
];
const QUADRUPED: [f32; 4] = [0.52, 0.5, 0.15, 0.6];
const PERSON_R: f32 = 0.5;
pub const PERSON_KG_M3: f32 = 14.0;

impl Shape {
    pub fn of(species: &str, t: &Traits) -> Shape {
        let l = t.length_m();
        if t.upright() {
            let r = PERSON_R * l;
            return Shape { front: r, back: r, r, height: (t.mass_kg / PERSON_KG_M3).cbrt(), slim: r, crouch: 0.8 };
        }
        let [front, back, r, height] = MAMMALS.iter().find(|m| m.0 == species).map_or(QUADRUPED, |m| m.1);
        let (r, height) = (r * l * t.girth_mult, height * l);
        let slim = 0.005 * t.squeeze_cm;
        Shape { front: front * l, back: back * l, r, height, slim: slim.min(r), crouch: (2.6 * slim).min(height) }
    }

    pub fn stretched(&self, curl: f32) -> Fit {
        Fit { ahead: (self.front - self.r).max(0.0) * curl, behind: (self.back - self.r).max(0.0) * curl, r: self.r, height: self.height }
    }

    pub fn slimmed(&self, curl: f32) -> Fit {
        let give = self.r - self.slim;
        let f = self.stretched(curl);
        Fit { ahead: f.ahead + give, behind: f.behind + give, r: self.slim, height: self.crouch }
    }
}
