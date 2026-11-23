# Chain-store (brand) points: AllThePlaces and Overture places

Status: both sources are fetched, decoded and saved as offline fixtures (`crates/mapgen/src/atp.rs`,
`crates/mapgen/src/overture.rs`, both giving `atp::BrandPoint`). Neither is wired into `build_from_sources` yet:
matching points to footprints and choosing a look per brand still has to be scoped.

Test square: `us-natick-rt9`, 300 m centred on 42.2990, -71.3858 (Route 9 at the Natick Mall, Massachusetts: the
mall's south wing, the Sherwood Plaza strip and their car parks). Box (s, w, n, e) = 42.297651, -71.387624,
42.300349, -71.383976. Fixtures: `crates/mapgen/fixtures/us/us-natick-rt9/{atp,overture}_42.29765_-71.38762_42.30035_-71.38398.{json,txt}`.
Measured 2026-11-22.

| Source | Cost to get and process | What only it adds here | Verdict |
|---|---|---|---|
| **AllThePlaces** (weekly PMTiles of store-locator scrapes) | 1 small JSON a day (`runs/latest.json`) + **3 range requests, 42 kB, 1.2-1.7 s** per square; no new crate (own PMTiles + MVT reader, ~500 lines; gzip by `miniz_oxide`) | **opening hours** (8 of 23 points), `brand:wikidata` on every branded point, OSM-style categories; mall-interior chains OSM lacks (Hollister, Abercrombie Kids, GameStop, Yankee Candle, Gong Cha, Dunkin') | **Worth it.** It is cheap and gives the only hours we have. Not reliable alone: a weekly run can drop whole chains, and some stores are geocoded 100-300 m off. |
| **Overture places, PMTiles** (`tiles.overturemaps.org/<release>/places.pmtiles`) | 1 small JSON a day (STAC catalog) + **3 range requests, 161 kB, 0.7-0.9 s**; no new code beyond the ATP reader (+ a category table) | the most places (42 kept of 46); positions within 3-28 m of OSM for every chain both have; chains OSM and ATP lack (Spirit Halloween, Puttshack, For Eyes, Gentle Dental, The Children's Place, True Religion, Haagen-Dazs, Petco, Dave & Buster's) | **Worth it, read through PMTiles**, as a second source to confirm or place a chain. Brand field sparse (15 of 42, Wikidata on 1), no hours, some stale records. |
| Overture places, GeoParquet (S3) | 1 file of 772 MB chosen by STAC bbox; **3.15 MB footer + ~0.65 MB of column chunks** (DuckDB: 1 HEAD + 10 GET, 4.0 MiB, 1.4 s); in Rust needs Thrift, ZSTD, Parquet page and nested-level decoding or the heavy `parquet`/`arrow` crates | nothing over the PMTiles: same 46 records (ids identical, positions within 1 m) | **Not worth it.** 25 times the bytes and a decoder stack for the same data. |
| OSM `brand=*` (Overpass, already fetched for the map) | none extra | the footprint the store is in (ways for the big boxes) | Baseline. 12 brand-tagged objects in the square. |

## AllThePlaces (`atp.rs`)

* **Access.** `https://data.alltheplaces.xyz/runs/latest.json` gives the run id and `pmtiles_url`
  (run `2026-11-14-13-32-33`: spiders ran 2026-11-14 13:32Z .. 2026-11-18 12:25Z, 5,843 spiders, 41.7 M lines;
  archive `https://alltheplaces-data.openaddresses.io/runs/2026-11-14-13-32-33/output.pmtiles`, 6.18 GB). The
  JSON is cached for a day (`<cache>/atp/latest.json`; a stale copy is used if the fetch fails). The run's
  `parquet_url` answered 404 this week, so the PMTiles are the only range-readable form.
* **Archive.** PMTiles v3, tippecanoe 2.78, one layer `alltheplaces`, z0-15, gzip directories and tiles, MVT.
  Points are clustered only below z15 (`--cluster-distance=25`, `--cluster-maxzoom=g`); at z15 no feature in the
  square carries `clustered`. So the reader always uses the header's max zoom.
* **Reading a square** (`atp::read_tiles`, shared with Overture): bytes 0-16383 (header + the 5.6 kB root
  directory; the spec keeps both in the first 16 KiB), the leaf directory that holds the z15 tile ids (8.8 kB),
  then each z15 tile touching the box (here one tile, 17.3 kB, 114 points). Tile ids are the PMTiles Hilbert
  index; directories are varint columns (ids as deltas, run lengths, lengths, offsets with "0 = right after the
  previous"). The MVT reader decodes layers, keys, values (string, float, double, int, uint, sint, bool) and
  point geometry (MoveTo with zigzag deltas). Points outside 0..extent belong to the neighbour tile (tippecanoe's
  buffer) and are skipped, then everything outside the box is dropped. Every range is cached under
  `<cache>/atp/<run id>/<offset>_<length>.bin`, so a square costs nothing more until the next weekly run.
* **Checked** against the run's per-spider GeoJSON (`.../output/barnes_and_noble_us.geojson`, `starbucks_us`,
  `the_cheesecake_factory`): decoded positions agree to 0.1 m (the z15 grid is 0.22 m here).
* **What the tiles carry.** All the spider's OSM-style tags. On the 23 points in the square: `@spider`,
  `@source_uri`, `name`, `brand`, `brand:wikidata`, `shop` / `amenity` / `man_made`, `opening_hours`, `addr:*`,
  `phone`, `website`, `ref`, `branch`, `operator*`, `cuisine`, `drive_through`, `takeaway`, `clothes`,
  `socket:*` and `capacity` (chargers), `collection_times` (post box), `image`, `contact:*`, `nsi_id`, `start_date`.
  So **hours: yes**, in OSM `opening_hours` syntax, where the store locator publishes them (8 of 23 here; 8 of the
  14 branded). **Categories: yes**, as OSM tags (every point here has one). `BrandPoint.category` takes the first
  of `shop, amenity, healthcare, office, leisure, tourism, craft, emergency, man_made`.
* **Licence.** The site's "License" section: the downloads and their data are "released under Creative Commons'
  CC-0 waiver"; the spider code is MIT. No attribution is required; we credit it anyway (`atp::LICENCE`, the
  fixture note).
* **Found in the square: 23 points**, 14 branded (13 brands) + 9 unbranded infrastructure:
  Abercrombie Kids, Bank of America (2 walk-up ATMs), Barnes & Noble, Dunkin', GameStop, Gong Cha, Hallmark,
  Hollister, Red E (EV charger), Skechers, Starbucks, The Paper Store, Yankee Candle; 4 Jolt EV chargers (no
  brand tag), 4 MassDOT manholes, 1 USPS collection box.
* **Quirks.** Mall stores get mall-ish points: Hollister and Abercrombie Kids share one coordinate; GameStop's
  `name` is "Natick Mall". The `hallmark` spider lists The Paper Store (a Hallmark retailer) as brand Hallmark,
  20 m from The Paper Store's own point: one shop, two brands. Some spiders geocode badly: California Pizza Kitchen
  121 m, The Cheesecake Factory 132 m, Carter's 317 m from the OSM store, all outside the square.
* **Reliability of a run.** In this run `mcdonalds_us` returned 190 features with 3 errors (the chain has about
  13,000 US restaurants) and `crateandbarrel` returned 0 with 2 errors (`stats/_results.json`). So the McDonald's
  just north of the square (42.30054, -71.38348, 21 m outside it) would be missing in this week's data even with a
  larger box. A use in the game should keep the last good run per spider, or accept a missing chain.

## Overture places (`overture.rs`)

* **Release.** `https://stac.overturemaps.org/catalog.json` names `latest` = `2026-11-18.0` (schema 2.0.0); cached
  for a day. The release's places catalog links the theme's PMTiles (`rel: pmtiles`):
  `https://tiles.overturemaps.org/2026-11-18.0/places.pmtiles` (20.2 GB, one layer `place`, z14 only, planetiler).
  The place collection has 90,295,748 rows in 16 GeoParquet files (712-836 MB each, 256-512 row groups), each STAC
  item with its bbox.
* **GeoParquet, worked out and measured.** The STAC items' bboxes pick one file for Natick
  (`part-00006-...zstd.parquet`, 771.5 MB, 512 row groups of ~11k rows). Its footer is 3.15 MB of Thrift; the
  row-group statistics on `bbox.xmin/xmax/ymin/ymax` leave one row group (#105, 10,506 rows, 1.47 MB); the 14 columns
  a `BrandPoint` needs are 0.65 MB, ZSTD. DuckDB (Python, evaluation only) did it in 1 HEAD + 10 GETs, 4.0 MiB,
  1.4 s, 46 rows. In Rust, either the `parquet` crate (Thrift, ZSTD/Snappy/Brotli/LZ4/flate2 codecs, and Arrow for
  nested columns: a large dependency tree, partly C) or an own reader: Thrift compact protocol for the footer, a
  ZSTD decoder (`ruzstd`, pure Rust), dictionary + RLE/bit-packed pages, Dremel repetition/definition levels for
  the nested `names`, `brand`, `sources`, `taxonomy` columns, WKB points. That is 1,000+ lines for data the
  PMTiles give whole.
* **PMTiles, used.** Same reader as ATP: header + root (16 KiB), one leaf directory (9.4 kB), one z14 tile
  (135.5 kB, 665 places). 161 kB, 0.7-0.9 s. The tiles carry the full record: `id`, `@name`, `names`, `brand`,
  `basic_category`, `taxonomy`, `confidence`, `operating_status`, `sources`, `addresses`, `phones`, `websites`,
  `socials`, `emails`, `version` (nested fields as JSON strings, parsed with `crate::json`). Compared with the
  Parquet query: the same 46 ids, positions within 1 m.
* **Kept:** places with `confidence >= 0.5` and `operating_status` open or absent: 42 of 46 (dropped: 3 under 0.5,
  Johnny Rockets "permanently_closed"). `category` maps `taxonomy.primary` (else `basic_category`) to an OSM tag
  (`overture::CATEGORY_MAP`; `*_restaurant`, `*clothing_store` by suffix), else `overture=<category>`.
  `opening_hours` is always empty: **Overture has no hours**. `source` is `overture:<datasets>` without Overture's
  own signal entries.
* **Licence.** No theme-wide licence; per source (docs.overturemaps.org/attribution): Meta, Microsoft, PinMeTo,
  Krick, RenderSEO, DAC, BrightQuery, Birdeye, Uberall, OpenTravel Alliance under CDLA Permissive 2.0; Foursquare
  under Apache 2.0 with a NOTICE; AllThePlaces CC0. Suggested credit "Overture Maps Foundation, overturemaps.org".
  Sources in the square: meta 22, Microsoft 10, Foursquare 4, BrightQuery 3, BrightQuery+meta 1, Uberall 1,
  AllThePlaces+BrightQuery 1.
* **Found in the square: 42 places, 15 with a brand** (15 brands): Barnes & Noble, California Pizza Kitchen,
  Carter's, DICK'S Sporting Goods, Dellaria Salons, For Eyes, Gentle Dental, MOM's Organic Market (brand name
  "MOM's Organic Market - Waldorf", another branch's), Puttshack, Quevos, SKECHERS, Spirit Halloween, Starbucks,
  The Cheesecake Factory, spavia day spa. Only Spirit Halloween (which came from ATP) has a Wikidata id.
  27 places have no brand, among them chains by name only: The Children's Place, True Religion, Haagen-Dazs, Petco
  Grooming, Dave & Buster's, Zoup!, eyebobs, Bank of America ATM, The Paper Store, Skechers Warehouse Outlet (a
  second Skechers record), and independents (Zaftigs, Joan & Ed's Deli, Minerva, Hot Doogy, ...).
* **Quirks.** Stale records marked open: dressbarn (the chain closed its stores in 2019-20), Jenny Craig (closed its
  centres in 2023), Ivivva (closed most stores in 2017), Marbles: The Brain Store. Six places sit on one point
  (42.30004, -71.38508), a mall-wide fallback location.

## Overlap in the square (brand-tagged OSM objects, centre inside the box)

Distances from the OSM node or way centre to the same chain's point; "-" = not in the square.

| Chain (OSM `brand`) | OSM | ATP | Overture |
|---|---|---|---|
| American Girl | way | - (no spider) | - |
| Bank of America (ATM) | node | 3 m | 3 m (no brand field) |
| Barnes & Noble | node | 13 m | 8 m |
| California Pizza Kitchen | way | - (121 m off, outside) | 14 m |
| Carter's | node | - (317 m off, outside) | 28 m |
| Crate & Barrel | way | - (spider failed this run) | - |
| Dick's Sporting Goods | node | - (none within 400 m) | 9 m |
| Red E (charger) | node | 3 m | - |
| Skechers | node | 28 m | 16 m |
| Starbucks | node | 10 m | 13 m |
| The Cheesecake Factory | way | - (132 m off, outside) | 4 m |
| The Paper Store | node | 9 m | 9 m (no brand field) |
| **in the square** | **12** | **6** | **9** |

Chains not brand-tagged in OSM: ATP adds 7 (Abercrombie Kids, Hollister, GameStop, Yankee Candle, Gong Cha,
Dunkin', Hallmark) plus the Jolt chargers; Overture adds 8 with a brand (Spirit Halloween, Puttshack, For Eyes,
Gentle Dental, Dellaria, Spavia, MOM's, Quevos) and 11 more chains by name only (four of them stale). ATP and Overture share only 5
chains in the square (Bank of America, Barnes & Noble, Skechers, Starbucks, The Paper Store); OSM lists MOM's
Organic Market by name without a brand tag.

Macy's is brand-tagged in OSM as the building that reaches into the square; its centre (42.30060) is outside, and
ATP puts its store 419 m away.

## Verdict

* Use **ATP** for hours and Wikidata ids, **Overture (PMTiles)** for coverage and positions, **OSM** for which
  footprint a store is in. Each misses chains the others have; none is complete for a mall.
* Matching should go by `brand:wikidata` where present, else normalised brand or name (Overture's own brand field
  is too sparse to rely on), within about 30 m of a footprint, preferring Overture's or OSM's position over ATP's
  when they disagree by more than that.
* Do not build the GeoParquet reader: the PMTiles carry the same records for 4 % of the bytes and no new code.
* Caveats to carry into the game: ATP runs drop chains in a given week; Overture keeps closed stores; neither
  places a mall store inside the mall.
