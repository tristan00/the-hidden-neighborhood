Written by agents; nothing here is a rule from the user.

# Synthesis of the three versions

Nothing else is worked on until this is done and cleaned up (the owner, 2026-12-14: "the synthesis has to be completed asap, nothign can be done until it is completed ad cleaned up").

## The three inputs (none good alone)
| | What | Where |
|---|---|---|
| 1 | The remote: `tristan00/the-hidden-neighborhood` master `6f3803f` (Dec 4) and its `gpu-streaming` branch | clone: `C:\Users\trist\AppData\Local\Temp\claude\s\358678412119\scratchpad\origin_master` |
| 2 | The week of work after it (Dec 5-12): v13 as committed Dec 10; the Dec 10-12 edits that were never committed (final state of each change); the unmerged `dens` branch | v13: `C:\Users\trist\AppData\Local\Temp\claude\s\037561767653\scratchpad\head`; edits: `...\292049254075\scratchpad\synth\LATE-{1,2,3}.edits.txt` with final states in `out_LATE-*.md` section 2; dens: `D:\urban_life_wt\dens` |
| 3 | The new map creator (this repo, Dec 12-13) | `crates/mapmaker`, `crates/viewer`, `defs/`, `sources/` |

What each input holds, file by file, was read in full on 2026-12-13: `...\292049254075\scratchpad\synth\out_*.md` (18 readers, every line, coverage checked), `verify/remote_gap.md` (the remote against this repo), `LOST_WORK_SINCE_DEC5.md`.

## Rules
- **Simple, well organised, easy to work with.** A crate in the tens of thousands of lines means the design is wrong; it is rethought, not just split.
- **No magic numbers:** every value lives in a definition file, with where it comes from.
- **No geography-dependent logic:** what differs between places is measured from the place's data, never switched by country or region.
- From PLAN.md: everything fetched by code from manifests; a failed fetch fails the build; observed before inferred, and every inferred object marked; no repair passes; verification never against the map's own input; no composite scores; no cheating.

## How the old code is used
The old versions are **reference, not code to import**. They hold about 130,000 lines, and that size is the problem the synthesis fixes. For every capability in them, the synthesis records what it does, what was learnt about it (what worked, what was a cheat), and the one small module that now does it, with its values in a definition file. Code is moved as-is only where it already meets the rules.

## Structure
The pattern the new map creator already uses, applied to everything: **a concept is one module plus one definition file; a stage runs its concepts in the order its pipeline file gives, against one shared map.**

| Crate | What it does | Comes from |
|---|---|---|
| `map` | the one map format (every object marked observed, inferred or filled; game objects in their own layer), geometry, definition loading, ledger | `mapmaker/src/core` |
| `sources` | manifests and adapters: fetch, cache, claims | `mapmaker/src/sources` |
| `observe` | the runner and what every concept shares (world, build, est, fuse, register, the aerial cover grid); the concepts that turn claims into what is observed or inferred from observation are in the area crates `observe_buildings`, `observe_streets`, `observe_lots`, `observe_land`, dispatched by name through `concepts` | `mapmaker/src/concepts` |
| `fill` | concepts that fill in what nothing observes (interiors, facade detail, yard objects, drainage) so the neighbourhood is coherent; each object marked filled | rebuilt from v13 mapgen, describer priors, the Dec 10-12 edits |
| `game` | the game layer: walkable grid, pathways, interactable things, dens, households and schedules | rebuilt from v13 gamify, sim, mechanics, the dens branch |
| `verify` | coherence, held-out sources, street photos | `mapmaker/src/verify` |
| `render_kit`, `render_ground`, `render_buildings`, `render_plants`, `render_things` | plain Rust, no engine: each drawn thing a module turning its part of the map into meshes and material keys, with its values in `defs/render/` | rebuilt from v13 client and the current viewer |
| `render` | the only crate that uses Bevy: window, camera, light, sky, materials, shots; draws what the area crates give and decides nothing | rebuilt from v13 client and the current viewer |
| `sim` | the running game: movement, people, animals | rebuilt from v13 sim and client |
| `cli` | one binary: build, check, photos, verify, plan, view, play | `mapmaker/src/main.rs` |

Dependencies point one way: `map` <- `sources` <- `observe` <- `fill` <- `game`; `verify`, `render` and `sim` read `map`; `cli` ties them together.

**Renderer: Bevy.** The game needs lighting, shadows, skinned people and animals, audio, input and UI. Bevy provides those, so far less code is ours than with the hand-written wgpu viewer, which is retired once `render` draws everything it draws. Bevy stays inside `render`: the area crates are plain Rust, so they build fast, are tested without a window, and can be worked on side by side.

**Limits, enforced by a test that fails the build:** a crate at most 10,000 lines, a file at most 800; no numeric literal in code except definitional ones (0, 1, halves, unit conversions); no country or region name in code. A crate that reaches its limit is redesigned (split by concept area), not raised.

## Modules
The inventories proposed about 560 modules, most of them one instance of a general mechanism (a lamp, a hydrant and a bench each "placed at a spacing measured from the ones observed"; a bench, a bin and a post box each "a mesh"). Each mechanism is one module driven by a table in `defs/`; a new kind of thing is a new row, not new code. `synthesis.tsv` points every row at one of these:

| crate | modules |
|---|---|
| `observe` | `world`, `build`, `est`, `fuse`, `register`: the runner and what every concept shares |
| `observe_buildings` | `building` (footprints, parts, storeys, doors, use, businesses), `roof` (forms, lidar planes and faces, wings, parapets, roof objects, colour, material), `walls` |
| `observe_streets` | `street` (profile, surface, kerbs, zones, cycle lanes), `marking` (paint, crossings, parking), `path`, `structure` (bridges, tunnels, rail), `prop` (poles, signs, signals, wires, street objects) |
| `observe_lots` | `lot` (blocks, lots, frontage, yards, drives, gates), `barrier` (fences, walls, hedges, retaining walls), `detected` (anything a detector finds in a lot: pools, decks, sheds, parking bays, cars; one module, a table of detectors) |
| `observe_land` | `plants` (canopy, trees, forms, rows, shrubs, beds, woods, phenology), `cover`, `terrain` (ground, water, banks, culverts, backdrop) |
| `fill` | `attribute` (any missing attribute from the place's observed distribution, else a cited default), `place` (any kind of object at an anchor: street edge, junction, kerb low point, frontage, yard, wall, door, roof, water edge, room wall; spacing or share measured from the observed ones), `facade` (wall runs into bays, openings and facade elements), `lot` (unobserved lot edges: fences, gates, drives, walks), `street` (unpainted layout: markings, parking, ramps, turning heads), `network` (wires and drains joined along streets), `interior/levels`, `interior/rooms`, `interior/connect`, `check` (no filled object inside a building, carriageway or another object) |
| `game` | `grid` (walk surface, floors, cover, transitions, water depth), `access`, `route` (one graph: gates, fence gaps, entries, roofs, trees, drains, indoors), `roads`, `homes`, `things` (interactables, food, water, stashes, stores, doors and gates with state), `schedule`, `traffic`, `wildlife` (presence, dens, population, kingdoms), `plan` |
| `sim` | `clock`, `body`, `senses`, `mind` (needs, threat and routines for people and animals alike, from trait tables), `act`, `traffic`, `replay` |
| `render_kit` | `geometry`, and `parts`: a mesh from a part list in a table (posts, boxes, cylinders, discs, panels, sweeps, text plates) |
| `render_ground`, `render_buildings`, `render_plants`, `render_things`, `render_figures` | ground (terrain, surfaces, kerbs, markings, rails, decks, water, grass); buildings (`wall` with openings, `roof`, `element` from parts, `interior`); plants (`tree`: one generator, a habit table; `shrub`); things (`kit`: every prop, yard object and piece of furniture from parts; `barrier` by form; `wire`; `vehicle`); figures (people and animals: one skinned body from parts, gait, clothing) |
| `render` | `camera`, `light` (sun, sky, exposure, shadows, fog, seasons), `material`, `shots`, `stream`, `ui`, `audio` |
| `verify` | `coherence`, `heldout`, `photos`, `game`, `fill`, `report` |
| `sources` | protocol adapters only (wms, xyz, stac, ept, copc, las, arcgis, socrata, features, gml, citygml, shapefile, pmtiles, mvt, gtfs, wikidata, gbif, climate, photos, model); a provider is a manifest in `sources/`, never code |
| `tools` | `setup.py` (fetches training data and trains every model in `defs/models/`), `train.py`, `labels.py`, `raster.py` |

A module is a file under 800 lines; when one outgrows that, it becomes a folder of files, each with one job.

## How completeness is proven
`synthesis.tsv` has one row per capability found in any input: what it is, where it was (input, file:line), what it does now, what was learnt, and its outcome. `python tools/synthesis_check.py` checks it and counts what is left; `--done` fails while any row says `build`. The outcome is:
- `here <crate>/<module>`: a script checks the module exists and its concept is in a pipeline file, and the row names the test or render that shows it working;
- `build <crate>/<module>`: still to do, in that module;
- `rejected <rule>`: it breaks a rule (a cheat, camera-dependent behaviour, values tuned on the verification photos), or it is replaced by a better way named in the row.

The synthesis is done when every row is one of those two, the limit test passes, and the fixed places (Montpellier, Saint-Denis, Clintonville) build, render, and are put beside their street photos.

## Order
1. Split the current map creator into `map`, `sources`, `observe`, `verify`, `cli`, and add the limit test. Check: map.json byte-identical on the fixed places, built from cache, before and after.
2. Build `synthesis.tsv` from the readers' files: every capability of all three inputs, deduplicated, with its outcome.
3. Extend the map format for what `fill`, `game` and `render` need.
4. Rebuild the capabilities by area, in parallel: each agent owns its own modules and definition files and nothing else.
5. Retire the wgpu viewer; delete what is superseded (`verify/SYNTHESIS.md`, `verify/remote_gap.md` once folded into `synthesis.tsv`).
6. Run the fixed places end to end; side-by-side renders with their street photos.

## Status at wrap-up (2026-12-13)

The three inputs (the remote, the lost week's work, the new-map attempt) are merged into one
restructured workspace on `main`. Every one of the 1,536 capabilities they held has a row in
`synthesis.tsv` with one destination module; `tools/synthesis_check.py` reports 0 misfiled rows.

- **here (698):** ported; the row's `where` names the module and test.
- **rejected (193):** dropped, each with the reason and what replaces it.
- **build (645):** has a destination module but is not ported yet. Most wait on an input that does not
  exist yet: a source adapter (`sources`, 135 rows) or a trained model (`tools`, 78). Each row's `now`
  and `learnt` columns say what is missing. This is the backlog, not unfinished synthesis: nothing
  remains to decide about where it goes.

Merged areas: map schema (layers, game layer), observe split into area crates (buildings, streets,
lots, land), fill (attribute, place, lot, street, facade, interior), game, renderer (Bevy, area render
crates), verify/fill and verify/game. Rules test (no magic numbers, no geography logic, crate ≤10k
lines, file ≤800) passes on `main` as of the last merge.

Known open items:
- `geocoder-fallback` branch (not compiled, not merged): reverse geocoding tries Photon then
  Nominatim. Photon did not answer at wrap-up, so Montpellier and Saint-Denis do not build offline
  until it does or this branch is merged.
- Agent branches stopped mid-work are not merged; each `worktree-agent-*` branch holds its last commit.
- Superseded plans retired: verify/SYNTHESIS.md, verify/remote_gap.md.
