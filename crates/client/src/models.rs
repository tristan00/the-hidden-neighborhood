
use std::sync::OnceLock;
use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;
use bevy::camera::visibility::DynamicSkinnedMeshBounds;
use bevy::mesh::{skinning::{SkinnedMesh, SkinnedMeshInverseBindposes}, VertexAttributeValues};
use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::engine::gait::{Gait, LegGeom, Pose, Skeleton};

use sim::species::SpeciesDb;

use crate::engine::{MatRole, StyleRole};
use crate::geom::{rgb, Geo, Ring};

type Rgb = (u8, u8, u8);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ear {
    Round,
    Point,
    Floppy,
    Tiny,
    Big,
    Oval,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tail {
    Bushy,
    Ringed,
    Rope,
    Stub,
    Curl,
    Coil,
    Raised,
    Cat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Mask,
    Stripe,
    FaceStripes,
    Socks,
    WhiteFace,
    Spines,
    Eyepatch,
    Saddle,
    WhiteChest,
    PinkNose,
    Tabby,
    AccentHead,
    CatEyes,
}

#[derive(Clone, Debug, PartialEq)]
struct Quad {
    fur: Rgb,
    belly: Rgb,
    accent: Rgb,
    leg_c: Rgb,
    tail_c: Rgb,
    tail_tip: Rgb,
    body: (f32, f32, f32),
    leg: f32,
    head: (f32, f32, f32),
    snout: f32,
    ear: Ear,
    ear_size: f32,
    tail: Tail,
    tail_len: f32,
    tail_w: f32,
    marks: &'static [Mark],
    leg_w: f32,
    hunch: f32,
    muzzle: f32,
    eye: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct Bird {
    body: Rgb,
    belly: Rgb,
    wing: Rgb,
    head: Rgb,
    beak: Rgb,
    tail: Rgb,
    leg: Rgb,
    wing_tip: Rgb,
    torso: (f32, f32, f32),
    leg_len: f32,
    neck: f32,
    head_r: f32,
    beak_len: f32,
    beak_h: f32,
    curved: bool,
    tail_len: f32,
    tail_w: f32,
    crest: Option<(Rgb, f32)>,
    patch: Option<Rgb>,
    bib: Option<Rgb>,
    shoulder: Option<Rgb>,
    nape: Option<Rgb>,
    bill_mark: Option<Rgb>,
    bars: Option<Rgb>,
    tail_tip: Rgb,
    bare_head: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hair {
    Short,
    Long,
    Cap,
    Crop,
    Bald,
    Ponytail,
    Bun,
    Curly,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Bottoms {
    Trousers,
    Shorts,
    Skirt,
}

#[derive(Clone, Debug, PartialEq)]
struct Person {
    skin: Rgb,
    hair: Rgb,
    hair_style: Hair,
    top: Rgb,
    bottom: Rgb,
    shoes: Rgb,
    height: f32,
    head: f32,
    build: f32,
    belly: f32,
    stoop: f32,
    beard: Option<Rgb>,
    glasses: bool,
    jacket: Option<Rgb>,
    bottoms: Bottoms,
    sleeves: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Spec {
    Quad(Quad),
    Bird(Bird),
    Person(Person),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Human {
    Resident,
    Neighbour,
    Child,
    Jogger,
}

impl Human {
    pub const ALL: [Human; 4] = [Human::Resident, Human::Neighbour, Human::Child, Human::Jogger];
    pub fn label(self) -> &'static str {
        match self {
            Human::Resident => "resident",
            Human::Neighbour => "neighbour",
            Human::Child => "child",
            Human::Jogger => "jogger",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pet {
    Labrador,
    Terrier,
    Tabby,
    BlackCat,
}

impl Pet {
    pub const ALL: [Pet; 4] = [Pet::Labrador, Pet::Terrier, Pet::Tabby, Pet::BlackCat];
    pub fn label(self) -> &'static str {
        match self {
            Pet::Labrador => "labrador",
            Pet::Terrier => "terrier",
            Pet::Tabby => "tabby cat",
            Pet::BlackCat => "black cat",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelKind<'a> {
    Species(&'a str),
    Human(Human),
    Person { look: u32, age: u8, height_cm: u16 },
    Pet(Pet),
    Built(&'a str, Build),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Build {
    pub girth: f32,
    pub leg: f32,
    pub head: f32,
    pub torso: f32,
}

impl Build {

    pub fn of(bcs: u8, youth: f32) -> Build {
        let cond = bcs.clamp(1, 9) as f32 - 5.0;
        let girth = if cond >= 0.0 { 1.0 + 0.14 * cond } else { 1.0 + 0.06 * cond };
        let youth = youth.clamp(0.0, 1.0);
        Build { girth, leg: 1.0 + 0.7 * youth, head: 1.0 + 0.25 * youth, torso: (1.0 + 0.45 * (girth - 1.0)) * (1.0 - 0.1 * youth) }
    }
}

fn build_quad_spec(mut q: Quad, b: Build) -> Quad {
    q.body = (q.body.0 * b.girth, q.body.1 * (1.0 + 0.8 * (b.girth - 1.0)), q.body.2 * b.torso);
    q.leg *= b.leg;
    q.head = (q.head.0 * b.head, q.head.1 * b.head, q.head.2 * b.head);
    q.snout *= b.head;
    q.ear_size *= b.head;
    q
}

const NONE: &[Mark] = &[];

#[allow(clippy::too_many_arguments)]
fn quad(
    fur: Rgb,
    belly: Rgb,
    accent: Rgb,
    tail_c: Rgb,
    tail_tip: Rgb,
    body: (f32, f32, f32),
    leg: f32,
    head: (f32, f32, f32),
    snout: f32,
    ear: (Ear, f32),
    tail: (Tail, f32, f32),
    marks: &'static [Mark],
) -> Quad {
    Quad {
        fur,
        belly,
        accent,
        leg_c: fur,
        tail_c,
        tail_tip,
        body,
        leg: leg * 1.12,
        head: (head.0 * 1.12, head.1 * 1.08, head.2 * 1.08),
        snout,
        ear: ear.0,
        ear_size: ear.1 * 1.15,
        tail: tail.0,
        tail_len: tail.1,
        tail_w: tail.2,
        marks,
        leg_w: 1.0,
        hunch: 0.0,
        muzzle: 1.0,
        eye: 1.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn bird(
    body: Rgb,
    belly: Rgb,
    wing: Rgb,
    head: Rgb,
    beak: Rgb,
    leg: Rgb,
    torso: (f32, f32, f32),
    beak_len: f32,
    tail: (Rgb, f32, f32),
) -> Bird {
    Bird {
        body,
        belly,
        wing,
        head,
        beak,
        tail: tail.0,
        leg,
        wing_tip: wing,
        torso,
        leg_len: 0.12,
        neck: 0.08,
        head_r: 0.1,
        beak_len,
        beak_h: 0.05,
        curved: false,
        tail_len: tail.1,
        tail_w: tail.2,
        crest: None,
        patch: None,
        bib: None,
        shoulder: None,
        nape: None,
        bill_mark: None,
        bars: None,
        tail_tip: tail.0,
        bare_head: false,
    }
}

fn spec_for_species(id: &str) -> Option<Spec> {
    let q = |s: Quad| Some(Spec::Quad(s));
    let b = |s: Bird| Some(Spec::Bird(s));
    match id {
        "raccoon" => {
            let mut s = quad(
                (116, 113, 104), (154, 148, 134), (22, 23, 25), (184, 173, 150), (28, 27, 26),
                (0.32, 0.28, 0.72), 0.21, (0.31, 0.21, 0.25), 0.11, (Ear::Round, 0.12),
                (Tail::Ringed, 0.58, 0.18), &[Mark::Mask],
            );
            s.hunch = 0.75;
            s.leg_c = (56, 50, 50);
            s.leg_w = 0.85;
            q(s)
        }
        "red_fox" => {
            let mut s = quad(
                (206, 106, 40), (242, 232, 216), (36, 28, 26), (214, 112, 44), (246, 242, 234),
                (0.26, 0.28, 0.7), 0.3, (0.22, 0.2, 0.22), 0.17, (Ear::Point, 0.14),
                (Tail::Bushy, 0.55, 0.18), &[Mark::Socks, Mark::WhiteChest],
            );
            s.leg_c = (52, 34, 28);
            s.leg_w = 0.7;
            q(s)
        }
        "brown_rat" => {
            let mut s = quad(
                (130, 102, 84), (204, 176, 150), (236, 156, 164), (236, 156, 164), (236, 156, 164),
                (0.24, 0.24, 0.6), 0.07, (0.2, 0.19, 0.26), 0.17, (Ear::Big, 0.12),
                (Tail::Rope, 0.9, 0.05), &[Mark::PinkNose],
            );
            s.hunch = 0.25;
            s.muzzle = 0.8;
            s.leg_c = (194, 138, 132);
            q(s)
        }
        "virginia_opossum" => {
            let mut s = quad(
                (156, 152, 144), (226, 222, 212), (44, 40, 44), (60, 54, 58), (226, 186, 184),
                (0.34, 0.3, 0.66), 0.13, (0.2, 0.19, 0.3), 0.2, (Ear::Round, 0.09),
                (Tail::Rope, 0.6, 0.06), &[Mark::WhiteFace],
            );
            s.leg_c = (52, 48, 52);
            s.hunch = 0.3;
            s.muzzle = 0.85;
            q(s)
        }
        "brushtail_possum" => {
            let mut s = quad(
                (150, 146, 140), (228, 216, 194), (60, 50, 46), (64, 60, 60), (22, 20, 20),
                (0.3, 0.3, 0.64), 0.11, (0.2, 0.2, 0.2), 0.09, (Ear::Oval, 0.1),
                (Tail::Bushy, 0.7, 0.17), &[Mark::PinkNose],
            );
            s.eye = 1.6;
            s.leg_c = (70, 64, 62);
            q(s)
        }
        "stone_marten" => {
            let mut s = quad(
                (96, 68, 50), (242, 234, 218), (60, 42, 32), (84, 58, 42), (58, 40, 30),
                (0.19, 0.19, 0.82), 0.1, (0.16, 0.16, 0.22), 0.09, (Ear::Round, 0.08),
                (Tail::Bushy, 0.62, 0.13), &[Mark::WhiteChest],
            );
            s.leg_c = (62, 44, 34);
            q(s)
        }
        "grey_squirrel" => {
            let mut s = quad(
                (140, 136, 128), (240, 236, 228), (60, 52, 46), (150, 146, 140), (214, 210, 204),
                (0.2, 0.24, 0.5), 0.1, (0.16, 0.16, 0.17), 0.04, (Ear::Oval, 0.07),
                (Tail::Curl, 0.7, 0.32), &[Mark::Eyepatch],
            );
            s.leg_c = (150, 120, 92);
            s.hunch = 0.55;
            s.eye = 1.3;
            q(s)
        }
        "striped_skunk" => q(quad(
            (30, 30, 34), (30, 30, 34), (240, 240, 236), (32, 32, 36), (240, 240, 236),
            (0.3, 0.3, 0.66), 0.1, (0.18, 0.18, 0.22), 0.08, (Ear::Tiny, 0.04),
            (Tail::Curl, 0.55, 0.24), &[Mark::Stripe],
        )),
        "european_hedgehog" => q(quad(
            (112, 88, 68), (192, 164, 134), (84, 64, 50), (112, 88, 68), (112, 88, 68),
            (0.44, 0.36, 0.56), 0.04, (0.17, 0.15, 0.2), 0.14, (Ear::Tiny, 0.04),
            (Tail::Stub, 0.05, 0.05), &[Mark::Spines],
        )),
        "eurasian_badger" => {
            let mut s = quad(
                (134, 134, 138), (36, 36, 40), (30, 30, 34), (128, 128, 132), (200, 200, 204),
                (0.39, 0.28, 0.72), 0.09, (0.18, 0.15, 0.34), 0.12, (Ear::Tiny, 0.05),
                (Tail::Stub, 0.12, 0.1), &[Mark::FaceStripes],
            );
            s.leg_c = (36, 36, 40);
            s.leg_w = 1.5;
            q(s)
        }
        "common_ringtail_possum" => {
            let mut s = quad(
                (120, 104, 94), (232, 222, 208), (240, 236, 230), (128, 90, 64), (246, 244, 240),
                (0.22, 0.24, 0.6), 0.11, (0.17, 0.17, 0.2), 0.06, (Ear::Round, 0.09),
                (Tail::Coil, 0.62, 0.1), &[Mark::Eyepatch],
            );
            s.leg_c = (156, 96, 62);
            s.eye = 1.5;
            q(s)
        }

        "rock_pigeon" => {
            let mut s = bird(
                (130, 134, 144), (150, 154, 164), (118, 122, 134), (112, 116, 128), (70, 68, 74), (206, 112, 124),
                (0.3, 0.3, 0.46), 0.07, ((62, 64, 74), 0.22, 0.2),
            );
            s.wing_tip = (58, 60, 68);
            s.bib = Some((92, 150, 132));
            s.bars = Some((36, 36, 42));
            s.tail_tip = (40, 42, 50);
            s.head_r = 0.085;
            b(s)
        }
        "american_crow" => {
            let mut s = bird(
                (28, 32, 48), (30, 34, 50), (26, 30, 46), (28, 32, 48), (22, 22, 28), (30, 30, 34),
                (0.3, 0.3, 0.5), 0.17, ((24, 26, 40), 0.18, 0.2),
            );
            s.head_r = 0.1;
            b(s)
        }
        "carrion_crow" => {
            let mut s = bird(
                (46, 46, 50), (52, 52, 56), (40, 40, 46), (44, 44, 48), (26, 26, 30), (34, 34, 38),
                (0.32, 0.32, 0.5), 0.21, ((36, 36, 42), 0.18, 0.2),
            );
            s.beak_h = 0.07;
            s.head_r = 0.11;
            b(s)
        }
        "herring_gull" => {
            let mut s = bird(
                (244, 244, 246), (246, 246, 248), (166, 174, 186), (244, 244, 246), (240, 198, 64), (226, 150, 160),
                (0.3, 0.3, 0.5), 0.16, ((240, 240, 244), 0.16, 0.18),
            );
            s.wing_tip = (40, 42, 50);
            s.bill_mark = Some((220, 50, 44));
            s.leg_len = 0.16;
            s.head_r = 0.09;
            s.beak_h = 0.065;
            b(s)
        }
        "ring_billed_gull" => {
            let mut s = bird(
                (246, 246, 248), (248, 248, 250), (192, 200, 212), (246, 246, 248), (236, 204, 70), (232, 204, 74),
                (0.27, 0.27, 0.48), 0.12, ((240, 240, 244), 0.16, 0.18),
            );
            s.wing_tip = (36, 38, 46);
            s.bill_mark = Some((30, 30, 34));
            s.leg_len = 0.15;
            s.head_r = 0.09;
            s.beak_h = 0.06;
            b(s)
        }
        "silver_gull" => {
            let mut s = bird(
                (248, 248, 250), (250, 250, 252), (188, 198, 212), (248, 248, 250), (224, 62, 52), (224, 62, 52),
                (0.26, 0.26, 0.46), 0.12, ((246, 246, 248), 0.16, 0.16),
            );
            s.wing_tip = (44, 46, 54);
            s.leg_len = 0.14;
            b(s)
        }
        "eurasian_magpie" => {
            let mut s = bird(
                (24, 24, 30), (246, 246, 248), (26, 70, 112), (24, 24, 30), (20, 20, 24), (26, 26, 30),
                (0.26, 0.26, 0.4), 0.11, ((30, 92, 90), 0.42, 0.14),
            );
            s.shoulder = Some((248, 248, 250));
            s.wing_tip = (30, 90, 98);
            s.head_r = 0.09;
            b(s)
        }
        "black_billed_magpie" => {
            let mut s = bird(
                (22, 22, 28), (248, 248, 250), (30, 76, 122), (22, 22, 28), (18, 18, 22), (26, 26, 30),
                (0.26, 0.28, 0.4), 0.11, ((26, 100, 82), 0.44, 0.14),
            );
            s.shoulder = Some((250, 250, 252));
            s.wing_tip = (248, 248, 250);
            s.head_r = 0.09;
            b(s)
        }
        "australian_magpie" => {
            let mut s = bird(
                (22, 22, 26), (24, 24, 28), (24, 24, 28), (22, 22, 26), (186, 196, 206), (30, 30, 34),
                (0.3, 0.3, 0.46), 0.15, ((246, 246, 248), 0.18, 0.18),
            );
            s.shoulder = Some((248, 248, 250));
            s.nape = Some((246, 246, 248));
            s.tail_tip = (22, 22, 26);
            s.leg_len = 0.15;
            b(s)
        }
        "australian_white_ibis" => {
            let mut s = bird(
                (246, 244, 238), (248, 246, 240), (240, 238, 232), (34, 32, 36), (36, 34, 38), (70, 64, 68),
                (0.26, 0.28, 0.46), 0.3, ((236, 234, 228), 0.12, 0.14),
            );
            s.curved = true;
            s.bare_head = true;
            s.leg_len = 0.3;
            s.neck = 0.2;
            s.head_r = 0.07;
            s.beak_h = 0.04;
            s.wing_tip = (44, 42, 46);
            b(s)
        }
        "common_myna" => {
            let mut s = bird(
                (122, 88, 64), (150, 118, 96), (110, 78, 58), (34, 30, 32), (240, 200, 44), (238, 200, 56),
                (0.26, 0.26, 0.44), 0.1, ((50, 36, 32), 0.2, 0.16),
            );
            s.patch = Some((244, 206, 48));
            s.wing_tip = (40, 32, 30);
            s.tail_tip = (240, 238, 234);
            b(s)
        }
        "sulphur_crested_cockatoo" => {
            let mut s = bird(
                (248, 246, 242), (250, 248, 244), (244, 242, 236), (248, 246, 242), (62, 62, 68), (96, 94, 100),
                (0.32, 0.34, 0.46), 0.1, ((246, 244, 238), 0.22, 0.2),
            );
            s.crest = Some(((252, 222, 52), 0.24));
            s.beak_h = 0.09;
            s.head_r = 0.11;
            s.wing_tip = (252, 226, 120);
            s.tail_tip = (252, 226, 120);
            b(s)
        }
        "house_sparrow" => {
            let mut s = bird(
                (136, 102, 72), (206, 196, 184), (120, 88, 62), (126, 124, 128), (70, 62, 56), (190, 150, 130),
                (0.28, 0.28, 0.46), 0.06, ((112, 84, 62), 0.2, 0.14),
            );
            s.bib = Some((36, 32, 32));
            s.nape = Some((150, 90, 56));
            s.leg_len = 0.1;
            s.head_r = 0.085;
            b(s)
        }
        "european_starling" => {
            let mut s = bird(
                (40, 42, 58), (46, 50, 62), (60, 54, 56), (44, 56, 66), (240, 204, 64), (190, 120, 110),
                (0.28, 0.28, 0.46), 0.15, ((46, 40, 42), 0.14, 0.16),
            );
            s.shoulder = Some((86, 130, 112));
            s.head_r = 0.085;
            b(s)
        }
        _ => None,
    }
}

fn person_for(look: u32, age: u8, height_m: f32) -> Person {
    let mut x = look.wrapping_mul(0x9E37_79B1) ^ 0x85EB_CA6B;
    let mut next = move |n: u32| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x % n.max(1)
    };
    const SKIN: [Rgb; 10] = [(255, 224, 196), (241, 194, 160), (234, 186, 144), (224, 172, 128), (198, 140, 104), (176, 120, 84), (150, 100, 66), (122, 80, 52), (96, 62, 42), (72, 48, 34)];
    const HAIR: [Rgb; 8] = [(24, 20, 20), (44, 30, 22), (70, 46, 30), (102, 70, 42), (150, 106, 62), (196, 156, 96), (128, 52, 30), (36, 28, 26)];
    const TOPS: [Rgb; 16] = [(196, 64, 58), (64, 104, 168), (58, 128, 92), (220, 182, 64), (128, 70, 150), (236, 236, 230), (40, 42, 48), (226, 120, 52), (110, 160, 200), (180, 120, 140), (94, 94, 100), (150, 180, 90), (230, 200, 170), (180, 40, 70), (40, 80, 70), (250, 210, 220)];
    const BOTTOMS: [Rgb; 8] = [(46, 58, 92), (36, 38, 44), (110, 96, 76), (70, 74, 82), (150, 140, 118), (60, 80, 120), (90, 50, 40), (120, 120, 126)];
    const SHOES: [Rgb; 7] = [(40, 36, 36), (236, 236, 236), (120, 80, 50), (60, 60, 68), (200, 60, 60), (40, 70, 140), (180, 160, 130)];
    let child = age < 13;
    let teen = (13..18).contains(&age);
    let old = age >= 65;
    let skin = SKIN[next(SKIN.len() as u32) as usize];
    let mut hair = HAIR[next(HAIR.len() as u32) as usize];
    if age >= 50 {
        let g = ((age as f32 - 50.0) / 25.0).clamp(0.0, 1.0) * (0.4 + 0.6 * next(100) as f32 / 100.0);
        let grey = if old && next(3) == 0 { (232, 230, 226) } else { (168, 164, 160) };
        hair = (
            (hair.0 as f32 + (grey.0 as f32 - hair.0 as f32) * g) as u8,
            (hair.1 as f32 + (grey.1 as f32 - hair.1 as f32) * g) as u8,
            (hair.2 as f32 + (grey.2 as f32 - hair.2 as f32) * g) as u8,
        );
    }
    let styles: &[Hair] = if child {
        &[Hair::Short, Hair::Long, Hair::Cap, Hair::Ponytail, Hair::Curly]
    } else if old {
        &[Hair::Short, Hair::Crop, Hair::Bald, Hair::Bun, Hair::Curly, Hair::Long]
    } else {
        &[Hair::Short, Hair::Long, Hair::Crop, Hair::Ponytail, Hair::Bun, Hair::Curly, Hair::Cap, Hair::Bald]
    };
    let hair_style = styles[next(styles.len() as u32) as usize];
    let top = TOPS[next(TOPS.len() as u32) as usize];
    let bottom = BOTTOMS[next(BOTTOMS.len() as u32) as usize];
    let shoes = SHOES[next(SHOES.len() as u32) as usize];
    let build = if child { 0.8 } else { 0.86 + next(30) as f32 / 100.0 };
    let belly = if child || teen { 0.0 } else { ((build - 1.0) * 2.5 + if age > 40 { 0.25 } else { 0.0 }).clamp(0.0, 1.0) * (next(100) as f32 / 100.0) };
    let bottoms = match next(10) {
        0..=5 => Bottoms::Trousers,
        6 | 7 => Bottoms::Shorts,
        _ => Bottoms::Skirt,
    };
    let beard = (!child && !teen && matches!(hair_style, Hair::Short | Hair::Crop | Hair::Bald | Hair::Curly) && next(3) == 0).then_some(hair);
    let glasses = !child && next(if old { 2 } else { 4 }) == 0;
    let jacket = (!child && next(4) == 0).then(|| [(52, 56, 64), (120, 90, 60), (40, 60, 90), (150, 40, 40), (200, 190, 160)][next(5) as usize]);
    Person {
        skin,
        hair,
        hair_style,
        top,
        bottom,
        shoes,
        height: height_m.clamp(0.9, 2.05),
        head: if child { 1.35 } else if teen { 1.08 } else { 1.0 },
        build,
        belly,
        stoop: if old { ((age as f32 - 65.0) / 20.0).clamp(0.2, 1.0) } else { 0.0 },
        beard,
        glasses,
        jacket,
        bottoms,
        sleeves: next(3) == 0,
    }
}

pub fn person_model_id(look: u32, age: u8, height_m: f32) -> String {
    format!("person:{look}:{age}:{}", (height_m * 100.0).round() as u32)
}

fn spec_for_human(h: Human) -> Person {
    match h {
        Human::Resident => Person {
            skin: (226, 176, 140), hair: (58, 40, 30), hair_style: Hair::Short,
            top: (150, 60, 52), bottom: (50, 60, 90), shoes: (40, 36, 36),
            height: 1.78, head: 1.0, build: 1.15,
            belly: 0.4, stoop: 0.0, beard: None, glasses: false, jacket: None, bottoms: Bottoms::Trousers, sleeves: false,
        },
        Human::Neighbour => Person {
            skin: (150, 100, 72), hair: (24, 20, 20), hair_style: Hair::Long,
            top: (70, 120, 110), bottom: (90, 80, 70), shoes: (150, 90, 60),
            height: 1.66, head: 1.0, build: 0.95,
            belly: 0.0, stoop: 0.0, beard: None, glasses: true, jacket: None, bottoms: Bottoms::Skirt, sleeves: true,
        },
        Human::Child => Person {
            skin: (238, 190, 154), hair: (190, 140, 70), hair_style: Hair::Cap,
            top: (230, 190, 60), bottom: (60, 90, 150), shoes: (200, 60, 60),
            height: 1.15, head: 1.35, build: 0.8,
            belly: 0.0, stoop: 0.0, beard: None, glasses: false, jacket: None, bottoms: Bottoms::Shorts, sleeves: false,
        },
        Human::Jogger => Person {
            skin: (200, 150, 118), hair: (110, 60, 40), hair_style: Hair::Short,
            top: (236, 120, 40), bottom: (36, 38, 46), shoes: (240, 240, 240),
            height: 1.72, head: 1.0, build: 0.95,
            belly: 0.0, stoop: 0.0, beard: None, glasses: false, jacket: None, bottoms: Bottoms::Shorts, sleeves: false,
        },
    }
}

fn spec_for_pet(p: Pet) -> Quad {
    match p {
        Pet::Labrador => {
            let mut s = quad(
                (214, 170, 98), (234, 204, 150), (176, 128, 66), (214, 170, 98), (204, 160, 90),
                (0.34, 0.4, 0.62), 0.24, (0.25, 0.24, 0.27), 0.13, (Ear::Floppy, 0.15),
                (Tail::Raised, 0.42, 0.1), NONE,
            );
            s.leg_w = 1.25;
            s.muzzle = 1.7;
            s
        }
        Pet::Terrier => {
            let mut s = quad(
                (236, 232, 224), (246, 244, 240), (172, 108, 56), (236, 232, 224), (236, 232, 224),
                (0.28, 0.32, 0.58), 0.27, (0.21, 0.21, 0.24), 0.11, (Ear::Floppy, 0.09),
                (Tail::Raised, 0.28, 0.08), &[Mark::Saddle, Mark::AccentHead],
            );
            s.muzzle = 1.3;
            s.leg_w = 1.1;
            s
        }
        Pet::Tabby => {
            let mut s = quad(
                (170, 134, 92), (224, 206, 178), (88, 62, 42), (160, 124, 86), (88, 62, 42),
                (0.21, 0.24, 0.62), 0.24, (0.19, 0.17, 0.17), 0.03, (Ear::Point, 0.1),
                (Tail::Cat, 0.62, 0.07), &[Mark::Tabby, Mark::CatEyes],
            );
            s.leg_w = 0.75;
            s.muzzle = 1.2;
            s
        }
        Pet::BlackCat => {
            let mut s = quad(
                (30, 30, 36), (40, 40, 46), (30, 30, 36), (30, 30, 36), (30, 30, 36),
                (0.2, 0.23, 0.62), 0.25, (0.18, 0.17, 0.17), 0.03, (Ear::Point, 0.11),
                (Tail::Cat, 0.66, 0.065), &[Mark::CatEyes],
            );
            s.leg_w = 0.72;
            s.muzzle = 1.2;
            s
        }
    }
}

fn spec_for(kind: ModelKind) -> Option<Spec> {
    match kind {
        ModelKind::Species(id) => spec_for_species(id),
        ModelKind::Human(h) => Some(Spec::Person(spec_for_human(h))),
        ModelKind::Person { look, age, height_cm } => Some(Spec::Person(person_for(look, age, height_cm as f32 / 100.0))),
        ModelKind::Pet(p) => Some(Spec::Quad(spec_for_pet(p))),
        ModelKind::Built(id, b) => Some(match spec_for_species(id)? {
            Spec::Quad(q) => Spec::Quad(build_quad_spec(q, b)),
            other => other,
        }),
    }
}

pub fn species_has_model(id: &str) -> bool {
    spec_for_species(id).is_some()
}

pub fn model_size_m(kind: ModelKind, species_length_cm: Option<f32>) -> f32 {
    match kind {
        ModelKind::Species(_) | ModelKind::Built(..) => species_length_cm.unwrap_or(50.0) / 100.0,
        ModelKind::Human(h) => spec_for_human(h).height,
        ModelKind::Person { height_cm, .. } => height_cm as f32 / 100.0,
        ModelKind::Pet(Pet::Labrador) => 0.95,
        ModelKind::Pet(Pet::Terrier) => 0.5,
        ModelKind::Pet(_) => 0.45,
    }
}

#[derive(Component, Default)]
pub struct Locomotion {
    pub phase: f32,
    pub pace: f32,
    pub sneak: f32,
    pub flying: bool,
}

#[derive(Component)]
pub struct Rig {
    body: Entity,
    limbs: Vec<(Entity, f32, f32)>,
    tail: Option<(Entity, Quat, f32)>,
    head: Option<Entity>,
    wings: Vec<(Entity, f32)>,
    bird: bool,
    joints: Vec<[Entity; 3]>,
    skeleton: Option<Skeleton>,
}

#[derive(Clone, Copy)]
enum Shape {
    Cube(Vec3),
    Blob(Vec3),
    Spike { len: f32, r0: f32 },
    Limb { to: Vec3, r0: f32, r1: f32 },
}

struct Builder<'a, 'w, 's> {
    cmd: &'a mut Commands<'w, 's>,
    meshes: &'a mut Assets<Mesh>,
    mats: &'a mut Assets<StandardMaterial>,
    parts: Vec<(Entity, Geo)>,
    eyes: Vec<(Entity, Geo)>,
    skins: Vec<LegSkin>,
    coat: f32,
}

struct LegSkin {
    joints: [Entity; 4],
    geom: LegGeom,
    shoulder: f32,
}

#[derive(Resource)]
struct FurTexture(Handle<Image>);

fn fur_texture(world: &mut World) -> Handle<Image> {
    if let Some(texture) = world.get_resource::<FurTexture>() {
        return texture.0.clone();
    }
    let mut data = Vec::with_capacity(128 * 128 * 4);
    for y in 0..128 {
        for x in 0..128_u32 {
            let seed = x.wrapping_mul(747796405).wrapping_add(2891336453);
            let phase = (seed >> 16) as f32 * 0.001;
            let strand = (y as f32 / 128.0 * PI * 6.0 + phase).sin();
            let c = (241.0 + 6.0 * strand + 3.0 * (phase * 17.0).sin()) as u8;
            data.extend([c, c, c, 255]);
        }
    }
    let mut image = Image::new(Extent3d { width: 128, height: 128, depth_or_array_layers: 1 }, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
    let pixels = image.data.as_mut().unwrap();
    let (mut offset, mut width) = (0, 128);
    while width > 1 {
        let next = pixels.len();
        for y in 0..width / 2 {
            for x in 0..width / 2 {
                for channel in 0..4 {
                    let sum: u16 = [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter()
                        .map(|(dx, dy)| pixels[offset + ((y * 2 + dy) * width + x * 2 + dx) * 4 + channel] as u16).sum();
                    pixels.push((sum / 4) as u8);
                }
            }
        }
        offset = next;
        width /= 2;
    }
    image.texture_descriptor.mip_level_count = 8;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    let handle = world.resource_mut::<Assets<Image>>().add(image);
    world.insert_resource(FurTexture(handle.clone()));
    handle
}

impl LegSkin {
    fn weights(&self, y: f32) -> [f32; 4] {
        let g = self.geom;
        let hip = smoothstep(self.shoulder, -self.shoulder * 0.5, y);
        let knee = smoothstep(-g.l1 * 0.72, -g.l1 - g.l2 * 0.28, y);
        let ankle = smoothstep(-g.l1 - g.l2 * 0.78, -g.l1 - g.l2 - g.l3 * 0.22, y);
        [1.0 - hip, hip * (1.0 - knee), hip * knee * (1.0 - ankle), hip * knee * ankle]
    }

    fn bindposes(&self) -> Vec<Mat4> {
        [self.geom.hip, Vec3::ZERO, Vec3::Y * self.geom.l1, Vec3::Y * (self.geom.l1 + self.geom.l2)]
            .into_iter().map(Mat4::from_translation).collect()
    }
}

impl Builder<'_, '_, '_> {
    fn shape(s: Shape, col: Rgb, coat: f32) -> Geo {
        let mut g = Geo::default();
        let col = tint(col, coat);
        g.colour(rgb(col.0, col.1, col.2));
        match s {
            Shape::Cube(d) => g.cuboid(Vec3::ZERO, d, 0.0),
            Shape::Blob(r) => g.blob_smooth(Vec3::ZERO, r, 8, 14),
            Shape::Spike { len, r0 } => g.taper(Vec3::ZERO, Vec3::Y, len, r0, 0.0, 5),
            Shape::Limb { to, r0, r1 } => g.capsule(Vec3::ZERO, to, r0, r1, 4, 10),
        }
        g
    }

    fn gather(list: &mut Vec<(Entity, Geo)>, parent: Entity, g: &Geo, t: &Transform) {
        let i = match list.iter().position(|(e, _)| *e == parent) {
            Some(i) => i,
            None => {
                list.push((parent, Geo::default()));
                list.len() - 1
            }
        };
        list[i].1.append_transformed(g, t);
    }

    fn part_rot(&mut self, parent: Entity, s: Shape, col: Rgb, at: Vec3, rot: Quat) {
        let g = Self::shape(s, col, self.coat);
        Self::gather(&mut self.parts, parent, &g, &Transform::from_translation(at).with_rotation(rot));
    }

    fn part(&mut self, parent: Entity, s: Shape, col: Rgb, at: Vec3) {
        self.part_rot(parent, s, col, at, Quat::IDENTITY);
    }

    fn eye(&mut self, parent: Entity, r: f32, at: Vec3) {
        let mut g = Self::shape(Shape::Blob(Vec3::splat(r * 0.82)), (16, 12, 10), 1.0);
        let side = at.x.signum();
        g.colour(rgb(235, 235, 230)).blob_smooth(Vec3::new(side * r * 0.46, r * 0.36, -r * 0.56), Vec3::splat(r * 0.12), 4, 8);
        Self::gather(&mut self.eyes, parent, &g, &Transform::from_translation(at));
    }

    fn mammal_eye(&mut self, parent: Entity, r: f32, at: Vec3, fur: Rgb, cat: bool) {
        let normal = Vec3::new(at.x.signum() * 0.85, 0.16, -0.5).normalize();
        let at = at + normal * r * 0.3;
        let rot = Quat::from_rotation_arc(Vec3::Z, normal);
        self.part_rot(parent, Shape::Blob(Vec3::new(r * 1.4, r, r * 0.45)), tint(fur, 0.66), at - normal * r * 0.2, rot);
        let mut g = Self::shape(Shape::Blob(Vec3::new(r, r * 0.73, r * 0.5)), (18, 14, 12), 1.0);
        g.colour(if cat { rgb(146, 156, 64) } else { rgb(56, 39, 26) }).blob_smooth(Vec3::new(0.0, 0.0, r * 0.4), Vec3::new(r * 0.64, r * 0.6, r * 0.14), 8, 16);
        g.colour(rgb(6, 6, 8)).blob_smooth(Vec3::new(0.0, 0.0, r * 0.52), Vec3::new(r * if cat { 0.16 } else { 0.4 }, r * 0.47, r * 0.08), 8, 14);
        g.colour(rgb(232, 236, 230)).blob_smooth(Vec3::new(-r * 0.23, r * 0.26, r * 0.54), Vec3::splat(r * 0.1), 4, 8);
        Self::gather(&mut self.eyes, parent, &g, &Transform::from_translation(at).with_rotation(rot));
    }

    fn ear(&mut self, parent: Entity, at: Vec3, size: Vec2, splay: f32, pointed: bool, outer: Rgb, inner: Rgb) {
        let mut g = Geo::default();
        for back in [false, true] {
            g.patch(6, 28, back, &|r, a| {
                let y = a.cos();
                let x = a.sin() * (1.0 - if pointed { 0.65 * y.max(0.0) } else { 0.0 });
                let depth = (1.0 - r * r) * size.x * if back { 0.5 } else { 0.34 };
                let c = if back { outer } else { mixc(tint(inner, 0.72), outer, smoothstep(0.65, 1.0, r)) };
                (Vec3::new(x * r * size.x, (y * r + 1.0) * size.y * 0.5, depth + y * r * size.x * 0.12), rgb(c.0, c.1, c.2))
            });
        }
        Self::gather(&mut self.parts, parent, &g, &Transform::from_translation(at).with_rotation(Quat::from_rotation_z(splay)));
    }

    fn finish(&mut self) {
        let body = self.mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.95, reflectance: 0.18, ..default() });
        if self.coat < 1.0 {
            let material = body.clone();
            self.cmd.queue(move |world: &mut World| {
                if world.contains_resource::<Assets<Image>>() && world.contains_resource::<Assets<StandardMaterial>>() {
                    let texture = fur_texture(world);
                    if let Some(mut mat) = world.resource_mut::<Assets<StandardMaterial>>().get_mut(&material) {
                        mat.base_color_texture = Some(texture);
                    }
                }
            });
        }
        let eye = self.mats.add(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.3,
            reflectance: 0.25,
            ..default()
        });
        for (list, mat, role) in
            [(std::mem::take(&mut self.parts), body, MatRole::Creature), (std::mem::take(&mut self.eyes), eye, MatRole::Eye)]
        {
            for (parent, geo) in list {
                let mut mesh = geo.into_mesh();
                if self.coat < 1.0 && role == MatRole::Creature {
                    let uv: Vec<_> = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap().iter()
                        .map(|p| [p[0] * 4.0 + p[1] * 6.0, p[2] * 5.0 + p[1] * 2.0]).collect();
                    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
                }
                let skin = self.skins.iter().find(|s| s.joints[1] == parent);
                if let Some(skin) = skin {
                    let weights: Vec<_> = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap().iter().map(|p| skin.weights(p[1])).collect();
                    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(vec![[0, 1, 2, 3]; weights.len()]));
                    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
                    mesh.generate_skinned_mesh_bounds().expect("valid animal skin");
                }
                let e = self
                    .cmd
                    .spawn((Mesh3d(self.meshes.add(mesh)), MeshMaterial3d(mat.clone()), StyleRole(role), Transform::default()))
                    .id();
                self.cmd.entity(parent).add_child(e);
                if let Some(skin) = skin {
                    let (joints, poses) = (skin.joints.to_vec(), skin.bindposes());
                    self.cmd.queue(move |world: &mut World| {
                        world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
                        let inverse_bindposes = world.resource_mut::<Assets<SkinnedMeshInverseBindposes>>().add(poses);
                        world.entity_mut(e).insert((SkinnedMesh { inverse_bindposes, joints }, DynamicSkinnedMeshBounds));
                    });
                }
            }
        }
    }

    fn loft(&mut self, parent: Entity, rings: &[Ring], sides: usize, up: Vec3, colour: &dyn Fn(f32, f32) -> Rgb) {
        let mut g = Geo::default();
        let coat = self.coat;
        g.loft(rings, sides, up, &|t, a| {
            let c = tint(colour(t, a), coat);
            rgb(c.0, c.1, c.2)
        });
        Self::gather(&mut self.parts, parent, &g, &Transform::IDENTITY);
    }

    fn pivot(&mut self, parent: Entity, at: Vec3) -> Entity {
        let e = self.cmd.spawn((Transform::from_translation(at), Visibility::default())).id();
        self.cmd.entity(parent).add_child(e);
        e
    }
}


const WHITE_FUR: Rgb = (246, 244, 240);


const LEG_SLOTS: [(f32, f32); 4] = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];

fn leg_layout(s: &Quad) -> Skeleton {
    let (bw, bh, bl) = s.body;
    let bz = 0.12;
    let mut legs = [LegGeom { hip: Vec3::ZERO, l1: 0.0, l2: 0.0, l3: 0.0, front: true }; 4];
    for (i, (sx, sz)) in LEG_SLOTS.into_iter().enumerate() {
        let z = if sz < 0.0 { bz - bl * 0.26 } else { bz + bl * 0.3 };
        legs[i] = LegGeom {
            hip: Vec3::new(bw * 0.27 * sx, s.leg + bh * 0.2 + 0.02, z),
            l1: s.leg * 0.48 + bh * 0.2,
            l2: s.leg * 0.34,
            l3: s.leg * 0.2,
            front: sz < 0.0,
        };
    }
    Skeleton { legs, body_len: bl }
}

pub fn quad_skeleton(species: &str, b: Build, size_m: f32) -> Option<Skeleton> {
    match spec_for(ModelKind::Built(species, b))? {
        Spec::Quad(q) => Some(leg_layout(&q).scaled(size_m)),
        _ => None,
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mixc(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

fn tint(c: Rgb, k: f32) -> Rgb {
    let m = |x: u8| (x as f32 * k).round().clamp(0.0, 255.0) as u8;
    (m(c.0), m(c.1), m(c.2))
}

fn grain(t: f32, a: f32, salt: f32) -> f32 {
    0.98 + 0.02 * (t * 63.0 + a.cos() * 7.0 + salt).sin() * (a.sin() * 11.0 + salt).cos()
}

fn smooth_path(pts: &[Vec3], per: usize) -> Vec<Vec3> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::new();
    for i in 0..pts.len() - 1 {
        let p0 = pts[i.saturating_sub(1)];
        let (p1, p2) = (pts[i], pts[i + 1]);
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        for k in 0..per {
            let t = k as f32 / per as f32;
            let (t2, t3) = (t * t, t * t * t);
            out.push(0.5 * ((2.0 * p1) + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3));
        }
    }
    out.push(*pts.last().expect("non-empty"));
    out
}

fn tail_rings(path: &[Vec3], radius: &dyn Fn(f32) -> f32, flat: f32) -> Vec<Ring> {
    let pts = smooth_path(path, 4);
    let n = pts.len();
    pts
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            let f = i as f32 / (n - 1) as f32;
            let r = radius(f) * (1.0 - f.powi(6)).sqrt().max(0.05);
            Ring::new(c, r * flat, r)
        })
        .collect()
}

fn tail_loft(b: &mut Builder, pivot: Entity, path: &[Vec3], radius: &dyn Fn(f32) -> f32, flat: f32, colour: &dyn Fn(f32, f32) -> Rgb) {
    let rings = tail_rings(path, radius, flat);
    b.loft(pivot, &rings, 12, Vec3::X, &|t, a| colour(t, FRAC_PI_2 - a));
}

fn smooth_rings(rings: &[Ring]) -> Vec<Ring> {
    let centres = smooth_path(&rings.iter().map(|r| r.c).collect::<Vec<_>>(), 3);
    let radii = smooth_path(&rings.iter().map(|r| Vec3::new(r.rx, r.ry, 0.0)).collect::<Vec<_>>(), 3);
    centres.into_iter().zip(radii).map(|(c, r)| Ring::new(c, r.x.max(0.001), r.y.max(0.001))).collect()
}

fn build_quad(b: &mut Builder, root: Entity, s: &Quad) -> Rig {
    let body = b.pivot(root, Vec3::ZERO);
    let (bw, bh, bl) = s.body;
    let by = s.leg + bh * 0.5;
    let bz = 0.12;
    let spiny = s.marks.contains(&Mark::Spines);
    let has = |m: Mark| s.marks.contains(&m);
    let chest = has(Mark::WhiteChest);
    let masked = has(Mark::Mask);
    let badger = has(Mark::FaceStripes);
    let low_head = masked || badger;

    let (hw, hh, hl) = s.head;
    let hz = bz - bl * 0.5 - hl * 0.3;
    let hy = s.leg + bh * if low_head { 0.62 } else { 0.88 };
    let prof: [(f32, f32, f32, f32); 10] = [
        (-0.075, 0.06, 0.08, 0.08),
        (-0.045, 0.24, 0.3, 0.06),
        (0.0, 0.42, 0.5, 0.1),
        (0.07, 0.78, 0.9, 0.06),
        (0.2, 1.0, 1.06, 0.07),
        (0.4, 0.86, 0.94, 0.1),
        (0.58, 0.96, 1.06, 0.0),
        (0.77, 1.0, 1.08, 0.02),
        (0.91, 0.78, 1.0, 0.12),
        (1.0, 0.58, 0.8, 0.26),
    ];
    let mut rings: Vec<Ring> = prof
        .iter()
        .map(|&(u, w, h, dy)| {
            let rear = (1.0 - u).powf(1.5) * s.hunch;
            let neck = if low_head { smoothstep(0.77, 1.0, u) } else { 0.0 };
            let z = bz + bl * 0.52 - u * bl * 1.04;
            Ring::new(Vec3::new(0.0, by + (dy - neck * 0.26) * bh + rear * bh * 0.22, z), bw * 0.5 * w, bh * 0.5 * h * (1.0 - neck * 0.35) + rear * bh * 0.08)
        })
        .collect();
    let front = rings.last().expect("rings").c;
    let neck_end = Vec3::new(0.0, hy - hh * 0.12, hz + hl * 0.12);
    rings.push(Ring::new(front.lerp(neck_end, 0.45) + Vec3::Y * bh * 0.04, (bw * 0.3).max(hw * 0.4), (bh * 0.34).max(hh * 0.42)));
    rings.push(Ring::new(neck_end, hw * 0.36, hh * 0.38));
    let n_body = prof.len() as f32 + 1.0;
    let back_c = tint(s.fur, 0.78);
    let body_colour = |t: f32, a: f32| -> Rgb {
        let (sn, cs) = (a.sin(), a.cos());
        let u = (t * (n_body + 1.0) / n_body).min(1.0);
        let mut c = mixc(s.fur, back_c, smoothstep(0.55, 0.95, sn));
        c = mixc(c, s.belly, smoothstep(-0.05, -0.6, sn));
        if chest && sn < 0.15 && u > 0.82 {
            c = mixc(c, WHITE_FUR, smoothstep(0.82, 0.9, u));
        }
        if has(Mark::Saddle) && sn > 0.35 && (0.22..0.7).contains(&u) {
            c = s.accent;
        }
        if has(Mark::Stripe) && sn > 0.0 && (0.1..0.66).contains(&cs.abs()) {
            c = s.tail_tip;
        }
        if has(Mark::Tabby) && sn > -0.25 && ((u * 9.0 + cs * 0.6).fract() < 0.34) {
            c = mixc(c, s.accent, 0.8);
        }
        if spiny {
            c = mixc(s.belly, s.fur, smoothstep(-0.2, 0.2, sn));
        }
        tint(c, grain(t, a, 1.0))
    };
    b.loft(body, &smooth_rings(&rings), 24, Vec3::Y, &body_colour);

    let head = b.pivot(body, Vec3::new(0.0, hy, hz));
    let face_white = has(Mark::WhiteFace);
    let head_c = if face_white || badger {
        (238, 236, 230)
    } else if spiny {
        s.belly
    } else if has(Mark::AccentHead) {
        s.accent
    } else {
        s.fur
    };
    let chin_c = if chest || badger || masked { WHITE_FUR } else { s.belly };
    let (sn, mz) = (s.snout, s.muzzle);
    let tip_y = -hh * 0.14 - sn * 0.12;
    let tip_z = -hl * 0.47 - sn * 1.03;
    let hrings = [
        Ring::new(Vec3::new(0.0, hh * 0.05, hl * 0.5), hw * 0.16, hh * 0.18),
        Ring::new(Vec3::new(0.0, hh * 0.06, hl * 0.33), hw * 0.42, hh * 0.45),
        Ring::new(Vec3::new(0.0, hh * 0.04, hl * 0.05), hw * 0.54, hh * 0.5),
        Ring::new(Vec3::new(0.0, -hh * 0.02, -hl * 0.24), hw * 0.46, hh * 0.4),
        Ring::new(Vec3::new(0.0, -hh * 0.08, -hl * 0.43), hw * 0.27 * mz.min(1.3), hh * 0.23),
        Ring::new(Vec3::new(0.0, -hh * 0.11 - sn * 0.06, -hl * 0.45 - sn * 0.55), hw * 0.19 * mz, hh * 0.21),
        Ring::new(Vec3::new(0.0, tip_y, -hl * 0.45 - sn), hw * 0.1 * mz, hh * 0.11),
        Ring::new(Vec3::new(0.0, tip_y, tip_z), hw * 0.03, hh * 0.03),
    ];
    let eye_t = hrings.windows(2).take(3).map(|r| r[0].c.distance(r[1].c)).sum::<f32>()
        / hrings.windows(2).map(|r| r[0].c.distance(r[1].c)).sum::<f32>();
    let snout_c = if masked { WHITE_FUR } else { head_c };
    let head_colour = |t: f32, a: f32| -> Rgb {
        let (sa, ca) = (a.sin(), a.cos());
        let mut c = head_c;
        if t > 0.62 {
            c = mixc(c, snout_c, smoothstep(0.62, 0.7, t));
        }
        c = mixc(c, chin_c, smoothstep(-0.25, -0.65, sa));
        if masked {
            let along = ((t - eye_t + 0.02) / 0.27).powi(2);
            let patch = along + ((sa - 0.02) / 0.62).powi(2);
            let brow = smoothstep(0.3, 0.52, sa) * (1.0 - smoothstep(0.65, 0.84, sa)) * (1.0 - smoothstep(0.7, 1.25, along));
            c = mixc(c, WHITE_FUR, brow);
            c = mixc(c, WHITE_FUR, smoothstep(0.2, 0.4, t) * smoothstep(0.0, -0.55, sa));
            let bridge = smoothstep(eye_t + 0.04, eye_t + 0.16, t) * (1.0 - smoothstep(0.91, 1.0, t)) * smoothstep(0.08, 0.55, sa);
            c = mixc(c, s.accent, (1.0 - smoothstep(0.82, 1.04, patch)).max(bridge));
        }
        if badger && (0.18..0.9).contains(&t) && (-0.1..0.8).contains(&sa) {
            c = s.accent;
        }
        if badger && t < 0.18 {
            c = s.fur;
        }
        if has(Mark::Eyepatch) && (0.44..0.66).contains(&t) && (0.0..0.6).contains(&sa) && ca.abs() > 0.45 {
            c = (244, 240, 232);
        }
        if has(Mark::Stripe) && sa > 0.55 && ca.abs() < 0.22 && t < 0.7 {
            c = s.tail_tip;
        }
        tint(c, grain(t, a, 2.0))
    };
    b.loft(head, &with_cuts(&smooth_rings(&hrings), &[0.18, 0.44, 0.66, 0.7, 0.9]), if masked { 40 } else { 24 }, Vec3::Y, &head_colour);
    let pink_nose = face_white || has(Mark::PinkNose);
    let nose_c = if pink_nose { (226, 140, 150) } else { (24, 20, 20) };
    let nr = (0.02 + hw * 0.05) * mz.sqrt();
    b.part(head, Shape::Blob(Vec3::new(nr * 1.15, nr * 0.85, nr)), nose_c, Vec3::new(0.0, tip_y + nr * 0.2, tip_z + nr * 0.3));
    for sx in [-1.0, 1.0] {
        let at = Vec3::new(hw * 0.12 * mz * sx, tip_y, tip_z + sn * 0.4 + hl * 0.04);
        b.part(head, Shape::Blob(Vec3::new(hw * 0.1 * mz, hh * 0.065, sn * 0.22 + hl * 0.06)), mixc(chin_c, head_c, 0.3), at);
        for spread in [-1.0, 0.0, 1.0] {
            b.part(head, Shape::Limb { to: Vec3::new(hw * 0.48 * sx, hh * 0.08 * spread, hl * 0.16 * spread), r0: 0.0015, r1: 0.0005 }, mixc(s.belly, (140, 136, 130), 0.5), at);
        }
        let r = (0.02 + hw * 0.055) * 0.85 * s.eye;
        let (ey, ez) = (hh * 0.11, -hl * 0.26);
        let ry = hh * 0.42;
        let ex = hw * 0.46 * (1.0 - ((ey + hh * 0.02) / ry).powi(2)).max(0.1).sqrt() - r * 0.45;
        let at = Vec3::new(ex * sx, ey, ez);
        b.mammal_eye(head, r * 0.86, at, if masked { s.accent } else { head_c }, has(Mark::CatEyes));
    }
    let e = s.ear_size;
    let inner = if face_white || masked { (60, 52, 56) } else { mixc(s.belly, (214, 160, 150), if matches!(s.ear, Ear::Big) { 0.5 } else { 0.15 }) };
    for sx in [-1.0f32, 1.0] {
        let base = Vec3::new(hw * 0.3 * sx, hh * 0.36, hl * 0.12);
        match s.ear {
            Ear::Floppy => {
                b.part_rot(head, Shape::Blob(Vec3::new(0.018 + e * 0.1, e * 0.56, e * 0.36)), s.accent, Vec3::new(hw * 0.47 * sx, hh * 0.06, hl * 0.18), Quat::from_rotation_z(0.18 * sx));
            }
            Ear::Tiny => {
                let c = if badger { WHITE_FUR } else { s.fur };
                b.part(head, Shape::Blob(Vec3::new(e * 0.5, e * 0.45, e * 0.3)), c, base + Vec3::Y * e * 0.05);
            }
            _ => {
                let (len, wide, splay) = match s.ear {
                    Ear::Point => (e * 1.05, e * 0.42, 0.16),
                    Ear::Round => (e * 0.62, e * 0.5, 0.35),
                    Ear::Big => (e * 0.9, e * 0.55, 0.55),
                    Ear::Oval => (e, e * 0.42, 0.22),
                    _ => (e, e * 0.4, 0.2),
                };
                let outer = if masked { (220, 214, 196) } else if face_white || has(Mark::Socks) { s.accent } else { s.fur };
                b.ear(head, base, Vec2::new(wide, len), -splay * sx, s.ear == Ear::Point, outer, inner);
            }
        }
    }

    if spiny {
        let shell = smooth_rings(&rings[..10]);
        for (row, ring) in shell.iter().enumerate().skip(3).take(shell.len() - 6) {
            for k in 0..23 {
                let a = (0.04 + (k as f32 + (row % 2) as f32 * 0.5) / 24.0 * 0.92) * PI;
                let normal = Vec3::new(a.cos(), a.sin(), 0.35).normalize();
                let at = ring.c + Vec3::new(ring.rx * a.cos(), ring.ry * a.sin(), 0.0) - normal * 0.008;
                let len = 0.045 + 0.016 * ((row * 13 + k * 7) as f32).sin().abs();
                let colour = mixc(s.accent, (212, 188, 146), ((row * 7 + k * 11) % 9) as f32 / 8.0);
                b.part_rot(body, Shape::Spike { len, r0: 0.008 }, colour, at, Quat::from_rotation_arc(Vec3::Y, normal));
            }
        }
    }

    let mut joints = Vec::new();
    let layout = leg_layout(s);
    for (i, g) in layout.legs.iter().enumerate() {
        let (sx, sz) = LEG_SLOTS[i];
        let pivot = b.pivot(body, g.hip);
        let knee = b.pivot(pivot, Vec3::new(0.0, -g.l1, 0.0));
        let ankle = b.pivot(knee, Vec3::new(0.0, -g.l2, 0.0));
        let w = (0.05 + s.leg * 0.12).min(0.09) * s.leg_w;
        let foot = if has(Mark::Socks) { s.accent } else { s.leg_c };
        let hind = sz > 0.0;
        let top = if hind { w * 1.05 } else { w * 0.72 };
        let paw = (w * 0.32).min(g.l3 * 0.5);
        let length = g.l1 + g.l2 + g.l3;
        let leg = [
            Ring::new(Vec3::new(-sx * bw * 0.08, bh * 0.32, 0.0), top * 0.4, top * 0.6),
            Ring::new(Vec3::new(-sx * bw * 0.04, bh * 0.08, 0.0), top * 0.55, top * 0.65),
            Ring::new(Vec3::ZERO, top * 0.8, top * 0.95),
            Ring::new(Vec3::new(0.0, -g.l1 * 0.5, 0.0), top * 0.62, top * 0.8),
            Ring::new(Vec3::new(0.0, -g.l1, 0.0), w * 0.4, w * 0.46),
            Ring::new(Vec3::new(0.0, -g.l1 - g.l2 * 0.5, 0.0), w * 0.3, w * 0.35),
            Ring::new(Vec3::new(0.0, -g.l1 - g.l2, 0.0), w * 0.3, w * 0.34),
            Ring::new(Vec3::new(0.0, -length + paw * 1.6, -w * 0.1), w * 0.34, w * 0.42),
            Ring::new(Vec3::new(0.0, -length + paw, -w * 0.24), w * 0.42, w * 0.56),
        ];
        b.loft(pivot, &smooth_rings(&leg), 16, Vec3::NEG_Z, &|t, a| {
            tint(mixc(s.fur, foot, smoothstep(0.35, 0.85, t)), grain(t, a, 3.0 + i as f32))
        });
        b.part(pivot, Shape::Blob(Vec3::new(w * 0.45, paw, w * 0.62)), foot, Vec3::new(0.0, -length + paw, -w * 0.3));
        let (toes, spread, toe_size) = if masked { (5, 0.72, Vec3::new(0.11, 0.55, 0.4)) } else { (3, 0.52, Vec3::new(0.15, 0.7, 0.28)) };
        let toe_r = Vec3::new(w, paw, w) * toe_size;
        for toe in 0..toes {
            let x = (toe as f32 / (toes - 1) as f32 - 0.5) * w * spread;
            b.part(pivot, Shape::Blob(toe_r), foot, Vec3::new(x, -length + toe_r.y, -w * 0.75));
        }
        b.skins.push(LegSkin { joints: [body, pivot, knee, ankle], geom: *g, shoulder: bh * 0.3 });
        joints.push([pivot, knee, ankle]);
    }

    let (tl, tw) = (s.tail_len, s.tail_w);
    let tail_pivot = b.pivot(body, Vec3::new(0.0, s.leg + bh * 0.62, bz + bl * 0.46));
    let mut base = Quat::from_rotation_x(-0.15);
    let mut sway = 0.25;
    let (tc, tip) = (s.tail_c, s.tail_tip);
    let v = |y: f32, z: f32| Vec3::new(0.0, y * tl, z * tl);
    match s.tail {
        Tail::Bushy => {
            let path = [v(0.0, 0.0), v(-0.06, 0.3), v(-0.12, 0.6), v(-0.1, 0.85), v(-0.04, 1.02)];
            tail_loft(b, tail_pivot, &path, &|f| tw * (0.22 + 0.36 * smoothstep(0.0, 0.35, f) - 0.5 * smoothstep(0.75, 1.0, f)).max(0.02), 0.95, &|t, a| {
                tint(if t > 0.84 { tip } else { mixc(tc, tint(tc, 0.85), smoothstep(0.6, 0.95, a.sin())) }, grain(t, a, 7.0))
            });
        }
        Tail::Ringed => {
            let path = [v(0.0, 0.0), v(-0.05, 0.35), v(-0.12, 0.7), v(-0.16, 1.0)];
            let rings = tail_rings(&path, &|f| tw * (0.38 + 0.14 * smoothstep(0.0, 0.25, f) - 0.36 * smoothstep(0.72, 1.0, f)), 1.0);
            let cuts: Vec<_> = (1..12).map(|i| i as f32 / 12.0).collect();
            b.loft(tail_pivot, &with_cuts(&rings, &cuts), 16, Vec3::X, &|t, a| {
                tint(if t >= 11.0 / 12.0 || (t * 6.0).fract() >= 0.5 { tip } else { tc }, grain(t, a, 7.0))
            });
            base = Quat::from_rotation_x(0.18);
        }
        Tail::Rope => {
            let path = [v(0.0, 0.0), v(-0.12, 0.35), v(-0.3, 0.7), v(-0.38, 1.0)];
            tail_loft(b, tail_pivot, &path, &|f| tw * 0.5 * (1.0 - 0.85 * f), 1.0, &|t, _| mixc(tc, tip, smoothstep(0.25, 0.5, t)));
        }
        Tail::Coil => {
            let path = [v(0.0, 0.0), v(-0.06, 0.3), v(-0.13, 0.6), v(-0.15, 0.8), v(-0.07, 0.96), v(0.07, 0.94), v(0.1, 0.8), v(0.01, 0.75)];
            tail_loft(b, tail_pivot, &path, &|f| tw * (0.5 - 0.3 * f), 1.0, &|t, a| tint(if t > 0.62 { tip } else { tc }, grain(t, a, 7.0)));
        }
        Tail::Raised => {
            let path = [v(0.0, 0.0), v(0.05, 0.4), v(0.1, 0.78), v(0.12, 1.0)];
            tail_loft(b, tail_pivot, &path, &|f| tw * (0.55 - 0.4 * f), 1.0, &|t, _| if t > 0.75 { tip } else { tc });
            base = Quat::from_rotation_x(if tl > 0.35 { -0.45 } else { -0.9 });
            sway = 0.35;
        }
        Tail::Cat => {
            let path = [v(0.0, 0.0), v(0.22, 0.28), v(0.58, 0.4), v(0.88, 0.34), v(1.0, 0.2)];
            tail_loft(b, tail_pivot, &path, &|f| tw * (0.5 - 0.12 * f), 1.0, &|t, a| {
                let c = if has(Mark::Tabby) && (t * 7.0).fract() < 0.4 { mixc(tc, s.accent, 0.8) } else { tc };
                if t > 0.9 { tip } else { tint(c, grain(t, a, 9.0)) }
            });
            base = Quat::IDENTITY;
            sway = 0.18;
        }
        Tail::Stub => {
            b.part(tail_pivot, Shape::Blob(Vec3::new(tw * 0.5, tw * 0.5, tl * 0.5)), tc, Vec3::new(0.0, 0.0, tl * 0.5));
        }
        Tail::Curl => {
            let path = if has(Mark::Stripe) {
                [v(0.0, 0.0), v(0.18, 0.2), v(0.55, 0.3), v(0.88, 0.2), v(1.0, 0.02)]
            } else {
                [v(0.0, 0.0), v(0.15, 0.32), v(0.5, 0.46), v(0.87, 0.3), v(1.0, -0.08)]
            };
            tail_loft(b, tail_pivot, &path, &|f| tw * (0.38 + 0.25 * smoothstep(0.0, 0.5, f) - 0.45 * smoothstep(0.8, 1.0, f)).max(0.03), 1.0, &|t, a| {
                let c = if has(Mark::Stripe) && a.sin() > 0.0 { tip } else { tc };
                tint(if t > 0.88 { tip } else { c }, grain(t, a, 11.0))
            });
            base = Quat::IDENTITY;
            sway = 0.12;
        }
    }

    Rig { body, limbs: Vec::new(), tail: Some((tail_pivot, base, sway)), head: Some(head), wings: Vec::new(), bird: false, joints, skeleton: Some(layout) }
}

fn build_bird(b: &mut Builder, root: Entity, s: &Bird) -> Rig {
    let body = b.pivot(root, Vec3::ZERO);
    let (tw, th, tl) = s.torso;
    let by = s.leg_len + th * 0.5;
    let bz = 0.04;
    let hr = s.head_r;
    let neck_len = s.neck;
    let hy = by + th * 0.28 + neck_len;
    let hz = bz - tl * 0.5;

    let rings = [
        Ring::new(Vec3::new(0.0, by + th * 0.1, bz + tl * 0.56), tw * 0.12, th * 0.1),
        Ring::new(Vec3::new(0.0, by + th * 0.04, bz + tl * 0.38), tw * 0.36, th * 0.32),
        Ring::new(Vec3::new(0.0, by, bz + tl * 0.08), tw * 0.5, th * 0.5),
        Ring::new(Vec3::new(0.0, by + th * 0.02, bz - tl * 0.22), tw * 0.47, th * 0.5),
        Ring::new(Vec3::new(0.0, by + th * 0.22, bz - tl * 0.44), tw * 0.34, th * 0.36),
        Ring::new(Vec3::new(0.0, hy - hr * 0.55, hz + hr * 0.15), hr * 0.62, hr * 0.62),
        Ring::new(Vec3::new(0.0, hy - hr * 0.1, hz + hr * 0.05), hr * 0.5, hr * 0.5),
    ];
    let neck_c = if s.bare_head { s.head } else { s.body };
    b.loft(body, &smooth_rings(&rings), 20, Vec3::Y, &|t, a| {
        let sn = a.sin();
        let mut c = mixc(s.body, s.belly, smoothstep(0.05, -0.55, sn));
        if t > 0.72 {
            c = mixc(c, neck_c, smoothstep(0.72, 0.85, t));
        }
        if let Some(bib) = s.bib {
            if (0.5..0.82).contains(&t) && sn < 0.2 {
                c = bib;
            }
        }
        tint(c, grain(t, a, 13.0))
    });

    let head = b.pivot(body, Vec3::new(0.0, hy, hz));
    let skull = [
        Ring::new(Vec3::new(0.0, -hr * 0.12, hr * 0.9), hr * 0.18, hr * 0.24),
        Ring::new(Vec3::new(0.0, 0.0, hr * 0.55), hr * 0.78, hr * 0.86),
        Ring::new(Vec3::new(0.0, hr * 0.06, 0.0), hr, hr * 0.96),
        Ring::new(Vec3::new(0.0, hr * 0.04, -hr * 0.5), hr * 0.84, hr * 0.79),
        Ring::new(Vec3::new(0.0, -hr * 0.1, -hr * 0.85), hr * 0.48, hr * 0.43),
        Ring::new(Vec3::new(0.0, -hr * 0.12, -hr * 1.02), hr * 0.12, hr * 0.16),
    ];
    b.loft(head, &smooth_rings(&skull), 24, Vec3::Y, &|t, a| {
        let mut c = s.head;
        if let Some(nape) = s.nape {
            c = mixc(c, nape, 1.0 - smoothstep(0.25, 0.42, t));
        }
        if let Some(bib) = s.bib {
            c = mixc(c, bib, smoothstep(0.4, 0.65, t) * smoothstep(-0.3, -0.7, a.sin()));
        }
        if let Some(patch) = s.patch {
            let eye = ((t - 0.73) / 0.2).powi(2) + ((a.sin() - 0.16) / 0.4).powi(2);
            c = mixc(c, patch, 1.0 - smoothstep(0.7, 1.0, eye));
        }
        c
    });
    if let Some((c, len)) = s.crest {
        for k in [-1.0f32, 0.0, 1.0] {
            let x = k * hr * 0.2;
            let path = [
                Vec3::new(x, hr * 0.7, -hr * 0.5),
                Vec3::new(x * 1.2, hr * 0.98, hr * 0.15),
                Vec3::new(x * 1.4, hr + len * 0.3, hr * 0.7),
                Vec3::new(x * 1.6, hr + len * (0.85 - 0.1 * k.abs()), hr * 0.85 + len * 0.1),
            ];
            tail_loft(b, head, &path, &|f| 0.024 * (1.0 - 0.6 * f), 1.0, &|_, _| c);
        }
    }
    let (bh, bl) = (s.beak_h, s.beak_len);
    let droop = if s.curved { 0.55 } else { 0.08 };
    let beak: Vec<Ring> = (0..=5)
        .map(|i| {
            let f = i as f32 / 5.0;
            let c = Vec3::new(0.0, -hr * 0.12 - f * f * bl * droop, -hr * 0.82 - f * bl);
            let r = (bh * 0.5 * (1.0 - f).powf(0.8)).max(0.002);
            Ring::new(c, r * 0.85, r)
        })
        .collect();
    b.loft(head, &with_cuts(&beak, &[0.55, 0.8]), 8, Vec3::Y, &|t, a| match s.bill_mark {
        Some(m) if (0.55..0.8).contains(&t) && a.sin() < 0.3 => m,
        _ => s.beak,
    });
    for sx in [-1.0, 1.0] {
        b.eye(head, hr * 0.16, Vec3::new(hr * 0.82 * sx, hr * 0.18, -hr * 0.57));
    }

    let mut wings = Vec::new();
    for sx in [-1.0_f32, 1.0] {
        let pivot = b.pivot(body, Vec3::new(tw * 0.44 * sx, by + th * 0.2, bz - tl * 0.1));
        let wr = [
            Ring::new(Vec3::new(0.01 * sx, -th * 0.05, -tl * 0.02), 0.012, th * 0.22),
            Ring::new(Vec3::new(0.016 * sx, -th * 0.1, tl * 0.25), 0.02, th * 0.34),
            Ring::new(Vec3::new((0.014 - tw * 0.14) * sx, -th * 0.11, tl * 0.55), 0.016, th * 0.26),
            Ring::new(Vec3::new((0.01 - tw * 0.34) * sx, -th * 0.09, tl * 0.82), 0.008, th * 0.1),
            Ring::new(Vec3::new((0.006 - tw * 0.4) * sx, -th * 0.07, tl * 0.9), 0.002, 0.004),
        ];
        let shoulder = s.shoulder;
        b.loft(pivot, &with_cuts(&smooth_rings(&wr), &[0.3, 0.36, 0.42, 0.48]), 16, Vec3::Y, &|t, a| {
            let mut c = mixc(s.wing, s.wing_tip, smoothstep(0.45, 0.75, t));
            if let Some(bc) = s.bars {
                if (0.3..0.36).contains(&t) || (0.42..0.48).contains(&t) {
                    c = bc;
                }
            }
            if let Some(sc) = shoulder {
                if t < 0.35 {
                    c = sc;
                }
            }
            tint(c, grain(t, a, 17.0))
        });
        for feather in 0..7 {
            let f = feather as f32 / 6.0;
            b.part_rot(pivot, Shape::Blob(Vec3::new(0.008, th * 0.06, tl * (0.27 - f * 0.07))), mixc(s.wing_tip, s.wing, f * 0.65), Vec3::new((0.035 - tw * 0.09) * sx, -th * (0.34 - f * 0.45), tl * (0.38 + f * 0.08)), Quat::from_rotation_x(-0.12 - f * 0.06));
        }
        wings.push((pivot, sx));
    }
    let tail_pivot = b.pivot(body, Vec3::new(0.0, by + th * 0.12, bz + tl * 0.42));
    for feather in -3..=3_i32 {
        let spread = feather as f32 / 3.0;
        let len = s.tail_len * (1.0 - spread.abs() * 0.1);
        let fan = [
            Ring::new(Vec3::new(spread * s.tail_w * 0.12, 0.0, 0.0), s.tail_w * 0.065, 0.008),
            Ring::new(Vec3::new(spread * s.tail_w * 0.3, -0.004, len * 0.5), s.tail_w * 0.095, 0.009),
            Ring::new(Vec3::new(spread * s.tail_w * 0.42, -0.008, len * 0.94), s.tail_w * 0.075, 0.006),
            Ring::new(Vec3::new(spread * s.tail_w * 0.42, -0.009, len), s.tail_w * 0.025, 0.002),
        ];
        b.loft(tail_pivot, &with_cuts(&fan, &[0.78]), 8, Vec3::Y, &|t, _| tint(if t > 0.78 { s.tail_tip } else { s.tail }, 1.0 - spread.abs() * 0.07));
    }

    let mut limbs = Vec::new();
    for (k, sx) in [-1.0_f32, 1.0].into_iter().enumerate() {
        let pivot = b.pivot(body, Vec3::new(0.05 * sx, s.leg_len + 0.02, bz + 0.02));
        b.part(pivot, Shape::Limb { to: Vec3::new(0.0, -s.leg_len - 0.01, 0.0), r0: 0.012, r1: 0.008 }, s.leg, Vec3::ZERO);
        for yaw in [-0.45f32, 0.0, 0.45] {
            let d = Quat::from_rotation_y(yaw) * Vec3::new(0.0, 0.0, -0.05);
            b.part(pivot, Shape::Limb { to: d, r0: 0.007, r1: 0.004 }, s.leg, Vec3::new(0.0, -s.leg_len - 0.008, 0.0));
        }
        b.part(pivot, Shape::Limb { to: Vec3::new(0.0, 0.0, 0.03), r0: 0.006, r1: 0.004 }, s.leg, Vec3::new(0.0, -s.leg_len - 0.008, 0.0));
        limbs.push((pivot, k as f32 * PI, 0.55));
    }
    Rig { body, limbs, tail: Some((tail_pivot, Quat::from_rotation_x(0.1), 0.1)), head: Some(head), wings, bird: true, joints: Vec::new(), skeleton: None }
}

fn with_cuts(rings: &[Ring], cuts: &[f32]) -> Vec<Ring> {
    let mut along = vec![0.0f32];
    for w in rings.windows(2) {
        along.push(along.last().copied().unwrap_or(0.0) + w[0].c.distance(w[1].c));
    }
    let total = along.last().copied().unwrap_or(0.0).max(1e-6);
    let mut out: Vec<(f32, Ring)> = rings.iter().enumerate().map(|(i, r)| (along[i] / total, *r)).collect();
    for &cut in cuts {
        for f in [cut - 0.004, cut + 0.004] {
            if f <= 0.0 || f >= 1.0 {
                continue;
            }
            let i = out.iter().rposition(|(g, _)| *g <= f).unwrap_or(0).min(out.len() - 2);
            let ((g0, a), (g1, b)) = (out[i], out[i + 1]);
            let k = ((f - g0) / (g1 - g0).max(1e-6)).clamp(0.0, 1.0);
            let r = Ring { c: a.c.lerp(b.c, k), rx: a.rx + (b.rx - a.rx) * k, ry: a.ry + (b.ry - a.ry) * k, n: a.n + (b.n - a.n) * k };
            out.insert(i + 1, (f, r));
        }
    }
    out.into_iter().map(|(_, r)| r).collect()
}

fn build_person(b: &mut Builder, root: Entity, s: &Person) -> Rig {
    let h = s.height;
    let k = h / 1.75;
    let body = b.pivot(root, Vec3::ZERO);
    let (leg_h, torso_h) = (h * 0.47, h * 0.3);
    let w = 0.36 * s.build * k;
    let hip = leg_h;
    let shoulder = hip + torso_h;
    let head_r = 0.105 * s.head * k;
    let limb = 0.085 * k;
    let top = s.jacket.unwrap_or(s.top);
    let lean = s.stoop * 0.12;
    let skin = s.skin;

    let bel = s.belly.max(0.0);
    let ys = [hip - 0.07 * k, hip + 0.04 * k, hip + torso_h * 0.36, hip + torso_h * 0.7, shoulder - 0.03 * k, shoulder + 0.03 * k, shoulder + h * 0.05];
    let rings = [
        Ring::new(Vec3::new(0.0, ys[0], 0.0), w * 0.3, w * 0.2),
        Ring::new(Vec3::new(0.0, ys[1], 0.0), w * 0.41, w * 0.26),
        Ring::new(Vec3::new(0.0, ys[2], lean * 0.1 - bel * w * 0.06), w * 0.36, w * 0.22 + bel * w * 0.12),
        Ring::new(Vec3::new(0.0, ys[3], lean * 0.22 - bel * w * 0.03), w * 0.42, w * 0.25 + bel * w * 0.05),
        Ring::boxy(Vec3::new(0.0, ys[4], lean * 0.3), w * 0.41, w * 0.2, 2.3),
        Ring::new(Vec3::new(0.0, ys[5], lean * 0.45), w * 0.15, w * 0.15),
        Ring::new(Vec3::new(0.0, ys[6], lean * 0.6), w * 0.12, w * 0.13),
    ];
    let span = ys[6] - ys[0];
    let waistband = (hip + torso_h * 0.1 - ys[0]) / span;
    let collar = (ys[4] + 0.015 * k - ys[0]) / span;
    let open = s.jacket.is_some();
    let rings = with_cuts(&rings, &[waistband, collar]);
    b.loft(body, &rings, 18, Vec3::NEG_Z, &|t, a| {
        let front = a.sin();
        if t > collar {
            skin
        } else if t < waistband {
            s.bottom
        } else if open && front > 0.82 {
            s.top
        } else if !s.sleeves && !open && t > collar - 0.06 && front > 0.75 {
            skin
        } else {
            tint(top, 0.96 + 0.04 * (a * 3.0).sin())
        }
    });
    if s.bottoms == Bottoms::Skirt {
        let skirt = [
            Ring::new(Vec3::new(0.0, hip + 0.04 * k, 0.0), w * 0.42, w * 0.27),
            Ring::new(Vec3::new(0.0, hip - leg_h * 0.2, 0.0), w * 0.48, w * 0.33),
            Ring::new(Vec3::new(0.0, hip - leg_h * 0.42, 0.0), w * 0.56, w * 0.4),
            Ring::new(Vec3::new(0.0, hip - leg_h * 0.43, 0.0), w * 0.02, w * 0.02),
        ];
        b.loft(body, &skirt, 16, Vec3::NEG_Z, &|_, _| s.bottom);
    }

    let head = b.pivot(body, Vec3::new(0.0, shoulder + h * 0.02 + head_r, lean));
    let hr = head_r;
    let skull = [
        Ring::new(Vec3::new(0.0, -hr * 1.02, -hr * 0.22), hr * 0.22, hr * 0.2),
        Ring::new(Vec3::new(0.0, -hr * 0.82, -hr * 0.12), hr * 0.52, hr * 0.58),
        Ring::new(Vec3::new(0.0, -hr * 0.35, 0.0), hr * 0.8, hr * 0.9),
        Ring::new(Vec3::new(0.0, hr * 0.25, hr * 0.04), hr * 0.88, hr * 0.98),
        Ring::new(Vec3::new(0.0, hr * 0.78, hr * 0.06), hr * 0.66, hr * 0.76),
        Ring::new(Vec3::new(0.0, hr * 1.06, hr * 0.06), hr * 0.12, hr * 0.12),
    ];
    b.loft(head, &skull, 16, Vec3::NEG_Z, &|_, _| skin);
    let face_z = |y: f32| -(hr * 0.9) * (1.0 - (y / hr).powi(2)).max(0.0).sqrt();
    for sx in [-1.0f32, 1.0] {
        let (ex, ey) = (hr * 0.31 * sx, hr * 0.12);
        b.part(head, Shape::Blob(Vec3::new(hr * 0.075, hr * 0.06, hr * 0.04)), (34, 28, 26), Vec3::new(ex, ey, face_z(ey) * 0.96));
        b.part_rot(head, Shape::Blob(Vec3::new(hr * 0.15, hr * 0.03, hr * 0.03)), s.hair, Vec3::new(ex, hr * 0.3, face_z(hr * 0.3) * 0.98), Quat::from_rotation_z(-0.1 * sx));
        b.part(head, Shape::Blob(Vec3::new(hr * 0.1, hr * 0.17, hr * 0.12)), skin, Vec3::new(hr * 0.86 * sx, -hr * 0.02, hr * 0.05));
        if s.glasses {
            b.part(head, Shape::Cube(Vec3::new(hr * 0.3, hr * 0.2, 0.006)), (36, 36, 40), Vec3::new(ex, ey, face_z(ey) * 1.04));
        }
    }
    b.part(head, Shape::Blob(Vec3::new(hr * 0.1, hr * 0.17, hr * 0.12)), tint(skin, 0.97), Vec3::new(0.0, -hr * 0.08, face_z(-hr * 0.08) * 1.02));
    b.part(head, Shape::Blob(Vec3::new(hr * 0.2, hr * 0.035, hr * 0.03)), mixc(tint(skin, 0.72), (150, 70, 70), 0.35), Vec3::new(0.0, -hr * 0.46, face_z(-hr * 0.46) * 0.97));
    if let Some(bc) = s.beard {
        b.part(head, Shape::Blob(Vec3::new(hr * 0.7, hr * 0.46, hr * 0.56)), bc, Vec3::new(0.0, -hr * 0.6, -hr * 0.36));
    }
    match s.hair_style {
        Hair::Short => b.part(head, Shape::Blob(Vec3::new(hr * 0.93, hr * 0.62, hr * 1.0)), s.hair, Vec3::new(0.0, hr * 0.48, hr * 0.1)),
        Hair::Crop => b.part(head, Shape::Blob(Vec3::new(hr * 0.9, hr * 0.52, hr * 0.96)), s.hair, Vec3::new(0.0, hr * 0.54, hr * 0.08)),
        Hair::Bald => b.part(head, Shape::Blob(Vec3::new(hr * 0.92, hr * 0.32, hr * 0.8)), s.hair, Vec3::new(0.0, -hr * 0.02, hr * 0.34)),
        Hair::Long => {
            b.part(head, Shape::Blob(Vec3::new(hr * 0.97, hr * 0.74, hr * 1.04)), s.hair, Vec3::new(0.0, hr * 0.42, hr * 0.12));
            let fall = [
                Ring::new(Vec3::new(0.0, hr * 0.5, hr * 0.35), hr * 0.92, hr * 0.5),
                Ring::new(Vec3::new(0.0, -hr * 0.4, hr * 0.5), hr * 0.95, hr * 0.42),
                Ring::new(Vec3::new(0.0, -hr * 1.5, hr * 0.55), hr * 0.8, hr * 0.3),
                Ring::new(Vec3::new(0.0, -hr * 1.6, hr * 0.55), hr * 0.05, hr * 0.05),
            ];
            b.loft(head, &fall, 14, Vec3::NEG_Z, &|_, _| s.hair);
        }
        Hair::Ponytail => {
            b.part(head, Shape::Blob(Vec3::new(hr * 0.95, hr * 0.66, hr * 1.0)), s.hair, Vec3::new(0.0, hr * 0.45, hr * 0.1));
            let tail = [
                Ring::new(Vec3::new(0.0, hr * 0.3, hr * 0.9), hr * 0.2, hr * 0.2),
                Ring::new(Vec3::new(0.0, -hr * 0.4, hr * 1.1), hr * 0.18, hr * 0.16),
                Ring::new(Vec3::new(0.0, -hr * 1.1, hr * 1.05), hr * 0.05, hr * 0.05),
            ];
            b.loft(head, &tail, 10, Vec3::NEG_Z, &|_, _| s.hair);
        }
        Hair::Bun => {
            b.part(head, Shape::Blob(Vec3::new(hr * 0.95, hr * 0.64, hr * 1.0)), s.hair, Vec3::new(0.0, hr * 0.46, hr * 0.1));
            b.part(head, Shape::Blob(Vec3::splat(hr * 0.32)), s.hair, Vec3::new(0.0, hr * 0.78, hr * 0.72));
        }
        Hair::Curly => {
            b.part(head, Shape::Blob(Vec3::new(hr * 0.98, hr * 0.7, hr * 1.04)), s.hair, Vec3::new(0.0, hr * 0.44, hr * 0.1));
            for (dx, dy, dz) in [(0.0, 0.78, 0.0), (-0.5, 0.6, 0.15), (0.5, 0.6, 0.15), (-0.35, 0.7, -0.35), (0.35, 0.7, -0.35), (0.0, 0.5, 0.6), (-0.6, 0.3, 0.45), (0.6, 0.3, 0.45)] {
                b.part(head, Shape::Blob(Vec3::splat(hr * 0.3)), s.hair, Vec3::new(hr * dx, hr * dy, hr * dz));
            }
        }
        Hair::Cap => {
            b.part(head, Shape::Blob(Vec3::new(hr * 0.98, hr * 0.58, hr * 1.04)), s.top, Vec3::new(0.0, hr * 0.52, 0.0));
            b.part(head, Shape::Blob(Vec3::new(hr * 0.62, hr * 0.06, hr * 0.5)), s.top, Vec3::new(0.0, hr * 0.32, -hr * 1.05));
            b.part(head, Shape::Blob(Vec3::new(hr * 0.92, hr * 0.48, hr * 0.42)), s.hair, Vec3::new(0.0, -hr * 0.05, hr * 0.62));
        }
    }

    let mut limbs = Vec::new();
    let bare_legs = matches!(s.bottoms, Bottoms::Shorts | Bottoms::Skirt);
    for (kk, sx) in [-1.0_f32, 1.0].into_iter().enumerate() {
        let leg = b.pivot(body, Vec3::new(w * 0.22 * sx, hip, 0.0));
        let lr = [
            Ring::new(Vec3::new(0.0, 0.06 * k, 0.0), limb * 0.8, limb * 0.85),
            Ring::new(Vec3::new(0.0, -leg_h * 0.2, 0.0), limb * 0.7, limb * 0.78),
            Ring::new(Vec3::new(0.0, -leg_h * 0.5, -limb * 0.04), limb * 0.48, limb * 0.52),
            Ring::new(Vec3::new(0.0, -leg_h * 0.66, limb * 0.06), limb * 0.52, limb * 0.6),
            Ring::new(Vec3::new(0.0, -leg_h * 0.9, 0.0), limb * 0.3, limb * 0.32),
        ];
        let shorts_end = 0.36;
        let lr = with_cuts(&lr, &[shorts_end]);
        b.loft(leg, &lr, 12, Vec3::NEG_Z, &|t, _| match s.bottoms {
            Bottoms::Trousers => s.bottom,
            Bottoms::Shorts => if t < shorts_end { s.bottom } else { skin },
            Bottoms::Skirt => skin,
        });
        let _ = bare_legs;
        b.part(leg, Shape::Blob(Vec3::new(limb * 0.5, leg_h * 0.045, limb * 1.15)), s.shoes, Vec3::new(0.0, -leg_h * 0.95, -limb * 0.45));
        b.part(leg, Shape::Blob(Vec3::new(limb * 0.52, leg_h * 0.015, limb * 1.18)), tint(s.shoes, 0.6), Vec3::new(0.0, -leg_h * 0.985, -limb * 0.45));
        limbs.push((leg, kk as f32 * PI, 0.65));

        let arm = b.pivot(body, Vec3::new((w * 0.42 + limb * 0.3) * sx, shoulder - 0.04, lean * 0.3));
        let arm_r = limb * (0.42 + 0.1 * (s.build - 1.0).max(0.0));
        let sleeved = s.sleeves || s.jacket.is_some();
        let ar = [
            Ring::new(Vec3::new(0.0, 0.04 * k, 0.0), arm_r * 1.25, arm_r * 1.15),
            Ring::new(Vec3::new(0.0, -torso_h * 0.25, 0.0), arm_r * 1.0, arm_r * 1.0),
            Ring::new(Vec3::new(0.0, -torso_h * 0.56, 0.0), arm_r * 0.78, arm_r * 0.78),
            Ring::new(Vec3::new(0.0, -torso_h * 0.8, -0.01), arm_r * 0.72, arm_r * 0.7),
            Ring::new(Vec3::new(0.0, -torso_h * 1.02, -0.02), arm_r * 0.55, arm_r * 0.5),
        ];
        let sleeve_end = if sleeved { 1.0 } else { 0.22 };
        let ar = with_cuts(&ar, &[sleeve_end]);
        b.loft(arm, &ar, 10, Vec3::NEG_Z, &|t, _| if t <= sleeve_end { top } else { skin });
        b.part(arm, Shape::Blob(Vec3::new(arm_r * 0.62, limb * 0.55, arm_r * 0.45)), skin, Vec3::new(0.0, -torso_h * 1.02 - limb * 0.4, -0.02));
        limbs.push((arm, (kk as f32 + 1.0) * PI, 0.55));
    }
    Rig { body, limbs, tail: None, head: Some(head), wings: Vec::new(), bird: false, joints: Vec::new(), skeleton: None }
}

pub fn species_db() -> &'static SpeciesDb {
    static DB: OnceLock<SpeciesDb> = OnceLock::new();
    DB.get_or_init(|| {
        SpeciesDb::load(include_str!("../../../assets/data/species.ron")).expect("assets/data/species.ron is valid")
    })
}

pub fn species_length_m(id: &str) -> f32 {
    species_db().species.iter().find(|s| s.id == id).map_or(0.5, |s| s.length_cm / 100.0)
}

pub fn spawn_model(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    kind: ModelKind,
    size_m: f32,
    at: Transform,
    name: &str,
) -> Option<Entity> {
    let spec = spec_for(kind)?;
    let scale = if matches!(spec, Spec::Person(_)) { 1.0 } else { size_m };
    let root = commands
        .spawn((Name::new(name.to_string()), at.with_scale(Vec3::splat(scale)), Visibility::default(), Locomotion::default()))
        .id();
    let coat = if matches!(spec, Spec::Quad(_)) { 0.88 } else { 1.0 };
    let mut b = Builder { cmd: commands, meshes, mats, parts: Vec::new(), eyes: Vec::new(), skins: Vec::new(), coat };
    let rig = match &spec {
        Spec::Quad(q) => build_quad(&mut b, root, q),
        Spec::Bird(s) => build_bird(&mut b, root, s),
        Spec::Person(p) => build_person(&mut b, root, p),
    };
    b.finish();
    commands.entity(root).insert(rig);
    Some(root)
}

fn apply_gait(rig: &Rig, scale: f32, pose: &Pose, t: f32, parts: &mut Query<&mut Transform>) {
    let (bp, br) = pose.body_in_root();
    if let Ok(mut tr) = parts.get_mut(rig.body) {
        tr.translation = bp / scale;
        tr.rotation = br;
    }
    for (joints, leg) in rig.joints.iter().zip(pose.legs.iter()) {
        for (e, q) in joints.iter().zip([leg.hip, leg.knee, leg.ankle]) {
            if let Ok(mut tr) = parts.get_mut(*e) {
                tr.rotation = q;
            }
        }
    }
    if let Some(e) = rig.head {
        if let Ok(mut tr) = parts.get_mut(e) {
            tr.rotation = Quat::from_rotation_x(pose.head_pitch);
        }
    }
    if let Some((e, base, sway)) = rig.tail {
        if let Ok(mut tr) = parts.get_mut(e) {
            let idle = (t * 2.0 + e.index_u32() as f32).sin() * sway * 0.6;
            tr.rotation = Quat::from_rotation_y(idle + pose.tail_yaw) * base * Quat::from_rotation_x(pose.tail_lift);
        }
    }
}

impl Rig {

    pub fn skeleton(&self) -> Option<Skeleton> {
        self.skeleton
    }
}

pub fn animate_creatures(
    time: Res<Time>,
    creatures: Query<(&Rig, &Locomotion, Option<&Gait>)>,
    mut parts: Query<&mut Transform>,
) {
    let t = time.elapsed_secs();
    for (rig, a, gait) in &creatures {
        if let Some((g, pose)) = gait.and_then(|g| g.pose.as_ref().map(|p| (g, p))) {
            if rig.joints.len() == 4 {
                apply_gait(rig, g.scale, pose, t, &mut parts);
                continue;
            }
        }
        let pace = a.pace.min(1.3);
        if let Some(sk) = rig.skeleton {
            for (i, (g, joints)) in sk.legs.iter().zip(&rig.joints).enumerate() {
                let phase = a.phase + if i == 0 || i == 3 { 0.0 } else { PI };
                let stride = phase.sin() * g.l1 * 0.65 * pace;
                let lift = phase.cos().max(0.0) * g.l1 * 0.3 * pace;
                let target = g.hip + Vec3::new(0.0, -0.91 * (g.l1 + g.l2) + lift, stride);
                let (hip, knee) = crate::engine::gait::solve_leg(g, target);
                for (e, rotation) in joints.iter().zip([hip, knee, (hip * knee).inverse()]) {
                    if let Ok(mut tr) = parts.get_mut(*e) {
                        tr.rotation = rotation;
                    }
                }
            }
        } else {
            for &(e, off, amp) in &rig.limbs {
                if let Ok(mut tr) = parts.get_mut(e) {
                    let swing = if rig.bird && a.flying { -0.5 } else { (a.phase + off).sin() * amp * pace };
                    tr.rotation = Quat::from_rotation_x(swing);
                }
            }
        }
        for &(e, side) in &rig.wings {
            if let Ok(mut tr) = parts.get_mut(e) {
                let flap = if a.flying { (t * 22.0).sin() * 0.9 } else { 0.0 };
                tr.rotation = Quat::from_rotation_z(side * (0.08 + flap)) * Quat::from_rotation_y(0.0);
            }
        }
        if let Some((e, base, sway)) = rig.tail {
            if let Ok(mut tr) = parts.get_mut(e) {
                let lift = 0.15 * pace.min(1.0) - 0.25 * a.sneak;
                tr.rotation = Quat::from_rotation_y((t * 2.0 + e.index_u32() as f32).sin() * sway * (1.0 - 0.5 * pace.min(1.0)))
                    * base
                    * Quat::from_rotation_x(lift);
            }
        }
        if let Some(e) = rig.head {
            if let Ok(mut tr) = parts.get_mut(e) {
                if rig.bird {
                    let bob = (a.phase * 2.0).sin() * 0.12 * pace;
                    let peck = ((t * 1.3 + e.index_u32() as f32).sin() - 0.8).max(0.0) * 3.0;
                    tr.rotation = Quat::from_rotation_x(bob + peck);
                } else {
                    tr.rotation = Quat::from_rotation_x((t * 0.9).sin() * 0.04 - 0.1 * a.sneak);
                }
            }
        }
        if let Ok(mut tr) = parts.get_mut(rig.body) {
            let bob = (a.phase * 2.0).sin().abs() * 0.03 * pace;
            let rest = rig.skeleton.map_or(0.0, |sk| 0.91 * (sk.legs[0].l1 + sk.legs[0].l2) + sk.legs[0].l3 - sk.hip_h());
            tr.translation.y = rest + bob - 0.08 * a.sneak;
        }
    }
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq)]
pub struct PersonPose {
    pub sitting: bool,
    pub head_yaw: f32,
    pub arms_up: bool,
}

pub fn apply_person_pose(people: Query<(&Rig, &PersonPose)>, mut parts: Query<&mut Transform>) {
    for (rig, pose) in &people {
        if let Some(h) = rig.head {
            if let Ok(mut tr) = parts.get_mut(h) {
                tr.rotation = Quat::from_rotation_y(pose.head_yaw);
            }
        }
        for (i, &(e, _, _)) in rig.limbs.iter().enumerate() {
            let leg = i % 2 == 0;
            if let Ok(mut tr) = parts.get_mut(e) {
                if pose.sitting && leg {
                    tr.rotation = Quat::from_rotation_x(FRAC_PI_2);
                } else if pose.arms_up && !leg {
                    tr.rotation = Quat::from_rotation_x(PI * 0.8) * Quat::from_rotation_z(if i == 1 { -0.3 } else { 0.3 });
                } else if pose.sitting {
                    tr.rotation = Quat::from_rotation_x(0.5);
                }
            }
        }
        if pose.sitting {
            if let Ok(mut tr) = parts.get_mut(rig.body) {
                tr.translation.y = -0.38;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animal_meshes_are_finite_and_rigged_across_body_conditions() {
        let mut world = World::new();
        let mut meshes = Assets::<Mesh>::default();
        let mut mats = Assets::<StandardMaterial>::default();
        let mut queue = bevy::ecs::world::CommandQueue::default();
        let mut commands = Commands::new(&mut queue, &world);
        let mut kinds: Vec<_> = Pet::ALL.into_iter().map(ModelKind::Pet).collect();
        for species in &species_db().species {
            kinds.push(ModelKind::Species(&species.id));
            for (bcs, youth) in [(1, 0.0), (5, 1.0), (9, 0.0)] {
                kinds.push(ModelKind::Built(&species.id, Build::of(bcs, youth)));
            }
        }
        let roots: Vec<_> = kinds.into_iter().map(|kind| spawn_model(&mut commands, &mut meshes, &mut mats, kind, 1.0, Transform::IDENTITY, "animal").unwrap()).collect();
        drop(commands);
        queue.apply(&mut world);
        for root in roots {
            let rig = world.get::<Rig>(root).unwrap();
            assert!(world.get::<Transform>(rig.head.unwrap()).is_some());
            assert_eq!(rig.joints.len(), if rig.bird { 0 } else { 4 });
        }
        for (_, mesh) in meshes.iter() {
            let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
            let normals = mesh.attribute(Mesh::ATTRIBUTE_NORMAL).unwrap().as_float3().unwrap();
            assert!(!positions.is_empty());
            assert_eq!(positions.len(), normals.len());
            assert!(positions.iter().flatten().all(|v| v.is_finite() && v.abs() < 5.0));
            assert!(normals.iter().all(|n| (Vec3::from(*n).length_squared() - 1.0).abs() < 0.01));
            assert!(mesh.indices().unwrap().iter().all(|i| i < positions.len()));
            if let Some(VertexAttributeValues::Float32x4(weights)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT) {
                assert_eq!(weights.len(), positions.len());
                assert!(weights.iter().all(|w| w.iter().all(|v| (0.0..=1.0).contains(v)) && (w.iter().sum::<f32>() - 1.0).abs() < 1e-5));
                assert!(weights.iter().any(|w| w[1] > 0.1 && w[2] > 0.1));
            }
        }
        let global = |mut e: Entity| {
            let mut m = Mat4::IDENTITY;
            loop {
                m = world.get::<Transform>(e).unwrap().to_matrix() * m;
                let Some(parent) = world.get::<ChildOf>(e) else { break };
                e = parent.parent();
            }
            m
        };
        let poses = world.resource::<Assets<SkinnedMeshInverseBindposes>>();
        for entity in world.iter_entities() {
            if let Some(skin) = entity.get::<SkinnedMesh>() {
                for (joint, inverse) in skin.joints.iter().zip(poses.get(&skin.inverse_bindposes).unwrap().iter()) {
                    assert!((global(*joint) * *inverse).abs_diff_eq(global(entity.id()), 1e-5));
                }
            }
        }
    }

    #[test]
    fn distant_animals_keep_the_skinned_limbs() {
        use crate::engine::source::{bake_by_spawning, spawn_in_scratch, ProceduralSource};
        let (world, _) = spawn_in_scratch(&ProceduralSource, "raccoon", species_length_m("raccoon")).unwrap();
        let vertices: usize = world.resource::<Assets<Mesh>>().iter().map(|(_, m)| m.count_vertices()).sum();
        let baked = bake_by_spawning(&ProceduralSource, "raccoon").unwrap();
        assert_eq!(baked.count_vertices(), vertices);
        assert!(baked.attribute(Mesh::ATTRIBUTE_JOINT_INDEX).is_none());
        assert!(baked.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).is_none());
    }
}
