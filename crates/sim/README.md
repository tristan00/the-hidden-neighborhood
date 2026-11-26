# sim

The one simulation. It owns every rule of the game: the player animal, how every body moves (`motion`), survival,
the people and pets the map generation planned, dens, the crew and the squad, calls, schemes and loot, sabotage and
tricks. The main game, the dev levels, the soak bot, the mechanics check and replay all run this same `Sim`, through
`Sim::step`, and read its state; there is no second simulation anywhere.

## Hard rules

* **No dependencies, no IO.** `[dependencies]` is empty: no engine, wall clock or OS randomness. The sim touches no
  files: data is compiled in with `include_str!`, and logs are text the caller saves.
* **Fixed tick, real time.** One `step` is 1/20 s (`TICKS_PER_SECOND = 20`, `DT`) and a second on the clock is a
  real second: nothing is scaled. The only way past hours is to sleep them (`SkipToActive`). All state changes happen
  inside `step`.
* **One body rule for everyone.** The player, crew and squad animals, people and pets each have a body
  (`motion::Body`) driven by the same controller (`motion::Driver`) over the same 3D world (`motion::World3D`).
  Modules only set what each agent asks for this tick (`Movers::steer`); `Movers::step` moves them all at the end of
  the tick, three controller ticks of 1/60 s each, and `Shared::bodies` follows. Bodies that are not moving under
  their own power (indoors, away, in a car, sitting, in a den, a bird on the wing) are parked.
* **Seeded randomness only.** `Rng` is PCG-XSH-RR 64/32. `Shared::rng` is seeded with the run seed. Crew, calls and
  loot own an `Rng` seeded from the run seed xor a fixed constant, so one module's draws never shift another's.
  Draws happen only inside step functions, in the fixed order.
* **Ordered collections only.** Iterate `Vec`, `BTreeMap` or `EntityId` order; ties go by index. No `HashMap`.
* **Hash every state field.** `World::state_hash` covers `Shared` and every module state, floats by bit pattern
  (`core/hash.rs`), every body's position, height, heading, mode and parking included. `step` returns it. Not
  hashed: `Rules` (fixed for a run), the map and the plan (their hashes are in the log), the journal (only its
  length), and derived caches (the map index, the traversal world).
* **Never silent.** Bad input is a `SimError`. Things that fail during play are journaled with a reason.

## API

```rust
let level = place::level(&place, seed, &place::PlanSpec::life_at(19), &cache)?;  // map (phase 1) + people (phase 2)
let mut sim = Sim::new(SimConfig { seed, species }, level.0, level.1.plan)?;
let hash = sim.step(&[Command::Move { x: 1000, y: 0, gait: Gait::Run }])?;
let w = sim.world();                                         // w.shared, w.modules: read-only state
```

* `Sim::new(config, map, plan)` validates and indexes the map, builds the traversal world, loads `Rules` (bundled
  tuning and species data), hashes the map and the plan (`humans::plan_hash`), starts the clock at the plan's start
  time, gives the player a body at the spawn, populates the people and pets from the plan (`HumansState::populate`),
  the crew, calls, loot, sabotage and survival sources; hunger and thirst start at `pacing.ron` values.
  `Sim::with_tuning` takes other tuning; logs do not record tuning, so such runs do not replay.
* The plan is phase 2 of the map generation (`mapgen::gamify`; `place::plan` / `place::level` run it). The sim never
  decides how anyone lives: it carries the plan out.
* Accessors: `rules`, `is_over`, `world`, `map`, `map_hash`, `plan_hash`, `seed`, `tick`, `state_hash`, and the
  hidden, unlogged `world_mut_unlogged` for tooling. `recruit_squad_mate(species, name, at)` stages a squad mate
  (a dev level's or a check's set-up, not a command).
* **Errors** (`SimError`): `InvalidMap`, `InvalidCommand`, `NotInactive` (`SkipToActive` during active hours),
  `RunOver` (any step after the run ended), `InvalidData` (a bundled data file failed). A failing `step` changes
  nothing: every command is validated before anything mutates.

### Commands

Integer-only, logged with their tick (`core/command.rs`). `validate` checks ranges, `Sim::step` the state.

| Command | Meaning | Limits |
|---|---|---|
| `Move { x, y, gait }` | What the player's body is asked: permille axes, +x east, +y north (longer than 1000 is normalised); the controller climbs, steers along walls and squeezes as the body can | One per tick, axes within ±1000 |
| `Jump` | Crouch, then jump in the move's direction | One per tick |
| `Eat { thing }`, `StopEating` | Eat the seeds (then the plant) in a pot or bed | One each per tick; the thing exists |
| `Job { thing, kind }` | Dig, lift a lid, rummage (`humans::JobKind`) | One per tick; the thing exists |
| `Knock { thing }` | Push a pot, chair or bin over | One per tick; the thing exists |
| `Chatter` | An alarm call (14 m) | One per tick |
| `SkipToActive` | Sleep to the next active-hours start | One per tick, outside active hours |
| `Interact` | Eat or drink at the best source in reach | One per tick |
| `Share`, `Promise` | Feed, or promise food to, the nearest crew animal | One each per tick |
| `Call { kind, who, x_dm, y_dm, relay }` | A signal or a directed request; place in decimetres | One per tick; place inside the map; no `send-scheme` |
| `AssignRole { who, role }` | Stage a role for the next pitch (`None` removes it) | The animal exists and is met |
| `Pitch { template, target, escape, signal }` | Pitch a scheme to the animals gathered round | One per tick; template exists; places inside the map |
| `SplitLoot { mode }` | Split the cache beside the player | One per tick |
| `Sabotage { kind, household }` | A sabotage scheme at a home | One per tick; `SabotageState::check` |
| `Takeover` | Start the final takeover | One per tick; `SabotageState::check_takeover` |

### Step order (`step.rs`; part of the determinism contract)

1. Validate all commands.
2. `SkipToActive`: jump the clock, `HumansState::settle`, journal `DaySkipped`, `SurvivalState::sleep`.
3. `Move` and `Jump`: the gait survival allows, times the ailment speed factor, become the player's body's input.
4. `Eat`, `StopEating`, `Job`, `Knock`, `Chatter`; `Interact`, `Share`, `Promise`, `Call`, then the scheme commands
   in the order given.
5. `step_survival`, `step_humans` (food from a finished job reaches the player's hunger), `resolve_captures`,
   `step_dens`, `step_crew`, `step_calls`, `step_schemes`, `step_loot`, `step_sabotage` (a won takeover ends the
   run), `step_tricks`.
6. `Movers::step`: every unparked body moves by its input; `Shared::bodies` follows.
7. Advance the clock and the tick; end the run if the season is over. Return the state hash.

### World, journal and clock

`World { shared, modules }`. `Shared` is core state any module may use: `tick`, `rng`, `ids` (monotonic `EntityId`
allocator; ids start at 1 and are never reused), `clock`, `species`, `player`, `bodies` (`BTreeMap<EntityId, Body>`
with `pos`, unit `heading` and `z`, feet above the ground), `movers` (every body and its controller, see the hard
rules) and `journal`. `Modules` holds one state struct per module. The append-only **journal** (`Vec<Event { tick,
kind }>`) is not logged; replay reproduces it. Survival, crew, loot and tricks scan its new entries each tick. The
**clock** (`clock.rs`) has 72 000 ticks per hour (real time) and starts at the plan's start time (`Clock::at_seconds`).
Days start at 1. Night is 20:00 to 06:00. `ActiveHours` is a half-open `[start, end)` window that wraps midnight.

### Motion (`motion.rs`, `motion/*`; design in `crates/traverse/README.md`)

`World3D` is built once from the map; `Body` and `step_body` are the body rules (fences run, climbed, squeezed or
judged too high; roofs, jumps and drops through `judge`); `Traits` are an individual's numbers, derived from
`species.ron` (or given outright: a person's body is 40 cm deep, steps up 0.3 m, fits a gate, cannot climb; a cat
climbs, a dog does not). `Driver` is the controller everyone uses: an `Input` (direction, run, sneak, jump) becomes
body intents, with the auto-climb when stalled against something climbable, steering along walls, the jump's crouch
and the log of transitions. `Movers::toward` is the input that takes a body toward a point without overshooting. The
`traverse` crate only re-exports this module and holds the `traverse reach` check.

## Map data model (`map.rs`, `map/*`)

* Coordinates are metres, origin at the south-west corner, +x east, +y north. `MapData` holds `name`, `region` (a
  species-data region code), `attribution`, `width`, `height`, `spawn`, and lists of `buildings` (kind, footprint,
  eave height, `WallKind`, `Roof`, storeys), `roads`, `paths`, `alleys`, `railways` (`Way`: polyline, carriageway
  width, verge, sidewalk sides, service/lit/unpaved flags, bridge deck), `areas` (yard, park, water, field, wood,
  paved), `fences` (material, top width, see-through gap, `Source`), `props` (bins, dumpsters, trees, lamps, drains,
  decks, hedges, ...), fence `openings`, `drainpipes`, `trees` (climbing data for a tree prop), `roof_links`, `lots`,
  `yard_objects`, `interiors` and `stores`.
* `map/interior.rs`: levels, rooms, inner walls, passages with an aperture, furniture, stashes, windows.
  `map/stores.rs`: businesses with category, brand and weekly hours. `map/roofs.rs`: roof-to-roof jumps.
  `map/surface.rs`: `surface_height`, the one height a foot rests on.
* `validate()` checks sizes, finite in-bounds points, positive heights and widths, openings inside their fence,
  references to existing buildings and props, interiors and stores sorted by building, and a walkable spawn.
  `content_hash()` hashes a canonical encoding of every field, name included; the log records it.
* `build_index()` buckets buildings and lakes into 8 m cells so `is_blocked` (buildings and water block walking)
  stays cheap; it falls back to `is_blocked_scan` if features were added. `test_map()` is the 200 m test map.

## Modules

### Survival (`survival.rs`, `tuning.rs`; reads `tuning.ron`, `species.ron`)

* **Needs** run 0 (fine) to 1 (worst), except warmth (1 warm, 0 freezing). `body_update` runs each tick (each hour
  while asleep). Hunger and thirst rise at the tuned rate times the species multiplier, times `rest_drain_factor`
  while asleep or resting in a den. Moving adds fatigue (more when running). Resting removes it: `den_rest_per_hour`
  times den quality in a den, `open_rest_per_hour` outside, `sleep_rest_per_hour` times den quality (or
  `unsafe_rest_factor`) asleep. Warmth rises while resting in a den and falls otherwise (faster with mange).
  `ExposureWarning` fires at warmth 0.35, 0.15 and 0.
* **Health** takes damage from starving, dehydration, zero warmth, full fatigue, infection and poisoning. It heals
  only while resting in a den with hunger and thirst below their limits: `rest_heal_per_hour` times den quality,
  divided by 1 + ailments, half rate when awake.
* **Ailments**: limp (slower, no running), mange (faster heat loss), infection and poisoning (damage), starvation
  (slower; gained at `starving_at`, cleared below `starvation_clears_below`). Timers run during den rest only;
  poisoning wears off anyway. **Running** needs stamina (drains 0.002 a tick, regains 0.001), fatigue below
  `exhausted_at` and no limp; else the gait drops to walk.
* **Sources** come from the map: bins, dumpsters, fruit trees, takeaway at benches, gardens in yards, ponds and
  drains (unlimited), a pet bowl of food and water at each pet household's door, and `puddle_count` puddles at
  random walkable spots. Stock regrows `regrow_per_day` a day.
* **Interact** uses a source within `reach_m` of its edge: the most needed one, then the nearest. It refuses below
  `full_below` need or for food outside the diet, and journals `UseFailed` with the reason. Eating makes noise
  (`eat_noise_m` at bins and dumpsters, 40% elsewhere). Bins, dumpsters, takeaway, drains and puddles poison with
  `dirty_sick_permille`.
* **Sleep** (`SkipToActive`) is safe in a usable den; outside one each hour risks `unsafe_found_permille_per_hour`
  capture. It journals `Rested`. **Capture** comes from a human's `PlayerCaught`, a chasing pet within
  `pet_catch_range_m`, being found asleep, or `capture_player(.., PestControl)`. Below `badly_hurt_below` health it
  kills. Otherwise the animal wakes `days_min..=days_max` days later at the active-hours start, in the nearest bin
  or dumpster, with health at most `health_after`, hunger and thirst capped at `need_cap`, and
  `ailments_min..=ailments_max` new ailments. Human `vigilance` rises.
* **Run end**: death (captured badly hurt, or health 0: thirst, starvation, exposure, exhaustion, else illness),
  `day > season_days`, or a won takeover. `RunEnded` is journaled; later steps return `RunOver`.

### Species (`species.rs`; reads `species.ron`)

`Species` is the playable enum (11 mammals): `name` is the log word, `data_id` the `species.ron` id. `active_hours`
is fixed in code. Every speed comes from the data, through the body's `Traits` (walk and run times power). `SpeciesDb::load` parses regions and species (kind, regions, active hours, diet, senses, size, speed, carry,
squeeze, jump, abilities, shelters, stance, flight distance, pet reactions, tricks, regard) with named errors.
Birds must fly; mammals must not; every region needs two playable species. `eligible(region)` returns playable
mammals and crew-only birds in file order. The player's diet and shelters come from the data; crew animals use the
data's active hours, speeds and carry weights.

### People and pets (`humans.rs`, `humans/*`)

* **Population** comes from the plan (`humans/plan.rs`: what phase 2 of the map generation hands the sim): every
  household (`HouseholdPlan`) with its people (`Resident`: role, age, senses, height, speeds, `Tendencies`, and every
  act of their week) and its dogs and cats (`PetPlan`, the same acts), their homes (`Property`), the things animals
  meddle with (`Thing`), cars, garage doors, streetlamps, daylight, and the 0.5 m `WalkGrid` of blocked cells and
  cover heights. `populate` gives each person and pet an `EntityId` and a body. The runtime state per person or pet is
  a `Life` (posture, act, reaction, facing, head) and a `Mind` (awareness of each animal); `Household` is the
  runtime view of a home the other modules read (door, kerb, bin, yard, lights, `resolve`).
* **Carrying out the plan** (`run.rs`): acts run in order, each waiting for its time (`Walk` a path, `Stay`, `Sit`,
  garage doors, getting in and out of cars, `Drive` a route, `Away`); the week repeats. Out of doors the body walks
  the path (a body that makes no headway for 3 s is set down at its next waypoint and counted in
  `stuck_fallbacks`); indoors it slides along the path with the body parked. `settle` puts everyone where the plan
  has them after a skip or a capture; owners planned to be out on their lot during the skipped time find any mess
  left there.
* **Senses** (`senses.rs`), no randomness: sight has a sharp centre, a near periphery and a far periphery that only
  catches movement; strength is zone x nearness x size x motion x light, where range shrinks with the square root of
  light and of the animal's size, and nothing is seen through the cover grid. Light is daylight with 40 minutes of
  dusk, streetlamp pools, lit windows of homes with someone awake inside, and tripped motion-sensor lights. Hearing
  is a noise radius times the listener's hearing (0.5 indoors, 0.3 asleep). Footfalls are noise by motion (sneak
  0.6 m, walk 2.5, climb 3, run 5) times the surface (grass 0.7, paving 1, decking 1.5, roofs 1.7). Dogs and cats
  smell an animal within their smell range (a quarter of it through walls).
* **Reactions**: awareness of each animal rises with sight and smell (times `0.6 + 0.8 * watchful`, times 1 +
  neighbourhood vigilance, times 1.5 for 90 s after a chase) and decays when unsensed; a sound only raises it to just
  past noticing. Noticed (0.35): they look. A loud noise (6 m or more): a curious person goes to look, and an awake,
  curious person indoors comes out of the nearest door to look. Spotted (1.0): a territorial person (0.35 or more)
  or a dog chases, a cat chases what is no bigger than itself; others shoo from where they stand (a dog barks, a cat
  hisses). A chase ends caught (0.75 m, the animal low enough to reach: 1.4 m for a person, 0.8 m for a dog), out of
  reach, lost (3 s unseen), too long (14 s) or too far (28 m). The player caught is `PlayerCaught` (the capture
  rules in survival). Spotted in their own garden, the household remembers an incident.
* **Things and jobs**: `Eat` (seeds one by one, then the plant), `Dig` (diggers only: beds, pots, compost), `Lift`
  (a bin's lid; only an animal that opens lids), `Rummage` (an open or tipped bin, the compost, a barbecue's grill), eating a pet's bowl (4 s), each with its own
  time, noise and food (`JobKind::profile`); `Knock` (pots, chairs, bins; a tipped bin spills). Digging, tipping and
  rummaging leave a mess, except a bin rummaged through its lifted lid (quieter, and nothing to see); an owner who later sees it (within 20 m, a clear line) reports an incident.
* **Memory and defences** (`defence.rs`): incidents per household, place and species. Each place has a ladder (bin:
  bungee, brick; garden: motion light, mesh, trap; pet door; den: pest control, cleared). Step `n` is built at
  `1 + n * resolve` incidents (`resolve` 1 for a territorial household, 2 for a patient one) and journaled as
  `DefenceAdded`. Every defence does something: a bungee or brick keeps the lid on (a brick also stops a bin being
  tipped), mesh keeps animals out of the beds, a motion light floods the yard for 30 s when an animal moves near
  the house at night, a trap catches an animal 2 s into a job in that garden (`TrapSprung`; the player is captured).
  Other modules make noise with `emit_noise` / `emit_noise_by`.

### Dens (`dens.rs`; reads the species' shelters)

* A **site** is a building, prop or area within `den_reach_m` that offers a shelter type the species uses. Standing
  still 100 ticks at a site, or sleeping there, claims it.
* Each night of use (sleeping there, or 1200 ticks of rest) improves it: bedding (1 night), hidden entrance (2),
  second exit (4), food stash (6). Rest quality is 1.0 plus 0.2 bedding, 0.1 stash, 0.1 second exit.
* **Evidence** for the nearest household (within 25 m, or the home itself): 1 per second the player rests there
  with a household member outside within 10 m, 8 droppings a night used (3 with a hidden entrance), 2 per settled
  crew animal (halved when hidden), minus 2 on an idle day. At 30 the den is discovered and an incident reported. A
  day later (two with a second exit) it is cleared by a method set by its shelter type, for good.
* **Territory** radius in 16 m cells is `1 + crew + improvements/2 + reach`; reach grows a cell every 3 days held,
  up to 3. `settle_crew` puts a crew animal in the nearest owned den within 30 m (at most 4). `adopt_vacant` turns
  an abandoned home into a den nobody can discover.

### Crew, cred and trust (`crew.rs`; reads `species.ron`, `pacing.ron`)

* Two individuals of every species living in the map's region (or the player species' first region), each with a
  home at a shelter its species uses, a name, a personality (boldness, sociability, greed, patience) and a hunger
  that fills faster for small bodies. Awake animals forage at spots offering their food or wander near home; asleep,
  they go home. They flee people inside `flight_m * stance * (1.5 - boldness)` and feared dogs within 8 m.
* **Meeting**: from `first_contact_day`, within 5 m of an awake animal or 3 m of a sleeping one. First trust is
  `0.05 + 0.10 * sociability + 0.10 * cred/100`.
* **Cred** (0 to 100) sets the `CredTier`: stranger, newcomer (10), known (25), respected (50), pillar (75).
  **Trust** is per animal, 0 to 1. Every change is journaled with its `CrewCause`.
* Eating gives two portions to share. `Share` needs the animal awake, hungry (0.2 or more) and able to eat it;
  feeding one at 0.6 or more counts as helping. A `Promise` is kept by sharing within 2 days. Broken promises,
  ignoring a trusting animal for `2 + 3 * patience` days, captures and bad splits cost trust and cred. Other modules
  use `help`, `scheme_result` and `split_loot`.

### Calls (`calls.rs`)

The player only asks. Signals (`warn`, `come`, `escape`) need newcomer and reach every awake animal within 25 m.
Squad orders (`follow`, `stay`, `decoy`) are directed requests that need no cred, only the animal's trust: a
follower keeps 1.5 m from the caller; a stayer keeps still at the place and keeps watch, chirping (5 m) and
journaling `LookoutAlarm` when a person or dog comes within 12 m; a decoy runs to the place, calls every 1.5 s until
someone gives chase, leads the chase to a refuge (`decoy_refuge`: a solid fence top or a tree 12 to 20 m off that the
chaser cannot walk round, 8 m from anyone else out of doors, and not run to past them), keeps away from the nearest
of all its chasers, waits at its foot while the chaser is still coming, goes up when they are close, runs
straight away from a chaser closing in on the ground, lies low until nobody is after it or near, and then follows
again. Each order is carried out by the animal's own body. An animal that trusts you completely always heeds.
Directed requests (`send-scout`, `send-forage`) need known, a met, awake animal with trust 0.3, and earshot; relayed
ones need respected and a chain of trusted, awake animals (birds pass it 90 m, mammals 35 m). Delay is distance at
20 m/s plus 10 ticks plus 60 per relay hop, then a reaction time shorter for trusting animals. On hearing, an animal
heeds with `min(0.10 + 0.85 * trust, 0.95)` times its distraction (at full trust it always heeds); otherwise it mishears (a place 8 to 20 m off)
or forgets. Relayers drop calls the same way. Frightened animals drop orders. Schemes and loot issue orders
through `dispatch` and `assign`. Every outcome is journaled.

### Schemes and loot (`schemes.rs`, `loot.rs`; reads `schemes.ron`)

* **Pitch**: cred at least `min_cred`, no run active, a prop of the target kind within 6 m of the drawn point, an
  escape route walkable and at least 6 m from it. Animals within 25 m are asked for the staged roles (or a best
  fit). `consider` decides each deterministically: met, awake, a free slot, a raider ability, appetite for the loot,
  and trust above `trust_needed`. Refusals are journaled. A pitch needs a raider.
* **Execution**: animals reach their posts through calls (1200 ticks at most). The raider works `work_ticks`. Heat
  rises by `heat_rate * pressure` (people and dogs within 30 m, weighted by alertness), times 1.5 with no lookout in
  place and 0.7 with a distraction in place. Stingers sound at 0.35, 0.65 and 0.9. An animal leaves once heat
  passes its `bail_heat`. The lookout fires the agreed signal (scatter or regroup) when anyone nearby is
  suspicious. Heat 1.0 blows the scheme. Carriers haul up to their `carry_kg` to the escape route, where it is
  cached. Success adds trust 0.04 to each participant and cred 1.5; a blown scheme costs both. Successes, blown
  schemes and empty hauls report an incident to the nearest household.
* **Loot**: a cache is guarded while the player is within 10 m. Every 40 ticks a free, awake animal within 40 m that
  eats the food may raid an unguarded one (`(0.2 + 0.6 * greed) * (1 - 0.5 * trust)`). `SplitLoot` pays each helper
  by role weight (raider 3, carrier 2, lookout 2, distraction 1.5) times 1.0, 0.9 or 0.4 (generous, fair, greedy).
  Under 0.8 of a fair share costs trust and cred.

### Sabotage and takeover (`sabotage.rs`, `sabotage/epilogue.rs`)

Nothing here harms a person or pet. Each home has tolerance 100 (120 for patient households). Eight schemes cost 6
to 14, less 20% per `watch` level (at most 3). The player must be within 14 m of the home; a scheme repeats on a
home after an hour; night noise needs darkness. Sabotage is not done in front of them: it is refused while anyone of
the household out of doors has noticed you, and it makes a noise (gnawing 3 m up to night noise 20 m) that sends
people to look. At tolerance 0 the household moves out with its pets and the
home becomes a den. Each day change: a sweep at 3 incidents since the last (+12, watch up, nests cleared), +2 on a
quiet day, and a street meeting at 6 incidents, at most every 2 days (+8 for all, watch up). `Takeover` needs 1 or
2 homes left; it gains `1 + met crew` a tick while the player is within 40 m of one, and wins at 400. `epilogue`
computes the rewilded map and end-of-run notes.

### Tricks (`tricks.rs`; reads `tricks.ron`)

A trick only unlocks an `Interaction`; it never changes a stat. It is learned by doing (events: `Ate*`, `Drank`,
`Slept`, `Spotted` at most once per 5 s; or seconds within 2.5 m of a prop kind) or by watching an awake crew
animal of a named species within 8 m. The first completed way wins; `TrickLearned` is journaled. Other code asks
`TricksState::can(interaction)`.

## Data files

All live in `assets/data/`, compiled in. Loaders reject unknown and missing fields and name the record and field
in every error. A bundled file that fails to load panics or gives `SimError::InvalidData`.

| File | Loader | Holds |
|---|---|---|
| `species.ron` | `SpeciesDb::load` | Regions and 25 species (11 playable mammals, 14 crew birds) |
| `tuning.ron` | `Tuning::load` | Season length, needs, per-species rates, sources, health, capture |
| `pacing.ron` | `Pacing::load` | Starting hunger and thirst (0 to 0.6), `first_contact_day` (1 to 15) |
| `schemes.ron` | `schemes::load_templates` | Templates: target, loot, roles, work time, heat, cred, trust |
| `tricks.ron` | `TrickDb::load` | Tricks, checked against `species.ron` for species, abilities and diet |

`ron.rs` parses the subset these files use: named and anonymous structs, tuples, lists, strings with `\" \\ \n`
escapes, numbers, bare identifiers, `//` and `/* */` comments and trailing commas. Duplicate fields are errors.

## Action log and replay

`Recorder::new(sim)` wraps a sim at tick 0 and records each successful step; a failed step records nothing.
`ActionLog::to_text` and `ActionLog::parse` use this format (`core/log.rs`):

```text
urban-life-log 2
seed 42
species raccoon
map_hash 0123456789abcdef
plan_hash 0123456789abcdef
plan when=2026-05-16T19:00 residents=all stage=life days=7
ticks 3
c 0 move 1000 0 run
c 1 call send-scout 7 1200 800 1
c 2 skip
h 00000000deadbeef      (one per tick)
```

Command words: `move X Y GAIT`, `jump`, `eat THING`, `stop_eating`, `job eat|dig|rummage|lift THING`,
`knock THING`, `chatter`, `skip`, `use`, `share`, `promise`, `call KIND WHO|- X_DM Y_DM 0|1`,
`role WHO ROLE|-`, `pitch TEMPLATE TX TY EX EY scatter|regroup`, `split generous|fair|greedy`,
`sabotage lights|wiring|nest|fence|drain|delivery|noise|lawn HOUSEHOLD`, `takeover`. Ticks never go backwards;
there is one hash line per tick, after the commands.

The `plan` line is the caller's (`place::PlanSpec`): how to plan the same people again. `Recorder::set_plan_note`
sets it.

* `replay::replay(&log, map, plan)` builds a fresh sim, checks the map and plan hashes, steps every tick and stops
  at the first `HashMismatch`, `MapMismatch`, `PlanMismatch` or `CommandFailed`. `load_log` and `save_log` do the
  file IO.
* `cargo run -p replay --bin replay -- LOG [--map NAME]` rebuilds the level (the `.run` note beside the log names
  the place and seed, else `--map`, default `test-map`; the `plan` line plans the people) and replays it. Exit code 0
  when every hash matches.
* `cargo run -p replay --release --bin soak -- [--preset NAME|all] [--days N] [--seed N] [--ticks N] [--save-log DIR] [--twice]`
  plays the headless season bot on each preset in parallel, through `Command`s only, replays every run and prints
  the report. Defaults: all presets, 60 days, seed 1. Exit code 0 when every run replays. `SOAK_TRACE=1` traces.
  The people live their week from the hour the species wakes. Real time makes a full season long: use `--ticks`.
  `--twice` is the end-to-end determinism check. Each run is played again from a freshly built level (`place::level`),
  and the final hash and tick count must match: map build, bot and sim together, where replay reuses one map. Any
  command the sim refused fails the run. Goals the bot found unreachable are reported. `--preset test-map --days 3
  --twice` runs offline.

## Adding a module

1. Create `src/foo.rs` with a `FooState` that implements `StateHash` over every field that affects behaviour, and a
   `pub fn step_foo(...)` taking `&mut Shared`, `&MapData` and the other states it needs. Declare it in `lib.rs`.
2. Anything of yours that moves gets a body: put a `motion::Driver` in `shared.movers.drivers` and steer it with
   `Movers::steer` each tick (never write its position). Add `pub foo: FooState` to `Modules`, initialise it in `World::new` (or populate it in `Sim::with_tuning`), add
   `m.foo.hash_into(&mut h)` to `World::state_hash` (a missing hash makes replay blind to the module), and call
   `step_foo` in `Sim::step` at its place in the fixed order.
3. Talk to other modules through their public functions and state, or scan the journal with a cursor. New journal
   events go in `EventKind`.
4. A new player input is a new `Command` variant: validate it in `Command::validate` and `Sim::validate_commands`,
   print and parse it in `core/log.rs`, and apply it in `Sim::step`.
5. Data goes in `assets/data/foo.ron`, compiled in with `include_str!`, with a loader that names every bad field.
   Use only seeded `Rng`s, ordered collections and no IO. Check that a recorded run still replays.

## Mechanics check

`cargo run -p replay --release --bin mechanics -- AREA.json... [--seed N]` builds each place's level (the garden
stage at 14:00, the neighbourhood at 21:30 and at 17:50) and checks the mechanics through commands only:

* **Stealth measurements** against the gardener's own senses: seconds to be spotted 4 to 10 m in front by gait (still,
  sneak, walk, run), by day and at night, behind cover against in the open, footfalls heard on grass against paving,
  and a dog smelling an animal it cannot see. Hard checks: faster is spotted no later; running in the open is
  spotted; the dark hides at least as well; cover hides; a harder surface is heard no later; a dog's nose works.
* **Mischief tasks**, each played by a careful script and scored (done, spotted, caught, times heard, food, seeds,
  mess, mess found, defences put up): a seed raid sneaking and running, a decoy-assisted raid with a lookout, a bin
  tipped and rummaged against its lid lifted (a raccoon), a bed dug up at dusk and left for the owners to find while
  the squirrel sleeps, a bbq's grill scraped and a pet bowl emptied at night. Hard checks: sneaking is spotted no more
  than running; the lifted lid is heard less; the raccoon gets in; the dug bed's mess is found and the household puts
  up a defence; the squad raid gets more seeds unseen; the grill and the bowl give food; and every task plays
  differently (no two signatures alike; the grill and bowl raids are left out of that, a scraped grill playing much
  like a tipped bin).
* **Errands**: a trusted squad mate (the player made a known face for the test) sent to scout reports exactly the
  people out within `calls::SCOUT_M` of it, by the gardener and away from everyone; sent to forage it eats where
  there is food it eats and says there is nothing where there is none.
* **Sabotage** by a home at night: gnawing the garden lights and a night of noise each wear the household's patience
  down, neither can be repeated at once, and the noise is heard at least as much as the gnawing.
* **A trick**: a raccoon tips a household's bin night after night until the owners, finding the mess, stand it up and
  put a bungee cord on it; the cord stops the lid until the raccoon has lingered by bins long enough to learn to
  unhook one (`unhook_bungee`), and then the lid comes up.

Exit code 1 on a hard failure. `MECH_TRACE=1` traces the scripts.
