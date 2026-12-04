# sim

The low-level simulation: bodies and how they move (`motion`), the map, and the people and pets carrying out the
plan the map generation wrote. It decides nothing about how anyone lives or reacts. Every behaviour comes from the
plan (`humans::plan`: acts, reflexes, defence ladders), and the sim executes it. Anything that combines actions into
tasks or game rules (survival, squads, tasks and operations, calls, combat, sabotage, tricks, dens) lives one level
up, in `crates/mechanics`, which wraps this `Sim`. How the client draws it is at the end.

## Hard rules

* **No dependencies, no IO.** `[dependencies]` is empty: no engine, wall clock or OS randomness. Data is compiled
  in with `include_str!`.
* **Fixed tick, real time.** One `step` is 1/20 s (`TICKS_PER_SECOND = 20`, `DT`), and a second on the clock is a
  real second: nothing is scaled. The only way past hours is to sleep them (`SkipToActive`).
* **One body rule for everyone.** The player, the animals a higher level adds, people and pets each have a body
  (`motion::Body`), driven by the same controller (`motion::Driver`) over the same 3D world (`motion::World3D`).
  - Whoever moves a body only sets what it asks for this tick (`Movers::steer`).
  - `Movers::step` moves them all at the end of the tick, in three controller ticks of 1/60 s each, and
    `Shared::bodies` follows.
  - Bodies not moving under their own power (indoors, away, in a car, sitting) are parked.
* **The sim executes, it does not decide.** A person's day is a list of timed acts. How alert they are, whether
  they investigate a noise, whether and how long they chase, and when a household puts up which defence are all
  numbers and flags in the plan (`Reflexes`, `DefenceStep`). The sim reads no personality traits.
* **Seeded randomness and ordered collections only.** `Rng` is PCG-XSH-RR 64/32, seeded with the run seed. Iterate
  a `Vec`, a `BTreeMap` or in `EntityId` order. No `HashMap`.
* **Hash every state field.** `World::state_hash` covers `Shared` (every body's position, height, heading, mode and
  parking) and `HumansState`, floats by bit pattern (`core/hash.rs`). The map and the plan are hashed once
  (`content_hash`, `humans::plan_hash`); the journal counts by its length.
* **Never silent.** Bad input is a `SimError`.

## API

```rust
let mut sim = Sim::new(SimConfig { seed, species }, map, plan)?;
let hash = sim.step(&[Command::Move { x: 1000, y: 0, gait: Gait::Run }])?;
let w = sim.world();
```

* `Sim::new(config, map, plan)`:
  - validates and indexes the map and builds the traversal world;
  - hashes the map and the plan, and starts the clock at the plan's start time;
  - gives the player a body at the spawn, and populates the people and pets from the plan
    (`HumansState::populate`).
* Accessors: `world`, `world_mut` (for the level above, which moves its own bodies through `Shared::movers`),
  `parts` (the world mutably plus the map), `map`, `map_hash`, `plan_hash`, `seed`, `tick`, `state_hash`.
* **Errors** (`SimError`): `InvalidMap`, `InvalidCommand`, `NotInactive` (`SkipToActive` during active hours),
  `RunOver` and `InvalidData` (used by the level above). A failing `step` changes nothing.

### Commands (`core/command.rs`)

| Command | Meaning | Limits |
|---|---|---|
| `Steer { strides, manual }` | What the player's body is asked for each of the tick's three 60 Hz steps: permille axes, +x east, +y north (longer than 1000 is normalised), gait, jump pressed, jump held. `manual` hands the climb to the player: push up, pull down, let go to hang, jump to hop off | One per tick, axes within ±1000 |
| `Jump` | Crouch, then jump in the move's direction | One per tick |
| `Eat { thing }`, `StopEating` | Eat the seeds (then the plant) in a pot or bed; a start is journaled as `EatStarted` | One each per tick; the thing exists |
| `Job { thing, kind }` | Dig, lift a lid, rummage (`humans::JobKind`) | One per tick; the thing exists |
| `Knock { thing }` | Push a pot, chair or bin over | One per tick; the thing exists |
| `Chatter` | An alarm call (14 m) | One per tick |
| `SkipToActive` | Sleep to the next active-hours start | One per tick, outside active hours |

### Step order (`step.rs`; part of the determinism contract)

1. Validate all commands.
2. `SkipToActive`: jump the clock, `HumansState::settle`, journal `DaySkipped`.
3. `Move` and `Jump` become the player's body's input.
4. `Eat`, `StopEating`, `Job`, `Knock`, `Chatter`.
5. `step_humans`.
6. `Movers::step`: every unparked body moves by its input.
7. Advance the clock and the tick. Return the state hash.

### World, journal and clock

* `World { shared, modules }`. `Shared` holds:
  - `tick`, `rng`, and `ids` (a monotonic `EntityId` allocator; ids start at 1 and are never reused);
  - `clock`, `species` and `player`;
  - `bodies`, a `BTreeMap<EntityId, Body>` with `pos`, a unit `heading` and `z` (feet above the ground);
  - `movers` (every body and its controller) and `journal`.
* `Modules` holds `species` and `humans`.
* The journal (`Vec<Event>`) carries the sim's own events: `DaySkipped`, `AlertChanged`, `PlayerCaught`,
  `DefenceAdded` and `EatStarted`.
* The clock (`clock.rs`) runs 72 000 ticks per hour (real time). Days start at 1. Night is 20:00 to 06:00.
  `ActiveHours` is a half-open `[start, end)` window that wraps midnight.

### Knacks (`humans::Knack`)

A knack lets an animal past one defence: `LiftLid`, `UnhookStrap`, `TipBin`, `DigUnder`, `FreezeStill` (keeping still
reads as frozen to watchers). `HumansState::knacks` lists each animal's knacks. The level above sets them; the sim
only checks them.

## Motion (`motion.rs`, `motion/*`)

The body rules decide what a body can do on a `MapData`: walk, run, sneak, squeeze through holes, run along fence
tops, climb walls, pipes and trees, jump between roofs, drop. Every body the sim moves uses them, through one
controller.

### The body: traits (`traits.rs`)

An individual's numbers come from four inputs:

| input | effect |
|---|---|
| species row in `assets/data/species.ron` | adult baseline: `length_cm`, `mass_kg`, `speed`, `squeeze_cm`, `jump_ms` (take-off speed), `abilities` |
| age stage | size factor (juvenile 0.75-0.85, subadult 0.90-0.95, adult and old 1.0) and vigor (0.92, 0.98, 1.0, 0.85) |
| body condition `bcs` 1-9 (5 ideal) | `mass_mult = 1 + 0.12 (bcs - 5)`, `girth_mult = 1 + 0.08 (bcs - 5)` |
| seed | size roll ±5 %, vigor roll ±4 % (none for an authored individual with a fixed `size`) |

`Traits::derive`, with `size = age_f × size_roll`:

```
length_cm   = species.length_cm × size
mass_kg     = species.mass_kg × size³ × mass_mult
lean        = clamp(1 / mass_mult, 0.6, 1.05)
power       = sqrt(lean) × vigor
squeeze_cm  = species.squeeze_cm × size × girth_mult
take_off_ms = species.jump_ms × power
run_ms      = species.speed.run × power
run_up_ms   = min(0.25 × species.speed.run, 1.5) × power   added to a jump after 3 m of flat run-up
```

A person's or pet's traits are given outright from the plan: a person's body is 40 cm deep, steps up 0.3 m, fits a
gate and cannot climb; a cat climbs, a dog does not. `roster()` is the sandbox's authored individuals:
- Biscuit, a fat adult raccoon;
- Pip, a juvenile grey squirrel;
- Ember, a lean adult red fox;
- Moss, an old opossum;
- Tuck, an adult brown rat.

### The rules: judge (`judge.rs`)

Every map feature asks the body one question: `fn(&Traits, &Feature) -> Verdict`, with `margin = ability / demand`.
A margin of 1.15 or more is `Clear`. From 1.00 to 1.15 it is `Stretch`: allowed, with 0.35 s to recover, sliding to rest. Under 1.00
it is `No`. `explain` turns a verdict into words.

- **Jump** over a gap with height change `dz`: search the launch angle over 15-45°, with
  `vx = take_off cos θ + run_up`, `vy = take_off sin θ`, `t = (vy + sqrt(vy² - 2 g dz)) / g`,
  `reach = max vx t + 0.5 length_m`; `margin = reach / gap`.
- **Hop-up** onto a ledge from standing: `take_off² / 2g + 0.7 length_m`.
- **Climb** needs the `Climb` ability:
  - a rough wall (brick, stone, wood, plaster) if `mass_kg ≤ 15`, up to the eave;
  - never a smooth wall;
  - a drainpipe if `diameter ≤ 2 × paw span` and `mass ≤ load_kg` (PVC 8 kg, cast iron 40 kg);
  - any tree trunk;
  - a fence side (chain link is slow);
  - a pitched roof up to 40° (`Stretch` to 50°).

  Climbing runs at 0.4 of run speed on walls and trees, 0.25 on pipes, held to 0.4-0.8 m/s; the last 0.62 of a
  body length is a mantle over the top.
- **Squeeze** through an opening `w × h` cm: `margin = min(w / squeeze_cm, h / (1.3 squeeze_cm))`.
- **Fence top** is walkable when `top_width_cm ≥ 0.08 length_cm`. Mounting it needs `hop ≥ height - 0.25` or a
  climb.
- **Drop**: `Clear` to 6 body lengths, `Stretch` to 10.

### The world, movement and reach (`world.rs`, `body.rs`, `reach.rs`, `indoors.rs`, `course.rs`)

* **One definition of every object's real size**: `MapData::solids()` (`map/solids.rs`, `map/fronts.rs`,
  `map/roof_pieces.rs`, `map/car.rs`, `map/fixture_solids.rs`, `map/play_solids.rs`); the client draws from the same items. Each object is a few upright prisms (disc, rectangle or polygon, with a bottom and a top, or a
  sloped top): a bench is a seat, a back and two legs; a fence is its posts, rails, pickets and cap; a car is its
  body profile and wheels; a hedge its whole thickness. Kerbs and steps in the street are the ground itself
  (`MapData::stand`). Foliage of tree crowns is not solid.
* **A body is its real volume** (`Shape`, per species, from the drawn animals): a capsule along the heading, with a
  height, a squeezed width and a crouched height. People are upright discs of their own height.
* **One blocking rule** (`Scene::press`): a solid, a wall, a room or another body blocks where it overlaps the body's
  capsule between the feet (plus one stride) and the back. The capsule leans with the ground under its two ends.
  `Scene::floor` is the highest thing to stand on within reach; narrow tops do not hold wide animals.
* **3D voids, drains, canopies & wires** (`map/drainage.rs`, `map/solids.rs`, `motion/world.rs`, `motion/body.rs`):
  - Small animals crawl into elevated voids under decks, porches, sheds (`SHED_VOID_M`) and parked cars, enter open
    greenhouses, and hide in tree hollows, burrows, brambles, fallen logs and rock piles (`MapData::concealment_at`).
  - Storm-drain inlets, chambers, pipes, culverts, outfalls (`DrainNode`, `DrainPipe`) and underpasses (`Underpass`)
    form continuous underground 3D corridors that bodies can enter from curb throats or culvert portals and traverse
    beneath the terrain.
  - Climbers traverse tree trunks and canopies, jump tree-to-tree and tree-to-roof canopy links, climb fire escapes,
    exterior stairs, trellises and pergolas, and cross elevated utility/service-drop wires (`Wire::service_drop`) from
    utility poles to roofs.
* `step_among` moves one body one frame: it slides along what it touches, squeezes only where it is pinched from both
  sides or from above, vaults onto ledges it can step up, hops off edges clear of them, slips off what it cannot land
  on, and pushes out of anything that moved into it.
* `Around` is what changes: the other bodies, and solids that come and go (cars, things knocked over).
* `coverage` floods reach from a start point. `indoors` walks an interior's rooms, passages and shafts.
* `course::add_course` adds a 19 × 11 m test patch: two garage roofs, a capped fence with a hole, a drainpipe and a
  tree.

### The controller (`drive.rs`)

`Driver::tick(Input, 1/60 s)` turns a direction, run, sneak and jump into body intents:
* a turn that would swing the body into something pushes it clear, and where there is no room it backs out instead;
* the body goes where it faces: it turns at 360°/s at a walk and 206°/s at a run, slows to turn, gains and sheds
  12.5 m/s² (less while cornering), and brakes for what it cannot step onto;
* a step above 0.22 of body length is a vault (`Mode::Vault`), which is also how a ledge is grabbed and a climb ends;
* a jump starts with a 0.05-0.07 s crouch, keeps the run's speed, steers at 4 m/s² and is cut short when the key is
  let go;
* afloat it swims at up to 1.25 m/s (`World3D::afloat`, `wet`);
* a push stalled 0.25 s (0.45 s by hand) against something climbable mounts it;
* a push held by a wall turns along it by the smallest free turn, at most 15° by hand.

Transitions are logged (`quiet` drivers keep no log). `Driver::one` and `Driver::with_traits` make
single-individual drivers. `Movers::toward` is the input that takes a body to a point without overshooting.

## Map data model (`map.rs`, `map/*`)

* Coordinates are metres, with the origin at the south-west corner, +x east and +y north.
* `MapData` holds `name`, `region`, `attribution`, `width`, `height`, `spawn`, and lists of:
  - `buildings` (kind, footprint, eave height, `WallKind`, `Roof`, storeys, entrance wall);
  - `roads`, `paths`, `alleys` and `railways`;
  - `areas`, `fences`, `props`, fence `openings`, `drainpipes`, `trees`, `wires`, `drain_nodes`, `drain_pipes` and
    `underpasses`;
  - `roof_links`, `lots`, `yard_objects`, `interiors`, `stores`, `climate` (`MapData::is_arid()`), `fixture_details`.
* The submodules:
  - `map/drainage.rs`: `DrainNode`, `DrainPipe`, `Underpass`, chute/pipe local coordinates and shader excavation boxes;
  - `map/interior.rs`: levels, rooms, passages, furniture, stashes, windows;
  - `map/stores.rs`: businesses with brand, brand colour and hours;
  - `map/roofs.rs`: roof-to-roof and tree/canopy jump links;
  - `map/surface.rs`: `surface_height` and `door_of`.
* `validate()` checks sizes, points and references. `content_hash()` hashes every field. `build_index()` buckets
  buildings and water for `is_blocked`.

## Species (`species.rs`; reads `species.ron`)

`Species` is the playable enum (11 mammals). `species_db()` is the bundled `SpeciesDb`: regions and species (kind,
regions, active hours, diet, senses, size, speed, carry, squeeze, jump, abilities, shelters, stance, flight
distance, pet reactions, tricks, regard), with named errors. `ron.rs` parses the RON subset the data files use.

## People and pets (`humans.rs`, `humans/*`)

* **The plan** (`humans/plan.rs`) is what phase 2 of the map generation hands the sim:
  - every household (`HouseholdPlan`), with its `resolve` and its defence ladder (`defences`: place, after how
    many incidents, which defence);
  - its people (`Resident`: role incl. `Pedestrian`, `Staff`, `Shopper`, age, senses, height, speeds, `Reflexes`, and
    every act of their week, each act flagged `asleep` or not);
  - its dogs and cats (`PetPlan`, the same);
  - their homes, the things animals meddle with, household cars, continuous passing `traffic` flows (`Car`, `Bus`,
    `DeliveryVan`, `Tram`), garage doors, streetlamps, daylight, and the 0.5 m `WalkGrid` of blocked cells and cover
    heights.
* **Security cameras** (`humans/run/ai.rs`): `FixtureKind::Camera` props scan a forward cone aligned with their
  explicit `FixtureDetail.facing`, emitting `PeopleEvent::CameraSpotted` and raising neighbourhood vigilance when an
  unconcealed animal crosses in view.

  `Tendencies` ride along for the generator's own use. The sim never reads them.
* **Carrying out the plan** (`run.rs`):
  - acts run in order, each waiting for its time: `Walk` a path, `Stay`, `Sit`, open or close garage doors, get in
    or out of a car, `Drive` a route, `Away`;
  - the week repeats;
  - out of doors the body walks the path, and one that makes no headway for 3 s plans its way again;
  - a driven car stops for a body in its way, and after 6 s creeps and nudges it along;
  - indoors it slides along the path with the body parked;
  - `settle` puts everyone where the plan has them after a skip.
* **Senses** (`senses.rs`), with no randomness:
  - Sight has a sharp centre, a near periphery and a far periphery that only catches movement. Strength is
    zone × nearness × size × motion × light, and nothing is seen through the cover grid.
  - Light comes from daylight, streetlamps, lit windows and tripped motion lights.
  - Hearing is a noise radius times the listener's hearing: 0.5 indoors, 0.3 asleep.
  - Footfalls make noise by gait (sneak 0.6 m up to run 5) times the surface (grass 0.7 up to roofs 1.7).
  - Dogs and cats smell within their smell range.
* **Reactions**, all with their numbers from the person's or pet's `Reflexes`:
  - Awareness rises with sight and smell, times `alert_gain`, times 1 + neighbourhood vigilance, times
    `vigilant_gain` for `vigilant_s` after a chase or a found mess. It decays when the animal is unsensed.
  - Noticed (awareness 0.35): they look for `look_s`.
  - A loud noise (6 m or more): those who `investigates` go to look within `investigate_m`, and stay
    `investigate_s`. Those who `investigates_from_indoors` come out of the nearest door.
  - Spotted (awareness 1.0): `chases` (`Never`, `Always`, or `UpTo` a body length) decides between a chase and
    shooing for `shoo_s`.
  - A chase ends caught (0.75 m, the animal no higher than `reach_z_m`), out of reach, lost (`chase_lost_s`
    unseen), too long (`chase_max_s`) or too far (`chase_max_m`).
  - Calm-downs (`shooed_calm_s`, `caught_calm_s`) follow.
  - Catching the player journals `PlayerCaught`.
* **Things and jobs**:
  - The jobs are `Eat`, `Dig`, `Lift`, `Rummage` and a pet's bowl, each with its own time, noise and food
    (`JobKind::profile`). `Knock` pushes things over.
  - Digging, tipping and rummaging leave a mess. An owner who later sees it (within 20 m, a clear line) reports an
    incident.
* **Memory and defences** (`defence.rs`):
  - Incidents are counted per household, place and species.
  - The household's plan says, per place, which defence goes up after how many incidents. When the count reaches a
    step, the sim builds that defence and journals `DefenceAdded`.
  - What each defence does: a bungee or a brick keeps the lid on, and a brick also stops tipping. Mesh keeps
    animals out of beds unless they know `DigUnder`. A motion light floods the yard for 30 s. A trap catches an
    animal 2 s into a job.
  - `emit_noise` / `emit_noise_by` let the level above make sounds.

## Data files

`species.ron` (`SpeciesDb::load`) is the sim's only data file. The others are read by `crates/mechanics`.

## Drawing the sim (`crates/client`)

The Bevy client draws a `Sim` (through the `mechanics::Play` around it). It has three modes:
- the main game;
- the dev levels;
- the sandbox, where one animal is driven by the same controller.

### Rendering and animation (`engine/`)

The aim is that a player recognises their own neighbourhood: every place is drawn with what is actually there and
how that place builds, not through one generic look.

* **`style`**: one look, `place` (`engine/styles.rs`): the place's own colours under natural light. No tints, no
  toon ramp, no outlines; filmic tonemapping, screen-space ambient occlusion and a little bloom on lamps and windows.
* **The sun** stands where it does at the place's latitude in mid-May (`lighting::sun_at`), an hour behind the clock
  in a northern summer, so shadows rake down the streets the way they do there and evenings stay light as long.
* **Surfaces** (`surface.rs`, `surface.wesl`): every static mesh is drawn with one material whose shader lays the
  real pattern over the vertex colour in world space: brick in stretcher or Flemish bond, render, weatherboard,
  stone, slate, clay tile, shingles, standing-seam metal, asphalt, paving flags, scored sidewalks, tiles, setts,
  Berlin mosaic, clay brick paving, grass, soil, boards, foliage, bark and kerb stones. The surface rides in the
  mesh's first UV channel (`Geo::paint`); detail fades as it shrinks below a few pixels.
* **Models** (`models.rs`, `geom::Geo::loft`): animals, birds and people are smooth lofted shapes, cross-section by
  cross-section, on the same rigs as before: a quadruped's torso runs from rump through a tucked waist and deep chest
  up the neck; its head from cranium to muzzle and nose; ears are thin cupped shells; legs taper from muscled tops
  to paws; each tail kind is one shape. Coats are countershaded (darker back, paler belly) with the markings
  (masks, socks, saddles, stripes, tabby bars, ringed tails) painted into them. People are the client's `people/`.
* **Cars** (`map/car.rs`): 16 forms by size, with each country's share of them. `CarForm::cut` is the body as one
  surface; the client's `car/` meshes it, `car_solids` fills it with blocks, `car_pose` stands it on the ground, and
  mapgen parks cars of those sizes (`car_sized`).
* **`source`**: models are id strings resolved by a registry. Animals are `animal:<species>:<bcs>:<age>`, people
  `person:<look>:<age>:<height_cm>`.
* **`anim`**: `LocoIntent` becomes a pose. `intent_of_body` gives any sim body's intent, so every animal is
  animated from its body.
* **`gait`**: a trait-driven gait: stride by the Froude relation, planted paws with two-bone IK.
* **`crowd`**: three nearest rigged models plus one merged mesh per 64 m cell.
* **Budget for an 800 m map (release)**: p99 frame under 33 ms, at most 200 draw calls in view, load under 10 s,
  memory at most 2.5 GB (`tools/measure_sandbox.ps1`).

### How a place is drawn (`vernacular.rs`, `paint.rs`, `world_mesh.rs`)

* **Streets** by country (`vernacular::streets`): grey flags and granite kerbs in Britain; scored concrete sidewalks
  in North America; 300 mm tiles and brick-paved side streets in the Netherlands; granite mosaic pavements and
  cobbled side streets in Germany; asphalt footpaths and bluestone kerbs in Australia. A dense core's open ground is
  paved; a suburb's is lawn.
* **Fronts** by country, era and kind (`vernacular::facade`): the year built where a register gives it, else what
  the kind and place make likely. Storey height (the measured one where storeys are known), window size and spacing,
  glazing bars, reveals, lintels, sills, string courses and cornices: London sashes with stone lintels, Brooklyn
  brownstones with dark frames and cornices, Dutch white-framed windows, Berlin's tall windows in painted render
  with bands at every floor, wide plain post-war openings.
* **Walls**: the place's well-known material where it has one (`vernacular::wall_colour`: London stock brick,
  Brooklyn brownstone, Dutch brick, Berlin render), else by material and region (`paint::facade`).
* **Roofs**: the measured colour from the aerial photo (`paint::photo_roof`), laid as the place's usual covering
  (`vernacular::pitched_roof`: slate in Britain, clay tile in continental Europe and Australia, shingles in North
  America) unless the data says clay or metal; a flat roof is membrane.
* **Trees**: the measured height and crown, filled with leaf clumps lit from above.
* **Street lamps** by country: cast-iron lanterns in Germany and the Netherlands, steel columns in Britain, cobra
  heads elsewhere.
* **Cars**: real car paint and tinted glass. A car at the kerb faces the way traffic runs; one in a drive or car
  park faces the nearest building (`world_mesh::car_front`).
* **Stores**: each store gets its own shop unit (`sim::map::shop_slots`).
  - The anchor store gets a wide centre unit with a canopy, glass and cart corrals. Every other store gets an 8 m
    unit, filled outwards from the entrance and then along the other open walls.
  - A unit has its shopfront (`world_mesh::shop_unit`): pilasters carrying a fascia and cornice, a stall riser, a
    lit display window with mullions (and a transom on an old front), and a glazed door with a fanlight. Food and
    drink get a striped canvas awning, and in Britain and continental Europe a hanging blade sign.
  - The fascia is painted in the brand's colour (`Business::brand_colour`), else a sign-writer's paint chosen by
    the name, and lettered with the store's own name (`signs.rs`): rasterised at start-up into one texture atlas
    with the system's bold sans (chains) or bold serif (independents, cafés), lit after dark.
* **Street-name signs** (`world_mesh::street_sign`) carry the names of the streets that meet there, each board
  parallel to the street it names and lettered on both faces in the same atlas as the fascias: green blades crossed
  on a pole in North America, white plates on two legs beside each street in Britain, white boards on a pole in
  Germany and Australia, dark blue on white in the Netherlands, white on blue elsewhere. A board that would run into
  a building slides along its street until it clears.
* **Puddles** appear only in wet climates.

An sRGB colour from the data or a swatch is the surface's albedo, untinted (`paint.rs`).
