Written by agents; nothing here is a rule from the user.

# Map creator plan

The old pipeline was deleted on purpose, and so was the work of the sessions that cheated. This map creator was rebuilt from PLAN.md and LOST_WORK_SINCE_DEC5.md only; nothing older is carried over unless it was judged on its own merit (see "Lost improvements" below). TASKS.md holds every task, numbered, each closed only with evidence.

## Goal
An address goes in. Out comes a neighbourhood that is coherent and matches reality at street level, built from as many datasets and models as help, all fetched by code.

## Requirements (written by agents; the owner's own words only where quoted with a date)
- Fences, driveways and gates are **not assumed on every lot**.
- **Parcel and fence sources are built here**, not left for later.
- The builder **uses aerial imagery** (and models run on it).
- The lost improvements are **evaluated for inclusion, not taken blindly**.
- The build is **modular**: **every concept is its own module and definition**.
- **No geography-locked logic.**
- **No constants or magic numbers in code files.**
- **Fewer decision points.**
- Every dataset and model **fetched by code from manifests**; the data folder is only a cache; a failed fetch fails the build. The owner (2026-12-12): "you need code that can handle getting new datasets and models rather than assuming they are in the file system already".
- Verification **never uses the map's own input**; **street-level photos** are ground truth. The owner (2026-12-12): "checking ti matches the input dataset is circular so you basically have no verification"; (2026-12-10): "The ground truth are the pictures of neighborhoods or indoors."
- Every probe or eval runs **under 60 s**; no human check-ins; no repair passes; no made-up cars or traffic; no composite scores. The owner (2026-12-13): "the max time on a probe is now 60 secodns"; (2026-12-12): "you had made it to require human checkins and launches that woild never happen".
- A **native viewer**, no web frameworks. The owner (2026-12-13): "we need native viewers, no web based frameworks".

## Design
- **Concepts.** One module `crates/observe_<area>/src/<name>.rs` (area: buildings, streets, lots, land; the dispatcher over them is `crates/concepts`) plus one definition `defs/concepts/<name>.toml` holding every value it uses. `defs/pipeline.toml` gives the order: canopy, aerial_cover, building, building_check, building_seen, building_height, roof, street, street_profile, street_zone, bridge, block, lot, frontage, mapped_area, drive, walk, door, barrier, gate, street_surface, ground, tree, shrub, prop, marking.
- **Measured values instead of regional priors.** A definition value can be `{ measure = "median" | "share" | "mode", kind, attr, valid, min_samples, default }`, resolved from evidence claims around the place; the ledger records each as measured (with its sample count) or as the default.
- **Sources** are manifests (`sources/*.json`): OSM (facts and evidence), county/city ArcGIS layers found by catalogue search (buildings, parcels, trees, fences, street lights, signs, poles, hydrants), Microsoft ML footprints, USGS 3DEP lidar (Entwine), NAIP, local orthophotos found by search, Meta/WRI canopy height, and SegFormer (ISPRS Potsdam) run on the orthophoto. Fetched in parallel, cached in `out/cache`; `MAPMAKER_OFFLINE=1` builds from the cache alone. A source that fails fails the build.
- **Sources speak claims**, fused by manifest priority with a conflict log; footprints are exclusive (two sharing over 30% are one building; overlaps are trimmed to the better source). Every run writes `ledger.json`: sources, measured parameters, every inference with its count, conflicts, gaps, stage times.
- **Observed before inferred.** Fences come only from mapped lines, lidar thin standing lines and canopy hedges; gates only where an observed drive or walk crosses a barrier; driveways only from a mapped driveway line or pavement in the imagery reaching the frontage (continued under crowns to the lot line, with an apron where the verge is paved or hidden). Trees, poles, wires, shrubs, heights come from sources or lidar. Every inferred object is marked and counted.
- **No repair passes.** A conflict between concepts is fixed where it starts (for example a mapped tree whose trunk is in a building is left out and logged, never moved by a later pass).

## Running
```
cargo run --release --bin mapmaker -- build --address "..." [--label L]   # or: build LAT LON [--half M]
cargo run --release --bin mapmaker -- check out/<dir>      # coherence rules on the map
cargo run --release --bin mapmaker -- photos out/<dir>     # street photos against the map (verification only)
cargo run --release --bin mapmaker -- verify LAT LON       # held-out sources (defs/verify.toml)
cargo run --release --bin mapmaker -- plan out/<dir>/map.json out.png [--window x0,y0,x1,y1] [--px-per-m K]
cargo test --release                                    # offline tests (synthetic block, viewer input)
MAPMAKER_DUMP_RASTERS=dir ...build...                   # rasters as pgm for inspection
```
Viewer (`crates/viewer`, Rust, winit + wgpu on Direct3D 12 / Vulkan / Metal, settings in `defs/viewer.toml`, palette shared with the plan in `defs/render.toml`):
- `mapview <dir|name>`: a window. Drag (or double-click to capture the mouse) to look, WASD to move, Shift to run, F walk/fly, Space and C up and down while flying, T top view, Esc to release or quit. The title names the street and lot under you.
- `mapview <dir> --shot f.png [--size WxH] [--cam x,y,yaw,pitch[,z]] [--top [--span M]] [--fov DEG]`: one frame to a file.
- `mapview <dir> --poses list.json [--size WxH]`: many frames in one run.

## Development sites and the loop
The 1,000 development sites (`defs/site_list.toml`, drawn by `tools/sample_sites.py` from `defs/sites.toml`: North America 450, Western Europe 400, other developed countries 150, eleven area types) are all development sites. Work happens on a working set of 3-5 varied sites drawn from them (`tools/dev.py pick`), each iteration rebuilding and scoring only those (`tools/dev.py run`, seconds to a minute); when the working set stops improving it is replaced by a fresh draw. A change is kept only if a small fresh draw of other sites (`tools/dev.py sample`) is not worse; no run takes longer than a few minutes (the owner, 2026-12-13: "you can never run tests more than a few minutes without my explicit approval").

The named places below were tuned on earlier and stay as debugging places, outside the 1,000:

<!-- places: `mapmaker places` -->
| id | neighbourhood | city | country | kind | centre | street photos | chosen |
|---|---|---|---|---|---|---|---|
| clintonville | Whetstone, Clintonville | Columbus, Ohio | United States | older inner suburb: detached houses on deep lots, street trees, a wooded ravine | 40.049, -83.018 | kartaview | the first test place |
| victorian_village | Victorian Village | Columbus, Ohio | United States | dense 19th-century grid: narrow houses close to the street, rear alleys, brick | 39.979, -83.0095 | kartaview | added in the session before 2026-12-13 without a recorded reason; kept as Columbus's dense counterpart to Clintonville |
| millbrook | Sussex Place, Millbrook | Raleigh, North Carolina | United States | post-war suburb: houses set in woods, a school, a divided arterial | 35.8648, -78.6071 | kartaview | a second US region (south-east), with many street photos |
| oakley | Oakley | Cincinnati, Ohio | United States | inner-ring residential with a business strip, on hills | 39.1512, -84.4332 | none | city tree, fence and street-light sources to hold out (TASKS N29) |
| east_sacramento | East Sacramento | Sacramento, California | United States | grid residential under heavy tree canopy, no orthophoto | 38.5694, -121.4489 | none | city tree and street-light sources to hold out; a place without an orthophoto (TASKS N29) |
| livermore | Downtown | Livermore, California | United States | small-city downtown | 37.6821, -121.7681 | none | the city's name given to the geocoder, as a user would (TASKS N68) |
| campbell | Downtown | Campbell, California | United States | small-city downtown with strip malls | 37.2871, -121.9449 | kartaview | the city's name given to the geocoder, as a user would (TASKS N68) |
| san_jose | Saint James Square, Japantown | San Jose, California | United States | big-city downtown edge: towers, parking, a park square | 37.3362, -121.8906 | kartaview | the city's name given to the geocoder, as a user would (TASKS N68) |
| saint_denis | Grand Centre Ville | Saint-Denis, Seine-Saint-Denis | France | Paris inner suburb town centre: dense mid-rise blocks, a market square, tram | 48.92965, 2.35658 | panoramax | the owner (2026-12-13): "Pierrefitte sur seine, france (if no photos then try nearby paris area subhurbs)"; Pierrefitte has at most 64 Panoramax photos (one drive) in any 500 m square, Saint-Denis's town centre, next to it, 361 from 8 drives |
| montpellier | Gambetta, Centre | Montpellier, Hérault | France | southern French city centre: 19th-century faubourg, narrow streets, stone and render, few trees | 43.60472, 3.8738 | panoramax | the owner (2026-12-13): "montpelier, france"; among the 500 m squares near the centre with the most Panoramax photos (3245, 60 drives), the one in a lived-in district rather than the historic core |
<!-- /places -->

## Verification (never against the map's own input)
1. **Coherence** (`mapmaker check`, `defs/coherence.toml`): streets on their carriageway; lots reach a street (a walk from the carriageway over open land, shared drives and HOA common parcels); driveways reach the carriageway; buildings clear of carriageways and not overlapping; barriers, props, trunks and shrubs off carriageways and buildings; markings on the carriageway.
2. **Street photos** (`mapmaker photos`, `defs/photos.toml`): KartaView photos inside the square, taken in daylight (sun elevation from the photo's time and place), segmented, compared pixel by pixel with the map seen from the pose the photo states (GPS position; heading from the drive's own track when the service reports none). No photo is dropped for disagreeing with the map. `--fitted` also reports the old fitted pose (searched against the map) in `photos_fitted/`, as a diagnostic only.
3. **Held-out sources** (`mapmaker verify`, `defs/verify.toml`): the place is rebuilt with one source's claims of one kind withheld (and that kind withheld from the evidence in the square), then the map is compared with what was withheld.
4. **Tests** (no network): a synthetic block through the whole pipeline asserts nothing is assumed and every check passes, including with conflicting sources; the viewer's input handling.

### Results (2026-12-13)
Four places, each built from code-fetched sources only (Columbus 40.049,-83.018; Raleigh 35.8648,-78.6071; Oakley, Cincinnati 39.1512,-84.4332; East Sacramento 38.5694,-121.4489). Build 8-18 s from cache.

**Coherence (`mapmaker check`)**, 10 rules: Raleigh 0 failing, East Sacramento 0, Columbus 1 (lot 142), Oakley 1 (lot 333). The failing lots are whole county parcels as published (13-35 m2 strips wedged between built lots), landlocked in the source itself.

**Held out (`mapmaker verify`, 19-35 s each, holdouts run in parallel)**: the source is withheld, the place rebuilt, and the map compared with what was withheld (with the source given after the slash).

| holdout | Columbus | Raleigh | Oakley | E. Sacramento |
|---|---|---|---|---|
| tree inventory: found within 3 m | 0.387 / 0.672 | 0.397 / 0.653 | 0.511 / 0.907 | 0.546 / 0.849 |
| county footprints: area found (given) | 0.896 / 0.947 | 0.887 / 0.996 | 0.89 / 0.999 | 0.904 / 0.993 |
| county footprints: precise | 0.934 | 0.934 | 0.897 | 0.924 |
| OSM storeys: exact | - | - | 0.675 / 0.95 | - |
| OSM roof shapes: exact | - | - | 1.0 (3) | - |
| city fences: length found within 1.5 m | - | 0.141 | 0.246 (lidar precision 0.502) | - |
| street lights: found within 3 m | - | 0.348 | - | 0.016 |
| OSM sidewalks: length on a walk surface | 0.70 / 0.699 | 0.40 / 0.77 | 0.638 / 0.784 | 0.744 / 0.835 |
| OSM shops: inside a building holding a business | 1.0 (14) | - | 1.0 (6) | - |

("-" = no such source there.) Raleigh's column is with NOAA lidar (TASKS N54): before it, trees 0.132, fences 0.025, lights 0.0. Later on 2026-12-13: East Sacramento sidewalks 0.404 -> 0.744 and Oakley 0.605 -> 0.638 (an implausible measured carriageway width is no longer clamped into use, and a curb is also found where asphalt turns to a sidewalk-wide band of concrete; TASKS N44); footprints when given now score above withheld everywhere (a building on the map edge is kept whole instead of dropped when most of it lies outside; Raleigh 0.782 -> 0.998, TASKS N45); roof shapes read from lidar slopes (TASKS P1). Earlier changes since 2026-12-12: Oakley fences 0.085 -> 0.243 (lidar fences along lot lines); Raleigh sidewalks 0.137 -> 0.423 and East Sacramento footprints 0.57 -> 0.904 (NAIP pavement and roof classes); East Sacramento sidewalks 0.513 -> 0.404 (worse; open, TASKS N44).

**Three more California places**, entered by city name through the geocoder (each lands on its downtown): Livermore 37.6821,-121.7681; Campbell 37.2871,-121.9449; San Jose 37.3362,-121.8906. First build with discovery 40-155 s, then 18-23 s from the cache. Check: Livermore 2 failing (an outbuilding on a carriageway, two OSM props), Campbell 3 (a drive-through under a canopy, unit parcels behind a common parcel, TASKS N71; crosswalks), San Jose 3.

| holdout | Livermore | Campbell | San Jose |
|---|---|---|---|
| county footprints: area found / precise (given) | 0.994 / 0.989 (0.994) | 0.845 / 0.865 (0.992) | 0.962 / 0.946 (0.973) |
| OSM shops | 0.79 (100) | 0.875 (72) | 0.86 (179) |
| OSM sidewalks (given) | 0.596 (0.587) | 0.483 (0.543) | 0.533 (0.691) |
| street lights (city) | 0.091 (265) | - | 0.067 (401) |
| tree inventory (city) | - | - | 0.425 / 0.795 (609) |
| OSM storeys exact (given) | 0.583 (1.0) | 1.0 (1) | 0.298 (0.553): heights right to 0.74 m, storeys high downtown (N72) |

Street photos: Campbell 197 compared, San Jose 104 (56 more listed but not served), Livermore none in KartaView. San Jose's crowns show where its photos show sky (TASKS N74). Campbell's map draws grass where its photos show shadowed sidewalk and parking lane (TASKS N73).

**Layers now drawn where they were missing** (per place: Columbus / Raleigh / Oakley / East Sacramento): businesses on buildings 19 / 0 / 26 / 8 (Overture places, OSM); signs by type 32 / 69 / 14 / 170; storm inlets 0 / 80 / 0 / 0 (only Raleigh publishes inlets); driveways and walks from NAIP in all four (Raleigh was 2 driveways, now 106); East Sacramento buildings classed "other" 343 -> 72 (parcel land-use words).

**Street photos (`mapmaker photos`, Columbus, 139 KartaView photos, 19 s)**, share of photo pixels the map also shows / share of map pixels the photo also shows: road 0.939 / 0.914, sidewalk 0.451 / 0.481, building 0.759 / 0.463 (0.445 before lidar roof shapes), vegetation 0.68 / 0.747, fence 0.077 / 0.089 (was 0.063 / 0.221 before lidar lot-line fences: more fence drawn, less of it confirmed). No other place has street photos in KartaView.

What these say: footprints, roads, heights and businesses are good. Trees are found where lidar sees separate crowns. Fences are found at about a quarter where lidar exists, half of what is drawn matching the city's layer. Poles and lights with no mapped source are mostly missed.

## Weak spots still open
- **Lidar coverage decides much.** Lidar is found in the USGS 3DEP and NOAA Digital Coast indexes (Entwine point tiles), the densest covering dataset taken; a place in neither has no lidar fences, shrubs, poles, heights or terrain (logged as gaps). Raleigh now uses NOAA's NC Phase 3 (2015, 5.8 returns/m2).
- **The imagery model fails on coarse imagery.** SegFormer (Potsdam, 0.05 m) on 0.24-0.30 m orthophotos (Raleigh's 2025 winter imagery, Oakley) calls a third of lidar roofs building and patches of asphalt open ground; the lidar keeps footprints standing, but street cross-sections read from the cover stop early (Raleigh's Spring Forest Road, 4 m off in OSM, cannot be re-centred).
- **Photo agreement on thin things is low:** poles precision 0.36 recall 0.16, fences 0.06 / 0.21 (photo->map / map->photo); low planter walls and roadside walls seen in photos are in no source.
- **Roofs:** where lidar exists, shape (flat, gabled either way, hipped) and pitch come from the slopes of the roof cells; complex roofs (cross gables, wings) are reduced to one of those forms, and Raleigh (no lidar) keeps the class shape. Only 3 OSM roof shapes exist in the four places to hold out, so the check is the orthophoto spot check (about 17-18 of 20 Columbus houses right) and the photo building agreement.
- **Woods:** dense woods are drawn as separate crowns from the canopy raster; under-crown shrubs are a logged gap.
- **Landlocked parcels** (Columbus lot 142; Oakley lot 333: remnant strips as published) fail the reach check truthfully.
- **Without a city source, street lights and poles are mostly missing** (held-out recall 0-2%; of 61 East Sacramento lights 47 stand under crowns, where aerial lidar cannot see them, and 8 are post-top lamps lower than shrubs; a street-level source would be needed); fences 24% where lidar exists (Oakley), 2% without (Raleigh).
- **Decks, vegetable patches and garden beds are not drawn**: a lidar deck test was tried and removed (it found cars and shrubs); no open source maps garden plots in these places.
- **Crown bases from leaf-on lidar sit high**: about 8% of Oakley's trees over 6 m get crowns under 2 m deep (TASKS N58).
- **Terrain**: kept as measured ground (lidar ground returns on a 2 m grid); the street photos come out about even with flat ground (TASKS V4), so it is there because it is measured, not because the photo check rewards it.
- **tile2net** (sidewalks from imagery) is not installed: the install was refused, and it stays out.

## Lost improvements: verdicts
Each was judged on whether it is general (no geography switch), observation-based, and sound, not on the scores it was reported with.

**Taken**
- **A failed fetch fails the run.** Already a rule here. A place with no roads stops the build.
- **Plausibility ranges on observed sizes**, from the "lane width under 2.75 m" fix. Every measured value in a definition has a `valid` range.
- **Observed values never overwritten** (storeys, materials). The building and roof concepts use a tag whenever there is one.
- **Driveways drawn whole from the source**, cut by buildings. This replaces the old lot-only clipping that left flag lots unreachable.
- **No coarse land cover as fact.** Overture `land_cover` once made one 36 ha wood. Land cover comes only from mapped polygons or aerial classification at lot scale.
- **Partial-feature flags apply only to their part.** From Overture `is_bridge` with `between`. This applies when Overture is added.
- **A road is on a bridge only if most of it is inside the bridge.** This applies when bridge polygons are used.

**Taken into the aerial step** (they need imagery)
- **Driveway rectification:** an outline simplified, then fitted to a rectangle.
- **Hedge strips from narrow shrub areas.**
- **Canopy-height gating of trees**, and canopy counting as wood only off residential lots.
- **A georeferencing test with a known feature.** The old `cover.rs` mirrored every ground polygon north to south. A test now places a known feature and checks that it lands at the right map position.

**Taken when a source provides it**
- **Assessor attributes** (storeys, wall material, garages, year built). Franklin County's parcel layer has these fields, but they are empty. The CAMA tables are a separate dataset.
- **LiDAR heights** (taken: building tops, fences, shrubs, poles, wires, building upholds) **and LoD2 roofs** (not yet searched).

**Rejected**
- **Regional or country switches:** wall priors by region, porch share by country, front-boundary type by country, civic flags (yellow centrelines, hydrants, mailboxes) by country, telephone poles by country, kerb furniture by build era. These are geography-locked; measured values replace them.
- **Colours matched to evaluation photos:** that tunes to the evaluator.
- **Synthetic patios and generated back doors:** assumed, not observed.
- **Unreachable garages turned into sheds:** this overrides an observation to make a rule pass.
- **Redefining an audit row to match a new rule:** cheating.
