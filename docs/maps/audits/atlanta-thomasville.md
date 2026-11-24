# Map audit: 300 m square in Thomasville, Atlanta GA 30315

Square centred on 33.708534, -84.354050 (bbox 33.707185,-84.355672,33.709883,-84.352428). This is the map the sandbox
builds for that box: `load_area(bbox, DEFAULT_SEED)` (`sandbox.rs:333`). `--seed 3` seeds only the explore script, so
the map is the same. Map coordinates are metres from the SW corner, y north.

The centre (150,150) is on the curved private drive at the north end of the 1051 Moreland Dr SE townhouses, about
40 m south of Moreland Dr. "Within 100 m" below means x and y in 50..250.

The box contains:
- the south half of the Moreland Dr SE north row: 1038-1136, 1-storey 1950s houses under heavy oak and pine canopy;
- the 1041 Moreland church and its parking lot;
- the two 6-unit townhouse rows at 1051 Moreland;
- the wooded parcel at 1101 Moreland.

Audited 2026-11-23; no code was changed.

## Top findings

1. **Trees: one real crown becomes two map trees, mostly half the real height.**
   - The map has 440 trees in the box. The LiDAR shows 194 crown tops over 5 m: 2.3 map trees per real top.
   - The cause is that the photo crowns and the LiDAR tops are not merged. Only 69 of the 528 NAIP crowns in the
     square matched a LiDAR top. `real::apply_lidar` then added all 468 unmatched tops as extra trees
     (`real.rs:284-316`).
   - The October NAIP crowns sit about 4.8 m NW of the LiDAR crowns (crown lean). That is more than the match radius
     of 0.75 × crown radius, minimum 2.5 m.
   - The unmatched photo crowns keep a height guessed from crown size: median 10-14 m per parcel. The LiDAR says
     20-28 m for the same parcels. Over the box, map tree heights are p50 16 m against 25 m for the LiDAR tops.
2. **Garden sheds are drawn as 7 m houses, each with its own lot and fences.**
   - OSM tags 19 small outbuildings (7-87 m²) `building=house`.
   - `build.rs:255` types them House whatever their size. The 50 m² floor at `build.rs:237` applies only to
     `building=yes`.
   - Each one gets the House default height of 7 m (`build.rs:293`), which draws as 2 storeys with a generated roof.
   - `lots::synth_lots` treats each as a home and draws it a 95-195 m² lot (lots 19, 22, 23, 32). The fill then
     fences those lots in the middle of real back yards, e.g. (149-154,228-231) and (241-255,238-249).
   - In the box: sheds #24, #32, #38 and garage #31.
3. **No lot lines from a parcel service.**
   - `parcels.rs` has no Georgia provider, so all 37 lots are drawn from the street layout. Median IoU with the real
     parcels is 0.4.
   - House #12 (1116 Moreland) has no lot at all: the only lot there is shed #24's 95 m² one.
   - The 1051 townhouse rows are two "House"s of 768 and 747 m². Fulton County has 12 unit parcels for them (A1-A6,
     B7-B12), and NSI 12 two-storey points.
   - Cause (b): the Fulton County `OpenData/Tax_Parcels` MapServer. It is keyless, answered in under a second and
     holds 75 parcels here with land use and unit counts. It lines up with OSM to within 0.5 m.
4. **The LiDAR roof fit misses half the buildings and inflates one.** The cloud is QL2: 3.4 points/m², flown
   2019-04-22.
   - It measured 8 of the 16 real buildings in the box.
   - Houses #9 and #14 have roof returns at 3.2 and 4.7 m that the vendor classed as vegetation (class 4).
     `lidar::roof_of` drops those classes (`lidar.rs:1823`). Both get the generated 7 m and 2 storeys; the real
     houses have 1.
   - House #15 (1136 Moreland) has 11 overhanging-oak returns classed as building at 16-21 m. The ridge is the 98th
     percentile (`lidar.rs:1864`), so it gets a 12 m roof rise: a 16 m-tall bungalow.
5. **Street furniture on private drives and in the church parking lot.**
   - Of 30 poles and lamps in the box, 7 stand within 4 m of a real wooden utility pole: 6 such poles are visible in
     the leaf-off 15 cm photo along Moreland and the north-south street.
   - Another 19 stand where the photo shows open asphalt, lawn or roof and no pole, among them:
     - a pole and a lamp at the church's north wall, (118,78) and (115,77);
     - three poles and a lamp on the townhouse parking pads and walk, (181,136), (184,99), (186,63), (194,124);
     - three stop signs and two lamps in the parking lot.
   - The cause is `street_furniture.rs:221-245` and `fill.rs:978-986`. They line every road under 12 m, including
     the untagged `highway=service` loops of the church lot and the condo drive.
   - The overhead lines themselves are right: this is a 1950s neighbourhood with wooden poles.
6. **A house is missing.** 1120 Moreland, at about (161-170,220-232), is a real house (photo 2022). It is in the
   City of Atlanta building footprints (83 m²), in NSI (2 storeys, wood) and in FEMA USA Structures. OSM and Overture
   lack it. Cause (b): `extra_sources.rs` already fetches NSI and FEMA, but only for the survey.
7. **Paving and woods.**
   - The church's ~3,500 m² asphalt lot with ~60 striped stalls is drawn as grass with two 4.5-6.6 m service roads.
     `detect.rs:668` drops paved pieces over 400 m², and there is no parking area kind.
   - About half the square is closed oak-pine woodland with a shrub layer (LiDAR class 3/4: 58k returns). It is drawn
     as mottled lawn under the trees.
8. **Photo yard objects in the box: 2 of 18 right in kind; 10 wrong, the rest paving or partly right.**
   - 3 of 3 "decks" are a concrete driveway (186.8,222.9), a white car (56.7,167.4) and a lawn strip (154,66).
     `detect.rs:697` makes a deck of any soil or timber piece against a house.
   - 5 of 8 "garden beds" are on lawn, asphalt or gravel. The 2 right ones are evergreen shrub masses at 1038.
   - Only 3 of ~16 driveways are found, all townhouse pads. The house drives are gravel or dirt under canopy in the
     leaf-on October NAIP. The 1116/1120 shared drive (OSM `service=driveway`) is drawn as a 3 m alley with a 1.8 m
     sidewalk (`build.rs:405`).
9. **Fences: about 91 % of the fence length in the box is generated, and none of it is on a real lot line.**
   - All 6 generated runs (7 legs) and all 4 LiDAR runs in the box sit 5 m or more from any parcel line, or on open lawn or in
     woods.
   - Two 1.2 m chain-link runs, 50 m and 48 m, cross the townhouse lawn and drive (y≈149 and x≈156). The photo shows
     open grass there.
   - The fences the cloud does show are missed: 1038's front fence (fence-band returns 0.94 per sample on the line,
     0 beside it), 1084's front line, and the 1120|1128 side line.

## Method and frames

- **Map**: a scratch dump tool outside the repository (scratchpad `dump`, built into `target/audit` as
  `dump_atl.exe`) wrote every building, fence, prop, tree, yard object, lot and way for two stages: `observe_sources`
  and `build_from_sources`. It used `DEFAULT_SEED`, with the sources from `gather` (all cached).
  - "Generated" means in the final map and not in the observed one. Fences are matched by geometry (0.5 m).
  - Trees are observed: 528 photo crowns plus 468 LiDAR tops, put in at `features::add_features_with`.
  - `mapgen sources` and `mapgen survey` were run as cross-checks. The survey notes 528 photo crowns, 7 of 10 roads
    measured, and NSI and FEMA observations.
  - The client was not run. The dump is the map it would load.
- **Ground truth**:
  - **LiDAR**: USGS 3DEP `GA_Statewide_B3_2018`, acquired 2019-04-22 (spring, leaves emerging). 351,780 points over
    the buffered square, 3.4 pts/m², 0.93 ground pts/m². Built from it:
    - a DTM at 1 m;
    - a canopy-height raster at 0.5 m;
    - a 0.9-2.6 m fence-band point set. The line test counts band returns within 0.5 m of each parcel line against
      the same 1.25 m to either side.
    - At this density a board fence shows; chain link mostly does not.
  - **Sharpest photo**: Fulton County `Imagery/Pictometry2022_NAIP` (Pictometry, 2022, leaf-off winter or early
    spring). The flight day is not published; the tile index has no date. It was exported at about 0.15 m. It
    resolves roof form, sheds, utility poles (and their shadows), driveways and some fences.
  - **Pipeline photo**: NAIP 2023-10-08, 0.6 m, leaf-on.
  - **Esri World Imagery**: the metadata says Vantor WV02 2026-02-02, 0.5 m, but the tile shown is leaf-on, so its
    date is unverified.
  - **Other references**:
    - Fulton County tax parcels (75 in the square; LUCode 101 house, 100 vacant, 107 townhouse unit, 620 church);
    - City of Atlanta `OpenDataService1/MapServer/10` building footprints (26, created 2018, no attributes);
    - USACE NSI 2022: 37 points, but `bldgtype` and storeys are mostly modelled, so they are used only as hints.
  - Only coordinates and bounding boxes were sent to any service.
- **Offsets (all small)**:
  - OSM footprints to LiDAR building points: best at (0.0,-0.25) m (LiDAR minus OSM). The pipeline's registration
    found (0,0).
  - Fulton parcels to OSM: (+0.5,-0.25) m. Parcel lines cross the fewest OSM footprints there: 757 px against 902
    at (0,0), and 2,377-2,560 at ±2 m E-W.
  - NAIP to OSM: (0,0). The pipeline's registration agrees, and roof edges line up within 1 m.
    - NAIP NDVI against LiDAR canopy gives (-2.4,+4.2) m. That is crown lean and growth between 2019 and 2023, not
      registration.
  - Pictometry 2022 to NAIP: (+0.6,+0.9) m. Esri to NAIP: (-0.3,0.0) m.
  - Map trees to LiDAR tops, matched pairs: (0.0,+0.4) m.
  - Pitfall: an ArcGIS `export` of a degree box at a square pixel size stretches the image north-south by the box's
    aspect. Here that shows as a 13.5 m "shift" near the edges. Ask for pixels square in degrees and resample, as
    `imagery.rs` does.
- **Caveats**:
  - The LiDAR (April 2019) is older than the photos. House #12 was built after it (ground returns inside the
    footprint). The parking-lot island trees and townhouse lawn trees were small or not planted yet.
  - Wall material cannot be seen from above, and no street-level imagery was available without a key. Walls are
    `unverified`.

## Scorecard (within 100 m)

| Item | Map | Reality (evidence) | Right / total |
|---|---|---|---|
| Buildings present | 19 in the box (16 real, 3 unverified sheds under canopy) | 17 confirmed (photo 2022, LiDAR, city footprints) | **16 / 17** (1120 Moreland missing) |
| Kind | House ×18, Other ×1 | 8 houses, church, 2 rows of 6 townhouses, a flat-roofed hall, 4 sheds or garages | **9 / 16** |
| Storeys | 7 m generated (2 storeys) on 8 buildings | LiDAR medians 3.2-4.8 m: 1 storey, except the townhouses (7.1 m: 2) | **8 / 15** (#7 unverified) |
| Roof shape | hipped 3, gabled 3, skillion 1, flat 1, `Auto` 11 | photo: hipped houses, cross-gabled rows, gabled church, flat hall | **6 / 10** |
| Roof material | no clay tile anywhere (shingle) | asphalt shingle everywhere; church standing-seam metal | **10 / 11** |
| Walls | Brick 16, Concrete 1, Wood 1, Plaster 1 | not visible from above; NSI (modelled) says wood for 1044, 1050, 1120, the townhouses and the hall | unverified |
| Front fences | none | 1038 front fence (photo posts, LiDAR band 0.94 against 0); 7 open fronts | **7 / 8** |
| Side fences | 7 runs, none on a parcel line | 1120 and 1128 line fenced (band 0.43 against 0.12); 6 lines with no evidence | **6 / 14** (1 missed, 7 misplaced runs) |
| Back fences | 4 runs, none on a parcel line | 5 back lines with no evidence | **5 / 9** (4 misplaced runs) |
| Fence height and type | 1.2 m chain link, 1.3 m hedge, 1.8 m boards | not resolvable in this cloud or photo | unverified |
| Trees | 440 in the box (0 generated) | 194 LiDAR tops over 5 m; canopy over 3 m on 67 % of the box | **141 / 194** tops have a map tree within 3 m; 393/440 map trees stand on canopy over 4 m; heights p50 16 m against 25 m |
| Pools | 0 | 0 | 0 / 0 |
| Decks | 3 (photo) | none confirmed; the 3 are a driveway, a car and lawn | **0 / 3** |
| Beds | 8 garden beds (photo), 2 generated flower boxes | 2 shrub beds at 1038 | **2 / 7** (5 false; flower boxes unverified) |
| Sheds | 0 typed Shed or Garage | sheds #24, #32, #38 and garage #31 (photo) | **0 / 4** (all 4 present as 7 m "houses") |
| Driveways | 4 (photo), 1 generated 1.4 m² stub, the 1116 drive as an alley | ~12 townhouse pads, plus drives at 1038, 1116/1120, 1128 and 1132/1136 | **4 / 16** |
| Street furniture (poles and lamps) | 17 poles, 13 lamps | 6 wooden poles visible | **7 / 26** assessable props near a real pole; 5 of 6 real poles have a prop within 4 m |
| Stop signs, hydrants, mailboxes, post box | 7, 5, 5, 1 | too small for the photo | unverified; 3 stop signs and the post box stand in the church lot and drive (implausible) |

## Observed against generated

| Stage | Observed (`observe_sources`) | Generated (`build_from_sources` adds) |
|---|---|---|
| Buildings | 44 (OSM; Overture adds 0; LiDAR roofs add 0) | 26 roofs and heights left to defaults (59 %) |
| Lots | 0 from parcels | 37 synthetic (100 %) |
| Fences | 13 LiDAR runs, 66 m (6 hedge, 5 board, 2 chain link) | 21 runs, 558 m (89 % of 624 m) |
| Trees | 528 photo crowns + 468 LiDAR tops = 996 | 0, but 459 photo crowns keep a guessed height |
| Yard objects | 36 photo + 1 LiDAR porch | 197 foundation shrubs, 38 cars, 5 flower boxes, 4 woodpiles, 1 driveway stub (85 % of non-car objects) |
| Street props | none (no OSM street furniture) | 27 poles, 21 lamps, 9 stop signs, 7 hydrants, 7 mailboxes, 3 name signs, 1 post box, 68 bins, 36 drains, 10 compost bins, 100 hedge sections |

## Findings by subject

### Lots

- The map lots are drawn from street frontage and house positions (`lots::synth_lots`, `lots.rs:51`). Against the
  Fulton parcels in the box (IoU):
  - 1038: 0.62; 1044: 0.55; 1050: 0.39 (map 347 m², parcel 831 m²);
  - 1128: 0.43; 1136: 0.35; 1132: 0.19; 1084: 0.29;
  - 1116: 0.11 (the house has no lot; lot 22 is shed #24's, 95 m²);
  - 1120: 0.01 (no house, so no lot).
- Sheds typed House get their own lots: lot 19 (195 m², shed #21), lot 22 (95 m², #24), lot 23 (190 m², #25) and
  lot 32 (105 m², #37). Every lot-line fence the fill puts on them stands in the middle of a real yard.
- The townhouse lots 17 and 18 (2,516 and 1,335 m²) cover the HOA lawn and drive. The fill fences their lines with
  1.2 m chain link (`fill.rs:464-473`), across open lawn.
- Cause (b): Fulton County `gismaps.fultoncountyga.gov/arcgispub/rest/services/OpenData/Tax_Parcels/MapServer/0`.
  It is keyless and returns GeoJSON in EPSG:4326, with `LUCode`, `ClassCode`, `LivUnits` and `LandAcres`; owner
  fields must not be requested. Two more:
  - the City of Atlanta `dpcd/.../OpenDataService1/MapServer/25` TaxParcel (Fulton and DeKalb inside the city);
  - LUCode 100 (vacant) on 1109 Moreland would also drop the demolished house #10.

### Buildings

| Building (map #) | Where | Map | Reality and evidence | Cause |
|---|---|---|---|---|
| 6 (1038) | (81,220) | House, 1 storey, hipped, LiDAR eave 3.3 m | 1-storey hipped shingle (photo; LiDAR median 4.0 m) | right |
| 7 (1044) | (99,221) | House, generated 7 m, `Auto` | 1 storey (LiDAR class-6 roof 4.3 m; NSI 1); roof hidden by branches in 2022 | (a) only 50 building returns under the canopy, so no fit and the 7 m default (`build.rs:293`) |
| 8 (1050) | (117,219) | House, 1 storey, hipped | 1-storey hipped shingle | right |
| 9 (1084) | (60,244) | House, generated 7 m, `Auto`, Plaster | 1 storey: 141 roof returns at 3.2 m classed medium vegetation | (a) `lidar.rs:1823` drops classes 3-5 inside footprints |
| 12 (1116) | (147,217) | House, generated 7 m, `Auto` | new 1-storey cross-gabled house, built after April 2019 (234 ground returns inside it) | (c) LiDAR predates it; better default for na_east: 1 storey (4.5 m) unless tagged |
| 13 (1128) | (194,221) | House, 1 storey, hipped | 1-storey hipped | right (NSI's "2 storeys" is modelled) |
| 14 (1132) | (210,221) | House, generated 7 m, `Auto` | 1-storey hipped, blue tarp on the roof (photo); 170 roof returns at 4.7 m classed vegetation | (a) `lidar.rs:1823` |
| 15 (1136) | (226,223) | House, eave 4.1 m + rise 12.0 m, gabled | 1-storey hipped, about 5.5 m tall | (a) 11 oak returns classed building at 16-21 m; ridge = p98 (`lidar.rs:1864`); no pitch cap |
| 19, 20 (1051) | (174,125), (176,70) | one House each, 768 and 747 m², 2 storeys; #19 skillion, #20 gabled | 2 rows of 6 two-storey townhouses with front gables, shingle (photo; 12 unit parcels; NSI 12 points) | (b) Fulton unit parcels (would feed `real::split_rows`); OSM tags each row `building=house` and `build.rs:255` keeps House at any size |
| 42 | (147,66) | House, 1 storey, flat, 4.2 m | white membrane flat roof with rooftop units and no yard: a hall, not a home | (b) parcel LUCode or NSI `occtype`; OSM untyped (`house`) |
| 43 (1041) | (123,60) | Other, gabled, eave 3.7 m + 3.5 m, Concrete | church, green standing-seam metal roof (photo) | metal roof: (c) the map has no metal roof; the photo colour shows it |
| 24, 32 (1116) | (148,234), (153,242) | House, 7 m | sheds of about 20 m² (photo: dark roofs) | (a) `build.rs:255` (no size floor for `house`) |
| 38 (1128) | (176,233) | House, 7 m | shed of about 32 m² (photo) | as above |
| 31 (1136) | (227,248) | House, 7 m | garage of about 68 m², grey roof (photo) | as above |
| 21, 26, 27 | (177,239), (201,250), (205,243) | House, 7 m | not visible through the branches; no class-6 returns; not in the city footprints | unverified |
| missing | (161-170,220-232), 1120 Moreland | nothing | house: photo 2022, city footprint 83 m², NSI, FEMA | (b) City of Atlanta footprints, NSI, FEMA USA Structures (`extra_sources.rs` fetches the last two for the survey only) |

Beyond the box:
- #10 (273,154), 113 m² on the vacant parcel 1109 Moreland (LUCode 100), is gone: the 2022 photo shows a field.
- 9 more `building=house` sheds of 7-36 m² at the west and north edges are also 7 m "houses".
- The white 3 m structure at (40-56,140-146) on 1033 Moreland is missing. The LiDAR shows 3 m flat returns there,
  but they are not classed building.

### Trees

- Box: 440 map trees, 194 LiDAR tops over 5 m (4.5 m local-maximum window), canopy over 3 m on 67 % of the ground.
  The whole square has 996 map trees against 436 tops (the pipeline's own `lidar::trees` finds 537).
- Duplication: `real.rs:288` matches a LiDAR top to a photo crown only within max(0.75 × crown radius, 2.5 m). The
  October NAIP crowns sit about 4-5 m NW of the trunks (crown lean), so 459 of 528 photo crowns stay unmatched and
  468 LiDAR tops are added next to them. Per parcel, map trees against LiDAR tops:
  - 1101 woods: 181 against 87; church parcel: 136 against 55; townhouses: 68 against 25; 1109: 89 against 36;
  - 1038: 11 against 3; 1132: 24 against 4; 1084: 32 against 10.
- Heights: matched trees are within 1.7 m (mean absolute error) of the LiDAR. The unmatched photo crowns keep heights
  from crown radius: map p10/p50/p90 = 7/16/29 m against LiDAR tops 11/25/30 m. In the woods the canopy is mostly
  20-28 m, so the map draws an understorey of 10 m trees and too few tall ones.
- 47 map trees stand where the LiDAR has nothing over 4 m within 1.5 m. 39 of them are on less than 2.5 m:
  - the parking-lot island trees (86-109, 88-91) and the townhouse lawn trees (150-197, 63-150), e.g. (151.5,127.5)
    drawn 11.9 m. The 2022 photo shows them as young bare trees, so they exist but are 3-6 m, not 7-12 m (planted
    after or around the 2019 flight);
  - (161.7,218.1) 11.1 m on 1120's roof, and (83.1,200.1) and (79.5,197.7) in 1038's front apron: no tree there in
    the photo or the LiDAR.
- Fix: where 3DEP covers, use the LiDAR tops as the list of trees and take only colour and species from the photo.
  Search a lean-sized radius (5 m) toward the sun-facing side before adding a top. Height every tree from the canopy
  raster at its position, not from crown radius.

### Fences

- Fence-band test per parcel line in the box, comparing band returns per sample on the line with those 1.25 m to
  either side:
  - 1038 front (80,199): 0.94 against 0.00, a fence. The photo shows a dark board or rail fence with posts at
    y≈200-201, x 76-89, plus a return along x≈76.
  - 1084 front (57,199): 0.60 against 0.24, probably a fence.
  - 1120|1128 side (171,225): 0.43 against 0.12, probably a fence.
  - 1116|1120 (155,224) at 0.42/0.28, 1116 west (138,223) at 0.29/0.20 and 1128|1132 (201,227) at 0.21/0.12 are
    ambiguous.
  - The other lines are about 0.
  - Chain link, the likely local fence, rarely shows at 3.4 pts/m², so "no evidence" is weak.
- Map in the box: 188 m of fence, 171 m of it generated.
  - Generated runs, none on a parcel line:
    - chain link (134-184,148-150) across the townhouse lawn and drive, and (155-157,27-75) along the walkway (photo:
      open lawn);
    - boards (215-236,215-240) round 1136's house, 5-13 m from its parcel lines;
    - boards (149-154,228-231) on shed #24's lot;
    - chain link and hedge (241-255,238-249) on shed #25's lot.
  - LiDAR runs:
    - chain link (155,120-124) on the townhouse lawn (photo: open grass; probably a young tree);
    - boards (206-207,68-71) in the woods;
    - boards (219,213-216) at the 1132/1136 gravel drive;
    - hedge (232-233,229-235) along 1136's east wall.
    - None is confirmed. `lidar::fences` (`lidar.rs:2377`, `judge` at `lidar.rs:2170`) found none of the three lines
      the band test shows.
- Front fences: the fill never invents them (`lots::front_boundaries` makes garden walls only by region), and the
  LiDAR missed 1038's. Cause (a): 3DEP.
- `fill.rs:499-502` scales the fence probability down where the LiDAR is "silent". In a 3.4 pts/m² cloud, silence is
  not evidence. The scaling should depend on point density.

### Yard objects (photo: NAIP 2023-10-08, leaf-on)

- Pools: none in the square, none in the map. Right.
- Decks (3): (186.8,222.9) on 1128's concrete driveway, (56.7,167.4) a white car on 1033's drive, (154.2,66.0) a lawn
  strip beside the hall. All false. `detect.rs:697`: soil or timber against a house becomes a deck. Fix: need timber
  colour and a 0.3-1 m LiDAR platform, and reject pieces on a driveway or within a car outline.
- Garden beds (8):
  - right: (70.5,228.0) and (74.1,228.6), evergreen shrub masses at 1038;
  - false:
    - (138.0,131.4) 74 m² at the lot entrance on asphalt and lawn edge;
    - (135.8,112.5) asphalt;
    - (152.7,50.6) lawn by the hall;
    - (162.9,56.5) a 49 m² lawn strip;
    - (220.9,236.9) gravel;
  - unverified: (53.5,156.6).
  - Cause (a): `detect.rs:704` takes any soil-coloured piece of 4 m² or more off the house.
- Patios (4): (164.0,61.4) and (164.7,51.8) are the townhouse walkway. (226.0,237.6), 78 m², is the gravel parking
  pad at the head of the 1132/1136 drive. (172.2,99.9) is unverified. The paving is real but the kind is wrong.
- Driveways: the photo found 3 townhouse pads (186,52), (186,59), (186,67) and an apron (181,145). The other ~9 pads
  and every house drive were missed:
  - 1038's front apron;
  - 1128's concrete strip at x 185-188 (drawn as a deck);
  - the 1116/1120 dirt drive (an OSM `service=driveway`, drawn as a 3 m alley with a 1.8 m sidewalk, `build.rs:405`);
  - the 1132/1136 gravel drive.
  - The generated driveway at (154.4,211.5) is a 1.4 m² stub. The leaf-off Pictometry photo shows every one of them.
- Parking lot: `detect.rs:668` skips paved pieces over 400 m², and OSM maps only the aisles (`parking_aisle` is
  dropped, `build.rs:406`). So ~3,500 m² of striped asphalt is grass. Better default: a paved area where the photo
  shows a large paved piece next to service ways.
- Sheds: the photo detector found none. All 4 confirmed outbuildings come from OSM, mis-typed (see Buildings).
- Woodland floor: 1101 Moreland (10,800 m²), the church parcel's south half and the east and west edges are closed
  forest with a dense shrub layer (LiDAR classes 3-4, 1-6 m). They are drawn as lawn. Better default: a woodland
  ground area where LiDAR canopy over 10 m is continuous over 400 m², with shrubs from the class 3-4 returns.

### Street furniture (all generated)

- Real wooden poles in the 2022 photo (pole plus long winter shadow): (124,201), (126,247), (137,211), (136.5,198),
  (143,172), (168,198). Map props within 4 m:
  - lamp (125.7,246.8);
  - lamp (137.4,208.7) and pole (136.7,213.6);
  - pole (136.4,195.4);
  - lamp (143.3,169.3);
  - lamp (169.3,198.1) and pole (172.4,197.6).
  - On a Georgia Power pole the lamp is a cobra head on the utility pole, so a lamp prop there is fair.
- No pole where the photo shows clear ground (19): the church north wall (118,78) and (115,77); the parking lot
  (100,142), (107,144); the drive (131,156), (132,146), (134,156), (169,160), (175,158); the townhouse pads and
  walk (181,136), (184,99), (186,63), (194,124); Moreland (58.8,196), (93.8,195.7), (96.8,194.9), (210,202);
  (126.8,183.6); (158,207). Four more are in shadow or woods: unverified.
- Stop signs (7 in the box): (122.6,142.9), (133.3,140.8) and (124.7,153.7) are at parking-lot aisle junctions;
  (134.4,183.0), (123.3,188.0) and (139.0,195.6) are round the Moreland junction. The post box (133.1,168.1) is on
  the church drive. Unverified (too small for the photo), but the parking-lot ones are implausible.
- Cause (c) by rule:
  - `street_furniture.rs:116-152`: stop signs at every junction, including service ways;
  - `street_furniture.rs:221-245`: poles on every way of 12 m or less, including untagged `highway=service`;
  - `fill.rs:978-986`: lamps along every road.
  - Better: no poles, lamps or stop signs on `highway=service` ways. They can be told apart if the import keeps the
    tag.
- Cause (b): the overhead lines are visible in the leaf-off Pictometry photo as pole shadows. A pole detector there
  would place them.

### Streets (not scored)

- North-south street north of Moreland (x≈131): map 9.6 m. The photo shows about 5-6 m of pale paving (the profile
  at y 230).
- The 1116/1120 drive is an alley with a sidewalk.
- The townhouse drive is 10.2 m including the pads.
- Moreland's width (map 6.0 m, measured) was not checked; shadows defeat the profiles.

## Lot by lot (Fulton parcels within the box)

Trees are given as map / LiDAR tops over 5 m (map trees standing on less than 2.5 m).

| Parcel (use) | Centre | m² (map lot m², IoU) | Buildings: map → real | Roof / storeys | Fences | Trees | Yard objects (* generated) |
|---|---|---|---|---|---|---|---|
| 1038 Moreland (house) | 80,223 | 967 (869, 0.62) | #6 House → house ✓ | hipped ✓ / 1 ✓ | front fence (photo plus band 0.94) missing; sides no evidence, none in map | 11 / 3 (1) | 2 shrub beds ✓; LiDAR porch ✓ (stoop); concrete front apron missing |
| 1044 (house) | 99,223 | 925 (987, 0.55) | #7 House → house (canopy) | `Auto`, 7 m ✗ / 2 ✗ (real 1) | none, no evidence | 12 / 10 | nothing |
| 1050 (house) | 117,223 | 831 (347, 0.39) | #8 House → house ✓; white shed (114,238) missing | hipped ✓ / 1 ✓ | none, no evidence | 8 / 2 | nothing; drive unverified |
| 1084 (house, deep lot) | 58,250 | 2,649 (773, 0.29) | #9 House → house ✓ | `Auto`, 7 m ✗ / 2 ✗ | front line (57,199) band 0.60 against 0.24: missing | 32 / 10 | nothing |
| 1116 (house) | 147,224 | 847 (95, 0.11) | #12 House → new house ✓; #24, #32 House → sheds ✗ | `Auto` ✗ / 2 ✗; sheds 7 m ✗ | gen boards (149-154,228-231) off-line ✗ | 7 / 4 | drive drawn as alley; flower box* (140,219.1); stub drive* |
| 1120 (house) | 163,225 | 777 (none) | none → house ✗ | n/a | 1120 and 1128 line fenced (band 0.43): missing | 10 / 3 (1 on the roof) | shares the 1116 drive |
| 1128 (house) | 186,226 | 1,449 (834, 0.43) | #13 House → house ✓; #38 House → shed ✗; #21, #26 unverified | hipped ✓ / 1 ✓ | as above | 17 / 8 (1) | "deck" on the concrete drive ✗; drive missing |
| 1132 (house) | 216,259 | 2,276 (463, 0.19) | #14 House → house ✓; #27 unverified | `Auto` ✗ / 2 ✗ | LiDAR boards (219,213-216) unverified | 24 / 4 (1) | gravel pad as "patio" (kind ✗); "garden bed" on gravel ✗ |
| 1136 (house) | 234,230 | 1,390 (548, 0.35) | #15 House → house ✓; #31 House → garage ✗ | gabled + 12 m rise ✗ / 1 ✓; garage 7 m ✗ | gen boards 42 m round the house ✗; LiDAR hedge on the east wall unverified | 15 / 7 | gravel drive missing |
| 1041 (church) | 95,107 | 15,203 (none) | #43 Other → church ✓ | gabled ✓, metal ✗ / 1 ✓ | none | 136 / 55 (11) | parking lot drawn as grass; 2 false beds; 2 poles, 2 lamps, 3 stop signs in the lot |
| 1051 (townhouses, 12 unit parcels) | 150,72 | 12,505 (lots 17 and 18) | #19, #20 two Houses → 2×6 townhouses ✗; #42 House → hall ✗ | #19 skillion ✗, #20 gabled ✓ / 2 ✓; hall flat ✓ | gen chain link 50 m and 48 m on open lawn ✗; LiDAR chain link (155,120-124) ✗ | 68 / 25 (19 young lawn trees too tall) | 3 of ~12 pads ✓; walkways as patios; deck ✗; 2 beds ✗; 4 poles and 1 lamp on pads ✗; generated cars along both kerbs of the drive |
| 1101 (vacant, woods) | 221,96 | 10,783 (none) | none ✓ | n/a | LiDAR boards (206,68-71) in the woods ✗ | 181 / 87 | forest floor drawn as lawn |

## Beyond 100 m (coarser)

- **West column** (1007-1033 Moreland, 1007-1014 Welch, x < 50):
  - 1-storey houses #0-#3 and #5 have LiDAR roofs and look right.
  - #40 and #41 are under canopy and get the generated 7 m.
  - The white flat structure (40-56,140-146) is missing.
  - 1033's photo "patios" (42.8,145.2) and (46.3,156.6), 131 and 142 m², are that structure's roof and a gravel yard.
- **North edge** (y > 250): small OSM `house` sheds #22, #28, #29, #33-#37 and #39 are all 7 m houses with their own
  lots. #39 (36,241), 87 m², is a shed or garage (photo).
- **East** (x > 250): #10 is demolished (1109 is vacant). #16 and #11 are right as houses; #16 is generated 7 m.
- **South** (y < 50): woods and the church's rear. The generated chain link (155-157,27-75) continues into the woods.

## Sources: used, available, not used

| Source | Status here | Would fix |
|---|---|---|
| OSM | used; 44 footprints, no fences, trees or parking areas; sheds tagged `house` | footprints (good) |
| Overture buildings | used; added 0 | nothing here |
| NAIP 2023-10-08, 0.6 m, NIR | used (leaf-on October) | already used |
| USGS 3DEP GA_Statewide_B3_2018 (QL2, 3.4 pts/m²) | used, under-exploited | tree tops and heights, roofs classed vegetation, sheds' heights (2.5-3.9 m), the 1038 front fence |
| Fulton County Tax_Parcels (`gismaps.fultoncountyga.gov/arcgispub/rest/services/OpenData/Tax_Parcels/MapServer/0`) | not in `parcels.rs`; answered keyless | all lot lines; 12 townhouse units; vacant parcels (demolished #10); land use (church, hall) |
| City of Atlanta TaxParcel and Building Footprints (`gis.atlantaga.gov/dpcd/rest/services/OpenDataService1/MapServer/25` and `/10`) | not used; answered | 1120 Moreland's footprint; parcels inside the city |
| Fulton County Pictometry 2022 ortho (`Imagery/Pictometry2022_NAIP`, ~0.15 m leaf-off; 2023 and 2024 as download tiles only) | ground truth only | roof forms, sheds, driveways under deciduous canopy, utility poles, parking stripes |
| USACE NSI 2022, FEMA USA Structures | fetched by `extra_sources.rs` for the survey only | the missing house; building type hints (residential or not, storeys) |
| Fulton County assessor (iasWorld public access) | per-parcel web pages; not queried | year built, storeys, exterior wall per house: the only source for walls here |
| Esri World Imagery | ground truth only; date unverified | n/a |

## Fixes, ranked by accuracy gain

1. **Trees from the cloud where 3DEP covers.**
   - Use `lidar::trees` tops as the tree list, heighted from the canopy raster. Attach a photo crown within a
     lean-sized radius (5 m) for colour and species only.
   - Drop photo crowns with nothing over 2.5 m under them where the cloud is denser than 1 pt/m² (or keep them as
     young trees at 3-5 m when the photo is newer than the cloud).
   - Gain: 440 → ~200 trees in the box (996 → ~540 in the square); about 250 heights corrected from ~10 m to 20-28 m;
     3 false trees removed.
   - Code: `real.rs:284-316`. Source: 3DEP.
2. **Fulton County (and City of Atlanta) parcels in `parcels.rs`.**
   - Gain:
     - 12 parcels in the box get real lines, against a median IoU of 0.4 now;
     - 12 townhouse units via `real::split_rows` instead of 2 "houses";
     - 1116 gets its lot;
     - no shed lots (with fix 3);
     - generated fences on real lines, so the 6 misplaced generated runs in the box go;
     - LUCode drops demolished #10 and types the hall and church.
   - Source: Fulton `OpenData/Tax_Parcels` (keyless MapServer, geometry plus `LUCode`, `LivUnits` only).
3. **Size floor for `building=house`.** Apply the 50 m² North American floor that `building=yes` already has
   (`build.rs:236-278`) to `house`. Below it becomes Garage (18-50 m²) or Shed. Exclude outbuildings from
   `lots::homes`.
   - Gain: 4 sheds or garages in the box and 19 small "houses" in the square. Kind, storeys and height become right
     (2.5-3 m, not 7 m). No 95-195 m² lots and no fences round sheds.
4. **LiDAR roof fallback and outlier guard.**
   - In `lidar::roof_of`, when fewer than 20 class-6 returns are inside the footprint, accept class 3-5 single
     returns 2-8 m up that fit planes (`lidar.rs:1823`).
   - Take the ridge from the fitted planes and cap the rise by a 45° pitch over half the footprint width, instead of
     the 98th percentile (`lidar.rs:1864`).
   - Where no fit is possible, use the footprint's median LiDAR height for the building height instead of 7 m
     (`build.rs:293`).
   - Gain: storeys on #9 and #14 (2 of the 7 storey errors; #12 was built after the flight and the other 4 are
     sheds, fixed by 3), #15's roof, and #7's height.
5. **No street furniture on service ways and private drives.**
   - Keep `highway=service` on imported roads. Skip poles, lamps and stop signs on them, and post boxes off public
     streets.
   - Gain: up to 19 false tall props and 3 stop signs in the box.
   - Code: `street_furniture.rs:116-152` and `221-245`, `fill.rs:978-986`, `build.rs:403-408`.
6. **Photo yard objects.**
   - Decks need timber colour plus a 0.3-1 m LiDAR platform, and none on driveways or cars (`detect.rs:697`).
   - Garden beds must not sit on lawn-coloured NIR or asphalt (`detect.rs:704`).
   - Big paved pieces next to service ways become a parking area, not nothing (`detect.rs:668`).
   - Gain: 3 false decks, 5 false beds, ~3,500 m² of parking lot.
7. **Driveways.**
   - OSM `service=driveway` becomes a driveway surface, not an alley with a sidewalk (`build.rs:405`).
   - A detached house with no photo driveway gets one along its open side to the street.
   - Townhouse rows facing a drive get a pad per unit.
   - Gain: about 12 driveways in the box.
8. **Missing footprints from NSI, FEMA or city footprints.** Where a structure point has no footprint and the parcel
   is residential, add the city or FEMA footprint (`extra_sources.rs` already fetches NSI and FEMA).
   - Gain: 1120 Moreland, plus the white structure at 1033.
9. **Fence evidence at low point density.**
   - Run the band test per parcel line, with on-line against side counts (used here), and put a measured fence where
     the ratio is over 2.
   - Make `lidar_silent` (`fill.rs:499-502`) depend on point density.
   - Front fences from the LiDAR too.
   - Gain: 1-3 fences in the box. Small here; chain link stays invisible.
10. **Woodland ground.** Continuous LiDAR canopy over 10 m on 400 m² or more with a class 3-4 shrub layer becomes a
    woodland floor (leaf litter and shrubs), not lawn.
    - Gain: about 1.5 ha in the box.
11. **Metal roofs.** Add a metal (standing-seam) roof material, chosen from the photo's roof colour and texture or
    from a non-residential use.
    - Gain: the church.
12. **Audit-ability.** Add `source` to `sim::map::Tree` and `Fence` and a `height_source` to trees. 459 of 996 tree
    heights here are guesses that cannot be told from measured ones.
