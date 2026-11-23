# Map data sources: what each costs and what only it adds

The request: use free sources that need no key, judge each by how hard it is to get and process against the
detail it adds that no easier source gives, and use the ones that are worth it. US first. Everything shipped is
Rust; `reference/neighborhood-intel/` (Python) was read for sources and methods only.

Status after the source-coverage pass (2026-11-22). "Used" means wired into `mapgen::build_from_sources` through `mapgen::gather`.

| Source | Cost to get and process | Detail only it adds | Verdict |
|---|---|---|---|
| **OSM / Overpass** | one JSON query per square, already used | buildings, ways, water, parks; now also `barrier=*` (fences, walls, hedges, retaining walls), `natural=tree` / `tree_row`, `leisure=swimming_pool` | **Used.** Global. US suburbs map few fences or trees, so in practice the next two sources carry the yards. |
| **Tax parcels and cadastres** (ArcGIS REST or WFS, keyless) | one paged GeoJSON query per square (~40-50 kB for 300 m); plain JSON, no new crate | **real lot lines** (so yards have their real size and shape and fences stand on real boundaries); in Massachusetts also assessor **storeys** and **year built** | **Used** wherever a service covers the place: see the coverage table below. Table in `parcels::PROVIDERS` (most specific first; each covering service is tried until one has parcels in the square). Only geometry and building fields are requested, never owner names or addresses. The reference's Livermore city service no longer answers (its parcel layer is gone), which is why statewide services were chosen over per-city ones. |
| **NAIP aerial imagery** via Planetary Computer (STAC search + crop service, keyless) | three HTTP requests per square (search, RGB crop, near-infrared crop), ~0.6 MB of JPEG for 300 m at 0.3 m; one small pure-Rust crate (`jpeg-decoder`) | where things **really are in the yard**: pools, hot tubs, patios, driveways, decks, beds, trampolines, outbuildings OSM lacks, every tree crown and its size; vegetation index from the near-infrared band | **Used** for every US square (`gather.rs`; until 2026-11-22 `load_area` asked for it only where a parcel service existed, so in Massachusetts and Wisconsin only). 0.3-0.6 m, with near-infrared. Covers the contiguous US. |
| USGS National Map imagery (`basemap.nationalmap.gov`, keyless export) | one request, BMP/JPEG at any size | nothing NAIP lacks; RGB only, and here coarser than NAIP 2023 | Not used. Fallback candidate. |
| **MassGIS 2025 orthophotos** (keyless ArcGIS tile cache, 15 cm, leaf-off spring, colour-infrared at 22 cm) | ~132 colour + ~42 infrared tiles (3.3 MB, 3.5 s) per 300 m square, resampled onto NAIP's grid; pure-Rust JPEG encode/decode | twice NAIP's resolution and leaf-off: raised beds in rows, play sets, trampolines, cars, greenhouses, sharper pool and deck outlines; the ground under deciduous trees; carriageway widths where summer canopy hides the street | **Used** in Massachusetts (`ortho.rs`, `detect_fine.rs`; merged with NAIP: the sharper outline wins, NAIP keeps what only it sees). Details, hand-checked precision and recall: [`ortho_notes.md`](ortho_notes.md). |
| **USGS 3DEP LiDAR** (EPT/LAZ on the public `usgs-lidar-public` bucket, keyless; coverage from its boundary index) | 34-99 octree nodes per 300 m square (8-30 MB, 3-7 s), one pure-Rust crate (`laz`); fixtures thinned to 1.5-3 MB | **roof shape, pitch, ridge direction, eave and ridge height** (RANSAC planes), **storeys** where no assessor gives them, **tree heights** and the trees a photo missed, **fence lines** and hedges on lot lines, **porches**, whether a photographed "shed" stands up at all | **Used** wherever 3DEP covers the square (almost all of the contiguous US; until 2026-11-22 only where a parcel service also existed): `lidar.rs`, `real::apply_lidar`. A live map keeps the fixtures' point density (`lidar::budget_for`). Details: [`lidar_notes.md`](lidar_notes.md). |
| Overture buildings (GeoParquet on S3) | Parquet/Arrow crates, HTTP range reads | ML footprints where OSM has none | Later, for places where OSM footprints are missing (not the case in the US fixtures). |
| **Overture places** (the release's places PMTiles, keyless) | 3 range requests, 161 kB, under 1 s per 300 m square; reuses the ATP reader (the GeoParquet route costs 4 MB and a Parquet stack for the same records) | the most places, positioned within 3-28 m of OSM; chains OSM and ATP lack. No hours; brand field sparse; some stale records | **Fetched** (`overture.rs`, Natick fixture), not used yet. Details: [`brands_notes.md`](brands_notes.md). |
| **AllThePlaces** (weekly PMTiles of store-locator scrapes, CC-0) | 3 range requests, 42 kB, ~1.5 s per square; own PMTiles + MVT reader, no new crate | chain-store points with `brand:wikidata`, OSM-style categories and **opening hours** | **Fetched** (`atp.rs`, Natick fixture), not used yet. A weekly run can miss whole chains. Details: [`brands_notes.md`](brands_notes.md). |
| USGS NHD | one ArcGIS query | creeks and channels | Low: OSM water already covers the fixtures. |
| OSM sidewalks (`footway=sidewalk`, already in the Overpass answer) | nothing extra | where a street really has sidewalks and how wide its grass verge is | **Used** (`streets::from_osm_sidewalks`): a footway parallel to a road beyond its kerb on both sides is its sidewalk. 13 in Arlington, 31 in Bay View, none in Framingham. |

## Coverage by region (2026-11-22)

Every source is tried wherever it could cover the place (`mapgen::gather`); none depends on another. `mapgen sources
LAT LON [SIZE]` prints what each gave for a square, and `tools/probe_sources.py` runs it over the random test places
in `tools/pick_test_places.py` (seed 687113357: 4 per region, plus two California addresses). Building footprints come
from OSM, plus Overture's buildings (OSM conflated with Microsoft and Google ML footprints) where OSM lacks them.

| Region | Lot lines | Aerial photo | Elevation (roofs, storeys, trees, fences) |
|---|---|---|---|
| US | statewide or county ArcGIS: MA, WI, CO (Denver first), UT (Salt Lake County: storeys and year built), MN (Ramsey County: storeys and year built; statewide opt-in layer), TX (Collin County), CA (Santa Clara, Alameda; CAL FIRE statewide) | NAIP 0.3-0.6 m + NIR; MassGIS 15 cm in MA | USGS 3DEP point clouds |
| Canada | Toronto, Mississauga, London ON (city ArcGIS). Quebec's cadastre answers keyless but states no open licence: not used | Ontario SCOOP/SWOOP/COOP 0.16 m + NIR; Quebec continuous imagery (WMS, RGB) | NRCan HRDEM 1 m DSM + DTM (WCS 1.1.1) |
| Australia | NSW and Queensland state cadastres (ArcGIS). South Australia's is not open data: not used | NSW 7 cm, Queensland 10 cm (RGB only) | none keyless at 1 m with a surface model (ELVIS needs an order form; Queensland has a 1 m DTM only) |
| Netherlands | Kadaster BRK (WFS, CC0) | PDOK Luchtfoto 8 cm + NIR | AHN 0.5 m DSM + DTM (WCS 2.0.1) |
| France | IGN Parcellaire Express (WFS) | IGN BD ORTHO 20 cm + IRC | IGN high-resolution MNS + RGE ALTI (WMS GeoTIFF) |
| Germany, Hessen | ALKIS answers in GML only: not wired yet | DOP20 + CIR (WMS) | DOM1 + DGM1 (WCS 2.0.1) |
| England | INSPIRE polygons only as per-council GML zips in British grid: not wired yet | none keyless at 0.5 m (APGB is licensed) | Environment Agency LiDAR composite 1 m DSM + DTM (WCS 2.0.1) |

Raster elevation becomes the same point cloud the 3DEP path uses (`elevation::raster_cloud`: a ground point and a
single-return surface point per 0.5 m cell), so roofs, storeys, tree heights and fences come out of
`real::apply_lidar` unchanged. Orthophotos are asked for in EPSG:4326 (ArcGIS ones with pixels square in degrees,
then resampled), in tiles no bigger than each service allows (`imagery.rs`). Without near-infrared the vegetation
stand-in is green over the larger of red and blue, so pool water is not read as lawn.

Known gaps at the test places: Plano TX has no 3DEP cloud; Adelaide (Norwood SA) has no keyless photo, elevation or
lot lines; Reading has no photo or lot lines; Kassel has no lot lines; Australian elevation has no surface model;
Overture holds only about half of Mosman's buildings (Microsoft's footprint files or Overture's GeoParquet would fill
them).

## Methods (all in Rust, `crates/mapgen/src/detect.rs`)

No learned models. The reference found OWLv2 + SAM "strong on roofs and pools, weak on trees, cars, fences and
sidewalks at NAIP resolution", and the classical methods below get the pools and trees right on the fixtures, so
an ONNX runtime is not worth its weight yet.

1. **Registration**: the whole photo is shifted (up to 3 m) to put the most non-vegetation under the OSM
   footprints; then each building's roof lean (relief displacement, up to 2.4 m) is found the same way and
   everything between footprint and leaned roof is masked, so roof edges do not become "patios".
2. **Pixel classes** from NDVI (near-infrared), brightness, saturation and texture judged over about a metre:
   pool water (blue, low NIR), lawn, canopy, shadow, paving, soil/mulch/timber, dark objects. Roofs and paving
   have the same brightness here (measured: medians 125 vs 140), so they are told apart by geometry, not colour.
3. **Objects** from connected pieces: minimum-area rectangle when the piece fills it, else convex hull.
   Pool 9-250 m², hot tub under 7.5 m²; paving touching a way is a driveway, else a patio; timber against the
   house is a deck; small rectangles of soil are raised beds (0.3 m imagery only); round dark pieces on grass are
   trampolines; compact rectangles away from the house near a lot line are sheds/garages.
4. **Trees**: crown centres are maxima of the distance to the canopy's edge, which is also the crown radius
   (tree height is guessed from it until LiDAR is in).

Known weak spots, visible on the comparison pages (`docs/maps/us/`): beds vs. mulch borders vs. bare ground are
hard to tell apart at 0.3 m; no trampolines were found in the three squares; hedges are guessed from canopy along a
lot line (LiDAR would separate hedge from overhanging tree); OSM footprints that miss a wing still leave some
"patio" on roofs.

## Streets, front yards, interiors (second iteration)

* **Streets** (`streets.rs`): every road is crossed by profiles every 4 m on the photo (the 15 cm leaf-off one where
  there is one); the carriageway's edge, the grass verge and the sidewalk are read off each and their medians kept
  (canopy-hidden, junction and driveway profiles dropped). Widths are measured on 12 of 17 Arlington roads, 4 of 6 in
  Framingham, 3 of 13 in Bay View. Sidewalks from the photo are not reliable yet (summer canopy in NAIP; in the
  spring photo dormant lawns and sanded roads are as grey as concrete), so mapped OSM sidewalks are used first.
  Parking lanes follow the carriageway width (9.5 m: both sides, 7.2 m: one side) and get generated parked cars; the
  15 cm photo's real parked cars are kept.
* **Front yards**: driveways (photo; paving that reaches within 3 m of a road is a driveway even when the kerb
  and verge separate it from the asphalt), lawns (the lot), front fences and walls (LiDAR fence lines, not invented:
  the fill fences only back and side lot lines), porches (`porches.rs`: LiDAR's low roof in front of the door; generated
  only where no cloud covers the map), trees (photo and LiDAR).
* **Interiors**: every building, generated; see [`interiors.md`](interiors.md).

## Brands and stores (used)

Every business becomes a `sim::map::Store` in the building it stands in (`brands.rs`): its name, its chain (brand and
Wikidata id), what it is (`StoreCategory`, from the OSM-style `shop=`/`amenity=` tag) and its weekly opening hours
(OSM `opening_hours`, else the category's usual hours). Sources, in order (a later one fills in what an earlier one
lacks, never adds the same store twice):

1. OSM: one more Overpass query per square (`brands::poi_query`: shops, food and service amenities, anything with
   `brand`), saved as `pois_<bbox>.json` next to the extract and bundled for the presets (`data/pois/`). If Overpass
   is down, the OSM API map call gives the same (`osmxml::to_poi_json`).
2. AllThePlaces (`atp.rs`): store-locator points, with hours and Wikidata ids; chains OSM has not mapped.
3. Overture places (`overture.rs`, its PMTiles copy, not the GeoParquet): more chains, no hours.

Details, costs and the overlap in the Natick square: [`brands_notes.md`](brands_notes.md). What a store changes:

* the building's kind (shop or restaurant), and its inside (`interior.rs`): a supermarket's aisles of stocked
  shelves, fridges and checkouts; a restaurant's dining room and kitchen; a pharmacy, hardware or pet store's
  shelves and the food they really carry; a building holding several stores is split into units along its front,
  one per store, each with its own door (a mall: 30 m deep units, the anchor store behind them); big stores have more
  sales floor upstairs, small ones flats;
* the dumpsters behind it (`brands::add_dumpsters`: three behind a supermarket, two behind a restaurant, one otherwise);
* its doors (`brands::apply_hours`): open in business hours, the gap under a shut door otherwise (the sandbox uses
  `--hour`, a Wednesday);
* its look in the client: a lit sign per store over the door, its colour picked from the game's own palette by
  the brand name (every branch of a chain alike), an emblem for the category, a glass shopfront for stores that sell
  things, an awning for food places. No brand's logo or artwork is reproduced; the name is data (the sandbox HUD shows
  it, with whether the store is open).
