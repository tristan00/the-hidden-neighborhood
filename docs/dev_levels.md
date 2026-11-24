# Dev levels: building features against requirements

Most of the game's features are built this way: write the requirement as a scripted run in a **dev level**, then make the
game pass it **on places nobody has looked at yet**. This document is the process and the reference for the first dev
level, `garden`.

## Three ways to run the game

| mode | what it is for | command |
|---|---|---|
| main game | the real thing: a run of a season | `urban_life` (menu) or `urban_life --place latlon:LAT,LON` |
| sandbox | the player's animal alone on a real map: movement, climbing, cameras, map fidelity | `urban_life --sandbox --map NAME` or `--bbox S,W,N,E` |
| **dev level** | the sandbox with a living town in it, built for one location, plus scripted runs that pass or fail | `urban_life --dev-level garden --place latlon:LAT,LON` |

A dev level does not replace the sandbox: the sandbox stays the place for traversal and map work. A dev level adds people,
their homes and things, the squad, and the stealth rules, and it ends in a verdict.

## The two phases of map generation

1. **Authentic** (phase 1, `mapgen::load_area_report` → `build_from_sources`): the neighbourhood as the best available
   sources show it: OSM, building registers, parcels, aerial photos, LiDAR. Nothing in this phase is invented that a
   source could tell us; what it fills (fences, yard objects) is marked `Source::Generated`. See `docs/maps/`.
2. **Gamified** (phase 2, `mapgen::gamify`): the authentic map made into a level. It decides everything that no source
   can know, and does **all the thinking** so that the run-time simulation only carries it out:
   * **Homes** (`gamify/homes.rs`): each house as a *property*: its lot, front and back doors (from the generated
     interior), garage and garage door, driveway, and every yard object and bin on the lot, front and back. Each is
     **scored for how completely the sources describe it** (a real parcel, both doors, a garage, a driveway, observed
     yard objects front and back, bins, a car seen on the photo, rooms, a usable back garden).
   * **People**: a handful (5 by default) go to the best-scored homes, one household each. The best home whose garden has
     room for a chair and pots gets the gardener. Roles: retiree (the gardener), commuter, home worker, shift worker.
     Each has senses (how far they see, their field of view, how well they hear) and walking and running speeds.
   * **Things** (`sim::town::Thing`): what animals can meddle with: the bins and compost on the people's lots (taken off
     the static map, since they can now be knocked over), raised beds (with something growing in them in spring and
     summer), and **what is added to fill a gap**, each one noted in the report: a bin where a home has none, flower
     pots by the door, the gardener's chair, table and seeded plant pots.
   * **Cars and garages** (`gamify/roads.rs`): a car per home, kept in the garage when there is one (with its door),
     else on the driveway (where the photo showed a car, that car), else on the street on the side the traffic drives.
     Routes out of the garage or driveway (reversing out), along the roads on the correct side for the region (left in
     Britain, Ireland, Australia and New Zealand) to the edge of the map, and back.
   * **Weeks** (`gamify/week.rs`, `gamify/sun.rs`): each person's plan for seven days from the start time, act by act:
     getting up, breakfast, out of the door, the garage door, the drive to work off the map, home in the evening,
     cooking, the garden, bins out on bin night, television, bed. By role, weekday, **season** (by hemisphere) and
     **daylight** (sunrise and sunset computed for the place and date, in its local clock time). Every walk is already a
     path found on the walk grid and every drive a route. The plan is fast-forwarded to the start time.
   * **Grids** (`gamify/grids.rs`): where a person can walk (walls, fences except gates, hedges, beds, pools, things are
     out) and how high the cover stands in each half-metre cell (what a line of sight must clear: walls, solid fences,
     hedges, shrubs, cars, bins, pots; chain link and railings are seen through).
   * A **stage**: a level can ask for a situation at the start time. `garden` asks for the gardener in the chair among
     the pots, whatever their routine says (the report notes when that is out of season or after dark).

   `mapgen gamify LAT LON [--size M] [--when "YYYY-MM-DD HH:MM"] [--residents N] [--garden]` runs both phases and prints
   phase 2's report: which homes, why, what was added, each person's role and what they are doing at the start.

## The town at run time (`sim::town`)

`Town` executes the plan, deterministically, **one tick per 1/20 s of real time**: a second in the town is a second on
the clock, and nothing is scaled. (Headless runs compute the same ticks as fast as the machine allows; the town's clock
still advances one twentieth of a second per tick.) The only decisions it takes are the reactions to animals:

* **Sight** (`town/senses.rs`): a view with a sharp centre (±30°), a near periphery (±60°) and a far periphery (±95°)
  that only catches movement; nothing behind. Strength = zone × distance (range grows with the animal's size and the
  light) × size × how it moves (still 0.25, sneaking 0.4, eating 0.5, walking 0.8, running 1.2) × light; zero if the
  cover hides both the animal's top and its middle. Sitting people's eyes are lower than standing ones', and their
  heads turn: glances to the side on a cycle phase 2 gave them, and toward whatever they notice.
* **Sound**: every noise has a radius (sneaking 0.6 m, walking 2.5 m, running 5 m, climbing 3 m, eating seeds 1 m,
  nibbling a plant 0.7 m, a pot knocked over 9 m, a bin 12 m, a squirrel's alarm call 14 m, a shout 25 m). A person
  hears it inside radius × their hearing (×0.4 indoors). A sound makes them look; a sound can raise awareness only
  to the noticing mark (it says *something* is there, not what); a loud one sends them over to look.
* **Awareness** per person per animal: rises with sightings (×1.5 for 90 s after a chase: on edge), falls after a
  second unseen. **0.35 noticed** (they look at it), **1.0 spotted** (they chase it, or shoo it if it is out of reach
  up a fence or a tree). A **chase** runs on the walk grid, is caught within 0.75 m on the ground, and is given up when
  the animal is lost from sight for 3 s, is out of reach, has been chased 14 s or 28 m. Then they shoo (arms up,
  shouting) and walk back to where they were, and the plan goes on.
* **Commands** (`TownCommand`): eat from a pot or bed (seed by seed; with no seeds left, the plant), stop eating, knock a
  thing over, call. Refusals say why (too far, nothing left).
* **The squad** (`town/squad.rs`): orders `Follow`, `Stay { at }`, `Decoy { lure_at, flee_to }`. In dev levels the squad
  is perfectly obedient. A decoy runs to the lure spot, calls until someone chases it, leads them to the flee point
  (over a fence, out of reach), lies low until nobody is near, then comes back.
* Everything is journaled (`TownEvent`).

The client (`crates/client/src/devlevel/`) moves the bodies with the sandbox's traversal controller (the squad mate has
its own driver on the shared traversal world), reports them to the town each tick and draws the town: people (sitting,
standing, walking, running; hidden indoors and away), cars, garage doors, pots with their seeds and seedlings, alert
chips (`?` curious, `??` searching, `!` chasing) and a panel with the clock, the people, the squad and the log.

Keys on top of the sandbox's: **T** eat from what is in reach (again to stop), **K** knock it over, **Z** send the squad
mate to draw off the nearest person, **X** call it back, **B** show what people see.

## The process: requirement → scripted run → pass on new places

1. **Write the requirement as a run.** A scripted run (`devlevel/script.rs`) is built from the stage phase 2 set (where
   the chair is, which way the gardener faces, which pots are in front, beside and behind), never from coordinates, so
   it works on any map. It plays the animal the way a careful player would: it reads the people (where they look,
   whether they are noticing it, whether they are coming back) and keeps still while watched. It ends with a
   **verdict** that checks the requirement from the town's journal and state.
2. **Make it fail for the right reason first**, then build the mechanic until it passes. Unit tests in `sim/src/town/
   tests.rs` pin the rules on a hand-made garden with no network (they run in milliseconds).
3. **Pass on places nobody has looked at.** Pick locations that have never been generated (not the presets, not the
   audit places, not anything in the cache) in different regions, and run every script there headless:

   ```
   urban_life --dev-level garden --place latlon:LAT,LON --script NAME --headless
   ```

   Exit code 0 is a pass, 2 a fail; the log says what happened and the verdict why. `DEV_TRACE=1` prints the
   positions, modes, goals and awareness every quarter second. A first run downloads the place's sources (minutes);
   later runs are cached and take about a second.
4. **Watch it.** Drop `--headless` to watch the same run in a window, in the camera you want (`--cam first|third`);
   drop `--script` to play it yourself.
5. **When a place fails, find out whose fault it is**: the map (phase 1: a fence that is not there), the level
   (phase 2: a chair against a wall, a flee point at a gate), the rule (`sim::town`) or the script. Fix that layer, add
   a unit test when it is a rule, and rerun every place.

## The `garden` dev level and its requirements

| requirement | how it is checked |
|---|---|
| Not location-specific: give a location, both phases run, people, homes, their things and their weeks | `mapgen gamify` / the level's startup report on new places |
| The gardener sits in the garden among seeded pots behind, beside and in front of them | the `garden` stage: 3 pots in front, 2 beside, 3 behind, 6 seeds each, visible in the soil |
| A squirrel sneaks in behind and eats the seeds behind the gardener without being caught | `--script sneak-behind`: every seed behind eaten, never spotted, got home |
| Eating from the pots in the gardener's view gets it seen and caught | `--script eat-front`: ate in view, spotted, chased, caught |
| Detection, noise and field of view | `sim::town` senses and reactions, unit-tested |
| Squad orders: the squad mate draws the gardener off while the player eats and gets away | `--script decoy`: order taken, squad mate chased and not caught, player never spotted, at least a pot's seeds eaten in front, got home |

Options: `--when "YYYY-MM-DD HH:MM"` (local time at the place; default `2026-05-16 14:00`, a spring Saturday),
`--residents N` (default 5), `--size M` (default 300 m), `--at X,Y` (where the player starts; default behind the
gardener), `--seed N`.

## Adding a dev level or a requirement

* A new **requirement** for the garden: a new script name in `devlevel/script.rs` (`NAMES`, a `build` arm, a `verdict`
  arm), then make it pass on new places.
* A new **mechanic in the town**: rules in `sim::town` with unit tests on a hand-made scene; anything that can be decided
  before the run (who, where, when, which path) belongs in `mapgen::gamify`, not in the town.
* A new **dev level**: a new `gamify::Stage` (what must be true at the start) and its scripts. Keep levels to one
  situation each.

## Places used so far

None of these had ever been generated before this level was built. The first four were used while building it, the last
three were held out and only run once it passed the first four (Boise and Perth failed the decoy at first, see below).
Every run: `--size 300 --when "2026-05-16 14:00"`.

| place | lat, lon | phase 1 | homes | sneak-behind | eat-front | decoy |
|---|---|---|---|---|---|---|
| Upper Arlington, Ohio | 40.0035, -83.0700 | 3DEP, NAIP, no parcels | 17 | pass | pass | pass |
| Moortown, Leeds | 53.8457, -1.5300 | OSM, Overture only | 109 | pass | pass | pass |
| Gievenbeck, Münster | 51.9600, 7.5730 | ALKIS parcels, NRW LiDAR, DOP10 | 9 | pass | pass | pass |
| Bryndwr, Christchurch (autumn) | -43.5110, 172.5900 | OSM, Overture only | 114 | pass | pass | pass (2nd try) |
| Boise, Idaho (held out) | 43.6045, -116.2290 | 3DEP, NAIP | 32 | pass | pass | pass |
| Claremont, Perth (held out, autumn) | -31.9800, 115.7850 | OSM, Overture only | 50 | pass | pass | pass (2nd try) |
| Roundhay, Leeds (held out; mostly park) | 53.8360, -1.5050 | OSM, Overture only | 9 | pass | pass | pass |

What the new places found, and where it was fixed:

* A neighbour weeding in the next garden froze the careful script for good: "watched" now means the town's own sight
  test (field of view, range, cover), so a fence hides you (script).
* The decoy stopped at the foot of the fence it was sent to, ran through a gate, squeezed through railings, ran into a
  tree and climbed it, ran up a house wall: the flee point is now just past a solid fence with a top to stand on that
  the person cannot walk round, and both runs (in to the lure spot from where the mate is, out to the fence) must be
  clear of trees, walls, drainpipes and other fences (script).
* A person who caught or shooed an animal re-spotted it every 2.5 s forever (and a commuter never left for work):
  after a catch they leave that animal be for 30 s, after shooing for 15 s (`sim::town`).
* A decoy on the ground with the chaser closing in now keeps running away, never back toward the chaser (`sim::town`).
* The player retreated to a spot in the returning gardener's view: it now hides where cover blocks the view from the
  chair, behind it, and sends the decoy in again (up to three tries) when a chase was too short to eat a pot's seeds.

## Known limits

* Starting a level in the middle of a departure counts the person as already gone (the plan fast-forwards to the last
  lasting act: stay, sit or away).
* The `garden` stage puts the gardener in the chair at the start time whatever the hour or season (the report says so
  when it is dark or winter); their week around it is their own.
* People indoors cannot see out yet (no windows in the sight test) and are not drawn.
* Pots, chairs and tables are not solid to the animals (the traversal world does not know them); they are solid to people.
* The town is separate from the main game's `Sim`; merging them is future work.
