# The neighbourhood in the soft toon style

Every building, roof, fence, gap, hole, pipe, tree, garden, road and the sky is drawn in the style guide's look
(`docs/sandbox/style-guide.md`), on both presets, day and night. Reproduce everything here with:

```
cargo build --release
pwsh tools/capture_neighbourhood.ps1        # 24 pictures + capture-times.txt (each run about 10 s, limit 60 s)
pwsh tools/measure_sandbox.ps1 -Map london-hackney -Size 800 -Seconds 45   # and newyork-parkslope
```

## Pictures

`<preset>-<view>-<day|night>.png`, presets `london-hackney` and `newyork-parkslope`, 1280x720, raccoon, follow camera.
`--view NAME` (new, `src/views.rs`) finds the feature nearest the spawn from the map data, so the same name works on every map.

| View | What it shows | Flags it sets |
|---|---|---|
| `gap` | an open gate / missing board in a wooden fence, with its lit lip and the warm way-in mark | `--view gap` |
| `hole` | a hole dug under a fence (true width, never widened) with the same lip and mark | `--view hole` |
| `pipe` | a climbable drainpipe up a wall | `--view pipe` |
| `roofgap` | a roof run ending at an alley gap, both take-off edges capped in `PAVEMENT` | `--view roofgap` |
| `garden` | a yard: lawn, planting, a deck, a fence run | `--view garden` |
| `street` | the road, kerb, pavement and lamps at animal height | `--view street` |

`capture-times.txt` has the wall time of each run (all under 60 s).

## Budget

`budget-run.txt` is a 45 s run of each preset at the default 800 m size (`tools/measure_sandbox.ps1`), against the Budget in
`docs/sandbox/audit.md`:

| Limit | Budget | london-hackney | newyork-parkslope |
|---|---|---|---|
| Frame time p99 | under 33 ms | 7.8 ms | 7.7 ms |
| Static draw calls | at most 400 | 343 | 351 |
| Draw calls in view | at most 200 | 131 | 143 |
| Triangles | at most 12 M | 6.9 M | 10.1 M |
| Cold load | under 10 s | 6.1 s | 6.4 s |

The restyle did not add a draw call: it is all colour and a little geometry inside the existing layers (the fence cuts,
roof caps and pipes go into the chunk `solid` mesh; the way-in glow into the one `pools` mesh).

## What changed

* **Colour comes from the swatches.** `src/paint.rs` turns a swatch into the vertex colour that reads as it after the map tint
  and the measured daylight gain; `world_mesh.rs` has no raw RGB left (`the_map_is_painted_from_swatches`). Walls take the three
  families in a 14 m checker, roofs a different family, doors and flowers are candy accents, hedges `GRASS_SHADE`, trees `CANOPY`.
* **Route features are drawn.** The map had openings, pipes and roof links but the meshes never drew them. Fences are cut at
  every opening (gap = open to the top, hole = boards above and below); an opening an animal can pass (7 cm or more each way)
  gets a `GAP_RIM` lip and a `WAY_IN` mark either side, with a warm glow at night. Drainpipes are drawn to their diameter with
  cream brackets. Flat roofs and pitched eaves carry a 20 cm `PAVEMENT` cap, so the two edges of an alley gap are the lightest
  thing in the view.
* **Windows are glass by day** (`WINDOW_GLASS`, no black frames) and amber at night (`lighting.rs` blends the lit layer).
* **Thin things are not outlined** (style guide, break 2): the post pass skips pixels on a feature under about 3 px wide.
* **The style makes every world material.** `StyleLedger` records each material the active style made (`make_material`):
  map, water, lit windows, lamp pools, sky. `sandbox::tests::every_world_material_was_created_by_the_active_style` spawns the
  sandbox, checks every world mesh against the ledger and the style, switches style and checks again.
* No realism-era material remains: the map is matte (roughness 1, reflectance 0.02), water roughness 0.3, no textures.

## Not done / limits

* Hedges have no openings (a hedge fence is only a record, the hedge props are what is drawn).
* A hole only gets a bottom lip, as the guide says; at 8-12 cm wide it is small from 3 m, which is its true size.
* At night the raccoon in shade can still be darker than the street (the style's `creature_glow` is 0.05).
* The `--view` poses were tuned on both presets only; a map with no such feature exits with an error.
