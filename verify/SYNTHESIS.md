# Synthesis of the three versions into one build list

## Inputs
Every file was read in full, line by line, and coverage was checked from the readers' tool calls, not their reports: `synthesis/proof.py`, 195,405 of 195,405 lines.
- ORIGIN: github tristan00/the-hidden-neighborhood, master 6f3803f1, plus the gpu-streaming branch b77170d.
- V13: the deleted tree at HEAD v13.
- LATE: the uncommitted 12-10..12-12 edits, recovered from the transcripts of those sessions.
- CURRENT: this tree.

The inventories are in `synthesis/inventories/out_*.md`. Every inventory row is placed in exactly one topic synthesis, `synthesis/syn_G1..G9.md`, and each topic file checks this with a script.

## Decisions (rows per topic)
| topic | rows | ADOPT | ADOPT-MODIFIED | HAVE | REJECT | OUT-OF-SCOPE |
|---|---|---|---|---|---|---|
| G1 streets, curbs, crossings | 54 | 2 | 33 | 11 | 7 | 1 |
| G2 buildings and roofs | 50 | 2 | 28 | 12 | 7 | 1 |
| G3 facades and rendering | 44 | 1 | 27 | 3 | 11 | 2 |
| G4 vegetation, ground, water | 54 | 1 | 22 | 16 | 14 | 1 |
| G5 lots and fences | 47 | 2 | 15 | 13 | 15 | 2 |
| G6 props | 36 | 0 | 21 | 6 | 8 | 1 |
| G7 sources, models, infrastructure | 43 | 1 | 18 | 16 | 4 | 4 |
| G8 evaluation and verification | 70 | 0 | 32 | 14 | 21 | 3 |
| G9 simulation and interiors | 30 | 0 | 10 | 3 | 7 | 10 |

## Order of work
1. **Verification first** (G8 §0). The street-photo check fitted every camera to the map and dropped the photos that disagreed. Until that is fixed, no visual change can be measured honestly.
2. **Then the builder items**, ranked by street-photo impact per unit of work. These are the ranked lists below.
3. **Every change is measured on holdouts and photos, and never tuned on them.** Tuning places and test places are kept apart (G8-17).

## Status (updated as items land; numbers in verify/ reports, not here)
| item | state |
|---|---|
| G2-15 / G3-08 wall and roof colour from stated tags (`core/colour.rs`, `defs/colours.toml`) | built. A stated roof colour is used before the orthophoto mean; the viewer uses a stated wall colour before the material palette. It reaches 0-7 buildings per place. |
| G8-04 night by sun elevation (`core/sun.rs`, `defs/sun.toml`) | built. Replaces the brightness proxy, which had left out 0 of Raleigh's 546 night photos. |
| G8-02 the phone's own position, no sideways search | built. There is no per-drive axis fit yet. |
| G8-03 no photo dropped for disagreeing with the map | built. The per-photo fit is now `photos --fitted` only, labelled "comparison only". |
| G8-01 camera direction and pitch from the photo alone, hfov from metadata | travel axis from the drive's positions built (v13 `_travel`). Not yet built: the road vanishing direction, pitch from the photo, and hfov from metadata. Pitch and hfov per drive are still fitted on road and building. |
| G8-05 flat-ground projection | not started. Ground labels are still projected onto the map's terrain. |
| G8-06 Panoramax as a second photo source | not started |
| G8-17 tuning places kept apart from test places | not started |
| everything else below | not started |

## Questions for the user (not decided here)
- Interiors (G9) were rejected as unobservable. Are they still wanted?
- Roof colour comes from the orthophoto mean where no source states one. Is that acceptable as "measured"?
- The yard.onnx and lots.onnx weights (D:\urban_life_wt\dens) need a host, and GitHub Releases are not allowed. Where should they go?
- Street photos as builder input (G8-62) are rejected for now. Allowing them would need a builder-only photo source kept apart from every verification photo.

# Ranked build lists, per topic (verbatim from syn_G*.md §2)

################ syn_G1.md
## 2. Ranked build list (ADOPT / ADOPT-MODIFIED, by street-photo impact per unit of work)

1. **G1-16 Street surfaces from sources** (H, small). First steps: add a `surface_map` table and `carriage_mode`/`sidewalk_mode` measured values to street_surface.toml; in street_surface.rs, group the carriageway by edge (the strips street_zone already builds) and pick tag, then cover majority (reuse `c.shares` as the verge vote does), then mode; add `sidewalk:surface` to the osm.json road rule; give road_area its ow
2. **G1-18 Lowered curbs at crossings** (M, small). Add `kerb` and `tactile_paving` to the osm.json crossing rules. In marking.rs, push `w.cuts` for crossings with kerb lowered/flush (the concept order needs crossings before street_surface: split the crossing placement into its own early step or move the curb pass after marking). Also read barrier=kerb kerb=* nodes.
3. **G1-19 Raised sidewalks + measured curb height** (M, small). In viewer mesh.rs, lift the kerbside/outer surface caps by the curb height where a non-lowered curb bounds them. Make `curb_height` a measured def value (`kerb:height`). Replace the background fallback at mesh.rs:211 with an error.
4. **G1-15 Public footpaths drawn** (M-H, medium). New concept `path` after walk. Return the unabsorbed and outside-band runs from street.rs's absorb loop (it already knows `used_walk`). Strip width from the tag, else a measured class median. Steps and handrails from tags. Count the drawn length in the ledger.
5. **G1-44 Driveway surface observed** (M, small). In drive.rs:159, replace the house test with tag, then cover majority, then measured mode. Drop `house_surface`/`other_surface` from drive.toml.
6. **G1-29 Crosswalks detected in the orthophoto** (M-H, medium). Reuse marking.rs's cross-carriageway luma sampling. At junction arms and untagged crossing nodes, look for a stripe period within marking.toml ranges. Draw seen crosswalks with the measured paint class (also fixes G1-28's hardcoded white).
7. **G1-07 Mapped curb and carriageway geometry** (H where present, medium-large). Start with OSM: area:highway edges and barrier=kerb lines as observed hw in street_profile (D30 parallel-segment median). Then add the catalogue manifests sources/curbs_arcgis.json and sidewalks_arcgis.json with terms "curb", "edge of pavement", "sidewalk".
8. **G1-21 Bridge deck heights** (M overall, medium). bridge.rs: per-station lidar non-vegetation median over the deck polygon, stored on the deck. The viewer draws the deck at that height with sides and parapets (def). Use the OSM `layer` order when there is no lidar, logged inferred. Unify `rail_half_width`.
9. **G1-11 Parcel ROW and street-tree rows as evidence** (M, medium). In street_zone, read parcel claims and limit guessed outer offsets to the parcel front line. Use median trunk offsets for guessed verges (min_samples in the def).
10. **G1-41 Shopfront paving to the wall** (M, small-medium). On commercial frontages, fill the sidewalk-to-wall gap when its visible cells are paved or hidden. Check Campbell (N73) in a held-out way (sidewalk holdout), not by photo-tuning.
11. **G1-45 Driveway rectification** (M, small). Min-rect fit in drive.rs above a fill threshold in drive.toml.
12. **G1-03 Width components from tags** (M, small). Add cycle-lane and parking-lane depths (measured/def) to the lanes-based hw in street.rs:243-261.
13. **G1-27 Marking continuation under crowns** (M, medium). In marking.rs, continue a detected line along the same named street through hidden stations, logged inferred; honour `lane_markings=no`.
14. **G1-25 Backdrop roads** (M, small-medium). Keep road claims beyond the square and draw them on the backdrop to `outside_reach`.
15. **G1-49 Lidar porches** (M, medium). New concept `porch` after door, porting O:porches.rs with thresholds in porch.toml. Viewer porch geometry per V:solids.rs:366-408.
16. **G1-06 Sidewalk-capable imagery model** (H, large). Find or fetch the origin ground-net weights by manifest; else train on catalogue sidewalk layers. Wire its `sidewalk` class into street_profile `walk_class`.
17. **G1-08 Width / sidewalk-side holdout** (enabler, small). Add to verify.toml so G1-03, G1-07 and G1-11 can be measured without photo-tuning.
18. **G1-20 Turning-circle radius from `diameter` / imagery** (L-M, small).
19. **G1-14 Sidewalk tags propagated along named streets** (L, small).
20. **G1-33 Crossing islands and tactile pads** (L-M, small-medium).
21. **G1-34 Traffic calming** (L-M, small-medium).
22. **G1-30 Stop / give-way lines from the orthophoto** (L-M, medium).
23. **G1-36 Signal mast-arm geometry from lidar arms** (L-M, small).
24. **G1-24 Overture transportation manifest with `between`** (L-M, medium).
25. Low: G1-50 stoops, G1-35 mini roundabouts, G1-31 arrows from `turn:lanes`, G1-37 inlet shapes, G1-38 smoothness tint, G1-39 pitch lines, G1-40 tree grates, G1-22 tunnel portals, G1-23 tram rails, G1-52 assessor garages, G1-51 yard objects.

Fixes to HAVE rows found while checking (small, rule-driven): remove `MMT` (street.rs:258); move the literals `"roundabout"`, 0.5, OSM values and the default-class fallback to street.toml (G1-01); move street_profile's `min_step/2` and majority rule to its def (G1-05); log the no-cover verge default (G1-17); kind by offset rather than "yellow = centre" (G1-26); cycle lane width from the tag (G1-32); log the walks ski

################ syn_G2.md
## 2. Ranked build list (impact on matching the street photos, per unit of work)

1. **G2-37 Open structures (canopy, carport, porch) as roof on posts.** Impact M, work S. First steps: add class `open` to building.toml for `roof|carport|porch`; in mesh.rs `building()`, branch on that class to draw corner posts (spacing and radius in viewer.toml `[building.open]`) and a roof slab at the eave with no walls; check a fuel-station canopy in a Columbus or Campbell build.
2. **G2-15 Wall colour from `building:colour`.** Impact M, work XS. Carry the `colour` attr from the claim into `Building` (building.rs `make`), and in mesh.rs:366 use it before the material palette.
3. **G2-14 Roof colour: stop copying ortho pixels.** Impact M, fixes a rule break, work S. In roof.rs, replace the ortho-mean block (112-142) with: stated `roof_colour`, else a `measure = "median"` per material from tagged roofs, else a per-material def palette with its source. Remove `colour_image`/`colour_inset` from roof.toml.
4. **G2-08 Wing roofs for L, T and U footprints.** Impact H, work M. Port LATE-3 `wings.rs` (rebuild it from the L3-26 edit log) into a `roof_wings` concept writing `roof_faces`; constants into `defs/concepts/roof_wings.toml`; add the shared face mesher to mesh.rs; port the unit test `an_l_shaped_house_keeps_level_eaves`.
5. **G2-12 Ridge orientation.** Impact M, work XS for the tag and M for imagery. First read `roof_orientation` (across = short axis) and compass strings in roof.rs:87-93. Later, the imagery ridge concept with a held-out check against lidar directions.
6. **G2-09 Roof forms (skillion, half-hip, mansard, gambrel, pyramid).** Impact M, work S-M. Port the face builders from V:crates/sim/src/map/surface.rs:129-296 into the face mesher; break ratio from G2-07 when measured, else a sourced def value marked inferred.
7. **G2-07 Lidar roof planes into faces.** Impact H, work L. Port V:crates/area_describer/src/lidar/roofs.rs `fit_roof` and lod2.rs `classify_roof_faces` into a `roof_planes` concept on the current height raster; thresholds into `roof_planes.toml`; fall back to roof_lidar with a ledger count; add a `verify` row on OSM roof shapes.
8. **G2-16 Building parts.** Impact M, work M. New `building_part` concept consuming the already fetched `building_part` claims (osm.json:290-302); per-part base/top/roof; viewer draws parts. Then the lidar height-zone split with a def.
9. **G2-41 Measured parapets.** Impact M, work S once G2-07 exists. Edge-ring rise over the flat roof interior goes into `parapet`; the viewer draws a parapet only there.
10. **G2-05 Assessor attributes.** Impact H where a county publishes CAMA, work M. Catalogue search for assessor tables beside parcels; join to the main building as attrs-only claims; wall material outranks the class mode.
11. **G2-03 FEMA USA Structures + NSI sources.** Impact M, work M. Two manifests; occupancy table as data; NSI values tagged as model estimates at low priority.
12. **G2-36 Shopfront names.** Impact M, work M. Glyph atlas at viewer start-up; draw `business[0].name` on the sign box; colour only from a sourced brand colour.
13. **G2-27 Attached rows.** Impact M, work S. `attached` concept (shared-wall union-find, def values); feeds G2-08 hips and G2-21.
14. **G2-21 Group height fill.** Impact M where lidar is missing, work S. Median of measured heights in the attached group, then the block face, then a def radius; marked inferred.
15. **G2-24 Role classifier with carports.** Impact M, work L. tools/ trainer without region or place features; leave-one-place-out against the current rules; model manifest; used for untyped footprints.
16. **G2-28 Seen-building rectification and lidar roof evidence.** Impact M, work M. Oriented-rectangle fit with def gates in building_seen; classified lidar building points as a second roof signal.
17. **G2-02 Overture buildings source.** Impact M, work M. Manifest emitting `building`/`building_part` claims with source fields; ML values at low priority.
18. **G2-13 Roof material from an imagery model.** Impact M, work L. Material classes as claims from the seg_ortho step; no country rules.
19. **G2-48 Imagery-model attributes.** Impact M (conditional), work L. Claims below tags; each attribute gated by a held-out check.
20. **G2-11 Roof-shape model.** Impact M without lidar, work L. Trainer on LoD2/register truth including US, without country features; replaces `max_pitched_width` if it wins.
21. **G2-06 LoD2 provider manifests.** Impact H where available (none in the current four places), work L. Manifests with coverage indexes; faces through the shared mesher; failed fetch fails the build.
22. **G2-17 Courtyard pitched roofs.** Impact L, work S. Distance-to-outline roof height at the measured pitch.
23. **G2-33 Big-store entrance toward the car park.** Impact L, work S.
24. **G2-47 Extra OSM building facts.** Impact L, work XS. Rules for bungalow and greenhouse; map underground levels and flats.
25. **G2-40 Roof slab thickness.** Impact L, work XS.
26. **G2-43 Measured rooftop objects (HVAC, chimneys, solar).** Impact L, work M after G2-07.
27. **G2-35 Overture stacked-place filter.** Impact L, work XS.
28. **G2-29 Roof lean before building_check.** Impact L (guards against wrong drops), work M.
29. **G2-39 Mapped fire escapes, steps and loading docks.** Impact L, work S.
30. **G2-04 European registers.** Impact H where they apply (none in the current places), work L. One manifest per register; code lists as data.

################ syn_G3.md
## 2. Ranked build list (impact on matching the street photos per unit of work)

Order reasoning: in out/streetview/Columbus.png the building shapes already sit roughly right (building pixel
agreement 0.759 / 0.463, PLAN.md:87). What makes the render look unlike the photos is, in this order: wrong or uniform
wall material and colour (210/210 walls inferred in Columbus), no storefront glazing or signs on the commercial strip,
windows that read as dots, flat untextured colour, then flat lighting.

1. **G3-01 + G3-03 Wall material from records, then a place-measured fill** (H, moderate work).
   First steps: add exterior-wall/roof/storeys/style/garage field aliases to sources/parcels_arcgis.json; write
   defs/concepts/assessor.toml mapping assessor codes to wall/roof classes (port origin `layers::siding/covering`);
   attach to the parcel's main building in concepts/building.rs; change building.toml:64-69 fixed materials to
   `measure = "mode"` per class; export `year` and recorded `wall_material`; add an assessor-wall holdout to
   defs/verify.toml and report found share against the majority-class rate (LOST_WORK 3.3 shows why that baseline matters).
2. **G3-08 Wall colour** (H, small). Export `building:colour` as `wall_colour` via D12's parser (named colours to a
   def); give each viewer.toml wall colour a cited source; drop hash variety.
3. **G3-11 + G3-10 (year/era part) Facade concept in mapmaker** (H, moderate). Create concepts/facade.rs +
   defs/concepts/facade.toml; move mesh.rs:520-598's run/bay logic there; add street-face vs side/rear spacing,
   party walls, gable windows (port C42's rules and its gable test); write `openings` and ledger "windows (inferred)";
   viewer draws only map.json openings.
4. **G3-12 Window drawing** (H, moderate). Port `wall_spans` (geom.rs:976-991) into mesh.rs `walls`; port reveal,
   frame, pane bars and sill from buildings.rs:17-272; add a glass material id and port `interior_map`
   (surface.wesl:164-240) to WGSL with one def interior colour.
5. **G3-14 Shopfronts from mapped businesses** (H on commercial streets, moderate). concepts/shopfront.rs: one unit per
   business on the shop wall (door concept already finds it), glazing/fascia sizes in a def; viewer ports
   `recessed_shop` part (c) geometry without contents; delete the invented windows at mesh.rs:451-462.
6. **G3-15 Lettered signs in brand colours** (H, moderate). Port signs.rs atlas to a wgpu texture; font by manifest;
   add a `brand_colour` source (port brand_colour.rs:1-123) keyed by `brand:wikidata` / Overture brand; no brand ->
   neutral def colour, counted.
7. **G3-24 Foundation band and flat-roof parapets** (M, small-moderate). Viewer: band from lowest terrain to
   base+plinth; roof concept: parapet rise measured from lidar on flat roofs, coping drawn.
8. **G3-13 Procedural textures** (H, larger). Copy tex/ (canvas, noise, layers, mod) into crates/viewer/src/tex;
   bake to RGBA8 `D2Array` textures; extend the vertex with material id + surface coordinates; port `surface()`
   sampling; layer sizes to defs/textures.toml with cited standards.
9. **G3-29 + G3-30 Sun from place/time, physical sky, AgX** (M, moderate). Port gamify/sun.rs; lat/lon into map
   meta; Rgba16Float target + tonemap pass; Preetham/Hosek sky for dome and ambient; fixed physical exposure.
10. **G3-28 Baked sky-visibility AO** (M, moderate). Hemisphere rays against the map mesh at load; vertex attribute.
11. **G3-17 + G3-18 Door and garage-door meshes** (M, small). Port the panelled and sectional door builders,
    recessed via wall_spans; sizes cited in door.toml.
12. **G3-09 Canopy-masked roof colour** (M, small). In roof.rs skip vegetation pixels (canopy raster / seg_ortho).
13. **G3-32 Sourced ground albedos** (M, small). Replace render.toml values with cited measured albedos.
14. **G3-06 Aerial + lidar building attribute classifier** (H if it beats majority; large). Retrain house.py on
    assessor labels from many counties, county holdout, per-head report.
15. **G3-19 Porches, bays, dormers from data** (M, moderate). Porch polygons from county layers/OSM parts; dormers
    from lidar planes; port the builders.
16. **G3-10 rest (archetypes, panes, frames by class x era)** (M, small once 3 exists).
17. **G3-37 Lamp forms by tag, measured height** (L, small); inferred lamps along `lit=yes` only with holdout check.
18. **G3-34 Cascaded shadows** (L, small-moderate).
19. **G3-26 Curtain wall where glass is recorded** (L, small).
20. **G3-07 Surface-material prior without `is_us`** (M for ground, moderate; ground topic owns it).
21. **G3-20 Balconies from mapped parts** (L, small).
22. **G3-27 Parking decks from tags** (L, small).
23. **G3-05 Wikidata building facts** (L, small).
24. **G3-04 France building DBs** (L for current places, moderate).
25. **G3-38 LOD/chunking** (L, performance only; do when triangle counts require it).

################ syn_G4.md
## 2. Ranked build list (ADOPT / ADOPT-MODIFIED, by street-photo impact per unit of work)

1. **V13 tree geometry from measured size** (H, medium). First steps: in crates/viewer/src/mesh.rs replace the ellipsoid/cone with a port of v13 flora/tree.rs `crown()` (beta-profile envelope with lumps) and the trunk running to `crown_base` (not to the crown middle), plus `fir()`, `cypress()` and `palm()` habits as solid flat-shaded meshes; habit values into a new `defs/flora.toml` carrying assets/data/flora.json va
2. **V14 species to form** (H, small after 1). Carry genus/species from tree claims into map JSON; lookup species words -> genus -> observed leaf_type generic; no seed picks or regional lists; ledger count of told vs generic forms.
3. **W02 coastline to sea** (H in coastal places, small). Fetch `natural=coastline` as kind `coastline`; stitch and close along the square in mapped_area.rs; rule surface water drawn first; offline test with a synthetic coast.
4. **G05 ground under canopy** (M, small-medium). Use the unused OSM `wood` facts plus canopy and lots for a `forest_floor` surface off lots (minimum body size measured or sourced in the def); classify under-crown cells from the leaf-off orthophoto (`leafoff_image`) when tree.rs's season test says leaf-off; otherwise keep `hidden_surface` inferred. Check on Campbell (N73) only as verification.
5. **G13 DEM where no lidar** (M, small). `sources/dem_3dep.json` (bare-earth seamless DEM); terrain.toml becomes an ordered `from` list like canopy.toml; a failed tile fails the build; ledger names the source and resolution.
6. **G02 FLAIR-HUB land cover, gated by G10** (M, medium). Manifest `sources/seg_flair.json` run on the orthophoto like seg_ortho; a categorical layer in aerial_cover.toml. Build the G10 land-cover holdout first (defs/verify.toml, C-CAP / city impervious layers by manifest, per-class IoU, never input in that run), and keep FLAIR only where it improves that holdout and the photo sidewalk/vegetation agreement on places
7. **V04 imagery tree-cover mask (TCD)** (M, medium). Model manifest, run on the orthophoto; a canopy.toml `[[from]]` mask entry with its cut learnt per place (balanced error against lidar veg/roof cells when present, else Otsu, logged); heights only from a CHM or a tag, never allometry; enable after the tree-inventory holdout improves.
8. **V22 grass blades** (M, medium). crates/viewer/src/grass.rs: instanced blades on grass/lawn/vegetation surfaces from the map, density and length per surface in defs/viewer.toml; terrain from the map grid; no per-lot randomisation, no flowers.
9. **G21 horizon and beyond-edge backdrop** (M, medium). Concept `backdrop` after terrain: DEM horizon profile first (missing data = error), then canopy and footprints in a ring outside the square at reduced detail; viewer far geometry.
10. **G16 retaining walls from lidar steps** (M, medium-large). barrier.rs lidar path using DTM steps with near-vertical points; def step/run with source; viewer terrain sampling splits at walls; city wall layers as holdout where found.
11. **V15 render date and climate** (M, medium; needed by 1 and 8 for leaf state). Date as an explicit setting (default: imagery or street-photo capture date from metadata); `concepts/climate.rs` from a NASA POWER manifest; per-tree leaf state from leaf_type/leaf_cycle; missing climate = error; no Koppen bonuses.
12. **V08 tree pits** (L, small). Concept `tree_pit` after `tree`: square pit for trees on walk/paving, aligned to the nearest carriageway, size measured from inventory fields when present, marked inferred; never moves or drops a tree.
13. **W04 flat water at measured level** (L, small). Per-polygon level from lidar water returns or the shoreline DTM median (ledger param); viewer draws those surfaces rigid.
14. **G07 sport and beach surfaces** (L, small). mapped_area.toml rules for clay/acrylic/tartan/sand and natural=beach|sand; colours in render/viewer defs.
15. **V06 tree rows** (L, small). Tag crowns along `tree_row` lines; where the canopy cannot see small trees, infill at the measured median mapped-tree spacing, marked inferred.
16. **W09 observed inlet and culvert-end geometry** (L, small). Curb-inlet shape for `storm_inlet`; `culvert_end` props at culverted waterway end points; dimensions in viewer.toml.
17. **G08 authoritative layers as manifests** (L, small each). NHD first (US-wide, culvert flowlines, ponds), then BGT/AV/OS OpenMap; field mapping in manifests, no country code.
18. **W03 stream banks from lidar** (L, medium). `bank_from = "terrain"` option on `[[line]]` rules; cross-sections measure width; the mapped line is not moved.
19. **V23 garden beds** (L, medium; needs a bare-soil class, e.g. from 6). Concept `garden_bed` after `lot`, thresholds learnt per place; orthophoto spot check before enabling.
20. **G19 surface wear from stated sources** (L, small-medium). Carry OSM `smoothness` (and traffic counts when a source exists) to surfaces; unknown = no wear.
21. **G14 regional elevation manifests** (L for current places, small each). Band names matched to lidar_3dep.json.
22. **V02 EA VOM canopy manifest** (L for current places, small).

################ syn_G5.md
## 2. Ranked build list (ADOPT / ADOPT-MODIFIED; impact on matching street photos per unit of work)

1. **G5-41 Fence form, colour and base on `Barrier`** (small, unlocks G5-42).
   - Add `form`, `colour` and `base` to `core/map.rs::Barrier`.
   - Map OSM `fence_type`, `material`, `colour` and `wall` to forms in `def/barrier.toml [form]`.
   - Fill them in `mm/barrier.rs:399-450`.
   - Unknown stays None. Count forms per place in the ledger.
2. **G5-42 Barrier rendering by form/material** (impact H, viewer only).
   - Port the V13 `crates/client/src/fences.rs` builders (timber boards/pickets, chain-link sheet, palisade, masonry + coping + piers, plinth, hedge volume, guard rail, jersey) into `crates/viewer/src/mesh.rs`, replacing the flat bar at :272-300.
   - Put every dimension in `defs/viewer.toml [barrier.form.*]`. Colours come from the tag, else one palette tone per material in `defs/render.toml`. No seeded tones.
   - Draw chain-link and railings see-through.
   - Check with `mapview --shot` at Oakley and Columbus fence sites, then `mapmaker photos` (fence class, both directions, reported separately).
3. **G5-31 No fixed default heights/materials** (small).
   - In `mm/barrier.rs`, sample the nDSM `height` band along each barrier that lacks a tagged height. Then fall back to the place median, then to the def default, ledgered with its count.
   - Material: tag, then place mode, else "unknown". Remove the fixed `wall.material = "brick"`.
   - Fix the silent fallbacks listed in G5-30, G5-32 and G5-34.
4. **G5-37 Barrier fusion with attribute transfer** (small-moderate).
   - Add a final step in `mm/barrier.rs` that ranks lines per `defs/fusion.toml`.
   - Port the V13 `reconcile.rs:241-321` `uncovered` test with its tolerances in the def.
   - Covered lines donate height, material, form and colour. Never move a line.
   - Ledger each transfer.
5. **G5-33 Hedges from narrow aerial shrub strips** (small).
   - Add `[hedge.strip]` to `def/barrier.toml` (max width, elongation, fill, each with its source).
   - Take components from the seg_ortho vegetation-low class and from `mm/shrub.rs` polygons. The centreline becomes the hedge, height comes from the nDSM.
   - Skip strips already covered (G5-37). Score against the Raleigh/Oakley city fence holdout.
6. **G5-38 Retaining walls from DTM steps (+ G5-44 rendering)** (moderate).
   - New `mm/retaining_wall.rs` + def after `terrain`.
   - Grid the lidar ground returns at 0.5-1 m where density is >= the def minimum, otherwise log a gap.
   - Port the ORIG `features.rs:643-768` step test with all limits in the def.
   - Record the high and low sides, then ship the G5-44 viewer wall with it.
   - Score against OSM `barrier=retaining_wall` at Oakley.
7. **G5-35 Point-level lidar fence/hedge detector** (moderate-high).
   - Port the ORIG `features.rs:175-641` Hough/judge pipeline on Entwine points, thresholds in `[lidar_points]`.
   - Add hedge-vs-fence classification by multi-return share and profile width (`fences.py classify_line`) for every lidar run, the CUR detectors included.
   - Add the eave-edge rejection as a measured def rule.
   - Adopt it, CUR's detectors, or their union by the city-fence holdout at places not used during development. Record recall and precision per place.
8. **G5-36 Aerial yard-model fence lines** (moderate-high).
   - Add model manifest `sources/yard_model.json` (V13 `models/yard.onnx`; hard error if missing).
   - Port the V13 `yard.rs:93-226` thinning and tracing without `tied()` extension. Thresholds go in the def, height comes from the nDSM.
   - First test at Raleigh with lidar withheld against the city fence layer, because the model was trained US-only.
9. **G5-05 Parcel source registry** (moderate; impact H outside the US).
   - Generate `sources/parcels_<id>.json` from V13 `models/parcels.json` (69 providers) and the ORIG `tools/lots/fetch.py` WFS list plus HMLR, each with a field map and residential DSL. Coverage = the service extent.
   - Parcels with no use field become "unknown". Add a `surveyed` flag.
   - Storeys, year and units become building claims.
   - Test on one NL and one CH address.
10. **G5-06 Learned lot partition** (high).
    - Model manifest for V13 `lots.onnx`.
    - Concept `mm/lot_model.rs` builds the 20 planes, as V13 `lot_net.rs` does, then runs the ORIG `partition.rs` watershed and shared-arc outlines, all constants in the def.
    - Replaces derived lots and splits multi-house residential parcels.
    - First run `verify` with parcels withheld at the four core places (PQ, BF1, homes IoU >= 0.75).
11. **G5-21 Yard objects from sources** (moderate).
    - Concept `mm/yard_object.rs`: OSM tags via the truth.py vocabulary, register layers, yard-model pool/carport classes with lidar height.
    - Viewer forms per kind, dims in `defs/viewer.toml`. No seeded furniture or vehicles.
12. **G5-20 Parking bay paint** (moderate).
    - Extend `mm/marking.rs` to read paint inside mapped parking polygons. Add OSM `parking_space` polygons as bays.
    - No wheel stops or accessible pads without tags.
13. **G5-44 Retaining wall rendering**: built with item 6.
14. **G5-43 Gate leaves** (small): drawn shut in the host barrier's form, dims in `defs/viewer.toml`.
15. **G5-09 Lot topology QA** (small): coherence rules for lot overlap, houses in no lot, and invalid rings.
16. **G5-40 Barrier registers** (moderate; matters only where they exist, so L for current US places): manifests with a kind/material table and a medial axis for polygon walls.
################ syn_G6.md
## 2. Ranked build list (impact on matching the street photos per unit of work)

1. **G6-24 Prop attributes** (enabler, small). Add `attrs` (or typed optional fields: code, name, colour, model, arm, shelter, transformer, cables) to `core::map::Prop`. Add a per-rule `keep = [...]` list in prop.toml. Copy them in prop.rs:288. The viewer's map.rs reads them. Everything below needs this.
2. **G6-07 Utility poles and wires drawn properly** (M impact, small; viewer only). Add a `utility_pole` shape in mesh.rs (crossarm, insulators) with dimensions in viewer.toml. Draw a transformer only when the `transformer` tag is present. Draw `cables` conductors with catenary sag (`sag_ratio`). Poles and wires are the most frequent thin objects in the US street photos (PLAN: pole photo precision 0.36, recall 0.16).
3. **G6-08 Arms from observation** (M, small). In prop.rs:320-336, store the shaft→top distance as `arm` when a lidar top over the road is moved to the kerb. Map `lamp_mount`/`support` tags to arm or post-top. The viewer draws the arm from the prop and none when none is known. Remove the fixed `arm = 1.8` (viewer.toml:144) as the default.
4. **G6-09 Signals and stop signs placed from the mapped node's semantics** (M, medium). Add a `[junction]` table to prop.toml. Expand a junction `traffic_signals` node to one head per approach (inferred, counted). Place stop/give_way on the approach named by `direction`, on the kerb side measured from this place's own mapped signs (`measure = "share"`). Add heads at `crossing:signals` crossings. Add a test in the sy
5. **G6-22 Sign faces from the sign's code, and sign text** (M, medium). Keep the raw code in prop.rs. Add a new `defs/signs.toml` (code prefix → shape, colours, size, cited to the MUTCD and Vienna tables). Take street-name text from the nearest matching road name and speed text from the sign's own `maxspeed`, else the road's (inferred). Add a bitmap-font text rasteriser in the viewer. Remove the flat per-kind colo
6. **G6-26 More catalogue sources** (M, small to medium). Add `benches_arcgis`, `bus_stops_arcgis`, `signals_arcgis`, `manholes_arcgis` manifests on the existing `arcgis_discover` adapter. Give signs_arcgis `text` and `maxspeed` fields. Add a verify holdout for each new source in defs/verify.toml.
7. **G6-04 Point-cloud pole detector** (M, medium). Add `poles.points` thresholds to prop.toml. Read Entwine points for the square. Use the cluster and extent tests from origin features.rs:770-869. Merge with the raster detections. Select on source-labelled poles in places that are not reported. This targets the open weak spot "poles and lights with no mapped source are mostly missed".
8. **G6-20 Fixture model library** (M, large; do it per kind). Start with the kinds the four places map most: lamps, hydrants (colour tag), benches, trash cans, bus stops, cabinets, bollards. Port the v13 builders into a viewer `fixtures` module with dimensions in viewer.toml (cited). Drop every seeded or invented content item listed in G6-20. Give advertising column, board and poster_box their own prop rules.
9. **G6-21 Bus stop shelters from tags** (M, small after 1 and 8). Draw a shelter when `shelter=yes` or an `amenity=shelter` node is within `merge`, and a name plate from `name`.
10. **G6-32 Garage door panels** (M on suburban streets, small). Draw `[building.garage_door]` panel rows and recess in the viewer at CUR's inferred garage doors (door.rs:93-112).
11. **G6-06 Service drops seen in the lidar** (M, medium). Add a pole→eave mode to `lidar_wires` with a `[drops]` table. Keep only drops that are seen.
12. **G6-25 OSM tag coverage** (L, small). Add osm.json rules for playground equipment, memorials, artwork, info boards, toilets, fitness stations, water taps, defibrillators and turning circles, with `name`/`inscription`. Add the underground/pipe hydrant rule before fire_hydrant in prop.toml.
13. **G6-23 Facing per kind** (L, small). Add `face = toward|along` and `face_on = walk` per rule in prop.toml.
14. **G6-27 Per-kind merge reach** (L, small). Make `merge` per rule, measured from the cross-source nearest-neighbour distribution. Signs merge only on equal code, and missing attributes are filled from the other claim.
15. **G6-16 Playground equipment** (L, medium). Add `playground=*` claims and port the meshes with cited dimensions. An unknown type is a ledger "unmodelled type", not a climber.
16. **G6-28 Street fixtures from imagery** (M, large). Run an orthophoto detector for manholes, inlets and kerb ramps from a manifest. Use street-level detection only from a keyless source disjoint from the verification photos, and log a gap until one exists.
17. **G6-18 Pitch equipment from `sport`** (L, small). Put goals and hoops at the short-axis ends with sizes from the sport's rules, inferred. No fences.
18. **G6-34 Tram contact wire** (L, small; places with trams). Use `electrified=contact_line` rails and `railway=catenary_mast` nodes.
19. **G6-33 Greenhouse glass** (L, small). Glass material and frame bars for buildings typed greenhouse.
20. **G6-29 / G6-30 / G6-31 Yard objects** (L at street level, large). Build the `yard_object` concept from OSM pools, hot tubs and porches, then an OWLv2 + RemoteCLIP detector manifest with thresholds derived on register labels, then the yard meshes. No car class.

Improvements to rows marked HAVE (not old-version ports; listed so they are not lost):
- G6-01: fixed per-kind heights → `measure = "median"`; yaw fallback 0.0 → logged gap.
- G6-02: the `underground|underwater` literal goes into the def.
- G6-03: re-derive the pole thresholds away from the Clintonville photos (audit item 5).
- G6-05: per-place `share`; the cross window goes into the def.

################ syn_G7.md
## 2. Ranked build list (impact on matching street photos per unit of work)

1. **G7-26 Assessor wall/roof/garage attributes** (H, small-medium). Wall material is seen on every house front, and current uses defaults. First steps: (a) in a current place's parcel layer (East Sacramento, Oakley) list the fields arcgis.rs already reads and look for EXT_WALL/ROOF/GARAGE-type fields; (b) add `wall_material`/`roof_material`/`garage` attrs with candidate names and a value map to our vocabulary in par
2. **G7-20 Lidar registration** (M, small). One registration pair fixes metre offsets in every lidar fence, roof and crown. First steps: add `mask` and `edge` expressions to register.rs; add pair lidar_3dep `height>2` -> ortho `edge` in registration.toml; read the logged shift and gain for the 7 places; keep only if the fence/tree holdouts do not fall.
3. **G7-13 Overture buildings** (M, small). Manifest only, on the existing pmtiles adapter. First steps: write sources/overture_buildings.json (theme buildings, z14, rules for height/num_floors/roof_shape/roof_material/facade_material, drop is_underground); set priority between county (60) and MS (30); run the footprints and storeys holdouts.
4. **G7-34 FLAIR-RGB as a second land-cover model** (M, medium). Targets PLAN's open weak spot (Potsdam model on coarse imagery). First steps: runner variant of tools/segformer.py for the FLAIR-HUB UperNet checkpoint (normalisation values in LOST_WORK 4.1); sources/seg_flair.json; map its classes in aerial_cover.toml; compare against Potsdam on Raleigh/Oakley with footprint and sidewalk holdouts only.
5. **G7-32 YardNet / ground net** (H, large). Driveways, patios, pools, decks, walks and fence/hedge/wall marks from imagery. First steps: copy yard.onnx and lots.onnx from D:\urban_life_wt\dens and check them with a runner (input planes per yard.rs/planes.rs); decide with the user where weights are hosted (no GitHub Releases); extend model.rs to take several rasters plus fact masks; register inputs instead of PHOTO_
6. **G7-18 Orthophoto WMS/WMTS, CIR as NIR, flight date** (H outside US, medium). First steps: fix tiles.rs defects (404 cached forever, `.ok()` decode, hit flag); add a `wms` probe kind using GetCapabilities extent/CRS and the existing detail_gain test; CIR companion search giving a `nir` band; flight-date fields in ortho.json.
7. **G7-04 Lidar from several datasets + acquisition date** (M, medium). First steps: in ept.rs accept datasets that intersect the square; compute covered share per dataset from the hierarchy; per-cell densest mosaic; GPS-time percentiles written by ept_raster.py into the ledger.
8. **G7-15 AllThePlaces + Wikidata brand colours** (M on commercial streets, medium). First steps: sources/atp_places.json on the pmtiles adapter (run id from runs/latest.json); point_match fusion with Overture/OSM places; a small Wikidata adapter for P465 colour by brand:wikidata; carry colour on the shop building.
9. **G7-27 LoD2 and European building registers** (H outside US, large). First steps: `citygml_tiles` adapter for NRW/Bavaria tile templates; 3D BAG via OGC API (with G7-02); roof concept prefers LoD2 shapes.
10. **G7-05 National lidar programmes** (H outside US, large; needs G7-06). First steps: `laz_tiles` adapter with a STAC index (swissSURFACE3D) first, then WFS (IGN LiDAR HD) and catalogue (EA); reuse ept_raster.py.
11. **G7-39 Map model: yard objects, retaining walls, parts** (M, medium; pays off with G7-32/G7-27). First steps: add the fields to map.rs and the viewer; fill yard objects from OSM pools/sheds first; ledger map hash.
12. **G7-35 More verification photos (Panoramax, Commons)** (L on the map, medium; widens what can be checked). First steps: photo-service list in defs/photos.toml; Panoramax search adapter; EXIF heading or pose fit only; equirectangular crop.
13. **G7-02 Socrata / OGC API / WFS discovery** (M, medium-large). First steps: split arcgis.rs ranking into sources/discover.rs; Socrata Discovery API adapter for fences/trees/curbs.
14. **G7-07 National DSM/DTM and global DEM for terrain** (M in hilly places without lidar, medium). First steps: `raster_wcs` adapter with v13 GeoTIFF decode; Copernicus GLO-30 for terrain only.
15. **G7-28 GBDT priors** (M, large). First steps: port the JSON tree evaluator; train a wall/levels model on geography-free features from places disjoint from verification; "predicted" tier in est.rs.
16. **G7-33 Lot-partition net** (M outside parcel coverage, large). First steps: run lots.onnx through a runner; lot concept uses it only without parcel claims.
17. **G7-45 Underground hydrants** (L, trivial). First step: hydrant_type exclusion list in prop.toml.
18. **G7-09 Second geocoder on house-number miss** (L, small). First step: limit > 1 and house-number comparison in geocode.rs; second geocoder entry in defs/geocoder.toml.
19. **G7-36 HTTP politeness, Retry-After, soft-error bodies, TTLs** (L, small). First step: port v13's soft-error check and its unit test into core/net.rs.
20. **G7-08 COG predictors 2/3 and no-data as unknown** (L, small). First step: canopy no-data stays unknown instead of 0.
21. **G7-06 ZIP readers** (L, enabler for G7-05). First step: port zip.rs with the CRC test, without the partial-success path.
22. **G7-46 Origin catalogue as manifest backlog** (M overall, ongoing). First step: list keyless [live] endpoints not yet covered (C-CAP 1 m, NHD) as manifest candidates.

Defects in CURRENT found in these rows (no decision needed, all silent fallbacks or panics): arcgis.rs:243 `{"count":0}`, :272 coords 0.0; geojsonl.rs:78,97; osm.rs:99 string match, :118-121/250/258 unwrap_or(0), :211-215 dropped inner rings; strip_tiff.rs:228-233 no-data -> 0 canopy, :116/137 unwraps; tiles.rs:83 404 cached forever, :113 `.ok()`, :319/357 hit flag; model.rs:64 cache key without script; ept_raster.py

################ syn_G8.md
################ syn_G9.md
## 2. Ranked build list (street-photo impact per unit of work)
1. **G9-01 Door steps** (M, small). First steps: (a) in `door.rs`, compute rise = b.base + class plinth − terrain.at(door + dir·tread); (b) add `riser`, `tread`, `min_rise`, `side_margin` to defs/concepts/door.toml, each with its source; (c) read OSM `step_count` on entrances and `highway=steps` touching a door as observed steps; (d) add `steps: u32` to `Door` and draw stacked boxes in viewer `mesh.rs` next to the
2. **G9-10 Observed porches** (H, moderate). (a) Add OSM `building:part=porch`/`building=porch` claims to the OSM manifest; (b) new concept `porch` after `door` in pipeline.toml: porch polygons that touch a house's door wall, floor at the plinth, roof height from lidar DSM; (c) in `roof_lidar.rs`, segment a low roof band (band in def) attached to a footprint on its door side as a lidar porch; (d) viewer: floor slab, 
3. **G9-17 Sun from date and place** (M, small). (a) Viewer `sun.rs` with the NOAA azimuth/elevation formulas (port v13 gamify/sun.rs without the DST day windows); (b) `viewer.toml` `sun.when` in UTC replaces `sun.direction`; (c) `--when` flag; (d) ask the user whether `photos` may set it from each photo's capture time.
4. **G9-04 Fence construction and parapets** (M, small-moderate). (a) `[barrier.build.<material>]` in viewer.toml (posts, rails, infill kind, gap) with sources; (b) viewer `mesh.rs` barrier loop draws posts and rails for known materials, and keeps the bar for unknown ones; (c) `roof_lidar.rs` measures a parapet rim on flat roofs and writes `parapet` to Building; (d) the viewer draws it; (e) fascia thickness in viewer
5. **G9-08 Shop door per mapped business** (M, small). (a) In `door.rs`, project each `b.business` point onto the street-facing wall; (b) one shop door and shopfront per business, units bounded at the midpoints; (c) ledger count.
6. **G9-03 Bridge deck heights** (M where present, moderate). (a) `bridge.rs`: deck height as the median of (DSM − DTM) along the centreline, else OSM `layer` × def height (inferred); (b) approach ramps; (c) raise street surfaces on the deck in the viewer; (d) railings at a def height; piers only from OSM or lidar.
7. **G9-18 GBIF plant shares** (M, H in California; moderate). (a) `sources/gbif.json` manifest (keyless facet query; radius in def); (b) tree.toml `evergreen_share`, `palm_share` as measured shares with `min_samples` and `valid`; (c) unknown-leaf crowns take the majority leaf type above a def threshold (inferred); (d) palm crown form from lidar crown geometry, used only when palm_share > 0; (e) viewer palm crown mod
8. **G9-06 Roof storey and ground-floor height** (L-M, small). (a) `storeys.rs` reads `roof:levels`; (b) the inferred roof-storey rule with headroom from def; (c) building.toml `ground_floor_height` per class; (d) viewer window rows use it, with gable windows on roof storeys.
9. **G9-02 Kerb lift** (L, small). (a) `street_profile` marks surfaces past each curb with `lift` = curb height; (b) the viewer raises them.
10. **G9-07 Balconies with doors** (L; M on apartment streets; small, few sources). (a) OSM balcony parts as building features; (b) the viewer draws a slab, a railing and a door in place of the window above.

