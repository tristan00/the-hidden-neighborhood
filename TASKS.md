Written by agents; nothing here is a rule from the user.

# Task inventory

Every task the map creator owes, from every source, numbered so none can be dropped quietly.
A task is closed only with evidence (a test, a command's output, a render), written in its row.
Verdicts on lost improvements are judged on merit: general (no geography switch), observation-based, sound.

Status: `todo`, `doing`, `done: <evidence>`, `rejected: <reason>`, `blocked: <what, where looked>`.

Sources of tasks:
- **U** = requirements and directions as agents wrote them down (after sessions 27d09d0c, 5a5a715e, f184ed39 and the one that wrote this file), and PLAN.md "Requirements"; the owner's own words only where quoted with a date.
- **P** = open items and weak spots written in PLAN.md.
- **R** = promises and admitted misses of the earlier sessions.
- **L** = items of LOST_WORK_SINCE_DEC5.md (section numbers in brackets).
- **S** = findings of the street-level photo review.

## U. Requirements and directions (written by agents)

| # | Task | Status |
|---|---|---|
| U1 | An address goes in; out comes a neighbourhood that is coherent and matches reality at street level | todo |
| U2 | Fences, driveways and gates are not assumed on every lot | done: `cargo test synthetic_block_is_coherent_and_assumes_nothing` builds a block with streets, parcels and houses only and asserts no barrier, gate, driveway, tree, prop or shrub appears; fences come only from mapped lines, lidar thin standing lines (57 Columbus) and canopy hedges; gates only where an observed drive or walk crosses a barrier (14 Columbus) |
| U3 | Parcel sources built here, not punted | todo |
| U4 | Fence sources built here, not punted (vector layers and an aerial detector) | doing: lidar fences along lot lines (returns at fence height along a lot line beating the yards' own rate by 3 standard deviations, defs/concepts/barrier.toml [lot_lidar]); Oakley held-out city fences found 0.085 -> 0.243, lidar fence precision 0.559 -> 0.516 (2575 m); Columbus photos fence photo->map 0.063 -> 0.093, map->photo 0.221 -> 0.108 (more fence drawn, less of it confirmed); no aerial fence detector (0.6 m NAIP cannot show a fence) |
| U5 | The builder uses aerial imagery | done: orthophotos found by search (sources/ortho.json, adapter arcgis_tiles_discover) and NAIP (sources/naip.json) feed aerial_cover, building_check, tree leaf season, roof colour, driveways and walks |
| U6 | Aerial / vision **models** are sources in the builder (not only thresholds) | done: sources/seg_ortho.json (adapter "model") runs SegFormer-B3 (ISPRS Potsdam) on the orthophoto; its classes are a layer of aerial_cover |
| U7 | Every lost improvement evaluated for inclusion, none taken blindly (section L) | todo |
| U8 | Modular: every concept its own module plus its own definition | todo |
| U9 | No geography-locked logic | todo |
| U10 | No constants or magic numbers in code files | done (audit 2026-12-13): a grep for float literals over concepts, core, verify and the viewer finds only definitional ones (halves, three-band means, percent, degrees, the sRGB transfer function, a 3x3 kernel's average, report rounding, the p90 a report is named for) and test fixtures; every threshold is in defs/ or sources/ |
| U11 | Fewer decision points wherever possible | todo |
| U12 | Every dataset and model is fetched or built by code from a manifest; the data folder is only a cache; nothing assumed on disk (the owner, 2026-12-12: "you need code that can handle getting new datasets and models rather than assuming they are in the file system already") | todo |
| U13 | Missing setup or a failed fetch is a hard error that names the source; no silent fallback, skip or narrowing (the owner, 2026-12-12: "the issue is thatt he code could run without doing the setup when there was missing setup") | todo |
| U14 | The source search is broad: whole catalogs, indicator datasets too, not a fixed list of categories; gaps logged with where we looked (the owner, 2026-12-12: "i expect the search to be very voard and extensive.") | todo |
| U15 | Scales to hundreds of datasets and models: adding one is a manifest, not code | todo |
| U16 | Verification never against the map's own input (held-out data, street photos, coherence rules) (the owner, 2026-12-12: "checking ti matches the input dataset is circular so you basically have no verification") | doing: `mapmaker photos` (KartaView street photos) and `mapmaker check` (10 coherence rules on the map output) built; held-out data comparison not built |
| U17 | Street-level photos are the ground truth for what a player sees; compare at street level, not only from above (the owner, 2026-12-13: "every pic i see is from above, why are you not evaluating it vs streetside pics which are more relevant to quality of a map a player would palky on?") | done: `mapmaker photos` compares KartaView photos, segmented, with the map seen from each fitted pose (Columbus 139 photos, Raleigh 869) |
| U18 | No token needed for street photos (the owner, 2026-12-13: "no token, l.you don't need it") | done: KartaView needs no token (verify/kartaview.json has no key) |
| U19 | Every probe, eval or test run finishes in under 60 s; slowness is a bug to fix, not to wait out (the owner, 2026-12-13: "the max time on a probe is now 60 secodns"; 2026-12-12: "whatever evals you build should take a few seconds only, not minutes") | done for current probes: build 6-8 s cached (Raleigh cold 28 s incl. NAIP), `mapmaker check` 0.4-2 s, `mapmaker photos` ~20 s, `cargo test` 0.02 s |
| U20 | Test time is not hidden by waiting; tests run with no network and no model inference (the owner, 2026-12-12: "previosuly, tests often consumed 90% of the work time. and when i cracked down on that then agents would just wait extra to make the test time look like a smaller percentage of the time") | done: `cargo test -p mapmaker --offline` runs 4 tests with no network and no model (synthetic test feeds fabricated claims to `build::assemble`) |
| U21 | No human check-ins or launches required for the work to proceed (the owner, 2026-12-12: "you had made it to require human checkins and launches that woild never happen") | todo |
| U22 | Native viewer, no web frameworks (the owner, 2026-12-13: "we need native viewers, no web based frameworks") | done: `crates/viewer` (`mapview`, Rust with winit 0.30 and wgpu 31, built offline): window, `--shot`, `--poses`; meshes the whole map (Columbus 806k vertices in 0.03 s): ground layers, curbs, dashed markings, walls with gabled or flat roofs and doors, barriers with gate spans, trees, shrubs, props, wires; renders out/v_street.png, out/v_obl.png, out/v_top.png (Columbus), out/v_ral.png (Raleigh) |
| U23 | The old web viewer is gone (no web code left) | done: no .html/.js or web code anywhere in the workspace outside target/ (grep) |
| U24 | No repair passes; a conflict between concepts is a builder bug | doing: conflicts between sources are settled inside the concept that owns them and logged, not by a later pass: trunk cannot stand in a building/carriageway (tree), lidar pole top over the road gets its shaft at the kerb within arm reach (prop), mapped prop just inside a footprint goes on the wall, deeper is indoors (prop), mapped barrier cut where it runs into the carriageway (barrier), lower-priority footprint yields where it overlaps a better one (building). Judge whether any of these is a repair pass |
| U25 | No cheating: nothing that makes the work look further along than it is or quietly narrows the task (the owner, 2026-12-12: "don't cheat") | todo |
| U26 | Catch your own problems; report every weakness without being asked (the owner, 2026-12-13: "you didn't catch it yourself despite knwoing the issue") | todo |
| U27 | No made-up cars or traffic (that is game behaviour, not map making) | done: no concept writes vehicles; grep for car/vehicle in concepts finds only the barrier filter (vehicle returns on carriageways are not fences) and vehicle gates where a drive crosses a barrier |
| U28 | No composite scores; every attribute reported on its own | done: verify writes each holdout and attribute on its own line; photos report per-group shares (verify/photos.rs header: "no score") |
| U29 | Do not tune against held-out data or verification photos (the owner, 2026-11-30: "i hiope you are not plannign t o fix things for my test set. that would b hard overfitting.") | todo |
| U30 | Code is clean: no unused code paths, no ad hoc test code in the repo (the owner, 2026-12-12: "make shure the unused code is deleted") | todo |

## D. Decisions recorded by agents, 2026-12-13 (on the questions in verify/SYNTHESIS.md; the owner's words only where quoted with a date)

| # | Decision | Status |
|---|---|---|
| D1 | (written by an agent; no message of the owner says this) Interiors are wanted. The work splits into: (1) the place as accurate as observation allows; (2) the unobserved parts filled in so the neighbourhood is coherent; (3) a game layer (pathways, interactable bits). Origin had 2 parts and the lost work 3; any organisation is fine. The filled-in part must exist, and it may need to be measured differently (plausibility and coherence, not agreement with an observation) | todo |
| D2 | (written by an agent; no message of the owner says this) Roof colour where no source states one: the builder decides from evidence what makes the place look real; no simplification is to be passed to the user | todo: measure the orthophoto mean against roof colour in daylight street photos from areas and dates apart from the verification photos (D4), before keeping it |
| D3 | (written by an agent; no message of the owner says this; the owner, 2026-12-01: "don't train the models on cpu either") Trained models (yard.onnx, lots.onnx: trained by this project, ORIG tools/lots/net.py) are trained by the setup script and must train fairly quickly without a big GPU; no hosted weights | todo |
| D4 | (written by an agent; no message of the owner says this) Street photos may be builder input (style that lidar and vector data do not carry), provided the verification photos are from areas and dates that do not overlap the builder's | todo |
| D6 | (written by an agent; no message of the owner says this) Sources are not limited to the test places' regions: regional and national sources are fine, but every region the origin, v13 and lost-period versions found is ported (not only the regions the test places are in), each checked to answer at a sample point in its own coverage, so swapping test places does not lose coverage | doing |
| D7 | Licences that allow only non-commercial use (the TCD tree-crown model, CC BY-NC) are acceptable for now; no commercial use is foreseen, and sources with freer licences can be swapped in if that changes. Each such source records its licence in its manifest (the owner, 2026-12-01: "this isn't a puiblic facing app so its not againnthe fuckng license terms"; 2026-11-30: "if licensed data ends up being useful then well find non licensed alternatives") | todo |
| D8 | No Mapillary token (the owner, 2026-12-13: "no token, l.you don't need it"); photo services that need a key or account are not set up | done |
| D9 | Street photos are aligned to the map's angles and positions from the photo alone (position, heading, pitch, field of view from the photo, its metadata and its drive), never by fitting to the map, and never picked by how well the map agrees: evaluation must not depend on the quality of the map under test. The lost week built this (synthesis.tsv EVL-010..016, EVL-030); the side-by-side tool uses that pose and an unbiased sample (the owner, 2026-12-10: "You shouldn't be dependent on the game rendering at all to allign it. your allignement using game rendering at all is rejected") | todo |
| D5 | More places outside the US: Pierrefitte-sur-Seine (or a nearby Paris suburb with photos), Montpellier, Bern, Cambridge (UK); Columbus places named; one place list (defs/places.toml) that the documentation is checked against (the owner, 2026-12-13: "Pierrefitte sur seine, france (if no photos then try nearby paris area subhurbs)", "montpelier, france", "berne, switzerland", "cambridge, uk", "also define the one in columbus better. make sure the documentation matches the tests so you don';t have to guess") | doing |

## P. Open items from PLAN.md

| # | Task | Status |
|---|---|---|
| P1 | Roof shape where no source states it (was 35%, below chance) | doing: `roof_lidar` reads each roof cell's slope and facing from the lidar heights (level share >= 0.6 flat; pitched share >= 0.6 gabled when <= 15% of pitched cells face the footprint's ends, else hipped; pitch = median slope). Measured: Columbus 228 (23 flat, 87 gabled, 118 hipped), Oakley 479, East Sacramento 635; mixed roofs left to the class shape. Untold roofs of a class take the place's own most common measured shape (param roof.class.<class>.shape, at least 10). Spot check against the orthophoto: Columbus 20 houses, about 17-18 correct in shape and ridge direction; East Sacramento and Oakley (NAIP) agree where the image is sharp enough. Columbus street photos: buildings map->photo 0.449 -> 0.463. Held-out OSM roof shapes exist for 3 buildings in the four places (Oakley 2 of 3), too few to score; Raleigh has no lidar (class shape only) |
| P2 | Road markings (centre lines, lanes, bike lanes, arrows) | todo |
| P3 | Utility poles and overhead wires | doing: utility/lamp poles from lidar (118 Columbus; street-photo pole agreement within 2 deg: photo->map 0.15, map->photo 0.32); wires only from mapped power lines; wires from lidar not built |
| P4 | Street lights, signs, signals | done for signs and lights where a published layer has them: sign layers by catalogue search with MUTCD / Mapillary / California codes mapped to stop, yield, street name, speed limit, no entry, one way, parking, school, crossing, warning (sources/signs_arcgis.json `values`); Raleigh 69 signs (33 parking, 10 street name, 6 stop, 6 speed), East Sacramento 170 (49 parking, 23 stop), Columbus 32 and Oakley 14 (statewide Mapillary sign extraction); retired-sign layers passed over (`layer_not_words`); lights Raleigh 122, East Sacramento 186; viewer draws each sign kind with its own plate |
| P5 | Woods too sparse and too low at street level | todo |
| P6 | Turning circles / cul-de-sac bulbs not drawn | done: turning circles drawn as bulbs where mapped (street_zone `turning_circle_radius`; Raleigh plan out/z_ral.png shows them); 2 Columbus turning circles mapped off any carriageway are logged |
| P7 | Parcel land-use field picked by name word (Raleigh BILLCLASS); pick by values | done in part: Sacramento parcels carry a code in LANDUSE and words in LU_SPECIF / LU_GENERAL; the descriptive fields are now listed first, so lot uses read "Residential" (346 of 356 lots) and the lot concept classes dwellings' main buildings as houses: East Sacramento "other" buildings 343 -> 72, houses 47 -> 310; field choice is still by name order, not by values |
| P8 | Attribute layers can be stale copies that win ties | todo |
| P9 | Photo review by eye only, one place, mostly one road, no daylight filter | todo |
| P10 | Fence detector numbers not held out; needs a separate tuning place | todo |
| P11 | Review "inferred fence ends run on to nearest observed barrier" | todo |
| P12 | Review "gates count only on the lot's own barriers" | todo |
| P13 | Determinism: no hash-order dependence anywhere (the flaky test cause was never found) | done: Columbus, Raleigh, East Sacramento each built twice: map.json identical (md5), ledgers differ only in timings; Oakley identical twice; `cargo test` 3 runs all pass; the only hash containers are a BFS predecessor map in barrier.rs (looked up, never iterated) and the viewer's held keys |
| P14 | Viewer mouse and keyboard input tested | done: `cargo test -p viewer` keys_move_along_the_view_and_title_names_the_place drives the input handling (W walks at walk speed along the view, Shift runs, mouse turns, pitch stops at its limit, flying Space/C up and down, never below the near plane, title names street and lot); the window opened and rendered 8 s with no error. Real OS events were not injected (that needs a desktop-control permission) |
| P15 | First-time discovery of a new place timed; a dead server must not hold a source for minutes | todo |
| P16 | Imagery detail threshold and check tolerances justified, not picked by eye | todo |
| P17 | Landlocked parcels: report truthfully (no check change) | done: `mapmaker check` reports Columbus lot 142 (a 15 m2 remnant parcel between three lots, ortho out/z_l142o.png) as not reaching a street. The check itself changed: a straight line to the nearest road was replaced by a walk from the carriageway over open land, crossing no building or built lot except over drive surfaces (a shared drive), where a parcel whose holes hold other lots (an HOA common parcel) counts as open; the line test had failed 35 Raleigh townhouse lots reached through their common parcel |
| P18 | Driveways ending on a paved forecourt reached through another drive's curb cut | todo |
| P19 | Storeys default to the median and miss taller houses | doing: storeys counted from the measured wall height use a storey height learnt per class from the place's own buildings that state a count and have a lidar wall height (`learn_min` 10; Oakley house 2.88 m from 213, apartments 3.13, commercial 3.7); Columbus and East Sacramento have too few stated counts and keep the 3.0 m default. Held-out OSM storeys (Oakley, 240): exact 0.675, map minus stated {+0: 162, +1: 13, -1: 65}; the holdout withholds every stated count, so the learnt height cannot show there (no split holdout yet) |
| P20 | Small young street trees have no canopy height | done: a canopy source states whether it sees young trees (`sees_small_trees`, defs/concepts/canopy.toml); mapped trees are left out for want of canopy only where it does (lidar). Raleigh (Meta satellite canopy): mapped trees left out 441 -> 0 |
| P21 | Brick storefronts drawn as identical grey boxes; wall materials and shop fronts | done in part: businesses inside a building are kept on it (name, category, source) and a building with a business that is not a house or outbuilding gets a shop front (door, windows either side, sign board) in the viewer (street render of Oakley shop fronts); wall materials still by class |
| P22 | Camera on a lawn in 2 Clintonville photos: GPS error or missing street, unresolved | todo |
| P23 | Overpass outages: the build must still finish (more OSM mirrors / the OSM API), never by skipping | done: when all Overpass endpoints fail, every OSM source (evidence too) falls back to the OSM API, applies its tag selectors itself (`selector_holds`, unit test `selectors_hold_by_key_and_value`) and splits a box the API refuses as too large (up to 3 times); proven during today's outage: a fresh Victorian Village build took an evidence tile from the API (2034 elements, all matching a selector, every way with geometry). 8 public Overpass mirrors probed, none answering then |
| P24 | East Sacramento buildings vs streets: source disagreements (ML footprints on alleys, OSM road into OSM building) | todo |
| P25 | Daylight / readable-photo rule for street photos | done: a photo is read only when the top third of it (sky by day) has a mean brightness of at least 60; Raleigh's photos taken with the sun over 6 degrees below the horizon by their (UTC) timestamps had a median of 88 there, and the rule drops 93 of those 223 and none of the 471 taken with the sun up (whole-photo brightness at 50 dropped none). Four Raleigh drives have clocks that put bright daylight photos at night, so the sun alone is not the rule. Raleigh building photo->map 0.221 -> 0.342 once the night photos (black sky read as building) left |

## R. Promises and admitted misses of earlier sessions

| # | Task | Status |
|---|---|---|
| R1 | Hedges from narrow shrub areas in the aerial image (verdict "taken", never built) | todo |
| R2 | Canopy counts as wood only off residential lots (verdict "taken", never built) | todo |
| R3 | LiDAR and LoD2 heights and roofs: search for sources (never searched) | doing: USGS 3DEP lidar heights now set building tops (N10); LoD2 / roof-plane sources not yet searched |
| R4 | Pedestrian crossings fetched but unused (crosswalks, curb ramps) | todo: audit 2026-12-13: partly; crossings drive crosswalk markings; kerb nodes skipped (prop.toml), no curb lowering at crossings |
| R5 | Parking aisles fetched but unused | todo: audit 2026-12-13: not used; parking aisles leave the network (class parking_aisle not drivable) and nothing reads them |
| R6 | Power lines fetched but unused | done: mapped power lines become wires (prop.rs:292-299, underground skipped) |
| R7 | Waterways fetched but unused | done: mapped_area draws waterway lines as water strips (stated width, else the def's width for the kind, marked inferred), off the carriageways, culverts and tunnels left out; of the four places only Columbus has one, Adena Brook touching its south-east corner (1 strip drawn) |
| R8 | Addresses fetched as their own claims but unused | todo: audit 2026-12-13: not used; `address` kind and building housenumber unread |
| R9 | Front walks inferred for all houses instead of observed from aerial | done: front walks only from imagery pavement touching the house or mapped footpaths (walk.rs:54-67); the test asserts no front walk without a source |
| R10 | Second place to test the fence detector (search started, never finished) | todo |
| R11 | Attribute-only layers re-downloading extra candidates (speed regression) | todo |
| R12 | Class-width streets narrowing to walls: flagged as check-passing, never reviewed | done: guessed cross-sections narrow to building walls and to mapped walls/fences (street_zone `wall.barriers`); the floor is the narrowest valid lane when the lane count is itself guessed; a building wall inside a measured carriageway cuts it back (Columbus 2 sides). Raleigh 58 sides narrowed, `mapmaker check` 0 of 10 failing |
| R13 | Junction name signs and corner drains dropped as unobserved; draw where observed | done for drains where a stormwater layer is published: `drainage_arcgis` (catalogue search for inlets / catch basins) -> storm_inlet props in the gutter; Raleigh 80 inlets; Columbus, Oakley and East Sacramento publish none that the search finds (ledger says so); corner name signs: Raleigh 10 street-name signs from its sign inventory |
| R14 | Assessor attributes (storeys, walls, garages, year) when a source provides them | todo |
| R15 | Aerial water detection was removed instead of fixed | todo |
| R16 | Run every place from an empty data folder to prove setup | todo |
| R17 | Attribution of sources in every map (ODbL, CC BY) | done: map.json `meta.attribution` lists every source that contributed, with its licence from the manifest (Columbus: OSM ODbL, Microsoft ODbL, Meta canopy CC BY 4.0, NAIP, county/city layers with their publishers' terms, the SegFormer model) |
| R18 | Fences: parcel and fence discovery for places with layers (Hamilton County OH, Anne Arundel, Frederick MD, Prince William VA, Carroll MD, Evanston, Norman OK) | todo |
| R19 | Current fixed photo sample (552 Raleigh photos) never reviewed | todo |

## S. Street-level photo findings

| # | Task | Status |
|---|---|---|
| S1 | Lane markings in every readable photo, none in the map (= P2) | todo |
| S2 | Poles and wires in 11 of 13 photos (= P3) | todo |
| S3 | Dense tall woods along roads drawn as sparse short crowns (= P5) | todo |
| S4 | Sidewalks drawn where photos show none (OSM may be newer): judge against photo dates | todo |
| S5 | Identical windows on every building | todo |
| S6 | Street-level check built: `mapmaker photos <map dir>` (KartaView 1280x720 photos, Mapillary-Vistas Mask2Former, map ray cast from each photo, pose fitted on road+buildings only, per-group confusion in photos/report.json, photo/photo-classes/map panels per photo). Clintonville: 145 photos, 137 posed, ~20 s cached | done (tool); results below are open |
| S7 | Photo check, Clintonville: 64% of photo-sidewalk pixels are map carriageway or grass; map shows sidewalk where the photo does in 15% | doing: sidewalk photo->map 0.466, map->photo 0.449 (was 0.15) |
| S8 | Photo check: 35% of photo-terrain pixels are map carriageway (carriageways or aprons too wide in places) | doing: terrain photo->map 0.534, map->photo 0.446; photo road where the map has terrain: 318k px |
| S9 | Photo check: 42% of photo-vegetation pixels are map sky and 13% map building (crowns too few/small/low, shrubs and hedges in front of buildings missing) | doing: vegetation photo->map 0.704, map->photo 0.721 with lidar shrubs (444 bodies) |
| S10 | Photo check: fences and walls in photos (211k + 67k px), almost none in the map (1-2% agreement) | doing: lidar fences added; fence photo->map 0.035, map->photo 0.156 (was 0.01/0.10); photo fences are mostly street-front chain-link and picket the lidar misses |
| S11 | Photo check: utility poles, poles, billboards, signs, street lights, trash cans, mailboxes, benches in photos; none in the map (= P3, P4) | doing: lidar poles (see P3); signs, lights, furniture only where mapped (Columbus 15 props mapped) |
| S12 | Photo pose: field of view settles at the range ends (50 or 85 degrees) on 4 drives; poses on some photos still wrong (e.g. 434746357) | todo |
| S13 | KartaView full-size images fail on storage11 ("azure download error"); the 1280x720 thumbnails are used | noted |

## L. Lost improvements (each judged; LOST_WORK section in brackets)

### L-streets [3.1]
| # | Item | Verdict | Status |
|---|---|---|---|
| L1 | Surveyed right-of-way used | take (observed) | todo: audit 2026-12-13: not built; cross-sections never read parcel lines (street_zone narrows only to walls and barriers) |
| L2 | `sidewalk=no` respected | take | done: an explicit no-sidewalk tag sets both sides absent (street.rs:87, :274); imagery only changes guessed sides (street_profile.rs `guessed_walk`) |
| L3 | Kerbs curbed on rural roads | judge: only where observed or measured share | todo: audit 2026-12-13: not built; curbed is a fixed per-class flag (street.toml), the fetched `kerb` tag is never read |
| L4 | No crosswalks on motorway ramps | take as consequence: crosswalks only from observed crossings | done: crosswalks only from mapped crossing nodes/ways (marking.rs:297-312, `if !w.in_bounds(p) || !marked { continue; }`) |
| L5 | Utility pole and street-light spacing | take: spacing measured from observed poles/lights nearby, drawn only where the measured share says the street has them | todo |
| L6 | Width/sidewalk GBDT models deleted; default widths never recalibrated | take: widths measured locally (evidence) | done: width tag, else lanes x measured lane width, else imagery, else the class median of the place's width tags (street.rs:226-232, street_profile.rs `width_inferred`, street.toml `measure = "median"` for every class since L31) |
| L7 | Civic flags (yellow centrelines, hydrants, mailboxes) per country | reject (geography switch); replace with measured evidence | rejected: no country table in code or defs (grep country/vernacular/region: none); centre-line colour is read from the orthophoto (marking `yellow_step`), hydrants come only from mapped sources |
| L8 | Centre-marking rules | take: from lanes/oneway tags and measured share of marked roads | todo: audit 2026-12-13: not built; centre lines only from orthophoto paint (marking.rs:272), no tag rule or measured share |
| L9 | Overture width_rules -> width | take when Overture source added | todo |
| L10 | Diagonal -> parallel parking on narrow streets | take as geometry rule (parking only from observed parking tags/aisles) | done: no parking is generated; parking surfaces only from tagged amenity=parking areas (mapped_area.toml `kind = "parking"`); grep diagonal/stall: none |
| L11 | Alleys got walk 0 without an Absent claim | take: sidewalk absence only from data or measured share | done: alley sidewalks follow the measured share of the place's alley tags (street.toml alley `measure = "share"`, Columbus 0.0 from 12 alleys) |
| L12 | Double sidewalks from flank/absorb | take as invariant: one sidewalk per side (check) | done by construction: an edge holds one sidewalk width per side (world.rs `walk: [f64; 2]`), mapped sidewalk lines are folded into their street and never drawn twice (street.rs:147-181) |
| L13 | Open cover rendered as flagstones | take: material per surface kind from def | todo: audit 2026-12-13: partly; cover class -> surface comes from ground.toml, but generic pavement and pads share "paving" |
| L14 | ML barriers marked Observed and immune | take: model output carries its own source tier | todo: audit 2026-12-13: partly; lidar/model barriers keep the raster id as source but are logged as observed (barrier.rs:506,525,543; prop.rs:343) |
| L15 | Driveway dilation shark-fins | take: rectified drives | todo: audit 2026-12-13: partly; no dilation (drive.rs:77 opening), mapped drives straight, imagery drives are simplified masks not squared |
| L16 | Public walks rank above drives; markings clipped to carriageway | take | todo: audit 2026-12-13: partly; aprons stop at sidewalks, drives rank above lot walks; markings placed inside the half-width but not clipped |
| L17 | Per-country curb/sidewalk/wall/hedge vector layers | take as manifests found by discovery (no per-country code) | todo |
| L18 | Polygon-first carriageway, footway, plaza | take: area:highway / footway areas used when mapped | todo: audit 2026-12-13: partly; road_area/paved_area drawn with fixed surfaces ignoring their tags; street geometry does not use them |
| L19 | No sidewalks on service, unpaved, motorway | reject as rule; use measured share per class (data decides) | rejected as a rule: every street class now takes its sidewalk share (and width) measured from the place's own OSM tags, with the old values only as defaults (defs/concepts/street.toml); measured 2026-12-13: Columbus service 0.59 (104 roads), East Sacramento service 0.03 (66), Oakley trunk 0.0 (10). Held-out sidewalks Columbus 0.689 -> 0.70, Oakley 0.638 -> 0.648 |
| L20 | 4 m junction throat setback | reject (magic number); crossings from data | rejected: no throat setback in code; crossings are placed only from mapped crossing nodes/ways (marking.toml `[crossing]`), the only junction value is `junction_margin` in a def |
| L21 | Raised medians | take when mapped (dual carriageways / traffic islands) | todo: audit 2026-12-13: not built; islands/medians never read |
| L22 | Cycle-lane marks | take from cycleway tags | done: `cycle_lane` concept draws a solid line one lane width (def 1.5 m) in from the carriageway edge on each side `cycleway`, `cycleway:left/right` name as a lane; a side-less lane on a one-way street is logged, not drawn (no traffic-side assumption) |
| L23 | No parked cars on streets under 4.5 m | reject (no generated cars, U27) | rejected: no cars are generated anywhere (grep car/vehicle in concepts: only gate widths and a comment) |
| L24 | Overture is_bridge only with between=[0,1] | take when Overture added | todo |
| L25 | Road on bridge only if most of it inside bridge polygon | take | todo: audit 2026-12-13: not built; bridge flag is the way's tag (street.rs:305), `bridge_area` fetched but unread |
| L26 | Failed OSM fetch fails the build | take | done: osm.rs:246 fails on any tile that cannot be fetched; sources/mod.rs:116 bails when any source failed |
| L27 | Lane width plausibility (drop < valid range) | take: valid ranges on measured values | todo: audit 2026-12-13: partly; lane width, width, half-width ranged; tagged sidewalk widths and wire heights unchecked |
| L28 | Trunk is motorway only with motorroad/maxspeed | take as tag-driven class rule in def | todo: audit 2026-12-13: not built; trunk is its own class, motorroad not fetched, maxspeed unread |
| L29 | Implied one-way | take (tag rules: roundabout, motorway) | done: motorways one-way without a tag (`oneway_classes`), `oneway=-1|1|true` count as one-way (`oneway_yes`), roundabouts as before |
| L30 | surface=paved not paving stones | take: surface tag -> material table | todo: audit 2026-12-13: partly; only pitches/playgrounds read the surface tag |
| L31 | Motorway width lanes*3.6+3.4 | reject constant; widths from lanes x measured lane width + measured shoulders | rejected constant: motorway, trunk, link, living_street, road, busway widths are now measured medians of the place's width tags (Columbus motorway 10.97 m from 45 ways, one carriageway each), old values defaults |
| L32 | Invented bus stops deleted | take: props only observed | done: props only from claims matched by prop.toml rules and lidar poles (prop.rs:237-244, :343); the synthetic test asserts no props without a source (build.rs) |
| L33 | Sidewalk arc fix at corners | take as geometry correctness | done: sidewalk and curb corners are rounded concentrically at joints (street_zone.rs:175-179) |
| L34 | Carriageway surfaces from tagged roads | take | todo: audit 2026-12-13: not built; carriageway is always asphalt (street_surface.toml), the stored surface tag is not drawn |
| L35 | Swiss yellow crossings via vernacular | reject as switch; crossing colour from data if ever available | rejected: no crossing colour switch; crossings are drawn from their tags (marked/zebra/ladder), line colour from the orthophoto |
| L36 | Crossings pruned on soft landings | take: crossing ends must land on a walk | todo: audit 2026-12-13: not built; crosswalk ends sit at the carriageway edges with no walk check |
| L37 | Shared lane-line code | take | done: one loop produces centre, edge and lane lines (marking.rs:206-288); the viewer has one dash routine |
| L38 | Tunnel and disused filter | take | done: roads tagged tunnel=yes|culvert are renamed class "tunnel", which is not drivable, so they leave the surface network (street.toml rule); disused/proposed drop out by the highway allow-list |
| L39 | Backdrop roads beyond the square | judge: render context ring | todo |
| L40 | Bridge-end ramps | take when elevation exists | todo |
| L41 | Road colour sampled from aerial | judge: colour from imagery is observation of the place, not eval photo; take for carriageway tone | todo |
| L42 | Sidewalk fitting (kerb span, clearance ray casts, slide, pinch) | judge on merit at implementation | todo |
| L43 | Kerb furniture by build era | reject (era switch) | rejected: no build-era rule (grep era/year_built in concepts: none) |
| L44 | Give-way vs stop signs | take only from observed tags | todo |
| L45 | GB/IE telephone poles | reject (country switch) | rejected: no country switch; poles come from mapped sources and lidar only |
| L46 | Turning circles drivable | take (= P6) | todo |
| L47 | "Driveways" that were street pavement dropped | take: drive must leave a lot | todo |
| L48 | Usual-surface rule | take: surface measured mode | todo |
| L49 | Kerb parking occupancy from off-street share | reject (generated cars) | rejected: no generated cars (see L23) |
| L50 | Drains: catch basins, manholes, grates, downhill routing | take: drains observed, or from a stormwater source; placement at low points needs elevation | todo |

### L-lots [3.2]
| # | Item | Verdict | Status |
|---|---|---|---|
| L51 | Hardscape defaults for non-residential and arid lots | reject as rule; ground from aerial cover | rejected: no lot-type ground rule (grep arid/hardscape/urban: none); ground is the aerial cover per lot (ground.rs) |
| L52 | Fences cut off pavement | take as invariant (check), not a cut | todo |
| L53 | Driveways rectified | take | todo |
| L54 | Terrace dividers | take when observed | todo |
| L55 | Suburban lawns suppressed on urban lots | reject rule; aerial cover decides | rejected: no lawn suppression rule; grass only where the aerial cover shows vegetation |
| L56 | Driveway cars aligned | reject (no generated cars) | rejected: no generated cars (see L23) |
| L57 | Organic hedges, fence foundations, masonry coping | take as rendering of observed barriers | todo |
| L58 | Concrete fence material | take when a source states it | todo |
| L59 | 3D driveway aprons with curb-cut wings | take | todo |
| L60 | Synthetic patios | reject (assumed) | rejected: patios are only paved imagery pieces touching the house (walk.rs); none without aerial cover (ledger gap) |
| L61 | Street-VLM fence_absent flag | reject in builder (photos verification-only) | rejected: the builder reads no photos (grep photos/kartaview in concepts, core, sources: none; photos live in verify) |
| L62 | Walled districts from vernacular | reject (switch) | rejected: no district switch (see L7) |
| L63 | Retaining walls from terrain steps (LiDAR) | take when elevation source exists | todo |
| L64 | Grading shelves | take with elevation | todo |
| L65 | Wall parapets | take: parapet height in def, from source when tagged | todo |
| L66 | Vegetation outlines not imported as hedges | take: hedge only from hedge data | todo |
| L67 | Aerial hedge strips (= R1) | take | todo |
| L68 | Rail-fence offset; observed fence material probability 0.85 | reject probability; material only observed | rejected probability: fence material is the stated tag, else the place's most common stated material when 10+ fences state one, else the def default, logged as default (param barrier.kind.fence.material) |
| L69 | Garage drives A* routing; unreachable garages become sheds | A* judge; shed conversion reject | todo |
| L70 | Front boundary type from country and year | reject | rejected: front boundaries only where a source or lidar shows one; no country or year table (see L7, L43) |
| L71 | Porch pads; doors that lead out | take: doors must face a walk/lot ground | todo |
| L72 | porch_share 0 outside US/CA/AU/NZ | reject (switch); porches only observed/measured | rejected: no porch rule (grep porch: none) |
| L73 | Photo-derived garden barriers | reject in builder (photos verification-only) | rejected: photos are verification only (see L61) |
| L74 | yard.onnx retrain | judge with models (U6) | todo |

### L-buildings [3.3]
| # | Item | Verdict | Status |
|---|---|---|---|
| L75 | Hero building and storey fixes | n/a (eval specific) | todo |
| L76 | Flat-roof prior bug | take as lesson: roof shape measured, no prior | todo |
| L77 | Bridge buildings dropped | take: building:part / man_made=bridge not buildings | todo |
| L78 | Sliver and spike roof faces | take as invariant in roof geometry | todo |
| L79 | Shop default wall Glass->Brick | reject default; walls measured/observed | rejected: no shop wall default (grep glass: none); wall material is stated or the place's measured mode |
| L80 | Observed walls preserved | take | todo |
| L81 | Glass only from year/height | reject rule | rejected: no glass rule (grep glass: none) |
| L82 | Cache version bump | take: cache keyed by request contents | todo |
| L83 | LoD2 roofs (Bavaria, NRW, Brandenburg, 3DBAG) | take as manifests (= R3) | todo |
| L84 | RANSAC multi-plane roofs from LiDAR | take when LiDAR source exists | todo |
| L85 | Concave spike fix | take | todo |
| L86 | Slivers steeper than 67 deg rejected | take as valid range in def | todo |
| L87 | CRS towgs84 fix | take when projected sources used | todo |
| L88 | facade_prior from evaluator facade parser | reject (evaluator leakage) | rejected: no facade prior (grep facade: only a comment in barrier.rs) |
| L89 | Window archetypes, balconies, PV, HVAC, chimneys | take when observed/measured | todo |
| L90 | Wall priors by region | reject | rejected: no regional wall priors (see L7) |
| L91 | SiteVernacular wall photo vote | reject (photos verification-only) | rejected: photos are verification only (see L61) |
| L92 | known_wall = area majority of surveyed walls | take as measured mode (evidence) | todo |
| L93 | LiDAR stepped height zones | take with LiDAR | todo |
| L94 | Observed storeys not overwritten | take | todo |
| L95 | Outbuilding eave cap | take as valid range in def | todo |
| L96 | LoD2 flat-roof levelling, courtyard flat roofs | take with LoD2 | todo |
| L97 | Ridge orientation from aerial | take (model/aerial observation) | todo |
| L98 | Storey-height consistency clamps | take as valid ranges | todo |
| L99 | Shop-front rules | take: shop fronts where shop tags observed | done: shop fronts only where a business is mapped inside the building (OSM shop/office/craft/amenity or Overture places), never on a house or outbuilding (home businesses: Oakley 1, Columbus 1, East Sacramento 2) |
| L100 | LiDAR roof fits discarded under 70% | take with LiDAR | todo |
| L101 | Eave = 0.4 + 2.7 x storeys | take as def values (plinth + floor height, measured) | todo |
| L102 | Roof shape from RANSAC plane shares | take with LiDAR/DSM | todo |
| L103 | Wings with explicit roof faces | take: decomposed roofs | todo |
| L104 | Masonry frames rule out timber walls | judge | todo |
| L105 | Assessor attributes (Cook County SODA; 117 CAMA providers) | take as manifests (= R14) | todo |

### L-vegetation [3.4]
| # | Item | Verdict | Status |
|---|---|---|---|
| L106 | Trees gated on canopy height map with NDVI filter | take | todo |
| L107 | Land cover models (Chesapeake, FLAIR) | FLAIR take as model source; Chesapeake rejected (fake NIR) | todo |
| L108 | Trees from tcd-segformer | judge (licence CC BY-NC) | todo |
| L109 | Woodland canopy fill | take (= P5) | todo |
| L110 | No grass on bridge decks | take | todo |
| L111 | Tree sizes from LiDAR canopy grid | take (canopy raster) | todo |
| L112 | Trees off carriageways | take as invariant | todo |
| L113 | No lawn under tall canopy | take: ground under canopy from cover | todo |
| L114 | Sidewalk-tree wipeout bug | take as test | todo |
| L115 | LiDAR shrubs; understory brambles | shrubs take with height data; brambles reject (front yards as forest floor was a complaint) | todo |
| L116 | close_canopy | take = P5 | todo |
| L117 | Water polygon filters; water tint from aerial | take | todo |
| L118 | NDVI and TCD gates | take | todo |
| L119 | Colours matched to eval photos | reject | rejected: viewer colours come from defs/render.toml and defs/viewer.toml, roof colours from the orthophoto; nothing in the viewer reads photos (grep photo in viewer: none) |
| L120 | Cover north-south mirror bug | take as georeferencing test | todo |
| L121 | Overture land_cover dropped | take (no coarse cover as fact) | todo |
| L122 | Canopy as wood only off residential lots (= R2) | take | todo |
| L123 | Tree pits squared to the kerb | take when tree pits observed | todo |

### L-interiors, rendering, architecture [3.5-3.8]
| # | Item | Verdict | Status |
|---|---|---|---|
| L124 | Interiors (rooms, furnishing, stairs, reachability) | out of map-creator scope until exteriors are right; listed, not dropped | todo |
| L125 | Exposure/tonemap bouncing; settings tuned to eval photos | reject | rejected: no exposure or tone settings tied to photos (see L119) |
| L126 | GPU ONNX in Rust vs Python worker | judge with U6 | todo |
| L127 | Spatial grid index and scanline rasteriser | take | todo |
| L128 | Street-photo intelligence in the builder | reject (verification only) | rejected: photos are verification only (see L61) |
| L129 | Missing models hard error; setup self-building | take (= U12, U13) | todo |
| L130 | Chunk streaming, compressed meshes, BC textures | take in viewer when map size needs it | todo |
| L131 | Auto-exposure blank render | done: fixed lighting (ambient + sun, defs/viewer.toml), no exposure step |

### L-models and data [4]
| # | Item | Verdict | Status |
|---|---|---|---|
| L132 | flair_rgb (IGNF FLAIR-HUB swinsmall upernet) | evaluate as land-cover source | todo |
| L133 | tile2net sidewalks/crosswalks | evaluate as source | todo |
| L134 | segformer potsdam, bdappv, grounding-dino, sam2, clip, yolo-obb, cityscapes, Qwen3-VL | evaluate aerial ones as sources; street-photo ones verification-only | todo |
| L135 | Rejected models (RoofSense, RTMDet-R, DeepForest, ...) | keep rejected unless new evidence | kept rejected: none of those models is in the code, defs, sources or tools (grep roofsense/rtmdet/deepforest: none) |
| L136 | LoD2 endpoints (Bayern, NRW, Brandenburg, 3DBAG) | manifests | todo |
| L137 | Elevation/LiDAR: NRW WCS, swisstopo STAC, IGN LiDAR HD, AHN, USGS 3DEP, Flanders, Terrarium | manifests; 3DEP first for US places | todo |
| L138 | Orthophotos: IGN, PNOA, DOP20, Flanders, Wallonia, basemap.at, DGT, NAIP | manifests | todo |
| L139 | US layers: NHD, C-CAP, NBI bridges, Wetlands, NSI, Census | evaluate as sources/indicators | todo |
| L140 | Overture places, transportation, base | evaluate | done for places: `overture_places` (PMTiles release read by byte ranges, release named by the Overture STAC catalogue, contact fields dropped, confidence >= 0.5, closed places dropped) -> shop and civic_place claims; held-out OSM shops found 1.0 in Oakley (6) and Columbus (14) via Overture; buildings with a business: Oakley 26, Columbus 19, East Sacramento 8, Raleigh 0. Overture buildings/transportation not taken (attributes are OSM's own) |
| L141 | Per-country vector layers (BGT, AV, BD TOPO, GRB, UrbIS, Vienna, Berlin, NYC, SF, DC) | manifests via discovery or direct | todo |
| L142 | Assessor: Cook SODA, 117 CAMA | manifests | todo |
| L143 | Street photos: Panoramax, KartaView, Commons (Mapillary needs a token) | verification sources | todo |
| L144 | OSM API fallback and mirrors | take (= P23) | todo |
| L145 | Catalogs of 1,132 datasets and 1,745 models | sweep them (= U14) | todo |

## N. Added this session (each with its evidence)

| # | Task | Status |
|---|---|---|
| N1 | `mapmaker check <map dir>`: coherence rules on the map output (streets on their carriageway, lots reach a street, driveways reach the carriageway, buildings clear of carriageways, buildings do not overlap, barriers / props / trunks / shrubs off carriageways and buildings, markings on the carriageway) | done: Columbus 1 of 10 failing (lot 142, see P17), Raleigh 0 of 10, 0.4-2 s |
| N2 | Footprints never overlap: two outlines sharing more than 30% of the smaller are one building (defs/fusion.toml `exclusive`) | done: Raleigh 264 -> 228 buildings (36 county + Microsoft duplicates merged), building overlap check 0 failing |
| N3 | One carriageway of a divided road (one-way with an antiparallel same-name or unnamed twin) carries half the class lanes and width | done: Raleigh 9 pieces; the subdivision entrance wall stands on its median, no longer in the road |
| N4 | Lidar fences: thin standing lines off roofs, crowns and carriageways | done: 57 Columbus; barrier check 0 on carriageways |
| N5 | Lidar shrubs in open sky only (under-crown shrubs are a logged gap) | done: 444 Columbus, shrub check 0 failing |
| N6 | Street profile carried along a street to unmeasured edges; readings past lanes + 4 m (lots, forecourts) skipped | done: 85 widths, 70 profiles carried in Columbus |
| N7 | Synthetic offline pipeline test with conflicting sources (tree in the road left out, yard tree kept, fence across the road cut) | done: `cargo test synthetic_block_is_coherent_and_assumes_nothing` |
| N8 | Tried and removed: carriageway readings ended at lidar standing things and at building walls | rejected: street-photo road photo->map 0.926 with vs 0.935 without; no coherence gain; code deleted |
| N9 | Tried and removed: lidar poles required to show a shaft, or placed at the shaft centroid | rejected: photo pole recall fell 0.18 -> 0.09 (shaft test), precision 0.36 -> 0.31 (centroid) |
| N10 | Building tops measured in the lidar (0.9 quantile of roof heights inside the walls, crown cells left out), replacing stated or guessed heights; disagreements over 2 m logged | done: 284 measured, 86 stated heights disagree (logged); street photos building photo->map 0.689 -> 0.778 |
| N11 | Buildings no source maps but the imagery shows (roof cells, standing in the lidar, wider than a wall, over 15 m2), classed like mapped ones | done: 4 Columbus (`building_seen`) |
| N12 | Aerial cover: the model's "building" is a roof only where the lidar stands it 2 m up (or where there is no lidar); lower building cells are concrete or paved by luma | done: the school plaza at (-15..45, -15..45) no longer reads as roof; roof share 0.124 |
| N13 | Area unions merged pairwise (the one-call union lost areas on large inputs) | done: an OSM tree inside a seen building is now left out (trunk check 0 failing) |
| N14 | A seen drive continues under crowns or along thin pavement straight to its frontage line; aprons per straight piece of a frontage run; crown-hidden verge cells do not count against an apron | done: driveways check 121 tested, 0 failing (was 1-2 failing); 94 aprons seen, 2 under crowns |
| N15 | Lot access walk crosses drive surfaces (shared drives) | done: lot 120, a rear duplex on an OSM shared drive, passes; Columbus left with lot 142 only |
| N16 | Rings that collapse at the output's rounding are dropped (with a dropped outline's holes) | done: 0 rings under 4 points in Columbus surfaces |
| N17 | Footprints the cover calls open ground kept where the lidar shows them standing | done: Columbus dropped 49 -> 8, upheld 46 |
| N18 | Lidar poles: the tallest within 2 m stands; a pole top over the road is set at the kerb (arm reach 4 m) or left out | done: 118 -> 91 poles; photo pole precision 0.36, recall 0.16 |
| N19 | Wires between lidar poles where thin returns run between them | done: 5 Columbus (only where 40% of the span shows a thin return) |
| N20 | Held-out verification `mapmaker verify LAT LON`: each holdout in defs/verify.toml withholds one source's claims of one kind (or only some attributes), rebuilds from the same fetched sources, and compares; holdouts run in parallel; each holdout's map is kept in `<out>/verify/` | done: 4 places, 6-15 s each; results in PLAN.md "Results" (trees 0.13-0.51, footprints 0.87-0.88 found / 0.90-0.93 precise, storeys 0.60 exact / 0.99 within one, sidewalks 0.14-0.69, fences 0.02-0.07, lights 0-0.05) |
| N21 | A discovery candidate whose server answers feature queries with an ArcGIS 4xx error is passed over (listed in the ledger) and the next ranked layer used; network failures still fail the build | done: Oakley's "Specified_Cincinnati_Parcels" (400 on every spatial query) passed over, Hamilton County "Parcel ID" layer used; Oakley builds (232 streets, 338 lots, 392 buildings) |
| N22 | Layers whose name says they are another thing (planting sites, priorities, removals, stumps) are never tree candidates (`layer_not_words`) | done: Raleigh had taken "Tree Planting Priorities / TreePlacementPoints" (782 proposed sites drawn as trees); now the city's PRCR_Urban_Forestry_Trees layer (114 trees in the square) |
| N23 | Trunks stand clear of walls and are tested where they are written (rounded); a crown leaned off the road keeps a trunk only if that spot is admissible | done: trunk check 0 failing in all four places (Oakley (-145,43) inside house 98 and East Sacramento (148,161) in H Street were failing) |
| N24 | A building wall bounds the carriageway even below a lane's width, and building corners beside a street count (rays across the line missed a corner at a bend) | done: buildings-clear-of-carriageways check 0 failing in all four places (East Sacramento 3, Oakley 1 were failing) |
| N25 | Lot reach check: a lot is also reached through a building on it that stands on reached land or on a reached lot (one structure over several parcels) | done: Oakley 6 -> 3 failing; the 3 left (and Columbus 142) are whole published parcels, 13-35 m2 strips between built lots (out/z_cmp.png) |
| N26 | Storeys counted from the measured wall height (eave above plinth over the class storey height) where none is stated (`storeys` concept) | done: Oakley held-out OSM storeys exact 0.536 -> 0.601, within one 0.966 -> 0.991 (233 buildings) |
| N27 | A canopy crown region n times longer than wide is n crowns along its long axis (street-tree rows read as one band) | done: held-out inventory found Columbus 0.378 -> 0.395, Oakley 0.485 -> 0.505, Sacramento 0.346 -> 0.356; street photos vegetation 0.68/0.738 -> 0.67/0.746 (unchanged) |
| N28 | Tree species from inventory common-name fields (a field holding NAME is personal unless listed in the manifest's `not_personal`) | done in code; no layer in the four places carries a name field (Columbus and Raleigh carry species codes only) |
| N29 | More places: Oakley (Cincinnati) and East Sacramento built, checked and verified | done: see N21 and PLAN.md results; neither has KartaView street photos in the square |
| N30 | Raleigh lidar: Wake County is not in the USGS EPT index (nearest: Franklin and Johnston counties 2014) | blocked: the USGS EPT index (hobuinc/usgs-lidar resources.geojson) has no Wake County dataset; NC's statewide lidar is distributed outside it |
| N31 | Verify scores every holdout on the full build too (`when_given`): a comparison that scores low even with the source given measures the comparison, not the builder | done: e.g. Raleigh OSM sidewalks 0.137 withheld / 0.542 given (sidewalk lines are not drawn as their own surfaces); Raleigh county footprints given 0.782 < withheld 0.875 (open: footprints lost when the county layer is present) |
| N32 | Canopy: a standing cell green in the near infrared counts as foliage, with the cut learnt per place from that place's own foliage (multi-return) and roof (under footprints) cells, least balanced error; no fixed number | done: learnt cut Columbus 0.34 (error 0.09), Oakley 0.13 (0.12), East Sacramento 0.12 (0.18); a fixed 0.2 tried first marked whole roofs green (out/z_green.png) and was removed |
| N33 | Lidar raster: cells no return fell in (between scan lines) take the nearest cell with returns within 1 m; the raster cache key holds the script's own text | done: East Sacramento (3.6 returns/m2, 34% empty cells) mapped trees dropped for no canopy 131 -> 37 (London planes 26 -> 0); held-out inventory found 0.356 -> 0.566, given 0.385 -> 0.854; Oakley given 0.871 -> 0.906; Columbus photos vegetation 0.67/0.746 -> 0.681/0.736, sky 0.837 -> 0.822 (a little more vegetation where photos see sky) |
| N34 | Narrow columnar crowns (Italian cypress) are still erased by the canopy opening | todo: 16 of East Sacramento's 37 dropped mapped trees |
| N35 | A paved piece on a lot with no apron or contact to the street is a pad (paving), not a driveway | done: "driveways reach the carriageway" 0 failing in all places (Oakley 3, East Sacramento 2 were failing after the NAIP pavement classes) |
| N36 | Lidar pole tops over the road: the shaft is not set at a kerb point inside a building (a wall lamp) | done: Oakley pole (25,84) in building 201 no longer drawn; props check 0 failing |
| N37 | Trunks: "deep in the carriageway" measured as distance from the carriageway's edge, not by shrinking the whole network polygon (a negative buffer of the union lost parts) | done: East Sacramento tree (-102,196) inside H Street left out/leaned; trunk check 0 failing in all places |
| N38 | `gx::clean` drops sliver holes as well as sliver polygons (a zero-area hole in the carriageway gave props a false edge to step past) | done: Oakley crossing sign (157,126) no longer on the road; props check 0 failing |
| N39 | Footprints typed only "residential" are houses up to 600 m2, else apartments; untyped footprints holding a mapped civic place are civic, holding a business are commercial | done: Oakley ("residential","other") 38 -> 0 |
| N40 | With neither lidar nor the orthophoto model, mapped footprints tell roof from pavement in NAIP (aerial_cover `footprint` layer from mapped areas) | done: Raleigh driveways 2 -> 106, walks 0 -> 50, patios 0 -> 112, gates 0 -> 57; held-out OSM sidewalks 0.137 -> 0.423; check 0 failing |
| N41 | Held-out fence comparison reports precision by map source (map length within reach of a withheld line) | done: see U4 |
| N42 | OSM shops holdout (`businesses` compare: withheld shop points inside a map building holding a business) | done: Oakley 1.0 (6), Columbus 1.0 (14) |
| N43 | Decks from lidar (patio cells standing 0.4-3 m, single returns, 1.5 m wide, flat) | rejected with evidence: of 7 Columbus "decks" compared with the orthophoto, the ones looked at were a parked car, a shrub at a tree base and a porch roof; removed (code and def). Decks stay undrawn until a source or model shows them |
| N44 | East Sacramento held-out OSM sidewalks fell 0.513 -> 0.404 after the NAIP pavement classes; missed length lies on grass | done: the median carriageway read was clamped up to 1.5 m when stations ended early (a 1.5 m carriageway then put the drawn sidewalk in the verge; OSM median offset 6.3 m on residential streets). A median outside `half_valid` is now no measurement (the guess stands, ledger "measured carriageway width was outside the plausible range"), and a curb is also found where the cover itself turns from asphalt to a sidewalk-wide concrete band (`class_split`). Held-out sidewalks: East Sacramento 0.404 -> 0.744, Oakley 0.605 -> 0.638, Columbus 0.689 -> 0.689, Raleigh 0.423 -> 0.423. Tried and reverted: not ending a carriageway at a crown (Columbus 0.689 -> 0.625) |
| N45 | Buildings straddling the map edge were dropped when under half their area was inside (Raleigh school, county footprint 180183: 7360 m2 inside of 24641 m2), so giving the county footprints scored below withholding them | done: a building reaching into the square by more than a sliver is kept whole (`building_inside_share` removed). Footprints when given: Raleigh 0.782 -> 0.998, Columbus 0.92 -> 0.947, East Sacramento 0.888 -> 0.993, Oakley 0.965 -> 0.999; withheld found Raleigh 0.875 -> 0.884, Columbus 0.868 -> 0.896, Oakley 0.88 -> 0.89 |
| N46 | Fusion: a matched outline much smaller than the kept one (a canopy, a wing) no longer hands its attributes to the whole (`part_ratio` 0.5; ledger "merged claims that are a part of the kept one") | done: builds, checks unchanged; East Sacramento OSM heights when given 0.0 -> 1.0 (1 building, too few to read) |
| N47 | Raleigh parcels carry land use in `TYPE_USE_DECODE` / `LAND_CLASS_DECODE` and units in `TOTUNITS`; the manifest lists none, so every Raleigh lot had a blank use | done: Raleigh lots with a use 0 -> 175 of 175 (158 "Residential Less Than 10 Acres", 7 HOA, 7 improved acre without a house, 2 exempt, 1 commercial) |
| N48 | Lidar fences: returns over drives and asphalt (car roofs at fence height) excluded from the lot-line detector | rejected with evidence: Oakley lidar fence precision 0.498 -> 0.583 but found 0.245 -> 0.186 (1113 m of correct fence lost); reverted. Of the 1218 m of lidar fence off the city lines, 764 m lies more than 10 m from any city fence, 503 m on grass |
| N49 | Street lights from lidar | evidence: of 61 withheld East Sacramento lights, 47 have 11 or more of the 25 cells within 1 m standing above 4 m (under a crown), 8 show nothing above 3.4 m (post-top lamps below the 5 m pole floor), 6 stand alone. Aerial lidar cannot recover the canopy ones; a street-level source is needed (L5 stays todo) |
| N50 | Viewer draws hipped roofs (`[building] hipped` shapes slope in from the ends at the same pitch; walls and roof split along the ridge, the hips and the middle) | done: Columbus elevated view (cam -30,50,45,-28,30) shows hipped houses with no gaps |
| N51 | Held-out OSM roof shapes (`roofs` compare: same shape, same sloped/flat) | done: runs in all places; only Oakley has any (3) |
| N52 | Orthophoto discovery also uses untiled image services (exportImage in Web Mercator), keeps only pictures (3+ bands of 8-bit pixels; an Ohio DEM service had been chosen), never uses hosts in `not_hosts` (utility.arcgis.com resellers, Esri basemaps), and when nothing has real detail at 0.15 m tries one halving (0.3 m) | done: Oakley now has Ohio OSIP at 0.30 m (held-out sidewalks 0.648 -> 0.691, fences 0.246 -> 0.25, trees 0.511 -> 0.506), Raleigh the city's 2025 imagery at 0.24 m, East Sacramento still none (202 services, none with real detail) |
| N53 | Learnt storey height per class from the place's own stated counts and lidar walls | done: see P19 |
| N54 | Lidar from every index that covers the place: USGS 3DEP (GeoJSON) and NOAA Digital Coast (its live ArcGIS footprint layer, point tiles on AWS); a dataset in any projection is read through its own WKT (pyproj), and datasets are ranked by returns/m² counted over the place from the octree, not over the whole dataset | done: Raleigh had no lidar (3DEP lacks NC); now NOAA 6209 (NC Phase 3, 5.8 returns/m²). Raleigh held out: footprints 0.721 -> 0.887, trees 0.124 -> 0.397, fences 0.016 -> 0.141, street lights 0.0 -> 0.348, sidewalks 0.413 -> 0.40; Oakley and East Sacramento keep their datasets and scores |
| N55 | Canopy crowns: merge later-round slivers into the earlier crown they border | rejected: trees held out fell everywhere (Oakley 0.511 -> 0.47, East Sacramento 0.546 -> 0.537, Columbus 0.387 -> 0.378); reverted |
| N56 | Use the roof/pavement model only where it agrees with mapped footprints | rejected: agreement inside footprints is 0.40 in both Raleigh (where the model failed on the 2025 city imagery) and Oakley (where it helps); it cannot tell them apart. Raleigh's fix was lidar (N54), which keeps footprints it shows standing |
| V1 | Viewer: sun shadows (one shadow map over the map square, 3x3 comparisons) | done: trunks, crowns and houses cast shadows on lawns, walks and roads |
| V2 | Viewer: windows per storey on outer walls (bays, none on party walls, by doors, or on a shop's ground storey); stated as a drawing style in viewer.toml | done: windows follow facade runs (edges turning less than `run_turn`), so curved walls get them too |
| V3 | Viewer: pitched roofs reach past their walls by an overhang, the planes continuing down | done |
| V4 | Terrain: ground elevation from the lidar ground band on a 2 m node grid (averaged over each node's cell), in map.json; the viewer drapes ground things over it and stands buildings (mean ground under the outline, walls down to the lowest), trees and props on it; the street-photo scene does the same and puts the camera on the ground | done, kept as measured ground: street photos are about even with flat ground. Columbus 139 photos (flat / terrain): road 0.938 / 0.919, building 0.76 / 0.734, terrain 0.484 / 0.501, sidewalk map->photo 0.478 / 0.428. Raleigh 869-871 photos: road 0.972 / 0.961, building 0.224 / 0.221 (map->photo 0.114 / 0.121), sidewalk 0.117 / 0.131, terrain 0.283 / 0.308, fence 0.259 / 0.269, sky 0.757 / 0.77. Buildings standing on the lowest ground under them did worse in Columbus (building 0.705) than on the mean (0.729); averaging ground over each node's cell instead of sampling it changed nothing beyond 0.005 |
| N57 | Street photos the service lists but does not deliver (KartaView answered 503 after 75 s for 4 Raleigh photos) are left out and listed in report.json `not_served`, instead of failing the whole check | done: Raleigh compared 869 photos |
| N58 | Crown base from the median lowest return sits high in leaf-on lidar (about 8% of Oakley trees over 6 m have crowns under 2 m deep) | todo: needs an estimator that can be checked without tuning on holdouts |
| N59 | Swimming pools from imagery | todo: OSM maps only 31 pools across all cached tiles, too few to check a detector |
| N60 | Seasonal photos: Raleigh's KartaView photos are from January (leaf-off); the map draws full crowns, so houses seen through bare trees count against building agreement | todo |
| N61 | Understory in woods from lidar returns 0.8-2.5 m under crowns (the photos show vegetation to the ground where the map has lawn under trunks, e.g. the Columbus ravine) | todo: only dense lidar has the returns (Columbus and Oakley about 10-20 per 0.25 m cell under canopy; Raleigh and East Sacramento about 1); needs a coarser cell and a split from low limbs |
| N62 | Roof cells from lidar alone: standing at least 2 m with few multi-return pulses, ahead of the imagery model (the model labels 33% of Raleigh's lidar roofs building on the 2025 winter imagery at its native 0.05 m, less at coarser scales: 0.10 m 22%, 0.24 m 15%) | rejected: Raleigh footprints 0.887 -> 0.888 but trees 0.397 -> 0.364 (given 0.653 -> 0.612), fences 0.141 -> 0.134 (sidewalks 0.40 -> 0.456); Oakley footprints 0.889 -> 0.891; East Sacramento gained a 17 m2 "seen in the imagery" outbuilding 2.8 m2 onto a carriageway (a tall vehicle) |
| N63 | Camera pitch following the ground slope under the vehicle (taken over half a wheelbase) | rejected: Columbus photos worse (building 0.734 -> 0.714, terrain 0.501 -> 0.487, sidewalk map->photo 0.428 -> 0.412); the per-drive pitch fit already carries the mount tilt |
| N64 | Street photos compare road markings: Mapillary Vistas lane-marking classes against the map's markings painted on the scene's ground (dashes left bare), matched within 2 degrees across like poles and signs | done: Columbus 138 photos, nearby 0.246 / 0.311 (photo->map / map->photo) before N65 |
| N65 | Markings followed along the street instead of binned by a fixed offset: the paint wanders up to a metre from a mapped centreline along an edge, which split each line over several 0.2 m bins below the share needed (Raleigh drew no lane, edge or centre line though its 2025 imagery shows them) | done: Columbus markings in photos, nearby 0.246 -> 0.272 photo->map and 0.311 -> 0.322 map->photo (exact 0.146 -> 0.167 / 0.146 -> 0.152); Raleigh draws 41 centre, 20 lane and 15 edge lines (was none); Raleigh photos nearby 0.095 -> 0.133 photo->map and 0.243 -> 0.277 map->photo (exact 0.05 -> 0.075 / 0.107 -> 0.109). Dashed lane lines on 0.24 m imagery are still mostly missed: their contrast (median 37 over the carriageway) is under `white_step` 45 |
| N66 | A stated carriageway width the imagery measures on both sides, adding up to it, stands where the imagery puts it (a mapped centreline is often off the carriageway's middle) | kept: Columbus sidewalks 0.70 -> 0.718 (1 side moved), Oakley 0.70 -> 0.691 (4 sides moved), the rest unchanged. Spring Forest Road in Raleigh is 4 m off in OSM (footprints and lidar sit on the imagery) but its per-station readings stop at lane paint and shadows (0.3-11 m on one side), so it is not moved: reading across lane lines is open |
| N67 | Vegetation in front of houses: where the Columbus map shows building, 38% of those photo pixels are vegetation. Shrubs within `building_gap` (1 m) of a wall are dropped; Columbus has 0.5-3 m lidar returns on 17% of outline samples within 1 m of walls against 12% at 1.5-2 m, Oakley 10-12% at every distance, which foundation plantings and eave or wall returns would both explain | todo: needs a way to tell a shrub from a wall return (multi-return share, imagery greenness) checked off the photos |
| N68 | Test places Livermore, Campbell and San Jose (California), entered by city name through the geocoder as a user would | done: built, checked, verified and photo-checked (Livermore has no KartaView photos); results in PLAN.md |
| N69 | Campbell's first build differed from later ones (259 vs 264 lots, 1464 vs 1438 trees) | closed, not a fault: the first was centred on the geocoder's exact point, later ones on the 4-decimal folder name (a few metres away), so the square and every image request moved; builds of one centre from the cache repeat exactly (two Campbell builds: no observation differs) |
| N70 | Walls beside a street bound its cross-section unless the centreline runs through that building within a sample of the station (before: a building the line touched anywhere was ignored along its whole length) | done: Campbell strip mall (building 13) on a service road 60.2 -> 0.7 m2; the four earlier places keep their check results. Building 74, where OSM's service way runs 1 m inside the county footprint (a drive-through under a canopy), stays a source conflict |
| N71 | One cross-section width per edge: a single protruding wall (Campbell building 13's notch) narrows a 70 m service road to 0.4 m on that side, leaving the strip mall's unit parcels 4 m from the carriageway behind the common parcel that holds the building (Campbell lots failing reach 8 -> 12) | todo: widths that vary along an edge |
| N72 | Storeys from wall height run high downtown: San Jose heights are right (median error 0.74 m over 105 buildings) but storeys are exact on 30% withheld, 55% even with the place's own storey heights learnt (map minus stated: +1 on 12 of 47, +2 on 5); tall ground floors and parapets | todo, partly explained: 199 of San Jose's 225 buildings take a storey count the county states, and those agree with the lidar (median 3.9 m a floor, 6 of 171 under 2.6 m, none over 5 m), so the 'given' mismatch is the county and OSM disagreeing on the same buildings; which one a street view supports is open |
| N73 | Shadowed pavement read as open ground: in Campbell's downtown (0.12 m orthophoto) the street trees' shadows on sidewalks and parking lanes are classed bare (the model says clutter or low vegetation, NDVI is not green); the cross-section then reads them as a verge and draws grass. Of the map's terrain pixels in Campbell's 197 street photos, 43% are road and 31% sidewalk in the photo (terrain map->photo 0.025); San Jose the same: where its photos show sidewalk the map has terrain on 55% | todo: a shadow rule from physics (sun direction from the image date, crowns and buildings from the lidar) rather than a brightness cut |
| N74 | Crowns too large or too solid downtown: where San Jose's 104 street photos show sky, the map has vegetation on 66% (sky photo->map 0.20, vegetation map->photo 0.58) | todo, diagnosed: 36 San Jose 'trees' stand over 40 m (to 81 m): canopy cells on tower roofs beyond the ground footprint (overhangs, parapets; footprints overlap the lidar at a median 0.994, so not misregistration), kept because lidar pulses split there (multi-return >= 0.3) and NAIP (registered to ~6 m) shows the street tree beside them green. Wall-rim rule (standing cells joined to a roof at its heights are the building's) tried three ways, all rejected on the tree holdout (found 0.425 / given 0.795): rim from the roof's 5th percentile with a NAIP-green override 676 trees, still the 81 m ones; without override found 0.102; from the roof's median found 0.269 / given 0.47 (street-tree crowns reach low roofs' heights). The wall excess lies within ~1.5 m of footprints over a flat tree background; next: a rule on that narrow band or on crowns rooted on roofs |
| N79 | Columbus footprints sit a consistent ~1.4 m off the lidar (best shift per building median (+1.0, -1.0) m, overlap 0.944 -> 1.0 for 106 of 208 buildings); San Jose's do not (0.994) | todo: find which of footprints and lidar the orthophoto and street photos side with, then register the other |
| N80 | Raleigh: where the map shows building the photos show vegetation 70% of the time (Columbus 38%). The woods between road and houses are mapped as crowns from the lowest lidar return up: in Raleigh's woods strip that is 15 m (median), with under 2% of canopy cells having any return at 0.8-2.5 m (Columbus 15%), so the houses show under the crowns, while the photos show understory and low limbs down to the ground. The lidar's pulses do not reach under the dense canopy: absence of returns there is not absence of foliage | todo: a source that sees understory (none found yet); a lowest return is a crown base only where pulses reach the ground beside it, which needs a ground-return count band from the lidar script |
| N75 | Pose fit on road and markings taken as one part (paint lies on the road). With road alone, marking pixels counted as not-road on both sides, so the fit was partly aligning the very markings it then scored, and Raleigh, with markings drawn, lost poses | done: Raleigh 794 photos with a pose again (713 with road alone); honest marking agreement (nearby, photo->map / map->photo) Columbus 0.187 / 0.20 (0.272 / 0.322 under the road-alone fit), Raleigh 0.208 / 0.278. N64 and N65's marking numbers were measured under the road-alone fit: the comparison between them holds, the level does not |
| N76 | Verge (between curb and sidewalk) drawn as grass everywhere; downtown it is paved to the curb | done: each verge piece takes the surface most of its visible cover cells show (paved/concrete vs vegetation/bare). Photo sidewalk (photo->map / map->photo): San Jose 0.118/0.482 -> 0.63/0.42, Campbell 0.317/0.344 -> 0.474/0.327, Raleigh 0.139/0.21 -> 0.328/0.258, Columbus 0.443/0.425 -> 0.543/0.36 (Columbus terrain 0.491/0.473 -> 0.373/0.517: its leaf-off orthophoto shows dormant grass that the model calls pavement, N78) |
| N77 | Ground under crowns inside a lot takes the lot's visible majority surface instead of grass | rejected: terrain photo->map Campbell 0.183 -> 0.052, San Jose 0.156 -> 0.08 (lawn under the trees became paving); Columbus and Raleigh unchanged. Reverted |
| N78 | Columbus's leaf-off orthophoto: the model calls dormant grass and conifer shadow 'impervious' before the NAIP (leaf-on) vegetation index is asked | todo: test requiring a low NAIP index for model pavement |

## Y. Synthesis of origin, v13, late edits and current (verify/SYNTHESIS.md)

Every street-photo number in the rows above (U, P, R, S, L, N, V) was measured with the per-photo pose fitted to the map, which is now `photos --fitted`, and the photos that disagreed were dropped (`min_fit_iou`). The fit moves every camera toward the map, so those numbers lean toward the map, including on groups the fit never used (Y3). The audit of the previous session is in verify/audit_previous_session.md.

| # | Task | Status |
|---|---|---|
| Y1 | Every row of the three versions placed in a topic synthesis, with a ranked build list per topic | done: verify/synthesis/syn_G1..G9.md (all inventory rows placed, checked by script per topic); reading coverage 195,405/195,405 lines (verify/synthesis/proof.py); consolidated in verify/SYNTHESIS.md |
| Y2 | G2-15 / G3-08: wall and roof colour from the stated building:colour / roof:colour tags (CSS names and #hex, defs/colours.toml); a stated roof colour is used before the orthophoto mean; the viewer draws a stated wall colour before the material palette; unreadable values are a ledger gap | done: `cargo test reads_hex_and_names`; ledgers after the rebuild: stated wall colours Campbell 1, San Jose 6, Oakley 7, others 0; stated roof colours San Jose 8, Oakley 7, others 0 |
| Y3 | G8-02/03/04: the photo check uses the phone's own position (not the one matched to OSM road lines), compares every photo (no drop by agreement with the map), and leaves out night photos by sun elevation at the photo's UTC time (civil twilight, defs/sun.toml after NOAA) instead of top-band brightness; the per-photo fit is kept only as `--fitted`, written to photos_fitted/ and labelled; the direction of travel is the main axis of the drive's positions (v13 `_travel`, defs/photos.toml [track]); a drive giving every photo one heading (KartaView's 0) states none | done in code, `cargo test noon_and_midnight travel_axis_follows_the_drive`. Night photos now left out: Raleigh 546 of 1292 (the brightness filter had left out 0, so every earlier Raleigh photo number included them), Campbell 58, San Jose 28. Stated heading vs travel axis, no map involved: Columbus median 4.0, p90 14.3 degrees (90 photos; 2 of 4 drives state no heading), San Jose median 3.8, p90 62.1. Columbus, 139 photos, photo->map / map->photo, stated vs fitted: road 0.648/0.817 vs 0.868/0.888, sidewalk 0.322/0.168 vs 0.541/0.357, terrain 0.279/0.258 vs 0.391/0.518, building 0.634/0.351 vs 0.735/0.433, vegetation 0.662/0.685 vs 0.695/0.753, sky 0.798/0.884 vs 0.831/0.872 (the fit raises groups it never used). At the stated pose 53 of 146 photos agree below 0.4 and the old rule would have dropped them |
| Y4 | G8-01: camera direction and pitch from the photo alone (travel axis of the drive by SVD plus the road's vanishing direction in the photo's own segmentation, as v13 align.py), hfov from photo metadata; the stated-pose panels show the raw GPS several metres sideways and the per-drive pitch off, so stated-pose shares are pose error plus map error | todo |
| Y5 | G8-05/08: ground labels projected onto a flat plane under the camera (not the map's terrain), and comparisons with a tolerance derived from the measured pose error (per-column boundaries) | todo |
| Y6 | G8-06: Panoramax as a second keyless photo source (Oakley, East Sacramento and Livermore have no KartaView photos) | todo |
| Y7 | G8-17: tuning places kept apart from test places, and each tuned value records the places it came from | todo |
| Y8 | The photo check runs over 60 s on Raleigh (1282 photos, 225 s with the fit; the stated pose drops the 17x31 per-photo search) | todo: measure after Y4 |
| Y9 | The builder items of verify/SYNTHESIS.md, by rank (G1-16 street surfaces, G1-18/19 curbs, G2-37 open structures, G5-41/42 fence forms, G4 tree geometry, G3-11/12/14 facades, G6-07 poles and wires, G9-17 sun), each measured on holdouts and photos at the stated pose, never tuned on them | todo |

## P-lidar. National lidar outside the US and France (remote_gap.md top-40 #1; source_catalogue.md section 1)

Ported from ORIGIN `crates/area_describer/src/ea_lidar.rs` (EA catalogue, zip per 5 km tile, newest survey), `swiss.rs`
(STAC, newest year per tile, `.las.zip`), `regional.rs` (Scotland S3 listing by OS tile and phase 6..1; AHN sheets),
`de.rs` (NRW 1 km UTM32 names), `lidar/tiled.rs` (whole national tiles). The country tests and tile rules of the old
code are now manifest data; the code has no country.

| # | Task | Status |
|---|---|---|
| PL1 | Adapter `las_tiles` (crates/mapmaker/src/sources/las_tiles.rs): tiles found through a GeoJSON footprint index over the lon/lat box (OGC API Features, STAC with `asset_suffix`, ArcGIS f=geojson, WFS; rel=next pages; newest edition per tile key) or named on a fixed grid in the points' CRS (templates `{x/1000%100:02}`, OS-style `{letters}` from a lettered-square spec) and looked up in a listing (S3 ListObjectsV2, a directory page), editions in preference order. Whole tiles downloaded once to the cache (zips kept; a zipped LAZ member unpacked once beside it). PROJ grid files named in the manifest (`grids`) are fetched and handed to the script (OSTN15 for GB: the fallback Helmert is 2 m off) | done; `cargo test las_tiles` (templates, OS letters NT/TQ/SW/HU) |
| PL2 | tools/ept_raster.py reads plain LAS/LAZ tiles (list line `las<TAB>path<TAB>member<TAB>box`): header bounds test, then 2M-point chunks cut to the native box before reprojection; zips read with zipfile. COPC and EPT lines unchanged (rasters of saint_denis and clintonville byte-identical to the ones the old script wrote) | done |
| PL3 | Manifests (all keyless, provides "lidar"), probed one place each: `lidar_nl` AHN6 1 km LAZ via the AHN bladwijzer OGC API (Utrecht, 2 tiles 413 MB, 17 s, ~20 pts/m2); `lidar_ch` swissSURFACE3D STAC (Bern, 1 tile 120 MB, 12 s, ~12 pts/m2); `lidar_de_nw` NRW 3D-Messdaten 1 km grid + folder listing (Muenster, 1 tile 71 MB, 11 s; NRW's synthetic classes 9/21/26 and noise 18 left out, from Geobasis NRW's Nutzerinformation); `lidar_gb_sc` Scottish Public Sector LiDAR S3 phases 6..1 (Edinburgh, 4 tiles of phase 5, 155 MB, 10 s, 4 pts/m2); `lidar_gb_en` EA National LIDAR Programme catalogue + streamed zip (Harrow, TQ1585 2021 survey, 165 MB zip, 17 s; only ~1.8 pts/m2) | done |
| PL4 | Utrecht end to end (`mapmaker build 52.0907 5.1214 --half 150`), without -> with lidar_nl: building heights measured 0 -> 694 (stated heights the lidar disagrees with 45), roof shapes inferred 302 -> 86 of the buildings (lidar: 154 flat, 171 gabled, 217 hipped, 104 not told), storeys from measured wall height 64 -> 663, terrain flat -> 151x151 nodes from the AHN DTM, trees from crowns 56 -> 204 with 204 crown bases, shrubs 0 -> 91, fences from lidar 0 -> 26, poles 16 and wires 9 seen; footprints dropped as open ground 108 -> 7 (105 kept because the lidar stands them up), buildings 310 -> 376; gaps 10 -> 3; check: buildings on carriageways 33 -> 18 failures, other checks unchanged | done |
| PL5 | AHN outside AHN6 (flown 2025-26; the index's extent is 51.83-53.56 N, so Zeeland, Brabant and Limburg answer nothing): AHN5 is published only as 5 x 6.25 km sheets of several GB, and the TU Delft GeoTiles 1 km subtiles (geotiles.citg.tudelft.nl/AHN5_T) did not answer from here (timeouts) | todo: an AHN5 manifest on GeoTiles (`features` index over the PDOK kaartbladindex is not enough: subtile names are 5x5 per sheet) when the host answers |
| PL6 | Wales: the Welsh Government LiDAR 2020-23 catalogue (datamap.gov.wales WFS) links DSM/DTM GeoTIFFs only, no point clouds; EA's catalogue stops at the border | todo: a DSM/DTM-pair raster adapter would give dtm/dsm/height but not the return bands (multi, first, low, mid) the vegetation and fence concepts read |
| PL7 | Baseline inconsistency met while testing: defs/concepts/terrain.toml has the `sources` list form but the baseline terrain.rs still reads `raster`/`band`; the builds above were run with the old form in a local, uncommitted terrain.toml | note for the merge (main's terrain.rs already reads the list) |
| PL8 | Not ported: 10 m buffer around the square, acquisition dates from GPS time, coverage-ranked mosaicking across editions (a tile key takes one edition whole) | todo (remote_gap rows 125, 176, 190) |

## B. Building parts and building record attributes (remote_gap.md top-40 #9 and #5)

| # | Task | Status |
|---|---|---|
| B1 | Building parts (#9): OSM `building:part` (fetched as `building_part`, read by nothing) becomes `Building.parts` in map.json, each part with its own rings, base, eave, ridge, levels, roof shape/direction, materials, colours, source and inferred list. New concept `building_part` (after `storeys`, defs/concepts/building_part.toml). A part goes to the building it overlaps most (a raised part may overhang). Base: `min_height`, else `building:min_level` x the class storey height (inferred). Top: the stated `height` first, else the lidar top of the part's area minus the smaller parts overlapping it (a tower on or through its podium), else stated storeys x class storey height, else the building's (inferred); stated-vs-lidar disagreements are logged as conflicts (stated kept: parts share walls with taller parts and the lidar's edge cells mix their roofs, e.g. a 4 m wing measured 18 m in San Jose). Roof: stated shape, height or roof:levels, else the building's roof when the part outlines the whole building (fusion part_ratio) and that roof is stated or measured, else flat (inferred). The outline no part covers (opened by 1.5 m) stays a part with the building's own heights, measured in the lidar where possible, so no mapped volume is lost. An element tagged as both the building and a part is the building itself. Parts touching no building are a ledger gap. Ported from area_describer found.rs:355-376 and reconcile.rs:414-419 (origin), build.rs:874-889 (min_height part), client buildings.rs:1237-1359,1613 (draw parts as shells); Simple 3D Buildings rule that the outline is not drawn when parts exist | done: `cargo test parts_keep_their_own_heights`. In the map square: San Jose 124 of 225 buildings drawn as parts (138 parts, 10 outline rests), Oakley 5 of 404 (28 parts, 2 rests), Montpellier and Saint-Denis 0 in the square (ledger over the fetched tiles: Montpellier 32 parts on 9 buildings, Saint-Denis 1). Ledger over fetched tiles, San Jose: 509 parts, heights stated 490, lidar 4, from storeys 7, from the building 9; 51 stated heights the lidar disagrees with by > 2 m; Oakley 181 parts, 164 stated, 13 disagreements, 6 parts outside every outline (a 2024 OSM complex whose outline the older county footprint trims away). Coherence checks and holdout scores unchanged on all four places |
| B2 | Viewer draws a building with parts as its parts (crates/viewer/src/mesh.rs `parts()`): each part through the same `building()` (its roof shape through the same [building.roof_form] table, so a spire is a pyramid or cone) and `windows()` (every ring), raised parts not reaching the ground, doors on the nearest ground-standing part, no window where another part stands against the wall at that window's height (windows() party test now takes the window's head height; the part's own outline is not a party wall since it is not drawn); part roof forms missing from the form table are reported with the building ones | done: before/after shots of San Jose's The 88 (one 73 m slab -> 20 m podium plus 87 m tower), Oakley's Madison Rd complex (one grey slab -> stepped coloured parts), San Jose civic block with hipped and round parts |
| B3 | Building record fields (#5): `year` (OSM start_date or construction_date, BD TOPO date_d_apparition; first four-digit number within building.toml year_valid; unreadable dates a ledger gap), `use` (building:use, BD TOPO usage_1), `units` (building:flats, BD TOPO nombre_de_logements, 0 kept as stated), `levels_underground` (building:levels:underground), `roof_levels` (roof:levels). Stated values only, absent otherwise | done: `cargo test start_dates_read_as_years`. In the map square: Montpellier 637 buildings: year 382, use 543, units 438, roof storeys 25, underground 0; Saint-Denis 355: year 181, use 292, units 198, roof storeys 10; Oakley 404: units 1, roof storeys 2; San Jose 225: none (1 underground and 3 roof storeys in the fetched tiles). Ledger keys "buildings with a stated ..." count over the fetched tiles |
| B4 | Year used directly: storey height learnt per class and construction period (storeys.toml era_starts = INSEE census bands 1919/1946/1971/1991/2006; the earlier versions' sim fronts.rs:41-72 used fixed era storey heights, here each period's is measured) and applied to buildings of a known year with no stated storeys | done: Montpellier learns 10 class-period values (apartments before 1919 3.08 m, 1946-70 2.90 m, from 2006 2.85 m; commercial before 1919 3.42 m), Saint-Denis 5. Applied to 0 buildings in the four places: where BD TOPO gives a year it also gives storeys. Ledger key "storeys counted with the storey height of the building's construction period" |
| B5 | Left: parcel `year_built`/`stories`/`units` (parcels_arcgis.json) onto the lot's main building (needs the lot concept's house choice; TL-1 truth.py:136-152); a `verify` holdout on OSM part heights; part roof shape from the lidar (roof_lidar per part); per-part wall colour in BD TOPO-only places; lidar building parts where no part is mapped (#11/#12 roof planes, roofs.rs two-level buildings); facades and interiors reading year/units/use | todo |
## T. Port: tree species, crown forms and GBIF genus shares (remote_gap #19/#20; rerank V13, V14, FH-16, FH-17)

Ported from ORIGIN `crates/area_describer/src/observations.rs` (genus -> leaf type/cycle), `ecology.rs` (GBIF genus facets), `models/tag_maps.json` (tree_genera) and V13 `crates/client/src/flora/tree.rs` + `assets/data/flora.json` (genus/species/cultivar words -> look; crown envelope, palm, columnar shell), into the current architecture: `defs/flora.toml` (genus/species/cultivar/vernacular tables, keyed by botanical genus), `concepts/tree_name.rs` (name resolution, tested), `concepts/tree.rs`, `sources/gbif.rs` + `sources/gbif_plants.json` (evidence), viewer forms in `defs/viewer.toml [tree.form.*]`.

| # | Task | Status |
|---|---|---|
| T1 | Map trees carry genus, species (botanical when known), leaf_type, leaf_cycle, trunk (diameter from OSM circumference), form, form_from. OSM no longer folds genus/taxon/species:en into one string (genus, common names in 6 languages, cultivar read apart) | done |
| T2 | City inventories: coded-value domains decoded from the layer's own definition (Columbus SP_CODE -> "Maple, Norway"), botanical/genus/common/cultivar fields read apart, attributes from other plausible layers (Cincinnati inventory species onto the county tree centroids). Side effect: Columbus "Vacant Site"/"Stump" records, previously mapped as trees, are now excluded | done: clintonville tree holdout found 0.387 (119 withheld) -> 0.517 (89); oakley 0.506 (1315) -> 0.512 (1374) |
| T3 | Genus/species -> leaf type, leaf cycle, crown form (round, conical, columnar, vase, spreading, weeping, palm) via defs/flora.toml; stated tags win; unknown names listed as a ledger gap | done. The form table was written from the USDA FS / UF-IFAS fact sheets' crown-shape classes but NOT re-read line by line (EDIS refused automated reading): check rows against the sheets |
| T4 | Leaf-off orthophoto now gives the leaf cycle (green = evergreen) instead of calling every green crown needle-leaved (FH-17: broadleaved evergreens) | done |
| T5 | Crown form from the lidar crown profile (volume form factor: cone 1/3, paraboloid 1/2) | tried and dropped: on named trees it does not separate spruces (mean 0.58, n=11) from maples (0.50, n=18) or planes (0.68); the 0.5 m canopy raster does not resolve conifer tips |
| T6 | Unnamed trees: the commonest (form, leaf type) of the named trees around (place facts + OSM evidence square) sharing the observed leaf cycle/type, else of GBIF occurrence records of the flora genera in a 10 km square; form_from local/gbif, counted as inferred; too few -> gap | done |
| T7 | Viewer: each crown a solid of revolution with its form's outline between the measured crown base and top, measured width; palms as trunk + rosette of hanging leaves; stated trunk diameter drawn | done |
| T8 | Inventory DBH and height (units not stated by the layers: inches/feet vs cm/m) | todo |
| T9 | Leaf-off drawing by render date; bark/colour per genus; cards/limbs | todo |

Numbers (trees; form counts; where forms came from), before -> after:
- oakley 2381: before no forms (2266 ellipsoids, 115 cones by leaf); after round 2259, conical 115, vase 7; from genus 36, local 2230, gbif 115. Named 36 (Cincinnati inventory onto centroids).
- clintonville 1054 -> 1052 (vacant sites out): after round 983, conical 62, vase 7; genus 78 (Picea 18, Acer 24, Ulmus 6 ...), local 931, gbif 43. The inventory's spruce row, ellipsoids before, is conical.
- montpellier 946: after round 946 (genus 44 Platanus, local 902). Ortho not leaf-off, so no cycle is observed and the named pool's mode (round deciduous, 1311 of 2972) fills all.
- saint_denis 860: after round 734, columnar 126 (evergreen crowns: the pair columnar+needle is the plurality of named evergreens around, 22 of 74 - weak). No named trees in the square.
- check: unchanged at all four places (only the tree count tested at clintonville). cargo test: 13 mapmaker (2 new), 1 viewer pass.

## Z-HO. Held-out checks ported from the earlier versions (remote_gap.md top-40 #37, #6's baseline, section 12)

Ported the ideas of ORIGIN `tools/eval_describer.py` (roof, storeys, height, material scores; lots PQ; street width),
`tools/lots/score.py` (panoptic quality, boundary F1 at 1 m, homes' lots) and `surface.py`/`compare.py` (per-class
cover agreement, majority baseline) into `crates/mapmaker/src/verify/scores.rs`, configured in `defs/verify.toml`.
Every new comparison reports counts, a confusion where categorical, the split by how the map got its value (stated by
another source / measured in the lidar / counted from the wall height / imagery / the class's value measured around the
place / the class's value in defs), and a trivial baseline beside it (always the commonest withheld class; always the
median withheld value; for lots each block as one lot). No combined score; nothing reads these numbers.

Framework changes: attribute holdouts now also strip the withheld attributes from evidence inside the square (measured
class values could see them before); `until` stops a rebuild after the last concept that changes what is compared
(`build::assemble_until`); the map with every source is built beside the holdouts (rayon::join), so verify takes
12-39 s per place (was 23-48 s); a holdout's `source` is a pattern (`parcels_*` withholds every parcel source:
Saint-Denis has the cadastre twice).

Numbers (2026-12-13, after rebasing on main 265f1b7; map / baseline):
- Roof shape, OSM: Oakley 3/3 exact (always flat 0.67); Montpellier 0.60 exact (always gabled 0.80), sloped/flat
  0.90 (0.90), all 10 measured in the lidar.
- Storeys: Oakley OSM 240, exact 0.675 (always 2: 0.821), within one 1.00; class default 26 at 0.15, counted from the
  wall height 210 at 0.74. Montpellier BD TOPO 439, exact 0.497 (always 4: 0.282), within one 0.918 (0.665).
  Saint-Denis BD TOPO 199, 0.558 (always 2: 0.246), within one 0.854 (0.608).
- Height: Montpellier OSM total 484, median abs error 0.68 m (always the median: 3.0 m); BD TOPO eave 544, 1.51 m
  (3.1 m), bias -1.1 m; lidar-measured 84 at 1.52 m, class-default 16 at 8.5 m. Saint-Denis BD TOPO eave 260, 1.61 m
  (3.3 m).
- Wall material, BD TOPO: Montpellier 0.913 (always stone 0.917); Saint-Denis 0.452 (always stone 0.541): the
  class's measured mode is no better than the majority. OSM wall materials: 1-2 buildings only.
- Roof material, BD TOPO: Montpellier 0.947 (always tile 0.947); Saint-Denis 0.797 (0.824).
- Land cover (OSM areas vs aerial_cover, outside footprints): Clintonville 0.766 (always wood 0.517; paved 0.92, wood
  0.63); Oakley 0.868 (0.698; grass 0.84, paved 0.88); Montpellier 0.376 (always grass 0.544; grass 0.05: read as
  tree, concrete, paved, roof); Saint-Denis 0.393 (0.314; grass 0.37, scrub 0.52, wood 0.32, water 0.00: the cover
  has no water class, 14,700 m2 of 19,400 read unknown).
- Lots (all parcels withheld; PQ / boundary F1 at 1 m; blocks as lots): Clintonville 0.307 / 0.289 (0.033 / 0.142),
  Oakley 0.323 / 0.313 (0.000 / 0.111), Montpellier 0.052 / 0.112 (0.014 / 0.241), Saint-Denis 0.059 / 0.141
  (0.007 / 0.124). With parcels given: PQ 0.90-0.97 (the comparison's own ceiling).
- Street width, OSM: only Montpellier states widths here (4 roads): median abs error 1.2 m, equal to both baselines.

Left: no assessor/CAMA wall source for the US test places (Franklin and Hamilton counties are not in ORIGIN
counties.json; item #6 first step, adding CAMA fields to parcels, not done), so US material holdouts have 0-2
buildings; no land-cover raster source (CoSIA, C-CAP) yet, OSM areas only; sidewalk presence/width holdout not added.
Found on the way: `lot` reclassing a building (apply_class) after `roof`/`storeys` resets its levels and height to
class values and drops its roof height (ridge = eave).
## G. Port: the no-geography / no-magic-number test (remote_gap #36)

Idea from ORIGIN `crates/mapgen/tests/no_geo_logic.rs` (forbidden tokens, `m.country` fields, `"US" | "CA"` match arms), widened to the design rules in PLAN.md. Scanner `crates/mapmaker/tests/geo_scan/mod.rs` (comments, doc comments, Python docstrings and `#[cfg(test)]` modules are not read; defs/ and sources/ are data and never scanned). Geographic words come from defs: `defs/sites.toml` countries (names, ADM0_A3) and admin-1 values, `defs/places.toml` place ids and cities, plus ISO alpha-2 codes and US state names listed in the scanner.

| # | Task | Status |
|---|---|---|
| G1 | `cargo test --release -p mapmaker --test no_geo_logic`: in crates/mapmaker/src and tools/*.py, fails on a country/state/region/test-place name in a string or identifier, a country-code literal or `in_us`-style identifier, a country/region/state field compared with a literal (`==`, `match`, Python `in`), a lat/lon-shaped literal (3+ decimals, 1-180); in crates/mapmaker/src/concepts also any numeric literal other than 0, 1, 2, 3, 4, 0.0, 0.5, 1.0, 2.0 unless in the commented allowlist (stale entries fail too). A second test checks that the scanner catches each kind and ignores comments/docs | done |
| G2 | `cargo test --release -p viewer --test no_geo_logic`: same scanner on crates/viewer/src with numbers on; allowlist: degrees, 8-bit 255, sRGB curve (IEC 61966-2-1), look-at guard 0.99, hydraulic width 4 x area / perimeter | done |
| G3 | Fixes: tools/dev.py macro region from defs/sites.toml units (was two country lists in code); ledger example counts via `core::ledger::examples` + `defs/ledger.toml` (was `take(10)` in building, roof, building_part); crossing street-beside offset 1.5 -> `defs/concepts/marking.toml beside_offset` | done: clintonville ledger (inferred, observed, gaps, params) identical before/after, check unchanged (1 of 10 fails, as before) |
| G4 | Left (allowlisted as NOT FIXED, tree.rs is edited elsewhere): tree.rs `ordered()` `* 1000.0` (use f64::total_cmp), tree.rs `take(12)` in a ledger gap (use ledger::examples). Outside concepts (not enforced): verify/heldout.rs `e < 1.5` storeys-within-one threshold, verify/photos.rs `fov >= 359.0` panorama test and `[255, 0, 255]` colour fallback, photos.rs `take(5)` stderr lines | todo |
## F. Fences, walls and hedges as they are (remote_gap #14, #22; rerank G5-42, G5-30/FH-15, G5-41, R14, G9-04)

Ported from ORIGIN `crates/client/src/fences.rs` (form builders: posts, rails, bars, pickets, chain sheet, plinth with coping, hedge, guard rail, jersey), `sim/src/map/fence.rs` (forms and materials), `area_describer/src/observations.rs` (fence_type to form), `build.rs` classify, `mapgen/src/import.rs` + `reconcile.rs` (barrier attributes per source), `lidar/features.rs` judge() (hedge = vegetation returns); V13 `area/src/lib.rs` Barrier with optional material/form and a base (plinth), `real.rs` lidar lot barriers (hedge by vegetation share, else unknown).

| # | Task | Status |
|---|---|---|
| F1 | Barrier form (picket, panel, chain_link, railing, rail, wall, hedge, guard_rail, jersey; from the lidar only: open / solid / hedge) and material read from the source's own words (OSM barrier, fence_type, material, wall; city layers' type text and layer names), vocabulary in defs/concepts/barrier.toml with the OSM wiki and layer values cited; no default: an untyped line is kind `barrier`, form and material `unknown`, counted as gaps | done |
| F2 | The lidar per barrier: height (tallest standing cell 0.5-3 m, so crowns and roofs do not count), thickness (run of standing cells across the line), see-through share (ground returns on the line against open ground beside it), classified-vegetation share of the mid band (new raster bands ground, mid_veg, prof0-6 in tools/ept_raster.py), plinth from the vertical return profile (dense low band with sparse returns above). Open >= 0.8, solid <= 0.35, between stays unknown | done: `cargo test forms_from_lidar` |
| F3 | Imagery: a hedge where the survey has no vegetation class (Ohio 3DEP: classes 1, 2, 7 only) and the aerial cover along the line is vegetation >= 0.7 | done |
| F4 | Fusion per attribute with the source of each recorded (`attr_src`): stated before measured before inferred; lidar/imagery foliage on a stated non-hedge is a ledger conflict; heights from the place's tagged median or the def's default are counted as inferred (they were silent before) | done |
| F5 | Viewer draws each form (crates/viewer/src/mesh/fence.rs; dimensions in defs/viewer.toml [barrier.form.*] with standards cited), colour by material (unknown is neutral grey), railings on a plinth, gate spans | done |
| F6 | Colour tags (barrier colour) | todo |
| F7 | Attribute transfer from a covering line when fusion drops a part match (ORIGIN reconcile.rs) | todo |
| F8 | Most lidar-only lines stay form unknown (see-through between 0.35 and 0.8): needs a better see-through measure (per-return, not per-cell) | todo |
| F9 | Plinth candidates in surveys without a vegetation class may be shrubs under a fence (Oakley 3) | todo: check against photos |
| F10 | Photo check (defs/photos.toml [scene.barrier]) maps by kind; kind `barrier` (untyped, unknown form) is ignored there; hedges by form are mapped as kind hedge | todo: map by form |
| F11 | The barrier bands for the `las_tiles` manifests too (after the rebase onto the national-lidar adapter): the same script and band list; vegetation classes as each publisher documents them (swissSURFACE3D 3; EA and Scotland ASPRS 3-5; AHN and NRW have no vegetation class, so hedges there come from imagery) | done in the manifests; not built on a place there |

After the rebase onto main (265f1b7), rebuilt from the same cache: Clintonville 196 barriers: unknown 107, hedge 44, solid 26, open 16, chain_link 2, wall 1; Montpellier 136: unknown 53, wall 42, hedge 15, solid 12, open 9, railing 4, open on a plinth 1. The totals and the canopy hedges (Clintonville 26 -> 4) changed with main itself (main alone: 196 and 136 barriers, 4 canopy hedges); the forms of the lines both have are as in the table above. `mapmaker check` identical to main alone on both.

Numbers (before = this branch's baseline commit 3b531ed, after = this section's commits; same cache):

| Place | Barriers | Before (material as drawn) | After by form |
|---|---|---|---|
| Clintonville | 214 | wood 185, hedge 26, chain_link 2, brick 1 | unknown 108 (1647 m), hedge 61, solid 25, open 17, chain_link 2 (574 m), wall 1 |
| Oakley | 545 | wood 534, hedge 10, stone 1 | unknown 424 (8463 m), open 58, solid 36, hedge 23, open on a plinth 3, wall 1 |
| Saint-Denis | 206 | railing 204 (the place's mode), stone 1, wall 1 | hedge 84, unknown 77, solid 27, open 11, railing 3, wall 2, open on a plinth 2 |
| Montpellier | 134 | railing 89, brick 37 (default), stone 5, bars 2, metal 1 | unknown 51, wall 42, hedge 15, solid 12, open 9, railing 4, open on a plinth 1 |

Ledger: new gaps (barrier kind / form / material unknown) Oakley 111 / 424 / 522 of 545, Montpellier 60 / 51 / 116 of 134; heights inferred (place median or default) Oakley 238, Montpellier 31; conflicts Oakley 524 -> 532 (8 city-layer fences under foliage), Montpellier 1988 -> 1990; gates on barriers Saint-Denis 49 -> 40, Montpellier 52 -> 50 (lidar lines that are hedges are not gated), Clintonville and Oakley unchanged. `mapmaker check`: identical on all four places. Holdouts: identical (Oakley city fences found 0.25 -> 0.25). `cargo test --release -p mapmaker`: 14 passed.
## X. Street cross-section as observed (remote_gap #15, #24, #25, #28; rerank FH-6, FH-11, FH-13, FH-18, M15; G1-18/19)

Ported from ORIGIN area_describer/src/curbs.rs (carriageway edge from kerb lines and carriageway areas, sampled at stations across the street) and found.rs (kerb kinds), ORIGIN observations.rs parking() (parking:lane / parking:both, old and current schemes), V13 build.rs osm_road_tags / osm_reverse (cycleway sides, oneway=-1), V13 sim/map/ground.rs (dropped kerbs and their ramps), and the earlier rail drawing of remote_gap #28. Not ported: mapgen parking.rs random cars.

| # | Task | Status |
|---|---|---|
| X1 | Kerb lines (barrier=kerb) and area:highway carriageway polygons give the carriageway edge per side; such a side is never cut back to a wall (FH-11), disagreement with the tagged width is a ledger conflict | done: street_profile.rs from_kerbs(). Montpellier 5 kerb lines, 1 side from a mapped kerb; no area:highway carriageways in the four test places |
| X2 | Stated widths (`width`, lanes) bounded by an observed wall are now a ledger conflict (they had been cut silently); keeping them uncut made check worse (San Jose buildings 3 -> 10), so the bound stays | done: conflicts Saint-Denis 5, Montpellier 10, San Jose 4 |
| X3 | Curb height measured from kerb:height (median, valid 0.08-0.30 m, AASHTO / NF P98-340), default 0.15 m; kerb nodes and crossing kerb=lowered|flush|raised lower or raise the curb; crossings that state no kerb take lowered when most stated ones are lowered (inferred, counted); drive cuts stay | done: curb pieces 104/86/117/105 -> 291/360/192/288 (SD/MTP/CLV/SJ, now densified along curb outlines), lowered 131/165/90/135 of which inferred 41/25/17/62 |
| X4 | Sidewalk, verge and cycle track raised by the curb height (Surface.lift), with ramps at lowered curbs and level aprons at drives | done: raised area 45,265 / 45,480 / 36,270 / 183,098 m2 |
| X5 | oneway=-1 ways turned round with their side tags; cycleway:both kept on one-way streets; cycleway:left/right/both widths; tracks drawn beside the curb | done: San Jose 1 reversed way; cycle tracks SD 11, MTP 10, SJ 14 sides; San Jose markings tested 757 -> 872 |
| X6 | parking:left/right/both (and parking:lane:*) drawn: lanes inside the carriageway, street_side bays beside it, amenity=parking_space polygons | done: parking lanes MTP 9 / SJ 104 sides, bays MTP 30 / SJ 2, spaces SD 3 / SJ 2; 7 MTP sides too narrow for a stated lane (gap) |
| X7 | Refuge islands at crossing:island=yes on two-way edges (size inferred, flagged) | done in code; 0 in the four places (the tagged islands sit on one-way edges: gap) |
| X8 | highway=pedestrian (and living_street with no stated carriageway) is a street of zero lanes: walking surface wall to wall, surface per tag else the place's usual one (inferred), width from width tag / imagery paved run / class value, bounded by observed walls, bounds blocks | done: Montpellier Cours Gambetta, Avenue Georges Clemenceau, Grand Rue Jean Moulin now streets; pedestrian width measured 4.0 m (7 samples); 34 pieces given the usual surface |
| X9 | Rails (railway=tram, light_rail, rail, narrow_gauge at ground level) drawn as rails, gauge from tag else 1.435 m inferred, in_street flagged | done: rail pieces SD 12, MTP 29 (13 in a street), SJ 2 |
| X10 | Check counts pedestrian streets as walking surface, not carriageway (verify/coherence.rs): props, trees and buildings beside a pedestrian street are not "on the carriageway" | done |

Check failures before -> after: Saint-Denis 4 -> 4, Montpellier 3 -> 3, Clintonville 1 -> 1, San Jose 3 -> 3 (no listed failure added). Holdout "OSM sidewalks" found: Saint-Denis 0.743 -> 0.718 (missed on cycle_track 24 m, sett 24 m), Montpellier 0.889 -> 0.862 (the pedestrian streets now carry the withheld footways as asphalt shared surface), Clintonville 0.719 -> 0.718, San Jose 0.543 -> 0.56. Other holdouts unchanged or within 0.01.

Left: M29 continuous footways (footway=sidewalk crossing a side street at sidewalk level); inferred lane count on one-way streets (Montpellier Rue Saint-Denis: 2 lanes inferred on a one-way street put three bicycle stands on its carriageway); 9 Montpellier centrelines through BD TOPO footprints (source conflict, not width); parking aisles; per-curb sidewalk lift where kerb:height varies along a block; islands on one-way edges; city curb and sidewalk datasets as observations.

## R. Rotation findings (main, after the merges)

- R1 (done) Lot reclassing no longer resets measured values: `building::reclass` re-guesses only
  what was still guessed from the old class (levels, eave, wall and roof material, roof shape) and
  keeps a roof's height above the walls. Before, `apply_class` ran after `building_height`, `roof`
  and `storeys` and set eave = ridge with class levels (found by the holdout section Z-HO).
  Oakley storeys exact 0.675 -> 0.671 (4 buildings reclassed there; the change matters where many are).
- R2 (open, a convention, not tuned) Oakley: 44 of 207 houses count 1 storey from measured walls of
  4.1-4.9 m under steep measured roofs (hipped 4.2 m walls, 10.8 m ridge), where OSM states 2. These
  are houses whose upper floor is partly in the roof; OSM `building:levels` excludes roof levels by
  definition, US mappers often count them. Count roof storeys from the measured roof volume
  (roof:levels) instead of moving the storey height toward the holdout.

## SRC. Region sources brought into the build (sources_draft benelux_fr, uk_ie_nordic, south_central, other)

Manifests probed by the four region agents (D:\urban_life\sources_draft\*\REPORT.md) copied into sources/ (236 kept of 311),
each with `countries` (Natural Earth ADM0_A3); the live national ones got `countries` too (DEU, AUT, CHE (+LIE for
swissSURFACE3D and SWISSIMAGE), NLD, GBR, USA (+PRI for 3DEP), naip USA). Code and defs changes:

| # | Change | State |
|---|---|---|
| SRC1 | Coverage-box workarounds (173/115/70/52 0.05-degree cells) replaced by one box + `countries`: ortho_es_pnoa, dem_es_idee_mdt, ortho_pl_gugik, dem_pl_gugik_nmt, ortho_ee_maaamet, ortho_cz_cuzk, dem_cz_cuzk | done |
| SRC2 | Surface+ground rasters provide `dem`, not `lidar` (no return bands): dem_nl_ahn4 (was lidar_nl_ahn), dem_be_flanders_dhmv, dem_ca_ontario, dem_cz_cuzk, dem_fr_lidarhd, dem_fr_rgealti_mnscorrel, dem_dk_copenhagen, dem_no_nhm; DTM-only dem_es_idee_mdt, dem_pl_gugik_nmt. Terrain reads lidar then dem (unchanged). Point-cloud lidar (lidar_nl, lidar_de_nw, lidar_ch, lidar_gb_*) kept alongside | done |
| SRC3 | Rasters of one name: the higher `priority` is kept, then the finest pixels (sources/mod.rs). National dem manifests priority 10 over terrain_terrarium 0: at Madrid the 5 m MDT05 was dropped for the 3.6 m-pixel global mosaic before (finest-only rule) | done; Madrid terrain from dem/dtm 5.0 m |
| SRC4 | building_height takes an ordered `from` list (defs/concepts/building_height.toml): lidar/height with crowns left out by `multi`, then dem/height (surface minus terrain, no vegetation band, counted apart in the ledger as "building heights measured in dem.height (no vegetation band: ...)"); building_part measures in the same raster. canopy and the other lidar concepts skip a place with no `lidar` (none fails) | done |
| SRC5 | Feature rules: `derive` = attribute from two numbers, `["-", a, b]` (difference) or `["*", field, k]` (scale, e.g. cm -> m); unit test in manifest.rs. Used by buildings_nl_3dbag (height = b3_h_70p - b3_h_maaiveld) and buildings_at_vienna (eave_height = O_KOTE - HOEHE_DGM) | done |
| SRC6 | wms adapter `fill_nearest` + `fill_max_m`: no-data of a terrain band takes the nearest pixel with data within a distance (as tools/ept_raster.py fills lidar dtm holes), count in the ledger note; used by dem_nl_ahn4 (no ground under buildings and water) and dem_dk_copenhagen (harbour: 236 884 px at Copenhagen), 150 m. Copenhagen failed the terrain before (3490 of 63001 nodes in holes) | done |
| SRC7 | Place country: a centre in no outline takes the nearest outline within 2 km (defs/countries.toml near_m: 1:10m x 0.2 mm); central Copenhagen is 140 m outside Natural Earth's Denmark, so every DNK source was out of coverage | done |
| SRC8 | sources/ortho.json max_tiles 500 -> 1100: zoom 20 is needed north of ~48 N for 0.15 m, Dublin needed 552 tiles and failed | done |
| SRC9 | float32-max nodata written as 3.402823466385289e38 (dem_nl_ahn4) | done |

Builds (`mapmaker build LAT LON`, half 250, MAPMAKER_CACHE shared; first time includes first fetches; several first
attempts failed on Nominatim 629 / Overpass 429-504 / OSM API 429 while other agents queried the same hosts, then
passed on rerun from cache). "national" = sources naming the place's country that ran / gave data; no source of
another country ran at any place (every other national manifest out_of_coverage).

| place | country | national ran / gave | first build (s) | passing build (s) | building heights measured | notes |
|---|---|---|---|---|---|---|
| Utrecht | NLD | 27 / 24 | 153.7 | 153.7 | 1358 lidar | 3D BAG 4273 (heights derived), BAG 4378, BGT 21 layers, BRK 4705, AHN4 dem + AHN6 lidar |
| Brussels | BEL | 16 / 7 | 144.9 | 144.9 | 1316 dem | UrbIS buildings/parcels/streets, Bruxelles-Ville trees, Flanders+NGI ortho, DHMV dem |
| Gent | BEL | 13 / 13 | 97.6 (Nominatim) | 105.9 | 1269 dem | GRB 9 layers, Gent trees 794 |
| Luxembourg | LUX | 3 / 3 | 97.5 | 97.5 | - | buildings 1103, parcels 1482, ortho 0.15 m |
| Edinburgh | GBR | 3 / 3 | 97.6 | 97.6 | 256 lidar | Edinburgh trees 458, bus stops 35, lidar_gb_sc |
| London | GBR | 2 / 2 | 98.6 (EA 429) | 13.2 | 313 lidar | after dem_gb_england / trees_gb_ea_vom were left out |
| Dublin | IRL | 5 / 4 | 82.3 (ortho tiles) | 75.5 | - | buildings 1944, parcels 858, Dublin lamps 1178 |
| Copenhagen | DNK | 8 / 8 | 72.1 | 7.6 | 425 dem | after SRC6/SRC7 |
| Oslo | NOR | 1 / 1 | 55.1 (WCS 502) | 9.7 | 396 dem | dem_no_nhm only |
| Helsinki | FIN | 11 / 11 | 110.6 (Overpass) | 67.0 | - | city + HSY buildings, YLRE furniture 2323, trees 702 |
| Madrid | ESP | 2 / 2 | 41.7 (defs error, mine) | 12.2 | - | PNOA ortho 0.227 m, MDT05 5 m |
| Lisboa | PRT | 3 / 2 | 113.9 | 113.9 | - | COS2025 land use 269, DGT ortho 0.25 m; cadastre has no geometry there |
| Milano | ITA | 8 / 4 | 91.2 | 91.2 | - | Lombardia DBTR 504, ortho 0.20 m + PCN |
| Warszawa | POL | 5 / 5 | 99.9 (Nominatim) | 37.7 | - | EGiB buildings 547, parcels 794, NMT dem 1 m, ortho 0.183 m |
| Praha | CZE | 5 / 5 | 103.2 (Nominatim) | 32.8 | 530 dem | RUIAN buildings 1317, parcels 2153, CUZK ortho + dem |
| Tallinn | EST | 7 / 7 | 73.8 (Overpass) | 55.4 | - | ETAK buildings 513, barriers, trees, parcels 559, ortho 0.30 m |
| Toronto | CAN | 11 / 11 | 91.9 (Nominatim) | 31.4 | 350 dem | city buildings 2175 with heights, 3 tree layers, poles 1479, Ontario + Toronto ortho |
| Sydney | AUS | 3 / 3 | 94.2 (Overpass) | 88.5 | - | NSW ortho 0.124 m, parcels 673, trees 1620 |
| Auckland | NZL | 3 / 3 | 70.4 (Nominatim) | 58.7 | - | LINZ buildings 426, parcels 714 |
| Tel Aviv | ISR | 6 / 6 | 98.5 | 98.5 | - | buildings 1663, parcels 2189, trees 1555, lamps 2070, hydrants 198, ortho |
| Tokyo | JPN | 3 / 2 | 76.3 (Nominatim) | 13.3 | - | GSI buildings 859, GSI ortho 0.485 m; MOJ parcels none at Marunouchi |
| Saint-Denis | FRA | 19 / 14 | 68.0 | 68.0 | 480 lidar | BD TOPO layers, LiDAR HD + RGE ALTI dem |
| Montpellier | FRA | 19 / 11 | 170 (timeout) | 25.4 | 885 lidar | |
| Clintonville | USA | 2 / 2 | 12.2 | 12.2 | 284 lidar | no foreign source |

Left out (not in sources/), with the reason:
- Licence not stated by the publisher or terms not read (the drafts say so): trees_jp_tokyo (re-host without terms),
  trees_au_adelaide, trees_au_perth, trees_nz_thames_coromandel; Antwerpen trees_be_antwerpen,
  furniture_be_antwerpen_{parken,verkeerslichten,zitmeubilair} (terms read 2026-12-13: the tree layer states only
  "use as reference", the city's other layers "Copyright Stad Antwerpen" with a Word terms file, no open licence);
  Rotterdam trees/signs/street lights/fences (services state nothing, terms not found); 58 Canadian layers (Appendix E and extras)
  whose drafts say "the layer states no licence" (Halifax, Fredericton, Oakville, Sarnia bus stops; PEI guard rails;
  Greater Vernon, North Cowichan, Victoria hydrants; 9 manhole, 13 storm-inlet, 8 street-light layers; 4 retaining-wall
  layers; Woolwich sidewalks; Abbotsford, Kitchener, London-sample signs; Edmonton cabinets; 9 tree layers; Vancouver
  benches; Lake Country ortho); Oxford University buildings and parking, Edinburgh University shuttle stops.
- Fails at a normal place inside its coverage: dem_gb_england and trees_gb_ea_vom (environment.data.gov.uk WCS answers
  429 "too many requests" to every GetCoverage from here, all day; never probed), which would fail every England build.
- Not ported by the region agents (adapters needed): see each REPORT.md (GML WFS for Catastro/AdE/Toscana, COG+STAC
  for LINZ/HRDEM, plain LAZ indexes, 3D Tiles, ...).

Open:
- Toronto: 138 of 350 stated heights (buildings_arcgis, city massing) differ from dem_ca_ontario's surface-minus-ground by
  more than 2 m, measured lower (median of the conflicts 5.4 m); check the Ontario DSM against the massing's height
  definition before trusting either.
- Calgary '3D Buildings - Citywide' (roof and ground altitudes) can now use `derive`; its service was not found among the
  city's ArcGIS services (likely data.calgary.ca only).
- trees_fr_lyon / trees_fr_paris girth in cm: `derive ["*", field, 0.01]` would give circumference, but Paris writes 0 for
  unknown and no concept reads circumference yet.
- The us folder was not touched (another agent).
- R3 (done) Photo check: photos taken on a bridge deck (inside a mapped bridge, or nearest a bridge
  street) are left out and counted: the map gives no deck height, so the scene put the camera under
  the deck. Saint-Denis Panoramax (A1 viaduct drives): building 0.10/0.23 -> 0.20/0.50, sky
  0.71/0.52 -> 0.77/0.76 (map side / photo side). Next: deck heights (lidar DSM along bridge
  streets) so these photos can be used.
- R4 (open) Photo check fits pitch and field of view per drive but not roll: hand-held and bike
  cameras tilted 10-20 degrees (Saint-Denis drive b897b870, pose agreement 0.09) score near 0
  whatever the map. Fit roll per drive like pitch.
- R5 (done) Photo check runtime: services run at once, each in its own pool of per-host threads,
  with a 60 s fetch budget (defs/photos.toml); KartaView capped at 60 photos per run (its CDN takes
  17-60 s a photo and fails about 1 in 3). Saint-Denis photos 170 s+ (timed out) -> 93-105 s.

## A. Source adapters the region porting agents needed most (sources_draft/*/REPORT.md "Adapters most needed")

Two new adapters in crates/mapmaker/src/sources (no earlier code ported: ORIGIN de.rs/fetch.py read ALKIS/Catastro
with fixed UTM formulas and per-country code; here every service is a manifest). Probes at 250 m half-size, 2026-12-13.

| # | Task | Status |
|---|---|---|
| A1 | `gml_wfs` (gml.rs, gml/xml.rs, gml/reproject.rs): WFS 1.x/2.0 GetFeature over a box, GML 2/3.1/3.2 (Point, LineString, Curve, Ring, Polygon, Surface/PolygonPatch, Multi*, Composite*), any EPSG CRS (srsName checked against the manifest) reprojected through PROJ (tools/reproject.py, pyproj); box placeholders in the service's CRS; properties as dotted local-name fields (`path@attr`, `path[2]`); `Manifest::apply` rules; paging by COUNT/STARTINDEX or a numberMatched check (no silent cap); request headers, per-service connection limit, answer time; ISO-8859-1 answers | done |
| A2 | `stac_cog` (stac.rs, tools/cog_raster.py): COG files from a STAC API search (newest edition per tile), a static STAC catalogue (collections by extent, items by bbox) or a fixed grid in any EPSG CRS; windowed HTTP-range reads warped to the map's Mercator grid (GDAL via rasterio), newest file first, older ones fill gaps; bands named per layer, `difference` band | done |
| A3 | Manifests (GML): buildings_es_catastro (+ _parts storeys, parcels_es_catastro), parcels_it_agenzia_entrate, buildings_it_toscana_volumes, buildings/parcels_de_{sn,th,he,st,mv,ni}_alkis (TH older schema: rules on function text; others take the RP rules) | done |
| A4 | Manifests (COG, provide "dem"): dem_ch_swisstopo (swissSURFACE3D raster + swissALTI3D 0.5 m), dem_ca_hrdem (hrdem-lidar), dem_nz_linz (nz-elevation static catalogue), dem_at_bev_als (50 km EPSG:3035 grid) | done |
| A5 | LINZ imagery (nz-imagery): 909 collections, 150 MB of collection documents with item links but no item boxes; urban 7.5 cm surveys hold tens of thousands of items. Needs the item names' map-sheet grid (LINZ topo-imagery tile_index.py: 24x36 km sheets with missing row codes) as data, or an index | todo |
| A6 | Toscana units' eave height (uv_av) is claimed as `eave_height` on `building_part`, which the part concept does not read (it reads height/levels): the parts come in (1889 at Florence) without their heights until the concept reads eave_height | todo (concept) |
| A7 | Arc segments (gml:Arc in TH parcels, 67 at Erfurt) are read as their three control points, counted in the ledger note | todo |

Probes: Catastro Madrid 813 buildings (year, use, dwellings, type), 2828 parts (storeys), 426 parcels; AdE Rome 272
parcels; Toscana Florence 1229 units (eave height); ALKIS buildings/parcels Dresden 81/204, Erfurt 830 (744 with
storeys)/661, Wiesbaden 755/298, Magdeburg 253/344, Schwerin 566/556, Hannover 399/444. Rasters (dsm/dtm/height p50):
Bern 542/538/9.0 m (0.5 m), Vienna 191/171/20.5 m, Toronto 101/90/10.9 m, Auckland 34.7/22.2/10.7 m (1 m).
Builds (timeout 170): Madrid 102 s (424 buildings; Catastro is slow: ~50-90 s a request, two connections at most),
Florence 10 s, Erfurt 99 s, Bern 43 s, Vienna 46 s, Toronto 12 s, Auckland 11 s (first LINZ fetch 140 s: 4101 item
documents, now cached). Toronto needed naip.json set aside (NAIP has no `countries`, times out in Canada) and Vienna
roads_at_vienna_kerbs.json (WFS answered non-JSON) - neither is a source of this branch.
Check: Erfurt with/without the TH ALKIS sources fails the same 5 checks; lots reaching a street 9/240 -> 36/462 failed
(registered parcels include inner-block parcels). Terrain at Toronto/Auckland/Bern/Vienna now from the 1 m/0.5 m dem.
