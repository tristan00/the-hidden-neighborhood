# Synthesis of the three versions

Nothing else is worked on until this is done and cleaned up.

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
| `observe` | concepts that turn claims into what is observed or inferred from observation | `mapmaker/src/concepts` |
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

## How completeness is proven
`synthesis.tsv` has one row per capability found in any input: what it is, where it was (input, file:line), and its outcome:
- `here <crate>/<module>`: a script checks the module exists and its concept is in a pipeline file, and the row names the test or render that shows it working;
- `rejected <rule>`: it breaks a rule (a cheat, camera-dependent behaviour, values tuned on the verification photos), or it is replaced by a better way named in the row.

The synthesis is done when every row is one of those two, the limit test passes, and the fixed places (Montpellier, Saint-Denis, Clintonville) build, render, and are put beside their street photos.

## Order
1. Split the current map creator into `map`, `sources`, `observe`, `verify`, `cli`, and add the limit test. Check: map.json byte-identical on the fixed places, built from cache, before and after.
2. Build `synthesis.tsv` from the readers' files: every capability of all three inputs, deduplicated, with its outcome.
3. Extend the map format for what `fill`, `game` and `render` need.
4. Rebuild the capabilities by area, in parallel: each agent owns its own modules and definition files and nothing else.
5. Retire the wgpu viewer; delete what is superseded (`verify/SYNTHESIS.md`, `verify/remote_gap.md` once folded into `synthesis.tsv`).
6. Run the fixed places end to end; side-by-side renders with their street photos.
