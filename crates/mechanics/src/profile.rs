use crate::tuning::tuning;
use crate::{bad, hash_fields, named};
use sim::core::hash::{Hasher, StateHash};
use sim::core::rng::Rng;
use sim::SimError;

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
        p.attrs.iter_mut().for_each(|a| *a = 0.3 + 0.4 * rng.unit_f32());
        p.skills.iter_mut().for_each(|s| *s = 0.3 * rng.unit_f32());
        p
    }

    pub fn attr(&self, a: Attr) -> f32 { self.attrs[a as usize] }
    pub fn skill(&self, s: Skill) -> f32 { self.skills[s as usize] }

    pub fn practise(&mut self, s: Skill, amount: f32) {
        let v = &mut self.skills[s as usize];
        *v += amount * (1.0 - *v);
        let a = &mut self.attrs[s.attr() as usize];
        *a += amount * tuning().profile.attr_share * (1.0 - *a);
    }

    pub fn credit(&mut self, domain: Domain, cred: f32) {
        let t = &tuning().profile;
        self.cred = (self.cred + cred).clamp(0.0, t.max_cred);
        if cred > 0.0 {
            self.xp[domain as usize] += 1.0;
            self.practise(domain.skill(), t.practice);
        }
    }

    pub fn can_lead(&self, domain: Domain) -> bool {
        let t = &tuning().profile;
        self.cred >= t.lead_cred && self.xp[domain as usize] >= t.lead_xp
    }

    pub fn can_run(&self, domain: Domain) -> bool {
        let t = &tuning().profile;
        self.cred >= t.initiative_cred && self.xp[domain as usize] >= t.initiative_xp
    }

    pub fn capacity_kg(&self, carry_kg: f32) -> f32 { carry_kg * (0.7 + 0.6 * self.attr(Attr::Strength)) }
    pub fn cargo_kg(&self) -> f32 { self.cargo.map_or(0.0, |c| c.1) }
    pub fn load(&self, carry_kg: f32) -> f32 { (self.cargo_kg() / self.capacity_kg(carry_kg).max(1e-3)).min(1.0) }
    pub fn load_speed(&self, carry_kg: f32) -> f32 { 1.0 - 0.35 * self.load(carry_kg) * (1.0 - 0.5 * self.skill(Skill::Hauling)) }
    pub fn noise_factor(&self) -> f32 { 1.0 - 0.5 * self.skill(Skill::Stealth) }
    pub fn bail_heat(&self) -> f32 { 0.3 + 0.6 * self.attr(Attr::Nerve) }

    pub fn check_carry(&self, cargo: Cargo, carry_kg: f32) -> Result<f32, SimError> {
        let cap = self.capacity_kg(carry_kg);
        match self.cargo {
            Some((c, _)) if c != cargo => bad(format!("you are already carrying {}", c.word())),
            Some((_, kg)) if kg + 1e-3 >= cap => bad("you cannot carry any more"),
            _ => Ok((cap - self.cargo_kg()).max(0.0)),
        }
    }
}

impl StateHash for Profile {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.attrs, self.skills, self.xp, self.cred, self.notoriety, self.given_kg, self.taken_kg, self.cargo.map(|(c, kg)| (c as u8, kg)));
    }
}
