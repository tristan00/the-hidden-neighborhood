# How mapgen reads its sources

The catalogue of sources is [`sources.md`](sources.md). This page covers how mapgen turns them into a map.

`mapgen sources LAT LON [SIZE]` prints what each source gave for a square, and `tools/probe_sources.py` runs it over
the random test places in `tools/pick_test_places.py` (seed 687113357: 4 per region, plus two California addresses).
Every source is tried wherever it could cover the place (`mapgen::gather`); none depends on another.

## Elevation and imagery

Raster elevation becomes the same point cloud the 3DEP path uses (`elevation::raster_cloud`: a ground point and a
single-return surface point per 0.5 m cell), so roofs, storeys, tree heights and fences come out of
`real::apply_lidar` unchanged. Orthophotos are asked for in EPSG:4326 (ArcGIS ones with pixels square in degrees,
then resampled), in tiles no bigger than each service allows (`imagery.rs`). Without near-infrared the vegetation
stand-in is green over the larger of red and blue, so pool water is not read as lawn.

## Photo detection (all in Rust, `crates/mapgen/src/detect.rs`)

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

## Streets, front yards, interiors

* **Streets** (`streets.rs`): every road is crossed by profiles every 4 m on the photo (the 15 cm leaf-off one where
  there is one); the carriageway's edge, the grass verge and the sidewalk are read off each and their medians kept
  (canopy-hidden, junction and driveway profiles dropped). Widths are measured on 12 of 17 Arlington roads, 4 of 6 in
  Framingham, 3 of 13 in Bay View. Sidewalks from the photo are not reliable yet (summer canopy in NAIP; in the
  spring photo dormant lawns and sanded roads are as grey as concrete), so mapped OSM sidewalks are used first
  (`streets::from_osm_sidewalks`: a footway parallel to a road beyond its kerb on both sides is its sidewalk).
  Parking lanes follow the carriageway width (9.5 m: both sides, 7.2 m: one side) and get generated parked cars; the
  15 cm photo's real parked cars are kept.
* **Front yards**: driveways (photo; paving that reaches within 3 m of a road is a driveway even when the kerb
  and verge separate it from the asphalt), lawns (the lot), front fences and walls (LiDAR fence lines, not invented:
  the fill fences only back and side lot lines), porches (`porches.rs`: LiDAR's low roof in front of the door; generated
  only where no cloud covers the map), trees (photo and LiDAR).
* **Interiors**: every building, generated; see [`interiors.md`](interiors.md).

## Brands and stores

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
