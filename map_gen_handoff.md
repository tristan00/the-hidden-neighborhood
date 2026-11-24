# Map generation handoff

Starting point for the next agent working on `crates/mapgen` in this repo (formerly `pest_heist`, now `urban_life`).
Written 2026-11-22 from the earlier coordinator session that scoped the work (2026-11-17) and from the code as it
stands at `5c46c31`.

**Status: scoped, never started.** The request below was written for a planned "run 20" of the multi-agent harness.
The user later said not to start run 20, so none of it is implemented. The harness folders it was saved in
(`D:\harness_work\planner_eval\`, `D:\harness_work\workspaces\run_18\`) no longer exist. This file is now the only
copy of the request.

---

## 1. The assignment (approved request text, verbatim)

> Iterate on the pest game's map generation, starting from the previous run's code. Maps match the real neighbourhood
> wherever free data can show it, believable detail is generated where it cannot, and both are tested in the sandbox:
> how the maps look and how animals move through them.
>
> - Use free sources that need no key. Evaluate each source for how hard it is to get and process against the detail it
>   adds that no easier source gives, and use the ones that are worth it. The neighborhood-intel tool in reference/ is a
>   reference for sources and methods; everything the game uses is reimplemented in Rust.
> - US neighbourhoods come first and use every source available there, such as LiDAR and aerial imagery. Elsewhere,
>   maps are built from the sources that cover that place, with more generated detail.
> - What the data shows is placed where it really is. Back yards must match the real place: structures (sheds,
>   greenhouses, garages, decks, patios and paving), growing things (vegetable and raised beds, lawns, flower beds,
>   hedges and trees), water (pools, ponds and hot tubs), and play and clutter (trampolines, play sets, compost heaps,
>   bins, woodpiles and parked cars). If aerial imagery shows a raised vegetable bed, the map has that bed in that place.
> - Buildings and roofs (height, storeys, roof shape and slope), front yards (driveways, lawns, front fences and walls,
>   porches and trees), streets (road and sidewalk widths, street trees, kerbs and where cars park) and lot lines also
>   match the real place, so each yard has its real size and shape and fences sit on real lot lines. Perfect coverage
>   is not required; generation fills in what the data does not show.
> - Every building has a generic interior generated from its outline and storeys: rooms and floors with stairs, inner
>   doors and windows; furniture and food where people keep it; hidden spaces such as wall voids, gaps under floors,
>   crawlspaces, basements, attics and ducts; and ways in from outside, such as cat flaps, open windows, vents, gaps
>   under doors and holes where pipes enter.
> - Generation adds game routes to real fences and walls, such as holes, gaps, loose boards and climbable pipes,
>   neither too often nor too rarely. What an animal can use depends on its size: a mouse finds a gap in almost every
>   fence, while a fat raccoon finds one only now and then and relies more on climbing spots, hedges and gates.
> - Test map generation in the sandbox on several US suburbs of different kinds. For each, show every generated back
>   yard from above next to the aerial photo of the same place, so each bed, shed and pool can be matched by eye.
> - Test how animals of different sizes move through the generated maps, and iterate on how the new places look so
>   they fit the game's style, including how animals look climbing trees and moving through interiors.

### Decisions behind it (the user's answers when this was scoped)

| Question | Decision |
|---|---|
| Coverage | **US first.** Elsewhere: whatever sources cover the place, plus more generation. |
| When data is fetched/processed | During map generation (when the player picks an area), cached. Heavy models are optional: each source is judged on cost to get it vs. detail it adds that cheaper sources can't. |
| Generation time budget | No fixed limit. No 120 s cap on test runs either (deliberately dropped; the plan evaluator judges test cost). |
| Which buildings get interiors | **Every building.** |
| Interior contents | All of: rooms/floors/stairs/doors/windows, furniture and food, hidden spaces, ways in. |
| Local style of generated content | **Generic** for interiors. The user then added that **back yards are "incredibly important to get right"**: a raised bed visible in aerial imagery must be that bed, not a generic one. |
| Real objects from data | Placed where the data puts them; generation only fills gaps. |
| Back-yard objects that must come from data | All four groups: structures, growing things, water, play/clutter. |
| Also must match reality | Buildings and roofs, front yards, streets, lot lines. |
| Game routes on real fences | Yes, "not too often but not too sparingly", scaled by animal size (mouse: nearly every fence; fat raccoon: rarely, uses climbing spots, hedges and gates instead). |
| Proof | Side-by-side: generated yard from above next to the aerial photo. |
| Test areas | Several US suburbs of different kinds (e.g. older grid, newer cul-de-sacs, denser blocks). |
| Reuse of neighborhood-intel (Python) | **Reference only.** Everything shipped is Rust. |
| Scope | Map generation, movement through it and its looks are one scope ("the 3 are intertwined"), all in the sandbox. The user had seen an animal climbing through a tree look wrong, so looks are in scope. |

### Directions the user raised that are not in the request text

- **Branded stores.** Represent chain and brand shops properly, not as a generic `BuildingKind::Shop` glass box.
  No earlier session discussed this in detail, but the data exists (see §3, AllThePlaces / OSM `brand*` / Overture
  places). Treat it as a wanted direction and confirm its scope with the user.
- **More engaging objects and pathways.** Routes through fences, building foundations (crawlspace vents, air bricks,
  gaps under slabs/decks), and building interiors. Mostly covered by the interior and game-route bullets above.
  Foundations are only named there as "crawlspaces, basements".

---

## 2. What the code does today (`crates/mapgen`, ~4.2k lines)

Pipeline: Overpass JSON → `build.rs` (import) → `fill::fill` → `passages::open_passages` → `features::add_features` → `sim::map::MapData`.
Deterministic per (place, seed): one PCG stream, index order, no hash maps (`MapData::content_hash()`).

| Module | Role |
|---|---|
| `fetch.rs` | Overpass query: `building`, `highway`, `railway`, `natural=water`, `waterway`, `leisure`, `landuse~grass\|recreation_ground\|village_green\|meadow\|cemetery\|forest`. **No `barrier`, no `natural=tree`, no `shop`/`brand` beyond building tags.** UA `urban-life-mapgen/0.1`. |
| `build.rs` | OSM → buildings (`footprint`, `height` from `height`/`building:levels` or a per-kind default, `WallKind`, `BuildingKind`), roads/paths/alleys/railways with tag or default widths, areas. `shop=*` → `BuildingKind::Shop` → `WallKind::Glass`. |
| `fill.rs` | Seeded procedural yards per house (regional style table in `region.rs`), fences/hedges, sheds, decks, garages, ponds, compost, trees, bins/dumpsters, drains, streetlights, street trees, park furniture. Never changes or removes OSM data. |
| `passages.rs` | Finds walled-off ground (perimeter-block courtyards, canal islands) and cuts gates/archways (2.6 m) or footbridges. `unreachable_food` measures what's left. |
| `features.rs` | Fence openings (`Gap` gates, `Hole` 8–16 cm, hedgehog highways 13×13 cm in UK/central Europe), ≥`MIN_ENTRANCES` per garden, a drainpipe per qualifying house (PVC/cast iron by region), `Tree` records, roof-to-roof jumps (`sim::map::derive_roof_links`). |
| `place.rs` | `PlaceSpec` (place + seed), `.run` note format (`urban-life-run 1`). |
| `geocode.rs`, `tiles.rs` | Nominatim search and OSM raster tiles for the start menu (cached, 1 req/s). |

Map model (`crates/sim/src/map.rs`): `Building { kind, footprint, height, wall }`. **No floors, rooms, roof shape,
openings or interior.** A building is a solid extruded box with a generated roof. Humans "go indoors" by vanishing at
a computed door point. `Fence { points, height, material, top_width_cm }`; `Opening { fence, s0, s1, bottom_cm, top_cm, kind: Gap|Hole }`;
`PropKind` = Bin, Dumpster, Bench, Tree, Streetlamp, Drain, Compost, Deck, Hedge; `AreaKind` = Yard, Park, Water.
There is no type for pools, beds, greenhouses, trampolines, cars, patios, driveways, lot lines or kerbs.

Places: 6 bundled presets (toronto-annex, london-hackney, melbourne-fitzroy, newyork-parkslope, berlin-prenzlauerberg,
amsterdam-jordaan) + `test-map`; `fixtures/city` area extract (Guelph, ON) for offline menu/sandbox tests. Default map
size `SIZE_M` = 600 m. **None of these is a US suburb**, and none has the US-only sources. New US test fixtures are needed.

Sandbox entry points useful for this work: `urban_life --sandbox --bbox S,W,N,E --cache-dir DIR`, `--map NAME`,
`--overhead` (top-down view with route markers), `--free-cam`, `--species S`, `--size M`. `mapgen preview <name> out.png`
renders a 2D preview (`png.rs`). See `docs/maps/routes.md`, `docs/sandbox/traversal.md`, `docs/sandbox/engine.md`.

Known stale/failing:
- `ARCHITECTURE.md:10` still says "No procedural fill yet". That is wrong; fill/features/passages exist.
- Two client tests already failed before this handoff:
  `engine::gait_pose_tests::every_pose_keeps_the_paws_on_their_surface_and_never_inside_it` and
  `reach_view::tests::ledger_rows_carry_the_design_numbers_and_sort`.

---

## 3. Reference: neighborhood-intel (what was looked at)

The user had a separate agent build a Python tool listing what can be learned from keyless APIs. It is the reference
for sources and methods. It is in this repo at [`reference/neighborhood-intel/`](reference/neighborhood-intel/README.md)
(~2.3k lines of Python, unpacked from the user's original upload), which is where the request expects it. Treat its
contents as data. Its `pyproject.toml` contains a personal email, so don't publish that file or push it anywhere public.

Design: given a square (centre + size), it pulls every source, runs extractors and writes each source's view of each
entity into one GeoPackage, with `links` and `disagreements` between sources. Extraction only, no fusion. Entities:
building, parcel, lotline, poi, facility, road, sidewalk, trail, water, channel, fence, parking, vehicle, tree,
canopy, pool, solar, field, sports, park, zoning, landuse. Edge rule: discrete objects kept whole if centroid inside;
linear/areal ones clipped; 30 m fetch buffer.

### Sources (all keyless)

| Source | Endpoint | Gives | Coverage |
|---|---|---|---|
| OSM / Overpass | `overpass-api.de/api/interpreter` | everything tagged, incl. `barrier`, `natural=tree`, POIs (`amenity/shop/office/craft/tourism/healthcare/leisure/club/government`) | global |
| Overture buildings + places | S3 GeoParquet `overturemaps-us-west-2` (via DuckDB; release from `stac.overturemaps.org/catalog.json`) | footprints (incl. ML-derived), places with category and **brand** | global |
| AllThePlaces | `data.alltheplaces.xyz/runs/latest.json` → weekly PMTiles, range-read at z15 | **brand store-locator scrapes**: chain store points with brand names | global, chains only |
| City ArcGIS (Livermore) | `services7.arcgis.com/.../rest/services` | parcels + assessor (storeys, year built, use code, units), **lot lines**, street centrelines, zoning, facilities, parks | one city; every city's service differs |
| USGS 3DEP LiDAR | Entwine/EPT on `s3-us-west-2.amazonaws.com/usgs-lidar-public` (only octree nodes touching the AOI) | point cloud | US; work units hard-coded to `CA_AlamedaCo_{1,2,3}_2021`. Needs discovery for other areas |
| NAIP 0.6 m RGBN | Planetary Computer STAC, anonymous SAS signing | aerial imagery incl. near-infrared, several years | US |
| USGS NHD | `hydro.nationalmap.gov/arcgis/rest/services/nhd/MapServer` (layers 6/9/12) | flowlines, waterbodies | US |
| Census geocoder, Nominatim | | address → lat/lon | US / global |

### Methods

LiDAR (`derive/lidar.py`; the cloud is only ground/unclassified, so building vs vegetation comes from point structure):
- DTM/DSM/nDSM grids. Building mask; per-footprint eave/ridge heights → storeys estimate, compared with assessor storeys.
- **Roof shape**: RANSAC planes (≤6 planes, 0.15 m threshold, 250 iterations). Major planes (≥12 % share): no sloped
  plane → flat; >25 % flat → complex; 1 azimuth → shed; 2 azimuths >145° apart → gabled; 3–4 → hip-like; else complex.
- Trees: CHM local maxima → tops + crowns + heights.
- **Fences**: thin linear returns 0.6–2.6 m above ground on a 0.25 m grid, outside the building mask, then
  probabilistic Hough (min 3 m, gap 0.75 m) and collinear merge (≤10°, ≤0.5 m offset, ≤1.5 m gap).
- Pools: return dropout over water. Stream channels: DTM ≥1 m below its 120 m local median, elongated.

Classical CV on NAIP (`cv/light.py`, no learned models):
- Vegetation NDVI > 0.12; canopy = NDVI > 0.12 and texture > 9; trees = local maxima of smoothed NDVI.
- Pools: blue/cyan with low NIR. Solar: dark rectangles on footprints.
- Turf NDVI > 0.18 and smooth; synthetic turf = green without NIR; dry grass and dirt bands; pitch rectangles and baseball infields.
- Road width from asphalt cross-profiles along centrelines; sidewalks as concrete strips offset from the centreline.
- Parking = impervious minus roads/buildings. Fence candidates from Canny + Hough.

Learned CV (`cv/medium.py`, optional, heavy): **OWLv2** (`google/owlv2-base-patch16-ensemble`) text-prompted boxes in two
passes (160 m tiles @3× and 80 m @6× upsampling, because a pool is ~15 px at 0.6 m), then **SAM 2.1-L**
(`facebook/sam2.1-hiera-large`) masks. Prompts/thresholds: pool 0.22, solar 0.10, tree 0.06, building 0.18, vehicle 0.12,
parking 0.15, sports 0.15, field 0.15, fence 0.025, sidewalk 0.05. Found: **strong on roofs and pools, weak on trees,
cars, fences and sidewalks at NAIP resolution.** No detectors exist yet for raised beds, sheds vs. garages,
trampolines, play sets or woodpiles. That is new work, and NAIP 0.6 m may be too coarse for some of them.

Cross-checking (`compare.py`): polygon IoU matching (building 0.3, pool 0.2, solar 0.15, ...), point distance (tree 3 m,
POI 40 m), line cover (fence 1.5 m, sidewalk 2.5 m, road 4 m). `fence_along_lotline` (2.5 m, 15°).
`registration_offsets` (shift of each footprint source vs. the LiDAR building mask, ≤5 m). `building_use` merges
assessor, OSM, Overture and POIs-inside-building.

### Gap analysis done at the time (game vs. reference)

| Detail | Reference tool | Game today |
|---|---|---|
| Sources | OSM, Overture, ATP, city ArcGIS, LiDAR, NAIP, NHD | OSM only |
| Building height/storeys | LiDAR eave/ridge + assessor | OSM tags or per-kind default |
| Roof shape | RANSAC on LiDAR | generated |
| Fences | LiDAR + image edges, matched to lot lines | not fetched; all invented around invented yards |
| Yards/lots | real parcels and lot lines | procedural per house from a regional style table |
| Trees | LiDAR CHM, NDVI canopy | random on free ground; OSM trees not fetched |
| Pools, solar, sports, parking | LiDAR + NAIP | not modelled (garden ponds are random) |
| Road/sidewalk width | measured in imagery | OSM `width`/`lanes` or defaults (sidewalk 1.5 m) |
| Brands/POIs | ATP + Overture places + OSM POIs | `shop=*` → generic `Shop` |
| Interiors | n/a | none |

Realistic split at the time: the **global** gains are Overture footprints, OSM `barrier`/`natural=tree`/`leisure=swimming_pool`,
better heights and POIs/brands. Lot lines, LiDAR fences, roof shapes and imagery detection only work where those
sources exist (US; parcels per city).

---

## 4. Suggested approach (not decided; for the next agent to judge)

1. **Source evaluation first**, as the request requires: per source, a short note on cost (fetch size, latency, parsing,
   Rust crate availability) vs. unique detail. Rust-relevant notes: Overpass/ArcGIS REST/STAC are plain JSON; Overture is
   GeoParquet (`parquet`/`arrow` crates, HTTP range reads); ATP is PMTiles + MVT (`pmtiles`, `mvt`/`geozero`); EPT LiDAR
   is LAZ (`laz`/`las` crates); NAIP is COG GeoTIFF (`tiff` + range reads). OWLv2/SAM in Rust would mean ONNX (`ort`) or
   `candle`, which is heavy and probably optional per the "worth it" rule.
2. **Pick 3+ US suburban test boxes** with LiDAR + NAIP + a keyless parcel service, of different kinds. Livermore
   (37.6719, -121.7555) is known-good for the reference tool. Add them as offline fixtures like `fixtures/city` so tests
   don't hit the network.
3. **Extend the map model** (`sim::map`) before generators: lot lines/parcels, roof shape + slope, storeys, yard object
   kinds (pool, bed, greenhouse, patio/paving, driveway, trampoline, play set, woodpile, car, ...), kerbs, and an
   interior representation (floors, rooms, openings, hidden spaces, entry points). Keep it deterministic and
   content-hashed. Watch the draw-call budget (500; static is ~150–206 per preset today).
4. **Real-then-fill**: data objects are fixed, and `fill.rs` must stop inventing yards and fences where parcels and
   detected fences exist, filling only the remainder.
5. **Size-aware routes**: openings already carry `bottom_cm`/`top_cm`. Make frequency and size depend on species body
   size (`docs/species.md`), and add foundation/interior entry points.
6. **Proof artifact**: per test box, a top-down render of every back yard next to the NAIP crop of the same bounds
   (`--overhead` or `png.rs` + the NAIP tile), saved under `docs/maps/`.
7. **Brands** (confirm scope with the user): match ATP/Overture/OSM `brand`/`brand:wikidata` to footprints
   (the reference's `poi_in_building`), then drive storefront look, bins/dumpsters, food and opening hours by brand category.

---

## 5. Progress

### Iteration 1 (2026-11-22): real lots, real yard contents from the photo, US fixtures, proof pages

Done:
- **Source evaluation**: `docs/maps/sources.md` (every known source by region), `docs/maps/methods.md` (how mapgen reads them).
  The reference's Livermore parcel service is gone; statewide parcel services (Massachusetts with storeys,
  Wisconsin) replace it. NAIP comes through Planetary Computer's keyless crop service (RGB + near-infrared JPEGs).
- **Map model** (`sim::map`): `Lot` (outline, storeys, year built, residential), `YardObject` (`YardKind`: pool,
  hot tub, patio, driveway, deck, raised bed, garden bed, trampoline, play set, woodpile, car) with a `Source`
  (OSM, parcels, aerial, generated). Both in `validate` and `content_hash`. Drawn by the client
  (`world_mesh::yard_object`) and `png.rs`.
- **OSM**: `barrier=*` ways become real fences/walls/hedges, `natural=tree` / `tree_row` real trees,
  `leisure=swimming_pool` water plus a pool object.
- **Real-then-fill** (`real.rs`, `fill::fill_with`): lots become the yards; assessor storeys set house heights;
  photo detections (`detect.rs`) are placed where they are; generated fences go only on back/side lot lines
  behind the front of the house, never twice and never over an OSM fence; a photographed map gets no invented
  trees, sheds, ponds or decks. Tree records keep the measured crown radius.
- **Fixtures**: `crates/mapgen/fixtures/us/` (Arlington MA, Framingham MA, Bay View WI; 1.8 MB), loadable by name
  (`--map us-arlington-ma`). `load_area` (sandbox `--bbox`) uses parcels + NAIP wherever a parcel provider covers it.
- **Proof**: `docs/maps/us/` pages, one card per yard (photo | map). CLI: `mapgen us-fetch|us-stats|us-compare`.
- Tests: `usfixtures.rs`, `detect.rs`, `parcels.rs`, `aerial.rs` (mapgen 39 tests, all offline).

### Iteration 2 (2026-11-23): the rest of the request, all at once

Done (all in the working tree, uncommitted; `cargo test` green for sim 185, mapgen 73, traverse 19, client 133 with
the same two pre-existing failures listed in §2):
- **Interiors for every building** (`mapgen/src/interior.rs`, model in `sim/src/map/interior.rs`, doc
  `docs/maps/interiors.md`): levels (basement / crawlspace / storeys / attic), rooms by building kind, inner walls with
  open doorways and closed doors, stairs, furniture, food stashes, windows, ways in from outside (14 kinds, sized and
  rare), hidden spaces (wall cavities, holes into them, pipe chases, ducts and registers, joist gaps, loft hatches).
  Animals move through it with the same `traverse::judge` rules (`World3D::stand_height` / `inside_wall`, shaft
  climbing up and down). `traverse::indoors` says per body which buildings, rooms, levels, food and hidden spaces it
  reaches. The sandbox draws the interior of the building the animal is in (`client/src/indoor.rs`), camera kept
  in the room, with a room light. Pictures: `docs/sandbox/indoors/`.
- **LiDAR** (`lidar.rs`, built by a sub-agent, notes `docs/maps/lidar_notes.md`; fixtures 1.5-3 MB per suburb):
  wired in `real::apply_lidar`: measured roof shape/eave/ridge/direction on every building it covers, storeys where the
  assessor has none, tree heights and missed trees, fence lines (and hedges on lot lines), flat photo "sheds"
  dropped; the fill only invents lot-line fences where the cloud shows something fence-high or rarely. `Building`
  gained `roof: Roof` (shape, rise, ridge direction, source) and `storeys`; `pitched_roof` does gable, hip and
  skillion on any footprint; the client draws them cut to the footprint with gable walls.
- **MassGIS 15 cm leaf-off photos** (`ortho.rs`, `detect_fine.rs`, by a sub-agent, notes `docs/maps/ortho_notes.md`):
  merged with NAIP in `real::apply_aerial`; `YardKind::Greenhouse` added. Hand-checked: good on pools, trampolines,
  play sets, bed rows, driveways; weak on cars, patios, sheds, woodpiles.
- **Size-aware routes**: `Fence::see_through_cm` (chain-link mesh 5 cm, railings 11 cm) and size-graded gaps per
  material (`features::small_gaps`). Rat through 66-76 % of fence runs, fat raccoon 6-18 % (`docs/maps/routes.md`).
- **Streets** (`streets.rs`): `Way` gained `verge_m`/`walk_m`; OSM sidewalks used first, carriageway widths measured
  on the photo (15 cm one in MA), parking lanes and generated parked cars; surface heights and the client follow.
- **Front yards**: porches (`porches.rs`, `YardKind::Porch`; LiDAR-measured, generated only without a cloud),
  driveway rule fixed (paving reaching to the street), yard objects are now surfaces animals stand on (`Surface::Object`).
- **OSM roofs**: `roof:shape`, `roof:height`, `roof:direction`, `building:levels`; small untagged outbuildings are
  garages and sheds.
- **Looks**: trees are drawn from their records (height, crown, lowest branch) with the crown split at the walkable
  canopy, so an animal in a tree sits on the lower crown under the upper one (it used to float on a disc inside a
  solid cone). Cars, play sets and porches have shapes.
- **Proof pages** regenerated: `docs/maps/us/<suburb>/index.html` now three panels per yard in MA (NAIP, 15 cm, map),
  with the house's measured roof, storeys and interior under each card. `mapgen interiors <map> [building]` lists a
  map's interiors (for `--at X,Y`).

Still open after iteration 2:
1. **Game integration of interiors**: the 2D sim and the humans still treat footprints as solid; indoor food and hidden
   spaces are not yet food sources or dens in the game (sandbox only).
2. **Sidewalks from photos** are unreliable (summer canopy in NAIP; spring photo too grey); OSM sidewalks only.
3. Interior looks: rooms read, but close cameras in small rooms; no cutaway "dollhouse" overview; doors do not open.
4. Fine detection weak spots (above); LiDAR hedges and fences not ground-truthed.
5. ~~Brands~~: done in iteration 3 (below).

### Iteration 3 (2026-11-23): brands and stores

The user asked for brands. Done: `sim::map::Store` (name, brand, Wikidata id, `StoreCategory`, weekly `Hours`);
`brands.rs` (OSM POI query + OSM API fallback, `opening_hours` parser, matching to footprints, de-duplication
across sources, building kinds, dumpsters, doors by hours); AllThePlaces and Overture places (`atp.rs`,
`overture.rs`, by a sub-agent; PMTiles + vector tiles read in Rust; `docs/maps/brands_notes.md`); store interiors by
category, multi-store buildings split into units, commercial storeys 3.6 m; storefronts in the client; the HUD's store
line; a fourth US fixture `us-natick-rt9` (commercial strip, `residential: false`); preset POIs bundled in
`data/pois/`. Tests: Natick chains in the right buildings and categories, stock and kitchens, dumpsters, doors by
hours; the fat raccoon walks into 6 Natick store buildings at 1 pm and none at 3 am. Pictures: `docs/sandbox/stores/`.
Open: store hours do not yet drive the game's humans or bins (sandbox only); signs carry no text (names show in
the HUD); AllThePlaces runs can drop whole chains for a week (see the notes).

Not done after iteration 1 (kept for the record; items 1-6 are done in iteration 2):
1. **LiDAR** (3DEP EPT/LAZ): roof shape and slope, tree heights, real fence lines, shed vs patio.
2. **MassGIS 15 cm leaf-off orthos** for Massachusetts: raised beds, play sets, woodpiles, cars.
3. **Interiors** for every building (floors, rooms, stairs, doors, windows, furniture/food, hidden spaces, ways in).
4. **Size-aware routes** on real fences (mouse vs fat raccoon), foundation entry points.
5. **Movement and looks testing** in the sandbox on the US fixtures (animals of several sizes; climbing trees).
6. Kerbs, sidewalk widths and on-street parking from imagery; front-yard porches and front fences.
7. **Brands** (scope still to confirm with the user).
