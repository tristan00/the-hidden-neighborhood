//! Procedural low-poly creatures: every species in `assets/data/species.ron`, plus people and
//! pets. Each model is a small hierarchy of smooth parts (ellipsoids for bodies and heads, tapered
//! capsules for legs, arms, muzzles and tails) facing -Z, standing on y = 0, authored at "one unit
//! long" (animals) or in metres (people) and scaled to the real size from the data. What tells
//! species apart is in each one's spec: colours and markings, leg thickness, a hunched back, the
//! muzzle's breadth, the ears and the tail. People are built one by one from their look number,
//! age and height ([`person_model_id`]). `Rig` and `Locomotion` drive the walk cycle, tail sway and
//! wing beat; a quadruped with traits gets the trait-driven gait (`engine::gait`).

use std::sync::OnceLock;
use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;

use crate::engine::gait::{Gait, LegGeom, Pose, Skeleton};

use sim::species::SpeciesDb;

use crate::engine::{MatRole, StyleRole};
use crate::geom::{rgb, Geo};

type Rgb = (u8, u8, u8);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ear {
    Round,
    Point,
    Floppy,
    Tiny,
    Big,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tail {
    Bushy,
    Ringed,
    Rope,
    Stub,
    Curl,
    Raised,
    /// A cat's: up from the rump and hooked forward at the tip.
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
    Bib,
    Eyepatch,
    Saddle,
    /// A white chest and throat (red fox).
    WhiteChest,
    /// A bare pink nose (rats).
    PinkNose,
    /// Dark bands across the back and flanks (tabby cats).
    Tabby,
    /// The head in the accent colour (a Jack Russell's tan head on a white dog).
    AccentHead,
    /// Coloured irises round the pupils (cats).
    CatEyes,
}

/// A four-legged mammal.
#[derive(Clone, Debug, PartialEq)]
struct Quad {
    fur: Rgb,
    belly: Rgb,
    accent: Rgb,
    leg_c: Rgb,
    tail_c: Rgb,
    tail_tip: Rgb,
    /// Torso width, height and length.
    body: (f32, f32, f32),
    leg: f32,
    /// Head width, height, length.
    head: (f32, f32, f32),
    snout: f32,
    ear: Ear,
    ear_size: f32,
    tail: Tail,
    tail_len: f32,
    tail_w: f32,
    marks: &'static [Mark],
    /// Leg thickness multiplier (a badger's stout legs, a cat's fine ones).
    leg_w: f32,
    /// How far the hindquarters rise above the shoulders (a raccoon's hunched walk; 0 for a level back).
    hunch: f32,
    /// Muzzle breadth multiplier (a labrador's broad muzzle, a rat's fine one).
    muzzle: f32,
}

/// A bird, standing on two legs.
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
    /// Torso width, height, length.
    torso: (f32, f32, f32),
    leg_len: f32,
    neck: f32,
    head_r: f32,
    beak_len: f32,
    beak_h: f32,
    /// Ibis-style down-curved bill.
    curved: bool,
    tail_len: f32,
    tail_w: f32,
    crest: Option<(Rgb, f32)>,
    patch: Option<Rgb>,
    bib: Option<Rgb>,
    shoulder: Option<Rgb>,
    bare_head: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hair {
    Short,
    Long,
    Cap,
    /// Close-cropped.
    Crop,
    Bald,
    Ponytail,
    Bun,
    Curly,
}

/// What a person wears below the waist.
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
    /// Height in metres.
    height: f32,
    /// Head size relative to an adult's.
    head: f32,
    /// Torso width multiplier.
    build: f32,
    /// A belly (0 none .. 1 round), an older person's stoop (0 .. 1), a beard, glasses, a jacket over the top, what is
    /// worn below, long sleeves.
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

/// People you can meet in a neighbourhood.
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

/// Pets that live with the humans.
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
    /// A species by its id in `species.ron`.
    Species(&'a str),
    Human(Human),
    /// One particular person: built from their look number, age and height (`person:<look>:<age>:<height cm>`), so
    /// no two neighbours are the same figure.
    Person { look: u32, age: u8, height_cm: u16 },
    Pet(Pet),
    /// A named individual: the species' model with its body proportions changed by [`Build`].
    Built(&'a str, Build),
}

/// How one individual's proportions differ from its species' standard model. A pure function of its traits
/// (see [`Build::of`]); the overall size comes from the length the model is spawned at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Build {
    /// Torso width and height multiplier: grows with body condition (1.0 at the ideal score of 5).
    pub girth: f32,
    /// Leg length multiplier: young animals are leggy.
    pub leg: f32,
    /// Head size multiplier: young animals have big heads.
    pub head: f32,
    /// Torso length multiplier.
    pub torso: f32,
}

impl Build {

    /// `bcs` is the body-condition score 1..=9 (5 ideal); `youth` is 1 for a juvenile, 0 for an adult or old animal.
    pub fn of(bcs: u8, youth: f32) -> Build {
        let cond = bcs.clamp(1, 9) as f32 - 5.0;
        // Fat shows more than thin does: a score of 8 is a round animal, a score of 2 a lean one.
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

/// The species table's leg lengths were stubby: a gait needs legs to bend, so every quadruped's are this much longer.
const LEG_GAIN: f32 = 1.45;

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
        leg: leg * LEG_GAIN,
        // Big head, big ears: cute reads from the face.
        head: (head.0 * 1.22, head.1 * 1.22, head.2 * 1.12),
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
        bare_head: false,
    }
}

fn spec_for_species(id: &str) -> Option<Spec> {
    let q = |s: Quad| Some(Spec::Quad(s));
    let b = |s: Bird| Some(Spec::Bird(s));
    match id {
        "raccoon" => {
            let mut s = quad(
                (124, 120, 112), (204, 196, 182), (34, 28, 36), (234, 230, 226), (34, 28, 36),
                (0.36, 0.34, 0.68), 0.15, (0.28, 0.25, 0.26), 0.1, (Ear::Round, 0.07),
                (Tail::Ringed, 0.5, 0.16), &[Mark::Mask],
            );
            // The hunched walk: hindquarters above the shoulders; dark hands and feet.
            s.hunch = 0.45;
            s.leg_c = (70, 64, 62);
            s.leg_w = 1.1;
            q(s)
        }
        "red_fox" => {
            let mut s = quad(
                (206, 106, 40), (242, 232, 216), (36, 28, 26), (214, 112, 44), (246, 242, 234),
                (0.26, 0.28, 0.7), 0.3, (0.22, 0.2, 0.22), 0.17, (Ear::Point, 0.14),
                (Tail::Bushy, 0.55, 0.18), &[Mark::Socks, Mark::WhiteChest],
            );
            s.leg_c = (206, 106, 40);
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
            q(s)
        }
        "virginia_opossum" => {
            let mut s = quad(
                (156, 152, 144), (226, 222, 212), (44, 40, 44), (214, 164, 164), (214, 164, 164),
                (0.34, 0.3, 0.66), 0.1, (0.2, 0.19, 0.3), 0.2, (Ear::Round, 0.09),
                (Tail::Rope, 0.6, 0.06), &[Mark::WhiteFace],
            );
            // Dark legs under a grizzled coat, a long fine snout, a scruffy hunch.
            s.leg_c = (52, 48, 52);
            s.hunch = 0.3;
            s.muzzle = 0.85;
            q(s)
        }
        "brushtail_possum" => q(quad(
            (154, 144, 130), (228, 216, 194), (60, 50, 46), (34, 30, 30), (22, 20, 20),
            (0.3, 0.3, 0.64), 0.11, (0.2, 0.2, 0.2), 0.09, (Ear::Point, 0.15),
            (Tail::Bushy, 0.7, 0.2), &[Mark::PinkNose],
        )),
        "stone_marten" => {
            // Long and low: a slender body on short legs, a long bushy tail held out behind.
            let mut s = quad(
                (96, 68, 50), (242, 234, 218), (60, 42, 32), (84, 58, 42), (58, 40, 30),
                (0.19, 0.19, 0.82), 0.085, (0.16, 0.16, 0.22), 0.09, (Ear::Round, 0.07),
                (Tail::Bushy, 0.62, 0.13), &[Mark::Bib],
            );
            s.leg_c = (62, 44, 34);
            q(s)
        }
        "grey_squirrel" => q(quad(
            (140, 138, 134), (240, 236, 228), (60, 52, 46), (150, 148, 144), (200, 196, 190),
            (0.22, 0.24, 0.54), 0.1, (0.18, 0.18, 0.18), 0.05, (Ear::Point, 0.07),
            (Tail::Curl, 0.6, 0.3), &[Mark::Eyepatch],
        )),
        "striped_skunk" => q(quad(
            (30, 30, 34), (30, 30, 34), (240, 240, 236), (32, 32, 36), (240, 240, 236),
            (0.3, 0.3, 0.66), 0.1, (0.18, 0.18, 0.22), 0.08, (Ear::Tiny, 0.04),
            (Tail::Curl, 0.7, 0.22), &[Mark::Stripe],
        )),
        "european_hedgehog" => q(quad(
            (112, 88, 68), (192, 164, 134), (84, 64, 50), (112, 88, 68), (112, 88, 68),
            (0.44, 0.36, 0.56), 0.04, (0.17, 0.15, 0.2), 0.14, (Ear::Tiny, 0.04),
            (Tail::Stub, 0.05, 0.05), &[Mark::Spines],
        )),
        "eurasian_badger" => {
            let mut s = quad(
                (134, 134, 138), (36, 36, 40), (30, 30, 34), (128, 128, 132), (200, 200, 204),
                (0.38, 0.3, 0.7), 0.1, (0.2, 0.18, 0.3), 0.1, (Ear::Tiny, 0.05),
                (Tail::Stub, 0.12, 0.1), &[Mark::FaceStripes],
            );
            s.leg_c = (36, 36, 40);
            s.leg_w = 1.5;
            q(s)
        }
        "common_ringtail_possum" => q(quad(
            (126, 102, 86), (228, 218, 204), (240, 236, 230), (116, 92, 78), (246, 244, 240),
            (0.22, 0.24, 0.6), 0.08, (0.17, 0.17, 0.2), 0.06, (Ear::Round, 0.08),
            (Tail::Rope, 0.7, 0.07), &[Mark::Eyepatch],
        )),

        "rock_pigeon" => {
            let mut s = bird(
                (130, 134, 144), (150, 154, 164), (118, 122, 134), (112, 116, 128), (70, 68, 74), (206, 112, 124),
                (0.3, 0.3, 0.46), 0.07, ((62, 64, 74), 0.22, 0.2),
            );
            s.wing_tip = (58, 60, 68);
            s.bib = Some((92, 150, 132));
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
            s.patch = Some((220, 50, 44));
            s.leg_len = 0.16;
            b(s)
        }
        "ring_billed_gull" => {
            let mut s = bird(
                (246, 246, 248), (248, 248, 250), (192, 200, 212), (246, 246, 248), (236, 204, 70), (232, 204, 74),
                (0.27, 0.27, 0.48), 0.12, ((240, 240, 244), 0.16, 0.18),
            );
            s.wing_tip = (36, 38, 46);
            s.patch = Some((30, 30, 34));
            s.leg_len = 0.15;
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
            s.bib = Some((246, 246, 248));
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
            s.wing_tip = (248, 248, 250);
            s.shoulder = Some((248, 248, 250));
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
            b(s)
        }
        "house_sparrow" => {
            let mut s = bird(
                (136, 102, 72), (206, 196, 184), (120, 88, 62), (126, 124, 128), (70, 62, 56), (190, 150, 130),
                (0.28, 0.28, 0.46), 0.06, ((112, 84, 62), 0.2, 0.14),
            );
            s.bib = Some((36, 32, 32));
            s.patch = Some((156, 98, 62));
            s.leg_len = 0.1;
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

/// One person's look from their look number, age and height: a pure function, so a person looks the same every time.
/// Skin tones span the real range; hair greys with age; clothes, hair styles, build, glasses and beards vary.
fn person_for(look: u32, age: u8, height_m: f32) -> Person {
    // A small hash stream from the look number.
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
    // Grey from the fifties, white for some of the old.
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

/// The model id of one particular person.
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
            // A deep chest on sturdy legs, a broad head and muzzle, soft hanging ears, a thick otter tail.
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
            // A Jack Russell: white, a tan head and ears, a tan patch on the back, a short upright tail.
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

/// Whether this species id has a model. Every species in the data file must.
pub fn species_has_model(id: &str) -> bool {
    spec_for_species(id).is_some()
}

/// How big the model is in the world, in metres of length (people: height).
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

/// Animation state; the owner of the creature updates it, `animate_creatures` poses the rig.
#[derive(Component, Default)]
pub struct Locomotion {
    /// Walk-cycle phase in radians.
    pub phase: f32,
    /// Smoothed 0..1.3 "how fast am I moving".
    pub pace: f32,
    /// 0..1 how low it is sneaking.
    pub sneak: f32,
    /// Wings beating.
    pub flying: bool,
}

/// Handles to the parts the animation system moves.
#[derive(Component)]
pub struct Rig {
    body: Entity,
    /// (pivot, phase offset, swing amplitude)
    limbs: Vec<(Entity, f32, f32)>,
    tail: Option<(Entity, Quat, f32)>,
    head: Option<Entity>,
    wings: Vec<(Entity, f32)>,
    bird: bool,
    /// Hip, knee and ankle pivots of a quadruped's legs (front-left, front-right, hind-left, hind-right).
    joints: Vec<[Entity; 3]>,
    /// The quadruped's skeleton in unit-length model space.
    skeleton: Option<Skeleton>,
}

#[derive(Clone, Copy)]
enum Shape {
    Cube(Vec3),
    Blob(Vec3),
    /// A tapered tube along -Z from the origin.
    Taper { len: f32, r0: f32, r1: f32 },
    /// A tapered tube pointing up (+Y).
    Spike { len: f32, r0: f32 },
    /// A smooth tapered capsule from the origin (radius `r0`) to `to` (radius `r1`).
    Limb { to: Vec3, r0: f32, r1: f32 },
}

/// Builds a creature. Every part is merged into one vertex-coloured mesh per pivot, so a whole
/// raccoon is about eight draw calls and not thirty (the neighbourhood is full of animals).
struct Builder<'a, 'w, 's> {
    cmd: &'a mut Commands<'w, 's>,
    meshes: &'a mut Assets<Mesh>,
    mats: &'a mut Assets<StandardMaterial>,
    /// Parts gathered per parent pivot, spawned together by `finish`.
    parts: Vec<(Entity, Geo)>,
    eyes: Vec<(Entity, Geo)>,
}

impl Builder<'_, '_, '_> {
    fn shape(s: Shape, col: Rgb) -> Geo {
        let mut g = Geo::default();
        let col = cute(col);
        g.colour(rgb(col.0, col.1, col.2));
        match s {
            Shape::Cube(d) => g.cuboid(Vec3::ZERO, d, 0.0),
            Shape::Blob(r) => g.blob_smooth(Vec3::ZERO, r, 8, 14),
            Shape::Taper { len, r0, r1 } => g.taper(Vec3::ZERO, Vec3::NEG_Z, len, r0, r1, 6),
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
        let g = Self::shape(s, col);
        Self::gather(&mut self.parts, parent, &g, &Transform::from_translation(at).with_rotation(rot));
    }

    fn part(&mut self, parent: Entity, s: Shape, col: Rgb, at: Vec3) {
        self.part_rot(parent, s, col, at, Quat::IDENTITY);
    }

    /// A big dark bead with a white catch-light, merged into the parent's mesh (no extra draw call).
    fn eye(&mut self, parent: Entity, r: f32, at: Vec3) {
        self.part(parent, Shape::Blob(Vec3::splat(r)), (26, 18, 36), at);
        let side = at.x.signum();
        self.part(parent, Shape::Blob(Vec3::splat(r * 0.32)), (255, 255, 255), at + Vec3::new(-side * r * 0.25, r * 0.42, -r * 0.72));
    }

    /// Spawn the merged meshes: one lit mesh (and at most one glowing-eye mesh) per pivot.
    fn finish(&mut self) {
        let body = self.mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.95, ..default() });
        let eye = self.mats.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.96, 0.8),
            emissive: LinearRgba::rgb(2.6, 2.4, 1.6),
            ..default()
        });
        for (list, mat, role) in
            [(std::mem::take(&mut self.parts), body, MatRole::Creature), (std::mem::take(&mut self.eyes), eye, MatRole::Eye)]
        {
            for (parent, geo) in list {
                let e = self
                    .cmd
                    .spawn((Mesh3d(self.meshes.add(geo.into_mesh())), MeshMaterial3d(mat.clone()), StyleRole(role), Transform::default()))
                    .id();
                self.cmd.entity(parent).add_child(e);
            }
        }
    }

    fn pivot(&mut self, parent: Entity, at: Vec3) -> Entity {
        let e = self.cmd.spawn((Transform::from_translation(at), Visibility::default())).id();
        self.cmd.entity(parent).add_child(e);
        e
    }
}

/// The toon style lightens animals (`ANIMAL_TINT`, then the warm sun and highlight tints), which washed the fur out to
/// pale and pushed every grey toward peach. Two corrections, in linear light:
/// - divide out the warm cast the lit side picks up (`LIT_CAST`, measured from the toon screenshots), so a grey renders
///   grey and grey-brown renders grey-brown, not tan or lavender;
/// - lower the value so the fur still reads as its colour after the lightening, and lift chroma only for colours that
///   are already clearly coloured (fox orange), never for near-greys.
/// Whites and inks are left alone.
fn cute(c: Rgb) -> Rgb {
    let (r, g, b) = (c.0 as f32, c.1 as f32, c.2 as f32);
    if r.min(g).min(b) > 225.0 || r.max(g).max(b) < 70.0 {
        return c;
    }
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let sat = (mx - mn) / mx;
    // Chroma gain 1.0 for greys (saturation under 0.25), rising to 1.5 for strong colours (0.5 and over).
    let gain = 1.0 + 0.5 * ((sat - 0.25) / 0.25).clamp(0.0, 1.0);
    let l = 0.3 * r + 0.59 * g + 0.11 * b;
    let value = 0.6 - 0.08 * (1.0 - (gain - 1.0) * 2.0);
    let lin = |v: f32| ((l + (v - l) * gain) * value).clamp(0.0, 255.0) / 255.0;
    let to_lin = |v: f32| v.powf(2.2);
    let to_srgb = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
    let out = [lin(r), lin(g), lin(b)];
    (
        to_srgb(to_lin(out[0]) / LIT_CAST[0]),
        to_srgb(to_lin(out[1]) / LIT_CAST[1]),
        to_srgb(to_lin(out[2]) / LIT_CAST[2]),
    )
}

/// The colour cast (linear, green = 1) the toon style's lighting puts on a creature's lit side: measured from Pip's
/// fur in the R18-17 screenshots (vertex colour against rendered pixel).
const LIT_CAST: [f32; 3] = [1.07, 1.0, 0.9];

/// Pure white fur (fox chest): above `cute`'s white threshold, so it stays white.
const WHITE_FUR: Rgb = (246, 244, 240);

fn dark(c: Rgb) -> Rgb {
    (c.0 / 2, c.1 / 2, c.2 / 2)
}

/// Where each leg sits: (side, end) = (-1 left / +1 right, -1 front / +1 hind), in the order the rig keeps them.
const LEG_SLOTS: [(f32, f32); 4] = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];

/// The legs of a built quadruped in unit-length model space: hip positions and the thigh, shin and foot lengths
/// (together the leg's old length times 1.02, so the sole is where it always was).
fn leg_layout(s: &Quad) -> Skeleton {
    let (bw, _, bl) = s.body;
    let bz = 0.12;
    let mut legs = [LegGeom { hip: Vec3::ZERO, l1: 0.0, l2: 0.0, l3: 0.0, front: true }; 4];
    for (i, (sx, sz)) in LEG_SLOTS.into_iter().enumerate() {
        let z = if sz < 0.0 { bz - bl * 0.26 } else { bz + bl * 0.3 };
        legs[i] = LegGeom {
            hip: Vec3::new(bw * 0.32 * sx, s.leg + 0.02, z),
            l1: s.leg * 0.48,
            l2: s.leg * 0.34,
            l3: s.leg * 0.2,
            front: sz < 0.0,
        };
    }
    Skeleton { legs, body_len: bl }
}

/// The skeleton of the individual's model (species and build), in metres at `size_m` long. `None` for a body plan
/// that is not a quadruped.
pub fn quad_skeleton(species: &str, b: Build, size_m: f32) -> Option<Skeleton> {
    match spec_for(ModelKind::Built(species, b))? {
        Spec::Quad(q) => Some(leg_layout(&q).scaled(size_m)),
        _ => None,
    }
}

fn build_quad(b: &mut Builder, root: Entity, s: &Quad) -> Rig {
    let body = b.pivot(root, Vec3::ZERO);
    let (bw, bh, bl) = s.body;
    let by = s.leg + bh * 0.5;
    let bz = 0.12;
    let spiny = s.marks.contains(&Mark::Spines);
    // Contact shadow: a flat soft-violet pool under the feet, on the root so it stays on the ground whatever the body does.
    b.part(root, Shape::Blob(Vec3::new(bw * 0.62 + 0.04, 0.005, bl * 0.5 + s.head.2 * 0.3)), (6, 3, 12), Vec3::new(0.0, 0.008, bz - 0.04));
    b.part(body, Shape::Blob(Vec3::new(bw * 0.5, bh * 0.5, bl * 0.5)), s.fur, Vec3::new(0.0, by, bz));
    b.part(body, Shape::Blob(Vec3::new(bw * 0.4, bh * 0.32, bl * 0.4)), s.belly, Vec3::new(0.0, by - bh * 0.22, bz));
    if s.hunch > 0.0 {
        // Hindquarters higher than the shoulders: the back slopes down to the head.
        b.part(body, Shape::Blob(Vec3::new(bw * 0.47, bh * 0.46, bl * 0.3)), s.fur, Vec3::new(0.0, by + bh * 0.3 * s.hunch, bz + bl * 0.2));
    }
    if s.marks.contains(&Mark::Tabby) {
        // Bands round the back and flanks, each the body's cross-section where it sits, a little proud of it.
        for k in 0..6 {
            let dz = bl * (-0.32 + 0.13 * k as f32);
            let f = (1.0 - (dz / (bl * 0.5)).powi(2)).max(0.05).sqrt();
            b.part(body, Shape::Blob(Vec3::new(bw * 0.5 * f + 0.006, bh * 0.5 * f + 0.006, bl * 0.028)), s.accent, Vec3::new(0.0, by + bh * 0.04, bz + dz));
        }
    }

    // Head (a pivot so birds-style nods and sniffing are possible).
    let (hw, hh, hl) = s.head;
    let hz = bz - bl * 0.5 - hl * 0.3;
    let hy = s.leg + bh * 0.62;
    let head = b.pivot(body, Vec3::new(0.0, hy, hz));
    let face_white = s.marks.contains(&Mark::WhiteFace) || s.marks.contains(&Mark::FaceStripes);
    let head_c = if face_white {
        (238, 236, 230)
    } else if spiny {
        s.belly
    } else if s.marks.contains(&Mark::AccentHead) {
        s.accent
    } else {
        s.fur
    };
    b.part(head, Shape::Blob(Vec3::new(hw * 0.5, hh * 0.5, hl * 0.5)), head_c, Vec3::ZERO);
    let pink_nose = s.marks.contains(&Mark::WhiteFace) || s.marks.contains(&Mark::PinkNose);
    let nose_c = if pink_nose { (236, 140, 150) } else { dark(s.accent) };
    if s.snout > 0.0 {
        let snout_c = if s.marks.contains(&Mark::Mask) { s.belly } else { head_c };
        // A smooth muzzle, tapering to the nose and dipping a little.
        let r0 = hw * 0.3 * s.muzzle.min(1.3);
        // A broad muzzle stays broad to the nose (a dog's), a fine one comes to a point (a rat's).
        let r1 = (hw * 0.11 * s.muzzle * s.muzzle).min(r0 * 0.85);
        b.part(head, Shape::Limb { to: Vec3::new(0.0, -s.snout * 0.14, -s.snout), r0, r1 }, snout_c, Vec3::new(0.0, -hh * 0.08, -hl * 0.38));
    }
    b.part(head, Shape::Blob(Vec3::splat((0.022 + hw * 0.06) * s.muzzle.sqrt())), nose_c, Vec3::new(0.0, -hh * 0.08 - s.snout * 0.12, -hl * 0.4 - s.snout));
    for sx in [-1.0, 1.0] {
        let (r, at) = (0.026 + hw * 0.07, Vec3::new(hw * 0.34 * sx, hh * 0.1, -hl * 0.36));
        if s.marks.contains(&Mark::CatEyes) {
            // A gold-green iris round a smaller pupil: a black cat's eyes are what you see of it.
            b.part(head, Shape::Blob(Vec3::new(r * 1.25, r * 1.15, r * 0.7)), (196, 190, 60), at + Vec3::new(0.0, 0.0, r * 0.15));
            b.eye(head, r * 0.72, at + Vec3::new(0.0, 0.0, -r * 0.35));
        } else {
            b.eye(head, r, at);
        }
    }
    // Ears.
    let ear_y = hh * 0.42;
    for sx in [-1.0_f32, 1.0] {
        let at = Vec3::new(hw * 0.3 * sx, ear_y, hl * 0.05);
        let e = s.ear_size;
        match s.ear {
            Ear::Point => {
                b.part_rot(head, Shape::Spike { len: e, r0: e * 0.4 }, s.fur, at, Quat::from_rotation_z(-0.18 * sx));
                if s.marks.contains(&Mark::Socks) {
                    b.part_rot(head, Shape::Spike { len: e * 0.55, r0: e * 0.3 }, s.accent, at + Vec3::Y * e * 0.45, Quat::from_rotation_z(-0.18 * sx));
                }
            }
            Ear::Round => {
                // The opossum's ears are bare and dark all over; others are fur with a dark inner.
                let outer = if s.marks.contains(&Mark::WhiteFace) { s.accent } else { s.fur };
                b.part(head, Shape::Blob(Vec3::new(e * 0.5, e * 0.55, e * 0.2)), outer, at + Vec3::Y * e * 0.2);
                b.part(head, Shape::Blob(Vec3::new(e * 0.3, e * 0.35, e * 0.1)), s.accent, at + Vec3::new(0.0, e * 0.2, -e * 0.12));
            }
            Ear::Big => {
                b.part_rot(head, Shape::Blob(Vec3::new(e * 0.5, e * 0.6, e * 0.12)), s.fur, at + Vec3::new(0.02 * sx, e * 0.3, 0.0), Quat::from_rotation_z(-0.4 * sx));
                b.part_rot(head, Shape::Blob(Vec3::new(e * 0.3, e * 0.4, e * 0.1)), s.accent, at + Vec3::new(0.02 * sx, e * 0.3, -0.01), Quat::from_rotation_z(-0.4 * sx));
            }
            Ear::Floppy => {
                // A soft ear hanging down the side of the head from the crown.
                b.part_rot(
                    head,
                    Shape::Blob(Vec3::new(0.018 + e * 0.12, e * 0.56, e * 0.36)),
                    s.accent,
                    Vec3::new(hw * 0.47 * sx, hh * 0.08, hl * 0.2),
                    Quat::from_rotation_z(0.18 * sx),
                );
            }
            Ear::Tiny => {
                let c = if s.marks.contains(&Mark::FaceStripes) { (236, 236, 232) } else { s.fur };
                b.part(head, Shape::Blob(Vec3::new(e * 0.5, e * 0.5, e * 0.35)), c, at + Vec3::Y * e * 0.1);
            }
        }
    }
    // Face markings.
    for m in s.marks {
        match m {
            Mark::Mask => {
                // A bandit mask: a dark patch round each eye joined across the nose bridge, with a pale brow above.
                for sx in [-1.0, 1.0] {
                    b.part(head, Shape::Blob(Vec3::new(hw * 0.27, hh * 0.3, hl * 0.2)), s.accent, Vec3::new(hw * 0.3 * sx, hh * 0.08, -hl * 0.33));
                }
                b.part(head, Shape::Blob(Vec3::new(hw * 0.3, hh * 0.14, hl * 0.16)), s.accent, Vec3::new(0.0, hh * 0.08, -hl * 0.39));
                b.part(head, Shape::Blob(Vec3::new(hw * 0.12, hh * 0.2, hl * 0.1)), (240, 238, 232), Vec3::new(0.0, hh * 0.34, -hl * 0.4));
            }
            Mark::FaceStripes => {
                // A black stripe from each ear down over the eye to the snout, the white blaze between.
                for sx in [-1.0, 1.0] {
                    b.part_rot(
                        head,
                        Shape::Blob(Vec3::new(hw * 0.15, hh * 0.24, hl * 0.5)),
                        s.accent,
                        Vec3::new(hw * 0.27 * sx, hh * 0.16, -hl * 0.12),
                        Quat::from_rotation_x(-0.25),
                    );
                }
            }
            Mark::Eyepatch => {
                for sx in [-1.0, 1.0] {
                    b.part(head, Shape::Blob(Vec3::splat(0.03 + hw * 0.18)), (244, 240, 232), Vec3::new(hw * 0.3 * sx, hh * 0.1, -hl * 0.32));
                }
            }
            Mark::Stripe => {
                b.part(head, Shape::Cube(Vec3::new(hw * 0.14, 0.01, hl * 0.8)), s.tail_tip, Vec3::new(0.0, hh * 0.5, -hl * 0.1));
            }
            _ => {}
        }
    }
    let chest = s.marks.contains(&Mark::WhiteChest);
    let chin_c = if chest { WHITE_FUR } else { s.belly };
    b.part(head, Shape::Blob(Vec3::new(hw * 0.4, hh * 0.25, hl * 0.3)), chin_c, Vec3::new(0.0, -hh * 0.3, -hl * 0.12));
    if chest {
        // A white bib from the throat down the front of the chest, between the front legs: what the front view sees.
        // It hangs below the head (which hides the upper chest from the front), down to between the front legs.
        b.part(body, Shape::Blob(Vec3::new(bw * 0.36, bh * 0.42, bl * 0.12)), WHITE_FUR, Vec3::new(0.0, s.leg + bh * 0.2, bz - bl * 0.45));
        b.part(body, Shape::Blob(Vec3::new(hw * 0.34, hh * 0.4, hl * 0.3)), WHITE_FUR, Vec3::new(0.0, hy - hh * 0.5, hz + hl * 0.15));
    }
    if s.marks.contains(&Mark::Bib) {
        b.part(body, Shape::Cube(Vec3::new(bw * 0.7, bh * 0.22, 0.14)), s.belly, Vec3::new(0.0, s.leg + bh * 0.42, hz + 0.1));
    }

    // Back markings.
    let top = s.leg + bh * 0.98;
    for m in s.marks {
        match m {
            Mark::Stripe => {
                for sx in [-1.0, 1.0] {
                    b.part(body, Shape::Cube(Vec3::new(bw * 0.15, 0.02, bl * 0.9)), s.tail_tip, Vec3::new(bw * 0.15 * sx, top - 0.01, bz));
                }
            }
            Mark::Saddle => {
                b.part(body, Shape::Cube(Vec3::new(bw * 0.7, 0.02, bl * 0.5)), s.accent, Vec3::new(0.0, top - 0.01, bz + 0.04));
            }
            Mark::Spines => {
                for (row, z) in [-0.08_f32, 0.08, 0.24, 0.38].into_iter().enumerate() {
                    for k in -2..=2_i32 {
                        let x = k as f32 * bw * 0.16;
                        let y = by + (bh * 0.5) * (1.0 - (x / (bw * 0.5)).powi(2)).max(0.2).sqrt() * (1.0 - ((z - bz) / (bl * 0.5)).powi(2)).max(0.1).sqrt() - 0.03;
                        let col = if (row + k.unsigned_abs() as usize) % 2 == 0 { s.accent } else { (170, 140, 104) };
                        b.part_rot(body, Shape::Spike { len: 0.13, r0: 0.045 }, col, Vec3::new(x, y, z), Quat::from_rotation_z(-x * 2.0) * Quat::from_rotation_x(0.35));
                    }
                }
            }
            _ => {}
        }
    }

    // Legs: hip, knee and ankle pivots. Rotating the hip alone swings the whole leg (the old walk cycle); the gait
    // animation bends the knee and keeps the foot flat.
    let mut limbs = Vec::new();
    let mut joints = Vec::new();
    let layout = leg_layout(s);
    for (i, g) in layout.legs.iter().enumerate() {
        let (sx, sz) = LEG_SLOTS[i];
        let leg = s.leg;
        let pivot = b.pivot(body, g.hip);
        let knee = b.pivot(pivot, Vec3::new(0.0, -g.l1, 0.0));
        let ankle = b.pivot(knee, Vec3::new(0.0, -g.l2, 0.0));
        let w = (0.05 + leg * 0.12).min(0.09) * s.leg_w;
        let foot = if s.marks.contains(&Mark::Socks) { s.accent } else { s.leg_c };
        // Thigh and shin as smooth tapered limbs (a chain of ellipsoids read as beads), a paw on the ground.
        let thigh_top = if sz > 0.0 { w * 0.78 } else { w * 0.64 };
        b.part(pivot, Shape::Limb { to: Vec3::new(0.0, -g.l1, 0.0), r0: thigh_top, r1: w * 0.44 }, s.leg_c, Vec3::ZERO);
        b.part(knee, Shape::Limb { to: Vec3::new(0.0, -g.l2, 0.0), r0: w * 0.44, r1: w * 0.36 }, s.leg_c, Vec3::ZERO);
        let paw = (w * 0.34).min(g.l3 * 0.5);
        b.part(ankle, Shape::Limb { to: Vec3::new(0.0, -(g.l3 - paw), 0.0), r0: w * 0.36, r1: paw }, foot, Vec3::ZERO);
        b.part(ankle, Shape::Blob(Vec3::new(w * 0.5, paw, w * 0.72)), foot, Vec3::new(0.0, -g.l3 + paw, -w * 0.22));
        limbs.push((pivot, if sx * sz > 0.0 { 0.0 } else { PI }, 0.7));
        joints.push([pivot, knee, ankle]);
    }

    // Tail.
    let (tl, tw) = (s.tail_len, s.tail_w);
    let tail_pivot = b.pivot(body, Vec3::new(0.0, s.leg + bh * 0.62, bz + bl * 0.46));
    let mut base = Quat::from_rotation_x(-0.15);
    let mut sway = 0.25;
    match s.tail {
        Tail::Bushy => {
            b.part(tail_pivot, Shape::Blob(Vec3::new(tw * 0.5, tw * 0.5, tl * 0.42)), s.tail_c, Vec3::new(0.0, 0.0, tl * 0.4));
            b.part(tail_pivot, Shape::Blob(Vec3::new(tw * 0.47, tw * 0.47, tl * 0.24)), s.tail_tip, Vec3::new(0.0, 0.0, tl * 0.84));
        }
        Tail::Ringed => {
            for k in 0..6 {
                let c = if k % 2 == 0 { s.tail_c } else { s.tail_tip };
                let c = if k == 5 { s.tail_tip } else { c };
                b.part(tail_pivot, Shape::Blob(Vec3::new(tw * 0.5, tw * 0.5, tl / 12.0 * 1.15)), c, Vec3::new(0.0, 0.0, tl * (k as f32 + 0.5) / 6.0));
            }
        }
        Tail::Rope => {
            // A bare tail drooping to the ground in a long curve, tapering to a point.
            let pts = [(0.0, 0.0), (-0.12, 0.35), (-0.3, 0.7), (-0.38, 1.0)];
            tail_chain(b, tail_pivot, &pts, tl, tw * 0.5, tw * 0.15, s.tail_c, s.tail_tip, 1);
        }
        Tail::Raised => {
            // Thick at the root, tapering: a dog's tail carried up.
            b.part(tail_pivot, Shape::Limb { to: Vec3::new(0.0, 0.0, tl * 0.75), r0: tw * 0.55, r1: tw * 0.32 }, s.tail_c, Vec3::ZERO);
            b.part(tail_pivot, Shape::Limb { to: Vec3::new(0.0, -tl * 0.05, tl * 0.25), r0: tw * 0.32, r1: tw * 0.18 }, s.tail_tip, Vec3::new(0.0, 0.0, tl * 0.75));
            // A short tail stands up (a terrier's); a long one is carried out behind, a little raised (a labrador's).
            base = Quat::from_rotation_x(if tl > 0.35 { -0.45 } else { -0.9 });
            sway = 0.35;
        }
        Tail::Cat => {
            // Up from the rump and hooked forward at the tip, one even width.
            let pts = [(0.0, 0.0), (0.22, 0.28), (0.58, 0.4), (0.88, 0.34), (1.0, 0.2)];
            tail_chain(b, tail_pivot, &pts, tl, tw * 0.5, tw * 0.42, s.tail_c, s.tail_tip, 1);
            base = Quat::IDENTITY;
            sway = 0.18;
        }
        Tail::Stub => {
            b.part(tail_pivot, Shape::Blob(Vec3::new(tw * 0.5, tw * 0.5, tl * 0.5)), s.tail_c, Vec3::new(0.0, 0.0, tl * 0.5));
        }
        Tail::Curl => {
            // A plume that rises from the rump and arcs over the back like a question mark, widening as it goes.
            let pts = [(0.0, 0.0), (0.17, 0.13), (0.5, 0.27), (0.83, 0.13), (1.03, -0.17)];
            tail_chain(b, tail_pivot, &pts, tl, tw * 0.38, tw * 0.58, s.tail_c, s.tail_tip, 1);
            base = Quat::IDENTITY;
            sway = 0.12;
        }
    }

    Rig { body, limbs, tail: Some((tail_pivot, base, sway)), head: Some(head), wings: Vec::new(), bird: false, joints, skeleton: Some(layout) }
}

/// A tail as smooth capsules through `pts` ((up, back) in tail lengths), radius going from `r0` to `r1`; the last
/// `tip_segs` segments in the tip colour.
#[allow(clippy::too_many_arguments)]
fn tail_chain(b: &mut Builder, pivot: Entity, pts: &[(f32, f32)], tl: f32, r0: f32, r1: f32, c: Rgb, tip: Rgb, tip_segs: usize) {
    let n = pts.len() - 1;
    for k in 0..n {
        let (a, z) = (pts[k], pts[k + 1]);
        let (fa, fz) = (k as f32 / n as f32, (k + 1) as f32 / n as f32);
        let from = Vec3::new(0.0, a.0 * tl, a.1 * tl);
        let to = Vec3::new(0.0, z.0 * tl, z.1 * tl);
        let col = if k + tip_segs >= n { tip } else { c };
        b.part(pivot, Shape::Limb { to: to - from, r0: r0 + (r1 - r0) * fa, r1: r0 + (r1 - r0) * fz }, col, from);
    }
}

fn build_bird(b: &mut Builder, root: Entity, s: &Bird) -> Rig {
    let body = b.pivot(root, Vec3::ZERO);
    let (tw, th, tl) = s.torso;
    let by = s.leg_len + th * 0.5;
    let bz = 0.04;
    b.part(body, Shape::Blob(Vec3::new(tw * 0.5, th * 0.5, tl * 0.5)), s.body, Vec3::new(0.0, by, bz));
    b.part(body, Shape::Blob(Vec3::new(tw * 0.42, th * 0.34, tl * 0.4)), s.belly, Vec3::new(0.0, by - th * 0.2, bz - 0.02));
    if let Some(c) = s.bib {
        b.part(body, Shape::Blob(Vec3::new(tw * 0.38, th * 0.3, tl * 0.2)), c, Vec3::new(0.0, by + th * 0.05, bz - tl * 0.32));
    }

    // Neck and head.
    let neck_len = s.neck;
    let hy = by + th * 0.28 + neck_len;
    let hz = bz - tl * 0.5 - 0.0;
    if neck_len > 0.001 {
        let nc = if s.bare_head { s.head } else { s.body };
        b.part_rot(body, Shape::Cube(Vec3::new(tw * 0.3, neck_len + 0.06, tw * 0.3)), nc, Vec3::new(0.0, by + th * 0.28 + neck_len * 0.5, hz * 0.55 + bz * 0.45), Quat::from_rotation_x(0.4));
    }
    let head = b.pivot(body, Vec3::new(0.0, hy, hz));
    let hr = s.head_r;
    b.part(head, Shape::Blob(Vec3::new(hr, hr * 0.95, hr * 1.05)), s.head, Vec3::ZERO);
    if let Some((c, len)) = s.crest {
        for k in 0..4 {
            let f = k as f32;
            b.part_rot(head, Shape::Spike { len, r0: 0.026 }, c, Vec3::new(0.0, hr * 0.7, hr * (0.35 - f * 0.28)), Quat::from_rotation_x(0.5 + f * 0.25));
        }
    }
    if let Some(c) = s.patch {
        for sx in [-1.0, 1.0] {
            b.part(head, Shape::Blob(Vec3::new(hr * 0.35, hr * 0.28, hr * 0.3)), c, Vec3::new(hr * 0.72 * sx, hr * 0.05, -hr * 0.4));
        }
    }
    // Beak.
    let (bh, bl) = (s.beak_h, s.beak_len);
    if s.curved {
        let segs = 4;
        for k in 0..segs {
            let f = k as f32 / segs as f32;
            let r = bh * (0.55 - 0.3 * f);
            b.part(head, Shape::Blob(Vec3::new(r, r, bl / segs as f32 * 0.7)), s.beak, Vec3::new(0.0, -hr * 0.1 - f * f * bl * 0.55, -hr * 0.8 - f * bl));
        }
    } else {
        b.part(head, Shape::Taper { len: bl, r0: bh * 0.8, r1: bh * 0.12 }, s.beak, Vec3::new(0.0, -hr * 0.12, -hr * 0.85));
        if s.crest.is_some() {
            // The cockatoo's stout hooked bill.
            b.part(head, Shape::Blob(Vec3::new(bh * 0.5, bh * 0.45, bl * 0.35)), s.beak, Vec3::new(0.0, -hr * 0.45, -hr * 0.9 - bl * 0.35));
        }
    }
    if s.patch.is_some() && s.beak_h < 0.06 && s.wing_tip.0 < 100 {
        // Gulls: the coloured bill spot.
        b.part(head, Shape::Blob(Vec3::splat(0.014)), s.patch.unwrap(), Vec3::new(0.0, -hr * 0.28, -hr * 0.9 - bl * 0.62));
    }
    for sx in [-1.0, 1.0] {
        let c = if s.bare_head || s.patch.is_some() { (248, 220, 120) } else { (255, 246, 210) };
        let _ = c;
        b.eye(head, 0.018, Vec3::new(hr * 0.62 * sx, hr * 0.18, -hr * 0.55));
    }

    // Wings pivot at the shoulder and fold back along the flank.
    let mut wings = Vec::new();
    for sx in [-1.0_f32, 1.0] {
        let pivot = b.pivot(body, Vec3::new(tw * 0.46 * sx, by + th * 0.2, bz - tl * 0.1));
        b.part(pivot, Shape::Blob(Vec3::new(0.025, th * 0.34, tl * 0.4)), s.wing, Vec3::new(0.01 * sx, -th * 0.12, tl * 0.32));
        b.part(pivot, Shape::Blob(Vec3::new(0.022, th * 0.2, tl * 0.2)), s.wing_tip, Vec3::new(0.012 * sx, -th * 0.12, tl * 0.62));
        if let Some(c) = s.shoulder {
            b.part(pivot, Shape::Blob(Vec3::new(0.028, th * 0.14, tl * 0.2)), c, Vec3::new(0.012 * sx, th * 0.04, tl * 0.2));
        }
        wings.push((pivot, sx));
    }
    // Tail feathers fan out behind.
    let tail_pivot = b.pivot(body, Vec3::new(0.0, by + th * 0.12, bz + tl * 0.42));
    b.part(tail_pivot, Shape::Blob(Vec3::new(s.tail_w * 0.5, 0.018, s.tail_len * 0.5)), s.tail, Vec3::new(0.0, 0.0, s.tail_len * 0.45));
    if s.crest.is_some() || s.shoulder.is_some() {
        b.part(tail_pivot, Shape::Blob(Vec3::new(s.tail_w * 0.3, 0.02, s.tail_len * 0.35)), s.wing_tip, Vec3::new(0.0, 0.012, s.tail_len * 0.5));
    }

    // Legs.
    let mut limbs = Vec::new();
    for (k, sx) in [-1.0_f32, 1.0].into_iter().enumerate() {
        let pivot = b.pivot(body, Vec3::new(0.05 * sx, s.leg_len + 0.02, bz + 0.02));
        b.part(pivot, Shape::Cube(Vec3::new(0.022, s.leg_len + 0.02, 0.022)), s.leg, Vec3::new(0.0, -s.leg_len * 0.5, 0.0));
        b.part(pivot, Shape::Cube(Vec3::new(0.07, 0.016, 0.09)), s.leg, Vec3::new(0.0, -s.leg_len - 0.005, -0.03));
        limbs.push((pivot, k as f32 * PI, 0.55));
    }
    Rig { body, limbs, tail: Some((tail_pivot, Quat::from_rotation_x(0.1), 0.1)), head: Some(head), wings, bird: true, joints: Vec::new(), skeleton: None }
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
    // Torso: a rounded chest over a narrower waist, a belly in front, shoulders; the top's colour, a jacket over it.
    b.part(body, Shape::Blob(Vec3::new(w * 0.43, torso_h * 0.38, w * 0.26)), top, Vec3::new(0.0, hip + torso_h * 0.66, lean * 0.3));
    b.part(body, Shape::Blob(Vec3::new(w * 0.37, torso_h * 0.36, w * 0.23)), top, Vec3::new(0.0, hip + torso_h * 0.3, 0.0));
    if s.belly > 0.05 {
        // A belly: forward at the waist, not round the hips.
        b.part(body, Shape::Blob(Vec3::new(w * 0.3, torso_h * 0.24, w * 0.12 * s.belly + 0.02)), top, Vec3::new(0.0, hip + torso_h * 0.32, -w * 0.2));
    }
    if s.jacket.is_some() {
        // The shirt showing at the open front.
        b.part(body, Shape::Cube(Vec3::new(w * 0.22, torso_h * 0.7, 0.01)), s.top, Vec3::new(0.0, hip + torso_h * 0.5, -w * 0.3 - s.belly * w * 0.06));
    }
    for sx in [-1.0, 1.0] {
        b.part(body, Shape::Blob(Vec3::new(w * 0.11, w * 0.09, w * 0.12)), top, Vec3::new(w * 0.38 * sx, shoulder - w * 0.07, lean * 0.3));
    }
    // Hips and what is worn below: trousers and shorts at the hips, a skirt flaring to the knee.
    b.part(body, Shape::Blob(Vec3::new(w * 0.38, h * 0.05, w * 0.24)), s.bottom, Vec3::new(0.0, hip + h * 0.02, 0.0));
    if s.bottoms == Bottoms::Skirt {
        // A skirt flaring from the waist to the knee: two tiers, narrow over wide.
        b.part(body, Shape::Blob(Vec3::new(w * 0.38, leg_h * 0.12, w * 0.25)), s.bottom, Vec3::new(0.0, hip - leg_h * 0.06, 0.0));
        b.part(body, Shape::Blob(Vec3::new(w * 0.45, leg_h * 0.14, w * 0.3)), s.bottom, Vec3::new(0.0, hip - leg_h * 0.28, 0.0));
    }
    // Neck and head.
    b.part(body, Shape::Blob(Vec3::new(limb * 0.6, h * 0.03, limb * 0.6)), s.skin, Vec3::new(0.0, shoulder + h * 0.012, lean * 0.6));
    let head = b.pivot(body, Vec3::new(0.0, shoulder + h * 0.02 + head_r, lean));
    b.part(head, Shape::Blob(Vec3::new(head_r * 0.9, head_r * 1.08, head_r * 0.98)), s.skin, Vec3::ZERO);
    // Ears, eyes, brows, nose, mouth.
    for sx in [-1.0, 1.0] {
        b.part(head, Shape::Blob(Vec3::new(head_r * 0.12, head_r * 0.2, head_r * 0.1)), s.skin, Vec3::new(head_r * 0.9 * sx, -head_r * 0.02, 0.0));
        b.part(head, Shape::Blob(Vec3::new(head_r * 0.11, head_r * 0.11, head_r * 0.05)), (250, 250, 248), Vec3::new(head_r * 0.34 * sx, head_r * 0.1, -head_r * 0.9));
        b.part(head, Shape::Blob(Vec3::new(head_r * 0.06, head_r * 0.07, head_r * 0.04)), (40, 34, 30), Vec3::new(head_r * 0.34 * sx, head_r * 0.1, -head_r * 0.95));
        b.part(head, Shape::Cube(Vec3::new(head_r * 0.28, head_r * 0.05, 0.01)), s.hair, Vec3::new(head_r * 0.34 * sx, head_r * 0.27, -head_r * 0.92));
        if s.glasses {
            b.part(head, Shape::Cube(Vec3::new(head_r * 0.3, head_r * 0.22, 0.008)), (30, 30, 34), Vec3::new(head_r * 0.34 * sx, head_r * 0.1, -head_r * 0.99));
        }
    }
    b.part(head, Shape::Blob(Vec3::new(head_r * 0.11, head_r * 0.16, head_r * 0.14)), s.skin, Vec3::new(0.0, -head_r * 0.08, -head_r * 0.98));
    b.part(head, Shape::Cube(Vec3::new(head_r * 0.3, head_r * 0.05, 0.01)), (150, 70, 70), Vec3::new(0.0, -head_r * 0.42, -head_r * 0.9));
    if let Some(bc) = s.beard {
        b.part(head, Shape::Blob(Vec3::new(head_r * 0.72, head_r * 0.48, head_r * 0.6)), bc, Vec3::new(0.0, -head_r * 0.55, -head_r * 0.42));
    }
    match s.hair_style {
        Hair::Short => {
            b.part(head, Shape::Blob(Vec3::new(head_r * 0.96, head_r * 0.66, head_r * 1.02)), s.hair, Vec3::new(0.0, head_r * 0.44, head_r * 0.08));
        }
        Hair::Crop => {
            b.part(head, Shape::Blob(Vec3::new(head_r * 0.93, head_r * 0.55, head_r * 0.98)), s.hair, Vec3::new(0.0, head_r * 0.5, head_r * 0.06));
        }
        Hair::Bald => {
            // A fringe round the back and sides.
            b.part(head, Shape::Blob(Vec3::new(head_r * 0.95, head_r * 0.35, head_r * 0.85)), s.hair, Vec3::new(0.0, -head_r * 0.02, head_r * 0.3));
        }
        Hair::Long => {
            b.part(head, Shape::Blob(Vec3::new(head_r * 1.0, head_r * 0.78, head_r * 1.06)), s.hair, Vec3::new(0.0, head_r * 0.38, head_r * 0.1));
            b.part(head, Shape::Blob(Vec3::new(head_r * 0.95, head_r * 1.35, head_r * 0.45)), s.hair, Vec3::new(0.0, -head_r * 0.55, head_r * 0.6));
        }
        Hair::Ponytail => {
            b.part(head, Shape::Blob(Vec3::new(head_r * 0.97, head_r * 0.68, head_r * 1.02)), s.hair, Vec3::new(0.0, head_r * 0.42, head_r * 0.08));
            b.part(head, Shape::Taper { len: head_r * 1.4, r0: head_r * 0.22, r1: head_r * 0.08 }, s.hair, Vec3::new(0.0, head_r * 0.2, head_r * 0.95));
        }
        Hair::Bun => {
            b.part(head, Shape::Blob(Vec3::new(head_r * 0.97, head_r * 0.66, head_r * 1.02)), s.hair, Vec3::new(0.0, head_r * 0.44, head_r * 0.08));
            b.part(head, Shape::Blob(Vec3::splat(head_r * 0.34)), s.hair, Vec3::new(0.0, head_r * 0.8, head_r * 0.7));
        }
        Hair::Curly => {
            for (dx, dy, dz) in [(0.0, 0.62, 0.1), (-0.55, 0.45, 0.2), (0.55, 0.45, 0.2), (-0.4, 0.55, -0.35), (0.4, 0.55, -0.35), (0.0, 0.35, 0.65), (-0.62, 0.15, 0.45), (0.62, 0.15, 0.45)] {
                b.part(head, Shape::Blob(Vec3::splat(head_r * 0.42)), s.hair, Vec3::new(head_r * dx, head_r * dy, head_r * dz));
            }
        }
        Hair::Cap => {
            b.part(head, Shape::Blob(Vec3::new(head_r * 1.0, head_r * 0.62, head_r * 1.06)), s.top, Vec3::new(0.0, head_r * 0.5, 0.0));
            b.part(head, Shape::Cube(Vec3::new(head_r * 1.3, 0.015, head_r * 0.8)), s.top, Vec3::new(0.0, head_r * 0.3, -head_r * 1.1));
            b.part(head, Shape::Blob(Vec3::new(head_r * 0.95, head_r * 0.5, head_r * 0.45)), s.hair, Vec3::new(0.0, -head_r * 0.05, head_r * 0.65));
        }
    }
    let mut limbs = Vec::new();
    let bare_legs = matches!(s.bottoms, Bottoms::Shorts | Bottoms::Skirt);
    for (kk, sx) in [-1.0_f32, 1.0].into_iter().enumerate() {
        // Legs: thigh in what is worn below (shorts and skirts end at the knee), shin, a shoe with a toe.
        let leg = b.pivot(body, Vec3::new(w * 0.24 * sx, hip, 0.0));
        let thigh_c = if s.bottoms == Bottoms::Skirt { s.skin } else { s.bottom };
        // Smooth tapered thigh and shin (ellipsoid segments read as a robot's or a balloon animal's).
        let knee = -leg_h * 0.5;
        b.part(leg, Shape::Limb { to: Vec3::new(0.0, knee + 0.02, 0.0), r0: limb * 0.74, r1: limb * 0.56 }, thigh_c, Vec3::new(0.0, -0.02, 0.0));
        b.part(leg, Shape::Limb { to: Vec3::new(0.0, -leg_h * 0.44, 0.0), r0: limb * 0.55, r1: limb * 0.4 }, if bare_legs { s.skin } else { s.bottom }, Vec3::new(0.0, knee, 0.0));
        if s.bottoms == Bottoms::Shorts {
            // The shorts' hem over the knee.
            b.part(leg, Shape::Limb { to: Vec3::new(0.0, -leg_h * 0.18, 0.0), r0: limb * 0.77, r1: limb * 0.68 }, s.bottom, Vec3::new(0.0, -0.01, 0.0));
        }
        b.part(leg, Shape::Blob(Vec3::new(limb * 0.55, leg_h * 0.05, limb * 1.15)), s.shoes, Vec3::new(0.0, -leg_h * 0.96, -limb * 0.45));
        limbs.push((leg, kk as f32 * PI, 0.65));
        // Arms: upper arm in the top's colour, the forearm bare (or sleeved), a hand.
        // Arms hang close to the body (out at the shoulder's edge they stood off like a robot's).
        let arm = b.pivot(body, Vec3::new((w * 0.42 + limb * 0.3) * sx, shoulder - 0.04, lean * 0.3));
        // Slim arms: a puffed upper arm read as a bodybuilder's (or a lifejacket's).
        let arm_r = limb * (0.42 + 0.1 * (s.build - 1.0).max(0.0));
        let elbow = Vec3::new(0.0, -torso_h * 0.56, 0.0);
        let wrist = Vec3::new(0.0, -torso_h * 1.02, -0.02);
        let sleeved = s.sleeves || s.jacket.is_some();
        b.part(arm, Shape::Limb { to: elbow, r0: arm_r, r1: arm_r * 0.82 }, if sleeved { top } else { s.skin }, Vec3::ZERO);
        if !sleeved {
            // A short sleeve's cuff over the upper arm.
            b.part(arm, Shape::Limb { to: Vec3::new(0.0, -torso_h * 0.2, 0.0), r0: arm_r * 1.12, r1: arm_r * 1.08 }, top, Vec3::new(0.0, -torso_h * 0.04, 0.0));
        }
        let fore_c = if sleeved { top } else { s.skin };
        b.part(arm, Shape::Limb { to: wrist - elbow, r0: arm_r * 0.8, r1: arm_r * 0.62 }, fore_c, elbow);
        b.part(arm, Shape::Blob(Vec3::new(arm_r * 0.75, limb * 0.5, arm_r * 0.6)), s.skin, wrist + Vec3::new(0.0, -limb * 0.35, 0.0));
        limbs.push((arm, (kk as f32 + 1.0) * PI, 0.55));
    }
    Rig { body, limbs, tail: None, head: Some(head), wings: Vec::new(), bird: false, joints: Vec::new(), skeleton: None }
}

/// The species data, embedded at build time (sim does no file IO; the client hands it the text).
pub fn species_db() -> &'static SpeciesDb {
    static DB: OnceLock<SpeciesDb> = OnceLock::new();
    DB.get_or_init(|| {
        SpeciesDb::load(include_str!("../../../assets/data/species.ron")).expect("assets/data/species.ron is valid")
    })
}

/// Real head-body length in metres of a species in the data.
pub fn species_length_m(id: &str) -> f32 {
    species_db().species.iter().find(|s| s.id == id).map_or(0.5, |s| s.length_cm / 100.0)
}

/// Spawn a model at `at` (translation and rotation), `size_m` long (people: tall).
/// `None` for an unknown species.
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
    // Animals are authored one unit long; people already in metres.
    let scale = if matches!(spec, Spec::Person(_)) { 1.0 } else { size_m };
    let root = commands
        .spawn((Name::new(name.to_string()), at.with_scale(Vec3::splat(scale)), Visibility::default(), Locomotion::default()))
        .id();
    let mut b = Builder { cmd: commands, meshes, mats, parts: Vec::new(), eyes: Vec::new() };
    let rig = match &spec {
        Spec::Quad(q) => build_quad(&mut b, root, q),
        Spec::Bird(s) => build_bird(&mut b, root, s),
        Spec::Person(p) => build_person(&mut b, root, p),
    };
    b.finish();
    commands.entity(root).insert(rig);
    Some(root)
}

/// Drive a quadruped's rig from a [`Pose`]: body pivot, every hip, knee and ankle, head and tail.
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

    /// The skeleton of a quadruped, in unit-length model space.
    pub fn skeleton(&self) -> Option<Skeleton> {
        self.skeleton
    }
}

/// Pose every rig from its `Locomotion`.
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
        for &(e, off, amp) in &rig.limbs {
            if let Ok(mut tr) = parts.get_mut(e) {
                let swing = if rig.bird && a.flying { -0.5 } else { (a.phase + off).sin() * amp * pace };
                tr.rotation = Quat::from_rotation_x(swing);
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
                    // Walking birds bob their heads; standing ones peck now and then.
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
            tr.translation.y = bob - 0.08 * a.sneak;
        }
    }
    let _ = FRAC_PI_2;
}

/// A person's pose beyond the walk cycle (dev levels): sitting (body lowered onto a chair, legs out in front), the head
/// turned (radians, + = to their left) and arms up (shooing).
#[derive(Component, Default, Clone, Copy, Debug, PartialEq)]
pub struct PersonPose {
    pub sitting: bool,
    pub head_yaw: f32,
    pub arms_up: bool,
}

/// Apply [`PersonPose`] after [`animate_creatures`] (person rigs only: legs and arms alternate in `limbs`).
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
