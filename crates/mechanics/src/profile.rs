use sim::core::hash::Hasher;
use sim::core::rng::Rng;

macro_rules! named {
    ($name:ident { $($var:ident => $word:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum $name { $($var),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn word(self) -> &'static str {
                match self { $($name::$var => $word),+ }
            }
            pub fn parse(s: &str) -> Option<$name> {
                $name::ALL.iter().copied().find(|v| v.word() == s)
            }
        }
    };
}
pub(crate) use named;

named!(Attr { Strength => "strength", Agility => "agility", Senses => "senses", Nerve => "nerve" });
named!(Skill { Foraging => "foraging", Stealth => "stealth", Scouting => "scouting", Sabotage => "sabotage", Hauling => "hauling", Leadership => "leadership", Fighting => "fighting" });
named!(Domain { Food => "food", Intel => "intel", Sabotage => "sabotage", Resource => "resource", Territory => "territory", Diplomacy => "diplomacy" });
named!(Cargo { Food => "food", Material => "material" });

impl Skill {
    fn attr(self) -> Attr {
        match self {
            Skill::Foraging | Skill::Scouting => Attr::Senses,
            Skill::Stealth => Attr::Agility,
            Skill::Hauling | Skill::Fighting => Attr::Strength,
            Skill::Sabotage | Skill::Leadership => Attr::Nerve,
        }
    }
}

impl Domain {
    pub fn skill(self) -> Skill {
        match self {
            Domain::Food => Skill::Foraging,
            Domain::Intel => Skill::Scouting,
            Domain::Sabotage => Skill::Sabotage,
            Domain::Resource => Skill::Hauling,
            Domain::Territory => Skill::Fighting,
            Domain::Diplomacy => Skill::Leadership,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Domain::Food => "Food acquisition",
            Domain::Intel => "Intelligence",
            Domain::Sabotage => "Sabotage",
            Domain::Resource => "Resource acquisition",
            Domain::Territory => "Territorial expansion",
            Domain::Diplomacy => "Diplomacy",
        }
    }
}

pub const MAX_CRED: f32 = 100.0;
pub const PRACTICE: f32 = 0.04;
pub const LEAD_CRED: f32 = 20.0;
pub const LEAD_XP: f32 = 3.0;
pub const INITIATIVE_CRED: f32 = 40.0;
pub const INITIATIVE_XP: f32 = 6.0;
pub const SQUAD_CRED: f32 = 70.0;
const ATTR_SHARE: f32 = 0.1;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Profile {
    pub attrs: [f32; 4],
    pub skills: [f32; 7],
    pub xp: [f32; 6],
    pub cred: f32,
    pub notoriety: f32,
    pub cargo: Option<(Cargo, f32)>,
    pub given_kg: f32,
    pub taken_kg: f32,
}

impl Profile {
    pub fn roll(rng: &mut Rng) -> Profile {
        let mut p = Profile::default();
        for a in &mut p.attrs {
            *a = 0.3 + 0.4 * rng.unit_f32();
        }
        for s in &mut p.skills {
            *s = 0.3 * rng.unit_f32();
        }
        p
    }

    pub fn attr(&self, a: Attr) -> f32 {
        self.attrs[a as usize]
    }

    pub fn skill(&self, s: Skill) -> f32 {
        self.skills[s as usize]
    }

    pub fn practise(&mut self, s: Skill, amount: f32) {
        let v = &mut self.skills[s as usize];
        *v += amount * (1.0 - *v);
        let a = &mut self.attrs[s.attr() as usize];
        *a += amount * ATTR_SHARE * (1.0 - *a);
    }

    pub fn credit(&mut self, domain: Domain, cred: f32) {
        self.cred = (self.cred + cred).clamp(0.0, MAX_CRED);
        if cred > 0.0 {
            self.xp[domain as usize] += 1.0;
            self.practise(domain.skill(), PRACTICE);
        }
    }

    pub fn can_lead(&self, domain: Domain) -> bool {
        self.cred >= LEAD_CRED && self.xp[domain as usize] >= LEAD_XP
    }

    pub fn can_run(&self, domain: Domain) -> bool {
        self.cred >= INITIATIVE_CRED && self.xp[domain as usize] >= INITIATIVE_XP
    }

    pub fn capacity_kg(&self, carry_kg: f32) -> f32 {
        carry_kg * (0.7 + 0.6 * self.attr(Attr::Strength))
    }

    pub fn cargo_kg(&self) -> f32 {
        self.cargo.map_or(0.0, |c| c.1)
    }

    pub fn load(&self, carry_kg: f32) -> f32 {
        (self.cargo_kg() / self.capacity_kg(carry_kg).max(1e-3)).min(1.0)
    }

    pub fn load_speed(&self, carry_kg: f32) -> f32 {
        1.0 - 0.35 * self.load(carry_kg) * (1.0 - 0.5 * self.skill(Skill::Hauling))
    }

    pub fn noise_factor(&self) -> f32 {
        1.0 - 0.5 * self.skill(Skill::Stealth)
    }

    pub fn bail_heat(&self) -> f32 {
        0.3 + 0.6 * self.attr(Attr::Nerve)
    }

    pub fn hash_into(&self, h: &mut Hasher) {
        for v in self.attrs.iter().chain(&self.skills).chain(&self.xp).chain(&[self.cred, self.notoriety, self.given_kg, self.taken_kg, self.cargo_kg()]) {
            h.write_f32(*v);
        }
        h.write_u8(self.cargo.map_or(255, |c| c.0 as u8));
    }
}
