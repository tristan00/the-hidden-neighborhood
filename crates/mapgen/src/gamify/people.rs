//! Who lives in each home: a household drawn from the country's census row (`census.rs`): its size, whether it has
//! children or someone over 65, each person's age, role and tendencies, its dogs and cats, and how many cars it keeps.
//!
//! * **Size** from the census distribution (5+ is 5 or 6). A household is a **senior** one (everyone 63 or over)
//!   with the chance that makes the share with someone 65+ match the census: mostly one- and two-person households;
//!   a few bigger ones have a grandparent living in.
//! * **Children** (under 18): in the share of non-senior households of two or more that matches the census row,
//!   weighted to bigger households (a two-person household with a child is a single parent). One adult in 18 % of
//!   families. Siblings are 1-4 years apart; parents 24-38 years older than the eldest.
//! * **Evidence on the lot** shifts the draw: a play set or trampoline the photo shows makes children likely.
//! * **Roles** follow age and household: under 18 a child (at school on school days; under 4 at home or at nursery);
//!   18-24 mostly students; 25-64 commuters, home workers, shift workers, or a carer at home where there is a child
//!   under 6 and another adult works; 65 and over retirees.
//! * **Tendencies** per person (`sim::humans::Tendencies`): watchful and territorial rise with age, children are curious,
//!   the share of free time in the garden by role, tidiness at random, chronotype about the role's habit (students
//!   late, retirees early).
//! * **Pets**: a dog with the census share (a second one in 20 % of dog homes), a cat likewise (a second in 35 %).
//! * **Cars**: none with the census share of car-free households (60 % of that for a house with its own drive or
//!   garage, 160 % for a flat); else one, and a second where two adults drive with the census share.

use sim::humans::{Role, Tendencies};

use super::census::Census;
use super::week::Stream;

/// What kind of home it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeKind {
    House,
    Terrace,
    Flat,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub age: u8,
    pub role: Role,
    pub tend: Tendencies,
    /// Holds a licence and drives the household's car if it has one.
    pub drives: bool,
}

#[derive(Clone, Debug)]
pub struct Makeup {
    pub members: Vec<Member>,
    pub dogs: u8,
    pub cats: u8,
    pub cars: u8,
    pub senior: bool,
}

/// What the lot shows that bears on who lives there.
#[derive(Clone, Copy, Debug, Default)]
pub struct LotHints {
    /// A play set or trampoline (photo).
    pub play: bool,
    /// Beds or raised beds (photo): someone gardens.
    pub beds: bool,
    /// A garage or driveway of its own.
    pub parking: bool,
}

fn pick_size(c: &Census, s: &mut Stream) -> usize {
    let r = s.next();
    let mut acc = 0.0;
    for (i, w) in c.size.iter().enumerate() {
        acc += w;
        if r < acc {
            return if i == 4 { if s.next() < 0.7 { 5 } else { 6 } } else { i + 1 };
        }
    }
    2
}

/// The chance a household of each size (1..5+) is a senior one, so that the census share with someone 65+ comes out.
fn senior_odds(c: &Census) -> [f32; 5] {
    let small = c.size[0] + c.size[1];
    // Bigger households: a grandparent living in, 8 % of them.
    let big = 0.08;
    let p = ((c.senior - big * (1.0 - small)) / small.max(0.05)).clamp(0.0, 0.92);
    [p, p, big, big, big]
}

/// The chance a non-senior household of each size has children, matching the census share overall.
fn child_odds(c: &Census) -> [f32; 5] {
    let base = [0.0f32, 0.12, 0.7, 0.92, 0.95];
    let senior = senior_odds(c);
    let reach: f32 = (0..5).map(|i| c.size[i] * (1.0 - senior[i]) * base[i]).sum::<f32>()
        + (2..5).map(|i| c.size[i] * senior[i] * base[i]).sum::<f32>();
    let k = if reach > 0.0 { c.children / reach } else { 1.0 };
    let mut out = [0.0; 5];
    for i in 0..5 {
        out[i] = (base[i] * k).clamp(0.0, 0.98);
    }
    out
}

fn jitter(s: &mut Stream, w: f32) -> f32 {
    (s.next() + s.next() - 1.0) * w
}

/// A person's tendencies from their age and role, `garden` the region's taste for gardening (1 = average).
pub fn tendencies(age: u8, role: Role, garden: f32, s: &mut Stream) -> Tendencies {
    let a = age as f32;
    let watchful = (0.3 + (a.min(80.0) / 80.0) * 0.4 + jitter(s, 0.2)).clamp(0.05, 0.95);
    let gardener_base = match role {
        Role::Retiree => 0.55,
        Role::HomeWorker | Role::Carer => 0.35,
        Role::Commuter => 0.25,
        Role::ShiftWorker => 0.2,
        Role::Student => 0.1,
        Role::Child => 0.12,
    };
    let gardener = (gardener_base * garden + jitter(s, 0.2)).clamp(0.02, 0.95);
    let territorial = (0.25 + 0.35 * gardener + if age >= 60 { 0.1 } else { 0.0 } + if age < 14 { -0.15 } else { 0.0 } + jitter(s, 0.2)).clamp(0.05, 0.95);
    let curious = ((if age < 14 { 0.75 } else if age < 25 { 0.55 } else { 0.45 }) + jitter(s, 0.2)).clamp(0.05, 0.95);
    let tidy = (0.5 + jitter(s, 0.35)).clamp(0.05, 0.95);
    let shift: f32 = match role {
        Role::Student => 50.0,
        Role::Retiree => -30.0,
        Role::Child => -10.0,
        _ => 0.0,
    };
    let chronotype_min = (shift + jitter(s, 45.0)).clamp(-90.0, 120.0) as i16;
    Tendencies { watchful, territorial, curious, gardener, tidy, chronotype_min }
}

/// Draw the household for a home.
pub fn draw(c: &Census, kind: HomeKind, hints: LotHints, force_senior: bool, garden: f32, s: &mut Stream) -> Makeup {
    let n = pick_size(c, s);
    let i = n.min(5) - 1;
    let senior = force_senior || s.next() < senior_odds(c)[i];
    let kids_p = if hints.play { 0.9f32.max(child_odds(c)[i]) } else { child_odds(c)[i] };
    let mut ages: Vec<u8> = Vec::new();
    let n = if force_senior { n.min(2) } else { n };
    if senior && n <= 2 {
        let a0 = 65 + s.pick(25) as u8;
        ages.push(a0);
        if n == 2 {
            ages.push((a0 as i32 + s.pick(9) as i32 - 4).clamp(60, 95) as u8);
        }
    } else {
        // A grandparent living in takes one place.
        let family = if senior { n - 1 } else { n };
        if senior {
            ages.push(68 + s.pick(22) as u8);
        }
        let children = n >= 2 && s.next() < kids_p;
        if children && family >= 2 {
            let mut adults = if family == 2 || s.next() < 0.18 { 1 } else { 2 };
            let mut kids = family - adults;
            if kids > 4 {
                adults += 1;
                kids -= 1;
            }
            let mut kid_ages: Vec<u8> = Vec::new();
            let mut a = s.pick(18) as i32;
            for _ in 0..kids {
                kid_ages.push(a.clamp(0, 17) as u8);
                a -= 1 + s.pick(4) as i32;
                if a < 0 {
                    a = (a + 17).max(0) % 18;
                }
            }
            let eldest = *kid_ages.iter().max().unwrap_or(&5) as i32;
            let parent = (eldest + 24 + s.pick(15) as i32).clamp(20, 62);
            ages.push(parent as u8);
            if adults >= 2 {
                ages.push((parent + s.pick(7) as i32 - 3).clamp(19, 64) as u8);
            }
            if adults >= 3 {
                ages.push(18 + s.pick(6) as u8);
            }
            ages.extend(kid_ages);
        } else if family >= 1 {
            // Adults only: a single person, a couple, a couple with grown children, flatmates.
            let a0 = if kind == HomeKind::Flat { 20 + s.pick(40) } else { 25 + s.pick(40) } as i32;
            ages.push(a0 as u8);
            for k in 1..family {
                if k == 1 {
                    ages.push((a0 + s.pick(7) as i32 - 3).clamp(19, 64) as u8);
                } else if a0 >= 42 {
                    ages.push(18 + s.pick(8) as u8);
                } else {
                    ages.push((a0 + s.pick(9) as i32 - 4).clamp(19, 40) as u8);
                }
            }
        }
    }
    if ages.is_empty() {
        ages.push(30 + s.pick(30) as u8);
    }
    let senior = ages.iter().any(|&a| a >= 65);
    // Roles.
    let youngest = ages.iter().copied().min().unwrap_or(30);
    let adults: Vec<usize> = (0..ages.len()).filter(|&k| ages[k] >= 18 && ages[k] < 65).collect();
    let mut roles: Vec<Role> = ages
        .iter()
        .map(|&a| {
            if a < 18 {
                Role::Child
            } else if a >= 65 {
                Role::Retiree
            } else if a < 25 && s.next() < 0.6 {
                Role::Student
            } else {
                let r = s.next();
                if r < 0.68 {
                    Role::Commuter
                } else if r < 0.85 {
                    Role::HomeWorker
                } else if r < 0.95 {
                    Role::ShiftWorker
                } else {
                    Role::Carer
                }
            }
        })
        .collect();
    // A little one at home and two working adults: one of them may stay home.
    if youngest < 6 && adults.len() >= 2 && s.next() < 0.35 {
        roles[adults[1]] = Role::Carer;
    }
    // A child under 18 is never home alone with nobody to do the school run in a house of students: the eldest adult
    // of a family is not a student.
    if ages.iter().any(|&a| a < 18) {
        if let Some(&k) = adults.first() {
            if roles[k] == Role::Student {
                roles[k] = Role::Commuter;
            }
        }
    }
    let members: Vec<Member> = ages
        .iter()
        .zip(&roles)
        .map(|(&age, &role)| {
            let mut tend = tendencies(age, role, garden, s);
            if hints.beds && age >= 30 {
                tend.gardener = (tend.gardener + 0.15).min(0.95);
            }
            let drives = (18..=85).contains(&age) && (role != Role::Student || s.next() < 0.3);
            Member { age, role, tend, drives }
        })
        .collect();
    let dogs = if s.next() < c.dogs { 1 + (s.next() < 0.2) as u8 } else { 0 };
    let cats = if s.next() < c.cats { 1 + (s.next() < 0.35) as u8 } else { 0 };
    let drivers = members.iter().filter(|m| m.drives).count();
    let no_car = c.no_car * if kind == HomeKind::Flat { 1.6 } else if hints.parking { 0.6 } else { 1.0 };
    let cars = if drivers == 0 || s.next() < no_car { 0 } else { 1 + (drivers >= 2 && s.next() < c.second_car) as u8 };
    Makeup { members, dogs, cats, cars, senior }
}

/// The region's taste for gardening (multiplies the gardener tendency).
pub fn garden_taste(region: &str) -> f32 {
    match region {
        "uk_ireland" => 1.25,
        "europe_central" => 1.1,
        "au_east" | "au_south" | "nz" => 1.05,
        _ => 1.0,
    }
}

/// The number of flats in a block (households living in it): one per 75 m2 of floor.
pub fn flats_in(footprint_m2: f32, storeys: u8) -> u32 {
    ((footprint_m2 * storeys.max(1) as f32 * 0.8 / 75.0).round() as u32).clamp(2, 60)
}

const FIRST: [&str; 48] = [
    "Pat", "Sam", "Alex", "Jo", "Chris", "Robin", "Lee", "Kim", "Morgan", "Jamie", "Terry", "Dana", "Leslie", "Casey", "Jordan", "Ashley", "Sandy", "Drew", "Avery", "Quinn", "Max", "Charlie", "Toni",
    "Noa", "Luca", "Mika", "Eli", "Sasha", "Ren", "Kai", "Nico", "Jules", "Billie", "Frankie", "Rowan", "Sky", "Harper", "Remy", "Ari", "Lou", "Mel", "Dee", "Bo", "Cam", "Fin", "Gabi", "Hal", "Indy",
];
const PETS: [&str; 16] = ["Biscuit", "Pepper", "Max", "Luna", "Bella", "Milo", "Coco", "Rocky", "Tilly", "Oscar", "Daisy", "Mochi", "Ziggy", "Nala", "Bruno", "Willow"];

pub fn person_name(k: usize) -> String {
    FIRST[k % FIRST.len()].to_string()
}

pub fn pet_name(k: usize) -> String {
    PETS[k % PETS.len()].to_string()
}
