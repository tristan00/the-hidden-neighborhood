# Map audit: 300 m square at 244 S Marks Ave, Fresno CA 93706

Square centred on 36.731138, -119.843822 (bbox 36.729789,-119.845505,36.732487,-119.842139). This is the map the
sandbox builds for that box: `load_area(bbox, DEFAULT_SEED)` (`sandbox.rs:333`). `--seed 3` seeds only the explore
script, so the map is the same. Map coordinates are metres from the SW corner, y north.

The centre (150,150) is not a house. It is in the orchard parcel 2840 W Kearney Blvd (APN 46402028), 50 m east of
S Marks Ave. The nearest 244 is 244 S Blosser Ave (APN 32624034, map lot 14), 95 m west (City of Fresno address
points). "Within 100 m" below means the lots that reach into x and y 50..250.

The square contains:
- the east edge of a 1986-era tract: two rows of 1- and 2-storey stucco houses on S Blosser Ave, and a row on
  W Chandler Ave;
- a CMU perimeter wall along the back of the Blosser row, with a planted strip, sidewalk and S Marks Ave (two one-way
  carriageways with a painted median) beyond it;
- east of Marks, a 9.5 ha hedgerow orchard: N-S rows 6 m apart, 3.6-4.7 m tall in 2021 (OSM `landuse=orchard`);
- in the NW corner, a young vineyard: E-W rows (OSM `landuse=vineyard`, `crop=grape`).

Within 100 m are the 5 Blosser lots 8, 10, 12, 14 and 17 (286-228 S Blosser), the Chandler lots 20 and 21
(3016 and 3002 W Chandler), about 200 m of orchard and the vineyard's south edge.

Audited 2026-11-23; no code was changed.

## Top findings

1. **The orchard and the vineyard are full of board fences and sheds.**
   - `lidar::fences` reads the orchard's hedgerow edges as 2.4-2.6 m board fences and hedges: 190 runs and 770 m (76 runs and
     312 m in the box). It reads the vine rows as 40 runs (337 m) of 1.3 m board fence in 5 m pieces.
   - `add_lidar_outbuildings` reads flat patches of orchard canopy as sheds: #21 (163,21), #28 (213,174),
     #29 (213,204), #30 (259,283).
   - The photo detector puts 9 garden beds in the two fields.
   - Cause (a): OSM has the fields as `landuse=orchard` (way 61806751) and `landuse=vineyard` (way 61806527). City
     land use says "open space/ag" on all 6 field parcels. Nothing masks the field detectors with either.
     - Fence test, `lidar.rs:2326-2330`: the canopy top is 3.6-4.7 m, under the 4.5 m "under canopy" limit, so the
       loose rules apply.
     - Shed test, `real.rs:735-744`: flat 1.8-4.5 m cells, 4-40 m².
2. **The real back wall is missing; a generated fence stands 8 m behind it on the parcel line.**
   - Along the back of all 5 Blosser lots and round the Chandler corner lot is a continuous wall.
     - LiDAR: 1.8-2.0 m, at x = 71.3 from y = 0 to 175. On 86-100 % of each 25 m stretch, the fence band is at least
       twice as dense as 1.25 m to either side.
     - Photo: a pale line.
   - East of the wall is a 7.7 m planted strip with street trees. The parcels (CAL FIRE, identical to the City
     layer, 120 ft deep) run on to the sidewalk at x = 79.
   - The map has no fence at x = 71.3. Instead the fill draws fences on x = 79 through the street trees:
     - boards 1.8 m on lots 8, 10 and 17;
     - hedge 1.3 m on lots 12 and 21;
     - chain link 1.2 m on lot 14;
     - with the lot 17 corner piece, 7 runs and 182 m.
   - Cause (a), in two steps:
     - The wall fails the fence test. Shrubs and vines grow against it: per 12 m, `thin` is 0.58-0.84 and `alone`
       0.28-0.68, against the required 0.8 and 0.6 (`lidar.rs:2327-2328`). It also fails the hedge test
       (`lidar.rs:2340-2350`).
     - The fill then fences the parcel line where the cloud is silent. In `na_west`, `lidar_silent` = 0.95
       (`fill.rs:136`, used at `fill.rs:507`), so silence lowers the odds of a fence by only 5 %, even in a
       10 pt/m² cloud.
3. **Storeys: 3 of the 6 two-storey houses in scope are drawn as 1 storey under a 3.5-4.3 m roof.**
   - These are 286, 258 and 244 S Blosser (#3, #6, #15); 296 Blosser (#2) and 3030 Chandler (#9) outside the scope
     have the same error.
   - Each has a one-storey garage wing and a two-storey core. The LiDAR p90 is 6.7-7.3 m, with 50-61 % of the roof
     returns over 5 m. NSI and the City floor areas (2,268-3,343 sq ft on 187-306 m² footprints) also say 2.
   - Cause (a): `roof_of` takes the upper eave only when at least 60 % of returns stand a storey above
     (`lidar.rs:1906`). The two-part `wing_eave` it computes is used only for Terrace (`real.rs:394-397`).
4. **Street furniture: none of it matches the City records.**
   - The City of Fresno has 10 cobra-head street lights (6 along Marks at x ≈ 85, 4 on Blosser and Chandler) and 3
     hydrants in the square.
   - The map has 1 lamp, at (70.1,199.9) in the planted strip, 11 m from the nearest real light. It has 8 hydrants;
     none is within 15 m of a real one.
   - There are no utility poles, and that is right: no wire or pole returns over Marks, and the 25 generated poles
     were dropped as unseen.
   - A stop sign stands at (103.0,198.6) on the orchard edge, where no street meets Marks.
   - Cause (b): the City of Fresno `Fire_Hydrants_by_Zone` and `DPW_STREETLIGHTS_5G` layers on its keyless ArcGIS
     Online org.
5. **One house is drawn as two terraced homes.**
   - 3002 W Chandler (corner, one APN, NSI one point, one hipped roof in every photo) is #12 and #19, `Terrace`,
     cut at y = 233.
   - Cause (a): the footprint pokes 14.5-15 m² over the line into lot 20, at the 15 m² threshold of
     `split_rows` (`real.rs:1000`). That makes two lots. The cut is then made across the long axis (`real.rs:1022-1023`)
     although the neighbouring lot lies across the short one.
6. **A stale pool and deck.**
   - Lot 8 (286 Blosser) has a 19 m² pool at (60.7,73.6) and a 1 m LiDAR "deck" at (57.7,74.3).
   - Both are an above-ground pool: blue in NAIP 2022, a 0.96 m platform in the April 2021 cloud. The yard is lawn in
     May 2025 (WV03) and February 2026 (WV02).
   - Cause (b): the newer Esri imagery.
7. **Roofs.**
   - All 7 houses in scope are drawn with clay tile. Only 2 are terracotta: 272 and 244 Blosser (#10, #15). The other
     5 are grey-brown, probably concrete tile (unverified).
     - Cause (a): `real.rs:220` makes any warm-grey NAIP roof clay tile where tile is local.
   - LiDAR calls #3, #8 and #15 gabled. The 2025 and 2026 photos show all 7 hipped.

## Method and frames

- **Map**: a scratch dump tool outside the repository (scratchpad `fresno/dump`, built into `target/audit` as
  `dump_fresno.exe`). It wrote every building, fence, prop, tree, yard object, lot and way for two stages:
  `observe_sources` and `build_from_sources`. It used `DEFAULT_SEED`, with the sources from `gather`.
  - "Generated" means in the final map and not in the observed one. Fences are matched by geometry (0.1 m).
  - `mapgen sources` and `mapgen survey` were run as cross-checks.
    - `sources` reports `poles: 25, tall_unseen_dropped: 39` and a parcel lot shift of (0,0).
    - The survey adds NSI (144 points) and FEMA (57).
    - `sources`, run 20 minutes after the dump against the same working tree, counted 1,562 trees, 289 fences and
      167 yard objects, against 1,561, 286 and 181 in the dump. The working tree was changing while the audit ran.
      The audit uses the dump.
  - The client was not run.
- **Ground truth**:
  - **LiDAR**: USGS 3DEP `CA_SanJoaquin_3_2021`, acquired 2021-04-01 (median GPS time).
    - Raw: 3.7 M points in the buffered square (~36 pts/m²). The pipeline's thinned cache keeps 998 k (9.8 pts/m²
      in the square, 3.3 ground pts/m²), and keeps every return 0.4-3 m up, so the fence band is at full density.
    - Classes 1 and 2 only: there is no building class.
    - Built from it: a DTM at 1 m, a canopy-height raster at 0.5 m, a 0.9-2.6 m fence band, and per-footprint height
      percentiles.
    - Line test: band returns within 0.35 m of a line, at least ~1.5 × those 1.25 m to either side, per 0.5 m,
      outside buildings.
  - **Sharpest photo**: Esri World Imagery Wayback, release 2026-05-28. The metadata says Maxar/Vantor WV03,
    2025-05-07, 0.31 m. It is leaf-on. Read from z19 tiles and resampled to the map frame at 0.15 m. No 15 cm county
    or city ortho answered keyless: the City `gis4u.fresno.gov` folders are empty to the public.
  - **Esri current**: Vantor WV02, 2026-02-12, 0.5 m, winter. Used to check presence and absence.
  - **Pipeline photo**: NAIP 2022-06-20, 0.6 m.
  - **City of Fresno**, ArcGIS Online org `services2.arcgis.com/WkBUojyNPhsWOk1W`, keyless:
    - `Parcels` (layer 36: APN, land use, lot width and depth);
    - `Existing_Land_Use` (layer 19: TotalSqFt);
    - `Addresses` (layer 1);
    - `Fire_Hydrants_by_Zone` (layer 18);
    - `DPW_STREETLIGHTS_5G` (layer 19).
  - **USACE NSI**: 16 points, all `source=P`, `RES1-1S`/`2S`.
  - Only coordinates and bounding boxes were sent to any service.
- **Offsets** (reference: the OSM and Overture footprints, which are the map frame):
  - LiDAR minus footprints: (+2.0, -0.5) m overall. Per house, +1.5 to +2.5 E and -0.5 N. The pipeline's
    registration found the same (2.0,-0.5).
  - Parcels (CAL FIRE geometry = City geometry) to footprints: about (0,0).
    - The E-W lot lines sit on the LiDAR side fences within 0-0.5 m once the LiDAR shift is applied.
    - The front lines lie on the back of the sidewalk in the 2025 photo.
    - The pipeline's lot shift (0,0) is right.
    - Pitfall: the parcels' back line is 7.7 m outside the real back wall. A fence-band registration of the lots
      would pull them toward the wall. `register_lots` did not, because the wall is outside its ±3 m search and only
      the west half of the square has lots.
  - NAIP 2022 to footprints: +4.6 E, +0.5 N (gradient correlation with the canopy-height raster). The map's NAIP
    pool lands on the 2022 pool within about 0.5 m. The pipeline's aerial shift is (-3.0, 0).
  - WV03 2025 to footprints: (+0.5, +1.1). WV02 2026 to footprints: (-0.75, -1.1). Roof outlines coincide within
    about 1 m.
- **Caveats**:
  - The LiDAR (April 2021) is 4 years older than the sharpest photo: the lot-8 pool, and trees planted or removed.
  - Walls cannot be seen from above, and there was no keyless street-level imagery: walls are `unverified`.
  - The orchard's trees touch along the row: tree "tops" there depend on the window (3.5 m used). Orchard tree counts
    are approximate. Row positions and heights are not.

## Scorecard (lots within 100 m)

| Item | Map | Reality (evidence) | Right / total |
|---|---|---|---|
| Buildings present | 7 houses (one drawn as two), 4 LiDAR sheds | 7 houses (photo 2025/26, NSI, City land use) | **7 / 7** |
| Kind | House 5, Terrace 2 (one house) | 7 single-family houses (one APN each) | **6 / 7** |
| Storeys | 1: #3, #6, #15, corner; 2: #10, #8, #14 | 2-storey core on #3, #6, #15, #10, #8, #14 (LiDAR p90 6.7-7.3 m, NSI 2); corner 1 (p90 4.9 m) | **4 / 7** |
| Roof shape | hipped 4 (#10, #6, #14, corner), gabled 3 (#3, #15, #8) | all hipped (WV03 2025, WV02 2026) | **4 / 7** |
| Roof material | clay tile on all 7 | terracotta on #10 and #15; grey-brown (concrete tile, unverified) on 5 | **2 / 7** |
| Walls | Plaster 6, Wood 1 (#10) | stucco expected (1986 tract), not visible from above | unverified |
| Front fences | none | none: LiDAR band 0-0.13 on every front line; open lawns and drives | **7 / 7** |
| Side fences | measured fences on the 6 Blosser side lines; hedge 1.3 m at x = 79 on 3002 Chandler's Marks side | 6 Blosser side lines fenced over the back yard (LiDAR 0.15-0.63 support, 1.6-1.7 m); 3002 Chandler's Marks side: wall at x = 71.5 | **6 / 7** (lines 19/20 and 20/21 unverified) |
| Back fences | generated fence at x = 79 on the 5 Blosser lots; measured fence at y ≈ 250 on the 2 Chandler lots | wall at x = 71.3 (LiDAR 0.86-1.0, 1.8-2.0 m); wall at y = 248.7 behind the Chandler lots | **2 / 7** |
| Fence height | measured 1.55-1.67 m on side lines; generated 1.2-1.8 m | 1.6-1.7 m side; 1.8-2.0 m back wall | **8 / 14** fenced lines (6 have no fence at the real line) |
| Fence type | boards, hedge, chain link | perimeter: masonry wall (continuous solid line, pale top in the photo); interior side lines unverified | **0 / 6** perimeter lines |
| Trees | 761 in the box (0 generated) | 1,016 LiDAR tops (29 residential, 987 orchard) | **715 / 1072**: residential 16/37, orchard 699/1035 |
| Pools | 2 (lot 8, lot 21) | 1 (lot 21); lot 8's above-ground pool is gone by 2025 | **1 / 2** |
| Decks | 3 LiDAR "decks" | lot 8 one is the old pool wall; (52.5,220.2) and (63.3,219.1) unverified | **0 / 1** (+2 unverified) |
| Beds | 2 photo beds in the planted strip, 2 generated flower boxes, 66 generated shrubs | the strip is planted; shrub beds are not resolvable at 0.3 m | unverified |
| Sheds | #24 ✓; #25, #27, #28, #29 | #24 (10 m², 2.8 m); lot 17 patio cover 56 m², 3.0 m | **1 / 6** |
| Driveways | 2 photo polygons (lot 8; lots 12+14 merged, 277 m²) | 7 concrete drives | **3 / 7** |
| Street furniture | 5 hydrants, 1 lamp, 2 stop signs, 2 street-name signs in the box | 1 hydrant, 5 cobra lights (City); 1 stop sign (OSM node) | **0 / 15** within 5 m; name signs unverified |

"Total" counts the real items plus the false map items. Utility poles: none real, none in the map. Right, not scored.

## Observed against generated

| Stage | Observed (`observe_sources`) | Generated (`build_from_sources` adds) |
|---|---|---|
| Buildings | 31: 6 OSM, 10 Overture, 3 from LiDAR roofs, split to 19 homes and garages; 12 LiDAR or photo sheds | 0. 12 of 31 roofs are `Generated` (the shed boxes) |
| Lots | 25 from CAL FIRE parcels (23 marked residential, including 3 ag parcels) | 0 synthetic |
| Fences | 268 runs, 1,379 m: 245 LiDAR fences and 23 LiDAR hedges; 190 in the orchard, 40 in the vineyard | 18 more runs; 429 m not in the observed set (25 %); 67 % of the residential fence length |
| Trees | 1,561 (photo crowns plus LiDAR tops; 14 heights not measured) | 0 |
| Yard objects | 68 (63 photo, 5 LiDAR decks) | 103 shrubs, 5 flower boxes, 1 woodpile, 4 cars (62 % of non-car) |
| Street props | none | 8 hydrants, 1 lamp, 4 stop signs, 2 name signs, 3 mailboxes, 1 post box, 32 bins, 35 drains, 69 hedge props |

## Findings by subject

### Lots and the perimeter wall

- The 25 lots are the CAL FIRE statewide parcels: 26 parcels in the square, with the same geometry as the City
  `Parcels` layer.
  - The 120 ft (36.6 m) Blosser lots run from the back of the front sidewalk (x = 42.4) to the Marks sidewalk
    (x = 79.0).
  - The real back wall is at x = 71.3. The last 7.7 m of each lot is a planted strip with 4-7 m street trees, outside
    the wall. Whether it is an easement is unverified.
- `register_lots` left the lots unshifted. That is right: they match the footprints and the side fences.
- 3 ag parcels are flagged residential: lot 22 (the vineyard, 46402019) and lots 2, 23 and 24. CAL FIRE has geometry
  only; the City `ExistingLandUseText` says "open space/ag". Here it has no visible effect, but it could put yard
  fill on a field.
  - Cause (b): the City `Parcels` layer (APN, land use, `LotDepth`), or `Existing_Land_Use` with `TotalSqFt`.

### Buildings

| Map # | Address (APN) | Where | Map | Reality and evidence | Cause |
|---|---|---|---|---|---|
| 3 | 286 S Blosser (32624031) | (57,62) | House, 1 storey, gabled, eave 3.3 + 4.1 m, clay | 2-storey hipped, grey-brown tile. LiDAR p90 7.3 m, 59 % over 5 m; NSI 2; 3,343 sq ft on 306 m² | storeys and shape (a) `lidar.rs:1906` and the shape fit; colour (a) `real.rs:220` |
| 10 | 272 S Blosser (32624032) | (54,95) | House, 2, hipped, clay, Wood walls | 2-storey hipped, terracotta | right (walls unverified) |
| 6 | 258 S Blosser (32624033) | (57,125) | House, 1, hipped, eave 3.3 + 3.5 m, clay | 2-storey core over half the footprint (p90 6.7 m, 50 % over 5 m; NSI 2), solar panels, grey tile | storeys (a) `lidar.rs:1906`; colour (a) |
| 15 | 244 S Blosser (32624034) | (54,154) | House, 1, gabled, eave 3.4 + 3.6 m, clay | 2-storey hipped (p90 6.9 m, 61 %; NSI 2), terracotta | storeys and shape (a) |
| 8 | 228 S Blosser (32624035) | (56,177) | House, 2, gabled, clay | 2-storey hipped, grey-brown tile | shape (a); colour (a) |
| 14 | 3016 W Chandler (32624002) | (40,227) | House, 2, hipped, clay | 2-storey hipped (p90 7.2 m; NSI 2), grey-brown | colour (a) |
| 12 + 19 | 3002 W Chandler (32624001) | (61,233) | 2 × Terrace, 1, hipped, clay | 1 single-storey hipped house (p90 4.4-4.9 m; NSI 1 storey, 1 point), grey, pool behind | kind (a) `real.rs:1000/1022` (a 14.5 m² sliver over lot 20 makes a 2-lot "row"); colour (a) |
| 24 | lots 12/14 line | (64.6,134.5) | Shed 10 m², 3.0 m | flat block 10 m², 2.8 m (LiDAR) | right |
| 25 | back wall | (72.9,137.9) | Shed 15 m², 2.0 m | where the side wall meets the back wall, with shrubs; flat at the wall top (2.0 m) | (a) `real.rs:735-744` reads the wall top as a roof |
| 27 | 244 Blosser drive | (44.2,157.0) | Shed 7 m², 2.0 m | a dark car on the drive (WV03) | (a) a car roof; `add_lidar_outbuildings` has no car-height guard |
| 28, 29 | orchard | (213,174), (213,204) | Sheds 18 and 8 m² | orchard canopy (3.1-3.5 m) | (a) no field mask |
| missing | 228 S Blosser, behind the house | (59-66,186-193) | patio "27.5 m²" (photo) | flat 3.0 m roof of ~56 m² against the house (LiDAR); white or grey patio cover in WV03 and WV02 | (a) `real.rs:744` caps sheds at 40 m² |

Outside the box, the west Blosser and La Sierra rows have the same pattern:
- 296 Blosser (#2) is 2 storeys, drawn as 1 storey with a gabled roof.
- 3030 Chandler (#9) is 2 storeys (NSI 2, p90 7.2 m), drawn as 1 storey with a gabled 4.5 m roof.

### Trees

- In the box: 761 map trees against 1,016 LiDAR tops over 2 m (orchard) or 3 m (residential). All map trees are
  observed, none generated. Heights match the LiDAR, median error 0.0 m, because they are the LiDAR's.
- **Orchard**:
  - 738 map trees against 987 tops in the box; 699 tops have a map tree within 2 m, and 690 of the 738 trees stand
    on a top.
  - The trees sit on the hedgerows within about 1 m. The rows are N-S at 6.0 m spacing, and the along-row
    periodicity is about 4.3 m.
  - So the map has about 75 % of the trees, at the right heights (p50 4.8 m). The orchard reads as rows of round
    trees. In the 2025 photo it is continuous hedgerows.
- **Residential and strip**:
  - 23 map trees against 29 tops; 16 tops matched within 3 m, 8 map trees without a top.
  - Missed: the street trees in the planted strip at (79.2,58.8) 6.6 m, (79.8,82.2), (79.8,115.8), (80.8,127.8) and
    (80.2,191.8). The nearest map trees are 3-9 m away.
  - Missed in back yards: (60.2,92.8) 7.4 m, lot 10, and (60.8,149.2) 7.4 m, lot 14. They may have been removed
    after 2021: the 2025 yard is bare dirt (unverified).
  - The 8 map trees without a top are strip and corner trees 3-6 m off a top, e.g. (83.7,68.1) and (83.7,71.7) at
    the sidewalk edge. They are probably photo crowns of the same strip trees, placed east of the trunks.
  - Cause: unverified. The LiDAR tops are there; the step that drops them, or the crown-to-top match radius, was not
    traced.
- Per lot (map / LiDAR tops; in the strip beyond the wall in brackets):
  - lot 8: 5/3 (2/1); lot 10: 4/5 (2/2); lot 12: 4/3 (1/1); lot 14: 3/2 (1/1);
  - lot 17: 8/6 (5/3); lot 20: 0/0; lot 21: 4/5 (4/3).

### Fences

- **The back wall** (above). Map fences on the parcel line x = 79, all generated, LiDAR support 0.0:
  - boards 1.8 m: lot 8 (46.8-76.6), lot 10 (76.6-106.5), lot 17 (166.1-190.6);
  - hedge 1.3 m: lot 12 (106.5-136.3) and lot 21 (221-250);
  - chain link 1.2 m: lot 14 (136.3-166.1);
  - hedge 1.3 m: the lot 17 corner diagonal (73,198)-(79,191).
  - In the game these stand on the sidewalk edge among the street trees, and the yards open onto the planted strip.
- **Side lines (Blosser)**, all measured by LiDAR within 0.5 m of the line. Lines at y (support, LiDAR p95 height) →
  map:
  - 46.9 (0.25, 2.1 m) → hedge 2.23 m, 20.5 m long (outside the box);
  - 76.7 (0.16, 1.7 m) → boards 1.67 m, x 52-72;
  - 106.6 (0.34, 1.6 m) → boards 1.55 m, x 44-68;
  - 136.4 (0.54, 1.65 m) → hedge 2.28 m + boards 1.62 m + hedge 2.52 m, x 42-68;
  - 166.1 (0.40, 1.64 m) → hedge 1.82 m, x 52-74;
  - 197.4 (0.63, 1.66 m) → hedge 1.9 m + boards 1.65 m.
  - Position right on all 6. Type unverified: the 2026 photo shows pale lines along open lawn on 136.4 and 166.1,
    which suggests block walls, not hedges.
  - The hedge call needs 30 % split pulses (`lidar.rs:2340`). Vines or shrubs on a wall meet it.
- **Chandler lots**:
  - Back line: wall at y = 248.7 over x 32-70. Map: boards 1.64 m (20.2,249.6)-(67.9,250.1) and hedge 1.73 m
    (53.9-72.6). Position right within 1.2 m.
  - Side line 19|20 (x = 32): generated boards 1.8 m, 16 m long. LiDAR is silent (chain link would barely show):
    unverified.
  - Side line 20|21 (x = 54): a weak LiDAR line at x = 52-52.5. Map: hedge 3.9 m long plus generated chain link
    6.6 m. Unverified.
  - The 3002 Chandler Marks side: wall at x = 71.5 (y 205-245, strong). Map: generated hedge at x = 79.4 and a 3 m
    measured board at (75.7,233.8). Wrong.
- **Fields**: 190 orchard runs, 2.4-2.6 m, median 3.5 m long, mostly diagonal to the rows; 40 vineyard runs at 1.3 m
  along the vine rows. None is a fence. The vine rows are trellis wire on posts; the 1.3 m height is about right,
  boards are not.
- `fill.rs:507` with `lidar_silent` = 0.95 for `na_west` (`fill.rs:136`): generated lot-line fences go where a
  10 pt/m² cloud shows nothing. Of 425 m of generated residential fence, 267 m sits on lines with zero band support.

### Yard objects (photo: NAIP 2022-06-20, LiDAR 2021-04)

- **Pools**:
  - 3002 Chandler (58.2,245.9), 37 m²: right, against WV03 and WV02.
  - 286 Blosser (60.7,73.6), 19 m²: stale. It was an above-ground pool in 2021-22; lawn in 2025-26.
  - Outside the box, (12,166): right.
- **Decks** (all LiDAR):
  - (57.7,74.3), 0.96 m: the same above-ground pool's wall.
  - (52.5,220.2), 1 m tall, 2 × 10 m, in the 3016/3002 side yard: unverified (stored items or AC pads).
  - (63.3,219.1), 3.9 m²: unverified.
  - No deck is visible in either photo. Slab-on-grade tract houses rarely have them.
- **Patios** (not scored):
  - 26 photo patios in the square. 5 in scope are the wall itself: thin 1.8-2.4 m strips at x ≈ 70-72, (70.5,63.6),
    (71.1,81.0), (70.8,100.9), (71.4,151.8) and (71.7,181.3), from its pale cap.
  - 3 more are in the planted strip or at the sidewalk: (77.3,76.5), (78.7,145.1), (78.2,234.0).
  - (62.8,189.0) is the roof of the lot 17 patio cover.
  - (56.6,244.5) is the pool deck: right.
- **Driveways**:
  - Found by the photo: lot 8 (42.4,57.1), 135 m². Lots 12 and 14 are merged into one 277 m² polygon from y 112 to
    151, crossing the sidewalk.
  - Missing: 272 Blosser (lot 10), 228 Blosser (lot 17), and both Chandler drives (3016 and 3002). All 4 are plain
    concrete in WV03.
  - Cause (c)/(a): the ledger's open "drive from the garage to the kerb".
- **Beds**: 2 photo garden beds at (74.4,222.6) and (74.8,182.2), in the planted strip outside the wall. Generated:
  66 shrubs along the house walls and 2 flower boxes. Unverified at 0.3 m.
- **Sheds**: see Buildings. The photo detector found none in scope.

### Street furniture

City of Fresno records, map frame:
- hydrants at (70.2,200.0), (81.2,46.8) and (26.5,95.5);
- cobra lights at (85.4,240.2), (86.1,152.8), (85.1,103.3), (84.8,58.7), (85.4,14.9), (79.6,193.8), (30.9,212.5),
  (28.9,93.1), (27.9,158.9) and (41.0,18.4).

The map:
- **Hydrants** at (96.5,50.3), (102.9,140.3), (91.7,152.4), (86.4,62.4), (95.4,239.0), (31.2,75.3), (38.4,165.3) and
  (93.8,261.4). Five stand in Marks' median or on the orchard shoulder (x 91-103).
  - Cause (c) by rule: `street_furniture.rs:179-193`, every ~90 m alternating sides.
  - Cause (b): the City layer.
- **One lamp**, at (70.1,199.9), inside the wall corner. The 10 real lights are on 8-9 m poles along both streets.
  Lamp spacing is 38 m (`fill.rs:136`), but only one survived. Cause (b): `DPW_STREETLIGHTS_5G`.
- **Stop signs**:
  - (86.7,213.7) is on Marks' SB carriageway edge, 11 m from the OSM stop node at (78.5,206.0) on Chandler.
  - (103.0,198.6) is on the orchard edge facing nothing.
  - (37.7,22.3) and (38.6,197.6) are at the Blosser junctions with La Sierra and Chandler, outside the box:
    plausible, unverified.
- **Street-name signs** at (94.6,201.1) and (94.7,211.4) in the median at Chandler: unverified.

### Streets (not scored)

- Marks Ave is two one-way OSM ways. The map gives the SB carriageway 4.2 m (x 87-91) and the NB 5.4 m (x 97-103),
  with grass between.
- The 2025 photo shows about 17 m of continuous asphalt from x 84 to 101: two lanes each way and a painted median and
  turn lane, then a dirt shoulder to the orchard.

## Lot by lot (within 100 m)

Trees are map / LiDAR tops.

| Lot (map) | Address, APN, use | Buildings: map → real | Storeys / roof | Back | Sides | Trees | Yard (* generated) |
|---|---|---|---|---|---|---|---|
| 8 | 286 S Blosser, 32624031, house | #3 House → house ✓ | 1 ✗ (2) / gabled ✗ / clay ✗ | gen boards at x = 79 ✗; wall x = 71.3 missing | y 46.9 hedge (support 0.25), y 76.7 boards ✓ | 5 / 3 | stale pool ✗; "deck" = old pool ✗; drive ✓; 2 "patios" = the wall cap ✗ |
| 10 | 272 S Blosser, 32624032 | #10 House ✓ | 2 ✓ / hipped ✓ / clay ✓ | gen boards x = 79 ✗; wall missing | y 76.7 ✓, y 106.6 ✓ | 4 / 5 | drive missing; 4 patios (2 the wall cap, 2 on dirt) unverified or ✗ |
| 12 | 258 S Blosser, 32624033 | #6 House ✓; shed #24 ✓ | 1 ✗ (2) / hipped ✓ / clay ✗ | gen hedge 1.3 m x = 79 ✗; wall missing | y 106.6 ✓, y 136.4 ✓ (type ?) | 4 / 3 | drive ✓ (merged with lot 14's) |
| 14 | 244 S Blosser, 32624034 | #15 House ✓; #25 (wall) ✗, #27 (car) ✗ | 1 ✗ (2) / gabled ✗ / clay ✓ | gen chain link 1.2 m x = 79 ✗; wall missing | y 136.4 ✓, y 166.1 hedge (wall?) | 3 / 2 | drive ✓ (merged); wall-cap "patio" ✗ |
| 17 | 228 S Blosser, 32624035 | #8 House ✓; 56 m² patio cover missing | 2 ✓ / gabled ✗ / clay ✗ | gen boards x = 79 and hedge on the corner ✗; wall missing | y 166.1 ✓, y 197.4 (corner wall) ✓ | 8 / 6 | patio cover as a "patio"; 2 strip beds ?; woodpile* (78.3,175.9) in the strip; drive missing; lamp* (70.1,199.9) |
| 20 | 3016 W Chandler, 32624002 | #14 House ✓ | 2 ✓ / hipped ✓ / clay ✗ | boards 1.64 m at y ≈ 250 ✓ (wall at 248.7) | x = 32 gen boards (unverified); x = 54 (unverified) | 0 / 0 | LiDAR "deck" (52.5,220.2) ?; flower box*; drive missing |
| 21 | 3002 W Chandler, 32624001 | #12 + #19 Terrace → 1 house ✗ | 1 ✓ / hipped ✓ / clay ✗ | boards/hedge at y ≈ 250 ✓ | Marks side: gen hedge x = 79.4 ✗, wall x = 71.5 missing | 4 / 5 | pool ✓, pool deck ✓; "deck" (63.3,219.1) ?; strip bed ?; flower box*; drive missing |
| 0 | 2840 W Kearney, 46402028, orchard | shed #21 ✗ | | | | ~1,490 / 1,948 over the parcel pair; heights ✓ | 76 board-fence runs, 312 m, in the box ✗; 42 hedge props |
| 1 | 2810 W Kearney, 46402029, orchard | sheds #28, #29 ✗ | | | | (with lot 0) | as lot 0 |
| 22 | 46402019, vineyard (flagged residential) | none ✓ | | | | 0 / 0 | 40 runs of 1.3 m board fence along the vine rows (type ✗) |

## Sources: used, available, not used

| Source | Status here | Would fix |
|---|---|---|
| OSM | used: 6 footprints, roads, `landuse=orchard` and `vineyard` polygons, a stop node | the field polygons are not used as masks for fences, sheds and beds |
| Overture buildings | used: 10 footprints | right |
| CAL FIRE statewide parcels | used: geometry only | lot lines right |
| City of Fresno `Parcels` and `Existing_Land_Use` (`services2.arcgis.com/WkBUojyNPhsWOk1W/.../Parcels/FeatureServer/36`, `.../Existing_Land_Use/FeatureServer/19`) | not used; answered keyless | land use (ag versus residential, vacant), living area (2-storey check) |
| City of Fresno `Fire_Hydrants_by_Zone/FeatureServer/18`, `DPW_STREETLIGHTS_5G/FeatureServer/19` | not used; answered keyless | all hydrants and street lights |
| City of Fresno `Addresses/FeatureServer/1` | not used | addresses per lot |
| NAIP 2022-06-20 | used | already used; 4 years older than WV03 |
| Esri World Imagery Wayback (WV03 2025-05-07, 0.31 m) and current (WV02 2026-02-12, 0.5 m) | ground truth only | stale pool and deck, roof form and colour, driveways |
| USGS 3DEP CA_SanJoaquin_3_2021 | used; thinned to 9.8 pts/m² | the back wall, storeys, the patio cover, tree tops; no building class, so the roofs rely on single returns |
| USACE NSI, FEMA USA Structures | survey only | storeys (2 for 9 of the 16 houses) |

## Fixes, ranked by accuracy gain

1. **Mask fields.** Skip `lidar::fences`, `add_lidar_outbuildings` and photo beds and patios inside OSM
   `landuse=orchard|vineyard|farmland`, or on parcels whose land use is agricultural. Draw orchard and vine rows as
   rows (vine rows as trellis, not boards).
   - Gain: about 230 false fence runs (1,107 m; 76 runs and 312 m in the box), 4 false sheds (2 in the box), 9 false beds.
   - Code: `lidar.rs:2446`, `real.rs:688` (`open`), `real.rs:536`, `detect.rs`.
2. **Perimeter walls and the silent-cloud rule.**
   - Accept a long straight line with a continuous level-topped core (`cont` ≥ 0.9, `top_sd` ≤ 0.2, ≥ 20 m) as a
     wall even when shrubs flank it (`lidar.rs:2326-2330`).
   - Do not fence a parcel line that runs 2-10 m behind a measured wall along a street.
   - Make `lidar_silent` (`fill.rs:136`, `507`) depend on point density: near 0 at 4+ pts/m².
   - Gain: about 175 m of wall on 5 back lines and 1 corner side; 7 wrong generated runs (182 m) removed. Back
     fences go from 2/7 to 7/7.
3. **Storeys from the two-part roof for houses.** Use `wing_eave_m` for House as well as Terrace (`real.rs:394-397`),
   or lower the 60 % rule (`lidar.rs:1906`) to 45 % when the upper band is a roof.
   - Gain: 3 storey errors in scope, 5 in the square.
4. **City of Fresno hydrants and street lights.** Use them in place of the rule-placed ones, and keep stop signs off
   field edges and medians.
   - Gain: 13 real items placed, 8 false hydrants and stop signs removed. Street furniture goes from 0/15 to about
     13/15.
5. **Presence from the newest photo.** Check photo and LiDAR yard objects against the newest dated imagery (Esri
   Wayback metadata gives the date) before keeping them.
   - Gain: the stale pool and deck at 286 Blosser.
6. **`split_rows` slivers.** Ignore a neighbouring lot's share under about 10 % of the footprint, cut only across
   the side the lots meet on, and never split a footprint inside a single-family parcel.
   - Gain: 3002 Chandler typed House (kind 7/7).
   - Code: `real.rs:1000`, `1022`.
7. **Roof shape and colour.**
   - Re-check the gabled versus hipped fit on #3, #8 and #15.
   - Keep warm-grey roofs as concrete tile, not terracotta clay. That needs a grey concrete-tile look
     (`real.rs:220`).
   - Gain: 3 roof shapes and 5 roof colours.
8. **Driveways.** One from each garage to the street when the photo finds none (open ledger item). Gain: 4.
9. **Outbuildings over 40 m²** attached to a house as patio covers, and a car-height guard on the shed test
   (`real.rs:744`). Gain: 1 patio cover; 1 false shed (the car).
10. **Street trees in the planted strip.** Trace why 5 LiDAR tops at x ≈ 79-81 have no tree while photo crowns sit
    3-6 m east of them. Gain: about 5 trees.
11. **Marks Ave width.** Measure the two carriageways and the painted median as one 17 m paved section, not two
    4-5 m strips with grass between.
