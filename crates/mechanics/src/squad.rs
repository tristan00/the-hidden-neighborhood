use std::collections::{BTreeMap, BTreeSet};

use crate::core::{Event, EventKind, SimError};
use crate::crew::{self, dist, Activity, CrewState, Walk};
use crate::dens::DensState;
use crate::ops::{templates, OpsState};
use crate::profile::{named, Cargo, Domain, Profile, Skill, PRACTICE};
use crate::sabotage::{SabotageKind, SabotageState};
use crate::survival::{Rules, SurvivalState};
use crate::world::Shared;
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::core::rng::Rng;
use sim::humans::{HumansState, NoiseSource, Presence, NOTICE};
use sim::map::{MapData, PropKind, Vec2};
use sim::species::{species_db, Species, SpeciesDef};

pub const HQ_REACH_M: f32 = 4.0;
const FIND_M: f32 = 12.0;
pub const COLLECT_REACH_M: f32 = 3.0;
pub const RANGE_M: f32 = 150.0;
pub const PORTION_KG: f32 = 0.25;
pub const MEAL_KG: f32 = 0.2;
pub const MEAL_FILL: f32 = 0.35;
pub const FREE_MEALS_KG: f32 = 2.0;
pub const TASK_CRED: f32 = 3.0;
pub const FULL_CRED_M: f32 = 50.0;
pub const INDOOR_CRED: f32 = 2.0;
pub const INDOOR_NEEDS_CRED: f32 = 10.0;
pub const FAIL_CRED: f32 = 1.0;
pub const OBSERVE_M: f32 = 20.0;
pub const OBSERVE_TICKS: u32 = 400;
pub const TASKS_PER_DOMAIN: usize = 2;
const WORK_TICKS: u32 = 200;
const IDLE_TICKS: u64 = 600;
const PLAN_TICKS: u64 = 1200;
const OP_EVERY_TICKS: u64 = 18_000;
pub const WATCH_M: f32 = 4.0;
pub const HOLD_TICKS: u32 = 300;
const POINT_CELL_M: f32 = 60.0;
const HQ_GAP_M: f32 = 80.0;
const OP_HOUSE_M: f32 = 45.0;
const LONERS: usize = 4;
const TITLES: [&str; 8] = ["Alley", "Hedge", "Gutter", "Rooftop", "Compost", "Moonlight", "Backyard", "Culvert"];

named!(Rank { Independent => "independent", Member => "member", OperationLead => "operation leader", InitiativeLead => "initiative leader", SquadLead => "squad leader" });

pub fn def_of(species: Species) -> &'static SpeciesDef {
    species_db().get(species.data_id()).expect("every playable species is in species.ron")
}

pub fn profile_of<'a>(me: &'a mut Profile, crew: &'a mut CrewState, player: EntityId, who: EntityId) -> Option<&'a mut Profile> {
    if who == player {
        Some(me)
    } else {
        crew.animal_mut(who).map(|a| &mut a.profile)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Squad {
    pub id: u32,
    pub name: String,
    pub species: usize,
    pub hq: Vec2,
    pub leader: EntityId,
    pub leads: Vec<(Domain, EntityId)>,
    pub members: Vec<EntityId>,
    pub food_kg: f32,
    pub materials_kg: f32,
    pub scouted: Vec<u32>,
    pub mapped: Vec<u32>,
    pub taste: Vec<Domain>,
    pub quota: [u8; 6],
    pub duty: BTreeMap<EntityId, Domain>,
    pub outposts: Vec<Vec2>,
    pub next_op: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Loc {
    Source(u32),
    Point(u32),
}

impl Squad {
    pub fn is_live(&self) -> bool {
        !self.members.is_empty()
    }
    pub fn leads_domain(&self, who: EntityId) -> Option<Domain> {
        self.leads.iter().find(|(_, w)| *w == who).map(|(d, _)| *d)
    }
    pub fn runs(&self, who: EntityId, domain: Domain) -> bool {
        self.leader == who || self.leads_domain(who) == Some(domain)
    }
    pub fn rest_quality(&self) -> f32 {
        1.0 + (self.materials_kg / 10.0).min(0.4)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Forage { source: u32 },
    Observe { household: u32 },
    Sabotage { kind: SabotageKind, household: u32 },
    Gather { prop: u32 },
    Watch { point: u32 },
    Claim { source: u32 },
    Envoy { squad: u32 },
    Recruit { who: EntityId },
    Survey { household: u32 },
    Larder { household: u32 },
}

impl TaskKind {
    pub fn domain(self) -> Domain {
        match self {
            TaskKind::Forage { .. } | TaskKind::Larder { .. } => Domain::Food,
            TaskKind::Observe { .. } | TaskKind::Survey { .. } => Domain::Intel,
            TaskKind::Sabotage { .. } => Domain::Sabotage,
            TaskKind::Gather { .. } => Domain::Resource,
            TaskKind::Watch { .. } | TaskKind::Claim { .. } => Domain::Territory,
            TaskKind::Envoy { .. } | TaskKind::Recruit { .. } => Domain::Diplomacy,
        }
    }
    fn cargo(self) -> Option<Cargo> {
        match self {
            TaskKind::Forage { .. } | TaskKind::Larder { .. } => Some(Cargo::Food),
            TaskKind::Gather { .. } => Some(Cargo::Material),
            _ => None,
        }
    }
    pub fn indoors(self) -> Option<u32> {
        match self {
            TaskKind::Survey { household } | TaskKind::Larder { household } => Some(household),
            TaskKind::Sabotage { kind, household } if kind.indoor() => Some(household),
            _ => None,
        }
    }
    fn hash_into(self, h: &mut Hasher) {
        let (code, a, b) = match self {
            TaskKind::Forage { source } => (0, source, 0),
            TaskKind::Observe { household } => (1, household, 0),
            TaskKind::Sabotage { kind, household } => (2, household, kind.code() as u32),
            TaskKind::Gather { prop } => (3, prop, 0),
            TaskKind::Watch { point } => (4, point, 0),
            TaskKind::Claim { source } => (5, source, 0),
            TaskKind::Envoy { squad } => (6, squad, 0),
            TaskKind::Recruit { who } => (7, who.0, 0),
            TaskKind::Survey { household } => (8, household, 0),
            TaskKind::Larder { household } => (9, household, 0),
        };
        h.write_u8(code);
        h.write_u32(a);
        h.write_u32(b);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: u32,
    pub squad: u32,
    pub kind: TaskKind,
    pub place: Vec2,
    pub who: Option<EntityId>,
    pub progress: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum JobPhase {
    Out,
    Work(u32),
    Back,
}

#[derive(Clone, Debug, PartialEq)]
struct Job {
    who: EntityId,
    task: u32,
    to: Vec2,
    phase: JobPhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskFail {
    Dropped,
    Expired,
    Scared,
    NothingThere,
    Unreachable,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SquadEvent {
    Joined { squad: u32 },
    Found { squad: u32 },
    Left { squad: u32 },
    TaskTaken { task: u32, who: EntityId },
    TaskDone { task: u32, who: EntityId, domain: Domain },
    TaskFailed { task: u32, who: EntityId, why: TaskFail },
    Collected { cargo: Cargo, kg: f32 },
    Deposited { who: EntityId, cargo: Cargo, kg: f32 },
    AteStash { kg: f32, overdrawn: bool },
    AteCargo { kg: f32 },
    Scouted { squad: u32, household: u32 },
    CanLead { domain: Domain },
    TaskPosted { task: u32, by: EntityId },
    TaskCancelled { task: u32 },
    InitiativeLed { squad: u32, domain: Domain, who: EntityId },
    SquadLed { squad: u32, who: EntityId },
    Allocated { who: EntityId, domain: Domain },
    Fed { who: EntityId },
    Recruited { who: EntityId, squad: u32 },
    RecruitRefused { who: EntityId },
    Deserted { who: EntityId, squad: u32 },
    Held { squad: u32, loc: Loc },
    Gifted { from: u32, to: u32, kg: f32 },
    Relation { a: u32, b: u32, now: f32 },
    Allied { a: u32, b: u32 },
    Absorbed { into: u32, from: u32 },
}

#[derive(Clone, Debug)]
pub struct SquadsState {
    pub squads: Vec<Squad>,
    pub tasks: Vec<Task>,
    pub me: Profile,
    pub mine: Option<u32>,
    pub task: Option<u32>,
    pub bonds: BTreeMap<(EntityId, EntityId), f32>,
    pub relations: BTreeMap<(u32, u32), f32>,
    pub allies: Vec<(u32, u32)>,
    pub points: Vec<Vec2>,
    pub holds: BTreeMap<Loc, (u32, u32)>,
    pub influence: BTreeMap<(i32, i32), (u32, f32)>,
    pub ways: Option<Vec<Vec<u16>>>,
    pub known: BTreeSet<u32>,
    pub(crate) day: u32,
    jobs: Vec<Job>,
    next_task: u32,
    night: u32,
    pub(crate) rng: Rng,
}

impl Default for SquadsState {
    fn default() -> Self {
        SquadsState {
            squads: Vec::new(),
            tasks: Vec::new(),
            me: Profile::default(),
            mine: None,
            task: None,
            bonds: BTreeMap::new(),
            relations: BTreeMap::new(),
            allies: Vec::new(),
            points: Vec::new(),
            holds: BTreeMap::new(),
            influence: BTreeMap::new(),
            ways: None,
            known: BTreeSet::new(),
            day: 0,
            jobs: Vec::new(),
            next_task: 0,
            night: 0,
            rng: Rng::new(0),
        }
    }
}

impl StateHash for SquadsState {
    fn hash_into(&self, h: &mut Hasher) {
        let hv = |h: &mut Hasher, v: Vec2| {
            h.write_f32(v.x);
            h.write_f32(v.y);
        };
        h.write_u64(self.squads.len() as u64);
        for s in &self.squads {
            h.write_bytes(s.name.as_bytes());
            h.write_u64(s.species as u64);
            hv(h, s.hq);
            s.leader.hash_into(h);
            for (d, w) in &s.leads {
                h.write_u8(*d as u8);
                w.hash_into(h);
            }
            h.write_u64(s.members.len() as u64);
            for m in &s.members {
                m.hash_into(h);
            }
            h.write_f32(s.food_kg);
            h.write_f32(s.materials_kg);
            h.write_u64(s.mapped.len() as u64);
            h.write_u64(s.scouted.len() as u64);
            for x in &s.scouted {
                h.write_u32(*x);
            }
            h.write_bytes(&s.quota);
            for (w, d) in &s.duty {
                w.hash_into(h);
                h.write_u8(*d as u8);
            }
            h.write_u64(s.outposts.len() as u64);
            h.write_u64(s.next_op);
        }
        h.write_u64(self.bonds.len() as u64);
        for ((a, b), v) in &self.bonds {
            a.hash_into(h);
            b.hash_into(h);
            h.write_f32(*v);
        }
        for ((a, b), v) in &self.relations {
            h.write_u32(*a);
            h.write_u32(*b);
            h.write_f32(*v);
        }
        h.write_u64(self.allies.len() as u64);
        for (loc, (squad, day)) in &self.holds {
            let (kind, i) = match loc {
                Loc::Source(i) => (0, *i),
                Loc::Point(i) => (1, *i),
            };
            h.write_u8(kind);
            h.write_u32(i);
            h.write_u32(*squad);
            h.write_u32(*day);
        }
        h.write_u32(self.day);
        h.write_u64(self.tasks.len() as u64);
        for t in &self.tasks {
            h.write_u32(t.id);
            h.write_u32(t.squad);
            t.kind.hash_into(h);
            hv(h, t.place);
            h.write_u32(t.who.map_or(u32::MAX, |w| w.0));
            h.write_u32(t.progress);
        }
        self.me.hash_into(h);
        for s in &self.known {
            h.write_u32(*s);
        }
        h.write_u32(self.mine.unwrap_or(u32::MAX));
        h.write_u32(self.task.unwrap_or(u32::MAX));
        h.write_u64(self.jobs.len() as u64);
        for j in &self.jobs {
            j.who.hash_into(h);
            h.write_u32(j.task);
            hv(h, j.to);
            match j.phase {
                JobPhase::Out => h.write_u32(u32::MAX),
                JobPhase::Work(n) => h.write_u32(n),
                JobPhase::Back => h.write_u32(u32::MAX - 1),
            }
        }
        h.write_u32(self.next_task);
        h.write_u32(self.night);
        self.rng.hash_into(h);
    }
}

fn push(shared: &mut Shared, e: SquadEvent) {
    let tick = shared.tick;
    shared.journal.push(Event { tick, kind: EventKind::Squad(e) });
}

fn bad<T>(m: impl Into<String>) -> Result<T, SimError> {
    Err(SimError::InvalidCommand(m.into()))
}

fn pick<T: Copy>(rng: &mut Rng, mut near: Vec<(T, f32)>, keep: usize) -> Option<T> {
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    near.truncate(keep);
    (!near.is_empty()).then(|| near[rng.below(near.len() as u32) as usize].0)
}

pub struct Cx<'a, 'b> {
    pub shared: &'a mut Shared<'b>,
    pub map: &'a MapData,
    pub crew: &'a mut CrewState,
    pub humans: &'a mut HumansState,
    pub survival: &'a mut SurvivalState,
    pub sabotage: &'a mut SabotageState,
    pub dens: &'a mut DensState,
    pub ops: &'a mut OpsState,
    pub rules: &'a Rules,
}

impl SquadsState {
    pub fn populate(map: &MapData, seed: u64, shared: &mut Shared, crew: &mut CrewState, grid: &sim::humans::grid::WalkGrid) -> SquadsState {
        let db = species_db();
        let mut rng = Rng::new(seed ^ 0x5C0A_D000_0000_0007);
        let mut kinds: Vec<usize> = db.species.iter().enumerate().filter(|(_, d)| d.lives_in(&crew.region)).map(|(i, _)| i).collect();
        for i in (1..kinds.len()).rev() {
            kinds.swap(i, rng.below(i as u32 + 1) as usize);
        }
        let want = ((map.width * map.height / 62_500.0).round() as usize).clamp(3, 8).min(kinds.len());
        let mut state = SquadsState { rng, me: Profile::roll(&mut Rng::new(seed ^ 0x5E1F_0000_0000_0011)), ..SquadsState::default() };
        for (k, &species) in kinds.iter().enumerate().take(want + LONERS) {
            let def = &db.species[species];
            let cands: Vec<Vec2> = def.shelters.iter().flat_map(|s| crew::shelter_points(map, *s)).collect();
            let clear = |p: Vec2, squads: &[Squad]| squads.iter().map(|s| dist(s.hq, p)).fold(f32::MAX, f32::min);
            let mut home = map.spawn;
            for _ in 0..40 {
                if cands.is_empty() {
                    break;
                }
                let p = cands[state.rng.below(cands.len() as u32) as usize];
                if clear(p, &state.squads) > clear(home, &state.squads) || home == map.spawn {
                    home = p;
                }
                if clear(home, &state.squads) >= HQ_GAP_M {
                    break;
                }
            }
            let home = crew::public_near(grid, home, 40.0).unwrap_or_else(|| crew::walkable_near(map, home));
            if k >= want {
                crew.spawn(shared, map, species, home, None);
                continue;
            }
            let id = state.squads.len() as u32;
            let mut taste: Vec<Domain> = Domain::ALL[1..].to_vec();
            for i in (1..taste.len()).rev() {
                taste.swap(i, state.rng.below(i as u32 + 1) as usize);
            }
            taste.insert(0, Domain::Food);
            let mut members: Vec<EntityId> = (0..4 + state.rng.below(3)).map(|_| crew.spawn(shared, map, species, home, Some(id))).collect();
            for (i, m) in members.iter().enumerate() {
                crew.animal_mut(*m).expect("just spawned").profile.cred = if i == 0 { 60.0 } else { 5.0 + 35.0 * state.rng.unit_f32() };
            }
            members.sort_by(|a, b| crew.animal(*b).map(|x| x.profile.cred).partial_cmp(&crew.animal(*a).map(|x| x.profile.cred)).expect("finite cred"));
            state.squads.push(Squad {
                id,
                name: format!("{} {}s", TITLES[id as usize % TITLES.len()], def.name),
                species,
                hq: home,
                leader: members[0],
                leads: Vec::new(),
                taste,
                quota: [0; 6],
                duty: BTreeMap::new(),
                outposts: Vec::new(),
                next_op: 0,
                members,
                food_kg: 1.0 + 2.0 * state.rng.unit_f32(),
                materials_kg: 0.0,
                scouted: Vec::new(),
                mapped: Vec::new(),
            });
        }
        for a in 0..state.squads.len() as u32 {
            for b in a + 1..state.squads.len() as u32 {
                let v = 0.4 * state.rng.unit_f32() - 0.2;
                state.relations.insert((a, b), v);
            }
        }
        let cells = ((map.width / POINT_CELL_M).ceil() as u32, (map.height / POINT_CELL_M).ceil() as u32);
        for cy in 0..cells.1 {
            for cx in 0..cells.0 {
                let c = Vec2::new((cx as f32 + 0.5) * POINT_CELL_M, (cy as f32 + 0.5) * POINT_CELL_M);
                let tall = map.props.iter().filter(|p| matches!(p.kind, PropKind::Tree | PropKind::Streetlamp)).map(|p| p.pos).filter(|p| dist(*p, c) <= POINT_CELL_M / 2.0);
                if let Some(p) = tall.min_by(|a, b| dist(*a, c).total_cmp(&dist(*b, c))).and_then(|p| crew::public_near(grid, p, 8.0)) {
                    state.points.push(p);
                }
            }
        }
        state
    }

    pub fn found(&mut self, shared: &sim::Shared, hq: Vec2, species: usize) -> u32 {
        let id = self.squads.len() as u32;
        let leads = Domain::ALL.iter().map(|d| (*d, shared.player)).collect();
        self.squads.push(Squad { id, name: "Your squad".into(), species, hq, leader: shared.player, leads, members: vec![shared.player], food_kg: 0.0, materials_kg: 0.0, scouted: Vec::new(), mapped: Vec::new(), taste: Domain::ALL.to_vec(), quota: [0; 6], duty: BTreeMap::new(), outposts: Vec::new(), next_op: 0 });
        self.mine = Some(id);
        id
    }

    pub fn squad(&self, id: u32) -> Option<&Squad> {
        self.squads.get(id as usize)
    }

    pub fn my_squad(&self) -> Option<&Squad> {
        self.mine.and_then(|id| self.squad(id))
    }

    pub fn way(&self, map: &MapData, humans: &HumansState, household: usize) -> (Vec<u16>, Vec<u16>) {
        let rooms = self.ways.as_ref().and_then(|w| w.get(household)).cloned().unwrap_or_default();
        let it = humans.households.get(household).and_then(|h| map.interior_of(h.building));
        let within = |st: &sim::map::Stash| it.is_some_and(|it| rooms.iter().any(|r| it.rooms[*r as usize].level == st.level && sim::map::point_in_polygon(st.pos, &it.rooms[*r as usize].outline)));
        let loot = it.map_or(Vec::new(), |it| (0..it.stashes.len()).filter(|k| crate::indoors::holds(it.stashes[*k].kind) > 0.0 && within(&it.stashes[*k])).map(|k| k as u16).collect());
        (rooms, loot)
    }

    pub fn loot(&mut self, household: Option<u32>) {
        if let Some(t) = self.task.and_then(|id| self.tasks.iter_mut().find(|t| t.id == id)).filter(|t| matches!(t.kind, TaskKind::Larder { household: h } if Some(h) == household)) {
            t.progress += 1;
        }
    }

    pub fn left_house(&mut self, shared: &mut Shared, crew: &mut CrewState, household: u32, surveyed: bool) -> Option<u32> {
        let done = |t: &&Task| t.kind == (TaskKind::Survey { household }) && surveyed || t.kind == (TaskKind::Sabotage { kind: SabotageKind::Ransack, household }) && t.progress > 0;
        if let Some(id) = self.my_task().filter(done).map(|t| t.id) {
            self.complete_task(shared, crew, id);
        }
        let squad = self.mine.filter(|s| surveyed && !self.squads[*s as usize].mapped.contains(&household))?;
        self.squads[squad as usize].mapped.push(household);
        Some(squad)
    }

    pub fn caught_indoors(&mut self, shared: &mut Shared) {
        if let Some(id) = self.my_task().filter(|t| t.kind.indoors().is_some()).map(|t| t.id) {
            self.fail(shared, id, TaskFail::Scared, true);
        }
    }

    pub fn seen_indoors(&mut self, shared: &mut Shared, household: u32) {
        if let Some(id) = self.my_task().filter(|t| t.kind == (TaskKind::Survey { household })).map(|t| t.id) {
            self.fail(shared, id, TaskFail::Scared, true);
        }
    }

    pub fn my_task(&self) -> Option<&Task> {
        self.task.and_then(|id| self.tasks.iter().find(|t| t.id == id))
    }

    pub fn has_job(&self, who: EntityId) -> bool {
        self.jobs.iter().any(|j| j.who == who)
    }

    fn learn(&mut self, shared: &mut Shared, squad: u32) {
        if self.known.insert(squad) {
            push(shared, SquadEvent::Found { squad });
        }
    }

    pub fn squad_at(&self, pos: Vec2) -> Option<&Squad> {
        self.squads.iter().filter(|s| s.is_live() && dist(s.hq, pos) <= HQ_REACH_M).min_by(|a, b| dist(a.hq, pos).total_cmp(&dist(b.hq, pos)))
    }

    pub fn at_own_hq(&self, shared: &sim::Shared) -> bool {
        self.my_squad().is_some_and(|s| std::iter::once(&s.hq).chain(&s.outposts).any(|h| dist(*h, shared.bodies[&shared.player].pos) <= HQ_REACH_M))
    }

    pub fn rank(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId) -> Rank {
        let (squad, profile) = if who == shared.player {
            (self.mine, &self.me)
        } else {
            match crew.animal(who) {
                Some(a) => (a.squad, &a.profile),
                None => return Rank::Independent,
            }
        };
        match squad.and_then(|id| self.squad(id)) {
            None => Rank::Independent,
            Some(s) if s.leader == who => Rank::SquadLead,
            Some(s) if s.leads.iter().any(|(_, w)| *w == who) => Rank::InitiativeLead,
            Some(_) if Domain::ALL.iter().any(|d| profile.can_lead(*d)) => Rank::OperationLead,
            Some(_) => Rank::Member,
        }
    }

    pub fn can_order(&self, shared: &sim::Shared, crew: &CrewState, ops: &OpsState, who: EntityId) -> bool {
        let mate = self.mine.is_some() && crew.animal(who).is_some_and(|a| a.squad == self.mine);
        mate && (ops.leads(shared.player, who) || self.rank(shared, crew, shared.player) > self.rank(shared, crew, who))
    }

    pub fn stash(&mut self, squad: u32, cargo: Cargo, kg: f32) {
        let s = &mut self.squads[squad as usize];
        match cargo {
            Cargo::Food => s.food_kg += kg,
            Cargo::Material => s.materials_kg += kg,
        }
    }

    pub fn check_join(&self, shared: &sim::Shared) -> Result<u32, SimError> {
        if self.mine.is_some() {
            return bad("you already belong to a squad");
        }
        match self.squad_at(shared.bodies[&shared.player].pos) {
            Some(s) => Ok(s.id),
            None => bad("there is no squad headquarters here"),
        }
    }

    pub fn join(&mut self, shared: &mut Shared) -> Result<(), SimError> {
        let squad = self.check_join(shared)?;
        self.mine = Some(squad);
        self.squads[squad as usize].members.push(shared.player);
        self.me.cred = 0.0;
        push(shared, SquadEvent::Joined { squad });
        Ok(())
    }

    pub fn check_leave(&self) -> Result<u32, SimError> {
        self.mine.map_or_else(|| bad("you are not in a squad"), Ok)
    }

    pub fn leave(&mut self, shared: &mut Shared) -> Result<(), SimError> {
        let squad = self.check_leave()?;
        if self.task.is_some() {
            self.drop_task(shared)?;
        }
        self.squads[squad as usize].members.retain(|m| *m != shared.player);
        self.mine = None;
        self.me = Profile { cred: 0.0, given_kg: 0.0, taken_kg: 0.0, ..self.me.clone() };
        push(shared, SquadEvent::Left { squad });
        Ok(())
    }

    pub fn check_take(&self, shared: &sim::Shared, id: u32) -> Result<(), SimError> {
        if self.task.is_some() {
            return bad("finish or drop your current task first");
        }
        if !self.at_own_hq(shared) {
            return bad("tasks are handed out at your squad's headquarters");
        }
        match self.tasks.iter().find(|t| t.id == id) {
            Some(t) if t.kind.indoors().is_some() && self.me.cred < INDOOR_NEEDS_CRED => bad(format!("the squad gives house jobs to members with {INDOOR_NEEDS_CRED:.0} cred or more")),
            Some(t) if Some(t.squad) == self.mine && t.who.is_none() => Ok(()),
            _ => bad(format!("task {id} is not open")),
        }
    }

    pub fn take(&mut self, shared: &mut Shared, id: u32) -> Result<(), SimError> {
        self.check_take(shared, id)?;
        let who = shared.player;
        self.tasks.iter_mut().find(|t| t.id == id).expect("checked").who = Some(who);
        self.task = Some(id);
        push(shared, SquadEvent::TaskTaken { task: id, who });
        Ok(())
    }

    pub fn check_drop(&self) -> Result<u32, SimError> {
        self.task.map_or_else(|| bad("you have no task"), Ok)
    }

    pub fn drop_task(&mut self, shared: &mut Shared) -> Result<(), SimError> {
        let id = self.check_drop()?;
        self.fail(shared, id, TaskFail::Dropped, true);
        Ok(())
    }

    fn fail(&mut self, shared: &mut Shared, id: u32, why: TaskFail, reopen: bool) {
        let Some(i) = self.tasks.iter().position(|t| t.id == id) else { return };
        let Some(who) = self.tasks[i].who.take() else { return };
        self.tasks[i].progress = 0;
        if !reopen {
            self.tasks.remove(i);
        }
        if who == shared.player {
            self.task = None;
            self.me.cred = (self.me.cred - FAIL_CRED).max(0.0);
        }
        self.jobs.retain(|j| j.task != id);
        push(shared, SquadEvent::TaskFailed { task: id, who, why });
    }

    pub(crate) fn complete_task(&mut self, shared: &mut Shared, crew: &mut CrewState, id: u32) {
        let Some(i) = self.tasks.iter().position(|t| t.id == id) else { return };
        let t = self.tasks.remove(i);
        let Some(who) = t.who else { return };
        let domain = t.kind.domain();
        let player = shared.player;
        if who == player {
            self.task = None;
        }
        let effort = (dist(t.place, self.squads[t.squad as usize].hq) / FULL_CRED_M).clamp(0.2, 1.5) * if t.kind.indoors().is_some() { INDOOR_CRED } else { 1.0 };
        if let Some(p) = profile_of(&mut self.me, crew, player, who) {
            let could = p.can_lead(domain);
            p.credit(domain, TASK_CRED * effort);
            if who == player && !could && p.can_lead(domain) {
                push(shared, SquadEvent::CanLead { domain });
            }
        }
        push(shared, SquadEvent::TaskDone { task: id, who, domain });
        if domain == Domain::Intel && self.mine == Some(t.squad) {
            let hq = self.squads[t.squad as usize].hq;
            let next = self.squads.iter().filter(|s| s.is_live() && !self.known.contains(&s.id)).min_by(|a, b| dist(a.hq, hq).total_cmp(&dist(b.hq, hq))).map(|s| s.id);
            if let Some(next) = next {
                self.learn(shared, next);
            }
        }
    }

    fn collect_target(&self, shared: &sim::Shared, map: &MapData, survival: &SurvivalState, rules: &Rules) -> Result<(Cargo, Option<usize>), SimError> {
        let pos = shared.bodies[&shared.player].pos;
        let near_prop = |prop: u32| map.props.get(prop as usize).is_some_and(|p| dist(p.pos, pos) <= COLLECT_REACH_M);
        let (cargo, source) = match self.my_task().map(|t| t.kind) {
            Some(TaskKind::Gather { prop }) if near_prop(prop) => (Cargo::Material, None),
            _ => {
                let reach = rules.tuning.sources.reach_m;
                let best = survival.food.iter().enumerate().filter(|(_, s)| s.stock > 0).map(|(i, s)| (i, s.reach_distance(pos))).filter(|(_, d)| *d <= reach).min_by(|a, b| a.1.total_cmp(&b.1));
                match best {
                    Some((i, _)) => (Cargo::Food, Some(i)),
                    None => return bad("there is nothing here to carry off"),
                }
            }
        };
        match self.me.cargo {
            Some((c, _)) if c != cargo => bad(format!("you are already carrying {}", c.word())),
            Some((_, kg)) if kg + 1e-3 >= self.me.capacity_kg(def_of(shared.species).carry_kg) => bad("you cannot carry any more"),
            _ => Ok((cargo, source)),
        }
    }

    pub fn check_collect(&self, shared: &sim::Shared, map: &MapData, survival: &SurvivalState, rules: &Rules) -> Result<(), SimError> {
        self.collect_target(shared, map, survival, rules).map(|_| ())
    }

    pub fn collect(&mut self, shared: &mut Shared, map: &MapData, survival: &mut SurvivalState, rules: &Rules, humans: &mut HumansState) -> Result<(), SimError> {
        let (cargo, source) = self.collect_target(shared, map, survival, rules)?;
        if let Some(i) = source {
            survival.food[i].stock -= 1;
        }
        let cap = self.me.capacity_kg(def_of(shared.species).carry_kg);
        let kg = PORTION_KG.min(cap - self.me.cargo_kg());
        self.me.cargo = Some((cargo, self.me.cargo_kg() + kg));
        self.me.practise(Skill::Hauling, PRACTICE * 0.25);
        if let Some(t) = self.task.and_then(|id| self.tasks.iter_mut().find(|t| t.id == id)) {
            let hit = match t.kind {
                TaskKind::Forage { source: s } => source == Some(s as usize),
                TaskKind::Gather { .. } => cargo == Cargo::Material,
                _ => false,
            };
            t.progress += hit as u32;
        }
        let pos = shared.bodies[&shared.player].pos;
        let _ = humans.emit_noise(pos, 3.0 * self.me.noise_factor(), NoiseSource::Player);
        push(shared, SquadEvent::Collected { cargo, kg });
        Ok(())
    }

    pub fn check_deposit(&self, shared: &sim::Shared) -> Result<(), SimError> {
        if self.me.cargo.is_none() {
            return bad("you are not carrying anything");
        }
        if !self.at_own_hq(shared) {
            return bad("hauls are handed in at your squad's headquarters");
        }
        Ok(())
    }

    pub fn deposit(&mut self, shared: &mut Shared, crew: &mut CrewState) -> Result<(), SimError> {
        self.check_deposit(shared)?;
        let (cargo, kg) = self.me.cargo.take().expect("checked");
        self.me.given_kg += kg;
        self.stash(self.mine.expect("checked"), cargo, kg);
        let who = shared.player;
        push(shared, SquadEvent::Deposited { who, cargo, kg });
        if let Some(t) = self.my_task().filter(|t| t.progress > 0 && t.kind.cargo() == Some(cargo)) {
            self.complete_task(shared, crew, t.id);
        }
        Ok(())
    }

    pub fn eat(&mut self, shared: &mut Shared, survival: &mut SurvivalState, rules: &Rules) -> bool {
        if survival.hunger < rules.tuning.sources.full_below {
            return false;
        }
        if let Some((Cargo::Food, kg)) = self.me.cargo {
            let bite = PORTION_KG.min(kg);
            self.me.cargo = (kg - bite > 1e-3).then_some((Cargo::Food, kg - bite));
            survival.hunger = (survival.hunger - MEAL_FILL).max(0.0);
            push(shared, SquadEvent::AteCargo { kg: bite });
            return true;
        }
        let Some(id) = self.mine.filter(|_| self.at_own_hq(shared)) else { return false };
        let s = &mut self.squads[id as usize];
        if s.food_kg < MEAL_KG {
            return false;
        }
        s.food_kg -= MEAL_KG;
        self.me.taken_kg += MEAL_KG;
        survival.hunger = (survival.hunger - MEAL_FILL).max(0.0);
        let overdrawn = self.me.taken_kg - self.me.given_kg > FREE_MEALS_KG;
        if overdrawn {
            self.me.cred = (self.me.cred - 0.5).max(0.0);
        }
        push(shared, SquadEvent::AteStash { kg: MEAL_KG, overdrawn });
        true
    }

    pub fn sabotaged(&mut self, shared: &mut Shared, crew: &mut CrewState, kind: SabotageKind, household: u32) {
        self.me.practise(Skill::Sabotage, PRACTICE * 0.5);
        match self.task.and_then(|id| self.tasks.iter_mut().find(|t| t.id == id)).filter(|t| t.kind == TaskKind::Sabotage { kind, household }) {
            Some(t) if kind.indoor() => t.progress += 1,
            Some(t) => {
                let id = t.id;
                self.complete_task(shared, crew, id);
            }
            None => {}
        }
    }

    pub fn den_quality(&self, shared: &sim::Shared) -> Option<f32> {
        self.my_squad().filter(|_| self.at_own_hq(shared)).map(Squad::rest_quality)
    }
}

fn watched(humans: &HumansState, shared: &sim::Shared, household: u32) -> bool {
    humans.humans.iter().any(|p| p.household == household as usize && p.presence == Presence::Outside && p.mind.awareness_of(shared.player) >= NOTICE)
}

impl SquadsState {
    #[allow(clippy::too_many_arguments)]
    pub fn options(&self, map: &MapData, survival: &SurvivalState, humans: &HumansState, sabotage: &SabotageState, crew: &CrewState, shared: &sim::Shared, si: usize, domain: Domain) -> Vec<(TaskKind, Vec2)> {
        let s = &self.squads[si];
        let near = |p: Vec2| dist(p, s.hq) <= RANGE_M;
        let diet = &species_db().species[s.species].diet;
        let homes = || humans.households.iter().enumerate().filter(|(i, h)| near(h.center) && sabotage.homes.get(*i).is_some_and(|x| x.is_resident())).map(|(i, h)| (i as u32, h.center));
        let food = || survival.food.iter().enumerate().filter(|(_, f)| f.stock > 0 && near(f.pos)).map(|(i, f)| (i as u32, f));
        let holder = |loc: Loc| self.holds.get(&loc).map(|h| h.0);
        let way = |i: u32| {
            let (rooms, loot) = if Some(s.id) == self.mine { self.way(map, humans, i as usize) } else { Default::default() };
            (rooms.len() >= crate::indoors::SURVEY_ROOMS, !loot.is_empty())
        };
        match domain {
            Domain::Food => {
                let larders = homes().filter(|(i, _)| s.mapped.contains(i) && way(*i).1).map(|(i, _)| (TaskKind::Larder { household: i }, humans.households[i as usize].center));
                food().filter(|(_, f)| f.kind.items().iter().any(|d| diet.contains(d))).map(|(i, f)| (TaskKind::Forage { source: i }, f.pos)).chain(larders).collect()
            }
            Domain::Intel => {
                let surveys = homes().filter(|(i, _)| s.scouted.contains(i) && !s.mapped.contains(i) && way(*i).0).map(|(i, _)| (TaskKind::Survey { household: i }, humans.households[i as usize].center));
                homes().filter(|(i, _)| !s.scouted.contains(i)).map(|(i, p)| (TaskKind::Observe { household: i }, p)).chain(surveys).collect()
            }
            Domain::Sabotage => {
                let kinds: Vec<SabotageKind> = SabotageKind::ALL.into_iter().filter(|k| !k.night_only() && !k.indoor()).collect();
                let quiet = |i: &u32| sabotage.homes[*i as usize].today == 0;
                let ransacks = homes().filter(|(i, _)| quiet(i) && s.mapped.contains(i) && way(*i).0).map(|(i, p)| (TaskKind::Sabotage { kind: SabotageKind::Ransack, household: i }, p));
                ransacks.chain(homes().filter(|(i, _)| quiet(i) && s.scouted.contains(i)).map(|(i, p)| (TaskKind::Sabotage { kind: kinds[(i + shared.clock.day) as usize % kinds.len()], household: i }, p))).collect()
            }
            Domain::Resource => map.props.iter().enumerate().filter(|(_, p)| matches!(p.kind, PropKind::Hedge | PropKind::Compost | PropKind::Tree) && near(p.pos)).map(|(i, p)| (TaskKind::Gather { prop: i as u32 }, p.pos)).collect(),
            Domain::Territory => {
                let watch = self.points.iter().enumerate().filter(|(i, p)| near(**p) && holder(Loc::Point(*i as u32)) != Some(s.id)).map(|(i, p)| (TaskKind::Watch { point: i as u32 }, *p));
                let claim = food().filter(|(i, _)| holder(Loc::Source(*i)).is_some_and(|h| h != s.id && !self.allied(h, s.id))).map(|(i, f)| (TaskKind::Claim { source: i }, f.pos));
                watch.chain(claim).collect()
            }
            Domain::Diplomacy => {
                let envoys = self.squads.iter().filter(|o| o.id != s.id && o.is_live() && s.food_kg >= 1.0 && !self.allied(s.id, o.id) && self.relation(s.id, o.id) > crate::diplomacy::HOSTILE_AT).map(|o| (TaskKind::Envoy { squad: o.id }, o.hq));
                let loners = crew.animals.iter().filter(|a| a.squad.is_none()).filter_map(|a| shared.bodies.get(&a.id).map(|b| (a.id, b.pos))).filter(|(_, p)| dist(*p, s.hq) <= RANGE_M * 2.0);
                envoys.chain(loners.map(|(who, p)| (TaskKind::Recruit { who }, p))).collect()
            }
        }
    }

    pub fn add_task(&mut self, shared: &mut Shared, squad: u32, kind: TaskKind, place: Vec2, by: EntityId) -> u32 {
        let id = self.next_task;
        self.next_task += 1;
        self.tasks.push(Task { id, squad, kind, place, who: None, progress: 0 });
        push(shared, SquadEvent::TaskPosted { task: id, by });
        id
    }

    pub(crate) fn start_job(&mut self, shared: &mut Shared, map: &MapData, crew: &mut CrewState, task: u32, who: EntityId) {
        let Some(t) = self.tasks.iter_mut().find(|t| t.id == task) else { return };
        t.who = Some(who);
        if let Some(a) = crew.animal_mut(who) {
            a.clear_path();
        }
        self.jobs.push(Job { who, task, to: crew::walkable_near(map, t.place), phase: JobPhase::Out });
        push(shared, SquadEvent::TaskTaken { task, who });
    }

    pub(crate) fn drop_jobs(&mut self, who: EntityId) {
        self.jobs.retain(|j| j.who != who);
        for t in self.tasks.iter_mut().filter(|t| t.who == Some(who)) {
            t.who = None;
        }
    }
}

fn expire(state: &mut SquadsState, cx: &mut Cx, id: u32) {
    if state.my_task().is_some_and(|t| t.squad == id) {
        state.fail(cx.shared, state.task.expect("has a task"), TaskFail::Expired, false);
    }
    let SquadsState { tasks, jobs, .. } = state;
    tasks.retain(|t| t.squad != id || jobs.iter().any(|j| j.task == t.id));
    cx.ops.expire(cx.shared, id);
}

fn plan(state: &mut SquadsState, cx: &mut Cx, si: usize) {
    let player = cx.shared.player;
    let s = &mut state.squads[si];
    if !s.is_live() {
        return;
    }
    let (id, hq) = (s.id, s.hq);
    let cred = |w: &EntityId| cx.crew.animal(*w).map_or(0.0, |x| x.profile.cred);
    while s.leader != player && s.leads.len() < s.taste.len().min(s.members.len().saturating_sub(1)).max(1) {
        let Some(domain) = s.taste.iter().copied().find(|d| !s.leads.iter().any(|(x, _)| x == d)) else { break };
        let free = |w: &EntityId| *w != player && *w != s.leader && s.leads_domain(*w).is_none();
        let lead = s.members.iter().copied().filter(free).max_by(|a, b| cred(a).total_cmp(&cred(b))).unwrap_or(s.leader);
        s.leads.push((domain, lead));
        s.quota[domain as usize] = TASKS_PER_DOMAIN as u8;
    }
    if s.leader != player {
        let active: Vec<Domain> = s.leads.iter().map(|(d, _)| *d).filter(|d| s.quota[*d as usize] > 0).collect();
        for w in s.members.clone() {
            if s.duty.get(&w).is_some_and(|d| active.contains(d)) {
                continue;
            }
            let load = |d: &Domain| s.duty.values().filter(|x| *x == d).count() as f32 / s.quota[*d as usize] as f32;
            let pick = s.leads_domain(w).filter(|d| active.contains(d)).or_else(|| active.iter().copied().min_by(|a, b| load(a).total_cmp(&load(b))));
            if let Some(d) = pick {
                s.duty.insert(w, d);
            }
        }
    }
    let leads = s.leads.clone();
    for (domain, lead) in leads.iter().copied().filter(|(_, lead)| *lead != player) {
        let quota = state.squads[si].quota[domain as usize] as usize;
        for _ in state.tasks.iter().filter(|t| t.squad == id && t.kind.domain() == domain).count()..quota {
            let all = state.options(cx.map, cx.survival, cx.humans, cx.sabotage, cx.crew, cx.shared, si, domain);
            let fresh = all.into_iter().filter(|(k, _)| !state.tasks.iter().any(|t| t.squad == id && t.kind == *k)).map(|o| (o, dist(o.1, hq))).collect();
            let Some((kind, place)) = pick(&mut state.rng, fresh, 6) else { break };
            state.add_task(cx.shared, id, kind, place, lead);
        }
    }

    if cx.shared.tick < state.squads[si].next_op || cx.ops.ops.iter().any(|o| o.squad == id && !o.phase.is_over()) {
        return;
    }
    let s = &state.squads[si];
    let rival = |h: &(u32, u32)| h.0 != id && !state.allied(h.0, id);
    let held: Vec<(Loc, Vec2)> = state.holds.iter().filter(|(_, h)| rival(h)).filter_map(|(loc, _)| state.loc_pos(cx.survival, *loc).map(|p| (*loc, p))).filter(|(_, p)| dist(*p, hq) <= RANGE_M * 1.5).collect();
    let scouted: Vec<(usize, Vec2)> = cx.humans.households.iter().enumerate().filter(|(i, h)| s.scouted.contains(&(*i as u32)) && dist(h.center, hq) <= RANGE_M).map(|(i, h)| (i, h.center)).collect();
    let night = cx.shared.clock.is_night();
    let feasible: Vec<(usize, EntityId, Option<usize>, Option<Loc>, Vec2)> = templates()
        .iter()
        .enumerate()
        .filter(|(_, t)| night || !t.night_only)
        .filter_map(|(ti, t)| {
            let leader = leads.iter().find(|(d, lead)| *d == t.domain && *lead != player)?.1;
            if t.domain == Domain::Territory {
                return held.iter().min_by(|a, b| dist(a.1, hq).total_cmp(&dist(b.1, hq))).map(|(loc, p)| (ti, leader, None, Some(*loc), *p));
            }
            scouted.iter().find_map(|(i, c)| t.target.nearest(cx.map, cx.humans, *c, OP_HOUSE_M).map(|p| (ti, leader, Some(*i), None, p)))
        })
        .collect();
    if feasible.is_empty() {
        return;
    }
    let (ti, leader, household, loc, at) = feasible[state.rng.below(feasible.len() as u32) as usize];
    let slots: usize = templates()[ti].slots.iter().map(|x| x.1 as usize).sum();
    let partner = state.allies.iter().find_map(|(a, b)| if *a == id { Some(*b) } else if *b == id { Some(*a) } else { None }).filter(|_| s.members.len() < slots);
    let op = cx.ops.post(cx.shared, id, ti, at, hq, leader, household);
    cx.ops.set(op, loc, partner);
    state.squads[si].next_op = cx.shared.tick + OP_EVERY_TICKS;
}

fn finish_work(state: &mut SquadsState, cx: &mut Cx, ji: usize) -> Result<(), TaskFail> {
    let job = state.jobs[ji].clone();
    let (kind, squad) = state.tasks.iter().find(|t| t.id == job.task).map(|t| (t.kind, t.squad)).ok_or(TaskFail::NothingThere)?;
    let a = cx.crew.animal_mut(job.who).ok_or(TaskFail::NothingThere)?;
    let cap = a.profile.capacity_kg(a.def().carry_kg);
    match kind {
        TaskKind::Forage { source } => {
            let s = cx.survival.food.get_mut(source as usize).filter(|s| s.stock > 0).ok_or(TaskFail::NothingThere)?;
            let portions = ((cap / PORTION_KG).ceil() as u32).clamp(1, s.stock);
            s.stock -= portions;
            a.profile.cargo = Some((Cargo::Food, (portions as f32 * PORTION_KG).min(cap)));
        }
        TaskKind::Gather { .. } => a.profile.cargo = Some((Cargo::Material, cap)),
        TaskKind::Observe { household } => scout(state, cx.shared, squad, household),
        TaskKind::Survey { household } => state.squads[squad as usize].mapped.push(household),
        TaskKind::Larder { .. } => a.profile.cargo = Some((Cargo::Food, cap)),
        TaskKind::Sabotage { kind, household } => cx.sabotage.apply(cx.shared, cx.humans, cx.dens, kind, household as usize),
        TaskKind::Watch { point } => state.hold(cx.shared, squad, Loc::Point(point)),
        TaskKind::Claim { source } => state.hold(cx.shared, squad, Loc::Source(source)),
        TaskKind::Envoy { squad: to } => state.gift(cx.shared, squad, to, PORTION_KG * 2.0),
        TaskKind::Recruit { who } => {
            if !state.recruit_into(cx.shared, cx.crew, squad, job.who, who) {
                return Err(TaskFail::NothingThere);
            }
        }
    }
    if let TaskKind::Forage { source } = kind {
        state.hold(cx.shared, squad, Loc::Source(source));
    }
    Ok(())
}

fn scout(state: &mut SquadsState, shared: &mut Shared, squad: u32, household: u32) {
    let s = &mut state.squads[squad as usize];
    if !s.scouted.contains(&household) {
        s.scouted.push(household);
        push(shared, SquadEvent::Scouted { squad, household });
    }
}

fn step_jobs(state: &mut SquadsState, cx: &mut Cx, busy: &dyn Fn(EntityId) -> bool) {
    let hour = cx.shared.clock.hour();
    let called: Vec<EntityId> = state.jobs.iter().map(|j| j.who).filter(|w| busy(*w)).collect();
    for who in called {
        state.drop_jobs(who);
    }
    let mut ji = 0;
    while ji < state.jobs.len() {
        let job = state.jobs[ji].clone();
        let Some(a) = cx.crew.animals.iter_mut().find(|a| a.id == job.who) else {
            state.jobs.remove(ji);
            continue;
        };
        let Some(body) = cx.shared.bodies.get(&a.id).cloned() else {
            state.jobs.remove(ji);
            continue;
        };
        let (mut pos, mut heading) = (body.pos, body.heading);
        a.activity = Activity::Working;
        let scared = crew::threatened(a.def(), a.profile.attr(crate::profile::Attr::Nerve) / (1.0 + a.profile.notoriety), pos, cx.shared, cx.humans);
        let hq = state.squads[a.squad.expect("jobs belong to squad animals") as usize].hq;
        let outcome: Option<Result<(), TaskFail>> = if !a.is_awake(hour) || scared {
            if scared {
                a.activity = Activity::Fleeing;
                a.target = Some(a.home);
            }
            a.profile.cargo = None;
            Some(Err(TaskFail::Scared))
        } else {
            match job.phase {
                JobPhase::Out => match crew::walk(a, cx.map, &cx.humans.plan.grid, &mut cx.shared.movers, job.to, false, &mut pos, &mut heading) {
                    Walk::Moving => None,
                    Walk::Unreachable => Some(Err(TaskFail::Unreachable)),
                    Walk::Arrived => {
                        state.jobs[ji].phase = JobPhase::Work((WORK_TICKS as f32 * (1.5 - a.profile.skill(Skill::Foraging))) as u32);
                        None
                    }
                },
                JobPhase::Work(n) => {
                    if n % 40 == 0 {
                        let _ = cx.humans.emit_noise_by(pos, 3.0 * a.profile.noise_factor(), NoiseSource::Crew, Some(a.id));
                        if !cx.humans.chasers_of(a.id).is_empty() {
                            a.profile.notoriety = (a.profile.notoriety + 0.02).min(1.0);
                        }
                    }
                    state.jobs[ji].phase = if n == 0 { JobPhase::Back } else { JobPhase::Work(n - 1) };
                    (n == 0).then(|| finish_work(state, cx, ji)).filter(Result::is_err)
                }
                JobPhase::Back => match crew::walk(a, cx.map, &cx.humans.plan.grid, &mut cx.shared.movers, hq, false, &mut pos, &mut heading) {
                    Walk::Moving => None,
                    Walk::Unreachable => Some(Err(TaskFail::Unreachable)),
                    Walk::Arrived => Some(Ok(())),
                },
            }
        };
        if let Some(b) = cx.shared.bodies.get_mut(&job.who) {
            b.pos = pos;
            b.heading = heading;
        }
        match outcome {
            None => ji += 1,
            Some(Ok(())) => {
                if let Some(a) = cx.crew.animal_mut(job.who) {
                    a.activity = Activity::Idle;
                    if let (Some((cargo, kg)), Some(squad)) = (a.profile.cargo.take(), a.squad) {
                        a.profile.given_kg += kg;
                        state.stash(squad, cargo, kg);
                        push(cx.shared, SquadEvent::Deposited { who: job.who, cargo, kg });
                    }
                }
                state.jobs.remove(ji);
                state.complete_task(cx.shared, cx.crew, job.task);
            }
            Some(Err(why)) => {
                state.jobs.remove(ji);
                state.fail(cx.shared, job.task, why, matches!(why, TaskFail::Scared));
            }
        }
    }
}

fn step_idle(state: &mut SquadsState, cx: &mut Cx, busy: &dyn Fn(EntityId) -> bool) {
    let (tick, hour) = (cx.shared.tick, cx.shared.clock.hour());
    for a in cx.crew.animals.iter_mut() {
        let Some(squad) = a.squad else { continue };
        if !(tick + a.id.0 as u64 * 37).is_multiple_of(IDLE_TICKS) || !a.is_awake(hour) || a.activity == Activity::Fleeing || state.has_job(a.id) || busy(a.id) {
            continue;
        }
        let s = &mut state.squads[squad as usize];
        let at_home = cx.shared.bodies.get(&a.id).is_some_and(|b| dist(b.pos, s.hq) <= HQ_REACH_M * 2.0);
        if at_home && a.hunger > 0.4 && s.food_kg >= MEAL_KG {
            s.food_kg -= MEAL_KG;
            a.profile.taken_kg += MEAL_KG;
            a.hunger = (a.hunger - 0.5).max(0.0);
        }
        let duty = s.duty.get(&a.id).copied();
        let open = |own: bool| state.tasks.iter().position(|t| t.squad == squad && t.who.is_none() && (!own || Some(t.kind.domain()) == duty));
        let Some(ti) = open(true).or_else(|| open(false)) else { continue };
        let t = &mut state.tasks[ti];
        t.who = Some(a.id);
        a.clear_path();
        state.jobs.push(Job { who: a.id, task: t.id, to: crew::walkable_near(cx.map, t.place), phase: JobPhase::Out });
        push(cx.shared, SquadEvent::TaskTaken { task: t.id, who: a.id });
    }
}

pub fn step_squads(state: &mut SquadsState, cx: &mut Cx, busy: &dyn Fn(EntityId) -> bool) {
    let night = cx.shared.clock.day * 2 + (cx.shared.clock.hour() >= 12) as u32;
    let new_night = std::mem::replace(&mut state.night, night) != night;
    if std::mem::replace(&mut state.day, cx.shared.clock.day) != cx.shared.clock.day {
        state.review(cx.shared, cx.crew, cx.map);
        crate::diplomacy::daily(state, cx.shared, cx.crew, cx.ops);
    }
    if cx.shared.tick.is_multiple_of(crate::territory::REFRESH_TICKS) {
        crate::territory::refresh(state, cx.shared, cx.survival);
    }
    for si in 0..state.squads.len() {
        if new_night {
            expire(state, cx, si as u32);
        }
        if new_night || (cx.shared.tick + si as u64 * 97).is_multiple_of(PLAN_TICKS) {
            plan(state, cx, si);
        }
    }
    step_jobs(state, cx, busy);
    step_idle(state, cx, busy);

    let player = cx.shared.player;
    let me = cx.shared.bodies[&player].pos;
    let found: Vec<u32> = state.squads.iter().filter(|s| s.is_live() && (state.mine == Some(s.id) || dist(s.hq, me) <= FIND_M)).map(|s| s.id).collect();
    for id in found {
        state.learn(cx.shared, id);
    }
    let Some(t) = state.task.and_then(|id| state.tasks.iter_mut().find(|t| t.id == id)) else { return };
    let (id, squad) = (t.id, t.squad);
    let near = |m: f32| dist(me, t.place) <= m;
    let done = match t.kind {
        TaskKind::Observe { household } => {
            if watched(cx.humans, cx.shared, household) {
                t.progress = 0;
            } else if near(OBSERVE_M) {
                t.progress += 1;
            }
            (t.progress >= (OBSERVE_TICKS as f32 * (1.5 - state.me.skill(Skill::Scouting))) as u32).then_some(Some(household))
        }
        TaskKind::Watch { .. } | TaskKind::Claim { .. } => {
            t.progress = if near(WATCH_M) { t.progress + 1 } else { 0 };
            (t.progress >= HOLD_TICKS).then_some(None)
        }
        _ => None,
    };
    let kind = t.kind;
    if let Some(scouted) = done {
        match (kind, scouted) {
            (TaskKind::Watch { point }, _) => state.hold(cx.shared, squad, Loc::Point(point)),
            (TaskKind::Claim { source }, _) => state.hold(cx.shared, squad, Loc::Source(source)),
            (_, Some(household)) => scout(state, cx.shared, squad, household),
            _ => {}
        }
        state.complete_task(cx.shared, cx.crew, id);
    }
}
