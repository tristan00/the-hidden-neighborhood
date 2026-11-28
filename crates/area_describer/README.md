# area_describer

Step 1 of map making. Given a centre (lat, lon) and a square size (200-800 m, default 600 m), the describer fetches
every open data source that covers the square, reads what each one shows, and writes one `area::Area`: streets,
ground, properties (lot, buildings, yard) and what stands on no lot. The schema is described in
[docs/schema.md](docs/schema.md); the source catalogue by region is [docs/sources.md](docs/sources.md); how it is
scored is [docs/evaluation.md](docs/evaluation.md). No data source is required. A value no source shows is left `None`.
`mapgen` (step 2) turns an `Area` into a game map; the two never call each other.

## Running it

```
area_describer LAT LON [SIZE] [COPY.json] [--cache DIR]  describe the square and save it in the store (and a copy, if named)
area_describer sources LAT LON [SIZE]                    one line per source: kind, source, ok/--, what it gave or why not
```

`--cache` defaults to `cache_dir()`. `tools/probe_sources.py` runs `sources` over the test places.

| library | does |
|---|---|
| `describe(lat, lon, size, cache_dir)` | `gather`, `describe_from`, then signage, brands and brand colours; failed sources or enrichment steps are logged and available data is retained |
| `describe_from(lat, lon, size, &Sources)` | `observe` then `export::export`, from sources already in hand |
| `describe_into_store(lat, lon, size, cache_dir)` | `describe`, then saves the finished description in the store: the only way one gets there |
| `store()` | the store of finished descriptions (`area::store::Store` over `<data_dir>/areas`); everything else only reads it |
| `add_signage(area, cache_dir)` | the mapped stop and give-way signs, signals and marked crossings as `fixtures` |
| `add_brands(area, cache_dir)` | refreshes `place.country` from the coordinates, then gives each business without a `brand_wikidata` a brand where its name is a known chain (`nsi.rs`, below) |
| `add_brand_colours(area, cache_dir)` | each business's `brand_colour` from its brand's Commons logo |
| `gather::gather` / `gather_with(.., point_clouds)` | fetch every source; `point_clouds: false` skips the 3DEP cloud (minutes per square), raster models are still read |
| `data_dir()` | `URBAN_LIFE_DATA` if set, else `%LOCALAPPDATA%\urban_life`, `$XDG_DATA_HOME/urban_life` or `~/.local/share/urban_life` |
| `cache_dir()`, `areas_dir()` | `<data_dir>/cache`, `<data_dir>/areas` |
| `square_bbox`, `bbox_square`; `presets`, `geocode`, `tiles`, `region` | square <-> degree box; named places, Nominatim, menu tiles, region codes |

## Data folder

The repository holds no data. Everything lives under `data_dir()`:

- `cache/`: raw downloads, one file per request and square, reused forever. Names carry the square's box
  (`_{s}_{w}_{n}_{e}`, 5 decimals): `overpass4_<lat>_<lon>_<size>.json` (an `overpass4_area_S_W_N_E.json` extract that
  contains the square is used instead), `pois_*`, `parcels_<provider>_*`, `aerial_naip*`, `ortho_<tag>_*`,
  `ortho_massgis2025_*`, `elev_<tag>_{dsm,dtm}_*.tif`, `lidar_*.bin` + `.txt` (compact cloud), `lidar_raw/` (EPT nodes,
  `ign/`, `ch/`, `de/` tiles), `atp/<run>/` and `overture/<release>/` (PMTiles byte ranges), `ch_*`, `de_*`,
  `bdtopo_*`, `fema_structures_*`, `points_*`, `nominatim_*`, `tiles/`.
- `areas/`: the store of finished descriptions, `<lat:.5>_<lon:.5>_<size:.0>.json` (`area::store`). Only the describer
  writes it, a whole file at a time; the game, mapgen's callers and the tools only read it, and a square that is not
  there is an error naming the command that describes it. Nothing reading a description ever fetches anything.
  (`compare.py` also keeps its own `<place>_800.json` copies here.)

Compact cloud format (`lidar::encode`, magic `UL3DEP2\0`): a `key=value` text header, then one deflate stream of a
point count per 2.56 m tile and five byte planes (x step, y offset in cm, height above the file's base in cm as two
bytes, `class << 5 | return pair`). About 3.4 bytes a point; noise is dropped. A cloud over budget
(`3 MB x (size/300)^2`) is thinned keeping, in order: the lowest ground and highest return of every 0.5 m cell, every
return 0.4-3 m up (the fence band), the lowest raised return per cell, then the rest in a fixed pseudo-random order.

## Coverage

Each source is tried wherever it could cover the place and fails on its own; a failure only leaves its part unknown.
Missing or malformed OSM does not block other sources. Failed OSM tiles do not discard successful tiles, and partial
downloads are not cached as complete responses. Even an area with no source data is saved. Invalid coordinates or
sizes and output-store write failures still return errors.

| kind | sources (module) |
|---|---|
| map | OSM Overpass, OSM API XML fallback (`fetch`, `osmxml`); Overture buildings worldwide (`overture`); FEMA USA Structures (`us_structures`); Swiss AV + GWR (`swiss`); NRW ALKIS (`de`); IGN BD TOPO (`fr_buildings`) |
| lots | US county and state parcel services (Fulton GA, MassGIS, Wisconsin, Salt Lake, Ramsey, Travis, Denver, Collin, Santa Clara, Alameda, Minnesota, Colorado, California), NSW, Queensland, Toronto, Mississauga, London ON, Swiss AV, Dutch Kadaster, IGN Parcellaire Express (`parcels`); ALKIS parcels where no service had any |
| imagery | NAIP in the US (`aerial`); SWISSIMAGE 10 cm, NRW DOP10, Hessen DOP20, PDOK, IGN BD ORTHO, Ontario, Quebec, NSW, Queensland (`imagery`); MassGIS 15 cm leaf-off in Massachusetts (`ortho`) |
| elevation | clouds: USGS 3DEP (`lidar`), IGN LiDAR HD (`ign_lidar`), swissSURFACE3D (`swiss`), NRW 3D-Messdaten (`de`); rasters: Hessen DOM1/DGM1, AHN, Environment Agency 1 m, IGN surface/terrain, NRCan HRDEM (`elevation`) |
| places | OSM shops and amenities (`brands`), AllThePlaces (`atp`), Overture places (`overture`) |
| fixtures | Fresno street lights and hydrants, Bordeaux street lights (`city_points`) |

### Brands (`nsi.rs`)

A business whose source named no brand is matched against the Name Suggestion Index (the brand list OpenStreetMap
editors use: `nsi.min.json` from jsDelivr, cached once, condensed to `<cache>/nsi_brands1.tsv`: normalised name,
brand, Wikidata id, OSM tag, where it trades). Names are compared lower-case, accents and punctuation dropped, `&`
read as `and`. In order: the whole name (or the stored brand); the name before a ` - `, ` | `, ` @ `, ` at `, `(` or
`,` ("Sharetea - UCI"); then ever shorter leading words of six letters or more ("Specsavers Zeist"). A brand counts
only where it trades (its location set includes the area's country or a UN region holding it, and does not exclude
the country) and only when its shop kind fits the business's category: the same category, both selling food, both
general stores (supermarket, convenience, department), or, for a whole-name match, either side uncategorised; a
leading-words match needs the same category, never "other" ("Oriental Rugs" is not the Oriental bank).
Names the index lacks are looked up on Wikidata once (cached in `<cache>/brands/wikidata_chains2_CC.tsv`): an item
labelled exactly so, of six letters or more, that is a retail or restaurant chain (`P31/P279*` Q507619, Q18534542),
whose country (`P17`), if it has one, is the area's. Exact labels of mere companies matched too much ("Black Pearl",
"Jack London"). Over the saved places this took branded businesses from 281 to 384, and with the logo fix below
coloured ones from 29 to 214.

A supermarket, department, hardware or furniture brand that appears more than once within 250 m (same Wikidata id,
else same brand) is one store: only the copy on the largest building is kept (`merge_big_stores`, before and after
matching). Irvine's University Center had three Targets 80-100 m apart, one per source.

A logo that Wikidata does not have is marked `logo_Q*.none` and not asked for again; a thumbnail that fails to
download (Commons throttles bursts) is retried by curl and otherwise left for the next load (it used to be marked
`.none` for good, which left Amsterdam with one coloured brand of 33).

The country (`export::country`) is Switzerland, the Netherlands or Germany by their own coverage, France by its
building source, the US by `gather::in_us`, else by coarse boxes: Germany, Ireland, Britain, Belgium, Canada,
Australia, New Zealand. `gather::in_us` is the US boxes minus Canada along the border (`in_canada_by_us`: north of
49° west of Lake of the Woods, north of the lakes and the St Lawrence, south Quebec north of 45°); the box alone
took Toronto, Montreal and Vancouver for the US.

Parcel providers are picked by coordinates, most specific first; the first with parcels in the square wins. Only
geometry and building fields are requested, never owner names. National sources are gated by coarse borders
(`borders`, `gather::in_us`) so a neighbour's service is not asked.

## Pipeline

`gather` (fetch) -> `observe` (read every source onto a `scene::Scene`) -> `export` (group into an `Area`).

The `Scene` is a flat set of lists (buildings, ways, areas, fences, props, lots, yard objects, stores) on the
square's metre grid. Every item carries a `scene::Source` (`Osm`, `Parcels`, `Aerial`, `Lidar`, `Places`,
`Estimated`), so a later stage can confirm, correct or drop what an earlier one put there. `observe` runs, in order:

1. **Checks.** Size within 200-800 m, lat within +-85, lon within +-180. `osm::parse` reads the Overpass JSON.
2. **Registers on the OSM import.** `swiss::apply_to_osm` (GWR classes retype buildings, AV pools added, small OSM
   pieces of one AV building dropped) and `de::apply_to_osm` (ALKIS functions retype generic buildings, land use added
   where OSM has none). Then `overture::add_missing_buildings` adds register footprints, then Overture and FEMA ones,
   each only where no building already covers it (centroid in, or holding the other's centroid).
3. **Roofs no map has** (`roof_homes`), not where a Swiss or German cadastre outlines every building.
4. **OSM -> Scene** (`build::build_scene`), then `real::drop_duplicate_buildings` (a building 70 %+ inside a bigger
   one is a second copy).
5. **Businesses** (`brands::apply`): a place belongs to the building holding it, else the nearest non-house building
   within 20 m; same brand within 60 m is one store (OSM's record wins); no building near, dropped. The building
   becomes a shop or restaurant unless it is flats or a school.
6. **Lots from parcels** (`real::apply_lots`, `register_lots`, `fr_buildings::apply`, `swiss::mark_lots`,
   `real::split_rows`, `real::join_home_halves`), then **estimated lots** (`lots::synth_lots`).
7. **Photo** (`real::apply_aerial`): only a photo of exactly the square (size within 0.5 m).
8. **Elevation** (`real::apply_lidar`, `real::retype_common_outbuildings`, `porches::measure_porches`).
9. **Streets** (`streets::from_osm_sidewalks`, `streets::measure`).
10. **Lot sides** (`sides::lot_sides`), the elevation kind, and city fixtures (a city's points replace every
    generated one of that kind).

`export::export` makes one property per lot. A building, feature or tree belongs to the lot holding its centre; a
barrier to the lot within 1 m of its middle point. Buildings are sorted largest first. Pools and hot tubs are yard
features, not water ground. Adjacent side runs with the same barrier and canopy are joined. Values are rounded to
the centimetre. Sources are dropped.

### Import (`build.rs`)

Equirectangular projection about the centre (R = 6 371 008.8 m), x east and y north from the SW corner, rounded to
1 cm. Polygons are clipped to the square (Sutherland-Hodgman); pieces under 3 points or 4 m2 go. Multipolygon outers
are joined by endpoints; inner rings are ignored. Building kind from `building`, `shop`, `amenity`; an untagged
`building=yes` from the place's smallest home size (`home_minimums`) to 300 m2, 3 levels or fewer and no
amenity/office/tourism tag is a house. Height: `height`, else `building:levels x 3 + 1`, else a per-kind default.
Road width: `width`, else lanes x 3.3 (+ cycle lanes, +2 m if divided), else per class. Waterway lines are buffered
(river 12 m, canal 8 m, stream 2.5 m, ditch 1.5 m unless `width`). OSM roof shapes, wall materials and barriers
are read where tagged.

## Unknowns and `known`

A value is set only where a source shows it:

- `eaves_m`/`ridge_m`: only from a measured roof. The scene's working height (from levels or storeys) is not exported.
- `storeys`: OSM levels, an assessor, GWR or BD TOPO, or the measured eave; 0 in the scene is `None`.
- `roof.shape`: OSM tag, register, or the cloud; `material`: clay tile, metal, or `other` where a photo or register
  saw the roof.
- `height_m` of a yard feature: only where the cloud measured it. Tree height and crown radius: only where measured.
- `sidewalk_m`/`verge_m`: only where measured or mapped. `lit`: only where tagged. `year_built`: the lot's, not on
  sheds and garages.

`known` tells an empty list from an unsurveyed one: `lot_lines` (some lot is a surveyed parcel), `yards` (a photo of
the square was read), `elevation` (`raster`; `dense_cloud` at 6+ returns per m2; else `cloud`), `fixtures` (kinds a
city records in full). A lot with `surveyed: false` was estimated.

## Measurement methods

**Photo classes and objects** (`detect.rs`; the ground classes from a learned model, below). The whole photo is shifted (up to 6 m)
to put the most non-vegetation under the footprints; each roof's lean (up to 2.4 m) is masked so roof edges do not
become paving. Pixel classes (`Px`) come from NDVI, brightness, saturation and texture: pool water, lawn, canopy,
paving, soil/mulch/timber, dark objects, shadow; map buildings, ways and water are masked. Roofs and paving are as
bright, so they are told apart by geometry, not colour. Without near-infrared, green over the larger of red and
blue stands in. Objects are connected pieces, outlined by their minimum rectangle when they fill it, else the hull.
Pool 9-250 m2; hot tub under 7.5 m2 and 3.6 m. Paving (4-400 m2): touching a way is a driveway, else a patio (5 m2+);
compact rectangles off the house near a lot line are sheds (18 m2+: garage). Soil against the house is a deck, else a
bed (up to 25 m2 and 3 m across; bigger is brown lawn or gravel); round dark pieces on grass are trampolines. Raised
beds and trampolines need 0.45 m/px or finer. Trees are crown maxima of the smoothed
near-infrared in canopy. Then `apply_aerial`: patios of 15 m2+ within 3 m of a road edge are driveways; a driveway
that does not reach a road or alley within 1 m is a patio; nothing in orchards or fields; a mapped object wins; a
photo tree within 2.5 m of a known one is skipped; 2 m cells 70 %+ paved off home lots, in pieces of 400 m2+, are
paved ground. Roof colour (30 %+ of the roof seen): terracotta is clay tile; where tile is common
(`build::tile_roofs_common`), the place's roofs are split by red minus green (two-means, groups 6+ apart) and the
redder group is tile; green or blue seams on roofs of 80 m2+ are metal.

**15 cm detection** (`detect_fine.rs`, MassGIS leaf-off). Same registration with "not roof" at NDVI > -0.04 and
lean up to 3.5 m. Every pixel is judged against its local background (an annulus 2.5-6 m out, buildings and ways
left out). Raised objects must cast a shadow on the side the houses' shadows fall. Detectors run in a fixed order and
each claims its pixels: cars, trampolines, covered pools, hot tubs, sheds/garages, greenhouses, play sets, raised
beds, woodpiles, decks, patios and driveways, garden beds. `merge`: same object (centroid inside, or IoU >= 0.2, same
kind or family) takes the fine outline; NAIP keeps what only it sees; a fine pool with no NAIP pool under it is
dropped unless NAIP found none (summer NAIP is the authority on open water).

**Point cloud** (`lidar.rs`, `real::apply_lidar`). `Grids` at 0.5 m: DTM (lowest ground return, gaps filled by a
pyramid then Laplace passes), DSM (highest return), nDSM, roof mask (class 6, else nDSM > 2 m, planar, few split
pulses), vegetation mask. The whole cloud is shifted (up to 3 m) onto the footprints first. Photo sheds under 45 m2
with a median height under 0.6 m are dropped.
- *Roofs* (`roof_of`): each footprint shifted up to 2.5 m onto the roof mask; 20+ roof returns; RANSAC (up to 6
  planes, 0.15 m, 250 tries, seeded from the footprint's position); major planes hold 12 %+. Shape: no sloped plane
  (6 deg+) flat; flat planes over 25 % complex; one slope direction covering over 60 % shed; two directions 145 deg+
  apart gable; 3-4 hip; else complex (directions within 35 deg count as one). Eave: low edge of
  the largest sloped plane, with wing, skirt and upper-storey corrections; ridge: 90th percentile, capped at 35 deg.
  Ridge under 0.3 m above eave is flat. Then the roof model (below) sets the shape on every footprint with roof
  returns, except on a raster surface model.
- *Storeys*: `storey_cut` splits the place's home eaves (2.2-9 m, 8 or more) by two-means; the cut holds when the
  groups are 1.8 m+ apart, it lies at 3.6-6 m and a tenth of eaves or fewer sit within 0.4 m of it; else 5.55 m.
  Under the cut 1 storey, else `round((eave - 1.2) / 2.9)`. Only where no assessor gave storeys. A home with no roof
  fit and a median height of 2.2-9 m gets 1 storey under 5.5 m, else 2.
- *Trees* (`trees`): smoothed canopy maxima 3 m+ tall, 2.5 m apart, off roofs. Each top takes the nearest photo crown
  within max(0.75 x radius, 5 m) and moves it onto the trunk. A crown no top claims is dropped as part of another
  crown or as something low; kept with the canopy height where that is 4 m+; kept as a young tree of unknown height
  when the photo is 3+ years newer than the flight. Unclaimed tops add trees.
- *Fences and hedges* (`fences`): returns 0.6-2.6 m up, off roofs; Hough lines on 12 m tiles; a fence is thin, alone,
  continuous and level-topped; a hedge is a 0.6-3 m band of split pulses with no canopy over it. Lines snap to a lot
  line within 2.5 m and 15 deg; hedges off lot lines and lines in fields go; none from a raster model (most were
  crown edges and ground steps). A fence run 2.2 m or taller lying along building walls (60 % of it within 1.6 m of
  them and parallel) is a roof's eave edge and goes (Livermore's townhouses: a 2.6 m "fence" across every front door). Mapped fences without a height take the measured median where the cloud shows them
  along half their length.
- *Yard checks*: a photo hot tub 1.4-2.5 m up is a vehicle; a photo deck under 0.12 m or 1.4-2.5 m up goes.
- *Roof colour*: each building's roof colour seen from above (the median of its roof pixels, 1 m in from the
  outline, on the registered photo) is kept as `roof.colour` when a third or more of the outline shows roof.
- *Paved ground*: the photo's paving, minus buildings, yard objects and the street corridors (carriageway, verge and
  sidewalk, plus 0.5 m: the street is drawn from its own geometry, and paving traced on the north-aligned grid along
  a diagonal street drew a sawtooth across its verge). A compact piece is its convex hull; any other piece is its
  traced outline, simplified to 0.8 of a cell (one polygon, where row runs gave a 1 m strip per row).
- *Residential lots*: a lot with no home on it and a non-home building of 300 m2 or more is not residential,
  whatever the parcel source says (Santa Clara County's parcels carry no land use).
- *Plausible buildings* (after the models): storeys no more than the measured eave allows (2.6 m a storey, the first
  free); a block of flats one storey high and under 150 m2 is a garage or carport; an "other" building of 150-1200 m2,
  two or three storeys, within 20 m of a townhouse row of about its eave height, is a townhouse row (Livermore:
  carports described as four-storey flats, a townhouse row as "other").
- *Outbuildings and decks* (4+ returns per m2, not raster): flat roofs 1.8-4.5 m up of 4-40 m2 are sheds or garages
  (not when a quarter is on a mapped building); level platforms 0.3-1.2 m up of 3-40 m2 against a home are decks; a
  round platform 0.7-1.6 m up of 7-45 m2 over water or dark pixels is an above-ground pool.
- *Woods*: canopy over 10 m on 60 %+ of 4 m cells, in pieces of 400 m2+, off home lots, buildings and roads.
- *Bridges*: a bridge path's deck height is the median 2-20 m over the ground along its middle half.
- *Porches* (`porches.rs`): low roof cells 2.0-4.5 m up, 0.3-4 m out from the door wall, at least 3 m2 and 1.5 m along.

A raster surface model becomes a cloud of two points per cell (ground at the DTM, a single return at the DSM;
`elevation::raster_cloud`), so the same code runs; it gives no fences, outbuildings, decks, woods or side barriers.

**Lot sides** (`sides.rs`). A dense cloud (6+ returns per m2) is read along each edge: runs of 2 m+ (gaps under 1 m
bridged) where cells holding band returns have a surface 0.9-2.8 m up within 0.25 m of the line, with their median
height; a hedge where the survey classes half the returns vegetation, else where the mass is as wide beside the line
as on it. A sparser cloud (2+ per m2) says per edge whether a third of it stands at that height. `canopy` is the share
of pixels within 0.8 m classed canopy or shadow.

**Street widths** (`streets.rs`). OSM sidewalks first: a footway parallel to a road, 1-9 m beyond its kerb on both
sides, is its sidewalk, and the strip between is verge. Then profiles every 4 m, out to 14 m, classify samples as
asphalt, concrete, vegetation or other; kerb, verge and sidewalk are where each stops. Profiles under trees, within
9 m of another road or over a driveway are dropped; 6 good profiles are needed, and the medians are kept. The 15 cm
leaf-off photo is used where there is one (summer canopy hides streets in NAIP).

**Roofs from the survey** (`roof_homes.rs`). Roof cells more than 1.2 m from every mapped footprint form blocks
(4-connected, 14 m2+). Not within 4 m of a railway. On a raster model, cells the photo shows as plants are not roof.
A block is squared to its street (or its own shape) and, where homes are semis and terraces, split every 7.2 m (UK
and Ireland) or 6.5 m (Europe); North American blocks are not split.

**Parcels.** `apply_lots`: parcels of 20 m2+ clipped to the square; residential under 2 ha; assessor storeys set the
main building's storeys and working height. `register_lots`: the shift (within 3 m) that puts most lot-line samples on
fence-height returns, if it clearly wins. `split_rows` (not in Switzerland): a row footprint over several lots is cut
along the lot lines; a long low row in one common lot every 7 m. `join_home_halves`: two touching outlines on one
parcel are one home. `retype_common_outbuildings`: on a lot of 4+ homes, a small one-storey building is a garage
block or clubhouse. Registers mark parcels with no home as not residential.

**Estimated lots** (`lots::synth_lots`). For every home without a lot, and outside North America for each home of a
residential parcel holding 3 or more: front to the back of the pavement (at most 12 m out from the door wall); back
along three rays to halfway to the home behind, to an alley's edge or to the parcel edge (at most 30 m); sides
halfway to the next building within 8 m, else 2.5 m. Garages and sheds do not stop a lot. Marked `surveyed: false`.

## Learned models (`models.rs`, `surface.rs`, `models/`)

Three models, trained on the describer's own dumps from the five training places (never the novel places they are
scored on), are compiled in. Each fills only what no source gives.
- **Roof shape.** A gradient-boosted classifier (flat, gable, hip, shed, complex) on 75 per-building features
  (`models::features`): the footprint's shape; the surface model's height percentiles and slopes; the plane fit's
  shape, planes, eave, ridge, pitch and cover; and the roof returns' normals (12 nearest), where the slopes face
  against the long axis, plane groups and height profiles. Labels: NRW LoD2 (Hiltrup), swissBUILDINGS3D (Uster). It
  runs on every footprint with roof returns, except on a raster surface model (two points per cell: it learned from
  point clouds).
- **Storeys.** A gradient-boosted regressor (rounded) on the same features plus the settled eave, the place's
  one-storey cut, the rule's answer, the building kind and the country. Labels: GWR (Uster), the Massachusetts
  assessor (Needham), BD TOPO (Tournefeuille). It replaces the eave rule wherever the rules set the storeys.
- **Ground surface.** A small U-Net (`surface.rs`; widths 16-32-48-64, about 230 k weights). It runs on the CPU in
  512-cell tiles with 64-cell margins, about 4 s per 800 m square. Input: the registered photo on a 0.4 m grid
  (RGB, NIR and a NIR flag), the building, way and water masks, and the height above ground from the registered
  cloud. Output: paved, pervious, water, bare. Truth: C-CAP (Needham), AV land cover (Uster), CoSIA (Tournefeuille),
  BGT (Houten). Its class decides the ground pixels in `detect::classes`; colours refine it within a class (canopy,
  shadow and lawn are pervious; a pool is water). Then:
  - irregular paved pieces keep their traced outline, not their hull;
  - paving no driveway, patio or pool covers becomes paved ground at 1 m in every lot;
  - dark pieces by a way stop being driveways.

`AREA_DESCRIBER_NO_MODELS=1` turns all three off (the rules alone). `AREA_DESCRIBER_DUMP=DIR` writes the training
input: `buildings.jsonl` (footprint, kind, feature row), and `surface.json` plus `surface.bin` (the ground model's
input planes); with the ground model on, also `surface_pred.bin`, its classes. Retraining:

```
python tools/property/describer_models.py dump      describe the 25 training squares with dumps (models off)
python tools/property/describer_models.py train     roof and storeys: validation, then models/roof.json, storeys.json
python tools/property/describer_surface.py train    ground: validation, then models/surface.bin, surface.json
```

The JSON trees are checked against scikit-learn on export (identical). The Rust U-Net agrees with PyTorch on 99.99 %
of cells. How the models score is in [docs/evaluation.md](docs/evaluation.md).

## Module map

| file | role |
|---|---|
| `lib.rs`, `main.rs` | `Sources`, `observe`, `describe*`, data folders, attribution; the CLI |
| `gather.rs` | fetch every source, one `Note` per source |
| `scene.rs`, `export.rs` | the working scene with `Source` tags and door finding; scene -> `area::Area` |
| `build.rs`, `osm.rs`, `osmxml.rs`, `fetch.rs` | projection and OSM import; Overpass JSON parsing, the OSM API fallback, the cached Overpass fetch |
| `net.rs`, `json.rs`, `crs.rs`, `borders.rs`, `region.rs` | curl helpers and disk cache, JSON parser, national grids, country outlines, region codes |
| `overture.rs`, `us_structures.rs`, `parcels.rs` | Overture buildings and places (PMTiles), FEMA footprints; parcel providers |
| `swiss.rs`, `de.rs`, `fr_buildings.rs` | Swiss AV/GWR/swissSURFACE3D/SWISSIMAGE dates, German ALKIS/3D-Messdaten/DOP dates, French BD TOPO |
| `aerial.rs`, `imagery.rs`, `ortho.rs` | NAIP, national orthophotos, MassGIS 15 cm mosaics |
| `lidar.rs`, `ign_lidar.rs`, `elevation.rs` | 3DEP fetch, compact cloud, grids, roofs, trees, fences; IGN LiDAR HD; DSM/DTM rasters as clouds |
| `detect.rs`, `detect_fine.rs`, `real.rs` | photo classes and yard objects; 15 cm detectors and merge; parcels, photo and cloud applied to the scene |
| `roof_homes.rs`, `lots.rs`, `porches.rs`, `streets.rs`, `sides.rs` | survey roofs, estimated lots, porches, street widths, lot sides |
| `brands.rs`, `atp.rs`, `city_points.rs` | businesses and their matching, AllThePlaces, city fixtures |
| `nsi.rs`, `brand_colour.rs` | brands for unbranded businesses (Name Suggestion Index, Wikidata chains), brand colours from logos |
| `presets.rs`, `geocode.rs`, `tiles.rs` | named places, Nominatim, menu map tiles |

## Conventions

- **Projection**: one equirectangular projection per square (`build::Projection`); everything is in metres from the
  SW corner. Photos and rasters are requested in EPSG:4326 for the square so the server does the reprojection; clouds
  are reprojected point by point (EPSG:3857, Lambert-93, LV95, UTM32).
- **Determinism**: the same cache gives the same `Area`. Coordinates are rounded to 1 cm, points are sorted into a
  canonical order, RANSAC and point subsets are seeded from the footprint's position, collections are ordered
  (`BTreeMap`, no `HashMap`).
- **Caching**: every download goes through `net::cached` or a source's own cache file and is never fetched twice.
  ATP's run id and Overture's release are cached for a day.
- **HTTP**: the system `curl` (`net.rs`), User-Agent `urban-life-mapgen/0.1`, retries with growing waits. Only
  coordinates and boxes are sent.
- **Dependencies**: pure Rust and few: `jpeg-decoder`, `jpeg-encoder`, `laz`, `miniz_oxide`, `tiff`, and `area`. No
  HTTP stack, no Parquet or Arrow, no ML runtime (the roof model is evaluated in plain Rust).
- **Attribution**: `lib.rs::attribution` builds `place.attribution` from the sources used.
