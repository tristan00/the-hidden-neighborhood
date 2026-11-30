use std::sync::OnceLock;

use super::solids::{Owner, Parts, Solid};
use super::{country, land, Land, MapData, Vec2};

type Line = &'static [(f32, f32)];

#[derive(Clone, Copy)]
pub struct CarForm {
    pub name: &'static str,
    pub len: f32,
    pub wide: f32,
    pub bonnet: Line,
    pub roof: Line,
    pub nose: Line,
    pub tail: Line,
    pub side: Line,
    pub shoulder: (f32, f32),
    pub belt: (f32, f32),
    pub plan: [(f32, f32); 2],
    pub bow: (f32, f32),
    pub corner: (f32, f32),
    pub edge: f32,
    pub lean: (f32, f32, f32),
    pub boat: (f32, f32),
    pub wrap: (f32, f32),
    pub crown: (f32, f32),
    pub rail: f32,
    pub axles: (f32, f32),
    pub r: f32,
    pub gap: f32,
    pub flare: f32,
    pub scoop: f32,
    pub floor: f32,
    pub hood: (f32, f32),
    pub dome: f32,
    pub bed: Option<(f32, f32, f32)>,
    pub rails: bool,
    pub head: f32,
    pub windows: ((f32, f32), (f32, f32)),
}

const SIDE: Line = &[(-0.75, 0.2), (-0.66, 0.1), (-0.58, 0.055), (-0.42, 0.02), (-0.25, 0.004), (-0.1, 0.012), (-0.02, 0.003), (0.0, 0.0), (0.012, 0.012), (0.06, 0.03), (0.14, 0.055), (0.3, 0.13)];
const SLAB: Line = &[(-0.95, 0.2), (-0.86, 0.1), (-0.78, 0.05), (-0.6, 0.015), (-0.35, 0.0), (-0.06, 0.0), (0.0, 0.0), (0.02, 0.012), (0.1, 0.026), (0.3, 0.06)];

const HATCH: CarForm = CarForm {
    name: "hatch",
    len: 4.28,
    wide: 1.79,
    rails: false,
    head: 1.93,
    windows: ((1.3, 0.0), (3.4, -0.28)),
    bonnet: &[(0.0, 0.71), (0.06, 0.765), (0.25, 0.842), (0.6, 0.905), (1.0, 0.952), (1.25, 0.975), (1.6, 0.99), (3.0, 1.01), (4.28, 1.0)],
    roof: &[(0.9, 0.79), (1.18, 0.965), (1.55, 1.195), (1.9, 1.385), (2.05, 1.435), (2.3, 1.465), (2.7, 1.47), (3.2, 1.448), (3.6, 1.395), (3.88, 1.345), (4.3, 1.25)],
    nose: &[(0.16, 0.16), (0.22, 0.07), (0.3, 0.025), (0.42, 0.0), (0.55, 0.0), (0.66, 0.02), (0.74, 0.05), (0.8, 0.1)],
    tail: &[(0.18, 0.14), (0.26, 0.06), (0.36, 0.015), (0.5, 0.0), (0.66, 0.0), (0.76, 0.025), (0.92, 0.05), (1.0, 0.095), (1.2, 0.25), (1.34, 0.365), (1.45, 0.46)],
    side: SIDE,
    shoulder: (0.79, 0.9),
    belt: (0.9, 1.0),
    plan: [(0.13, 1.0), (0.06, 0.8)],
    bow: (0.1, 0.07),
    corner: (0.16, 0.14),
    edge: 0.07,
    lean: (0.06, 0.34, 0.25),
    boat: (0.03, 0.07),
    wrap: (0.18, 0.1),
    crown: (0.06, 0.045),
    rail: 0.16,
    axles: (0.86, 3.495),
    r: 0.316,
    gap: 0.036,
    flare: 0.012,
    scoop: 0.022,
    floor: 0.16,
    hood: (1.215, 0.735),
    dome: 0.016,
    bed: None,
};

const SUPERMINI: CarForm = CarForm {
    name: "supermini",
    len: 4.06,
    wide: 1.75,
    head: 1.78,
    windows: ((1.16, 0.0), (3.2, -0.35)),
    bonnet: &[(0.0, 0.7), (0.06, 0.765), (0.25, 0.85), (0.6, 0.915), (0.95, 0.955), (1.15, 0.975), (1.6, 0.99), (4.06, 1.0)],
    roof: &[(0.78, 0.78), (1.05, 0.96), (1.42, 1.18), (1.76, 1.37), (1.9, 1.42), (2.2, 1.448), (2.55, 1.45), (3.1, 1.42), (3.45, 1.372), (3.72, 1.322), (4.1, 1.23)],
    tail: &[(0.18, 0.12), (0.26, 0.05), (0.36, 0.012), (0.5, 0.0), (0.7, 0.0), (0.8, 0.025), (0.95, 0.06), (1.05, 0.12), (1.22, 0.25), (1.34, 0.345), (1.45, 0.43)],
    shoulder: (0.78, 0.93),
    belt: (0.9, 1.02),
    axles: (0.8, 3.36),
    r: 0.306,
    hood: (1.085, 0.74),
    dome: 0.02,
    ..HATCH
};

const CITY: CarForm = CarForm {
    name: "city",
    len: 3.6,
    wide: 1.645,
    head: 1.48,
    windows: ((0.92, 0.0), (3.2, -0.3)),
    bonnet: &[(0.0, 0.73), (0.05, 0.8), (0.2, 0.885), (0.5, 0.955), (0.8, 1.0), (1.0, 1.015), (3.6, 1.03)],
    roof: &[(0.52, 0.8), (0.8, 0.99), (1.15, 1.22), (1.46, 1.405), (1.6, 1.455), (1.9, 1.485), (2.5, 1.49), (2.95, 1.47), (3.3, 1.43), (3.65, 1.37)],
    nose: &[(0.16, 0.12), (0.22, 0.05), (0.3, 0.015), (0.45, 0.0), (0.6, 0.0), (0.7, 0.015), (0.78, 0.05), (0.85, 0.1)],
    tail: &[(0.18, 0.08), (0.26, 0.03), (0.4, 0.0), (0.7, 0.0), (0.9, 0.015), (1.05, 0.04), (1.25, 0.1), (1.38, 0.16), (1.47, 0.21)],
    shoulder: (0.8, 0.92),
    belt: (0.93, 1.02),
    plan: [(0.12, 0.8), (0.07, 0.7)],
    corner: (0.18, 0.16),
    axles: (0.585, 3.005),
    r: 0.288,
    flare: 0.016,
    hood: (0.845, 0.76),
    ..HATCH
};

const OLDHATCH: CarForm = CarForm {
    name: "oldhatch",
    len: 4.02,
    wide: 1.695,
    head: 1.75,
    windows: ((1.22, 0.0), (3.2, -0.25)),
    bonnet: &[(0.0, 0.73), (0.06, 0.785), (0.3, 0.845), (0.8, 0.905), (1.1, 0.94), (1.5, 0.955), (4.02, 0.97)],
    roof: &[(0.85, 0.77), (1.12, 0.93), (1.45, 1.15), (1.74, 1.325), (1.87, 1.375), (2.2, 1.413), (2.7, 1.418), (3.2, 1.395), (3.55, 1.355), (3.8, 1.315), (4.1, 1.25)],
    nose: &[(0.18, 0.09), (0.26, 0.03), (0.34, 0.0), (0.54, 0.0), (0.57, 0.02), (0.6, 0.035), (0.72, 0.045), (0.84, 0.075)],
    tail: &[(0.2, 0.07), (0.3, 0.015), (0.4, 0.0), (0.55, 0.0), (0.6, 0.035), (0.85, 0.045), (0.95, 0.07), (1.15, 0.18), (1.3, 0.27), (1.4, 0.33)],
    side: &[(-0.7, 0.14), (-0.62, 0.06), (-0.5, 0.025), (-0.32, 0.008), (-0.15, 0.0), (-0.01, 0.0), (0.0, 0.0), (0.01, 0.01), (0.06, 0.03), (0.2, 0.07)],
    shoulder: (0.77, 0.83),
    belt: (0.88, 0.95),
    plan: [(0.08, 0.8), (0.05, 0.7)],
    bow: (0.05, 0.04),
    corner: (0.11, 0.1),
    edge: 0.05,
    lean: (0.05, 0.32, 0.12),
    wrap: (0.12, 0.06),
    rail: 0.12,
    axles: (0.83, 3.305),
    r: 0.292,
    gap: 0.045,
    flare: 0.006,
    scoop: 0.008,
    hood: (1.165, 0.745),
    dome: 0.0,
    ..HATCH
};

const COMPACT: CarForm = CarForm {
    name: "compact",
    len: 4.71,
    wide: 1.83,
    head: 2.16,
    windows: ((1.56, 0.0), (4.12, -0.85)),
    bonnet: &[(0.0, 0.69), (0.06, 0.755), (0.3, 0.84), (0.7, 0.905), (1.2, 0.96), (1.5, 0.985), (1.9, 1.0), (3.3, 1.02), (3.8, 1.055), (4.25, 1.07), (4.6, 1.065), (4.71, 1.05)],
    roof: &[(1.1, 0.78), (1.43, 0.98), (1.8, 1.185), (2.12, 1.34), (2.28, 1.39), (2.6, 1.432), (2.95, 1.437), (3.35, 1.41), (3.7, 1.345), (4.0, 1.235), (4.3, 1.09), (4.6, 0.93)],
    nose: &[(0.15, 0.15), (0.2, 0.07), (0.28, 0.02), (0.4, 0.0), (0.56, 0.0), (0.66, 0.025), (0.72, 0.06), (0.8, 0.14)],
    tail: &[(0.18, 0.18), (0.26, 0.08), (0.36, 0.02), (0.5, 0.0), (0.68, 0.0), (0.8, 0.03), (0.94, 0.045), (1.03, 0.035), (1.1, 0.04)],
    shoulder: (0.79, 0.94),
    belt: (0.9, 1.01),
    plan: [(0.15, 1.15), (0.1, 1.1)],
    bow: (0.12, 0.1),
    corner: (0.14, 0.14),
    lean: (0.06, 0.38, 0.25),
    boat: (0.04, 0.12),
    wrap: (0.2, 0.16),
    axles: (0.79, 3.64),
    r: 0.328,
    gap: 0.03,
    floor: 0.15,
    hood: (1.455, 0.715),
    dome: 0.018,
    ..HATCH
};

const SALOON: CarForm = CarForm {
    name: "saloon",
    len: 4.88,
    wide: 1.84,
    head: 2.36,
    windows: ((1.64, 0.0), (4.3, -0.9)),
    bonnet: &[(0.0, 0.67), (0.06, 0.735), (0.3, 0.825), (0.8, 0.905), (1.3, 0.955), (1.55, 0.975), (2.0, 0.99), (3.6, 1.02), (4.1, 1.06), (4.5, 1.075), (4.78, 1.065), (4.88, 1.045)],
    roof: &[(1.2, 0.77), (1.52, 0.965), (1.95, 1.19), (2.3, 1.345), (2.48, 1.395), (2.8, 1.438), (3.15, 1.442), (3.55, 1.41), (3.95, 1.325), (4.3, 1.2), (4.6, 1.07), (4.85, 0.95)],
    tail: &[(0.18, 0.16), (0.26, 0.07), (0.36, 0.015), (0.5, 0.0), (0.7, 0.0), (0.82, 0.04), (0.95, 0.06), (1.04, 0.045), (1.1, 0.05)],
    shoulder: (0.78, 0.95),
    belt: (0.9, 1.02),
    axles: (0.97, 3.795),
    r: 0.335,
    hood: (1.565, 0.7),
    dome: 0.02,
    ..COMPACT
};

const ESTATE: CarForm = CarForm {
    name: "estate",
    len: 4.69,
    wide: 1.82,
    rails: true,
    head: 2.0,
    windows: ((1.38, 0.0), (4.22, -0.35)),
    bonnet: &[(0.0, 0.7), (0.06, 0.765), (0.25, 0.845), (0.6, 0.905), (1.0, 0.95), (1.3, 0.975), (1.7, 0.99), (4.69, 1.02)],
    roof: &[(0.96, 0.77), (1.26, 0.96), (1.62, 1.18), (1.98, 1.375), (2.12, 1.425), (2.4, 1.46), (2.8, 1.475), (3.6, 1.465), (4.1, 1.435), (4.45, 1.4), (4.7, 1.36)],
    tail: &[(0.18, 0.15), (0.26, 0.07), (0.36, 0.015), (0.5, 0.0), (0.66, 0.0), (0.78, 0.025), (0.95, 0.045), (1.04, 0.075), (1.22, 0.17), (1.36, 0.26), (1.46, 0.33)],
    axles: (0.9, 3.59),
    r: 0.322,
    hood: (1.305, 0.73),
    ..HATCH
};

const CROSSOVER: CarForm = CarForm {
    name: "crossover",
    len: 4.45,
    wide: 1.84,
    rails: true,
    head: 1.86,
    windows: ((1.3, 0.0), (3.85, -0.45)),
    bonnet: &[(0.0, 0.83), (0.06, 0.9), (0.25, 0.98), (0.6, 1.04), (1.0, 1.08), (1.2, 1.095), (1.6, 1.11), (4.45, 1.14)],
    roof: &[(0.85, 0.9), (1.15, 1.085), (1.5, 1.315), (1.84, 1.51), (1.98, 1.56), (2.3, 1.605), (2.75, 1.618), (3.3, 1.6), (3.8, 1.555), (4.1, 1.51), (4.45, 1.45)],
    nose: &[(0.2, 0.16), (0.28, 0.07), (0.38, 0.02), (0.5, 0.0), (0.7, 0.0), (0.82, 0.025), (0.9, 0.07), (0.98, 0.14)],
    tail: &[(0.22, 0.14), (0.3, 0.06), (0.42, 0.01), (0.6, 0.0), (0.8, 0.0), (0.95, 0.025), (1.08, 0.06), (1.2, 0.12), (1.4, 0.23), (1.52, 0.31), (1.6, 0.36)],
    shoulder: (0.9, 1.04),
    belt: (1.04, 1.14),
    lean: (0.06, 0.32, 0.2),
    axles: (0.9, 3.57),
    r: 0.345,
    gap: 0.045,
    flare: 0.018,
    scoop: 0.026,
    floor: 0.2,
    hood: (1.185, 0.865),
    dome: 0.026,
    ..HATCH
};

const SUV: CarForm = CarForm {
    name: "suv",
    len: 5.05,
    wide: 2.0,
    head: 1.97,
    windows: ((1.5, 0.0), (4.62, -0.2)),
    bonnet: &[(0.0, 0.97), (0.05, 1.04), (0.25, 1.095), (0.7, 1.135), (1.2, 1.165), (1.4, 1.175), (1.8, 1.18), (5.05, 1.2)],
    roof: &[(1.05, 0.98), (1.36, 1.17), (1.66, 1.41), (1.95, 1.62), (2.08, 1.675), (2.4, 1.73), (2.9, 1.755), (3.8, 1.75), (4.5, 1.715), (4.85, 1.68), (5.1, 1.64)],
    nose: &[(0.24, 0.12), (0.32, 0.05), (0.42, 0.01), (0.55, 0.0), (0.85, 0.0), (0.95, 0.02), (1.03, 0.06), (1.1, 0.12)],
    tail: &[(0.26, 0.11), (0.36, 0.03), (0.5, 0.0), (0.9, 0.0), (1.1, 0.02), (1.25, 0.05), (1.5, 0.13), (1.68, 0.2), (1.76, 0.24)],
    side: SLAB,
    shoulder: (1.02, 1.09),
    belt: (1.14, 1.19),
    plan: [(0.1, 1.0), (0.05, 0.8)],
    bow: (0.09, 0.05),
    corner: (0.14, 0.12),
    edge: 0.06,
    lean: (0.07, 0.24, 0.16),
    crown: (0.05, 0.04),
    rail: 0.14,
    axles: (0.93, 3.96),
    r: 0.395,
    gap: 0.05,
    flare: 0.02,
    floor: 0.27,
    hood: (1.385, 0.985),
    ..CROSSOVER
};

const PICKUP: CarForm = CarForm {
    name: "pickup",
    len: 5.36,
    wide: 1.94,
    rails: false,
    head: 2.0,
    windows: ((1.55, 0.0), (3.36, -0.05)),
    bonnet: &[(0.0, 1.0), (0.05, 1.07), (0.25, 1.12), (0.8, 1.155), (1.3, 1.18), (1.5, 1.19), (3.5, 1.2), (5.36, 1.21)],
    roof: &[(1.08, 0.98), (1.4, 1.18), (1.72, 1.44), (1.98, 1.635), (2.12, 1.7), (2.4, 1.76), (2.8, 1.775), (3.2, 1.765), (3.38, 1.73), (3.47, 1.6), (3.56, 1.27), (3.62, 1.0)],
    nose: &[(0.3, 0.14), (0.36, 0.06), (0.43, 0.0), (0.6, 0.0), (0.64, 0.04), (0.8, 0.045), (0.95, 0.06), (1.05, 0.09), (1.12, 0.14)],
    tail: &[(0.4, 0.06), (0.46, 0.0), (0.64, 0.0), (0.67, 0.055), (0.9, 0.06), (1.15, 0.06), (1.22, 0.07)],
    shoulder: (1.04, 1.1),
    belt: (1.15, 1.2),
    plan: [(0.09, 0.9), (0.02, 0.6)],
    bow: (0.07, 0.02),
    corner: (0.1, 0.06),
    edge: 0.06,
    lean: (0.08, 0.24, 0.16),
    boat: (0.03, 0.02),
    crown: (0.04, 0.04),
    axles: (0.93, 4.18),
    r: 0.4,
    gap: 0.075,
    flare: 0.026,
    floor: 0.32,
    hood: (1.435, 1.02),
    bed: Some((3.68, 5.27, 0.075)),
    ..SUV
};

const VAN: CarForm = CarForm {
    name: "van",
    len: 4.97,
    wide: 1.99,
    rails: false,
    head: 1.46,
    windows: ((0.98, 0.0), (1.98, 0.0)),
    bonnet: &[(0.0, 0.86), (0.06, 0.94), (0.25, 1.04), (0.5, 1.11), (0.75, 1.16), (1.0, 1.185), (1.4, 1.19), (4.97, 1.2)],
    roof: &[(0.5, 0.96), (0.8, 1.17), (1.15, 1.49), (1.43, 1.735), (1.56, 1.82), (1.85, 1.905), (2.2, 1.945), (3.0, 1.97), (4.3, 1.965), (4.95, 1.94)],
    nose: &[(0.2, 0.14), (0.28, 0.05), (0.36, 0.01), (0.5, 0.0), (0.66, 0.005), (0.8, 0.03), (0.92, 0.07), (1.0, 0.12)],
    tail: &[(0.25, 0.06), (0.36, 0.0), (0.55, 0.0), (0.6, 0.03), (0.9, 0.035), (1.2, 0.045), (1.6, 0.075), (1.95, 0.11)],
    side: &[(-1.0, 0.16), (-0.9, 0.07), (-0.8, 0.035), (-0.6, 0.012), (-0.3, 0.0), (-0.05, 0.0), (0.0, 0.0), (0.02, 0.012), (0.1, 0.022), (0.3, 0.045)],
    shoulder: (1.04, 1.1),
    belt: (1.1, 1.14),
    plan: [(0.13, 1.0), (0.03, 0.6)],
    bow: (0.14, 0.02),
    corner: (0.16, 0.06),
    lean: (0.045, 0.14, 0.07),
    boat: (0.02, 0.01),
    wrap: (0.22, 0.03),
    crown: (0.07, 0.035),
    rail: 0.16,
    axles: (0.93, 3.86),
    r: 0.335,
    gap: 0.05,
    flare: 0.014,
    scoop: 0.01,
    floor: 0.2,
    hood: (0.825, 0.9),
    dome: 0.012,
    ..SUV
};

const SMALLVAN: CarForm = CarForm {
    name: "smallvan",
    len: 4.4,
    wide: 1.85,
    head: 1.62,
    windows: ((1.1, 0.0), (4.1, -0.05)),
    bonnet: &[(0.0, 0.83), (0.06, 0.91), (0.25, 1.0), (0.55, 1.06), (0.85, 1.105), (1.05, 1.12), (4.4, 1.14)],
    roof: &[(0.64, 0.92), (0.94, 1.11), (1.3, 1.41), (1.58, 1.63), (1.72, 1.7), (2.0, 1.76), (2.4, 1.79), (3.2, 1.8), (4.0, 1.79), (4.4, 1.765)],
    tail: &[(0.22, 0.08), (0.34, 0.01), (0.5, 0.0), (0.7, 0.0), (0.75, 0.025), (1.0, 0.03), (1.15, 0.04), (1.5, 0.08), (1.78, 0.13)],
    shoulder: (0.98, 1.06),
    belt: (1.07, 1.12),
    axles: (0.87, 3.655),
    r: 0.322,
    lean: (0.05, 0.17, 0.1),
    hood: (0.975, 0.87),
    ..VAN
};

const MPV: CarForm = CarForm {
    name: "mpv",
    len: 4.53,
    wide: 1.83,
    rails: true,
    head: 1.66,
    windows: ((0.98, 0.0), (4.12, -0.35)),
    bonnet: &[(0.0, 0.74), (0.06, 0.82), (0.25, 0.925), (0.55, 1.005), (0.9, 1.06), (1.1, 1.08), (1.5, 1.09), (4.53, 1.1)],
    roof: &[(0.5, 0.84), (0.85, 1.06), (1.25, 1.3), (1.62, 1.49), (1.8, 1.555), (2.15, 1.62), (2.6, 1.648), (3.2, 1.64), (3.8, 1.6), (4.2, 1.555), (4.55, 1.5)],
    tail: &[(0.2, 0.12), (0.28, 0.05), (0.4, 0.01), (0.6, 0.0), (0.8, 0.0), (0.95, 0.025), (1.08, 0.05), (1.2, 0.09), (1.4, 0.18), (1.55, 0.26), (1.63, 0.31)],
    shoulder: (0.86, 0.98),
    belt: (0.99, 1.08),
    lean: (0.06, 0.27, 0.18),
    axles: (0.9, 3.69),
    r: 0.322,
    floor: 0.17,
    hood: (0.865, 0.79),
    ..HATCH
};

const MINIVAN: CarForm = CarForm {
    name: "minivan",
    len: 5.16,
    wide: 1.99,
    head: 2.03,
    windows: ((1.36, 0.0), (4.78, -0.3)),
    bonnet: &[(0.0, 0.8), (0.06, 0.87), (0.25, 0.96), (0.6, 1.03), (1.0, 1.08), (1.3, 1.105), (1.7, 1.12), (5.16, 1.14)],
    roof: &[(0.85, 0.9), (1.2, 1.09), (1.62, 1.34), (2.0, 1.545), (2.18, 1.61), (2.55, 1.675), (3.1, 1.71), (4.0, 1.71), (4.6, 1.685), (4.95, 1.655), (5.2, 1.62)],
    tail: &[(0.2, 0.12), (0.28, 0.05), (0.4, 0.01), (0.6, 0.0), (0.85, 0.0), (1.0, 0.025), (1.15, 0.05), (1.4, 0.14), (1.58, 0.22), (1.7, 0.28)],
    shoulder: (0.92, 1.03),
    belt: (1.03, 1.12),
    lean: (0.07, 0.25, 0.16),
    axles: (1.0, 4.0),
    r: 0.348,
    hood: (1.235, 0.83),
    ..MPV
};

const COUPE: CarForm = CarForm {
    name: "coupe",
    len: 4.6,
    wide: 1.88,
    head: 2.27,
    windows: ((1.74, 0.0), (3.72, -1.2)),
    bonnet: &[(0.0, 0.64), (0.06, 0.71), (0.3, 0.8), (0.8, 0.88), (1.4, 0.93), (1.65, 0.945), (2.0, 0.95), (3.4, 0.97), (3.9, 1.0), (4.3, 1.015), (4.5, 1.0), (4.6, 0.975)],
    roof: &[(1.3, 0.76), (1.62, 0.935), (1.98, 1.11), (2.3, 1.25), (2.48, 1.3), (2.75, 1.338), (3.0, 1.34), (3.35, 1.295), (3.75, 1.19), (4.1, 1.075), (4.4, 0.96)],
    nose: &[(0.14, 0.16), (0.2, 0.06), (0.27, 0.01), (0.38, 0.0), (0.5, 0.01), (0.6, 0.04), (0.67, 0.09), (0.74, 0.18)],
    tail: &[(0.18, 0.2), (0.26, 0.09), (0.36, 0.02), (0.5, 0.0), (0.7, 0.01), (0.82, 0.05), (0.92, 0.06), (0.99, 0.04), (1.05, 0.04)],
    shoulder: (0.74, 0.88),
    belt: (0.86, 0.95),
    plan: [(0.17, 1.2), (0.11, 1.0)],
    bow: (0.13, 0.1),
    lean: (0.09, 0.42, 0.3),
    boat: (0.04, 0.16),
    crown: (0.06, 0.05),
    axles: (0.88, 3.5),
    r: 0.336,
    gap: 0.026,
    flare: 0.028,
    scoop: 0.026,
    floor: 0.13,
    hood: (1.665, 0.665),
    dome: 0.03,
    ..COMPACT
};

const ELECTRIC: CarForm = CarForm {
    name: "electric",
    len: 4.5,
    wide: 1.85,
    head: 1.82,
    windows: ((1.12, 0.0), (3.85, -0.6)),
    bonnet: &[(0.0, 0.74), (0.06, 0.815), (0.25, 0.91), (0.55, 0.98), (0.9, 1.03), (1.1, 1.05), (1.5, 1.06), (4.5, 1.08)],
    roof: &[(0.6, 0.82), (0.95, 1.03), (1.4, 1.28), (1.78, 1.455), (1.96, 1.51), (2.35, 1.56), (2.75, 1.565), (3.3, 1.53), (3.8, 1.46), (4.12, 1.4), (4.5, 1.31)],
    tail: &[(0.2, 0.13), (0.28, 0.05), (0.4, 0.01), (0.56, 0.0), (0.74, 0.0), (0.88, 0.02), (1.0, 0.04), (1.1, 0.09), (1.3, 0.24), (1.42, 0.35), (1.52, 0.44)],
    shoulder: (0.84, 0.99),
    belt: (0.98, 1.08),
    axles: (0.84, 3.62),
    r: 0.352,
    gap: 0.034,
    flare: 0.016,
    scoop: 0.03,
    floor: 0.17,
    hood: (0.995, 0.79),
    dome: 0.01,
    ..HATCH
};

pub static CAR_FORMS: [CarForm; 16] = [CITY, SUPERMINI, OLDHATCH, HATCH, COMPACT, SALOON, ESTATE, CROSSOVER, SUV, PICKUP, VAN, SMALLVAN, MPV, MINIVAN, COUPE, ELECTRIC];

const FLEET: u32 = 40;

fn market(l: Land) -> &'static [(&'static str, u32)] {
    match l {
        Land::Us => &[("saloon", 24), ("pickup", 26), ("suv", 22), ("crossover", 20), ("compact", 6), ("minivan", 7), ("coupe", 6), ("hatch", 6), ("van", 4), ("electric", 5), ("oldhatch", 3)],
        Land::Gb => &[("supermini", 24), ("hatch", 20), ("crossover", 16), ("city", 12), ("estate", 8), ("compact", 8), ("smallvan", 5), ("van", 6), ("mpv", 5), ("coupe", 2), ("electric", 4), ("oldhatch", 5), ("suv", 3)],
        Land::Nl => &[("supermini", 20), ("hatch", 17), ("city", 18), ("crossover", 14), ("estate", 12), ("mpv", 5), ("smallvan", 4), ("van", 5), ("electric", 10), ("compact", 4), ("oldhatch", 4)],
        Land::Fr => &[("supermini", 28), ("hatch", 16), ("crossover", 14), ("city", 10), ("mpv", 8), ("smallvan", 9), ("van", 5), ("estate", 5), ("oldhatch", 6), ("electric", 5)],
        Land::De => &[("hatch", 20), ("estate", 17), ("supermini", 14), ("crossover", 14), ("compact", 10), ("mpv", 7), ("van", 6), ("city", 7), ("smallvan", 4), ("suv", 4), ("coupe", 2), ("electric", 5), ("oldhatch", 5)],
    }
}

pub fn car_stir(seed: u32, n: u32) -> u32 {
    let h = (seed ^ n.wrapping_mul(0x9e37_79b9)).wrapping_mul(0x85eb_ca6b);
    let h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

pub fn smax(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0);
    a.max(b) + h * h / (4.0 * k)
}

pub fn curve(pts: &[(f32, f32)], x: f32) -> f32 {
    let n = pts.len();
    let slope = |i: usize| (pts[i + 1].1 - pts[i].1) / (pts[i + 1].0 - pts[i].0);
    if x <= pts[0].0 {
        return pts[0].1 + slope(0) * (x - pts[0].0);
    }
    if x >= pts[n - 1].0 {
        return pts[n - 1].1 + slope(n - 2) * (x - pts[n - 1].0);
    }
    let i = (1..n).find(|&i| x < pts[i].0).map_or(n - 2, |i| i - 1);
    let tangent = |j: usize| {
        if j == 0 || j == n - 1 {
            return slope(j.min(n - 2));
        }
        let (a, b, p, q) = (slope(j - 1), slope(j), pts[j].0 - pts[j - 1].0, pts[j + 1].0 - pts[j].0);
        if a * b <= 0.0 { 0.0 } else { 3.0 * (p + q) / ((q * 2.0 + p) / a + (p * 2.0 + q) / b) }
    };
    let h = pts[i + 1].0 - pts[i].0;
    let t = (x - pts[i].0) / h;
    let (t2, t3) = (t * t, t * t * t);
    pts[i].1 * (2.0 * t3 - 3.0 * t2 + 1.0) + tangent(i) * h * (t3 - 2.0 * t2 + t) + pts[i + 1].1 * (3.0 * t2 - 2.0 * t3) + tangent(i + 1) * h * (t3 - t2)
}

fn graph(pts: &[(f32, f32)], x: f32) -> (f32, f32) {
    let d = (curve(pts, x + 0.01) - curve(pts, x - 0.01)) * 50.0;
    (curve(pts, x), 1.0 / (1.0 + d * d).sqrt())
}

pub struct CarCut {
    pub bowed: f32,
    pub side: f32,
    pub deck: f32,
    pub pillar: f32,
    pub roof: f32,
    pub cabin: f32,
    pub d: f32,
}

impl CarForm {
    pub fn high(&self) -> f32 {
        self.roof.iter().map(|p| p.1).fold(0.0, f32::max)
    }

    pub fn belt_at(&self, s: f32) -> f32 {
        self.belt.0 + (self.belt.1 - self.belt.0) * (s / self.len)
    }

    pub fn shoulder_at(&self, s: f32) -> f32 {
        self.shoulder.0 + (self.shoulder.1 - self.shoulder.0) * (s / self.len)
    }

    pub fn under(&self, s: f32) -> f32 {
        self.floor + 0.05 * (1.0 - s / 0.55).max(0.0).powi(2) + 0.1 * (1.0 - (self.len - s) / 0.7).max(0.0).powi(2)
    }

    pub fn sill_at(&self, s: f32) -> f32 {
        self.floor + 0.15 + 0.11 * (s / self.len)
    }

    pub fn x(&self, s: f32) -> f32 {
        self.len * 0.5 - s
    }

    pub fn arch(&self, s: f32, y: f32) -> f32 {
        (s - self.axles.0).hypot(y - self.r).min((s - self.axles.1).hypot(y - self.r)) - self.r - self.gap
    }

    pub fn cut(&self, s: f32, y: f32, z: f32) -> CarCut {
        let (z, hw) = (z.abs(), self.wide * 0.5);
        let end = |(inset, reach): (f32, f32), d: f32| inset * (1.0 - d / reach).clamp(0.0, 1.5).powf(2.2);
        let plan = end(self.plan[0], s) + end(self.plan[1], self.len - s);
        let arch = self.arch(s, y);
        let flare = self.flare * (1.0 - (arch / 0.24).clamp(0.0, 1.0)).powi(2) * ((y - 0.12) / 0.2).clamp(0.0, 1.0);
        let between = ((s - self.axles.0 - 0.4) / 0.3).clamp(0.0, 1.0) * ((self.axles.1 - 0.4 - s) / 0.3).clamp(0.0, 1.0);
        let rise = y - self.sill_at(s);
        let scoop = self.scoop * between * (-(rise / if rise > 0.0 { 0.14 } else { 0.06 }).powi(2)).exp();
        let side = (z - (hw - self.flare - plan - curve(self.side, y - self.shoulder_at(s)) + flare - scoop)) * 0.96;
        let q = z / hw;
        let (t, ct) = graph(self.bonnet, s);
        let lift = (1.0 - ((q - 0.43 - 0.1 * s) / 0.1).clamp(0.0, 1.0)) * ((self.hood.0 - 0.05 - s) * 4.0).clamp(0.0, 1.0);
        let deck = y - t + self.crown.0 * q * q - self.dome * lift * lift * (3.0 - 2.0 * lift);
        let nose = (curve(self.nose, y) + self.bow.0 * q.powf(2.4) - s) * 0.95;
        let tail = (s - self.len + curve(self.tail, y) + self.bow.1 * q.powf(2.4)) * 0.95;
        let low = self.under(s) - y;
        let ends = smax(smax(side, nose, self.corner.0), tail, self.corner.1);
        let lower = smax(smax(deck * ct, ends, self.edge), low, 0.06);
        let up = (y - self.belt_at(s)).max(0.0);
        let mid = self.len * 0.5;
        let k = ((s - mid) / 1.2 + 0.5).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        let gw = hw - self.lean.0 - plan * 0.6 - self.boat.0 * ((mid - s) / mid).max(0.0).powi(2) - self.boat.1 * ((s - mid) / mid).max(0.0).powi(2);
        let pillar = (z - gw + self.lean.1 * up + self.lean.2 * up * up) / (1.0 + self.lean.1 * self.lean.1).sqrt();
        let bowed = s + q * q * (self.wrap.1 * k - self.wrap.0 * (1.0 - k));
        let (r, cr) = graph(self.roof, bowed);
        let roof = (y - r + self.crown.1 * q * q) * cr;
        let cabin = smax(smax(smax(pillar, roof, self.rail), tail, 0.07), self.belt_at(s) - 0.12 - y, 0.02);
        let d = -smax(-lower, -cabin, 0.05);
        CarCut { bowed, side, deck, pillar, roof, cabin, d }
    }

    pub fn tyre(&self) -> f32 {
        (0.17 + self.wide * 0.028).min(0.27)
    }
}

fn fleet(country: &str) -> Vec<(usize, u32)> {
    let shares = market(land(country));
    let total: u32 = shares.iter().map(|s| s.1).sum();
    (0..FLEET).filter_map(|n| {
        let mut pick = (2 * n + 1) * total / (2 * FLEET);
        let name = shares.iter().find(|s| { let hit = pick < s.1; pick = pick.wrapping_sub(s.1); hit })?.0;
        Some((CAR_FORMS.iter().position(|f| f.name == name)?, car_stir(n, 21)))
    }).collect()
}

pub fn car_sized(country: &str, room: f32, seed: u32) -> (f32, f32) {
    let held: Vec<&CarForm> = fleet(country).into_iter().map(|k| &CAR_FORMS[k.0]).filter(|f| f.len <= room).collect();
    let f = held[car_stir(seed, 31) as usize % held.len()];
    (f.len, f.wide)
}

pub fn car_pick(country: &str, len: f32, wide: f32, seed: u32) -> (usize, u32) {
    let pool = fleet(country);
    if let Some(i) = CAR_FORMS.iter().position(|f| (f.len - len).abs() < 0.004 && (f.wide - wide).abs() < 0.004) {
        let looks: Vec<u32> = pool.iter().filter(|k| k.0 == i).map(|k| k.1).collect();
        return (i, looks.get(seed as usize % looks.len().max(1)).copied().unwrap_or(car_stir(seed % 4, 21)));
    }
    let fit = |i: usize| {
        let d = CAR_FORMS[i].len - len;
        if !(-1.05..=0.02).contains(&d) || CAR_FORMS[i].wide > wide + 0.08 { 0.0 } else { (-(d / 1.1) * (d / 1.1)).exp() }
    };
    let held: Vec<((usize, u32), f32)> = pool.into_iter().map(|k| (k, fit(k.0))).filter(|k| k.1 > 0.0).collect();
    let mut at = held.iter().map(|k| k.1).sum::<f32>() * (car_stir(seed, 31) % 10_000) as f32 / 10_000.0;
    held.iter().find(|k| { at -= k.1; at <= 0.0 }).map_or_else(|| ((0..CAR_FORMS.len()).min_by(|a, b| (CAR_FORMS[*a].len - len).abs().total_cmp(&(CAR_FORMS[*b].len - len).abs())).unwrap_or(0), seed), |k| k.0)
}

pub struct CarPose {
    pub height: f32,
    pub pitch: f32,
    pub roll: f32,
}

pub fn car_pose(map: &MapData, form: usize, at: Vec2, heading: Vec2) -> CarPose {
    let f = &CAR_FORMS[form];
    let high = |x: f32, t: f32| map.terrain_height(Vec2::new(at.x + heading.x * x - heading.y * t, at.y + heading.y * x + heading.x * t));
    let (a, b, w) = (f.x(f.axles.0), f.x(f.axles.1), f.wide * 0.4);
    let [fl, fr, bl, br] = [(a, w), (a, -w), (b, w), (b, -w)].map(|(x, t)| high(x, t));
    let pitch = ((fl + fr - bl - br) * 0.5 / (a - b)).clamp(-0.25, 0.25);
    CarPose { height: map.walking_height(at), pitch, roll: ((fl + bl - fr - br) / (4.0 * w)).clamp(-0.15, 0.15) }
}

struct Block {
    s: (f32, f32),
    z: (f32, f32),
    lo: f32,
    top: (f32, f32),
}

impl CarForm {
    fn span(&self, s: f32, z: f32) -> Option<(f32, f32)> {
        let inside = |k: &i32| self.cut(s, *k as f32 * 0.01, z).d < 0.0;
        let top = (12..=(self.high() * 100.0) as i32 + 4).rev().find(inside)?;
        Some(((12..top).find(inside).unwrap_or(top) as f32 * 0.01, top as f32 * 0.01 + 0.015))
    }

    fn blocks(&self) -> Vec<Block> {
        let ends = [0.005, 0.06, 0.16, 0.32, 0.55];
        let mut cuts: Vec<f32> = ends.iter().flat_map(|e| [*e, self.len - e]).chain((1..16).map(|i| 0.55 + (self.len - 1.1) * i as f32 / 16.0)).chain(self.bed.iter().flat_map(|b| [b.0, b.1])).collect();
        cuts.sort_by(f32::total_cmp);
        cuts.dedup_by(|a, b| *a - *b < 0.03);
        let mut out = Vec::new();
        let outer = |s: f32, y: f32| (0..=(self.wide * 50.0) as i32 + 4).rev().map(|k| k as f32 * 0.01).find(|z| self.cut(s, y, *z).d < 0.0);
        for c in cuts.windows(2) {
            let (s0, s1, mid) = (c[0], c[1], (c[0] + c[1]) * 0.5);
            let spans: Vec<(f32, (f32, f32))> = (0..=(self.wide * 50.0) as i32 + 4).rev().map(|k| k as f32 * 0.01).filter_map(|z| Some((z, self.span(mid, z)?))).collect();
            let Some(&(wide, _)) = spans.first() else { continue };
            let mut row = |z0: f32, z1: f32, at: f32, cap: f32| {
                let Some((lo, top)) = self.span(mid, at) else { return };
                let end = |s: f32| self.span(s, at).map_or(top, |v| v.1).min(cap);
                out.push(Block { s: (s0, s1), z: (z0, z1), lo: lo.max(self.floor) - 0.05, top: (end(s0), end(s1)) });
            };
            if let Some((_, _, inner)) = self.bed.filter(|b| b.0 < mid && mid < b.1) {
                let rail = self.wide * 0.5 - inner;
                row(rail, wide, (rail + wide) * 0.5, 9.0);
                row(0.0, rail, 0.0, spans[spans.len() - 1].1 .1 - BED_M);
                continue;
            }
            let mut last = (wide + STEP_M, -1.0);
            for &(z, (_, top)) in &spans {
                if last.0 - z >= STEP_M && top - last.1 >= STEP_M || z == 0.0 && top - last.1 > 0.01 {
                    row(0.0, z + 0.5 * STEP_M.min(wide - z), z, 9.0);
                    last = (z, top);
                }
            }
        }
        for s in [self.axles.0, self.axles.1] {
            let z = outer(s, self.r * 2.0 + self.gap + 0.03).unwrap_or(self.wide * 0.5) - 0.022;
            for (half, lo, hi) in [(self.r, self.r * 0.5, self.r * 1.5), (self.r * 0.82, self.r * 0.2, self.r * 1.8), (self.r * 0.4, 0.0, self.r * 2.0)] {
                out.push(Block { s: (s - half, s + half), z: (z - self.tyre(), z), lo, top: (hi, hi) });
            }
        }
        let door = self.windows.0 .0 + 0.1;
        let (y, tall) = (self.belt_at(door) + 0.065, if self.len > 5.0 { 0.091 } else { 0.07 });
        let z = outer(door, y - 0.075).unwrap_or(self.wide * 0.5) + 0.125;
        out.push(Block { s: (door - 0.08, door + 0.04), z: (z - 0.125, z + 0.105), lo: y - tall, top: (y + tall, y + tall) });
        if self.rails {
            let z = self.wide * 0.5 - self.lean.0 - 0.27;
            let (a, b) = (self.head + 0.25, self.len - 0.75);
            for k in 0..4 {
                let (s0, s1) = (a + (b - a) * k as f32 * 0.25, a + (b - a) * (k + 1) as f32 * 0.25);
                let [t0, t1] = [s0, s1].map(|s| self.span(s, z).map_or(0.0, |v| v.1));
                out.push(Block { s: (s0, s1), z: (z - 0.015, z + 0.015), lo: t0.min(t1) - 0.1, top: (t0 + 0.07, t1 + 0.07) });
            }
        }
        out
    }
}

const STEP_M: f32 = 0.035;
pub const BED_M: f32 = 0.48;

pub fn car_solids(map: &MapData, owner: Owner, c: Vec2, u: Vec2, (len, wid): (f32, f32), look: u32, out: &mut Vec<Solid>) {
    static BLOCKS: OnceLock<Vec<Vec<Block>>> = OnceLock::new();
    let form = car_pick(country(map), len, wid, look).0;
    let (f, pose) = (&CAR_FORMS[form], car_pose(map, form, c, u));
    let mut p = Parts { owner, c, u, base: pose.height, out };
    for b in &BLOCKS.get_or_init(|| CAR_FORMS.iter().map(CarForm::blocks).collect())[form] {
        let (x0, x1, half) = (f.x(b.s.1), f.x(b.s.0), (b.s.1 - b.s.0) * 0.5);
        let tall = (b.top.0 + b.top.1) * 0.5;
        let lean = -pose.pitch * (b.lo + tall) * 0.5;
        let whole = b.z.0 <= 0.0 && pose.roll.abs() < 0.02;
        for side in if whole { &[0.0][..] } else { &[-1.0, 1.0] } {
            let (t, w) = if whole { (0.0, b.z.1) } else { (side * (b.z.0 + b.z.1) * 0.5, (b.z.1 - b.z.0) * 0.5) };
            let rise = |x: f32| pose.pitch * x + pose.roll * t;
            p.ramp(((x0 + x1) * 0.5 + lean, t - pose.roll * (b.lo + tall) * 0.5), (half, w), b.lo + rise(x0).min(rise(x1)), (b.top.1 + rise(x0), b.top.0 + rise(x1)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solids_follow_the_body_of_every_car() {
        for f in &CAR_FORMS {
            let blocks = f.blocks();
            let solid = |s: f32, y: f32, z: f32| blocks.iter().any(|b| b.s.0 <= s && s <= b.s.1 && b.z.0 <= z && z <= b.z.1 && b.lo <= y && y <= b.top.0 + (b.top.1 - b.top.0) * (s - b.s.0) / (b.s.1 - b.s.0));
            let (mut missing, mut inside) = (0, 0);
            for i in 1..24 {
                for k in 0..10 {
                    let (s, z) = (f.len * i as f32 / 24.0, f.wide * 0.05 * k as f32);
                    let Some((lo, top)) = f.span(s, z).filter(|v| v.1 - v.0 > 0.2) else { continue };
                    inside += 1;
                    missing += !f.bed.is_some_and(|b| b.0 - 0.1 < s && s < b.1 + 0.1) as i32 * (!solid(s, top - 0.09, z) || solid(s, top + 0.12, z) || !solid(s, (lo + top) * 0.5, z)) as i32;
                }
            }
            assert!(missing * 16 < inside, "{} {missing} of {inside}, {} blocks", f.name, blocks.len());
            assert!(blocks.len() < 220, "{} {}", f.name, blocks.len());
        }
    }
}
