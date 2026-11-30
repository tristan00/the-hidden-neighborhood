use bevy::prelude::*;

use super::body::{self, Build};
use super::shape::{mix, ramp};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Buzz,
    Short,
    Quiff,
    Tousled,
    Receding,
    Bald,
    Bob,
    Long,
    Ponytail,
    Bun,
    Curly,
    Afro,
}

impl Style {
    pub fn covers(self) -> bool {
        self != Style::Bald
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Beard {
    None,
    Stubble,
    Short,
    Full,
    Moustache,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hat {
    Cap,
    Beanie,
    Sun,
    Hard,
}

pub const JERSEY: f32 = 1.0;
pub const DENIM: f32 = 2.0;
pub const WOOL: f32 = 3.0;
pub const NYLON: f32 = 4.0;
pub const LEATHER: f32 = 5.0;
pub const RUBBER: f32 = 6.0;
pub const REFLECT: f32 = 9.0;
pub const TWILL: f32 = 10.0;

#[derive(Clone, Copy, Debug)]
pub struct Cloth {
    pub col: Vec3,
    pub kind: f32,
    pub print: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Neck {
    Crew,
    Vee,
    Collar,
    Hood,
    Roll,
}

#[derive(Clone, Copy, Debug)]
pub struct Top {
    pub cloth: Cloth,
    pub neck: Neck,
    pub sleeve: f32,
    pub ease: f32,
    pub hem: f32,
    pub open: bool,
    pub quilted: bool,
    pub tape: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cutting {
    Trousers { opening: f32, rise: f32 },
    Shorts { length: f32, opening: f32 },
    Skirt { length: f32, flare: f32 },
}

#[derive(Clone, Copy, Debug)]
pub struct Bottom {
    pub cloth: Cloth,
    pub cut: Cutting,
    pub pockets: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shoe {
    Trainer,
    Leather,
    Boot,
    Welly,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bag {
    None,
    Backpack,
    Cross,
    Tote,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Habit {
    Plain,
    Pockets,
    Phone,
    Crossed,
    Akimbo,
    Behind,
    Clasped,
    Elbow,
    Cane,
}

#[derive(Clone)]
pub struct Look {
    pub seed: u32,
    pub build: Build,
    pub skin: Vec3,
    pub hair: Vec3,
    pub style: Style,
    pub beard: Beard,
    pub glasses: bool,
    pub eyes: f32,
    pub age: f32,
    pub face: [f32; 8],
    pub nose: f32,
    pub lips: f32,
    pub made_up: f32,
    pub hat: Option<(Hat, Vec3)>,
    pub top: Top,
    pub jacket: Option<Top>,
    pub bottom: Bottom,
    pub shoe: (Shoe, Vec3, Vec3),
    pub bag: (Bag, Vec3),
    pub habit: Habit,
}

pub fn lin(c: (u8, u8, u8)) -> Vec3 {
    Color::srgb_u8(c.0, c.1, c.2).to_linear().to_vec3()
}

struct Dice(u32);

impl Dice {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8 & 0xFFFF) as f32 / 65536.0
    }
    fn chance(&mut self, p: f32) -> bool {
        self.next() < p
    }
    fn of<T: Copy>(&mut self, list: &[T]) -> T {
        list[(self.next() * list.len() as f32) as usize]
    }
    fn either(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

pub fn warmth() -> f32 {
    let s = crate::season::now();
    let day = crate::lighting::day_of_year() + if crate::season::latitude() < 0.0 { 182.0 } else { 0.0 };
    let high = 0.5 - 0.5 * ((day - 20.0) / 365.0 * std::f32::consts::TAU).cos();
    (0.35 * s.leaves * (1.0 - 0.5 * s.autumn) + 0.65 * high * s.leaves - 0.3 * s.dormant - 0.3 * s.snow).clamp(0.0, 1.0)
}

const TONES: [(u8, u8, u8); 10] = [(222, 176, 152), (214, 166, 138), (204, 153, 122), (190, 138, 105), (172, 120, 88), (152, 102, 72), (128, 84, 59), (106, 69, 49), (85, 56, 41), (68, 46, 36)];
const HAIRS: [(u8, u8, u8); 8] = [(22, 18, 17), (36, 26, 21), (58, 40, 28), (82, 58, 38), (112, 80, 50), (150, 114, 70), (184, 148, 96), (106, 50, 28)];
const PLAIN: [(u8, u8, u8); 22] = [(222, 219, 212), (52, 54, 60), (42, 54, 80), (84, 88, 92), (150, 152, 152), (112, 36, 40), (44, 70, 58), (92, 104, 72), (176, 150, 108), (120, 148, 176), (70, 92, 132), (196, 178, 156), (150, 92, 62), (166, 110, 112), (206, 190, 110), (92, 66, 92), (62, 108, 112), (200, 120, 92), (216, 204, 186), (54, 48, 44), (126, 130, 100), (170, 60, 52)];
const DENIMS: [(u8, u8, u8); 6] = [(44, 58, 88), (62, 82, 114), (32, 38, 54), (96, 118, 146), (52, 54, 60), (28, 32, 44)];
const TWILLS: [(u8, u8, u8); 7] = [(160, 138, 104), (84, 80, 70), (52, 56, 64), (110, 104, 84), (44, 46, 52), (126, 106, 84), (70, 78, 66)];

impl Look {
    pub fn of(look: u32, age: u8, height: f32) -> Look {
        let warm = warmth();
        let wet = crate::season::now().wet();
        let mut d = Dice((look ^ 0x5bd1).wrapping_mul(0x9E37_79B1) ^ 0x85EB_CA6B | 1);
        for _ in 0..4 {
            d.next();
        }
        let a = age as f32;
        let (child, teen, old) = (age < 13, (13..18).contains(&age), age >= 63);
        let lean = if age < 16 { 0.5 } else { (0.5 + (1.71 - height) * 4.0).clamp(0.03, 0.97) };
        let woman = (look.wrapping_mul(0x9E37_79B1) >> 8 & 0xFFF) as f32 / 4096.0 < lean;
        let female = if woman { 1.0 } else { 0.0 };
        let fat = if child { d.either() * 0.25 } else { (d.either() * 0.45 + d.either() * 0.3 + ramp(28.0, 55.0, a) * 0.28).clamp(-0.55, 1.0) };
        let heads = body::heads(a) + if child { 0.0 } else { d.either() * 0.15 + (height - 1.7) * 0.9 };
        let build = Build { height, age: a, female, fat, heads };
        let tone = d.next() * d.next().max(0.25) * 1.15;
        let shade = (tone * 9.99).min(8.99);
        let skin = lin(TONES[shade as usize]).lerp(lin(TONES[shade as usize + 1]), shade.fract()) * Vec3::new(1.0, mix(0.96, 1.03, d.next()), mix(0.94, 1.04, d.next()));
        let dark = shade > 4.5;
        let mut hair = lin(HAIRS[(d.next() * if dark { 3.0 } else if child { 8.0 } else { 7.6 }) as usize]);
        let grey = ramp(38.0, 72.0, a + d.either() * 9.0);
        hair = hair.lerp(lin((196, 192, 188)), grey * 0.92) * mix(0.9, 1.1, d.next());
        let coily = shade > 5.8 && d.chance(0.8);
        let style = if woman {
            if coily { d.of(&[Style::Afro, Style::Curly, Style::Bun, Style::Curly]) } else if old { d.of(&[Style::Bob, Style::Short, Style::Bob, Style::Curly, Style::Bun]) } else if child { d.of(&[Style::Ponytail, Style::Long, Style::Bob, Style::Ponytail]) } else { d.of(&[Style::Long, Style::Ponytail, Style::Bob, Style::Bun, Style::Long, Style::Curly]) }
        } else if coily {
            d.of(&[Style::Buzz, Style::Buzz, Style::Curly, Style::Afro])
        } else if a > 48.0 {
            d.of(&[Style::Short, Style::Receding, Style::Bald, Style::Receding, Style::Short])
        } else if child || teen {
            d.of(&[Style::Tousled, Style::Short, Style::Tousled, Style::Quiff, Style::Curly])
        } else {
            d.of(&[Style::Short, Style::Quiff, Style::Tousled, Style::Buzz, Style::Short, Style::Receding])
        };
        let beard = if woman || age < 20 { Beard::None } else { d.of(&[Beard::None, Beard::None, Beard::Stubble, Beard::Stubble, Beard::Short, Beard::Full, if old { Beard::Moustache } else { Beard::Short }]) };
        let face = std::array::from_fn(|_| d.either());
        let broad = ramp(3.0, 8.0, shade);
        let cloth = |d: &mut Dice, kind: f32| {
            let mut col = lin(d.of(&PLAIN));
            if child && d.chance(0.6) {
                col = lin(d.of(&[(206, 66, 60), (64, 120, 180), (232, 186, 70), (92, 160, 110), (216, 120, 150), (120, 100, 176), (240, 238, 232), (60, 170, 180)]));
            }
            Cloth { col: col * mix(0.85, 1.08, d.next()), kind, print: 0.0 }
        };
        let mut top = Top { cloth: cloth(&mut d, JERSEY), neck: Neck::Crew, sleeve: 0.4, ease: 0.012, hem: 0.505, open: false, quilted: false, tape: false };
        let smart = !child && d.chance(if old { 0.6 } else { 0.35 });
        match (d.next() * 5.0) as u32 {
            0 | 1 if smart => {
                top.neck = Neck::Collar;
                top.cloth.kind = TWILL;
                top.cloth.print = d.of(&[0.0, 0.0, 2.0, 3.0, 4.0]);
                top.sleeve = if warm > 0.7 { d.of(&[0.45, 0.8, 1.0]) } else { 1.0 };
                top.ease = 0.016;
            }
            2 if smart => {
                top.neck = Neck::Collar;
                top.sleeve = if warm > 0.5 { 0.42 } else { 1.0 };
            }
            0 if woman && !child => {
                top.neck = Neck::Vee;
                top.cloth.print = d.of(&[0.0, 1.0, 5.0]);
                top.sleeve = if warm > 0.6 { d.of(&[0.26, 0.38, 0.72]) } else { 1.0 };
                top.ease = 0.009;
            }
            _ => {
                top.cloth.print = d.of(&[0.0, 0.0, 1.0, 6.0, 0.0, 6.0, 0.0, 6.0]);
                top.sleeve = if warm > 0.62 { d.of(&[0.36, 0.4, 0.46]) } else { 1.0 };
                top.ease = mix(0.008, 0.02, d.next());
            }
        }
        let mut jacket = None;
        let layer = if warm > 0.72 { 0.1f32 } else if warm > 0.45 { 0.55 } else { 1.0 };
        if d.chance(layer.max(wet * 0.9)) {
            let mut j = Top { cloth: cloth(&mut d, TWILL), neck: Neck::Collar, sleeve: 1.0, ease: 0.022, hem: 0.485, open: warm > 0.25 && d.chance(0.7), quilted: false, tape: false };
            let pick = d.next() + if warm < 0.25 { 0.35 } else { 0.0 };
            if wet > 0.4 && d.chance(0.6) {
                (j.cloth.kind, j.neck, j.hem, j.open) = (NYLON, Neck::Hood, 0.44, false);
                j.cloth.col = lin(d.of(&[(40, 62, 96), (196, 160, 48), (60, 92, 70), (150, 48, 44), (54, 58, 64)]));
            } else if pick < 0.35 {
                (j.cloth.kind, j.neck, j.ease) = (JERSEY, Neck::Hood, 0.02);
            } else if pick < 0.6 {
                j.cloth = Cloth { col: lin(d.of(&DENIMS)), kind: DENIM, print: 0.0 };
                j.hem = 0.53;
            } else if pick < 0.78 {
                (j.cloth.kind, j.neck, j.hem) = (WOOL, if d.chance(0.5) { Neck::Vee } else { Neck::Collar }, 0.5);
            } else if pick < 1.08 {
                (j.cloth.kind, j.neck, j.quilted, j.ease) = (NYLON, d.of(&[Neck::Roll, Neck::Hood]), true, 0.028);
            } else {
                (j.cloth.kind, j.hem, j.ease) = (WOOL, 0.36, 0.025);
                j.cloth.col = lin(d.of(&[(34, 36, 42), (126, 100, 70), (70, 74, 82), (44, 52, 70), (92, 40, 44)]));
            }
            jacket = Some(j);
        } else if warm < 0.8 && d.chance(0.4) {
            (top.cloth.kind, top.cloth.print, top.ease, top.sleeve) = (if d.chance(0.5) { WOOL } else { JERSEY }, 0.0, 0.022, 1.0);
            top.neck = d.of(&[Neck::Crew, Neck::Hood, Neck::Crew]);
        }
        let jeans = |d: &mut Dice| Bottom { cloth: if d.chance(0.6) { Cloth { col: lin(d.of(&DENIMS)), kind: DENIM, print: 0.0 } } else { Cloth { col: lin(d.of(&TWILLS)), kind: TWILL, print: 0.0 } }, cut: Cutting::Trousers { opening: mix(0.047, 0.068, d.next()), rise: 0.0 }, pockets: true };
        let mut bottom = jeans(&mut d);
        let bare = if warm > 0.72 { 0.42 } else if warm > 0.5 { 0.14 } else { 0.0 };
        if woman && d.chance(if warm > 0.35 { 0.3 } else { 0.12 }) {
            let mut c = cloth(&mut d, TWILL);
            c.print = d.of(&[0.0, 0.0, 5.0, 3.0]);
            bottom = Bottom { cloth: c, cut: Cutting::Skirt { length: d.of(&[0.27, 0.31, 0.2, 0.23]), flare: mix(0.1, 0.22, d.next()) }, pockets: false };
            top.hem = 0.585;
            top.ease = top.ease.min(0.01);
            if let Some(j) = &mut jacket {
                j.hem = j.hem.max(0.565);
            }
            if d.chance(0.45) {
                top.cloth = Cloth { print: c.print, ..c };
                top.ease = 0.006;
            }
        } else if d.chance(bare + if child { 0.15 * warm } else { 0.0 }) {
            bottom.cut = Cutting::Shorts { length: mix(0.19, 0.25, d.next()), opening: if woman { 0.078 } else { 0.092 } };
        } else if woman && d.chance(0.22) {
            bottom = Bottom { cloth: Cloth { col: lin(d.of(&[(26, 27, 32), (40, 44, 58), (60, 48, 60)])), kind: JERSEY, print: 0.0 }, cut: Cutting::Trousers { opening: 0.0, rise: 0.0 }, pockets: false };
        } else if d.chance(0.12) {
            bottom = Bottom { cloth: Cloth { col: lin(d.of(&[(40, 42, 48), (110, 112, 116), (30, 38, 58)])), kind: JERSEY, print: 0.0 }, cut: Cutting::Trousers { opening: 0.058, rise: 0.0 }, pockets: false };
        }
        let white = lin((214, 212, 206));
        let mut shoe = if smart && d.chance(0.5) { (Shoe::Leather, lin(d.of(&[(34, 28, 26), (84, 54, 36), (58, 40, 32)])), lin((28, 24, 22))) } else if warm < 0.4 && d.chance(0.4) { (Shoe::Boot, lin(d.of(&[(66, 46, 34), (34, 32, 32), (108, 80, 54)])), lin((40, 34, 30))) } else { (Shoe::Trainer, lin(d.of(&[(206, 204, 198), (44, 46, 52), (120, 126, 134), (52, 66, 96), (150, 70, 64), (92, 92, 88)])), white) };
        let mut hat = None;
        if warm < 0.3 && d.chance(0.45) {
            hat = Some((Hat::Beanie, cloth(&mut d, WOOL).col));
        } else if warm > 0.6 && d.chance(if child { 0.25 } else { 0.14 }) {
            hat = Some((if woman && !child || old { Hat::Sun } else { Hat::Cap }, if old || woman { lin((214, 196, 160)) } else { cloth(&mut d, TWILL).col }));
        }
        if !child && !old && d.chance(0.05) {
            top.cloth = Cloth { col: lin((60, 64, 72)), kind: JERSEY, print: 0.0 };
            jacket = Some(Top { cloth: Cloth { col: lin(d.of(&[(214, 222, 40), (240, 112, 30)])), kind: NYLON, print: 0.0 }, neck: Neck::Vee, sleeve: if warm > 0.5 { 0.0 } else { 1.0 }, ease: 0.023, hem: 0.49, open: false, quilted: false, tape: true });
            bottom = Bottom { cloth: Cloth { col: lin((44, 48, 60)), kind: TWILL, print: 0.0 }, cut: Cutting::Trousers { opening: 0.082, rise: 0.0 }, pockets: true };
            shoe = (Shoe::Boot, lin((118, 86, 52)), lin((36, 32, 30)));
            hat = d.chance(0.6).then(|| (Hat::Hard, lin((236, 232, 220))));
        } else if !old && (15..50).contains(&age) && d.chance(0.07) {
            top = Top { cloth: Cloth { col: lin(d.of(&[(230, 92, 50), (48, 120, 176), (40, 44, 52), (206, 220, 72)])), kind: NYLON, print: 0.0 }, neck: Neck::Crew, sleeve: if warm > 0.45 { 0.34 } else { 1.0 }, ease: 0.01, hem: 0.51, open: false, quilted: false, tape: false };
            jacket = None;
            bottom = if woman || warm < 0.4 { Bottom { cloth: Cloth { col: lin((28, 30, 36)), kind: JERSEY, print: 0.0 }, cut: Cutting::Trousers { opening: 0.0, rise: 0.0 }, pockets: false } } else { Bottom { cloth: Cloth { col: lin((34, 36, 44)), kind: NYLON, print: 0.0 }, cut: Cutting::Shorts { length: 0.16, opening: 0.098 }, pockets: false } };
            shoe = (Shoe::Trainer, lin(d.of(&[(226, 90, 70), (80, 190, 190), (220, 220, 214)])), white);
        }
        if wet > 0.5 && child && d.chance(0.6) {
            shoe = (Shoe::Welly, lin(d.of(&[(200, 60, 50), (222, 180, 50), (50, 90, 140)])), lin((40, 38, 36)));
        }
        let bag = match d.next() {
            x if x < 0.1 || (teen || child && age > 5) && x < 0.3 => (Bag::Backpack, lin(d.of(&[(44, 48, 58), (120, 44, 44), (52, 84, 78), (70, 70, 76), (60, 78, 120)]))),
            x if woman && !child && x < 0.26 => (Bag::Cross, lin(d.of(&[(60, 40, 30), (30, 28, 30), (128, 86, 56), (110, 40, 44)]))),
            x if !child && x > 0.92 => (Bag::Tote, lin(d.of(&[(206, 194, 168), (60, 70, 62), (44, 46, 54)]))),
            _ => (Bag::None, Vec3::ZERO),
        };
        let habit = if child { Habit::Plain } else if age > 76 && d.chance(0.5) { Habit::Cane } else if old { d.of(&[Habit::Behind, Habit::Pockets, Habit::Clasped, Habit::Plain, Habit::Crossed, Habit::Akimbo]) } else { d.of(&[Habit::Phone, Habit::Pockets, Habit::Plain, Habit::Crossed, Habit::Akimbo, Habit::Phone, Habit::Clasped, Habit::Elbow, Habit::Pockets]) };
        for c in [&mut top.cloth, &mut bottom.cloth] {
            if c.col.dot(Vec3::new(0.3, 0.6, 0.1)) > 0.3 {
                c.print += 10.0;
            }
        }
        let habit = if habit == Habit::Pockets && !bottom.pockets { Habit::Plain } else { habit };
        Look {
            seed: look.wrapping_mul(2_654_435_761),
            build,
            skin,
            hair,
            style,
            beard,
            glasses: d.chance(if old { 0.5 } else if child { 0.08 } else { 0.2 }),
            eyes: if dark { 0.0 } else { d.next() },
            age: a,
            face,
            nose: (d.either() * 0.6 + broad * 0.9).clamp(-1.0, 1.4),
            lips: (d.either() * 0.5 + broad * 0.8).clamp(-0.8, 1.3),
            made_up: if child { 0.0 } else { d.next() },
            hat,
            top,
            jacket,
            bottom,
            shoe,
            bag,
            habit,
        }
    }
}
