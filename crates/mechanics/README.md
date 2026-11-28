# mechanics

The middle level: where actions are combined into tasks and game rules, and run on real places. It wraps the
low-level `sim::Sim` in a `Play`. Every body still moves by the sim's body rules, and every person still carries out
the map generation's plan. Here are the things that combine those primitives:
- the player's survival and dens;
- the crew and the squad, and the calls that steer them;
- schemes and loot, sabotage, tricks;
- the scripted tasks that check it all on set locations (`tasks`).

The game (`crates/client`), when there is one, adds meaning on top.

## Play (`lib.rs`)

```rust
let mut play = Play::new(SimConfig { seed, species }, map, plan)?;
let hash = play.step(&[Command::Move { x: 1000, y: 0, gait: Gait::Run }, Command::Interact])?;
let (w, crew, events) = (play.world(), &play.modules.crew, play.journal());
```

* `Play::new` builds the `Sim` and the mechanics state: the crew, calls, loot, sabotage and survival sources.
  Hunger and thirst start at the `pacing.ron` values. `Play::with_tuning` takes other tuning; logs do not record
  tuning.
* Accessors: `sim`, `world` (the sim's world), `modules` (the state below), `journal` (every event, the sim's
  included), `rules`, `is_over`, `map`, `map_hash`, `plan_hash`, `seed`, `tick`, `state_hash`.
  `recruit_squad_mate(species, name, at)` stages a squad mate for a dev level or a task.
* `Shared` is the sim's shared state plus this level's journal: the modules take `&mut Shared` and push their
  events. The sim's own defence-incident calls write to the sim's journal, which `Play` merges after each step.
* Hard rules, as in the sim: real time, seeded `Rng`s only (crew, calls and loot each own one, seeded from the run
  seed xor a constant), ordered collections, every state field hashed. `state_hash` combines the sim's hash, the
  journal length and every module's state.

### Commands (`command.rs`)

The sim's commands (`Move`, `Jump`, `Eat`, `StopEating`, `Job`, `Knock`, `Chatter`, `SkipToActive`) pass straight
through. This level adds:

| Command | Meaning | Limits |
|---|---|---|
| `Interact` | Eat or drink at the best source in reach | One per tick |
| `Share`, `Promise` | Feed, or promise food to, the nearest crew animal | One each per tick |
| `Call { kind, who, x_dm, y_dm, relay }` | A signal or a directed request; place in decimetres | One per tick; place inside the map; no `send-scheme` |
| `AssignRole { who, role }` | Stage a role for the next pitch (`None` removes it) | The animal exists and is met |
| `Pitch { template, target, escape, signal }` | Pitch a scheme to the animals gathered round | One per tick; template exists; places inside the map |
| `SplitLoot { mode }` | Split the cache beside the player | One per tick |
| `Sabotage { kind, household }` | A sabotage scheme at a home | One per tick; `SabotageState::check` |
| `Takeover` | Start the final takeover | One per tick; `SabotageState::check_takeover` |

### Step order (part of the determinism contract)

1. Refuse every step once the run has ended (`RunOver`). Validate all commands.
2. Survival turns the requested gait into the one the body allows, and scales the move by the ailment speed factor.
3. `Interact`, `Share`, `Promise`, `Call`, then the scheme commands in the order given.
4. `step_survival`. Then the player's knacks are set from the tricks known. Then `step_crew`, `step_calls`,
   `step_schemes`, `step_loot`, `step_sabotage` (a won takeover ends the run) and `step_tricks`. All of these steer
   their bodies through the sim's `Movers`.
5. `Sim::step`: the people, every body's move, the clock.
6. Merge the sim's new events into the journal, then:
   - a started meal counts towards the seeds eaten;
   - a skipped day is slept (`SurvivalState::sleep`);
   - food from a finished job lowers hunger;
   - `resolve_captures`, `step_dens` and the season check.

## Modules

### Survival (`survival.rs`, `tuning.rs`; reads `tuning.ron`, `species.ron`)

* **Needs** run from 0 (fine) to 1 (worst), except warmth (1 warm, 0 freezing).
  - Hunger and thirst rise at the tuned rate times the species multiplier, and slower while resting.
  - Moving adds fatigue, and resting removes it (den quality counts).
  - Warmth rises while resting in a den and falls otherwise.
  - `ExposureWarning` fires at warmth 0.35, 0.15 and 0.
* **Health** takes damage from starving, dehydration, cold, full fatigue, infection and poisoning. It heals only
  while resting in a den with hunger and thirst low.
* **Ailments**: limp, mange, infection, poisoning and starvation. Running needs stamina, fatigue below
  `exhausted_at` and no limp; otherwise the gait drops to walk.
* **Sources** come from the map: bins, dumpsters, fruit trees, takeaway, gardens, ponds, drains, pet bowls and
  puddles. Stock regrows daily.
* **Interact** uses a source within `reach_m`: the most needed one, then the nearest. A refusal journals
  `UseFailed`. Eating makes noise, and dirty sources can poison.
* **Sleep** is safe in a usable den. Outside one, each hour risks capture. It journals `Rested`.
* **Capture** comes from a person's `PlayerCaught`, a chasing pet, being found asleep or pest control.
  - Badly hurt, the animal dies.
  - Otherwise it wakes days later in the nearest bin, weakened, and the neighbourhood's vigilance rises.
* **The run ends** with death, the end of the season or a won takeover. `RunEnded` is journaled.

### Dens (`dens.rs`)

* **Claiming**: a site (a building, prop or area offering a shelter the species uses) is claimed by standing still
  100 ticks there or by sleeping there.
* **Improvements**: nights of use add bedding, a hidden entrance, a second exit and a food stash. Each one raises
  rest quality.
* **Discovery**: evidence builds up for the nearest household. At 30 the den is discovered and an incident is
  reported. It is cleared a day or two later.
* **Territory** grows with the crew, the improvements and the days the den is held. `adopt_vacant` turns an
  abandoned home into a den.

### Crew, cred and trust (`crew.rs`; reads `species.ron`, `pacing.ron`)

* **The animals**: two of every species in the region, each with a home, a name, a personality and a hunger.
  - Awake, they forage or wander near home; asleep, they go home.
  - They flee people and feared dogs.
* **Meeting**: from `first_contact_day`, close to an awake or sleeping animal.
* **Cred** (0-100) sets the `CredTier`: stranger, newcomer (10), known (25), respected (50), pillar (75). **Trust**
  is per animal, from 0 to 1. Every change is journaled with its cause.
* **Sharing**: `Share` feeds a hungry, awake animal. A `Promise` is kept by sharing within 2 days. Broken
  promises, neglect, captures and bad splits cost trust and cred.

### Calls (`calls.rs`)

The player only asks.
* **Signals** (`warn`, `come`, `escape`) need newcomer and reach every awake animal within 25 m.
* **Squad orders** (`follow`, `stay`, `decoy`) need only trust:
  - a follower keeps 1.5 m from the caller;
  - a stayer keeps watch, chirping and journaling `LookoutAlarm` when a person or dog comes within 12 m;
  - a decoy calls until chased, then leads the chase to a refuge (`decoy_refuge`: a fence top or tree 12-20 m off,
    clear of others), evades, climbs when the chaser is close, and lies low until nobody is after it.
* **Directed requests** (`send-scout`, `send-forage`) need known and earshot. Relayed ones need respected and a
  chain of trusted, awake animals.
* **Hearing**: the delay is distance, reaction time and relay hops. An animal heeds with
  `min(0.10 + 0.85 * trust, 0.95)` times its distraction, and at full trust it always heeds. Otherwise it mishears
  or forgets.
* Every outcome is journaled.

### Schemes and loot (`schemes.rs`, `loot.rs`; reads `schemes.ron`)

* **Pitch** needs:
  - cred at least `min_cred`;
  - a prop of the target kind near the point;
  - a walkable escape route.

  Animals within 25 m are asked for the roles and decide deterministically. A pitch needs a raider.
* **Execution**: the animals reach their posts through calls. Heat rises with nearby people and dogs (less with a
  lookout or a distraction in place), and stingers sound as it climbs.
  - An animal leaves once heat passes its `bail_heat`, and heat 1.0 blows the scheme.
  - Carriers haul to the escape route, where the haul is cached.
  - Results change trust and cred and report incidents.
* **Loot**: a cache is guarded while the player is within 10 m. Free animals may raid an unguarded one.
  `SplitLoot` pays by role weight, times the mode: generous, fair or greedy.

### Sabotage and takeover (`sabotage.rs`, `sabotage/epilogue.rs`)

Nothing here harms a person or pet.
* **Tolerance**: each home starts at 100 plus 20 per `resolve` step above 1 (from the household's plan). Eight
  schemes wear it down. They are refused while anyone of the household has noticed you, and they make noise.
* **Moving out**: at tolerance 0 the household moves out with its pets, and the home becomes a den.
* **Pushback**: sweeps and street meetings push back.
* **Takeover** needs 1 or 2 homes left, and wins at 400. `epilogue` computes the rewilded map and the end-of-run
  notes.

### Tricks (`tricks.rs`; reads `tricks.ron`)

* **Learning**: a trick is learned by doing (eating, drinking, sleeping, being spotted, lingering near a prop kind)
  or by watching an awake crew animal. `TrickLearned` is journaled.
* **Unlocking**: a trick only unlocks an `Interaction`, and other code asks `TricksState::can`.
* **Knacks**: the unlocks the people react to become the sim's knacks for the player each tick:
  - lift a lid, unhook a bungee, tip a weighted bin;
  - dig under mesh (`DigUnder` or `DigGrubs`);
  - freeze.

## Data files

All are compiled in from `assets/data/`. Their loaders reject unknown and missing fields and name the record and
field in every error.

| File | Loader | Holds |
|---|---|---|
| `tuning.ron` | `Tuning::load` | Season length, needs, per-species rates, sources, health, capture |
| `pacing.ron` | `Pacing::load` | Starting hunger and thirst, `first_contact_day` |
| `schemes.ron` | `schemes::load_templates` | Templates: target, loot, roles, work time, heat, cred, trust |
| `tricks.ron` | `TrickDb::load` | Tricks, checked against `species.ron` |

## Action log and replay (`log.rs`, `replay.rs`)

`Recorder::new(play)` wraps a `Play` at tick 0 and records each successful step. The text format:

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

The command words are `move X Y GAIT`, `jump`, `eat THING`, `stop_eating`, `job eat|dig|rummage|lift THING`,
`knock THING`, `chatter`, `skip`, `use`, `share`, `promise`, `call KIND WHO|- X_DM Y_DM 0|1`, `role WHO ROLE|-`,
`pitch TEMPLATE TX TY EX EY scatter|regroup`, `split generous|fair|greedy`,
`sabotage lights|wiring|nest|fence|drain|delivery|noise|lawn HOUSEHOLD` and `takeover`.

* `replay::replay(&log, map, plan)` builds a fresh `Play`, checks the hashes, and stops at the first mismatch.
* `cargo run -p mechanics --release --bin replay -- LOG [--map NAME]` rebuilds the level and replays the log.
* `cargo run -p mechanics --release --bin soak -- [--preset NAME|all] [--days N] [--seed N] [--ticks N] [--twice]`
  plays the headless season bot (`soak.rs`) on each preset, through commands only, and replays every run.
  `--twice` also replays from a freshly built level: map build, bot and sim together.

## Tasks on set locations (`tasks.rs`, `cargo run -p mechanics --release --bin mechanics -- AREA.json...`)

This builds each place's level and plays the tasks through commands only. The levels are the garden stage at
14:00, and the neighbourhood at 21:30 and at 17:50. The task scripts (`go`, `work`, `seed_raid`, `bin_raid`,
`bed_dig`, `thing_raid`, `errand`, ...) are public, so new combinations are written here.

* **Stealth**, measured against the gardener's senses: the time to be spotted by gait, by day and at night, behind
  cover, on grass against paving, and a dog's nose.
* **Mischief tasks**, each scored (done, spotted, caught, heard, food, seeds, mess, found, defences):
  - a seed raid, sneaking and running;
  - a decoy-assisted raid with a lookout (the decoy sent somewhere the gardener can see);
  - a bin tipped against its lid lifted;
  - a bed dug at dusk and found by the owners;
  - a bbq grill and a pet bowl.

  Every task must play differently.
* **Errands**: scouting reports exactly the people near; foraging finds food where there is some.
* **Sabotage** wears the household down, and the noise is heard.
* **A trick**: the bungee stops a raccoon until it learns to unhook it.

The exit code is 1 on a hard failure. `MECH_TRACE=1` traces the scripts.

## Reach on real maps (`--bin reach`)

`cargo run -p mechanics --release --bin reach -- AREA.json... [--seed N]` floods every roster individual's reach
from the spawn. The hard check is that every garden and every house is reached by some individual.

## The sandbox and dev levels (`crates/client`)

```
urban_life --sandbox --map NAME|latlon:LAT,LON [--size M] [--species ID] [--at X,Y] [--heading DEG]
           [--hour H] [--cam third|first|free] [--cam-pitch DEG] [--cam-distance M] [--screenshot OUT.png] [--quit-after S]
urban_life --dev-level PLACE [--script NAME]
```

* **The sandbox** drives one animal with the sim's controller. When a dev level is loaded, people and pets run in
  a `Play` around it.
* **Window**: fullscreen; F11 or Alt+Enter toggles. Scripted and screenshot runs open a 1600 x 900 window.
* **Controls** (`pointer.rs`):

  | input | does |
  |---|---|
  | mouse | look (the cursor is captured) |
  | WASD, Shift, Ctrl or right button | move, run, sneak |
  | Space or left button | jump |
  | wheel | zoom; all the way in is first person |
  | Esc | free the cursor: right-drag looks, left click on the ground or the map walks there (Shift: runs) |
  | M | full map (`minimap.rs`; the corner minimap is always on) |
  | Tab, 1-9 | switch animal |
  | G | reach view |
  | C or middle button, F | cycle the camera, free camera |
  | F3 | detail overlay |
  | F4 | mark |

* **The follow camera** stays out of buildings (`drive::clear_camera`).
* **Scripts**: `--script course`, `--script route --route "X,Y .."` and `--script explore`.
* **Dev levels** (`devlevel.rs`) run the requirement scripts (sneak-behind, eat-front, decoy) on a real place
  (`tools/check_client.ps1`).
* **Marks** (`marks.rs`): F4 writes a block to `<data_dir>/marks/marks.md` with:
  - the position, height and place;
  - the surface and the nearest street;
  - the lot, buildings, fences, yard objects and props around;
  - a screenshot.

  The position is logged each second to `trail.csv`. `mapgen probe AREA.json X,Y` explains a spot.
