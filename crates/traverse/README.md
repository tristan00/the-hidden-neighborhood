# Mechanics: how an animal moves through the map (traverse and the sandbox)

The body rules decide what a body can do on a `sim::map::MapData`: walk, run, sneak, squeeze through holes, run
along fence tops, climb walls, pipes and trees, jump between roofs, drop. They live in the one simulation, as
`sim::motion` (`crates/sim/src/motion/`): every body the sim moves (the player, the crew and the squad, people and
pets) moves by them, through the same controller (`motion/drive.rs`, `Driver`). They are engine-free and
deterministic. `crates/traverse` re-exports them under their old paths and holds the `traverse reach` check. The
client's sandbox mode (`urban_life --sandbox`) drives one body in 3D with the same controller; the main game and the
dev levels run the whole sim.

File names below are in `crates/sim/src/motion/`.

## The body: traits (`traits.rs`)

An individual's numbers come from four inputs, nothing else:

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
lean        = clamp(1 / mass_mult, 0.6, 1.05)      share of the mass that is muscle
power       = sqrt(lean) × vigor
squeeze_cm  = species.squeeze_cm × size × girth_mult
take_off_ms = species.jump_ms × power
run_ms      = species.speed.run × power
run_up_ms   = min(0.25 × species.speed.run, 1.5) × power   added to a jump after 3 m of flat run-up
```

A jump lifts the whole body, so take-off scales with the muscle share, not size. Fat widens the body, so condition
hurts squeezing most.

`traverse::roster()` is the sandbox's five authored individuals: Biscuit (fat adult raccoon), Pip (juvenile grey
squirrel), Ember (lean adult red fox), Moss (old opossum) and Tuck (adult brown rat). Between them they cover a heavy,
a light, a fast, a limited and the narrowest body.

## The rules: judge (`judge.rs`)

Every map feature asks the body one question: `fn(&Traits, &Feature) -> Verdict` with `margin = ability / demand`.

- `Clear`: margin of 1.15 or more.
- `Stretch`: 1.00-1.15. Allowed, and the animal recovers for 0.8 s.
- `No`: under 1.00. The link does not exist for this body.

`explain` turns a verdict into words ("hole 12 x 20 cm, you need 13.3 x 17.2 cm").

- **Jump** over a gap `gap` (edge to edge) with height change `dz`:
  - Search the launch angle θ over 15-45°: `vx = take_off cos θ + run_up`, `vy = take_off sin θ`,
    `t = (vy + sqrt(vy² - 2 g dz)) / g`, `reach = max vx t + 0.5 length_m` (the forepaws grab).
  - `margin = reach / gap`.
- **Hop-up** onto a ledge from standing: `take_off² / 2g + 0.7 length_m`.
- **Climb** needs the `Climb` ability, and then:

  | surface | rule |
  |---|---|
  | rough wall (brick, stone, wood, plaster) | `mass_kg ≤ 15`, up to the eave |
  | smooth wall (glass, metal, concrete) | never |
  | drainpipe | `diameter ≤ 2 × paw span` (paw span = 0.18 length) and `mass ≤ load_kg` (PVC 8 kg, cast iron 40 kg) |
  | tree trunk | always; the lowest branch is a surface |
  | fence side | yes; chain link is slow |
  | pitched roof | walkable to 40°, `Stretch` to 50°, a wall face beyond |

  Climb speed is 0.4 run on walls and trees, 0.25 on pipes.
- **Squeeze** through an opening `w × h` cm: `margin = min(w / squeeze_cm, h / (1.3 squeeze_cm))`.
- **Fence top** is walkable when `top_width_cm ≥ 0.08 length_cm` (a 9 cm board cap holds a raccoon; a 3 cm rail
  only a squirrel). Mounting needs `hop ≥ height - 0.25` or a climb.
- **Drop:**
  - `Clear` to 6 body lengths, `Stretch` to 10, else `No`;
  - drops up to 4 lengths are free; beyond that the landing is hard (no damage in the sandbox).

## The world (`world.rs`)

`World3D::build(&MapData)` indexes the map for movement. Every standing height comes from
`sim::map::surface_height`: ground, pavement, kerb, step, deck, fence top and roof. The world adds only:

- **tree canopies:** walkable discs at 0.6 × height, with the crown radius;
- **fence cuts:** the cuts openings make in fences;
- **roof links:** from `sim::map::derive_roof_links` when the map has none.

A tree prop without a `Tree` record is 9 m with a 5.4 m canopy. The 800 m world builds in about 45 ms (release).

## Movement (`body.rs`)

`step_body` moves one `Body` one frame:
- walk, run, sneak, squeeze, fence-top running, climbing, mantling, jumping and falling;
- every limit comes from `judge`, so a move the HUD calls impossible is impossible;
- after every call the body is on or above its surface and outside every wall; a move that would break this is
  undone.

The sandbox steps it at a fixed 60 Hz.

## Reach (`reach.rs`, `indoors.rs`)

Planning-grade answers with the same rules.

- **`coverage`** floods the ground on a grid from a start point:
  - a step between cells is stopped by a fence unless the body fits an opening there or can climb over;
  - roofs are reached from the ground by a climbable wall, a pipe or a tree, or by a jump from a roof already
    reached;
  - it answers "can some individual reach every garden and every house?".
- **`indoors`** walks an interior's rooms and passages:
  - a passage the body does not fit is not in the graph;
  - shafts (cavities, chases, hatches, roof vents) join levels only for climbers;
  - entries are used from reached ground (a sill within a hop) or a reached roof.

### Checking reach on real maps (`traverse reach`)

```
cargo run -p traverse --features cli --release -- reach AREA.json... [--seed N]
```

The `cli` feature adds a binary that gamifies stored areas (the library still depends only on `sim`). Per area it
floods every roster individual's reach from the spawn and reports, for each individual, its ground cells, gardens and
houses, and the share of fence runs it passes through (`fence_use`). Hard checks (exit 1): every garden and every
house is reached by some individual. Reported: the narrowest body passes at least as many fence runs as the widest.
A yard its building covers whole is not a garden and is left out. On 2026-11-25, on the five stored novel places
(Zeist, Winterthur, Lexington, Paderborn, Balma), every garden and every house is reached by some individual. Tuck (the
narrowest) passes 1,000-1,700 fence runs per place; Ash (the widest) 60-520.

## The course (`course.rs`)

`course::add_course` puts plain `MapData` content in a 19 × 11 m patch so the roster's differences show:
- two level garage roofs 3.0 m high and 2.3 m apart;
- a 1.8 m board fence with a 9 cm cap and a 12 × 20 cm ground hole;
- a 7 cm PVC drainpipe onto a garage;
- a tree beside the second garage.

## The controller (`drive.rs`)

`Driver` holds the traversal world (shared, `Arc`), a roster and the one body it drives. `tick(Input, 1/60 s)` turns
a direction, run, sneak and jump into body intents: a jump starts with a crouch (`Traits::jump_windup_s`); a push
stalled 0.12 s against something climbable, or straight at a tree or pipe, mounts it; a push held by a wall it
cannot climb turns along it by the smallest free turn; every transition is logged (`quiet` drivers keep no log).
`Driver::one` and `Driver::with_traits` make the sim's single-individual drivers.

## The sandbox (`crates/client`: `sandbox.rs`, `drive.rs`, `reach_view.rs`, `explore.rs`)

`urban_life --sandbox --map NAME | --bbox S,W,N,E [--animal NAME] [--cam third|first|free]` puts one animal on a
map with the controller and nothing else: no people, pets, crew, survival or death (the main game and the dev levels
have those, all in the sim). The client's `drive.rs` wraps the sim's `Driver` as a resource and adds the camera's
guards and the scripted course runs. The course is added on flat grass near the spawn.

| key | does |
|---|---|
| WASD, Shift, Ctrl | move relative to the camera, run, sneak |
| Space | jump: the roof gap ahead with the best arc, else a hop |
| walk into it | climb a fence, wall, pipe or trunk the body can climb (after 0.12 s of pushing) |
| Tab, 1-9 | next roster individual, or that one |
| G | reach view: what this body can get to (blue) and cannot (red) |
| L, O | roster ledger and its sort column |
| C, F | cycle the camera (third person, first person, free fly), jump to free |
| F3, V | detail overlay, render style |

**Cameras.** The follow camera stays out of buildings and roofs: `drive::clear_camera` tests the line to the animal
against the walls, pitched roof overhangs, parapets and roof boxes. On exit it prints how many frames had the
camera inside a building.

**Log.** Every transition is a log line (`transition ground -> fence (climb)`,
`alley jump: gap 2.3 m, you reach 2.8 m: you make it`, `refused squeeze: ...`).

**Scripts:**
- `--script course` walks the course with the same legs for every animal (`--press SECS:TAB`,
  `--shot-on roof@2:FILE.png`).
- `--script route --route "X,Y X,Y .."` walks waypoints on the real map.
- `--script explore [--seed N] [--explore-secs S]` explores at random: fence gaps and holes, fence tops, pipes onto
  roofs and roof jumps, trees, fresh ground. Its legs are weighted toward unvisited ground, one seeded generator
  drives it, it gives up a leg that stalls, and it prints coverage each minute.
- `tools/check_probe.ps1` runs the course scripts headless and checks the log and the camera.

## Rendering and animation (`crates/client/src/engine/`)

- **`style`:** a `Style` value (palette, material parameters, lighting, post effects) re-skins every mesh tagged
  `StyleRole` at run time, with no mesh rebuilt.
  - One full-screen pass (`post.rs`, `post.wgsl`) adds the toon ramp, colour grading and depth outlines.
  - The default is `toon` (`DEFAULT_STYLE_ID`); `realism` is kept.
  - To add a style, write a `Style` value starting from `Style::realism()` and register it in `StyleRegistry`.
- **`source`:** models are id strings resolved by a registry of `ModelSource`s (procedural now).
  - A source implements `has`, `natural_size_m` and `spawn` (stand on y = 0, face -Z, tag meshes with `StyleRole`).
  - Roster individuals are `animal:<species>:<bcs>:<age>`, built at the individual's own length.
- **`anim`:** the owner sets `LocoIntent` each frame; an `Animator` turns it into a pose.
  - The states are Idle, Walk, Run, Sneak, Climb, Airborne, Recovering, Squeeze, Drop, Anticipate and Balance.
- **`intent_of_body`:** the `LocoIntent` of any sim body (mode, speed, gait, crouch, squeeze), so the crew and the
  squad in the main game and the dev levels are animated from their bodies exactly as the player's animal is.
- **`gait`:** quadrupeds with a `Gait` component get a trait-driven gait (every animal with a body gets one: the
  player's, the squad's, the crew's):
  - stride phase advances with distance travelled, and stride length follows the Froude relation;
  - body condition adds duty factor and waddle;
  - planted paws stay fixed to the surface, with two-bone IK on every leg;
  - climbing and balancing are the same gait in the surface's frame.
- **`crowd`:** numerous models are three nearest rigged models plus one merged mesh per 64 m cell, so a crowd costs
  about `3 × 8 + cells in view` draw calls whatever its size.

**Budget for an 800 m map (release):**
- p99 frame under 33 ms;
- at most 200 draw calls in view and 400 static;
- load under 10 s, memory at most 2.5 GB.

`tools/measure_sandbox.ps1` measures it.
