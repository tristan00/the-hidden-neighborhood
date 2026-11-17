# Rooftops and daylight

Before/after day captures of the rooftop (`roofgap`), `street` and `garden` views on both presets (`london-hackney`,
`newyork-parkslope`), 1280x720, raccoon, 13:00.

* `before/` is the state at the start of this task, `after/` is now.
* Reproduce: `cargo build --release; powershell tools/capture_roofs.ps1 -Out docs/sandbox/roofs/after` (6 runs, 10-11 s each,
  `after/capture-times.txt`; the limit is 60 s). Numbers: `powershell tools/measure_daylight.ps1` (output in `measure.txt`).

## What the blue boxes were

The big periwinkle blocks on every flat roof were the **rooftop units and vents** (`world_mesh::roof_boxes`): two cuboids per
tall flat roof (a 1.6 x 1.1 x 1.2 m unit and a 0.5 m post) drawn in `WALL_PERIWINKLE` at 0.8, i.e. the *cool wall colour*, the same
at every roof, with no cap or detail. Against a roof that was itself pale (`ROAD` x 0.9, which the midday sun lifted to near
white) they read as unexplained blue crates. Low roofs had nothing on them, and the parapet cap was full-strength `PAVEMENT`, so
the whole frame came out white.

**Fix** (`roof_dress.rs`, new, plus `paint.rs`, `world_mesh.rs`):

* One shared plan per roof (`roof_dress::plan`): an edge (parapet on flat roofs, eaves on pitched ones), a colour variant, and
  pieces: chimney, vent pipe, rooftop unit, skylight. Bases come from `sim::map::roof_height`, the function `surface_height` is
  built from. Bigger roofs get more pieces. The mesh, the camera/obstacle code (`roof_boxes`) and the test all read the plan.
* Pieces are brick (chimney, pale cap, dark flue), warm grey metal (vent, unit) and a pale-framed glass skylight. Nothing is blue
  except glass. Skylights are flush panes (4 cm), not obstacles.
* Five roof colours (`paint::roof_variant`: terracotta, slate, ochre, sage, plum), all deeper than the walls, on flat and
  pitched roofs alike. The values are linear: 0.32-0.45 of the swatch, which is a mid sRGB tone.

## Daylight

* **The midday sun was too strong on up-facing surfaces.** Roofs, pavement and road came out at or above 0.9 luminance. New
  `look::DAY_SUN = 0.72` (sun relative to the realism look, in the default style and the style guide). The road is 0.7 of its
  swatch and the parapet 0.9 of `PAVEMENT`, so the cream caps are still the lightest thing but not white.
* **Dark speckle in distant grass was outline ink.** Crossing blades inside a far clump drew `INK` lines (the pixels are exactly
  `#3F284F`). `post.wgsl`: the outline threshold climbs to 8x between 10 and 30 m, and the thin-feature probe widens from 3 px to
  7 px (10-18 m) and 12 px (beyond). Silhouettes (walls against sky, roofs against street) are still inked. Some dark tips remain
  on grass 10-25 m away in the garden view; the far verge in the street view is clean.

## Measured (`measure.txt`)

| | london-hackney | newyork-parkslope |
|---|---|---|
| Rooftop pixels above 0.9 luminance (lower half of `roofgap`), before / after | 96.6 % / 0.2 % | 88.0 % / 5.4 % |
| Dark pixels (<0.25) in distant grass (street view, rows 250-330, left half), before / after | 0.89 % / 0.16 % | 0.19 % / 0.00 % |

Tests: `roof_dress::tests::every_roof_is_dressed_on_london_hackney` and `..._on_newyork_parkslope` (every roof has a parapet or
eaves; at least half have a chimney, vent or skylight: 432 of 530 and 1287 of 1632; 5 colour variants; every piece stands on
its roof by the shared height). The full `cargo test --release` passes (traverse routes, surface-height, scripted squirrel and
raccoon runs, style-material test).

## Budget (45 s run each, `budget-run.txt`, 800 m)

| Limit | Budget | london-hackney | newyork-parkslope |
|---|---|---|---|
| Frame time p99 | under 33 ms | 7.4 ms | 7.5 ms |
| Static draw calls | at most 400 | 343 | 351 |
| Draw calls in view | at most 200 | 139 | 151 |
| Triangles | at most 12 M | 7.0 M | 10.2 M |
| Cold load | under 10 s | 5.5 s | 6.6 s |

Max frame 31-32 ms is the first-frame spike, as before (11-14 ms in the previous run); p99 is the budget measure.
