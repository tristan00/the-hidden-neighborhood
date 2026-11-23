# USGS 3DEP LiDAR (`crates/mapgen/src/lidar.rs`)

Status: fetched, decoded, saved as compact fixtures and turned into products (ground model, roofs, trees, fences,
hedges, height statistics), and **used** by `build_from_sources` through `real::apply_lidar` (roofs, storeys, tree
heights, added trees, fences and hedges on lot lines, flat "sheds" dropped) and `porches.rs`. `load_area` fetches it
for any square 3DEP covers.

| Source | Cost to get and process | Detail only it adds | Verdict |
|---|---|---|---|
| **USGS 3DEP LiDAR** (EPT/LAZ on the public `usgs-lidar-public` S3 bucket, keyless) | 1 index download (8.8 MB, once), 1 `ept.json`, a few hierarchy JSONs, then 34-99 LAZ octree nodes per 300 m square (8-30 MB, 3-7 s here). One new pure-Rust crate (`laz`). Decoding and products take under 1 s per square in release. | Heights: **roof shape, pitch, ridge direction, eave and ridge height, storeys**; **tree tops and heights**; **fence lines and hedges** as real objects; height above ground anywhere (shed vs patio, hedge vs lawn). | **Worth it.** Covers almost all of the contiguous US. The fixtures hold a thinned copy (1.5-3 MB each). |

## How it is fetched

1. **Which work units cover the square.** The bucket's boundary index
   `https://raw.githubusercontent.com/hobu/usgs-lidar/master/boundaries/resources.geojson` (one polygon per EPT
   resource, kept by the bucket's maintainers; 2,284 resources) is downloaded once and cached. Every resource whose
   polygon touches the square is a candidate. They are sorted newest first by the year in the name
   (`..._2021`, `..._2017_LAS_2019` gives 2017, `..._B22` gives 2022). The first candidate whose points cover
   at least 95 % of the square's 5 m cells is used. Otherwise the best of the first three is used.
   Checked against a plain bucket listing (`?list-type=2&delimiter=/&prefix=MA_`, `WI_`): the index lists every
   MA and WI work unit the bucket has.
2. **`ept.json`**: bounds, `boundsConforming`, SRS (EPSG:3857 for all three units; the code refuses anything
   else) and `dataType: laszip`. The schema scales are 0.01 m (MA 2021), 0.001 m (WI) for X/Y.
3. **Octree walk**: starting from `ept-hierarchy/0-0-0-0.json`, only nodes whose cube touches the square plus
   10 m are visited, all the way to the leaves (EPT is additive, so the union is every point). Sub-hierarchy files
   (`-1` counts) are loaded when reached. MA 2021 leaves are depth 11 (81 m cubes in 3857 units, about 60 m on
   the ground).
4. **LAZ**: nodes are downloaded 8 at a time through `net::cached` + `net::get_retry` (system curl) and decoded
   with the `laz` crate (point formats 0-10; both MA 2021 and WI nodes are LAS 1.2, point format 1 with extra bytes: 29- and 33-byte records). Each point
   goes EPSG:3857 -> lat/lon (spherical Mercator inverse) -> map metres (`Projection::project`).
5. **Cache**: raw files under `<cache_dir>/lidar_raw/<work unit>/...`. The compact cloud is saved as
   `lidar_<s>_<w>_<n>_<e>.bin` + `.txt` in `cache_dir` (`fetch_cached`). For the fixtures, `for_fixture` keeps
   the raw files outside the repo (`$MAPGEN_LIDAR_CACHE`, default `<temp>/mapgen-lidar`). Re-fetching from an
   empty cache gave byte-identical fixture files.

No new code in `net.rs`: whole node files are fetched (EPT nodes are separate small files), so no range-request
helper was needed.

**Heights.** Z is metres as delivered. The SRS gives no vertical datum, but the values are orthometric (NAVD88):
ground is 31-56 m in Arlington, 65-84 m in Framingham, 187-200 m in Bay View (Lake Michigan is at 176 m;
ellipsoid heights would be about 30-35 m lower). Products only use heights above the DTM.

**Classes the work units carry** (checked on the full clouds):

- `MA_CentralEastern_1_2021`: 2 ground; 6 building; 3/4/5 split by **height band** (3 = 0-2 m, 4 = 2-5 m,
  5 = above 5 m), so they are "neither ground nor roof", not vegetation as such. Fences come out as 3 or 4.
  Also 1 (returns at ground level, ~0.03 m up, 5-8 % of points), 7/18 noise, 9 water, 20 (143 points just
  below ground).
- `USGS_LPC_WI_SEWRPC_2017_LAS_2019`: only 1 (unclassified), 2 (ground) and 7 (noise). Buildings and
  vegetation come from point structure: local plane fit and multiple returns, as in the reference.

## The fixtures

| | Arlington MA | Framingham MA | Bay View WI |
|---|---|---|---|
| Work unit | `MA_CentralEastern_1_2021` | `MA_CentralEastern_1_2021` | `USGS_LPC_WI_SEWRPC_2017_LAS_2019` (also covered: `MA_NE_CMGP_Sandy_Z19_A1_2015` for Arlington, older, not used) |
| Acquired (GPS time of the points) | 2021-03-20 (leaf-off) | 2021-03-21 (leaf-off) | **2015-04-01** (leaf-off; the name says 2017, the points say 2015) |
| Points in square + 10 m | 2,370,137 (23.1 /m²) | 2,148,352 (21.0 /m²) | 508,024 (5.0 /m²) |
| Download | 79 nodes, 27.7 MB, 6.3 s (includes the 8.8 MB index) | 99 nodes, 29.8 MB, 6.3 s | 34 nodes, 8.5 MB, 2.8 s |
| Fixture | 890,433 points, 2.96 MB | 867,972 points, 2.97 MB | 508,011 points (all), 1.54 MB |
| Shift onto OSM footprints | 2.0 m E | 0.5 m W, 1.5 m S | 1.0 m E, 0.5 m S |

**Compact format** (`encode`/`decode`, magic `UL3DEP2`): a text header (work unit, year, date, counts), then
one deflate stream (`miniz_oxide`) of a point count per 2.56 m tile and five byte planes: x step within the
tile, y offset (cm), height (cm, two bytes above the file's lowest point), and class code (3 bits) with the
return-number/number-of-returns pair (5 bits). That is about 3.4 bytes per point. Positions and heights are
kept to the centimetre. Classes are 1, 2, 3, 4, 5, 6, 9 and 17; anything else becomes 1, and noise is dropped.

**Thinning** (only when a cloud would exceed 3,000,000 bytes) keeps points in this order:
1. the lowest ground return of every 0.5 m cell and the highest return of every raised cell (so the DTM, DSM,
   roofs and tree tops are the same as at full density);
2. every return 0.4-3 m above ground (the fence and hedge band; nothing is thinned there);
3. the lowest raised return of every cell;
4. then the rest, in a fixed pseudo-random order, until the file is full.

Loading a fixture and building its grids takes about 0.3 s, with no network.

## Products and what they found

Numbers from `cargo test -p mapgen --release summary -- --ignored --nocapture`, with the cloud first moved
onto the OSM footprints (`registration` + `Cloud::translate`). Coordinates are map metres from the SW corner.

### Ground and surfaces (`Grids::new`, 0.5 m, 640 x 640 cells over the square + 10 m)

- DTM: the lowest ground return per cell. Gaps (under houses, dense shrubs) are filled by a mean pyramid, then
  40 Laplace passes. Observed ground covers 72 % of cells (Arlington), 80 % (Framingham) and 33 % (Bay View:
  5 pts/m² puts no ground return in most 0.5 m cells). 99 % of steps between neighbouring cells are under 0.5 m.
- DSM: the highest return per cell. Gaps take the mean of 3 or more observed neighbours (two passes), else
  the DTM. nDSM = DSM - DTM, never negative.
- Roof mask: class 6 where the work unit has it, else nDSM > 2 m, a planar 1.5 m window (RMS < 0.2 m) and
  under 30 % multi-return pulses. Then majority filter, opening, closing, hole fill and a 15 m² minimum.
  Vegetation mask: nDSM > 1 m, not next to a roof, and leafy (vegetation classes, rough surface or split pulses).

### Roofs (`roof_of`)

Each footprint is shifted (up to 2.5 m, 0.5 m steps) onto the roof mask: most roof cells inside, fewest in a
1 m ring outside, a small cost per metre. Roof returns are those inside, at least 0.3 m from the edge, at least
1.5 m up, not vegetation, and either single returns or class 6. RANSAC runs with a seeded xorshift (seed from
the footprint's position): up to 6 planes, 0.15 m threshold, 250 tries, walls rejected, at most 4,000 points.
Shape rules are the reference's. Eave is the 5th percentile of the largest sloped plane's returns (porches and
wings are other planes); ridge is the 98th percentile. Storeys = round((eave - 1.2) / 2.9).

| | Arlington | Framingham | Bay View |
|---|---|---|---|
| Footprints fitted | 101 / 116 | 39 / 39 | 283 / 293 |
| Gabled / hipped / complex / skillion / flat | 58 / 27 / 15 / 1 / 0 | 27 / 12 / 0 / 0 / 0 | 165 / 53 / 32 / 17 / 16 |
| House ridge p10 / p50 / p90 (60-400 m²) | 7.4 / 10.0 / 11.9 m | 7.1 / 8.2 / 9.0 m | 6.9 / 9.5 / 11.4 m |
| House eave p10 / p50 / p90 | 4.1 / 6.5 / 7.7 m | 4.2 / 6.2 / 7.0 m | 3.9 / 6.7 / 7.9 m |
| Pitch p10 / p50 / p90 | 26 / 37 / 44° | 21 / 22 / 33° | 16 / 36 / 48° |
| Storeys = assessor's | 71 / 101 | 34 / 39 | (no assessor storeys) |

- Storeys formula: the reference's `(eave + 0.3) / 2.9` (slab-on-grade California) matched the Massachusetts
  assessor for only 57 % of homes. New England houses stand on basements with the first floor about 1 m up, so
  the formula was refitted to `(eave - 1.2) / 2.9`: 75 % agree (105 of 140). Most misses are "2.5 storey"
  homes read as 1 or 3.
- Spot checks on the NAIP photo (0.3 m, fixture dir), held in a test:
  - Arlington (212, 57): detached garage, pyramid roof, **hipped**.
  - Arlington (209, 74): house with several wings, **complex**.
  - Arlington (187, 83): house by the pool, one ridge running north-north-east (az 27°), **gabled**.
- OSM has no `roof:shape` tags in any of the three squares, so nothing to compare against there.
- Synthetic test: a 35° gable with a 5 m eave is measured at 35 ± 2°, ridge within 0.3 m, eave within 0.6 m,
  ridge direction right. A footprint placed 1.5 m off is shifted back exactly. A flat 6 m slab reads flat, 2 storeys.

### Trees (`trees`)

Canopy height model = nDSM on vegetation cells away from roofs and footprints (+1 m). Smoothed with a 1 m
Gaussian. Tops are maxima at least 3 m tall within 2.5 m. Crowns are the cells that climb to each top; crown
radius = sqrt(area / pi).

| | Arlington | Framingham | Bay View |
|---|---|---|---|
| Trees | 543 | 683 | 350 |
| Height p10 / p50 / p90 / max | 7.4 / 17.3 / 22.7 / 28.5 m | 16.6 / 23.5 / 28.2 / 36.0 m | 8.6 / 14.2 / 18.2 / 22.5 m |
| Crown radius median | 3.7 m | 4.1 m | 3.1 m |
| Tallest at | (253, 157) | (105, 121) | (49, 70) |

### Fences and hedges (`fences`)

Band = returns 0.6-2.6 m above ground, any return, not on or within 0.5 m of a roof or footprint. A Hough
transform runs on 12 m tiles 6 m apart (3° x 0.2 m bins). Each peak line is refined by total least squares and
split at gaps. Each run is then judged against every band return around it:

- **fence**: at least ~0.15 x density returns per metre within 0.3 m of the line; thin (density in the core
  at least 0.8 of core + 0.4-1.2 m flanks); alone (60 % of the returns within 1.5 m are within 0.3 m; 75 % under
  canopy); continuous (75 %; 90 % under canopy); and a steady top (SD of the per-bin top at most 0.3 m; 0.2 m
  under canopy);
- **hedge**: not a fence, but a band 0.6-3 m wide along the line (principal axis within 10°), empty 1.6-2.6 m
  out, continuous, at least 30 % split pulses (cars and walls give single returns), its own top 0.6-3.5 m
  high and no canopy over it.

Runs are then merged when collinear (≤ 10°, ≤ 0.5 m offset (hedges 1 m), ≤ 1.5 m gap). Repeats of a longer run
are dropped, and so are fences lying along a hedge. Runs of 3 m or more are kept.

| | Arlington | Framingham | Bay View |
|---|---|---|---|
| Fences | 139 runs, 1,009 m, top median 1.8 m | 60 runs, 307 m, 1.9 m | 56 runs, 285 m, 1.6 m |
| Longest fence | 36.2 m, (116,168)-(132,200), 2.0 m: lot line along the pond | 20.5 m, (126,198)-(128,219), 1.7 m: west side of the pool enclosure (pool visible in NAIP) | 13.3 m, (0,48)-(14,48), 1.6 m: an east-west back-yard line |
| Hedges | 162 runs, 1,062 m, 2.2 m | 80 runs, 501 m, 2.1 m | 2 runs, 9 m |

The synthetic test finds exactly one 1.8 m fence along its line and one hedge band, and nothing else.

### Height statistics (`height_stats`)

Returns (min, median, max) of the nDSM over the cells inside a polygon (or the cell under the centroid when the
polygon is smaller than a cell). Over 60 m²+ OSM footprints, 90 %+ have a median of 3 m or more. Synthetic: a
2.4 m shed reads a median of 2.4 m; open ground reads (0, 0, 0).

## Using it (for the integration)

```rust
let mut cloud = lidar::fetch_cached(bbox, &proj, cache_dir)?;   // or usfixtures::Loaded::lidar
let shift = lidar::registration(&lidar::Grids::new(&cloud), &footprints, 5.0);
cloud.translate(Vec2::new(-shift.x, -shift.y));                  // the cloud onto the OSM frame
let g = lidar::Grids::new(&cloud);
let roof = lidar::roof_of(&cloud, &g, &footprint);               // Option<RoofFit>
let trees = lidar::trees(&g, &footprints);
let fences = lidar::fences(&cloud, &g, &footprints);
let (min, median, max) = lidar::height_stats(&g, &polygon).unwrap();
```

Attribution string: `lidar::ATTRIBUTION` = "USGS 3DEP LiDAR, public domain" (also add it to `ATTRIBUTION.md`).
Tools (ignored tests): `refetch_lidar_fixtures`, `summary`, `fetch_place` (`LIDAR_PLACE=lat,lon,size
LIDAR_CACHE=dir`), `debug_images` (`DBG_DIR=dir [CROP=x0,y0,side,px_per_m] [ONLY=name]`; overlays on the photo
and on the LiDAR surfaces).

Outside the fixtures: Livermore CA (37.6719, -121.7555, 200 m) picks `CA_AlamedaCo_3_2021` (the unit the
reference hard-coded), 3.96 M points, 1.02 M kept, 32 s cold. Montreal returns "no USGS 3DEP LiDAR work unit
in the index touches ...", and `for_fixture` turns that into `None`.

## Weak spots

- **Fences are not ground-truthed.** NAIP at 0.3-0.6 m does not show fences. They were judged by eye on the
  overlays:
  - The long runs follow lot lines and pool enclosures.
  - The first version found hundreds of "fences" in the Framingham woods (saplings and branches in leaf-off
    data). The isolation and continuity tests removed nearly all of them.
  - Expect missed fences next to shrubs and under dense canopy, and in Bay View, where 5 pts/m² gives a fence
    only 1-2 returns per metre.
  - Chain-link may be too sparse to show. Low walls that the vendor classed as ground are invisible.
- **Hedges are the least certain product.** They include foundation shrub rows along house walls and
  shrub borders. In leaf-off data, evergreen hedges (single returns) can fail the split-pulse test, and in Bay
  View almost nothing passes it.
- **Leaf-off clouds** (March-April) give sparse deciduous crowns. Tree heights come from branch tips and look
  right, but crown radii are from the leaf-off canopy and smaller than in the summer photo.
- **Roof shape rules** are the reference's. An L-shaped cross-gabled house has 3-4 slope directions and comes
  out "hipped". A gambrel can split into "complex". Two parallel planes at a split level count as one
  direction. Small roofs (sheds, under 20 roof returns) are not fitted (15 of 116 footprints in Arlington).
- **Storeys** are fitted to Massachusetts assessor data (basement houses). Slab-on-grade regions will read
  about 0.5 storey high.
- **Registration**:
  - The whole cloud sits 1-2 m off the OSM footprints (Arlington 2 m east).
  - `roof_of` also shifts each footprint by up to 2.5 m on its own. In dense rows (Bay View) that could snap a
    small footprint onto a neighbour; the median extra shift after the global one is 0.5-1.0 m.
- **Bay View** work unit naming says 2017 but the points were flown 2015-04-01. It has no building or
  vegetation classes, so the roof mask comes from planarity (16 flat and 17 skillion roofs, mostly garages).
- **Discovery** depends on the `hobu/usgs-lidar` index on GitHub. If that index goes stale, new work units are
  missed. A fallback would list the bucket by state prefix and read each candidate's `ept.json`; that is not
  implemented.
- MA fixtures are thinned (38-40 % of returns kept). The fence band, the lowest ground and the highest return
  of every 0.5 m cell are kept in full, but per-cell return counts (for example, pool dropout detection as in
  the reference) are not reliable on the thinned MA fixtures. Pools and stream channels from the reference are
  not ported.
