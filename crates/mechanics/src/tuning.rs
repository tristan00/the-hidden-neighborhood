use std::fmt;
use std::sync::OnceLock;

use sim::ron::{self, RonError, StructReader};
use sim::species::Species;

const BUNDLED: &str = include_str!("../../../assets/data/tuning.ron");

#[derive(Clone, Debug, PartialEq)]
pub enum TuningError {
    Parse(RonError),
    Invalid(String),
}

impl fmt::Display for TuningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TuningError::Parse(e) => write!(f, "tuning parse error: {e}"),
            TuningError::Invalid(m) => write!(f, "invalid tuning: {m}"),
        }
    }
}
impl std::error::Error for TuningError {}

macro_rules! rf {
    ($r:expr, $k:expr, u64) => { $r.req_u32($k).map(u64::from) };
    ($r:expr, $k:expr, $m:ident) => { $r.$m($k) };
}

macro_rules! section {
    ($name:ident { $($f:ident : $ty:ty => $m:ident),+ $(,)? }) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name { $(pub $f: $ty),+ }
        impl $name {
            fn read(r: &mut StructReader<'_>) -> Result<Self, String> {
                Ok(Self { $($f: rf!(r, stringify!($f), $m)?),+ })
            }
        }
    };
}

section!(Needs {
    hunger_per_hour: f32 => req_pos, thirst_per_hour: f32 => req_pos, fatigue_per_hour: f32 => req_pos,
    warmth_per_hour: f32 => req_pos, run_fatigue_factor: f32 => req_nonneg, rest_drain_factor: f32 => req_frac,
    starving_at: f32 => req_frac, starvation_clears_below: f32 => req_frac, dehydrated_at: f32 => req_frac,
    exhausted_at: f32 => req_frac, den_warmth_per_hour: f32 => req_nonneg, den_rest_per_hour: f32 => req_nonneg,
    open_rest_per_hour: f32 => req_nonneg, sleep_rest_per_hour: f32 => req_pos,
});
section!(SpeciesRates { id: String => req_str, hunger: f32 => req_pos, thirst: f32 => req_pos, fatigue: f32 => req_pos, warmth: f32 => req_pos });
section!(Sources {
    meal: f32 => req_pos, drink: f32 => req_pos, reach_m: f32 => req_pos, full_below: f32 => req_frac,
    bin_stock: u32 => req_u32, dumpster_stock: u32 => req_u32, tree_stock: u32 => req_u32,
    garden_stock: u32 => req_u32, pet_bowl_stock: u32 => req_u32, takeaway_stock: u32 => req_u32,
    puddle_count: u32 => req_u32, puddle_stock: u32 => req_u32, regrow_per_day: u32 => req_u32,
    eat_noise_m: f32 => req_pos, dirty_sick_permille: u32 => req_u32,
});
section!(Health {
    starve_damage_per_hour: f32 => req_pos, thirst_damage_per_hour: f32 => req_pos,
    exposure_damage_per_hour: f32 => req_nonneg, exhaustion_damage_per_hour: f32 => req_nonneg,
    infection_damage_per_hour: f32 => req_nonneg, poison_damage_per_hour: f32 => req_nonneg,
    rest_heal_per_hour: f32 => req_pos, badly_hurt_below: f32 => req_frac,
    limp_speed_factor: f32 => req_pos, starving_speed_factor: f32 => req_pos, mange_warmth_factor: f32 => req_pos,
    limp_hours: f32 => req_pos, mange_hours: f32 => req_pos, infection_hours: f32 => req_pos, poisoning_hours: f32 => req_pos,
});
section!(Capture {
    days_min: u32 => req_u32, days_max: u32 => req_u32, health_after: f32 => req_frac, need_cap: f32 => req_frac,
    ailments_min: u32 => req_u32, ailments_max: u32 => req_u32, pet_catch_range_m: f32 => req_pos,
    vigilance_per_capture: f32 => req_nonneg, vigilance_max: f32 => req_nonneg,
    unsafe_found_permille_per_hour: u32 => req_u32, unsafe_rest_factor: f32 => req_frac, den_reach_m: f32 => req_pos,
});
section!(Awareness {
    cell_m: f32 => req_pos, daily_keep: f32 => req_frac, notoriety_keep: f32 => req_frac,
    alert_rise: f32 => req_nonneg, incident_rise: f32 => req_nonneg, seen_notoriety: f32 => req_nonneg,
    caught_notoriety: f32 => req_nonneg, notoriety_weight: f32 => req_nonneg, camera_at: f32 => req_frac,
    camera_m: f32 => req_pos, search_at: f32 => req_frac, control_at: f32 => req_frac,
    search_vigilance: f32 => req_nonneg, record_every: u64 => u64, record_notoriety: f32 => req_nonneg,
    control_every: u64 => u64, control_chance: u32 => req_u32, control_hurt: f32 => req_frac,
});
section!(Calls {
    voice_m: f32 => req_pos, sound_mps: f32 => req_pos, base_delay_ticks: u32 => req_u32,
    reaction_ticks: u64 => u64, stay_ticks: u32 => req_u32, scout_m: f32 => req_pos, forage_m: f32 => req_pos,
    lookout_m: f32 => req_pos, lookout_repeat_s: f32 => req_pos, lookout_chirp_m: f32 => req_pos,
    follow_m: f32 => req_pos, follow_path_m: f32 => req_pos, decoy_call_every_s: f32 => req_pos,
    decoy_quiet_s: f32 => req_pos, decoy_evade_m: f32 => req_pos, decoy_climb_at_m: f32 => req_pos, decoy_watch_m: f32 => req_pos,
});
section!(Combat {
    reach_m: f32 => req_pos, notice_m: f32 => req_pos, rally_m: f32 => req_pos, break_off_m: f32 => req_pos,
    mercy_at: f32 => req_frac, noise_m: f32 => req_pos, heal_every: u64 => u64, heal: f32 => req_nonneg,
    watch_every: u64 => u64, attack_relation: f32 => req_f32, kill_relation: f32 => req_f32,
    attack_bond: f32 => req_f32, traitor_cred: f32 => req_f32,
});
section!(Squad {
    hq_reach_m: f32 => req_pos, find_m: f32 => req_pos, collect_reach_m: f32 => req_pos, range_m: f32 => req_pos,
    portion_kg: f32 => req_pos, meal_kg: f32 => req_pos, meal_fill: f32 => req_pos, free_meals_kg: f32 => req_nonneg,
    task_cred: f32 => req_pos, full_cred_m: f32 => req_pos, indoor_cred: f32 => req_pos, indoor_needs_cred: f32 => req_nonneg,
    fail_cred: f32 => req_nonneg, observe_m: f32 => req_pos, observe_ticks: u32 => req_u32, tasks_per_domain: usize => req_usize,
    work_ticks: u32 => req_u32, idle_ticks: u64 => u64, plan_ticks: u64 => u64, op_every_ticks: u64 => u64,
    watch_m: f32 => req_pos, hold_ticks: u32 => req_u32, point_cell_m: f32 => req_pos, hq_gap_m: f32 => req_pos,
    op_house_m: f32 => req_pos, loners: usize => req_usize,
});
section!(Ops {
    post_m: f32 => req_pos, gather_ticks: u64 => u64, ready_wait: u64 => u64, ready_per_m: f32 => req_pos,
    approach_slack: u64 => u64, haul_timeout: u64 => u64, sight_m: f32 => req_pos, noise_every: u64 => u64,
    noise_radius: f32 => req_pos, op_cred: f32 => req_pos, lead_bonus: f32 => req_nonneg, blown_cred: f32 => req_nonneg,
    alarm_every: u64 => u64, together_bond: f32 => req_nonneg, provoke_relation: f32 => req_f32,
});
section!(Sabotage {
    reach_m: f32 => req_pos, cooldown_ticks: u64 => u64, sweep_at: u32 => req_u32, sweep_restore: u32 => req_u32,
    meeting_at: u32 => req_u32, meeting_restore: u32 => req_u32, meeting_gap_days: u32 => req_u32,
    quiet_restore: u32 => req_u32, max_watch: u32 => req_u32, rewild_m: f32 => req_pos,
});
section!(Dens {
    claim_ticks: u32 => req_u32, rest_night_ticks: u32 => req_u32, noise_range_m: f32 => req_pos,
    household_reach_m: f32 => req_pos, discover_at: u32 => req_u32, droppings_per_night: u32 => req_u32,
    droppings_hidden: u32 => req_u32, decay_per_idle_day: u32 => req_u32, clear_delay_days: u32 => req_u32,
});
section!(Indoors {
    reach_m: f32 => req_pos, reach_up_m: f32 => req_pos, sight_m: f32 => req_pos, at_room_m: f32 => req_pos,
    escape_ticks: u64 => u64, survey_rooms: usize => req_usize, entry_m: f32 => req_pos, ransack_stir: f32 => req_frac,
    calm_per_tick: f32 => req_nonneg, seen_awareness: f32 => req_nonneg, seen_notoriety: f32 => req_nonneg,
});
section!(Diplomacy {
    hostile_at: f32 => req_f32, ally_at: f32 => req_f32, merge_at: f32 => req_f32, ally_strength: f32 => req_pos,
    merge_strength: f32 => req_pos, joint_op_gain: f32 => req_nonneg, gift_gain: f32 => req_nonneg,
    daily_keep: f32 => req_frac, neighbour_m: f32 => req_pos, neighbour_drift: f32 => req_f32,
});
section!(Territory { cell_m: f32 => req_pos, refresh_ticks: u64 => u64, hold_days: u32 => req_u32, taken_relation: f32 => req_f32 });
section!(ProfileTuning {
    max_cred: f32 => req_pos, practice: f32 => req_pos, lead_cred: f32 => req_pos, lead_xp: f32 => req_pos,
    initiative_cred: f32 => req_pos, initiative_xp: f32 => req_pos, squad_cred: f32 => req_pos, attr_share: f32 => req_frac,
});
section!(Lead {
    near_m: f32 => req_pos, post_snap_m: f32 => req_pos, max_quota: u8 => req_u8, recruit_at: f32 => req_nonneg,
    feed_bond: f32 => req_nonneg, try_bond: f32 => req_nonneg, takeover_margin: f32 => req_nonneg,
});
section!(Crew {
    eat_ticks: u32 => req_u32, flee_quiet_ticks: u32 => req_u32, dog_fear_m: f32 => req_pos, fly_above_m: f32 => req_pos,
    arrive_m: f32 => req_pos, stuck_ticks: u32 => req_u32, hop_m: f32 => req_pos, path_margin_m: f32 => req_pos, path_nodes: usize => req_usize,
});
section!(NavTuning {
    arrive_m: f32 => req_pos, den_mouth_m: f32 => req_pos, waypoint_m: f32 => req_pos, door_m: f32 => req_pos,
    hop_m: f32 => req_pos, hop_from_m: f32 => req_pos, hop_every: u64 => u64, stuck_jump: u32 => req_u32,
    sidestep_ticks: u32 => req_u32, stuck_give_up: u32 => req_u32, replan_ticks: u64 => u64, goal_snap_m: f32 => req_pos, progress_m: f32 => req_pos,
});

#[derive(Clone, Debug, PartialEq)]
pub struct Tuning {
    pub needs: Needs,
    pub species: Vec<SpeciesRates>,
    pub sources: Sources,
    pub health: Health,
    pub capture: Capture,
    pub awareness: Awareness,
    pub calls: Calls,
    pub combat: Combat,
    pub squad: Squad,
    pub ops: Ops,
    pub sabotage: Sabotage,
    pub dens: Dens,
    pub indoors: Indoors,
    pub diplomacy: Diplomacy,
    pub territory: Territory,
    pub profile: ProfileTuning,
    pub lead: Lead,
    pub crew: Crew,
    pub nav: NavTuning,
}

pub fn tuning() -> &'static Tuning {
    static T: OnceLock<Tuning> = OnceLock::new();
    T.get_or_init(|| Tuning::load(BUNDLED).expect("bundled tuning.ron is valid"))
}

impl Tuning {
    pub fn bundled() -> Tuning {
        tuning().clone()
    }

    pub fn load(text: &str) -> Result<Tuning, TuningError> {
        let root = ron::parse(text).map_err(TuningError::Parse)?;
        root.read_map("Tuning", |r| {
            let needs = r.read_sub("needs", Needs::read)?;
            if needs.starving_at <= 0.0 || needs.starving_at >= 1.0 || needs.dehydrated_at <= 0.0 || needs.dehydrated_at >= 1.0 {
                return Err("needs: starving_at and dehydrated_at must be strictly between 0 and 1".into());
            }
            if needs.starvation_clears_below >= needs.starving_at {
                return Err("needs.starvation_clears_below must be below starving_at".into());
            }
            let mut species = Vec::new();
            for (i, v) in r.req_list("species")?.iter().enumerate() {
                let s = v.read_map(format!("species[{i}]"), SpeciesRates::read)?;
                if species.iter().any(|x: &SpeciesRates| x.id == s.id) {
                    return Err(format!("species '{}' listed twice", s.id));
                }
                species.push(s);
            }
            for sp in Species::ALL {
                if !species.iter().any(|x| x.id == sp.data_id()) {
                    return Err(format!("species: no rates for playable species '{}'", sp.data_id()));
                }
            }
            for x in &species {
                if !Species::ALL.iter().any(|sp| sp.data_id() == x.id) {
                    return Err(format!("species: '{}' is not a playable species", x.id));
                }
            }
            let sources = r.read_sub("sources", Sources::read)?;
            if sources.dirty_sick_permille > 1000 {
                return Err("sources.dirty_sick_permille: at most 1000".into());
            }
            let health = r.read_sub("health", Health::read)?;
            if health.badly_hurt_below <= 0.0 || health.limp_speed_factor > 1.0 || health.starving_speed_factor > 1.0 {
                return Err("health: invalid threshold or speed factor".into());
            }
            let capture = r.read_sub("capture", Capture::read)?;
            if capture.days_min == 0 || capture.days_min > capture.days_max || capture.ailments_min > capture.ailments_max || capture.ailments_max > 4 || capture.unsafe_found_permille_per_hour > 1000 {
                return Err("capture: invalid range".into());
            }
            if capture.health_after >= health.badly_hurt_below || capture.health_after <= 0.0 || capture.need_cap <= 0.0 {
                return Err("capture: health_after and need_cap out of range".into());
            }
            Ok(Tuning {
                needs,
                species,
                sources,
                health,
                capture,
                awareness: r.read_sub("awareness", Awareness::read)?,
                calls: r.read_sub("calls", Calls::read)?,
                combat: r.read_sub("combat", Combat::read)?,
                squad: r.read_sub("squad", Squad::read)?,
                ops: r.read_sub("ops", Ops::read)?,
                sabotage: r.read_sub("sabotage", Sabotage::read)?,
                dens: r.read_sub("dens", Dens::read)?,
                indoors: r.read_sub("indoors", Indoors::read)?,
                diplomacy: r.read_sub("diplomacy", Diplomacy::read)?,
                territory: r.read_sub("territory", Territory::read)?,
                profile: r.read_sub("profile", ProfileTuning::read)?,
                lead: r.read_sub("lead", Lead::read)?,
                crew: r.read_sub("crew", Crew::read)?,
                nav: r.read_sub("nav", NavTuning::read)?,
            })
        })
        .map_err(TuningError::Invalid)
    }

    pub fn rates(&self, species: Species) -> &SpeciesRates {
        self.species.iter().find(|r| r.id == species.data_id()).expect("load() guarantees every playable species has rates")
    }
}
