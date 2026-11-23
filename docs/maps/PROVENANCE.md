# Map provenance

Source of all map data: © OpenStreetMap contributors, ODbL (see `/ATTRIBUTION.md`). Fetched 2026-11-16.

## Preset extracts (`<data_dir>/presets/<name>.json`, fetched on first use; not in the repository)

Each file is the unmodified response for a 600 m x 600 m square centred on the listed point
(query: `mapgen::fetch::query`, bbox = centre ± 300 m).

| name | centre (lat, lon) | region | source of the file |
|---|---|---|---|
| toronto-annex | 43.6700, -79.4000 | na_east | Overpass API (overpass-api.de), `out geom tags` |
| london-hackney | 51.5450, -0.0553 | uk_ireland | **OSM API 0.6 `map` call**, converted to Overpass JSON by `mapgen::osmxml` (Overpass was at capacity). Only tags the Overpass query would select are kept; geometry and tags are otherwise as served. |
| melbourne-fitzroy | -37.7985, 144.9780 | au_south | Overpass API |
| newyork-parkslope | 40.6710, -73.9780 | na_east | Overpass API |
| berlin-prenzlauerberg | 52.5400, 13.4150 | europe_central | Overpass API |
| amsterdam-jordaan | 52.3750, 4.8830 | europe_central | **OSM API 0.6 map call**, converted as for London (added so the presets include canals/water) |

Overpass files record their `osm3s.timestamp_osm_base` in the header. Note the OSM API fallback returns whole
ways that merely touch the box, and relation members that fall outside the box are absent, so a few multipolygon
rings may be incomplete (they are dropped, see below).

## Transformations (`mapgen::build`)

Source element -> `MapData`, all deterministic (elements processed in OSM id order, coordinates rounded to 1 cm):

* **Projection:** equirectangular around the centre, R = 6371008.8 m; x east, y north, origin at the SW corner of the square.
* **Clipping:** polygons are clipped to the square (Sutherland-Hodgman); lines are clipped and split into pieces. Clipped
  buildings are counted in `BuildReport::buildings_clipped`; polygons with < 3 points or < 4 m² left are dropped.
* **Buildings:** `building=*` ways and relations. Kind from `building`, `shop`, `amenity`:
  school/kindergarten/college -> School; restaurant/cafe/fast_food/pub/bar -> Restaurant; `shop=*`/retail/commercial -> Shop;
  house/detached/semidetached/bungalow/villa -> House; terrace -> Terrace; apartments/residential/dormitory/flats (or `building:levels` >= 5) -> Apartments;
  shed/hut/cabin/greenhouse/barn -> Shed; garage/carport -> Garage; else Other.
  **Heuristic:** an untagged `building=yes` of 50-300 m², <= 3 levels, no amenity/office/tourism tag is classified House
  (`BuildReport::building_kind_guessed_house`; it is the dominant source of Houses in Toronto, Melbourne and New York).
  Height: `height` tag, else `building:levels` x 3 + 1, else a per-kind default.
* **Roads:** `highway` motorway..residential/unclassified/living_street/service; width from `width`, else `lanes` x 3.2, else per-class default.
  **Alleys:** `service=alley`, `service=driveway`. Dropped: parking aisles, drive-through, emergency access, areas, proposed/construction, tunnels.
  **Paths:** footway, path, pedestrian, steps, cycleway, bridleway, track (sidewalks and crossings included). **Railways:** rail, light_rail, tram, subway (not in tunnels), narrow_gauge, funicular, monorail.
* **Areas:** water (`natural=water`, `water=*`, riverbank, reservoir) -> Water; parks/gardens/playgrounds/pitches/grass/meadow/forest/cemetery -> Park;
  private or residential `leisure=garden` -> Yard. Waterway centre lines (river 12 m, canal 8 m, stream 2.5 m, ditch 1.5 m wide unless `width`) are
  buffered into per-segment quads (`waterway_lines_buffered`).
* **Multipolygons:** outer rings are joined by matching endpoints; unclosable rings are dropped; **inner rings (holes) are ignored**
  (`multipolygon_holes_ignored`) because `MapData` polygons have no holes.
* **Region:** coarse bounding-box lookup in `mapgen::region`.
* **Spawn:** first non-blocked point >= road width/2 + 1 m from any road/railway, spiralling out from the centre.

`mapgen stats <name>` prints the `BuildReport` for a preset. Previews: `mapgen preview <name> out.png`
(`docs/maps/*.png`, 2 px per metre, north up).

## Not done here

Procedural fill (yards, fences, bins, trees, lamps...) is a separate step: imported maps contain only OSM geometry.

## Procedural fill (`mapgen::fill`) - synthetic, not from OSM

After the import, `fill::fill(map, seed)` adds everything below from the seed alone (default seed `fill::DEFAULT_SEED`;
`mapgen preview <name> <out.png> <seed>` picks another). Nothing from OSM is moved or removed. Same place + seed = same
`MapData::content_hash()`. `mapgen stats <name>` prints counts of what was added.

* **Region code:** `region::region_code` returns one of the codes defined in `assets/data/species.ron`
  (na_east, na_west, uk_ireland, europe_central, au_east, au_south, nz); the old ISO-style codes (CA-ON, GB-ENG, ...) were
  not defined there and are gone. A test checks every map and every coordinate gets a defined code.
* **Lots:** each house/terrace gets a back yard behind it (the front faces the nearest street, snapped to the building's
  axes; one plot per ~7 m of frontage for rows OSM maps as one footprint), shrunk until it fits on free ground; houses
  with no room get none. Yards get a fence (1.2-1.8 m) or a hedge, and sometimes a deck, shed, garage, compost heap,
  pond, trees and a garden drain.
* **Local style:** per region, bins per house, front or rear bin storage, dumpsters vs bin rows for flats/shops, fence height,
  yard depth, shed/deck/garage odds and streetlight spacing (`fill::style`).
* **Streets:** streetlights (30-40 m, alternating sides), kerb drains (28 m), street trees on roads >= 5 m wide, lamps/drains on alleys, lamps on footpaths.
* **Parks:** trees by area, benches, occasional pond.
* Previews: `cargo run -p mapgen -- preview-all docs/maps` (a test fails if the committed PNGs are stale).
