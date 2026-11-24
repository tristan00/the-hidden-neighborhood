# Map audit: 300 m square round 1307 Chateau Common, Livermore CA

Square centred on 37.671922, -121.755560 (bbox 37.67057,-121.75726,37.67327,-121.75386), the map the sandbox builds
with `--seed 3`. Map coordinates are metres from the SW corner, y north. The address point (150,150) falls on the
NE corner of the west four-unit townhouse block of Chateau Common (unit #84, lot 28). "Within 100 m" below means
x and y in 50..250. Audited 2026-11-23; no code was changed.

## Top findings

1. **Lot lines are 1.75 m east of everything else.** The Alameda County parcels are projected as given. The
   buildings (OSM), the photo and the LiDAR are all registered to OSM, which sits about 2.5 m west of the LiDAR. A
   uniform shift of (-1.75, +0.25) m puts the parcel lines on the LiDAR fence returns: 65 % more line-to-fence
   overlap, the same in all four quadrants. Every fence the fill puts on a lot line is therefore 1.75 m off on
   N-S lines. Every LiDAR fence snapped to a lot line (`real.rs:325`, within 1.5 m) is pulled off the real fence (24 board runs, and 30 of 36 LiDAR hedges sit where the cloud shows little or nothing). A
   LiDAR fence that was not snapped gets a generated twin 1.75 m away: 10 doubled runs, 66 m.
   Cause (a): 3DEP showed the fences, and `real::apply_lots` never registers the lots.
2. **Back fences: 5 of 18 right within 100 m (12 of 39 in the whole square).** Count is over the back lines where
   the LiDAR plainly shows a fence. The other 13 are 1.75 m off (8), a 1.2-1.3 m hedge or chain-link (3), or both
   (2). About 90 % of the back-line fencing is generated, not measured. That is despite a cloud (76 pts/m² raw) in
   which almost every lot line shows as a continuous 1.9-2.5 m line. Side lines: 5 of 24 right. In this California
   suburb every back and side line is a ~6 ft board fence, often with lattice. The map draws 454 m of generated
   1.3 m hedge, 204 m of 1.2 m chain link and 85 m of 1.2 m boards on those lines.
3. **Roof material is wrong on 64 of 98 non-garage buildings.** `build.rs:732` gives clay tile at random to 2/3 of
   plaster-walled buildings. All 41 tile-roofed townhouses (Chateau Common, the south and east rows) are drawn with
   grey shingle. Meanwhile 23 grey-roofed single-family houses get orange tile. The photo's roof colour, already
   sampled as `roof_rgb` in the survey, separates the two cleanly.
4. **Walls are wrong on 46 of 96 homes.** All 36 townhouses have Concrete walls, which are smooth and unclimbable.
   `real::split_rows` (`real.rs:578`) retypes Other/Apartments rows to Terrace and keeps their Concrete. Another
   10 houses are Brick from `real.rs:597`, where `House.default_wall()` is Brick. The real walls are stucco, plus
   some wood siding.
5. **19 two-storey homes are drawn single-storey with steep roofs.** This includes the address block. `roof_of`
   takes the eave (2.7-3.0 m) from a ground-floor skirt roof. The LiDAR is at 2.8 m on the outer 0.5-1 m, then
   5.3-6.5 m. The result is "1 storey + 3.8-6.0 m rise" (40-50° roofs) instead of "2 storeys, eave ~5.5 m, rise
   ~2 m".
6. **Trees: 908 in the map against ~450 LiDAR crowns.**
   - 82 trees stand where the LiDAR within the crown is under 2.5 m: parked cars, shrubs, lawn. 37 of them are in
     front yards, 52 within 100 m.
   - 138 trunks are more than 2 m outside any canopy over 4 m.
   - Photo crowns are over-split: 75th percentile 1.5 map trees per LiDAR top.
   - Only 6 trees are generated, so the "front yards with trees that shouldn't be there" come from the photo and
     LiDAR pipeline. `real::apply_lidar` keeps a photo crown at a guessed 6-9 m height even when the cloud shows
     nothing tall there.
7. **Backyard structures are missing and lawns are read as paving.**
   - The map has 1 shed. The LiDAR shows ~45 flat, single-return 1.8-4 m blocks in yards: sheds, patio covers,
     carports. Examples: a red-roofed shed at (218,214) drawn as a "garden bed", a shed at (202,215), a patio cover
     at (193,199).
   - It also shows ~51 low 0.3-0.95 m platforms, 27 of them against a house wall (decks or raised beds). Only 5
     match anything in the map.
   - The photo is NAIP of 18 May 2022, in a drought with brown lawns. At least 27 of 109 "patios" are lawn (in the
     2026 photo) or tree canopy.
   - 3 of 8 "hot tubs" are an RV roof (2) and a parked car (1).
8. **Building typing.**
   - 6 detached houses on the north side of the middle street are 12 "Terrace" homes. OSM maps each as two halves
     and `build::mark_terraces` pairs them. One parcel each says they are one house.
   - 4 single-storey garage or carport blocks and the pool cabana in Chateau Common are "House".
   - The south townhouse block is cut lengthwise into two strips plus a 17 m² sliver, not the four units its four
     parcels show.
9. **Hedge sections drawn through buildings.** 55 hedge props stand inside buildings, many along the address block's
   party walls (y 117.4, 134.8, 142.7). `fill::cut_fences_where` cuts the hedge's fence record but leaves its props.
10. **Street furniture is invented where the LiDAR shows none.** That covers 34 utility poles with overhead wires
    and 31 street lamps. None of their positions has a pole-like return, including 5 "lamps" along the open,
    unlit Arroyo Mocho Trail. `street_furniture.rs:225` lines every road of 12 m or less with poles every 38 m.
    A stop sign stands mid-lane outside the address unit.

## Method and frames

- **Map**: the map the sandbox builds (`load_area`, seed 3). A scratch dump tool, built outside the repository into
  `target/audit`, called `observe_sources` and `build_from_sources`. It wrote every building, fence, prop, tree,
  yard object and lot of the observed stages and of the final map. "Generated" means present in the final map and
  not in the observed one; fences are matched by geometry (within 0.4 m). `mapgen survey` was used as a cross-check.
  The `sources` CLI uses the default seed, so generated details there differ from the game. Observed ones are the
  same.
- **Ground truth**:
  - USGS 3DEP CA_AlamedaCo_3_2021 (June 2021), the cached cloud of 997k points, moved by the pipeline's own LiDAR
    registration (2.5, -0.5). Rasters built from it: DTM; canopy height at 0.5 m; a "fence band" raster at 0.25 m
    of returns 0.9-2.6 m above ground. Fence test per lot line: returns within 0.5 m of the line at least twice as
    dense as returns 0.9-1.5 m to either side (a thin wall, not a shrub mass), on 40 % or more of the line's open
    length. Lines with 15-40 % support are "ambiguous", under 15 % "none".
  - Esri World Imagery (Vantor, 9 March 2026, 0.34 m), registered to the map frame (+1.5 m E).
  - NAIP 2022-05-18, 0.6 m, the photo the pipeline used.
  - In-game shots: overhead at (150,175) and (160,208).
  - Only coordinates were sent to any service.
- **Caveats**:
  - The LiDAR fence test misses fences under dense canopy, which is why some lines are "ambiguous".
  - 2021 LiDAR and the 2026 photo can disagree where yards changed.
  - Materials (board, chain link, block) cannot be read from either source. The claim that back fences are boards
    rests on the thin single-return line at 1.9-2.5 m and on the region.

## Scorecard (within 100 m unless stated)

| Item | Map | Reality (evidence) | Right |
|---|---|---|---|
| Back lot lines, LiDAR-confirmed fence | 36 back lines (18 confirmed, 11 ambiguous, 7 LiDAR-clear) | board fence ~1.9-2.5 m (LiDAR top) | **5 of 18** (whole square 12 of 39) |
| Side lot lines, LiDAR-confirmed fence | 44 (24 confirmed) | board fence | **5 of 24**; 5 missing |
| Front lot lines | 24, 16 LiDAR-clear | open lawns | 16 of 16 open lines right (map puts no front fences) |
| Map fence offset from the real line | median 1.7 m on side lines, 0.4 m on E-W back lines | lot lines 1.75 m E of the real fences | E-W lines OK, N-S lines off |
| Fence share measured, not generated | 9-13 % of back-line length | lines visible in LiDAR nearly everywhere | |
| LiDAR fences in the map | 174 runs, 1,181 m, median 4.5 m long | | 106 runs supported at their final position; 30 hedge runs and 24 snapped board runs land off the real line |
| Roof material (tile vs shingle) | 27 clay, 71 not | 45 tile, 53 not (photo colour) | 34 of 98 |
| Walls | Concrete 36, Brick 12, Wood 13, Plaster 35 | stucco and wood siding | ~50 of 96 |
| Storeys | 19 homes 1-storey with 3.6-6.0 m roof rise | LiDAR profile: 2 storeys | |
| Trees | 908 (6 generated) | ~450 LiDAR crowns over 4 m in 163 canopy blobs | 82 on <2.5 m LiDAR; 138 more than 2 m off canopy |
| Pools | 6 | 8 in the square | 6 right; 2 at the map edge missed |
| Hot tubs | 8 | ~4 | 3 false (RV ×2, car) |
| Patios | 109, 6,303 m² | | ≥27 are lawn or canopy |
| Sheds and outbuildings in yards | 1 shed | ~45 LiDAR 1.8-4 m flat blocks (some cars and RVs) | |
| Decks and raised beds | 9 decks (photo), 23 generated "flower boxes" against front walls | ~51 low platforms, 27 against houses | 5 matched |
| Driveways | 58 | one per house | 4 detached houses in the box have none |
| Utility poles and wires | 34 | no pole or wire returns at any of them; post-1970 subdivision | 0 of 34 confirmed |
| Street lamps | 31 | 1 isolated tall return found, at (115,160), with no map lamp there | 0 of 31 confirmed |

## Findings by subject

### Lot lines (parcels)

- **Global offset**: all 80 lots, (-1.75, +0.25) m needed. Same result in SW, SE, NW and NE quadrants.
  - Effects:
    - N-S fences 1.75 m off.
    - LiDAR fences snapped onto the wrong line: 24 board runs and 30 hedge runs (23 unsupported, 7 weak) end up
      where the cloud shows little or nothing.
    - `fill::fenced_already` (1.0 m tolerance) fences a LiDAR-fenced line a second time.
    - `real::split_rows` and the "main house per lot" test work against misaligned lots.
  - Cause (a): the source is right. `real::apply_lots` projects parcels without the registration that
    `apply_aerial` and `apply_lidar` apply.
  - Fix: register the lots to the LiDAR fence band (what this audit did: maximise lot-line × 0.6-2.8 m returns
    over ±3 m), or apply the OSM-to-LiDAR shift to them. Source: 3DEP.
- **Commons**:
  - Chateau Common east (lot 31, 7,137 m², 18 homes) and south (lot 39, 6,782 m²) are single HOA parcels. The map
    treats them as commons, which is right.
  - But the fill gives each townhouse a 4-6.5 m fenced "patio" with up to 2 trees in the common lawn: the
    generated fences and 6 generated trees at (201,137), (205,123), (220,138), (227,138), (254,100), (160,106).
    The 2026 photo shows open lawn and walkways there.
  - Cause (c) for the patios. Better default: no patio fences or trees in a common where the photo shows
    continuous lawn; draw the walkways the photo shows.
  - Cause (b): the City of Livermore `Lotlines` layer would show unit lots, but did not answer.

### Back and side fences

Per lot below. Patterns:

- **Position**: N-S lines are 1.6-1.8 m east of the real fence (cause (a), parcel offset). Examples:
  - x 120.1 (west side of the Chateau Common west block, y 97-151); the real fence is at x ≈ 118.3.
  - x 156-157 between the north-row lots (y 175-217).
  - x 122/145/159/173/201/224 on the y 216-252 row.
- **Material**:
  - Generated hedges (1.3 m) where the LiDAR shows a thin wall-like line:
    - back lines y 216.9 at x 160-188 (lots 48/50/64) and x 220-226 (lots 53/65);
    - x 120.1 at y 134-151 (behind the address block);
    - west side of lots 61/62 (x 122, y 210-252).
  - Cause (c) by rule plus (a) by evidence: `fill.rs:516` makes `hedge_p = 0.08 + 0.35 × leafy` (up to 0.45).
    That is from tree canopy over the line in the photo, which says nothing about what stands under it. The cloud
    separates a thin single-return board line (fence) from a wide multi-return mass (hedge).
  - Generated chain link (1.2 m) and 15 % low boards (`fill.rs:464-475`), e.g. lots 47, 57, 62, 13, 18: wrong for
    California back yards. The LiDAR top is 1.9-2.5 m on those lines.
  - LiDAR fences under 1.45 m become chain link (`real.rs:383`, 24 runs). In this cloud low tops come from sparse
    returns on 6 ft boards. Better default in `na_west`: boards whatever the measured top, with the height clamped
    to 1.8-2.1 m on lot lines.
- **Height**:
  - LiDAR fence tops (median of per-0.5 m maxima) run 1.9-2.5 m on back lines: 6 ft boards with lattice, some
    vines.
  - The map has 1.8 m (generated boards), 1.2-1.3 m (hedge, chain link, 15 % low boards), or 2.5-2.6 m on
    LiDAR runs (37 runs at the 2.6 m clamp, mostly vine or shrub tops).
- **Missing**: 5 confirmed side lines within 100 m.
  - Lot 59 west and east; lot 61 west.
  - Lot 62 middle line; lot 64 east (x 201, y 217-252); lot 43 east.
  - `house_on_lot` skips lines it judges already fenced, or rolls `p_fence` low where the LiDAR band share is
    under 0.33 (`fill.rs:503-508`).
- **LiDAR detector recall** (cause (a)):
  - `lidar::fences` returns 174 runs with a median length of 4.5 m. It covers about 10 % of the confirmed back-line
    length, though the 0.25 m band raster shows near-continuous lines on almost every lot line. Its 12 m tiles,
    building exclusion and `judge()` rejections fragment and drop them.
  - `fill::fence_high_share` already measures the same evidence along each lot line, but only to set a
    probability.
  - Using it to place an observed fence (measured position and height) would replace most of the generated
    fencing with measured fencing.
- **Doubled fences**: 10 runs, 66 m. A generated fence lies 1-2.6 m beside a LiDAR fence:
  - (122.6, 85.5) and (122.6, 124.3);
  - (143.2, 224.0);
  - (160.2, 112.4);
  - (196.3, 128.7);
  - (205.8, 47.1), (241.0, 46.9);
  - (276.6, 72.8);
  - (282.3, 185.9).

### Trees

- 908 trees: 902 from sources (NAIP crowns plus LiDAR tops the photo missed) and 6 generated (commons patios, see
  above).
- **On no tall canopy (82)**: the LiDAR maximum within 0.6 × the crown radius is under 2.5 m, but the map tree is
  6-9 m. 37 are in front yards, 36 in back yards. Within 100 m (x, y, map height, LiDAR max):
  - (148.5, 150.9, 8.7 m, 1.1 m), (149.1, 141.9, 8.1, 1.3), (148.5, 126.9, 8.0, 1.3), (162.9, 125.1, 7.6, 1.2):
    parked cars on the Chateau Common lane, at the address block's front.
  - (145.5, 201.3, 10.8, 0.1), (178.5, 219.9, 9.4, 0.1), (149.7, 223.5, 8.9, 0.4), (159.9, 226.5, 7.5, 0.0),
    (210.3, 242.1, 6.8, 0.0), (63.3, 240.3, 8.1, 0.4), (56.7, 132.9, 7.8, 0.0), (55.5, 128.1, 6.6, 0.1),
    (105.3, 54.3, 12.9, 0.0), (128.7, 218.1, 6.9, 0.1): lawn or paving.
  - (70.5, 182.1), (74.7, 184.5), (73.5, 207.3), (239.7, 198.9), (91.5, 99.9), (111.9, 92.7), (83.1, 68.1),
    (151.5, 65.7), (245.7, 51.3), (62.7, 249.9): foundation shrubs at 1.6-2.3 m.
  - Cause (a): the LiDAR showed the truth. `real::apply_lidar` (`real.rs:284-316`) only adds LiDAR trees and
    re-heights matched crowns; a photo crown with no LiDAR top keeps a guessed height.
  - Fix: where the cloud covers a crown, drop it, or make it a `YardKind::Shrub` if the canopy there is 0.8-2.5 m.
- **Over-split crowns**:
  - One spreading crown becomes 2-4 overlapping trees. Examples: (128-142,175-182) in front of house #16 has 4 map
    trees on one 2-top LiDAR crown; the north row's front yards (100-172,175-185) have 17 trees on ~9 LiDAR
    crowns.
  - The photo-to-LiDAR match radius (`reach`, 0.75 × the crown radius, at least 2.5 m) misses many pairs.
    `rr.lidar_tree_heights` = 107 matched against 218 LiDAR trees added. The NAIP registration also sat at its 3 m
    clamp (`aerial_shift_m = (-3.0, 0.6)`). So a LiDAR top next to a misplaced photo crown is added as a second
    tree.
  - Fix: where 3DEP covers the square, use LiDAR tops (`lidar::trees`) as the tree list and take only species,
    colour and leaf state from the photo.
- **Front vs back**:
  - Front-yard trees confirmed by the LiDAR (e.g. the street-side crowns in front of the north row, the big tree
    at (136.8,155.3) in front of the address) are real. In the 2026 photo many are leafless deciduous trees, not
    gone.
  - Those front yards look wrong in the game mainly for three reasons: the false trees on cars and shrubs, the
    over-splitting, and every tree being an evergreen crown 6-13 m tall.
- **No tree source tag**: `sim::map::Tree` has no `source`, so neither the game nor the survey can tell a measured
  tree from a guessed one.

### Buildings

| Building (map #) | Where | Map | Reality and evidence | Cause |
|---|---|---|---|---|
| 82, 83, 84, 22 | address block (127-147, 117-152) | Terrace, eave 2.7-2.8 m + rise 2.6-5.5 m, 1 storey; grey roof; Concrete | 2-storey stucco townhouses, clay tile (photo colour; LiDAR 2.8 m on the outer 1 m, then 5.3-7.1 m) | (a) LiDAR `lidar::roof_of` eave (`lidar.rs:1859`); (a) photo colour ignored (`build.rs:732`); split_rows wall (`real.rs:578`) |
| 23, 86, 85 | south block (130-152, 55-92) | two N-S strips (294 and 337 m², 1 storey, rise 4-5.4 m) plus a 17 m² sliver with a 6 m generated roof | 4 units stacked N-S, 2 storeys, tile; 4 parcels of 287 m² | (a) parcels; `real::split_rows` does not cut a row across its short axis on lot lines |
| 88, 89, 90, 87, 24 | south row (170-210, 55-75) | 1-storey, rise 3.6-5.4 m; #90 a 23 m² "Terrace" | 2-storey tile townhouses | (a) LiDAR eave; #90 is a fragment |
| 66, 108, 109, 110, 111 | SE row (235-280, 55-75) | mostly 1-storey, rise 5.1-5.3 m | 2-storey tile | (a) LiDAR eave |
| 104, 105, 106, 54, 107 | east row (270-300, 150-175) | 1-storey, rise 3.6-5.6 m, Concrete | 2-storey tile | (a) |
| 25, 91-101, 26, 27, 28 | Chateau Common east rows | 2-storey (right), grey roof, Concrete | tile roofs, stucco | (a) colour; `real.rs:578` |
| 61, 62, 64, 59 | (166,110), (166,145), (259,97), (250,136) | House, 78-84 m² | single-storey garage or carport blocks (tile roof, ~3 m) | (c)/(a): no kind rule. Better: a small single-storey building in a common with no door to a home is a Garage |
| 56 | (219,101) | House | pool cabana by the HOA pool | as above |
| 18+78, 19+79, 20+80, 21+81, 29+102, 17+77 | north row (140-235, 182-198) | 12 Terrace homes | 6 detached houses, each mapped in OSM as two halves (front and back massing) | (a) parcels show one lot each; `build::mark_terraces` extension rule needs ≥1/0.6 size ratio |
| 36, 37, 8, 39, 46, 44, 12, 13 | single-family houses | 1 storey with 4.0-6.0 m rise | LiDAR 2.9 m on the outer 1-1.5 m, then 6.2-8.0 m: 2-storey with a ground-floor skirt or porch roof | (a) LiDAR eave |
| 34 | (186,231), 425 m² | Flat roof, 5.3 m | large hipped roof (photo) | (a) `roof_of` shape on a complex roof |
| 38 | (81,236) | 3 storeys, flat, 10.3 m | 2-storey with a pitched roof (LiDAR median 7.4 m, p95 9.8 m) | (a) |
| none | east edge (293-300, 88-117) | nothing | carport row, LiDAR 3.1-3.5 m flat | (a) LiDAR. `roof_homes` only outlines homes over 250 m² of roof |
| walls, all homes | | Brick 12 (10 houses from `real.rs:597`), Concrete 36 | stucco (most), wood siding | (c) regional mix exists (`build::facade_material`) but these two paths bypass it |

Footprints themselves are good: every LiDAR building over 20 m² in the square has a footprint except the east-edge
carports and a few small garages.

### Yard objects

- **Pools**:
  - All 6 map pools are real: (75,223), (35,222), (126,202), (14,156), (220,112) HOA pool, (6.5,54).
  - Missed: a ~40 m² pool at the west edge (0-5, 135-148), clear in both photos. The piece touches the map edge.
    A spa at the north edge (166,297).
  - The light-blue ~5×8 m covered pool or structure at (137-143, 196-206) is drawn as a 2.3 m² hot tub.
- **Hot tubs**: false ones at (116.9,240.1) and (117.4,237.5), the roof of an RV parked on the driveway (LiDAR
  3 m block, 21 m²), and at (168.9,96.0), a white car. (102.0,218.4) is doubtful. The real ones: (103.4,207.1), a
  covered spa, and probably (259.5,246.6).
  - Cause (a): `detect.rs:658` calls any blue piece under 7.5 m² a hot tub. The LiDAR (a 0.9-1.2 m box, not 3 m;
    not on a driveway) would reject them.
  - The RV itself is missing (generated cars stand only on streets).
- **Patios** (109, 6,303 m²):
  - 18 are mostly green lawn in the March 2026 photo, e.g. (97-110, 198-210) and (146-158, 195-212). 9 are mostly
    under canopy over 2.5 m. In the game they read as big beige slabs.
  - Cause: NAIP of 18 May 2022 was taken in the drought, with lawns brown or dead and read as paving or soil.
  - (b): NAIP 2020-05-25 is on the same Planetary Computer STAC (same 0.6 m) and would at least vote. The 2026
    0.34 m Esri layer is not open data. The city's `Aerials/Aerial2024` ImageServer is listed but did not answer.
- **Garden beds** (36): 9 lie on lawn, e.g. (217-237, 200-212), and 7 under canopy. The red-roofed shed at
  (215-219, 210-216) is drawn as a garden bed.
- **Sheds, patio covers, play structures**:
  - The map has 1 shed. The LiDAR shows about 45 flat, mostly single-return 1.8-4 m blocks of 4-35 m² in lots,
    outside buildings, roads and driveways. 10 more on driveways are vehicles or RVs.
  - Checked against the 2026 photo: the shed at (218.2,214.8) (2.2-2.9 m), the shed or structure at (202,215.5),
    the patio cover at (193.4,199.1), the pergola or beds at (160,205), the structure at (140.6,212.1) (29 m²),
    the shed at (145.1,214.8). Full list: north row backs (99-145, 186-226), (53.7,213.7), (22.7,220.2),
    (129.2,225.8), (223.0,227.5), (235.2,214.6).
  - Cause (a): `real::apply_lidar` uses the cloud only to delete flat photo sheds, never to add the ones it
    shows.
- **Decks and raised beds**:
  - The photo found 9 decks and no raised beds (0.6 m imagery cannot). The 23 generated `RaisedBed` objects are
    `planting.rs` flower boxes against front walls (two of them on the address unit's north wall), not backyard
    beds.
  - The LiDAR shows 51 low (0.3-0.95 m) single-return rectangles of 3-40 m² in lots. 27 stand against a house
    wall (deck-like), e.g. (117.0,188.9), (182.7,186.5), (49.5,189.9), (61.2,229.5), (228.2,214.6),
    (242.5,218.9), (148.0,119.9). Only 5 match a map deck, bed or hot tub.
  - Cause (a) for the decks against walls: 3DEP. (c) for raised beds: the generated fill invents decks only on
    lots without a photo (`fill.rs:529-535`). Better default for photographed lots too: one deck or patio against
    the back wall where the LiDAR shows a 0.3-0.9 m platform.
- **Driveways**: 58 from the photo. 4 detached houses in the box have no driveway to the street: #14 (81,194),
  #15 (105,190), #16 (128,190), #31 (247,242).
  - The 2026 photo shows a concrete driveway at each, e.g. (133-138, 172-182) for #16. The NAIP drive is under
    cars and tree shade.
  - Cause (a), partly: the photo shows the concrete at their kerb ends. Better default (c): every detached house
    with its garage facing a street gets a driveway from the garage face to the kerb when the photo finds none.

### Streets and sidewalks

- **North street** (y 256-264, x 0-250):
  - Map 6.0 m with no sidewalk. The 2026 photo shows ~8-8.5 m of asphalt (x 100 and 150 profiles) and sidewalks
    on both sides.
  - OSM maps only the south sidewalk, as a separate footway (y ≈ 253). The road keeps `walk_m = 0`, so the north
    sidewalk is missing.
  - Cause (a): `streets::measure` did not measure this road (6 of 14 roads measured), though it is open in the
    photo.
- **South Livermore Avenue** (NE corner): map 9.6-13.8 m, one carriageway. The photo shows a divided 4-lane
  arterial with a median and bike lanes, roughly 20 m. OSM tags `lanes=3` on a single centreline. Cause (a)/(c):
  OSM tags only lanes. Better: carriageway width from lanes, about 3.5 m per lane plus a median where the photo
  shows one.
- **Chateau Common lane** (x ≈ 152-159): map 4.8 m. Real ~6.5 m of asphalt plus perpendicular parking bays (with
  carports at the east edge). Cause (a): photo.
- **Middle street** (y 160-171): 10.2 m with 2.1 m walks, measured, right. The OSM south sidewalk is drawn as a
  path on top of the road's own 1.8 m walk.
- **Arroyo Mocho Trail** (y ≈ 35-41): drawn as a 2 m path, right.
- **The creek bed**: the dry gravel channel of Arroyo Mocho (y 0-25 along the south edge) is drawn as park lawn.
  Cause (b): USGS NHD (not used) or OSM `waterway` just outside the extract.

### Street furniture (all generated)

- **Utility poles (34) and overhead wires**:
  - None of the 34 positions has an isolated tall return in the LiDAR. The cloud keeps the highest return per
    0.5 m cell, so a 9 m pole or its wires would show; they do not, even along the open north street (y ≈ 260) or
    by the Chateau Common lane.
  - The subdivision is a post-1970 California tract, where utilities are underground.
  - Examples: (154.3,153.1) and (152.1,116.4), at the address lane; (97.9,160.6), (135.9,161.3), (173.9,161.9),
    (212.2,161.5) along the middle street.
  - Cause (c) by rule (`street_furniture.rs:225-245`). Better: no poles where the elevation shows none, and none
    in tracts built after ~1970. Year built is in the city's `YearBuilt` layer (b) and in the Alameda assessor
    data.
- **Street lamps (31)**: no pole returns at any position. The one isolated 8.8 m return in the box, (115,160) on
  the middle street's south side, has no map lamp near it. The 5 lamps on the Arroyo Mocho Trail
  ((19.9,38.7) … (239.5,36.4)) stand in open grass where a lamp would be obvious in the LiDAR: not there.
  - Cause (b): the City of Livermore `CommunityDevelopment/StreetLights` FeatureServer. It is listed but did not
    answer during the audit.
- **Stop signs (11)**:
  - (154.4,140.7), (160.0,125.8), (178.7,125.3), (154.0,91.9) and (162.5,79.1) stand inside the private Chateau
    Common lane.
  - (154.4,140.7) is beside the address unit's front door. A stop sign there is implausible.
  - Unverifiable from imagery at 0.34 m. Cause (b): the city's `PublicWorks/StreetSigns` layer.
- **Hydrants (13), mailboxes (19), post box (166.7,137.7)**: unverified.
  - Hydrants: cause (b), the city's `WaterMainsStructures`.
  - Mailboxes: condos usually have cluster boxes, and the generated kerbside post mailboxes on the HOA lane
    ((171.9,109.1), (90.5,171.6), …) are likely wrong.
  - The post box sits mid-lane in a private complex.
- **Benches (6)**: in the open space by the trail, unverified.

### Hedge props through buildings

55 of 477 hedge props stand inside building footprints, for example along y 134.8 and 142.7 straight through the
address block (x 121-146) and along y 117.4. The fill draws hedges on lot lines (`push_fence` → `hedge_line`).
`cut_fences_in_buildings` then removes the hedge's fence record inside the building but not the
`PropKind::Hedge` sections, which are what the client draws. Cause: pipeline bug (`fill.rs:1202`,
`cut_fences_where`).

## The address and its neighbours

**Unit #84, lot 28** (122.6-154.2 × 142.7-152.2, 299 m², the NE unit of the west block; the address point is its
NE corner):

- **Building**:
  - Map: Terrace, 2.7 m eave + 3.8 m rise, 1 storey, grey shingle, Concrete walls.
  - Real: 2-storey stucco unit with a clay tile roof.
- **Lot**: parcel is right but drawn 1.75 m east.
- **Back (west) line, x 120.1**:
  - Map: generated 1.3 m hedge, 1.75 m east of the real line at x ≈ 118.3.
  - Real: the LiDAR line there is ambiguous (canopy). The 2026 photo shows the units' fenced west patios.
- **North line (y 152.2)**: no fence in map. LiDAR ambiguous (lawn edge, shrubs).
- **Front (east, the lane)**:
  - False tree at (148.5,150.9), 8.7 m: the LiDAR shows a 1.1 m car.
  - Generated stop sign (154.4,140.7) and utility pole (154.3,153.1): neither is real.
  - Bins (145.3-146.1, 151.3): generated, plausible.
- **North side** (lawn strip to the middle street):
  - Real trees (126.9,153.9), (131.7,154.5), (136.8,155.3) and (143.7,155.7); LiDAR 11-12 m. Right.
  - 13 generated foundation shrubs and 2 flower boxes along the north wall. The photo shows a planted bed there:
    plausible.
- **Through the building**: hedge props along y 142.7 (the party wall with #83).

**#83, #82 and #22** (lots 25, 24, 22, south along the block):

- Same building errors as #84: 1 storey with a 5.3-5.5 m rise on #82 and #83 (LiDAR says 2 storeys), grey roof,
  Concrete walls.
- False trees on the lane parking at (149.1,141.9) and (148.5,126.9), plus (162.9,125.1) across the lane.
- West patio fences:
  - LiDAR fences on x 122.6 (y 122-127) are kept.
  - The generated board fence on x 120.1 (y 97-129) is 1.75 m east of the real one.
  - Hedge props through the building at y 134.8 and 117.4.

**North row across the middle street** (lots 42-53, y 175-217):

- 6 detached houses drawn as 12 terrace homes.
- Their shared back line y ≈ 216.9 (the real fence is at 214.4-217):
  - Right position on the E-W runs.
  - Generated hedges at 1.3 m on 3 of 7 lots; chain link at 1.2 m on lot 47 (149,217).
- Side lines 1.7 m east.
- Several 2-storey houses are 1-storey (#17, #79).
- Front yards: false trees (128-150, 182-188) on shrubs; over-split street-side crowns.
- No driveways for #15 and #16.
- Backyard sheds and patio covers missing: (145,215), (140.6,212), (193,199), (202,215), (218,214).
- Lawns drawn as patios at (97-110, 198-210) and (146-158, 195-212).

**Chateau Common east** (lot 31):

- Rows have 2 storeys (right) but grey roofs and Concrete walls.
- Garage and carport blocks #62 and #59 are typed as homes.
- Generated patios, fences and trees in the common lawn.
- HOA pool right.
- Cabana #56 is typed House.

## Lot by lot (within ~100 m)

Columns:

- Fence verdicts: `OK` means a board fence of at least 1.5 m within 1 m of the real line; `[gen]` or `[LiDAR]` is
  where the map's fence came from. "LiDAR sees none" usually means a line under canopy, not a missing fence.
- Trees "bad": LiDAR under 2.5 m within the crown, or more than 2 m from canopy over 4 m.
- Yard objects marked `*` are generated.
- "LiDAR sheds/covers missing": flat 1.8-4 m single-return blocks in the lot that the map lacks (some may be
  vehicles).

| lot | centre x,y | m2 | homes (main #) | height (map; LiDAR) | roof real->map, walls | back lines | side lines | trees front (bad) / back (bad) | yard objects (* generated) | LiDAR sheds/covers missing |
|---|---|---|---|---|---|---|---|---|---|---|
| 57 | 241,237 | 1139 | 2 House #31 | eave 4.4+3.7 st1 | grey->shingle, Plaster | 1.6m off [gen]; OK [gen]; OK [gen]; 1.6m off [gen]; 1.6m off,ChainLink,1.2m [gen] | 1.8m off,Hedge,1.3m [gen]; ChainLink,1.2m [gen]; ChainLink,1.2m [gen]; ChainLink,1.2m [gen] | 7 (3 bad) / 9 (0 bad) | Deck 1, Driveway 1, HotTub 1, Patio 2, RaisedBed* 1 | 0 |
| 59 | 58,235 | 854 | 1 House #39 | eave 2.9+5.3 st1 (LiDAR: 2-storey) | tile->shingle, Wood | Hedge,LiDAR sees none [LiDAR] | MISSING; MISSING | 4 (1 bad) / 10 (3 bad) | Driveway 3, GardenBed 2, Patio 1 | 1 |
| 65 | 213,235 | 806 | 1 House #33 | eave 2.8+3.5 st1 | grey->clay, Plaster | Hedge,1.3m [gen]; OK [gen]; Hedge,1.3m,LiDAR sees none [gen] | MISSING; 1.8m off,Hedge,1.3m [gen] | 6 (3 bad) / 5 (5 bad) | Driveway 1, Patio 1 | 1 |
| 63 | 152,235 | 506 | 1 Terrace #103 | eave 7.1+2.1 st2 | grey->shingle, Wood | OK [gen]; ChainLink,1.2m [gen] | 1.8m off [LiDAR]; 1.8m off,Hedge [LiDAR] | 3 (0 bad) / 4 (2 bad) | Patio 2 | 0 |
| 49 | 166,235 | 506 | 2 Terrace #35 | eave 7.2+1.9 st2 | grey->shingle, Wood | Hedge,1.3m,LiDAR sees none [gen] | 1.8m off [LiDAR]; 1.8m off,Hedge,1.3m [gen] | 4 (0 bad) / 4 (1 bad) | Patio 1 | 1 |
| 64 | 188,235 | 997 | 1 House #34 | eave 5.3+0.0 st1 | grey->shingle, Brick | OK [gen]; Hedge,1.3m [gen] | 1.8m off,Hedge,1.3m [gen]; MISSING | 7 (1 bad) / 4 (1 bad) | Driveway 2 | 1 |
| 61 | 109,233 | 965 | 2 House #37 | eave 3.0+6.0 st1 (LiDAR: 2-storey) | grey->clay, Plaster | Hedge [LiDAR] | MISSING; 1.8m off,Hedge,1.3m [gen] | 1 (0 bad) / 3 (0 bad) | Driveway 1, HotTub 4, Patio 2 | 1 |
| 60 | 83,233 | 966 | 1 House #38 | eave 10.3+0.0 st3 | grey->shingle, Brick | LiDAR sees none [gen] | MISSING; 1.8m off,Hedge,1.3m [gen]; 1.8m off,Hedge,1.3m [gen] | 6 (0 bad) / 5 (0 bad) | GardenBed 1, Patio 1, Pool 1, RaisedBed* 1 | 0 |
| 62 | 133,230 | 1028 | 2 House #36 | eave 2.9+6.0 st1 (LiDAR: 2-storey) | grey->shingle, Brick | Hedge,1.3m,LiDAR sees none [gen]; Hedge,1.3m [gen] | 1.8m off,Hedge,1.3m [gen]; MISSING; 1.8m off,Hedge [LiDAR]; 1.7m off,ChainLink,1.2m,LiDAR sees none [gen] | 3 (0 bad) / 9 (2 bad) | Driveway 1, Patio 2 | 2 |
| 38 | 257,216 | 1043 | 1 House #30 | eave 2.7+2.4 st1 | grey->clay, Plaster | 1.6m off [gen]; 1.7m off [gen]; 1.6m off [gen]; 1.7m off,Hedge [LiDAR] | OK [gen] | 17 (0 bad) / 4 (0 bad) | Driveway 1, Patio 4, RaisedBed* 2 | 0 |
| 55 | 49,201 | 1528 | 1 House #13 | eave 4.7+4.1 st1 | grey->shingle, Brick | Hedge,1.3m,LiDAR sees none [gen]; Hedge,LiDAR sees none [LiDAR] | OK [gen]; 1.8m off [gen]; 1.8m off,Hedge,1.3m [gen]; 1.7m off [gen] | 6 (2 bad) / 7 (0 bad) | Driveway 3, Patio 3, RaisedBed* 3 | 1 |
| 53 | 232,198 | 626 | 2 Terrace #29 | eave 5.6+1.2 st2 | grey->clay, Plaster | Hedge,1.3m [gen]; OK [gen] | 1.7m off [gen]; 1.7m off [gen] | 4 (1 bad) / 3 (2 bad) | Deck 1, GardenBed 2, Patio 2 | 2 |
| 52 | 216,196 | 703 | 2 Terrace #21 | eave 2.7+1.8 st1 | tile->clay, Plaster | OK [gen] | 1.7m off [gen]; 1.7m off [gen] | 1 (0 bad) / 6 (3 bad) | GardenBed 1, Patio 1, RaisedBed* 1 | 1 |
| 51 | 199,196 | 710 | 2 Terrace #80 | eave 4.6+2.2 st1 | tile->shingle, Wood | OK [gen]; Hedge,1.3m,LiDAR sees none [gen] | 1.7m off [gen]; 1.7m off,1.2m [gen] | 4 (0 bad) / 4 (0 bad) | GardenBed 1, Patio 1 | 1 |
| 50 | 182,196 | 711 | 2 Terrace #19 | eave 5.6+1.2 st2 | grey->clay, Plaster | Hedge,1.3m [gen] | 1.7m off,1.2m [gen]; 1.7m off [gen] | 5 (2 bad) / 6 (0 bad) | Patio 2 | 1 |
| 48 | 165,196 | 711 | 2 Terrace #18 | eave 2.8+1.7 st1 | grey->clay, Plaster | OK [gen]; Hedge,1.3m,LiDAR sees none [gen] | 1.7m off [gen]; 1.7m off,Hedge [LiDAR] | 5 (1 bad) / 8 (1 bad) | Patio 2 | 0 |
| 43 | 84,196 | 954 | 2 House #14 | eave 4.2+3.5 st1 | grey->shingle, Plaster | LiDAR sees none [gen] | 1.7m off [gen]; MISSING | 3 (1 bad) / 8 (1 bad) | GardenBed 2, Patio 2, Porch 1 | 1 |
| 44 | 108,195 | 977 | 1 House #15 | eave 5.2+3.8 st1 | grey->clay, Plaster | Hedge [LiDAR] | MISSING; 1.8m off,Hedge,1.3m [gen]; 1.8m off,Hedge [LiDAR] | 4 (0 bad) / 12 (3 bad) | HotTub 1, Patio 1, RaisedBed* 1 | 4 |
| 47 | 149,194 | 636 | 1 Terrace #17 | eave 2.8+4.0 st1 (LiDAR: 2-storey) | grey->shingle, Brick | ChainLink,1.2m [gen]; Hedge,1.3m,LiDAR sees none [gen] | 1.7m off,ChainLink,1.2m,LiDAR sees none [gen]; 1.7m off,Hedge [LiDAR]; 1.7m off [gen] | 3 (1 bad) / 8 (3 bad) | GardenBed 1, HotTub 1, Patio 2 | 1 |
| 42 | 130,191 | 634 | 2 House #16 | eave 2.8+2.4 st1 | grey->shingle, Plaster | Hedge,1.3m [gen] | 1.7m off [gen]; 1.8m off,Hedge [LiDAR] | 6 (1 bad) / 1 (0 bad) | Deck 1, Patio 2, Pool 1 | 1 |
| 28 | 138,147 | 299 | 1 Terrace #84 (address) | eave 2.7+3.8 st1 | tile->shingle, Concrete | Hedge,1.3m,LiDAR sees none [gen] | 1.8m off [gen]; MISSING | 2 (1 bad) / 0 (0 bad) | RaisedBed* 2 | 0 |
| 29 | 99,143 | 1144 | 1 House #10 | eave 3.2+1.5 st1 | grey->shingle, Brick | 1.8m off,Hedge,1.3m [gen]; 1.8m off,Hedge,1.3m [gen]; 1.8m off [gen] | OK [gen] | 15 (0 bad) / 10 (2 bad) | Driveway 1, Patio 1, RaisedBed* 1 | 1 |
| 25 | 137,139 | 270 | 1 Terrace #83 | eave 2.8+5.3 st1 (LiDAR: 2-storey) | tile->shingle, Concrete | 1.8m off,Hedge,1.3m [gen] | OK [gen]; Hedge,1.3m,LiDAR sees none [gen]; Hedge,1.3m [gen] | 1 (1 bad) / 2 (0 bad) | Driveway 1 | 0 |
| 27 | 41,132 | 1385 | 1 House #11 | eave 5.7+3.5 st2 | grey->shingle, Brick | LiDAR sees none [gen] | 1.8m off [gen]; 1.7m off,LiDAR sees none [gen] | 15 (2 bad) / 12 (0 bad) | Patio 1 | 1 |
| 24 | 137,131 | 270 | 1 Terrace #82 | eave 2.8+5.5 st1 (LiDAR: 2-storey) | tile->shingle, Concrete | 1.8m off [gen]; OK [gen] | Hedge,1.3m [gen]; OK [LiDAR]; 1.2m [gen] | 1 (1 bad) / 0 (0 bad) | Patio 1 | 0 |
| 31 | 220,125 | 7137 | 18 Terrace #27 (common) | eave 5.8+1.6 st2 | tile->shingle, Concrete | OK [gen] | MISSING; 1.8m off [gen] | 77 (8 bad) / 31 (1 bad) | Driveway 11, GardenBed 3, HotTub 1, Patio 4, RaisedBed* 4 | 0 |
| 22 | 138,122 | 293 | 1 Terrace #22 | eave 2.7+2.6 st1 | tile->shingle, Concrete | 1.8m off [LiDAR] | Hedge,1.3m [gen]; OK [LiDAR] | 0 (0 bad) / 1 (0 bad) | Patio 1 | 0 |
| 23 | 101,115 | 1149 | 1 House #9 | eave 6.2+2.3 st2 | grey->clay, Plaster | OK [gen]; 1.7m off [gen] | OK [gen]; OK [gen] | 7 (0 bad) / 15 (7 bad) | Driveway 1, Patio 4 | 1 |
| 14 | 220,107 | 801 | 1 House #56 (pool cabana) | eave 3.2+1.4 st1 | grey->clay, Plaster | OK [gen] | 1.8m off [gen]; MISSING | 4 (1 bad) / 6 (0 bad) | GardenBed 1, Patio 4, Pool 1, RaisedBed* 1, Woodpile* 1 | 1 |
| 39 | 213,94 | 6782 | south common | (rows below) | tile->shingle, Concrete | 12 lines: 3 OK, 6 at 1.8 m off, 1 hedge, 1 chain link, 1 missing | 29 lines: 6 OK, 10 at 1.8 m off, 7 hedge or low, 4 missing | 41 (5 bad) / 58 (0 bad) | Driveway 4, GardenBed 2, Patio 7 | 0 |
| 18 | 102,77 | 1752 | 1 House #8 | eave 3.0+6.0 st1 (LiDAR: 2-storey) | grey->clay, Plaster | 1.8m off [gen] ×4 | OK [gen]; 1.3m off,ChainLink,1.2m [gen]; OK [gen] | 4 (1 bad) / 15 (4 bad) | Driveway 1, GardenBed 3, Patio 7 | 1 |
| 9 | 138,77 | 287 | 1 Terrace #86 | eave 4.3+4.0 st1 | tile->shingle, Concrete | 1.8m off [gen] | Hedge,1.3m [gen]; OK [gen]; OK [LiDAR] | 1 (1 bad) / 1 (1 bad) | - | 0 |
| 5 | 138,69 | 287 | 2 Terrace #23 | eave 2.9+5.4 st1 (LiDAR: 2-storey) | tile->shingle, Concrete | 1.8m off [gen] | OK [LiDAR]; Hedge,1.3m [gen]; LiDAR sees none [gen] | 1 (1 bad) / 2 (0 bad) | Driveway 1 | 0 |
| 12 | 241,66 | 315 | 1 Terrace #66 | eave 2.7+5.1 st1 (LiDAR: 2-storey) | tile->shingle, Concrete | 1.2m [gen] | 1.8m off,Hedge [LiDAR]; MISSING | 0 (0 bad) / 1 (1 bad) | Deck 1 | 0 |
| 13 | 73,66 | 1496 | 1 House #7 | eave 4.0+5.7 st1 | grey->shingle, Brick | ChainLink,1.2m [gen] | 1.3m off,ChainLink,1.2m [gen]; MISSING | 4 (0 bad) / 22 (5 bad) | Deck 1, GardenBed 2, Patio 6 | 2 |
| 2 | 203,66 | 310 | 1 Terrace #24 | eave 2.7+2.6 st1 | tile->shingle, Concrete | Hedge,1.3m [gen] | 1.8m off [gen]; 1.8m off,Hedge [LiDAR] | 3 (2 bad) / 2 (1 bad) | Patio 1 | 0 |
| 7 | 178,65 | 295 | 1 Terrace #89 | eave 2.7+4.0 st1 (LiDAR: 2-storey) | tile->shingle, Concrete | 1.8m off,Hedge,1.3m [gen] | Hedge [LiDAR]; ok(no fence) | 1 (1 bad) / 0 (0 bad) | - | 0 |
| 11 | 250,64 | 279 | 1 Terrace #108 | eave 2.8+5.3 st1 (LiDAR: 2-storey) | tile->shingle, Concrete | 1.2m [gen] | 1.8m off,Hedge [LiDAR]; 1.8m off [gen]; 1.8m off,Hedge [LiDAR] | 1 (0 bad) / 2 (2 bad) | Driveway 1, Patio 1 | 0 |
| 1 | 195,64 | 272 | 1 Terrace #87 | eave 5.7+2.7 st2 | tile->shingle, Concrete | OK [LiDAR] | 1.8m off,Hedge [LiDAR]; 1.8m off [LiDAR]; 1.8m off,Hedge,1.3m [gen] | 0 / 0 | Deck 1, Driveway 1, Patio 1 | 0 |
| 8 | 258,64 | 271 | 1 Terrace #109 | eave 2.8+5.3 st1 (LiDAR: 2-storey) | tile->shingle, Concrete | 1.2m [gen] | 1.8m off,1.2m [gen]; 1.8m off [gen]; 1.8m off,Hedge [LiDAR] | 1 (0 bad) / 0 | - | 0 |
| 0 | 187,64 | 266 | 1 Terrace #88 | eave 2.7+5.4 st1 (LiDAR: 2-storey) | tile->shingle, Concrete | Hedge,1.3m [gen] | 1.8m off,Hedge,1.3m [gen]; 1.8m off,ChainLink,1.2m [gen]; 1.8m off,Hedge,1.3m [gen] | 0 / 0 | Patio 1 | 0 |

## Beyond 100 m (coarser)

- **West column** (x < 50; large lots with pools):
  - Pools right except the one at the west edge (0-5, 135-148), which is missed.
  - Same 1.75 m side-line offset.
  - Brick walls on #11, #12, #4 and #40 (stucco in reality).
  - Several back lines carry generated 1.3 m hedges.
  - The OSM `service=driveway` (70,165)→(27,209) is drawn as a 3 m alley. In reality it is a shared concrete
    apron 6-10 m wide from the cul-de-sac to three houses. Cause (a): the photo shows the paving.
- **North of the north street** (y > 265):
  - Houses right, apart from roof material. #44, #45 and #46 get clay tile on grey roofs; #51 and #52 have tile
    roofs drawn grey.
  - No sidewalk on the street's north side.
  - The poles along y ≈ 260 are invented.
- **NE arterial**: too narrow (see Streets). Whether the lots backing onto it have a masonry sound wall could not be
  told from the LiDAR or the photo. The city's `PublicWorks/Walls2023` layer (b) would say; the map has generated
  boards there.
- **East edge** (x > 270): townhouse rows #104-#107 are 1-storey with a 5+ m rise (2-storey real), with grey roofs
  on tile. The carport row at (293-300, 88-117) is missing.
- **South open space** (y < 45):
  - Real: Robertson Park grassland, the Arroyo Mocho Trail, and the dry creek channel at y 0-25.
  - Map: park lawn with photo trees (real oaks, fine), 6 generated benches, and 5 generated trail lamps (not
    there).
  - The creek channel is lawn.

## Sources: used, available, not used

| Source | Status here | Would fix |
|---|---|---|
| USGS 3DEP 2021 (raw 76 pts/m²; cached 997k) | used, under-exploited | fence lines and heights, storeys, sheds, decks, false trees, crown count, pole absence |
| Alameda County parcels | used, not registered | everything on lot lines once shifted (-1.75, +0.25) |
| NAIP 2022-05-18, 0.6 m | used | roof colour → clay tile (already sampled as `roof_rgb`) |
| NAIP 2020-05-25, 0.6 m (same STAC) | not used | a second vote against drought-brown lawns read as patios and beds |
| City of Livermore ArcGIS (`gis.cityoflivermore.net`): `Aerials/Aerial2024`, `CommunityDevelopment/StreetLights`, `PublicWorks/StreetSigns`, `PublicWorks/TreesMaintained`, `PublicWorks/Walls2023`, `WetUtilities/WaterMainsStructures` (hydrants), `CommunityDevelopment/YearBuilt`, `Lotlines`, `Buildings` | listed in the public directory; every service timed out during the audit (HTTP 000) | street lights, signs, street trees, sound walls, hydrants, year built (→ no overhead wires), unit lot lines, a 2024 photo |
| USGS NHD | not used | the Arroyo Mocho channel |
| Esri World Imagery (2026, 0.34 m) | ground truth only; not open data | n/a |

## Fixes, ranked by accuracy gain

1. **Register lots to the cloud.** Shift parcels by the fit of lot lines to 0.6-2.8 m LiDAR returns (±3 m search),
   or by the OSM→LiDAR registration, before snapping and filling. Here it is (-1.75, +0.25).
   - Gain: moves ~60 % of side and back fence runs (≈ 40 lines within 100 m) onto the real fence; ends the
     doubling; corrects lot shapes for `split_rows`.
   - Code: `real::apply_lots` (`real.rs:77`) and the order in `lib.rs::stages` (lots before LiDAR; the shift is
     known only in `apply_lidar`, `real.rs:213`).
   - Source: 3DEP.
2. **Make lot-line fences observed where the cloud shows them.** For each lot line with `fence_high_share` ≥ 0.33,
   emit a measured board fence at the LiDAR line, with height from core returns clamped to 1.8-2.1 m. Stop the
   generated hedge, chain-link and 1.2 m variants in `na_west`.
   - Gain: back lines right from 5/18 to ~16/18 within 100 m; side lines similar; removes 454 m of false hedge
     and 290 m of low fencing.
   - Code: `fill.rs:464-475` (lot material and height), `fill.rs:503-516` (probability and hedge rule),
     `real.rs:383` (`lidar_fence_material`: low → Wood in North America), `lidar::fences` (recall: `judge`,
     tiles, building exclusion).
   - Source: 3DEP.
3. **Roof tile from the photo, walls from the regional mix.**
   - `clay_tile` from roof colour (red minus blue > 35 on the registered photo), not `vary_ring` (`build.rs:732`).
   - Keep or reset the wall to `facade_material` when `split_rows` retypes to Terrace (`real.rs:578`) and when
     Other becomes House (`real.rs:597`).
   - Gain: 64 roof and 46 wall errors; climbing behaviour on 36 townhouses.
   - Source: NAIP RGB (already fetched).
4. **Eave and storeys from the main roof plane.** Ignore a skirt plane on the outer 1-1.5 m when the height inside
   jumps by more than 2 m. Take the eave from the largest plane's low edge measured 1.5 m in, and cap the rise by a
   plausible pitch (≤ 35°).
   - Gain: 19 homes (all townhouse rows, the address block, 8 houses).
   - Code: `lidar::roof_of` (`lidar.rs:1856-1866`), `storeys_from_eave`.
   - Source: 3DEP.
5. **Trees from the cloud where it covers.** Use `lidar::trees` tops as the tree list; attach photo crowns only
   for appearance. Drop photo crowns with LiDAR under 2.5 m inside the crown (or make them shrubs if 0.8-2.5 m).
   - Gain: removes 82 false trees (37 in front yards, 4 at the address lane) and 138 displaced trunks, and
     brings the count from 908 toward the ~450 crowns the cloud shows (over-split duplicates).
   - Code: `real::apply_lidar` tree block (`real.rs:281-316`), `real::apply_aerial` crowns.
   - Source: 3DEP.
6. **Add LiDAR outbuildings and decks.** Flat, single-return blocks of 1.8-4 m and 4-35 m² in a lot, off
   driveways, become sheds or patio covers. 0.3-0.9 m platforms against a back wall become decks.
   - Gain: ~45 structures and ~27 decks; the user's missing "backyard fixtures".
   - Code: `real::apply_lidar` (which today only deletes photo sheds, `real.rs:218-232`).
   - Source: 3DEP.
7. **Building typing with parcels.**
   - Two touching footprints on one parcel make one detached home (`build::mark_terraces`, `build.rs:604`):
     6 houses.
   - Cut a row across its short axis on parcel lines (`real::split_rows`): the south block.
   - Small single-storey buildings in a common with no home door are garages or carports, not homes (`fill::lots`
     main and common logic, `real.rs:596`): 5 buildings.
   - Source: parcels.
8. **Photo yard objects: drought and vehicles.**
   - Reject hot tubs taller than 1.4 m or on a driveway (LiDAR): 3 false.
   - Do not turn brown lawn into patio or bed when the 2020 NAIP or the near-infrared says vegetation: ≥ 27
     patios, 9 beds.
   - Let edge-touching pools through: 1 pool.
   - Code: `detect.rs:658`, `real::apply_aerial`.
   - Sources: 3DEP, NAIP 2020.
9. **Street furniture from evidence.** No poles, wires or lamps where the cloud shows no tall thin return, and no
   poles in tracts built after ~1970. No stop signs or kerbside mailboxes inside private commons.
   - Gain: 34 poles, wires and 30 lamps removed; 5 implausible stop signs.
   - Code: `street_furniture.rs:93-245`.
   - Sources: 3DEP now; City of Livermore StreetLights, StreetSigns and YearBuilt when they answer.
10. **Streets.**
    - Measure the north street (6.0 → ~8.5 m) and give it its north sidewalk.
    - Widen the lane (4.8 → ~6.5 m).
    - Arterial width from `lanes` plus the median.
    - Code: `streets::measure`, `streets::from_osm_sidewalks`.
    - Sources: NAIP, OSM.
11. **Commons**: no generated patio fences or trees on an HOA common where the photo shows lawn (`fill.rs:820-840`,
    `house()` patio branch): 6 trees and ~12 fence runs.
12. **Hedge props cut with their fence**: remove `PropKind::Hedge` sections where `cut_fences_where` cuts a hedge
    (`fill.rs:1202`): 55 hedge sections inside buildings.
13. **Default driveways**: every detached house whose garage faces a street gets a drive to the kerb when the photo
    gives none (4 houses; `fill::house_on_lot`).
14. **Audit-ability**: add `source` to `sim::map::Fence` and `sim::map::Tree` (and expose it in `mapgen survey`
    and `MAPGEN_DEBUG_AT`), so measured and generated can be told apart without diffing builds.
