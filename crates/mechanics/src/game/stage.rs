use crate::profile::{Attr, Cargo, Domain, Skill};
use crate::Play;
use sim::map::Vec2;

use super::Game;

impl Game {
    pub fn stage(&mut self, words: &str) -> Result<(), String> {
        let w: Vec<&str> = words.split_whitespace().collect();
        let f = |s: &str| s.parse::<f32>().map_err(|_| format!("'{s}' is not a number"));
        let n = |s: &str| s.parse::<u32>().map_err(|_| format!("'{s}' is not a whole number"));
        let p = self.rec.sim_mut_unlogged();
        let player = p.world().shared.player;
        let squad = |p: &Play, s: &str| n(s).and_then(|i| p.modules.squads.squad(i).map(|s| s.id).ok_or_else(|| format!("there is no squad {i}")));
        match w.as_slice() {
            ["teleport", x, y] => {
                let at = Vec2::new(f(x)?, f(y)?);
                let sh = &mut p.world_mut_unlogged().shared;
                let at = sh.movers.place(player, at)?;
                sh.bodies.get_mut(&player).expect("the player has a body").pos = at;
            }
            ["cred", v] => p.modules.squads.me.cred = f(v)?,
            ["xp", d, v] => p.modules.squads.me.xp[Domain::parse(d).ok_or("unknown domain")? as usize] = f(v)?,
            ["skill", k, v] => p.modules.squads.me.skills[Skill::parse(k).ok_or("unknown skill")? as usize] = f(v)?,
            ["attr", k, v] => p.modules.squads.me.attrs[Attr::parse(k).ok_or("unknown attribute")? as usize] = f(v)?,
            ["notoriety", v] => p.modules.squads.me.notoriety = f(v)?,
            ["cargo", k, v] => p.modules.squads.me.cargo = Some((Cargo::parse(k).ok_or("unknown cargo")?, f(v)?)),
            ["need", "hunger", v] => p.modules.survival.hunger = f(v)?,
            ["need", "thirst", v] => p.modules.survival.thirst = f(v)?,
            ["need", "health", v] => p.modules.survival.health = f(v)?,
            ["enlist", s] => {
                let id = squad(p, s)?;
                let sq = &mut p.modules.squads;
                sq.mine = Some(id);
                sq.squads[id as usize].members.push(player);
            }
            ["relation", a, b, v] => {
                let (a, b, v) = (squad(p, a)?, squad(p, b)?, f(v)?);
                p.modules.squads.relations.insert((a.min(b), a.max(b)), v);
            }
            ["ally", a, b] => {
                let (a, b) = (squad(p, a)?, squad(p, b)?);
                p.modules.squads.allies.push((a.min(b), a.max(b)));
            }
            ["stash", s, kg] => {
                let (id, kg) = (squad(p, s)?, f(kg)?);
                p.modules.squads.squads[id as usize].food_kg = kg;
            }
            ["map", s, h] => {
                let (id, h) = (squad(p, s)?, n(h)?);
                p.modules.squads.squads[id as usize].mapped.push(h);
            }
            ["scout", s, h] => {
                let (id, h) = (squad(p, s)?, n(h)?);
                p.modules.squads.squads[id as usize].scouted.push(h);
            }
            ["awareness", x, y, v] => p.modules.awareness.raise(Vec2::new(f(x)?, f(y)?), f(v)?),
            ["health", who, v] => p.modules.crew.animal_mut(crate::EntityId(n(who)?)).ok_or("no such animal")?.health = f(v)?,
            ["animal_cred", who, v] => p.modules.crew.animal_mut(crate::EntityId(n(who)?)).ok_or("no such animal")?.profile.cred = f(v)?,
            ["evict", h] => p.evict(n(h)? as usize)?,
            ["skip", hours] => p.skip_hours(f(hours)?),
            _ => return Err(format!("unknown staging '{words}'")),
        }
        self.staged = true;
        Ok(())
    }
}
