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
| `describe(lat, lon, size, cache_dir, report)` | `gather`, `describe_from`, then brands and brand colours; failed sources or enrichment steps are logged and available data is retained |
| `describe_from(lat, lon, size, &Sources)` | `observe` then `export::export`, from sources already in hand |
| `describe_into_store(lat, lon, size, cache_dir, report)` | `describe`, then saves the finished description in the store: the only way one gets there |
| `store()` | the store of finished descriptions (`area::store::Store` over `<data_dir>/areas`); everything else only reads it |
| `add_brands(area, cache_dir)` | refreshes `place.country` from the coordinates, then gives each business without a `brand_wikidata` a brand where its name is a known chain (`nsi.rs`, below) |
| `add_brand_colours(area, cache_dir)` | each business's `brand_colour` from its brand's Commons logo |
| `gather::gather(.., report)` | plan the sources that cover the square, then fetch each; `report(name, Status)` hears every source as waiting, then loading, then loaded (a request went out), cached, unavailable or skipped (an earlier source gave the same) |
| `data_dir()` | `HIDDEN_NEIGHBORHOOD_DATA` if set, else `%LOCALAPPDATA%\hidden_neighborhood`, `$XDG_DATA_HOME/hidden_neighborhood` or `~/.local/share/hidden_neighborhood` |
| `cache_dir()`, `areas_dir()` | `<data_dir>/cache`, `<data_dir>/areas` |
| `square_bbox`, `bbox_square`; `presets`, `geocode`, `tiles`, `region` | square <-> degree box; named places, address search (Nominatim, US Census), menu tiles, region codes |

## Data folder

The repository holds no data. Everything lives under `data_dir()`:

- `cache/`: raw downloads, one file per request and square, reused forever. Names carry the square's box
  (`_{s}_{w}_{n}_{e}`, 5 decimals): `osm_<lat>_<lon>_<size>.json`, `layer_<id>_*`, `parcels_<provider>_*`, `cosia_*`,
  `ccap_*`, `vom_*`, `aerial_naip*`, `ortho_<tag>_*`,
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
Missing or malformed OSM does not block other sources. Requests go out one at a time, at most one a second per host; a
host that answers 406 or 429 is not asked again in that run. Even an area with no source data is saved. Invalid coordinates or
sizes and output-store write failures still return errors.

| kind | sources (module) |
|---|---|
| map | OSM Overpass, OSM API XML fallback (`fetch`, `osmxml`); the layer table (`layers`: BGT, Trees Outside Woodland, BD TOPO incl. hydro/culverts & power lines, HIFLD transmission lines, Dresden, Rotterdam, San Francisco, NYC, Chicago, NSI, ...); ground cover & canopy rasters (`cover`, `cog`: CoSIA, C-CAP, Meta/WRI 1 m canopy height COGs, ESA WorldCover 10 m fallback); OS OpenMap and Open Greenspace (`os_openmap`); LoD2 (`bavaria`, `regional`: Saxony; `bag3d`); Overture buildings worldwide (`overture`); FEMA USA Structures (`us_structures`); Swiss AV + GWR (`swiss`); ALKIS in NRW and Saxony (`de`); IGN BD TOPO (`fr_buildings`) |
| lots | US county and state parcel services (Fulton GA, MassGIS, Wisconsin, Salt Lake, Ramsey, Travis, Denver, Collin, Santa Clara, Alameda, Minnesota, Colorado, California), NSW, Queensland, Toronto, Mississauga, London ON, San Francisco, Cook County, Washington, Swiss AV, Dutch Kadaster, IGN Parcellaire Express (`parcels`); ALKIS parcels where no service had any |
| imagery | NAIP in the US (`aerial`); SWISSIMAGE 10 cm, NRW DOP10, Hessen DOP20, Saxony DOP20, PDOK, IGN BD ORTHO, Ontario, Quebec, NSW, Queensland, and Esri World Imagery global fallback (`imagery`, `models/imagery.json`); MassGIS 15 cm leaf-off in Massachusetts (`ortho`) |
| elevation | clouds: USGS 3DEP (`lidar`), IGN LiDAR HD (`ign_lidar`), swissSURFACE3D (`swiss`), NRW 3D-Messdaten (`de`), EA National LIDAR (`ea_lidar`), Scotland and AHN5 (`regional`); rasters: Wales and Saxony (`regional`), Hessen DOM1/DGM1, AHN, Environment Agency 1 m, IGN surface/terrain, NRCan HRDEM (`elevation`); global bare-earth DEM fallback: Mapzen/AWS Terrarium PNGs + Copernicus GLO-30 COGs (`dem`, `cog`) |
| places | OSM shops and amenities (`brands`), AllThePlaces (`atp`), Overture places (`overture`) |
| fixtures | OSM (`found`) and the layer table |
| context | small-area census & housing stock (`demographics`: US TigerWeb + Living Atlas ACS, UK postcodes.io + Nomis, NL CBS 2024 WFS, FR INSEE Mélodi + BDNB, AU ABS SA2 SDMX, DE Zensus 2022 100 m); climate (`climate`: NASA POWER 2001–2020); wildlife & flora (`ecology`: GBIF facets + iNaturalist fallback); traffic AADT (`traffic`, `models/aadt.json`: UK DfT, CH ARE, 7 US State DOTs); transit (`transit`: Mobility Database GTFS zips + CH opendata + US BTS NTAD); civic waste schedules (`civic`: DC, Seattle, NYC) |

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

The country (`export::country`) checks Switzerland (`swiss::covers`) and the Netherlands (`borders::in_netherlands`),
then delegates to `area::country_at` (US boxes minus Canada along the 49°/Great Lakes/St Lawrence/45° border, plus
Canada, Germany, Ireland, Britain, Belgium, France, Australia, New Zealand). `export::in_us` is `export::country(lat, lon) == Some("US")`.

Parcel providers are picked by coordinates, most specific first; the first with parcels in the square wins. Only
geometry and building fields are requested, never owner names. National sources are gated by coarse borders
(`borders`, `export::in_us`) so a neighbour's service is not asked.

## Pipeline

`gather` (fetch) -> `observe` (read every source onto a `scene::Scene`) -> `export` (group into an `Area`).

The `Scene` is a flat set of lists (buildings, ways, areas, fences, props, lots, yard objects, stores) on the
square's metre grid. Provenance is tracked uniformly via `authority::SourceKind` and `authority::Claim<T>` (ranking
`Register`, `Osm`, `Sensor`, `Overture`, `FineModel`, `AerialHeuristic`, `CoarseModel`, `Prior`), so a later stage can
confirm, correct or drop what an earlier one put there. `observe` runs, in order:

1. **Checks.** Size within 200-800 m, lat within +-85, lon within +-180. `osm::parse` reads the Overpass JSON.
   `align::to_register` moves all of OSM by one offset (up to 7 m) where that puts its buildings clearly better on a
   national outline register's; `found::osm` then reads everything that is not a building, way or area.
2. **Registers on the OSM import.** `swiss::apply_to_osm` (GWR classes retype buildings, AV pools added, small OSM
   pieces of one AV building dropped) and `de::apply_to_osm` (ALKIS functions retype generic buildings, land use added
   where OSM has none). Then `overture::add_missing_buildings` adds register footprints, then Overture and FEMA ones,
   each only where no building already covers it (centroid in, or holding the other's centroid) and no road runs through it.
3. **Roofs no map has** (`roof_homes`), not where a national register outlines every building.
4. **OSM -> Scene** (`build::build_scene`), then `real::drop_duplicate_buildings` (a building 70 %+ inside a bigger
   one is a second copy).
5. **Businesses** (`brands::apply`): a place belongs to the building holding it, else the nearest non-house building
   within 20 m; same brand within 60 m is one store (OSM's record wins); no building near, dropped. The building
   becomes a shop or restaurant unless it is flats or a school.
6. **Lots from parcels** (`real::apply_lots`, `register_lots`, `fr_buildings::apply`, `swiss::mark_lots`,
   `real::split_rows`, `real::join_home_halves`), then **modelled lots** (`lot_net::fill_lots`).
7. **Photo** (`real::apply_aerial`): only a photo of exactly the square (size within 0.5 m).
8. **Elevation** (`real::apply_lidar`, `real::retype_common_outbuildings`, `porches::measure_porches`).
9. **Streets** (`curbs::sections` from registered surfaces, `cross::measure` on photos of 0.25 m or finer,
   `streets::from_osm_sidewalks`, then `priors::fill_streets`).
10. **Lot sides** (`sides::lot_sides`) and the elevation kind.

`curbs::apply` (registered kerbs, carriageways and footways), `reconcile::widths` (a register's carriageway width) and
`curbs::from_cover` (a cover raster's paving) give street widths, verges and sidewalks before the models fill the rest.

### One thing once (`reconcile.rs`)

`export` reconciles the layers, OSM and what was detected, in that order of authority:
- **trees** pair one to one with the nearest within 0.7 of the crown (1.5-4.5 m): the registered position stays and takes
  the measured height and crown; a detection inside 0.6 of a registered crown is the same tree;
- **barriers**: a detection along a registered or mapped line (1.0-1.5 m, 20 degrees) gives its height and only its
  uncovered runs of 1.5 m+ stay; copies within 0.6 m in one source merge; kerbs and watercourses likewise;
- **ground**: covers from a lower source go where over half is already covered, photo paving where over 35 % is (or over
  a mapped pitch, playground or car park); slivers under 6 m2 or 0.8 m wide go; uses merge where they are the same shape;
- **yard features** and detected outbuildings over registered public ground go;
- **fixtures** of one kind within a kind's own distance (manholes 0.8 m, lights 4 m, stops 8 m) are one; a marked
  crossing replaces its unmarked copy;
- **buildings** take storeys where no register or tag gave them, year, frame, units, basement, purpose, entrances, parts;
  a house of 4+ storeys is flats; a "garage" with eaves of 4.5 m+ is a house;
- **streets** take lanes, speed and name from a register line along half their length.

A machine-learned or register outline with no height in the cloud is dropped (a register's only where the photo shows
plants there too); so is a learned outline a newer photo shows as lawn.

### The layer table (`layers.rs`)

One row per source: an id, a title (the credit), where it covers, an `Endpoint` (ArcGIS, Socrata, OGC API Features, WFS
or a GeoJSON template, paged) and a function reading one feature into a `Found`. Adding a city's trees is one row.
Only sources with stated terms that allow reuse are in it.

`export::export` makes one property per lot. A building, feature or tree belongs to the lot holding its centre; a
barrier to the lot within 1 m of its middle point. Buildings are sorted largest first. Pools and hot tubs are yard
features, not water ground. Adjacent side runs with the same barrier and canopy are joined. Values are rounded to
the centimetre. Sources are dropped.

### Import (`build.rs`)

Equirectangular projection about the centre (R = 6 371 008.8 m), x east and y north from the SW corner, rounded to
1 cm. Polygons are clipped to the square (Sutherland-Hodgman); pieces under 3 points or 4 m2 go. Multipolygon outers
are joined by endpoints; inner rings become holes. Building kind from `building`, `shop`, `amenity`; an untagged
`building=yes` from the place's smallest home size (`home_minimums`) to 300 m2, 3 levels or fewer and no
amenity/office/tourism tag is a house; up to 3 levels and without such a tag the role model decides instead. Height: `height`, else `building:levels x 3 + 1`, else a per-kind default.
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
  groups are 1.8 m+ apart, it lies at 3.6-6 m and a tenth of eaves or fewer sit within 0.4 m of it; else 5.55 m (4.6 m
  outside the countries the storeys model learned, where the rule is used alone).
  Under the cut 1 storey, else `round((eave - 1.2) / 2.9)`. Only where no assessor gave storeys. A home with no roof
  fit and a median height of 2.2-9 m gets 1 storey under 5.5 m, else 2.
- *Trees* (`trees`): smoothed canopy maxima 3 m+ tall, 2.5 m apart, off roofs. Each top takes the nearest photo crown
  within max(0.75 x radius, 5 m) and moves it onto the trunk. A crown no top claims is dropped as part of another
  crown or as something low; kept with the canopy height where that is 4 m+; kept without a height
  when the photo is 3+ years newer than the flight and the crown is 2.5 m+ in radius. Unclaimed tops add trees.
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
- *Woods*: canopy over 10 m on 60 %+ of 4 m cells, in pieces of 400 m2+, off lots, mapped ground, buildings and roads.
- *Bridges*: a bridge path's deck height is the median 2-20 m over the ground along its middle half.
- *Porches* (`porches.rs`): low roof cells 2.0-4.5 m up, 0.3-4 m out from the door wall, at least 3 m2 and 1.5 m along.

A raster surface model becomes a cloud of two points per cell (ground at the DTM, a single return at the DSM;
`elevation::georaster_cloud`), so the same code runs; it gives no fences, outbuildings, decks, woods or side barriers.

**Lot sides** (`sides.rs`). A dense cloud (6+ returns per m2) is read along each edge: runs of 2 m+ (gaps under 1 m
bridged) where cells holding band returns have a surface 0.9-2.8 m up within 0.25 m of the line, with their median
height; a hedge where the survey classes half the returns vegetation, else where the mass is as wide beside the line
as on it. A sparser cloud (2+ per m2) says per edge whether a third of it stands at that height.

**Street cross-sections** (`streets.rs`, `cross.rs`). OSM sidewalks first: a footway parallel to a road, 1-9 m beyond
its kerb on both sides, is its sidewalk, and the strip between is verge. Then `cross::section` walks the ground model's
classes (below) out from the centre line every 3 m, away from junctions: carriageway to the kerb, green before the
sidewalk is verge, the sidewalk stops at a lot. Medians over the stations give width, verge, sidewalk and its sides. A
tagged, registered or surveyed width, a registered or mapped sidewalk, and a tagged sidewalk side are kept; a value from the model sets
`width_modelled` or `sidewalk_modelled`. A photo coarser than 0.25 m skips `cross::measure` (on NAIP the model's kerbs
are 3 m too far apart against 35 registered US widths and verge and walk run together) and relies on `priors::fill_streets` instead.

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

**Modelled lots** (`lot_net`, `unet`, `planes`, `partition`). Runs when a home has no lot, or outside North America
when a residential parcel holds 3 or more houses and no flats. `planes::input` draws 20 planes at 0.5 m: registered photo and
near-infrared, height above ground, a flag for each of those three, and the map (footprints, their outlines, roads,
service roads, paths, rail, water, parks and fields, woods, parking, barriers, homes). A ResNet-34 U-Net
(`models/lots.w8`, int8, 24 MB, trained with every source dropped at random) gives the lot mask, the lot line and the
distance to it. `partition::lots` floods basins from the line map (a basin joins its neighbour when the saddle is
shallow), joins basins without a building across a weak line, drops what still has none, and fits each shared arc once
with straight segments, so neighbours share the same corners. Pixels of a source lot are closed to it; a divided parcel
is divided inside its own outline. Marked `surveyed: false`. About 3 s per 400 m square on 24 threads.

## Learned models (`models.rs`, `ground.rs`, `lot_net.rs`, `roles.rs`, `models/`)

Trained on places the describer is never scored on, and compiled in (53 MB). Each fills only what no source gives. Lots
are described under *Modelled lots* above.
- **Roof shape.** A gradient-boosted classifier (flat, gable, hip, shed, complex) on 75 per-building features
  (`models::features`): the footprint's shape; the surface model's height percentiles and slopes; the plane fit's
  shape, planes, eave, ridge, pitch and cover; and the roof returns' normals (12 nearest), where the slopes face
  against the long axis, plane groups and height profiles. Labels: NRW LoD2 (Hiltrup), swissBUILDINGS3D (Uster). It
  runs on every footprint with roof returns, except on a raster surface model (two points per cell: it learned from
  point clouds).
- **Storeys.** A gradient-boosted regressor (rounded) on the same features plus the settled eave, the place's
  one-storey cut, the building kind and the country. Labels: GWR (Uster), BD TOPO (Tournefeuille), OSM levels (Hiltrup).
  It replaces the eave rule in Switzerland, France and Germany only: elsewhere it has no labels and loses to the rule.
- **Ground.** The same network shape and the same 20 planes as the lot model (`models/ground.w8`), 14 classes:
  carriageway, parking, sidewalk, cycleway, other paving, driveway, green, water, bare; and on buildings flat, gable, hip, shed,
  complex roofs. Labels may be sets ("paved", "any roof"): BGT, AV land cover, DC planimetrics, CoSIA, C-CAP, OSM roof
  tags, swissBUILDINGS3D, LoD2. Its cover decides the ground pixels in `detect::classes` where no complete cover raster
  does; colours refine it within a class, a visibly vegetated pixel stays so, and where an impervious raster exists its
  paving must be in it. The roof classes only tell buildings from ground: as roof shapes they lose to "always sloped"
  outside Germany and Switzerland. Needs a photo.
- **Building roles.** Gradient boosting on 22 features of the outline, its neighbours and the streets
  (`roles::features`), labelled by OSM building tags: home, garage, carport, shed, other (in Britain and Ireland, not in its
  training, a "shed" of 18 m2+ is a garage, the rule's answer). Only for an
  outline tagged plain `building=yes`, up to 3 levels, with no amenity, shop, office or tourism tag, whose land
  (allotments, parks, schools, industry), business or BD TOPO use does not already say.
- **Building, street, surface & context priors (`priors.rs`).** Climate-conditioned gradient-boosted models trained
  with strict holdout isolation (`tools/holdout_guard.py`, `tools/env_cache.py` NASA POWER climate cache). Existing
  priors (`height_prior.json`, `storeys_prior.json`, `roof_prior.json`, `roof_material_prior.json`, `wall_prior.json`,
  `style_prior.json`, `street_width.json`, `street_sidewalk.json`, `surface_prior.json`) are retrained holdout-clean,
  with NASA POWER climate features enabled on climate-sensitive targets (`roof_prior`, `roof_material_prior`,
  `style_prior`, `street_sidewalk`, `surface_prior`; `rise_prior.json` unchanged). Four new modelled-fallback models
  fill missing open-dataset context without ever overriding observed data:
  - `demographics_fallback.json` (`tools/train_demographics_fallback.py`, `priors::fill_demographics`): predicts
    household size, children, senior, car availability and owner share (`modelled: true`, targets export-gated on
    beating the holdout baseline).
  - `aadt_prior.json` (`tools/train_aadt_fallback.py`, `priors::fill_aadt`): predicts `Street.aadt`
    (`aadt_modelled: true`) from road class, width, one-way, speed, paved, junction degree, nearby buildings, distance
    to major road and region.
  - `ecology_fallback.json` (`tools/train_ecology_fallback.py`, `priors::fill_ecology`): predicts palm share,
    evergreen share, 11 playable mammal wildlife presence probabilities and top tree genus shares (`modelled: true`).
  - `drainage_fallback.json` (`tools/train_drainage_fallback.py`, `priors::fill_drainage`): US-scoped storm-drain
    inlet spacing (`[10..150 m]`, requires `>= 300 m` road length, `modelled: true`; manhole spacing omitted).
`AREA_DESCRIBER_NO_MODELS=1` turns all of them off (or a list of `roof`, `storeys`, `lots`, `ground`, `roles`).
`AREA_DESCRIBER_DUMP=DIR` writes the roof and storeys training input, `buildings.jsonl`. Retraining:

```
python tools/property/describer_models.py dump|train   roof.json
python tools/building_priors.py                        building height/rise/storeys/roof/wall/style priors
python tools/street_priors.py                          street_width.json, street_sidewalk.json
python tools/surface_priors.py                         surface_prior.json
python tools/train_demographics_fallback.py            demographics_fallback.json
python tools/train_aadt_fallback.py                    aadt_prior.json
python tools/train_ecology_fallback.py                 ecology_fallback.json
python tools/train_drainage_fallback.py                drainage_fallback.json
python tools/lots/fetch.py, ground.py fetch            parcels, photos, heights, Overture tiles, ground registers (areas.txt)
python tools/lots/harness.py build, vec                the crate's own planes for every area
python tools/lots/labels.py, ground.py truth           targets
python tools/lots/net.py, ground_net.py, roles.py, storeys.py   training and validation
python tools/lots/export.py RUN models/X.w8 OUTPUTS    int8 weights
python tools/lots/score.py, streets.py, roofs.py, surface.py   held-out scores
```

The JSON trees are checked against scikit-learn on export (identical). The int8 Rust U-Net gives the same
lot scores as PyTorch within 0.006. How the models score is in [docs/evaluation.md](docs/evaluation.md).

## Module map

| file | role |
|---|---|
| `lib.rs`, `main.rs` | `Sources`, `observe`, `describe*`, data folders, attribution; the CLI |
| `gather.rs` | plan and fetch every source, one `Note` per source |
| `scene.rs`, `export.rs` | the working scene with `Source` tags and door finding; scene -> `area::Area` |
| `build.rs`, `osm.rs`, `osmxml.rs`, `fetch.rs` | projection and OSM import; Overpass JSON parsing, the OSM API fallback, the cached Overpass fetch |
| `net.rs`, `json.rs`, `crs.rs`, `borders.rs`, `region.rs` | curl helpers and disk cache, JSON parser, national grids, country outlines, region codes |
| `overture.rs`, `us_structures.rs`, `parcels.rs` | Overture buildings and places (PMTiles), FEMA footprints; parcel providers |
| `swiss.rs`, `de.rs`, `fr_buildings.rs` | Swiss AV/GWR/swissSURFACE3D/SWISSIMAGE dates, German ALKIS/3D-Messdaten/DOP dates, French BD TOPO |
| `aerial.rs`, `imagery.rs`, `ortho.rs` | NAIP, national orthophotos, MassGIS 15 cm mosaics |
| `lidar/`, `ign_lidar.rs`, `elevation.rs`, `dem.rs`, `cog.rs` | 3DEP fetch, compact cloud, grids, roofs, trees, fences; IGN LiDAR HD; DSM/DTM rasters as clouds; global Terrarium/Copernicus DEM fallback; HTTP Range COG/BigTIFF reader |
| `demographics.rs`, `climate.rs`, `ecology.rs`, `traffic.rs`, `transit.rs`, `civic.rs` | keyless census/housing stock, NASA POWER climatology, GBIF/iNaturalist ecology, AADT traffic counts, GTFS/NTAD/CH transit, civic waste schedules |
| `priors.rs` | climate-conditioned building/street/surface priors and modelled-fallback predictors (demographics, AADT, ecology, US drainage spacing) |
| `detect.rs`, `detect_fine.rs`, `real.rs` | photo classes and yard objects; 15 cm detectors and merge; parcels, photo and cloud applied to the scene |
| `roof_homes.rs`, `porches.rs`, `streets.rs`, `sides.rs` | survey roofs, porches, mapped sidewalks, lot sides |
| `planes.rs`, `unet.rs`, `lot_net.rs`, `partition.rs` | network input planes, int8 U-Net, modelled lots, lot partition and shared edges |
| `ground.rs`, `cross.rs`, `roles.rs` | ground and roof classes, modelled street cross-sections, building roles |
| `found.rs`, `layers.rs`, `reconcile.rs` | what a source found, OSM's furniture and details, the layer table, reconciliation |
| `cover.rs`, `curbs.rs`, `align.rs`, `regional.rs` | cover rasters; street widths from kerbs, surfaces and cover; OSM onto a register; Saxony, Wales, Scotland, AHN5, EA canopy |
| `brands.rs`, `atp.rs` | businesses and their matching, AllThePlaces |
| `nsi.rs`, `brand_colour.rs` | brands for unbranded businesses (Name Suggestion Index, Wikidata chains), brand colours from logos |
| `presets.rs`, `geocode.rs`, `tiles.rs` | named places, address search, menu map tiles |

## Conventions

- **Projection**: one equirectangular projection per square (`build::Projection`); everything is in metres from the
  SW corner. Photos and rasters are requested in EPSG:4326 for the square so the server does the reprojection; clouds
  are reprojected point by point (EPSG:3857, Lambert-93, LV95, UTM32).
- **Determinism**: the same cache gives the same `Area`. Coordinates are rounded to 1 cm, points are sorted into a
  canonical order, RANSAC and point subsets are seeded from the footprint's position, collections are ordered
  (`BTreeMap`, no `HashMap`).
- **Caching**: every download goes through `net::cached` or a source's own cache file and is never fetched twice.
  ATP's run id and Overture's release are cached for a day.
- **HTTP**: the system `curl` (`net.rs`), User-Agent `hidden-neighborhood-mapgen/0.1`, one at a time and one a second per host, `Retry-After` honoured, no retry on
  a 4xx. Only
  coordinates and boxes are sent.
- **Dependencies**: pure Rust and few: `jpeg-decoder`, `jpeg-encoder`, `laz`, `miniz_oxide`, `tiff`, and `area`. No
  HTTP stack, no Parquet or Arrow, no ML runtime (the models run in plain Rust).
- **Attribution**: `lib.rs::attribution` builds `place.attribution` from the sources used.
