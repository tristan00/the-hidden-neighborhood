# Architecture

Read `docs/VISION.md` first. This file documents the APIs that exist now and how modules plug in.

## Crates

| crate | role |
|---|---|
| `crates/sim` | Deterministic sim. **Zero dependencies** (enforced by `crates/sim/tests/purity.rs`): no engine, wall clock, OS randomness, file IO or `HashMap`. |
| `crates/mapgen` | Produces `sim::map::MapData` from OSM: `load_bundled(name)` (offline, 6 bundled presets + `test-map`), `map_for_latlon(lat, lon, cache_dir)` (Overpass, cached). CLI `mapgen preview <name> out.png`. See `docs/maps/PROVENANCE.md`. Then `fill.rs` (procedural yards, fences, props), `passages.rs`, `features.rs` (routes). `build_from_sources` adds real data where it exists: tax-parcel lot lines and assessor storeys (`parcels.rs`, MA and WI), what the NAIP aerial photo shows in the yards (`aerial.rs`: each state's newest year from USDA's own image service, else the Planetary Computer copy; `detect.rs`) and, in Massachusetts, the 15 cm MassGIS photo (`ortho.rs`, `detect_fine.rs`), USGS 3DEP LiDAR roofs, storeys, tree heights, fences and porches (`lidar.rs`, `real::apply_lidar`, `porches.rs`), street widths, sidewalks and parking (`streets.rs`); then foundation shrubs and flower boxes along house walls (`planting.rs`: `YardKind::Shrub` and small raised beds, solid to animals, never on a door's way, a driveway or a side passage), then every building gets a generated interior (`interior.rs`; `docs/maps/interiors.md`). Wall material per house comes from `building:material` or the local mix (`build::facade_material`); LiDAR fences get a material from height and front/back (`real::lidar_fence_material`); where lots are walled (France, Iberia, Italy: `fill::walled_at`) generated lot boundaries are rendered walls or mesh, not boards. `lots.rs` draws lot lines from the street layout where no parcel service covers a place (and divides a housing-corporation parcel into its row's gardens outside North America), lays front-garden walls with gates by region, generates rear-alley garage aprons in North America and makes palms where they grow; `street_furniture.rs` places hydrants, mailboxes, post boxes, utility poles (with overhead wires drawn by the client), street-name and stop signs by region, all solid props (`PropKind::solid_box`). Hedges where gardens are hedged (Denmark, south Scandinavia: `fill::hedged_at`), block walls in the desert Southwest (`fill::desert_at`). Fences hugging a building wall, buried in a hedge or running through a building are removed (`fill::cut_fences_along_walls`, `drop_fences_in_hedges`, `cut_fences_in_buildings`). Where neither OSM nor Overture has a building that the elevation survey's roofs show (outer London's terraces and semis), `roof_homes.rs` outlines one from the roof cells: squared to its street, a row cut where its roof drops to a garage, a long stretch split into homes by the local house width; it runs on the OSM extract before the import, so the new buildings are typed, lotted and roofed like any other. `bays.rs` builds canted bay windows (`YardKind::Bay`, solid to its lead top) out from British house fronts beside the door. Stucco homes get clay tile roofs only where that is the local roof (`build::clay_tile_country`: California, the desert Southwest, Texas, Florida; `Roof::clay_tile`). Germany's cadastre (ALKIS vereinfacht) and North Rhine-Westphalia's LiDAR and DOP10 come from `de.rs`; OSM's `lit`, `sidewalk`, `surface` and `bridge`/`layer` tags set `Way::unlit`/`lit`/`walk_sides`/`unpaved`/`deck_m` (a footbridge is walked on its deck); `borders.rs` keeps national services to their country. Switzerland comes from `swiss.rs`: swissSURFACE3D (zipped LAS, rigorous LV95), SWISSIMAGE 10 cm, the cadastral survey (AV: parcels, building outlines that replace OSM's where they differ, pools, shelters) and the GWR's building classes. With a dense point cloud (6+ returns/m2) lot lines and fronts are bounded where, and only where, the cloud shows something standing (`fill::covered_runs`, `lots::front_boundaries_with`), hedges told by vegetation class where the survey classes it (`Grids::veg_classed`); the regional boundary habits are priors for what no survey measures. The storey line between one and two storeys is the place's own (`lidar::storey_cut`), and the smallest home is relative to the place's homes (`build::home_minimums`). Elevation in France is IGN LiDAR HD (`ign_lidar.rs`, classified point cloud, reprojected from Lambert-93); a raster surface model elsewhere is flagged `Cloud::raster` and is no evidence for fences, sheds, decks, poles or (where the photo shows plants) roofs. FEMA USA Structures footprints (`us_structures.rs`) fill buildings OSM and Overture lack in the US; France's BD TOPO register (`fr_buildings.rs`) sets walls, roof material, storeys and which parcels hold a home; city point layers (`city_points.rs`: ArcGIS or Opendatasoft) place recorded street lights and hydrants. Ground areas: `AreaKind::Field` (orchards, vineyards, farmland: no fences, sheds or yard objects inside), `Wood` (OSM woods, LiDAR closed canopy) and `Paved` (OSM parking, large paved photo pieces). Roofs carry `clay_tile` and `metal` from the photo, OSM and registers; trees and fences carry `source` (mapped, photo, LiDAR, generated), and a tree's `height_measured` is false for a young tree the photo shows but the older cloud does not. A way's sidewalk runs on `walk_sides` (both, or left or right of its direction where the photo clearly shows none on the other). A round LiDAR platform about 1 m up over water in the photo is an above-ground pool (`YardKind::Pool` with a raised `height_m`), and a platform 0.8 m+ up that a photo 3+ years newer shows as lawn is gone (`real::add_lidar_outbuildings`). Fidelity audits and what they fixed: `docs/maps/audits/` (`PROMPT.md`, `LEDGER.md`). See `docs/maps/sources.md`. `survey.rs`, `covariates.rs` and `survey_stats.rs` survey real places (only what the sources measured, via `observe_sources`), add climate and census covariates, and tabulate them for data-driven regional defaults: see `docs/maps/survey.md`. US test squares in `fixtures/us/` (`usfixtures.rs`), compared yard by yard with the photo in `docs/maps/us/`. |
| `crates/client` | Package and binary `urban_life` (Bevy 0.20). Windowed game; `--headless` runs the scripted walk with no window. `--sandbox --map NAME --species S [--cam third|first|free] [--debug]` (`sandbox.rs`) puts only the player's animal on the map: no sim/`Session`, client-side controller `step_controller`. Three cameras (`CamMode`): third person (follow orbit), first person (at the eyes, model hidden), free (fly-over at least 9 m up and clear of nearby roofs and trees, "FREE CAMERA" banner); C cycles, F toggles free, `--cam-at SECS:MODE` switches during a run. `--script route --route "X,Y X,Yr .."` walks waypoints on the real map (no course added). `--script explore [--seed N] [--explore-secs S]` (`explore.rs`) explores the map at random for S seconds (default 300): through fence gaps and holes, along fence tops, up drainpipes onto roofs (and across roof gaps), up trees, and wandering to fresh ground, routed round buildings by the humans' path finder; a leg that stops making progress is given up, and a run stuck in one place climbs out. It prints coverage every minute and a summary at the end, e.g. `--sandbox --map london-hackney --species squirrel --script explore`. F3 = debug overlay. `sandbox::configure` builds the plugin set for both `run` and the tests. |
| `crates/replay` | Library + CLI `replay <log> [--map NAME]`; verifies every per-tick hash. |

## Data lives outside the repository

The repository holds code and docs only. Downloaded and derived data (the download cache, the preset extracts, the
US and Guelph test fixtures, screenshots and capture logs) live in the data folder, `mapgen::data_dir()`:
`URBAN_LIFE_DATA` if set, else `%LOCALAPPDATA%` + `urban_life` on Windows or `~/.local/share/urban_life`. Subfolders:
`cache/` (`mapgen::cache_dir()`, the default `--cache-dir`), `presets/` (fetched and saved on first use), `fixtures/`
(tests read them from here), `docs/` and `tmp/` (the capture tools' output). `.gitignore` also keeps images, rasters,
archives and logs out of git.

## Map sources

`mapgen::load_area` builds a square from every source that covers it (`gather.rs`, one note per source; none depends
on another): OSM plus Overture building footprints, lot lines (`parcels.rs`), an aerial photo (`aerial.rs` NAIP, else
`imagery.rs`), elevation (`lidar.rs` 3DEP, else `elevation.rs` rasters as a point cloud), shops and brands. Every known
source by region: `docs/maps/sources.md`; how mapgen reads them: `docs/maps/methods.md`. `mapgen sources LAT LON [SIZE]` shows what a place gets.

## Sim API

```rust
let mut sim = Sim::new(SimConfig { seed, species }, map)?;   // validates the map
let hash = sim.step(&[Command::Move { x: 1000, y: 0, gait: Gait::Run }])?;
sim.world().shared / .modules                                // read-only state for the client
```

* **Tick:** exactly one `step` = 1/20 s (`TICKS_PER_SECOND`, `DT`). All state changes happen in `step`.
* **Commands** (`core/command.rs`): integer-only, logged with their tick. `Move{x,y,gait}` (permille axes,
  at most one per tick), `SkipToActive` (only outside the species' active hours, else `SimError::NotInactive`).
  Commands are validated before anything mutates; an `Err` leaves the sim untouched.
* **Clock** (`clock.rs`): 360 ticks per game hour, 8640 per day. `ActiveHours` per species
  (`Species::active_hours`). `SkipToActive` jumps to the next window start, adds hunger for the skipped time
  and journals `DaySkipped` (use it for the den summary).
* **Rng** (`core/rng.rs`): one PCG stream in `shared.rng`; draw from it only inside `step_*` functions, in a fixed order.
* **Hash:** `World::state_hash()` (FNV-1a over all state; floats by bit pattern) is returned by every `step`.
* **Map** (`map.rs`): `MapData` = buildings (kind, footprint, height), roads, paths, areas (yard/park/water),
  fences, props (bins etc.), spawn. `validate()` and `content_hash()`; `test_map()` is the hand-made test map.
  Coordinates: metres, origin SW, +x east, +y north. Buildings and water block walking (`is_blocked`).
* **Journal:** `shared.journal` holds sim-internal events (`Event{tick, kind}`); not part of the log, reproduced by replay.

## Action log and replay

`Recorder::new(sim)` wraps a fresh sim; `step` records commands and the hash after each tick.
`ActionLog::to_text()/parse()` give a plain text file: seed, species, map hash, `c <tick> ...` command lines and one
`h <hash>` per tick. The sim does no file IO; callers write the text (`replay::save_log/load_log`).
`replay::replay(&log, map)` rebuilds the sim, checks the map hash, re-steps, and returns the first
`HashMismatch { tick, expected, actual }` (or `MapMismatch`, `CommandFailed`, log parse errors).
`crates/replay/tests/session.rs` proves record -> replay gives identical per-tick hashes.

## Adding a module (e.g. `foo`)

1. Create `crates/sim/src/foo.rs` (copy any stub, e.g. `dens.rs`): a `FooState` implementing `StateHash`
   (hash **every** field that affects behaviour) and `pub fn step_foo(&mut FooState, &mut Shared, &MapData)`.
2. Declare `pub mod foo;` in `lib.rs`.
3. Add `pub foo: FooState` to `Modules` and its initialiser in `World::new` (`world.rs`), and add
   `m.foo.hash_into(&mut h)` in `World::state_hash`. Forgetting the hash makes replay blind to your state.
4. Call `step_foo(...)` in `Sim::step` (`step.rs`) at the right place in the fixed order
   (skip -> player move -> survival -> humans -> dens -> crew -> calls -> schemes -> loot -> sabotage -> tricks -> clock).
5. Talk to other modules only via their public functions/state. New player inputs become new `Command`
   variants: add them to `command.rs` (`validate`), the log text format in `core/log.rs` (print and parse),
   and handle them in `Sim::step`.
6. Rules: iterate in `EntityId`/`Vec`/`BTreeMap` order only; no wall clock, OS randomness, `HashMap`, threads or file IO;
   report failures as `SimError`, never silently ignore a bad input. Add a replay test if you add commands.

## Client (Bevy) and the plugin pattern

Run: `cargo run -p urban_life` (flags: `--species NAME --seed N --log PATH --demo --quit-after SECS
--hour H --gallery --screenshot DIR|FILE.png --screenshot-at SECS --cam-distance M --headless --ticks N`).
`--hour H` pins the time of day (game hours) instead of following the sim clock. `--screenshot DIR` renders the
tour to DIR and quits: street day/dusk/night, the gameplay camera by day and night, and the whole cast (every
species in `species.ron`, people, pets) with name cards; the committed set is `docs/screens/`.
`--screenshot FILE.png` takes one picture of the current view. `--gallery` shows the creature stage
(keys 1-5 pick a row, N toggles day/night). `--quit-after` also prints avg/p99/max frame time on exit.
Controls: WASD/arrows move (camera-relative), Shift run, Ctrl/C sneak, Q/E or right-drag orbit, wheel zoom,
Enter sleeps until dusk outside active hours, Esc or closing the window quits.

**The client never owns game state.** The `Session` resource wraps `sim::Recorder`. Every frame, input writes a
`PlayerIntent`; the `FixedUpdate` schedule (20 Hz, same as the sim) turns it into `Command`s and calls
`Recorder::step`. Rendering and UI only *read* `Session::sim().world()`; the animal is interpolated between
`Session::prev` and `cur` using `Time<Fixed>::overstep_fraction()`. On quit (any `AppExit`) the
`OnAppExitSystems` system writes the log (`logs/session-<unix secs>.log`, or `--log`); `replay <log>` verifies it.
Coordinates: sim (x east, y north) -> Bevy `(x, height, -y)` via `geom::to_bevy`.

Every client feature is a Bevy `Plugin` in its own file, registered in `main.rs`:

| file | plugin | job |
|---|---|---|
| `session.rs` | `SessionPlugin` | builds the sim from `Settings`, fixed step, log on exit |
| `input.rs` | `InputPlugin` | keys -> `PlayerIntent` |
| `camera.rs` | `CameraPlugin` | follow/orbit camera, keeps buildings out of the view |
| `scene.rs` | `ScenePlugin` | spawns the static map: the merged meshes from `world_mesh.rs`, 4-5 shared materials |
| `world_mesh.rs` | (pure functions) | `MapData` -> merged vertex-coloured geometry per 100 m chunk and layer (solid / flat / lit windows / lamp bulbs / water); extruded buildings with pitched roofs, doors, lit windows, roads + kerbs + pavement, yards, fences, trees, bins, lamps. A 600 m map is ~100 draw calls (unit test asserts < 500) |
| `lighting.rs` | `LightingPlugin` | day/night: sun and moon (one shadowed directional light), sky dome, stars, fog, ambient, lit windows, a pool of 12 point lights on the lamps nearest the camera. `sky(hour)` is pure and tested |
| `models.rs` | (`animate_creatures` system) | procedural low-poly model for every species id in the data, plus `Human` and `Pet`; `Rig` + `Locomotion` drive legs, wings, tail, head |
| `animal.rs` | `AnimalPlugin` | player model (its species' own, at real size) + animation from sim speed |
| `gallery.rs` | `GalleryPlugin` | creature stage with name cards (`--gallery`, screenshot tour) |
| `shots.rs` | `ShotsPlugin` | `--screenshot` tour / single picture |
| `knowledge.rs` | `KnowledgePlugin` | what the player knows: seen ground cells, last-seen marker per person/pet, learned places (`Knowledge::learn_place(PlaceKind::Den/Cache, pos, label)`). Observation pauses while the overhead view is open |
| `blueprint.rs` | (pure functions) | CPU raster of the hand-made blueprint from `MapData` + `Knowledge` only |
| `ui/overhead.rs` | `OverheadPlugin` | Tab/M overhead view (`--overhead` opens it for `--screenshot`, e.g. `--demo --overhead --screenshot docs/screens/overhead.png --screenshot-at 45`). No selection or commands; input is ignored while open |
| `ui/hud.rs` | `HudPlugin` | HUD shell: clock, `HudStatus` panel with `need_bar(..)` bars and the alert lamp; extend by adding children after `HudSet::Spawn` |
| `ui/mod.rs` | `UiPlugin` | registers one plugin per UI feature (`ui/hud.rs` is the first) |

**Adding client UI for a feature (e.g. `dens`)**

1. Create `crates/client/src/ui/dens.rs` with `pub struct DensUiPlugin; impl Plugin for DensUiPlugin { .. }`.
   Spawn nodes in `Startup`, update them in `Update` from `Res<Session>` (read-only).
2. In `ui/mod.rs` add `pub mod dens;` and one line `app.add_plugins(dens::DensUiPlugin);`. That is the only
   shared edit; do not touch other features' files.
3. Use `ui/style.rs` (`panel()`, `panel_border()`, `text()`, `PANEL_BG`, `INK`...) so panels share the look.
4. To send something to the sim, add a field to `PlayerIntent` (or send your own `Command` through `Session`)
   and handle it in `session.rs::tick_once`; never mutate sim state directly.
5. New species need a model: add an arm in `models.rs::spec_for_species`; `every_species_in_the_data_has_a_model`
   fails until you do. New static map things go in `world_mesh.rs` (merged geometry, never one entity per object).
6. Non-UI client features (audio, new render layers) follow the same shape: own file, own plugin, one line in `main.rs`.

## Humans, pets and perception (`sim::humans`, `client/ui/humans.rs`)

* `Sim::new` calls `HumansState::populate`: one household per `BuildingKind::House` (door on the road side, kerb point,
  nearest unclaimed bin within 20 m, nearest yard, dog-walk turnaround). Roles (commuter, night shift, student,
  late smoker, homebody), dog/cat ownership and a +-15 min personal `jitter` are drawn from the sim RNG once, at creation.
* **Routines** are `Slot { from, to, activity, days }` lists (first match wins; day 1 = Monday): work/school (`Away`),
  `Sleep`, `DogWalk` (the dog follows), `Smoke`, weekend `Bbq` in the yard, `BinOut` Wednesday evening / `BinIn` Thursday
  morning (`Household::bin_out`, `bin_pos()` is where a raider finds the bin). Walkers route round buildings and water
  (`nav::find_path`). Because a game hour is 18 real seconds, routine walkers move at `ROUTINE_SPEED` (3 m/s).
  A `SkipToActive` calls `HumansState::settle`, which snaps everyone to their routine and applies skipped bin chores.
* **Pets**: dogs roam their yard (out 06-22), cats prowl radius 25 m around the door (out 17-07). Chases are leashed to
  the territory (+6 m); a chasing dog barks, a cat hisses (both are noise events other humans hear).
* **Perception** (`perception.rs`): `light_at` = ambient (day/dusk/night) + streetlamp pools + lit windows. Vision needs
  range, cone, no building in between and `light * gait visibility * (1 - d/range) >= VISION_FLOOR`; cats and dogs have
  night gain. Hearing compares a `Noise { pos, radius }` to distance (x listener hearing, x0.4 indoors); the player's
  footsteps are noise events (walk 4 m, run 9 m, sneak silent). Dogs (14 m) and cats (5 m) also smell, through walls and dark.
* **States**: awareness accumulates while sensed (curious >= 0.3, chasing >= 1.0), decays after 1 s unsensed; curious ->
  searching after 3 s without a sense, searching -> unaware after 10 s, chasing -> searching after 5 s. There is no
  randomness in perception: same inputs, same reaction. `Human::tell()` / `Pet::tell()` give the readable tell.
* **Journal**: `AlertChanged`, `PlayerCaught` (a chasing human reached the player; consequences are for other modules),
  `RouteFailed` (never silent when a goal is unreachable).
* Other modules make noise with `HumansState::emit_noise(pos, radius, source)` (validated, returns `SimError`).
* **Client**: `ui/humans.rs` draws every human/pet (hidden while indoors/away), a bobbing glowing marker (yellow curious,
  orange searching, red chasing) and a hand-written note beside them. `figures(&World)` is the testable view.
* Not here yet: incident memory per location/species and adaptive defences (bin bungee, motion lights, ...).

## Dev levels: town, phase 2, scripted requirements (`sim::town`, `mapgen::gamify`, `client/devlevel/`)

The process and every rule: `docs/dev_levels.md`. In short:

* `mapgen::gamify::gamify(map, real_lots, &Options)` is **phase 2** of map generation (phase 1 is everything up to
  `build_from_sources`): homes as scored properties (lot, doors, garage door, driveway, yard objects front/back), a
  handful of residents in the best-described homes, their things (bins, beds, pots, chair; additions noted), cars kept
  in garage/driveway/street with routes off the map and back (driving side by region), each person's week with every
  walk's path and drive's route precomputed (role, weekday, season, sunrise/sunset), the walk and cover grids, and an
  optional `Stage` (`GardenSit`). Returns a `sim::town::TownPlan`. CLI: `mapgen gamify LAT LON [--when ..] [--garden]`.
  `mapgen::load_area_report` is `load_area` plus the stage reports.
* `sim::town::Town` executes the plan one tick per 1/20 s of **real** time (no time scaling) and reacts to animals:
  sight (focus/near/far-periphery zones, distance, size, motion, light, cover), sound (radius × hearing), awareness
  (notice 0.35, spot 1.0), look / investigate / chase / shoo / return; commands (eat, knock over, call) and squad
  orders (`Follow`, `Stay`, `Decoy`; perfectly obedient). Deterministic, journaled (`TownEvent`), unit-tested on a
  hand-made garden (`town/tests.rs`). Separate from the main game's `Sim` for now.
* Client: `urban_life --dev-level garden --place latlon:LAT,LON [--script sneak-behind|eat-front|decoy] [--headless]`
  (`devlevel.rs`, `devlevel/script.rs`, `devlevel/view.rs`): the sandbox plus the town; `DevWorld` steps the squad's
  drivers (`Driver::sharing`: same `World3D`) and the town in lockstep with the player's driver inside
  `sandbox::drive_player`. A script ends in a verdict (exit 0 pass, 2 fail). Keys T eat, K knock, Z decoy, X recall,
  B sight cones. `DEV_TRACE=1` traces headless runs.

## Survival (`sim::survival`, `sim::tuning`, `client/ui/survival.rs`)

Full design notes and the tuning table: `docs/survival.md`.

* **Tuning** lives in `assets/data/tuning.ron` (season length, drain rates, per-species multipliers, meals, damage,
  capture). `Tuning::load(text)` validates it (every error names the field); `Sim::new` uses the bundled copy,
  `Sim::with_tuning` takes another (balance tests; such runs do not replay). `Sim::rules()` exposes it to the UI.
* **Commands:** `Command::Interact` (log text `c <tick> use`) eats or drinks at the best source in reach and journals
  `Ate` / `Drank` / `UseFailed{why}`. Sleeping is the existing `SkipToActive`. After the run ends `step` returns
  `SimError::RunOver` (check `Sim::is_over()`).
* **State** (`SurvivalState`, in the hash): hunger, thirst, fatigue, warmth, health, stamina, ailments, food/water
  sources with stock, captures, `crew_trust` (crew module: read it), `ended: Option<RunSummary>`.
  `HumansState::vigilance` (set by capture) multiplies how fast humans notice you.
* **Other modules** call `survival::capture_player(.., CaptureCause::PestControl)` to capture the player; use
  `survival::den_at` until the dens module provides claimed dens.
* **Journal:** `Ate`, `Drank`, `UseFailed`, `AilmentGained/Cleared`, `Rested(RestSummary)` (the den card), `Captured`,
  `RunEnded(RunSummary)`.


## Schemes and loot

`sim::schemes` + `sim::loot` (spec: `docs/tasks/schemes.md`), templates in `assets/data/schemes.ron`.

* Commands: `AssignRole{who, role}` stages a role, `Pitch{template, target, escape, signal}` pitches to the animals
  gathered within earshot, `SplitLoot{mode}` shares out the cache beside you. Log words `role`, `pitch`, `split`.
  `Call` with `Errand::Scheme` is internal (issued by schemes/loot through `CallsState::dispatch/assign`) and
  rejected from the player.
* `schemes::consider(template, role, animal, cred, hour)` is the deterministic acceptance rule (cred, trust, species
  ability and appetite, loot); `bail_heat(animal)` is the nerve limit. Execution (`step_schemes`): approach -> work at the
  target (heat rises with `pressure()` of people/dogs nearby, x1.5 with no lookout) -> carriers haul (limited by
  `carry_kg`) to the escape route -> cache. Lookout fires the signal when someone turns suspicious; heat 1.0 blows it.
  Everything is journaled as `EventKind::Scheme(SchemeEvent)`; stingers at heat 0.35/0.65/0.9.
* `loot`: caches, `guarded` (player within 10 m), raids by free crew animals on unguarded caches (a real walk via a
  call-order), splits via `crew::split_loot` (generous / fair / greedy move trust and cred).
* Client: `ui/schemes.rs` planner (`H`), live panel with heat bar and edge vignette, `blueprint::Overlay` draws target,
  escape route and posts on the overhead view.

## New-run menu (`client/src/menu.rs`)

`urban_life` with no arguments (or `--menu`) opens the title screen: place picker (6 bundled presets with map previews,
Nominatim place-name search via `mapgen::geocode` - cached, one live request a second - or lat/lon), a seed, a species picker
filtered by `SpeciesDb::eligible(region)` with life cards, a loading screen while the map is built, and a list of saved logs to
replay. Up/Down/Enter/Tab/Esc work as well as the mouse. The menu builds the map, then launches the game as a second process
(`--place preset:NAME|latlon:LAT,LON --seed N --species S --cache-dir DIR --ready-file F`) and closes when the game window is up.
A map is a function of (place, seed) (`mapgen::place::PlaceSpec::build`); the run's log gets a `<log>.run` note (place + seed) so
`--replay LOG` (also used by the menu) rebuilds exactly that map, or finds it by map hash if the note is missing. In replay mode
the sim is fed the logged commands and every state hash is checked; `+`/`-` change speed, Space pauses (`ui/replay.rs`).
`--menu --screenshot DIR` saves a picture of each menu screen (committed in `docs/screens/menu-*.png`: title, city search,
city map with the box, mode choice, replays, loading).

**Start menu** (`menu.rs`): one screen to start a run. The player types a city (Nominatim, cached), picks a hit, sees
its OpenStreetMap raster tiles (4 x 4 at zoom 16, cached under `<cache>/tiles/`; attribution under the map) with a box
the size of the default map (`sandbox::DEFAULT_MAP_SIZE_M`, 800 m) and moves it by dragging or the arrow keys (Shift =
200 m steps; the box always stays inside the tiles). Then an animal that lives in that region and a mode: **Sandbox**
launches `urban_life --sandbox --bbox S,W,N,E` (the whole box) and **Main game** launches `--place latlon:LAT,LON`
(the middle `mapgen::SIZE_M` = 600 m of the box, drawn as a white inner square). There is no coordinate input anywhere.
`mapgen::load_area(bbox, seed, cache)` builds a map from a box; OSM data comes from the exact cache file, else from a
saved *area extract* (`overpass_area_S_W_N_E.json`) that covers the box, else Overpass.
`--menu-script "screen start;search guelph;pick 0;drag -60 30;key ArrowLeft 6;animal raccoon;mode sandbox;start"` drives
the same code as a person would (`menu::exec_step`), and the screenshot tour is made of the same steps.
**Offline fixture:** `fixtures/city/` holds Guelph, Ontario: the saved search answer, 16 map tiles and one 1.8 km OSM
area extract (4.7 MB). Run the menu on it with `--cache-dir fixtures/city`; `tools/check_menu.ps1` does the scripted checks
(sandbox receives the moved box, 300+ m from the city centre; the main game logs `map loaded`), no network needed.
Make a fixture for another city with `mapgen fetch-city "<name>" <dir>`.
`sim::Species` now has all 11 playable mammals of `species.ron` (tuning rates added in `tuning.ron`).

## Real-map art pass (`client/src/world_mesh.rs`, `lighting.rs`, `shots.rs`)

`urban_life --map NAME` (NAME = `toronto-annex`, `london-hackney`, `melbourne-fitzroy`, `newyork-parkslope`,
`berlin-prenzlauerberg`, `amsterdam-jordaan`, or `test-map`) starts the game on any bundled preset; the menu does the same
with `--place preset:NAME`. Render notes (VISION pillar 6: a night diorama at animal eye height):

* **Density without draw calls.** `world_mesh::build` merges everything per 100 m chunk and layer, and adds purely visual
  ankle-height detail (grass tufts, wild flowers, leaf litter, lawn mottling, fringes round fences/trees/bins, decks with
  rails and pots). Light pools (under lamps, porch lights, and spilling from ground-floor windows) are one additive mesh for
  the whole map. Visual decor is only ever ankle-high: anything an animal would have to go round or climb (house-front
  shrubs, flower boxes, hedges) is map data (`YardKind::Shrub`, `YardKind::RaisedBed`, hedge `Fence` records) and is drawn
  from that data at its true size, so what is drawn is what blocks.
* **Draw-call budget: 500.** Static meshes are about 150-180 on every preset
  (`every_preset_is_within_the_draw_call_budget`). Dynamic ones are kept small: a creature is one merged mesh per pivot
  (`models::Builder`), a human/pet is a single mesh (`ui/humans.rs`), people, pets and crew are not drawn beyond 90 m, and at most 24
  food/water glints glint at once. The game prints `draw calls in view: S static + D dynamic = T` a few seconds after start.
* **Eye-level foreground** (`world_mesh::foreground`). Open lawn gets moonlit pale patches and faint cool glow, road verges and
  pavements get litter, stones, leaf drifts, kerb drains and weeds, roads get puddles (water layer), sheen and manholes, and each
  streetlamp a hot inner pool. Positions come from map coordinates only (deterministic) and go into existing merged layers;
  `foreground_is_deterministic_and_cheap` checks it adds <= 40 draw calls on every preset and the total stays <= 500.
* **Night.** The moon is the contrast (cool, shadow-casting, 1700 lux), ambient is very low, fog is thick (about 95 m visibility) and a little lighter than the sky so distance reads as mist; open ground gets a grass grid and fine lawn mottling so lawns are never flat, so shadow and lamp pools read
  as safe/unsafe ground.
* **Pictures.** `--screenshot DIR --map NAME` on a real map saves `NAME-night.png`, `NAME-day.png` and `NAME-tells-night.png`
  (HUD hidden) from an eye-level spot chosen deterministically by `shots::eye_level_view`; the tells picture stages the first human
  and dog in front of the camera with alert tells via `ui::humans::StagedTells` (the sim is untouched). Committed in
  `docs/screens/real/` for toronto-annex, london-hackney and melbourne-fitzroy.
  The staged human and dog are placed on open ground (never inside a wall), and `shotcheck docs/screens/real/*.png` passes on all nine.
* **Draw-call figure (measured, release build).** Static draw calls per preset: melbourne-fitzroy 206 and newyork-parkslope 206 (largest),
  toronto-annex 202, amsterdam-jordaan 195, london-hackney 194, berlin-prenzlauerberg 183; the foreground pass adds 14-39. Dynamic
  meshes add well under 100 (see above), so the largest preset is about 300 in total, within the 500 budget
  (`every_preset_is_within_the_draw_call_budget` asserts static + 150 <= 500).

## Sabotage (`sim::sabotage`, `client/ui/sabotage.rs`)

Spec: `docs/tasks/sabotage.md`. Nothing here ever harms a person or pet (a test scans the module text and code for harm words and checks the journal).

* Commands: `Sabotage{kind, household}` (log `sabotage <word> <household>`; words `lights wiring nest fence drain delivery noise lawn`) and `Takeover` (log `takeover`).
  A scheme needs the player within `REACH` of the home, a per-(household, kind) cooldown, and darkness for night noise. Errors are explicit `InvalidCommand`s and leave the sim untouched.
* `SabotageState.homes[i]` is household `i`'s `tolerance` (patience), `watch`, nests, incidents. Tolerance 0 -> `MovedOut`: its people and pets leave the map (unharmed) and the home becomes a den
  (`DensState::adopt_vacant`, no household so it is never discovered or cleared) whose territory spreads each night; `is_overgrown` after `OVERGROWN_AFTER_DAYS`.
* Counter-escalation at each day change: pest-control sweep (3 incidents at a home: nests cleared, patience restored, `watch` up so damage shrinks) and the neighbourhood meeting
  (6 street incidents, at most every `MEETING_GAP_DAYS`: everyone restored, `watch` up). Quiet days restore a little patience.
* Takeover: with <= `HOLDOUTS` households left, `Takeover` runs for `TAKEOVER_TICKS` (each met crew animal adds progress) while the player stays within `TAKEOVER_RADIUS`; winning moves out the rest and ends the run with `RunOutcome::Takeover`.
* Client: `Z` picks a scheme, `B` does it at the nearest home, `U` launches the takeover; a panel shows patience, notes and the epilogue text. There is no animated flyover camera yet.

## Heist feel: tension, tells, audio, cards (`feel.rs`, `audio.rs`, `synth.rs`, `ui/tells.rs`, `ui/changes.rs`)

Spec: `docs/tasks/feel.md`. The client only reads the sim; slow-mo merely changes how fast the fixed step is fed.

* **Tension** (`feel::Tension`): the live scheme's heat (`0.12 + 0.88 * heat`) or the danger from people and dogs that have noticed
  the player (chasing within 30 m, searching within 15 m, curious within 8 m), smoothed (rises in ~0.5 s, falls over seconds).
  Music and visuals both follow it. `URBAN_LIFE_TENSION=0.8` pins it so a hot scheme can be looked at without playing one
  (also lets `--screenshot` show it).
* **Visuals as it climbs:** the field of view closes in, an eight-ring tunnel vignette and a red tint grow from the edges, the picture
  throbs with a heartbeat that quickens from 60 to 130 bpm and the camera gets a faint tremor.
* **Camera beats:** when somebody notices the player (curious or chasing, within range) the camera punches in, jolts and glances at them
  for about a second. **Near miss:** somebody who was onto the player loses them within 10 m (`feel::is_near_miss`): time slows to 0.3x for
  1.5 s, a handwritten "Phew. That was close." appears and a heartbeat sound plays. Off in replays and screenshots.
* **Music** (`audio.rs`, `synth.rs`): four 8 s seamless loops - night bed (always), tension drone, heartbeat pulse, chase hats and stabs -
  whose gains come from `layer_gains(level)`. **Effects:** bin lids (scheme work, bins going to the kerb), dog barks and cat hisses,
  a person's shout in their own voice, screen doors (people stepping in/out), sprinklers on a timer, porch-light click, stingers,
  success and caught. All procedural; `--dump-audio DIR` writes WAVs. F9 mutes; `URBAN_LIFE_MUTE=1` starts muted; no audio device just means silence.
* **Per-person tells** (`ui/tells.rs`): a `Persona` (grump, polite, dramatic, deadpan, nervous, sleepy) is a pure function of the entity id: the
  words of their handwritten notes for each tell, their body habit (stomp, freeze, hop, tremble, sway, torch sweep) and their shout voice.
  Dogs have a temperament (calm, yappy, grumbly). The same person always reacts the same way.
* **Readable markers:** the alert chip (`?`, `??`, `!`, colour = yellow/orange/red) and the note beside it are screen-space UI with a dark
  backing, so they are always on top of the scene (never inside a tree or behind a wall), stay on screen and are pushed apart when
  two people's notes would overlap. The staged pictures in `docs/screens/real/*-tells-night.png` show them. Chips are also slid off the screen-space discs of nearby trees, hedges and bins (`scenery_discs`), so a marker never lies on a canopy.
* **Den summary card** (`ui/changes.rs`): the card after sleeping lists what the humans changed since the last one - defences ("the Hendersons
  put up a brick on the bin lid at the bin"), found/cleared dens, pest control, meetings, moving out.
* Licensing: see `ATTRIBUTION.md` (everything is self-made; no third-party assets).
