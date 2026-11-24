//! Procedural low-poly creatures: every species in `assets/data/species.ron`, plus people and
//! pets. Each model is a small hierarchy of chunky flat-shaded parts facing -Z, standing on
//! y = 0, authored at "one unit long" (animals) or in metres (people) and scaled to the real
//! size from the data. `Rig` and `Locomotion` drive the walk cycle, tail sway and wing beat.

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

/// The torso (width, height, length) in unit-length model space of a built quadruped; `None` for other body plans.
#[cfg(test)]
pub(crate) fn torso_dims(species: &str, b: Build) -> Option<(f32, f32, f32)> {
    match spec_for(ModelKind::Built(species, b))? {
        Spec::Quad(q) => Some(q.body),
        _ => None,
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
        "raccoon" => q(quad(
            (124, 120, 112), (204, 196, 182), (34, 28, 36), (234, 230, 226), (34, 28, 36),
            (0.36, 0.34, 0.68), 0.15, (0.28, 0.25, 0.26), 0.1, (Ear::Round, 0.07),
            (Tail::Ringed, 0.5, 0.16), &[Mark::Mask],
        )),
        "red_fox" => {
            let mut s = quad(
                (206, 106, 40), (242, 232, 216), (36, 28, 26), (214, 112, 44), (246, 242, 234),
                (0.26, 0.28, 0.7), 0.3, (0.22, 0.2, 0.22), 0.17, (Ear::Point, 0.14),
                (Tail::Bushy, 0.55, 0.18), &[Mark::Socks, Mark::WhiteChest],
            );
            s.leg_c = (206, 106, 40);
            q(s)
        }
        "brown_rat" => q(quad(
            (130, 102, 84), (204, 176, 150), (236, 156, 164), (236, 156, 164), (236, 156, 164),
            (0.24, 0.24, 0.6), 0.07, (0.2, 0.19, 0.26), 0.17, (Ear::Big, 0.12),
            (Tail::Rope, 0.9, 0.05), &[Mark::PinkNose],
        )),
        "virginia_opossum" => q(quad(
            (156, 152, 144), (226, 222, 212), (44, 40, 44), (214, 164, 164), (214, 164, 164),
            (0.34, 0.3, 0.66), 0.1, (0.2, 0.19, 0.3), 0.2, (Ear::Round, 0.09),
            (Tail::Rope, 0.6, 0.06), &[Mark::WhiteFace],
        )),
        "brushtail_possum" => q(quad(
            (154, 144, 130), (228, 216, 194), (60, 50, 46), (58, 52, 48), (40, 36, 34),
            (0.3, 0.3, 0.64), 0.11, (0.2, 0.2, 0.2), 0.09, (Ear::Point, 0.12),
            (Tail::Bushy, 0.62, 0.17), NONE,
        )),
        "stone_marten" => q(quad(
            (96, 68, 50), (242, 234, 218), (60, 42, 32), (84, 58, 42), (58, 40, 30),
            (0.2, 0.2, 0.74), 0.13, (0.16, 0.16, 0.22), 0.09, (Ear::Round, 0.07),
            (Tail::Bushy, 0.55, 0.12), &[Mark::Bib],
        )),
        "grey_squirrel" => q(quad(
            (140, 138, 134), (240, 236, 228), (60, 52, 46), (152, 150, 146), (238, 234, 226),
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

fn spec_for_human(h: Human) -> Person {
    match h {
        Human::Resident => Person {
            skin: (226, 176, 140), hair: (58, 40, 30), hair_style: Hair::Short,
            top: (150, 60, 52), bottom: (50, 60, 90), shoes: (40, 36, 36),
            height: 1.78, head: 1.0, build: 1.15,
        },
        Human::Neighbour => Person {
            skin: (150, 100, 72), hair: (24, 20, 20), hair_style: Hair::Long,
            top: (70, 120, 110), bottom: (90, 80, 70), shoes: (150, 90, 60),
            height: 1.66, head: 1.0, build: 0.95,
        },
        Human::Child => Person {
            skin: (238, 190, 154), hair: (190, 140, 70), hair_style: Hair::Cap,
            top: (230, 190, 60), bottom: (60, 90, 150), shoes: (200, 60, 60),
            height: 1.15, head: 1.35, build: 0.8,
        },
        Human::Jogger => Person {
            skin: (200, 150, 118), hair: (110, 60, 40), hair_style: Hair::Short,
            top: (236, 120, 40), bottom: (36, 38, 46), shoes: (240, 240, 240),
            height: 1.72, head: 1.0, build: 0.95,
        },
    }
}

fn spec_for_pet(p: Pet) -> Quad {
    match p {
        Pet::Labrador => quad(
            (214, 170, 98), (234, 204, 150), (70, 50, 36), (214, 170, 98), (214, 170, 98),
            (0.32, 0.36, 0.64), 0.38, (0.22, 0.22, 0.3), 0.14, (Ear::Floppy, 0.14),
            (Tail::Raised, 0.45, 0.07), NONE,
        ),
        Pet::Terrier => quad(
            (236, 232, 224), (246, 244, 240), (120, 78, 50), (236, 232, 224), (236, 232, 224),
            (0.26, 0.3, 0.6), 0.32, (0.2, 0.2, 0.26), 0.14, (Ear::Floppy, 0.1),
            (Tail::Raised, 0.3, 0.06), &[Mark::Saddle],
        ),
        Pet::Tabby => quad(
            (156, 128, 96), (214, 196, 170), (92, 70, 52), (150, 122, 92), (92, 70, 52),
            (0.2, 0.22, 0.6), 0.26, (0.18, 0.17, 0.18), 0.03, (Ear::Point, 0.1),
            (Tail::Raised, 0.6, 0.06), &[Mark::Saddle],
        ),
        Pet::BlackCat => quad(
            (34, 34, 40), (44, 44, 50), (34, 34, 40), (34, 34, 40), (34, 34, 40),
            (0.2, 0.22, 0.6), 0.26, (0.18, 0.17, 0.18), 0.03, (Ear::Point, 0.1),
            (Tail::Raised, 0.6, 0.06), NONE,
        ),
    }
}

fn spec_for(kind: ModelKind) -> Option<Spec> {
    match kind {
        ModelKind::Species(id) => spec_for_species(id),
        ModelKind::Human(h) => Some(Spec::Person(spec_for_human(h))),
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

    // Head (a pivot so birds-style nods and sniffing are possible).
    let (hw, hh, hl) = s.head;
    let hz = bz - bl * 0.5 - hl * 0.3;
    let hy = s.leg + bh * 0.62;
    let head = b.pivot(body, Vec3::new(0.0, hy, hz));
    let face_white = s.marks.contains(&Mark::WhiteFace) || s.marks.contains(&Mark::FaceStripes);
    let head_c = if face_white { (238, 236, 230) } else if spiny { s.belly } else { s.fur };
    b.part(head, Shape::Blob(Vec3::new(hw * 0.5, hh * 0.5, hl * 0.5)), head_c, Vec3::ZERO);
    let pink_nose = s.marks.contains(&Mark::WhiteFace) || s.marks.contains(&Mark::PinkNose);
    let nose_c = if pink_nose { (236, 140, 150) } else { dark(s.accent) };
    if s.snout > 0.0 {
        let snout_c = if s.marks.contains(&Mark::Mask) { s.belly } else { head_c };
        b.part_rot(
            head,
            Shape::Taper { len: s.snout, r0: hw * 0.3, r1: hw * 0.1 },
            snout_c,
            Vec3::new(0.0, -hh * 0.08, -hl * 0.4),
            Quat::from_rotation_x(-0.12),
        );
    }
    b.part(head, Shape::Blob(Vec3::splat(0.022 + hw * 0.06)), nose_c, Vec3::new(0.0, -hh * 0.12, -hl * 0.4 - s.snout));
    for sx in [-1.0, 1.0] {
        b.eye(head, 0.026 + hw * 0.07, Vec3::new(hw * 0.34 * sx, hh * 0.1, -hl * 0.36));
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
                b.part_rot(head, Shape::Cube(Vec3::new(0.03, e, e * 0.7)), s.accent, at + Vec3::new(0.025 * sx, -e * 0.35, 0.0), Quat::from_rotation_z(0.25 * sx));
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
                for sx in [-1.0, 1.0] {
                    b.part(head, Shape::Cube(Vec3::new(hw * 0.26, hh * 0.62, hl * 0.95)), s.accent, Vec3::new(hw * 0.3 * sx, hh * 0.08, -hl * 0.04));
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
        let w = (0.05 + leg * 0.12).min(0.09);
        let foot = if s.marks.contains(&Mark::Socks) { s.accent } else { s.leg_c };
        b.part(pivot, Shape::Blob(Vec3::new(w * 0.62, g.l1 * 0.6, w * 0.66)), s.leg_c, Vec3::new(0.0, -g.l1 * 0.5, 0.0));
        b.part(knee, Shape::Blob(Vec3::new(w * 0.5, g.l2 * 0.56, w * 0.52)), s.leg_c, Vec3::new(0.0, -g.l2 * 0.5, 0.0));
        b.part(ankle, Shape::Blob(Vec3::new(w * 0.52, leg * 0.16, w * 0.78)), foot, Vec3::new(0.0, -g.l3 + leg * 0.16, -w * 0.15));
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
        Tail::Rope | Tail::Raised => {
            let seg = if s.tail == Tail::Rope { 4 } else { 3 };
            for k in 0..seg {
                let f = k as f32 / seg as f32;
                let r = tw * 0.5 * (1.0 - f * 0.5);
                let c = if k == seg - 1 { s.tail_tip } else { s.tail_c };
                b.part(tail_pivot, Shape::Blob(Vec3::new(r, r, tl / seg as f32 * 0.65)), c, Vec3::new(0.0, 0.0, tl * (f + 0.5 / seg as f32)));
            }
            if s.tail == Tail::Raised {
                base = Quat::from_rotation_x(-0.9);
                sway = 0.35;
            }
        }
        Tail::Stub => {
            b.part(tail_pivot, Shape::Blob(Vec3::new(tw * 0.5, tw * 0.5, tl * 0.5)), s.tail_c, Vec3::new(0.0, 0.0, tl * 0.5));
        }
        Tail::Curl => {
            // Rises from the rump and arcs over the back like a question mark: a chain of
            // overlapping blobs along the curve.
            let ctrl = [(0.1, 0.08), (0.3, 0.16), (0.5, 0.08), (0.62, -0.1)];
            let n = 14;
            for k in 0..n {
                let f = k as f32 / (n - 1) as f32 * (ctrl.len() - 1) as f32;
                let (i, t) = ((f.floor() as usize).min(ctrl.len() - 2), f.fract().min(1.0));
                let (y0, z0) = ctrl[i];
                let (y1, z1) = ctrl[i + 1];
                let (y, z) = (y0 + (y1 - y0) * t, z0 + (z1 - z0) * t);
                let c = if k >= n - 3 { s.tail_tip } else { s.tail_c };
                let r = tw * (0.55 + 0.25 * (k as f32 / n as f32));
                b.part(tail_pivot, Shape::Blob(Vec3::new(r * 0.6, r * 0.7, r * 0.6)), c, Vec3::new(0.0, y * tl / 0.6, z * tl / 0.6));
            }
            base = Quat::IDENTITY;
            sway = 0.12;
        }
    }

    Rig { body, limbs, tail: Some((tail_pivot, base, sway)), head: Some(head), wings: Vec::new(), bird: false, joints, skeleton: Some(layout) }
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
    let body = b.pivot(root, Vec3::ZERO);
    let (leg_h, torso_h) = (h * 0.47, h * 0.3);
    let w = 0.36 * s.build * h / 1.75;
    let hip = leg_h;
    let shoulder = hip + torso_h;
    let head_r = 0.105 * s.head * h / 1.75;
    let limb = 0.095 * h / 1.75;
    b.part(body, Shape::Cube(Vec3::new(w, torso_h, w * 0.55)), s.top, Vec3::new(0.0, hip + torso_h * 0.5, 0.0));
    b.part(body, Shape::Cube(Vec3::new(w * 0.94, h * 0.07, w * 0.52)), s.bottom, Vec3::new(0.0, hip + h * 0.02, 0.0));
    b.part(body, Shape::Cube(Vec3::new(limb * 1.1, h * 0.04, limb)), s.skin, Vec3::new(0.0, shoulder + h * 0.015, 0.0));
    let head = b.pivot(body, Vec3::new(0.0, shoulder + h * 0.02 + head_r, 0.0));
    b.part(head, Shape::Blob(Vec3::new(head_r * 0.92, head_r * 1.1, head_r)), s.skin, Vec3::ZERO);
    for sx in [-1.0, 1.0] {
        b.part(head, Shape::Cube(Vec3::new(head_r * 0.22, head_r * 0.14, 0.01)), (34, 30, 30), Vec3::new(head_r * 0.36 * sx, head_r * 0.12, -head_r * 0.98));
    }
    b.part(head, Shape::Blob(Vec3::new(head_r * 0.12, head_r * 0.14, head_r * 0.16)), s.skin, Vec3::new(0.0, -head_r * 0.12, -head_r * 1.0));
    match s.hair_style {
        Hair::Short => {
            b.part(head, Shape::Blob(Vec3::new(head_r * 0.98, head_r * 0.7, head_r * 1.05)), s.hair, Vec3::new(0.0, head_r * 0.42, head_r * 0.08));
        }
        Hair::Long => {
            b.part(head, Shape::Blob(Vec3::new(head_r * 1.02, head_r * 0.8, head_r * 1.08)), s.hair, Vec3::new(0.0, head_r * 0.38, head_r * 0.1));
            b.part(head, Shape::Cube(Vec3::new(head_r * 1.9, head_r * 2.4, head_r * 0.7)), s.hair, Vec3::new(0.0, -head_r * 0.7, head_r * 0.7));
        }
        Hair::Cap => {
            b.part(head, Shape::Blob(Vec3::new(head_r * 1.0, head_r * 0.62, head_r * 1.06)), s.top, Vec3::new(0.0, head_r * 0.5, 0.0));
            b.part(head, Shape::Cube(Vec3::new(head_r * 1.3, 0.015, head_r * 0.8)), s.top, Vec3::new(0.0, head_r * 0.3, -head_r * 1.1));
            b.part(head, Shape::Cube(Vec3::new(head_r * 1.9, head_r * 0.5, head_r * 0.6)), s.hair, Vec3::new(0.0, -head_r * 0.05, head_r * 0.7));
        }
    }
    let mut limbs = Vec::new();
    for (k, sx) in [-1.0_f32, 1.0].into_iter().enumerate() {
        // Legs and arms swing in opposition.
        let leg = b.pivot(body, Vec3::new(w * 0.25 * sx, hip, 0.0));
        b.part(leg, Shape::Cube(Vec3::new(limb * 1.05, leg_h * 0.88, limb * 1.1)), s.bottom, Vec3::new(0.0, -leg_h * 0.44, 0.0));
        b.part(leg, Shape::Cube(Vec3::new(limb * 1.1, leg_h * 0.14, limb * 1.7)), s.shoes, Vec3::new(0.0, -leg_h * 0.93, -limb * 0.35));
        limbs.push((leg, k as f32 * PI, 0.65));
        let arm = b.pivot(body, Vec3::new((w * 0.5 + limb * 0.4) * sx, shoulder - 0.03, 0.0));
        b.part(arm, Shape::Cube(Vec3::new(limb * 0.95, torso_h * 0.75, limb)), s.top, Vec3::new(0.0, -torso_h * 0.36, 0.0));
        b.part(arm, Shape::Cube(Vec3::new(limb * 0.85, torso_h * 0.55, limb * 0.9)), s.skin, Vec3::new(0.0, -torso_h * 0.9, 0.0));
        limbs.push((arm, (k as f32 + 1.0) * PI, 0.55));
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
    /// The ankle pivots of a quadruped, front-left, front-right, hind-left, hind-right.
    #[cfg(test)]
    pub(crate) fn ankles(&self) -> Vec<Entity> {
        self.joints.iter().map(|j| j[2]).collect()
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> &'static SpeciesDb {
        species_db()
    }

    #[test]
    fn every_species_in_the_data_has_a_model() {
        let db = db();
        assert!(db.species.len() >= 25);
        for s in &db.species {
            assert!(species_has_model(&s.id), "no model for species '{}'", s.id);
        }
    }

    #[test]
    fn every_model_is_visually_distinct() {
        let db = db();
        let mut seen: Vec<(String, String)> = Vec::new();
        let mut all: Vec<(String, Spec)> = db.species.iter().map(|s| (s.id.clone(), spec_for_species(&s.id).unwrap())).collect();
        for h in Human::ALL {
            all.push((h.label().into(), Spec::Person(spec_for_human(h))));
        }
        for p in Pet::ALL {
            all.push((p.label().into(), Spec::Quad(spec_for_pet(p))));
        }
        for (name, spec) in &all {
            let d = format!("{spec:?}");
            if let Some((other, _)) = seen.iter().find(|(_, o)| *o == d) {
                panic!("{name} looks identical to {other}");
            }
            seen.push((name.clone(), d));
        }
        // Mammals must differ in more than colour: no two share colours AND proportions.
        let quads: Vec<_> = all.iter().filter_map(|(n, s)| if let Spec::Quad(q) = s { Some((n, q)) } else { None }).collect();
        for (i, (na, a)) in quads.iter().enumerate() {
            for (nb, b) in quads.iter().skip(i + 1) {
                assert!(a.fur != b.fur || a.tail != b.tail || a.ear != b.ear || a.marks != b.marks, "{na} vs {nb}");
            }
        }
    }

    #[test]
    fn unknown_species_has_no_model() {
        assert!(!species_has_model("dodo"));
    }
}
