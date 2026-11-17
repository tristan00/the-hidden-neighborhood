# Sandbox graphics audit and map budget

Measured 2026-11-16 on one machine: Intel Core Ultra 9 285K, RTX 5090 (Vulkan), Windows 11, 1600x900 window at 144 Hz vsync
(so frame times step in 6.9 ms units), `cargo build --release`. Sandbox = `pest_heist --sandbox`. Screenshots are in this folder.

## Bugs

Every repro is one command, under 60 s (each runs 3 s and saves a PNG). `--at`, `--heading` and `--size` were added to the
sandbox for this audit.

| # | Bug | Repro | Cause |
|---|---|---|---|
| 1 | Kerbs run across junctions: 14 cm high white walls lie across the road surface where a side street meets another road (`bug1-feet-in-asphalt.png`, also visible in bug 2). | `pest_heist --sandbox --map london-hackney --size 300 --species fox --at 152,25.5 --heading 80 --cam-distance 1.2 --hour 13 --screenshot bug1.png --screenshot-at 2 --quit-after 3` | `world_mesh.rs:378-383`: each road emits a kerb cuboid along its whole length on both sides and never trims it where another road crosses. |
| 2 | Characters stand below the floor: a rat on asphalt has no visible legs, the body sits in the road surface (`bug2-rat-sunk-in-road.png`). The same happens on door steps and kerbs. | `pest_heist --sandbox --map london-hackney --size 300 --species rat --at 150,24 --heading 80 --cam-distance 0.5 --hour 13 --screenshot bug2.png --screenshot-at 2 --quit-after 3` | The animal is always placed at height 0 (`sandbox.rs:294`, `to_bevy(p.pos, 0.0)`) but floors are raised: asphalt top 0.04 m (`world_mesh.rs:375`), door step 0.14 m (`world_mesh.rs:334`), kerbs 0.14 m (`world_mesh.rs:382`). A 22 cm rat loses 4 cm of leg on any road. There is no ground-height function. |
| 3 | The animal walks straight through kerbs, door steps and the building plinth. | same as bug 2, then walk with W across the kerb | `sandbox.rs:81-84`: `step_controller` only asks `MapData::is_blocked`, which knows buildings, water and the bounds, not the solid street furniture drawn by `world_mesh.rs`. |
| 4 | Maps of 400 m and 500 m failed to load ("area N needs >= 3 in-bounds points"). Found while making size configurable. | `pest_heist --sandbox --map london-hackney --size 400 --quit-after 1` (before the fix) | `fill.rs:167` `pt()`: a yard rectangle rotated onto the map edge came out at x = -1.1e-16, which `MapData::validate` rejects. Fixed by snapping values under 1e-6 to 0; `mapgen/tests/presets.rs::cropped_sizes_are_valid` covers it. |

No broken model was found. All 11 species spawn and render in the sandbox (sweep: `--species` for each, 3 s each, no
"no model" error, cropped montage checked by eye). The gallery shots in `docs/screens/cast-*.png` show intact bodies. Not
checked: animation while walking, since the sandbox cannot be scripted to walk.

## Map size measurements

Sizes 200, 400, 600 and 800 m on two presets: `london-hackney` (sparse) and `newyork-parkslope` (dense). 45 s per run,
raccoon, follow camera, `tools/measure_sandbox.ps1`. Smaller maps are cropped from the bundled 600 m extract; 800 m uses
Overpass data fetched once and committed in `cache/` (all six presets). Load = process start to frame 5 drawn (disk warm,
process cold). Memory = peak working set / peak private bytes (CPU side; GPU memory was not measured). Draw calls = static
mesh entities / meshes in view at 4 s (static + the one animal).

| Preset | Size | Map build | Load | Peak WS | Peak private | Draw calls static / in view | Triangles | avg ms | p99 ms | max ms |
|---|---|---|---|---|---|---|---|---|---|---|
| london | 200 | 12 ms | 1.2 s | 585 MB | 1168 MB | 29 / 30 | 0.42 M | 6.95 | 7.45 | 10.9 |
| london | 400 | 73 ms | 1.6 s | 934 MB | 1827 MB | 89 / 51 | 1.85 M | 8.58 | 20.97 | 21.7 |
| london | 600 | 152 ms | 2.7 s | 1481 MB | 1935 MB | 194 / 87 | 3.99 M | 8.52 | 20.98 | 30.9 |
| london | 800 | 267 ms | 5.1 s | 1868 MB | 1853 MB | 337 / 129 | 7.39 M | 8.49 | 21.03 | 22.5 |
| new york | 200 | 35 ms | 1.1 s | 651 MB | 1338 MB | 29 / 34 | 0.75 M | 8.59 | 21.04 | 21.7 |
| new york | 400 | 138 ms | 2.0 s | 1214 MB | 1889 MB | 99 / 60 | 2.96 M | 8.20 | 20.96 | 37.2 |
| new york | 600 | 301 ms | 3.3 s | 2043 MB | 1926 MB | 206 / 98 | 6.70 M | 6.95 | 7.53 | 8.7 |
| new york | 800 | 629 ms | 5.8 s | 1875 MB | 1670 MB | 351 / 143 | 11.28 M | 6.95 | 7.44 | 31.5 |

Reading the table honestly: frame time does not grow with size on this GPU. The 21 ms p99 rows are the same scene as the
7 ms rows run a minute apart (vsync stepping to 3 frames on a few percent of frames, not a size effect: 800 m is
7.4 ms on both presets in the later runs). Load time, memory, draw calls and triangles do grow with size. A weaker GPU
will fail p99 first because the 800 m New York map is 11 M triangles; this machine cannot show that.

Chosen size, 60 s runs with the default (no `--size`): london 800 m: exit 0, load 4.9 s, avg 6.95 ms, p99 7.43 ms, max 10.2 ms;
new york 800 m: exit 0, load 6.2 s, avg 6.95 ms, p99 7.41 ms, max 29.5 ms (a 1.5 s hitch showed once in the script run of
the same map, see Risks).

**Largest size that meets the budget: 800 m (the maximum tried). It is `sandbox::DEFAULT_MAP_SIZE_M`**, pinned by
`sandbox::tests::default_size_is_the_audited_one`. Before: 600 m. Cost of the change: 800 m has 1.7x the draw calls and
1.7x the triangles of 600 m on New York.

## Budget

Later tasks must stay inside these limits on the sandbox at the default size, measured with
`tools/measure_sandbox.ps1` on both presets (the margin is the measured worst case plus headroom; re-measure if the
hardware differs).

| Limit | Value | Measured worst case at 800 m |
|---|---|---|
| Cold load (process start to frame 5) | under 10 s | 6.2 s |
| Frame time p99 | under 33 ms | 7.4 ms (21 ms in noisy runs) |
| Static draw calls (map meshes) | at most 400 | 351 |
| Draw calls in view, static + dynamic | at most 200 | 143 |
| Memory, peak working set | at most 2.5 GB | 2.04 GB |
| Triangles (static map) | at most 12 M | 11.3 M |
| Survives | 60 s run exits 0 | both presets, exit 0 |

The existing `scene::DRAW_CALL_BUDGET` of 500 stays as the hard ceiling. New models, effects or props must be added against
the headroom above (49 static draw calls, 57 in view, 0.46 GB, 0.7 M triangles on the densest preset), or the budget
must be re-measured and this section updated.

## Risks and not measured

- One run of `newyork-parkslope` 800 m showed a single 1.5 s frame (max 1503 ms); the direct 60 s run showed 29.5 ms. Not reproduced, cause unknown.
- GPU memory, integrated GPUs and 60 Hz displays were not measured; the p99 headroom is large only because of the RTX 5090.
- Loading 800 m needs `cache/overpass_*_800.json` (about 1-1.8 MB each, committed); without them the sandbox fetches from Overpass, which took 40 s to over 2 min.
- The main game (not the sandbox) is unchanged and still uses 600 m maps.

## Fixes (task R18-6)

One surface-height function, `sim::map::surface_height(map, p)` (`crates/sim/src/map/surface.rs`), answers what a foot rests on
at a map point: open ground 1.6 cm, pavement 2 cm, path 3.5 cm, asphalt 4 cm, kerb 14 cm, door step 14 cm, deck 30.5 cm, the
top rail of a fence (its height), a roof (flat, or the slope of a pitched one). The sandbox mesh builder (`world_mesh.rs`)
draws kerbs, steps, decks, fence caps and roofs from the same constants and helpers (`kerb_runs`, `door_of`, `pitched_roof`,
`prop_yaw`), so drawn and walkable cannot drift apart. Scenery placement asks the same function (`on_ground`), and the
sandbox controller and animal height use it; the traverse crate should too.

| # | Bug | Fix |
|---|---|---|
| 1 | Kerbs across junctions | Kerb stones are laid in 25 cm cells and left out where another carriageway covers them (`kerb_runs`). |
| 2 | Animal below the floor | The animal stands at `surface_height` (never beneath, at most 1.4 cm above for any species); a below-surface check logs a warning per frame and a count on exit. |
| 3 | Walks through kerbs, steps | It climbs steps up to 35 cm (`MAX_STEP_UP`: kerb, step, deck) and is refused anything taller (fence tops, walls). |
| 4 | 400/500 m maps failed to load | Fixed in R18-5; screenshot only for "after". |

Also fixed while here (found by reading the mesh code against the floor heights): road joints used the wrong colour
(pavement squares at bends took the tarmac colour); the pitched roof overhang had no underside (see-through from below);
fence posts poked 10% above the fence and low fences had no continuous top; grass tufts, lawn patches and shrubs were placed
through decks, steps and fence tops (now only on open ground); puddles and decals floated 1-4 cm above the surface they sat on
or straddled two heights (now at the surface plus 4 mm, dropped if they would straddle); grass layers were at 4 cm to
-4 cm and are now 0 to 16 mm so nothing is more than 1.6 cm from where feet rest.

Checks: `cargo test -p pest_heist surface_tests` places all 11 species on ground, kerb, deck, fence top, flat roof and pitched
roof on both `london-hackney` and `newyork-parkslope`, and measures the lowest vertex of the model against the highest
triangle `world_mesh::build` draws there: gaps 0.4-1.4 cm. `tools/repro_bugs.ps1` runs every repro (all under 6 s, exit 0, zero
below-surface warnings) and saves `docs/sandbox/bugs/*-after.png`; the `*-before.png` shots are from the R18-5 binary.
Not measured: a visual pass of animation while walking over a kerb (the sandbox cannot be scripted to walk).

Cost of the fixes at 800 m (`tools/measure_sandbox.ps1`, 12 s runs, same machine): NY map build 613 -> 744-787 ms, load 5.8-6.0 s
(budget 10 s), static draw calls unchanged (351 / 143 in view), triangles 11.28 M -> 9.75 M (scenery is no longer placed on
paving, decks and steps), avg 6.95 ms and p99 7.5 ms on the quiet runs. As in the audit, some runs on this machine step to
15-17 ms average with a long frame regardless of build (the old binary did it too: avg 15.2 ms, max 1484 ms in one of four
runs), so frame times from single runs are noise. GPU memory still not measured.
