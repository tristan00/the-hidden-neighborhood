# Map audit: 300 m square at Rue des Vivants, La Benauge, La Bastide, Bordeaux 33100

Square centred on 44.854959, -0.541065 (bbox 44.853610,-0.542968,44.856308,-0.539162). This is the map the sandbox
builds for that box: `load_area(bbox, DEFAULT_SEED)` (`sandbox.rs:333`). `--seed 3` seeds only the explore script, so
the map is the same. Map coordinates are metres from the SW corner, y north. Audited 2026-11-23; no code was changed.

The centre (150,150) is not on a home. It is on a 2.4 ha asphalt platform, about 80 m NW of Rue des Vivants. The
square holds:
- the platform (ground at 4.4 m, 0.75 m above the street; 16 lighting masts in the Bordeaux Métropole light register);
- a 15-25 m wide strip of trees and scrub along the railway (OSM `railway=rail` and `disused`), from (30,20) to (175,250);
- the Brazza building sites to the NW (bare ground, new streets, site huts);
- an abandoned industrial hall to the NE (OSM way 77920058, `abandoned=yes`);
- in the SE, a block of Bordeaux *échoppes*: a row of attached single-storey houses on Rue Préville (y ≈ 45-55),
  a row on Rue des Vivants (y ≈ 80-105), and walled gardens between them.

"Within 100 m" means what reaches into x and y 50..250. That holds:
- 17 home lots (IGN cadastre parcels with a BD TOPO residential building), 16 in the SE block and AE0144 in the SW;
- 2 non-home buildings: #25 (Commercial et services, 430 m²) and the hall;
- the platform, the railway strip, and the vacant Brazza parcels. The map gives these 27 synthetic lots and 6 vacant
  parcels typed residential.

## Top findings

1. **~80 phantom buildings on the tree strip, the railway and bare ground.**
   - The map has 83 buildings in the box that OSM does not have and the LiDAR HD does not classify as building (class 6
     share under 20 %). Most are rectangles on the wooded railway strip (LiDAR: 70-98 % vegetation returns). Some,
     #155-#158, sit on the tracks.
   - Across the square: 159 non-OSM buildings were observed. 16 stand on LiDAR building returns, 22 on mixed ground,
     20 on bare ground and 101 on vegetation. Those 101 are 31 "Terrace", 24 "House", 25 "Garage", 20 "Shed" and
     1 "Other".
   - Over these phantom homes, `lots.rs` drew 27 synthetic garden lots (lots 105-131), with walls, bins and yards. The
     map's "homes" (households) on this strip do not exist.
   - Cause (a), in three steps:
     - `elevation.rs:286`: outside the US, elevation is the IGN MNS and RGE ALTI rasters at 1 m, read as a cloud with
       one single-return surface point per cell.
     - `lidar.rs:1239`: in an unclassified cloud, a roof is any planar cell with `multi < 0.3`. Every raster point is
       single-return, so smooth tree canopy in the resampled 1 m MNS passes as roof.
     - `roof_homes.rs:107`: every uncovered roof block becomes a building. It runs in every region (`lib.rs:247`) and
       splits blocks into 6.5 m homes in Europe.
   - Cause (b): the IGN LiDAR HD classified point cloud (see Method). It has buildings (class 6) and vegetation
     (classes 3-5) apart, at 17 pts/m², keyless.
2. **The photo was shifted 8.5 m, so every photo object is misplaced.**
   - BD ORTHO 2024 is registered to the LiDAR HD within 0.5 m: correlation of ground-return intensity with the photo
     peaks at (0,0). The pipeline's raw crop is identical to an independent WMS fetch (peak at (0,0)).
   - `detect::register` nevertheless shifted it (+6.0, -6.0) m, the corner of its ±6 m search.
   - Effects:
     - Both detected pools land 8.5 m SE of the real ones, in the neighbour's yard or on a roof: (253.7,58.1) for the
       pool at (247.5,64.1), and (267.5,56.8) for the one at (260.9,63.1).
     - The two "driveways" lie over roofs (810 m², 48 % LiDAR building returns) and over the platform corner.
     - The 8 "patios" lie over gardens and trees. Roof colour is read from the wrong place.
   - Cause (a): `detect.rs:288-295` scores the shift against all of `m.buildings`, including the ~100 phantom LiDAR-roof
     buildings on the trees. Moving them off the canopy onto the asphalt wins. No check rejects a shift at the edge
     of the search.
3. **Houses cut into pieces.**
   - In the box, 8 of the 25 real buildings are not drawn as one building:
     - 6 are cut into 2-4 pieces by passages: #7, #8, #12, #25 (+#268), #29 (+#278), #83 (+#275). Some pieces are
       4-8 m² "Terrace" units. Example: 116 m² house #12 (202,68) → 43 + 19 + 11 + 8 m², with a 35 m² gap.
     - #62 is shrunk from 29 to 13 m² (+#279).
     - The hall is drawn twice (below).
   - #21 and #31, just outside the box, are cut the same way.
   - Cause (a): `passages.rs:228` carves a passage through a building to reach an enclosed garden.
     - The échoppe gardens are walled in on every side, as they are in reality.
     - Cut-off pieces of a House become Terrace (`passages.rs:238`).
   - The hall: #50 (2,398 m²) and #106 (2,275 m²) overlap by 2,263 m², so the hall is drawn twice. One is the OSM way
     clipped at y = 300. The other is probably an Overture copy that `overture.rs:524-527` did not catch: it checks
     only centroids, and the OSM outline is L-shaped (unverified).
4. **No street lights; no trees in the gardens.**
   - The map has no `Streetlamp`. 18 lamps were generated and then all dropped as "unseen" (`tall_unseen_dropped: 18`).
     The Bordeaux Métropole register `bor_ptlum` has 18 lights in the box. The LiDAR HD shows 9 of them as 8.3-8.8 m
     masts within 1.2 m.
     - Cause (a): `street_furniture.rs:297` takes the raster cloud as a dense cloud (2 points per 0.5 m cell = 8/m²)
       and expects a 1 m MNS to show a 20 cm pole.
   - Trees: the LiDAR HD has 117 tops over 3 m in the box. The map has 20 trees, 5 within 3 m of a top. None of the
     12 tops in the 17 home lots has a map tree.
     - Cause (a): the canopy became "roofs" (finding 1), and the photo crowns were shifted 8.5 m (finding 2), so
       112 crowns were dropped.
5. **Walls and roofs miss the local building type.**
   - BD TOPO (the national building register) gives stone walls (code 10) and tile roofs (10) for almost every
     échoppe.
   - Walls: across the square the map draws 136 Plaster, 16 Stone and 11 Brick homes. Of the 22 coded buildings in
     scope, 3 are right.
     - Cause (a): `build.rs:572`, France is 85 % render.
     - Cause (b): BD TOPO `materiaux_des_murs`. mapgen fetches it already, but only for the survey
       (`extra_sources.rs:525-545`).
   - Roofs: colour is a draw per building (`paint.rs:176`: terracotta, red tile, charcoal, terracotta, mix); 13 of 22
     come out tile-coloured by chance. The clay-tile flag is ignored outside North America.
6. **Fences: every fence on the home lots is generated; the measured ones are on trees.**
   - The 48 elevation fences (368 m) come from a 1 m surface model. Of the 37 left in the map, 17 m stand on a real
     structure, 72 m on vegetation and 206 m on nothing (LiDAR HD fence band). They cover 0 of the 98 m of real
     fenced lot line on the 17 home lots.
   - The fill's random walls (Stone, `walled_at` France) happen to match the real garden walls on most side lines
     (12 / 16).
   - The 1.9-2.0 m fence or wall along the platform's edge on Rue des Vivants is missing: ~80 m, (165,72) to (240,105).

## Method and frames

- **Map**: a scratch dump tool outside the repository (scratchpad `bdx/dump`, built into `target/audit` as
  `dump_bdx.exe`).
  - It wrote every building, fence, prop, tree, yard object, lot and way for two stages: `observe_sources` and
    `build_from_sources`. It used `DEFAULT_SEED`, with the sources from `gather`.
  - "Generated" means in the final map and not in the observed one. Fences are matched by geometry (0.1 m).
  - `mapgen sources 44.854959 -0.541065 300` and `mapgen survey` were run (7.5 min, mostly the AllThePlaces and
    Overture places fetches).
    - `sources`: 292 buildings, 168 fences, 299 yard objects, 71 trees, aerial shift (6,-6), lot shift (0,0).
    - The dump (4 s on the warm cache) gave the same counts.
  - The survey record carries `fr_bdtopo` (712 observations) and `fr_bdnb` (40); the map build uses neither.
  - The client was not run.
- **Ground truth**:
  - **LiDAR**: IGN LiDAR HD, tile `LHD_FXX_0420_6424` (mission 23LHDFN).
    - Acquired 2023-09-15 (one day), classified IGN_AUTO_V5, edition 2025-07-29.
    - Keyless COPC LAZ, 87 MB. The tile URL is the `url_npl` field of the WFS layer `IGNF_LIDAR-HD_METADONNEE:metadata`
      on `data.geopf.fr/wfs/ows`.
    - Read with mapgen's own `lidar::decode_las` (laz crate): 2.49 M points in the buffered square. In the square:
      17.1 pts/m², 10.9 ground pts/m².
    - Classes: 2 ground, 3-5 vegetation, 6 building, 17 bridge, 64-67 IGN-specific.
    - Built from it:
      - a DTM at 0.5 m (lowest ground return, holes filled, median 5×5);
      - a building-class DSM;
      - a vegetation-height raster;
      - a 0.9-2.6 m fence band (non-building returns);
      - a ground-intensity raster;
      - per-footprint height percentiles of building returns;
      - roof facets from building-return slopes and aspects.
    - Line test: band returns within 0.35 m of a line, at least 4 per 0.5 m and ≥ 1.5 × those 1.25 m to either side,
      outside buildings.
  - **Sharpest photo**: IGN BD ORTHO, département 33, flown 2024-05-10/11, 0.20 m, with IRC.
    - Fetched in Lambert-93 at native resolution and resampled into the map frame.
    - Sharper but not keyless: the Bordeaux Métropole ORTHO2023 (5 cm, September 2023). Its WMS needs a Bordeaux
      Métropole key, so it was not used.
    - Esri World Imagery here is Vantor WV02, 2025-09-17, 0.5 m: coarser.
  - **Pipeline photo**: the same BD ORTHO (`latest`), 0.20 m with near-infrared. **Pipeline elevation**: IGN HIGHRES
    MNS + RGE ALTI rasters, 1 m cells, read as 819,200 points.
  - **Registers**:
    - IGN BD TOPO `batiment` (184 buildings: use, storeys, wall and roof material codes, height);
    - Parcellaire Express parcels and buildings;
    - Bordeaux Métropole open data, keyless: `bor_ptlum` light points (2019 register), `cr_objet_mob_p` street
      furniture (213 bollards, 58 beacons, 6 litter bins in the bbox) and `ec_arbre_p` public trees (12 in the square);
    - OSM (the pipeline's cached extract).
  - Only coordinates and bounding boxes were sent to any service.
- **Offsets** (measured before scoring; reference: LiDAR HD):

| Pair | Offset (E, N) m | How |
|---|---|---|
| OSM footprints → LiDAR building class | (0, 0) ± 0.25 | mask correlation |
| Cadastre buildings → LiDAR | (0, 0) ± 0.25 | mask correlation |
| BD TOPO → LiDAR | (0, 0) ± 0.25 | mask correlation |
| Cadastre buildings → OSM | (0, 0) | OSM here is the cadastre import |
| Parcel lines → LiDAR fence band | (0, 0) ± 0.5 | line-raster correlation over the SE block |
| BD ORTHO 2024 → LiDAR | (0, 0) ± 0.5 | gradient correlation with ground-return intensity |
| Pipeline photo crop → BD ORTHO fetch | (0, 0) | identical |
| Pipeline: LiDAR shift | (0, 0) | right |
| Pipeline: lot shift (`register_lots`) | (0, 0) | right |
| Pipeline: aerial shift | **(+6.0, -6.0)** | wrong by 8.5 m (finding 2) |

- **Caveats**:
  - The LiDAR (Sept 2023) is 8 months older than the photo. Garden trees and pools agree between the two.
  - Façade materials cannot be seen from above. Wall truth is BD TOPO's codes (from the tax files). Many échoppe stone
    fronts are bare, and rear walls are often rendered: per house this is `unverified`.
  - Storeys: BD TOPO gives 2 for some échoppes whose LiDAR eave is ~5 m (an attic room, not an upper floor). Those
    are counted as 1 storey; 3 ambiguous houses are left out.
  - 9 of the 18 register lights show no mast in the 2023 LiDAR. The register is 2019, so they may have been removed;
    only the 9 seen in both count.

## Scorecard (100 m scope)

Real items plus false map items make the total. Roof, kind and storey scores are over the real buildings.

| Item | Map | Reality (evidence) | Right / total |
|---|---|---|---|
| Buildings | 25 real ones present: 6 cut into pieces, #62 shrunk, hall drawn twice; 83 phantoms (trees, tracks, ground) | 25 buildings (BD TOPO + LiDAR class 6) | **17 / 108** |
| Kind | 5 attached échoppes as House; annexes #90 (91 m²) and #40 as House; #25 Apartments | BD TOPO use + attachment | **23 / 31** |
| Storeys | all 1 except #64, #8 (2) and the hall (3) | LiDAR eaves 3-5.7 m, #64 2 storeys; hall 1 level, 8.4-8.8 m | **15 / 16** (#8, #13, #70, #25 unverified) |
| Roof shape | mostly gabled, #13 skillion, #64 hipped, hall flat | LiDAR HD facets; hall is a row of gabled bays | **17 / 19** (#23 unverified) |
| Roof material | random colour (tile-like on 13) | clay tile on all 22 coded (BD TOPO 10/13/01; photo terracotta) | **13 / 22** |
| Walls | Plaster 14, Brick 3, Stone 2, Concrete 3 | BD TOPO: stone (alone or first) 16, brick 4, concrete 1, millstone 1 | **3 / 22** |
| Front fences | none | gate wall on AE0057 and AE0033 (band 0.40-0.50); others open or the façade | **5 / 7** |
| Side fences | generated Stone/Hedge/ChainLink | LiDAR band on lot lines | **12 / 16** |
| Back fences | generated | LiDAR band | **4 / 4** |
| Fence height | generated 1.3-2.4 m | LiDAR tops 1.7-2.7 m | **10 / 13** within 0.5 m |
| Fence type | Stone, Hedge, ChainLink | masonry walls (solid, level top, few vegetation returns) | **3 / 8** (5 planted lines unverified) |
| Trees | 20 in the box (5 on a LiDAR top) | 117 LiDAR tops over 3 m | **5 / 132**; home lots 0 / 12 |
| Pools | 1 photo pool, 8.5 m off | 2 (AE0048 in-ground 247.5,64.1; AE0047 covered round 253.7,70.5) | **0 / 2** |
| Decks | 2 LiDAR "decks" (240.4,59.7), (240.1,82.1) | ground (75 %, p50 0.02 m) and a shrub | **0 / 2** |
| Beds | none in the home lots | not resolvable at 0.2 m | null |
| Sheds and garages | the 10 real ones (all in OSM), plus #227 on a tree, #230 on bare paving | 10 BD TOPO annexes / light constructions | **10 / 12** (#228, #229, #231, #271 unverified) |
| Driveways | 2 photo polygons (over roofs and the platform) | 1 paved forecourt with a car (AE0057, 217,81) | **0 / 3** |
| Street furniture | none (1 street-name sign) | 9 lights seen by register and LiDAR; 50 bollards (no map kind) | **0 / 9** |

## Observed against generated

| Stage | Observed (`observe_sources`) | Generated (`build_from_sources` adds) |
|---|---|---|
| Buildings | 263: 114 OSM, 5 Overture, 91 LiDAR-roof buildings, 45 LiDAR sheds (159 non-OSM: 16 on LiDAR building returns) | 29 pieces from passages and row splits (10 %); 63 of 292 roofs `Generated` |
| Lots | 139: 110 cadastre parcels (all flagged residential), 29 synthetic | 0 |
| Fences | 48 elevation fences, 368 m | 120 more; 1,133 of 1,427 m (79 %); 74 % in the box; 100 % on the 17 home lots |
| Trees | 66 photo crowns | 5 (71); 43 of 71 heights not measured |
| Yard objects | 162: 112 photo, 48 LiDAR decks, 2 OSM pools | 72 shrubs, 5 flower boxes, 4 woodpiles, 48 cars (35 % of non-car) |
| Street props | none | 141 bins, 55 drains, 55 hedge props, 9 composts, 1 name sign; 18 lamps generated and dropped |

## Lot by lot (home lots in scope)

Map lot = cadastre parcel (IoU 1.00 for all 17). Abbreviations:
- bldgs: real buildings / map buildings, with ✓, ✗ or the fault;
- F/S/B: front, side and back lines ✓ or ✗ (`-` no such line);
- trees: LiDAR tops / map trees.

| Parcel (map lot) | Where | Bldgs | Kind | Storeys | Roof shape | Walls (BD TOPO → map) | F/S/B | Trees | Yard objects (map → reality) |
|---|---|---|---|---|---|---|---|---|---|
| AE0037 (61) | 237,80 | house #29 cut (+4 m² #278); garage #62 cut to 13 m² (+#279) | ✓ ✓ | 1 ✓ | gabled ✓ | brick → Plaster ✗; concrete → Concrete ✓ | ✓/✓/✓ | 1/0 | porch on the roof (221.4,86.4) ✗; garage #230 on paving ✗; deck (240.1,82.1) ✗ |
| AE0048 (40) | 246,58 | #56 ✓, #44 ✓ | Terrace ✓ | 1 ✓ (BD 2, eave 5.2) | gabled ✓ | millstone → Plaster ✗ | -/✓/- | 1/0 | pool at (247.5,64.1) missing (drawn in AE0047) |
| AE0031 (72) | 261,105 | #21 cut (+#284) | Terrace (semi) ✓ | 1 ✓ | - | brick → Plaster ✗ | ✓/✓/- | 0/0 | porch (259.0,105.3) on the roof ✗ |
| AE0032 (68) | 260,97 | #31 cut (+3 pieces) | House, attached both sides ✗ | 1 ✓ | - | stone → Plaster ✗ | ✓/✗/- | 0/0 | - |
| AE0034 (64) | 245,89 | #7 cut in 4; annex #40 ✓ | #7 ✓, #40 House ✗ | 1 ✓ | gabled ✓ | stone → Brick ✗ | ✓/✓/- | 3/0 | - |
| AE0047 (39) | 251,57 | #13 ✓ | Terrace ✓ | unverified | skillion ✓ | stone → Plaster ✗ | -/✗/✓ | 0/0 | false pool (253.7,58.1); real covered pool (253.7,70.5) missing |
| AE0049 (41) | 240,58 | #92 ✓, #22 ✓ | ✓ ✓ | 1 ✓ | gabled ✓ | stone → Plaster ✗; brick → Concrete ✗ | -/✓/- | 2/0 | deck (240.4,59.7) is a shrub ✗ |
| AE0051 (45) | 226,60 | #18 ✓, annex #90 | #90 House ✗ | 1 ✓ | gabled ✓ | stone → Plaster ✗; brick → Plaster ✗ | -/✓/- | 1/0 | shed #229 (2.9 m returns) unverified |
| AE0053 (48) | 207,54 | #23 ✓ | House, attached both sides ✗ | 1 ✓ (BD 2, eave 4.9) | unverified | stone → Plaster ✗ | -/✗/✓ | 0/0 | - |
| AE0054 (49) | 202,54 | #88 ✓ | House, attached both sides ✗ | 1 ✓ | gabled ✓ | stone → Brick ✗ | -/✓/- | 0/0 | - |
| AE0055 (50) | 189,58 | #64 ✓, #81 ✓ | ✓ ✓ | 2 ✓, 1 ✓ | hipped ✓, gabled ✓ | stone → Brick ✗, Stone ✓ | -/✓/- | 0/0 | false driveway (176.4,55.6) |
| AE0057 (54) | 214,72 | #8 cut in 3; #85, #67, #0 ✓ | ✓ | unverified | gabled → skillion ✗ | stone → Plaster ✗ | ✗/✓/- | 1/0 | forecourt drive with car missing |
| AE0144 (56) | 97,46 | #96 ✓, #43 ✓, #16 ✓ | ✓ | 1 ✓ | - | stone → Plaster ✗; #16 → Concrete ✗ | ✓/✓/✓ | 2/0 | shed #227 on a tree ✗ |
| AE0033 (69) | 246,99 | #69 ✓ | House (semi) ✓ | 1 ✓ (BD 2, LiDAR max 4.9 m) | gabled ✓ | stone → Plaster ✗ | ✗/-/- | 0/0 | - |
| AE0050 (43) | 234,59 | #70 ✓; #83 cut (+#275) | Terrace ✓ | unverified (p50 7.3 m) | gabled ✓ | stone+brick → Stone ✓ | -/✓/- | 0/0 | - |
| AE0052 (47) | 216,55 | #57 ✓ | House, attached both sides ✗ | 1 ✓ | gabled ✓ | stone+block → Plaster ✗ | -/✗/- | 1/0 | - |
| AE0056 (52) | 203,67 | #12 cut in 4; sheds #228, #271 unverified | House, attached both sides ✗ | 1 ✓ | gabled ✓ | stone → Plaster ✗ | -/✓/- | 0/0 | - |

Non-home buildings in scope:
- #25 (80,43), 430 m², BD TOPO "Commercial et services", 1 level, H 6.9 m. The map has Apartments, 2 storeys, clay,
  with a 14 m² passage piece #268. Kind ✗; storeys unverified (LiDAR p50 6.4 m).
- The hall #50/#106 (249,272), 3,335 m², BD TOPO Industriel, H 8.4 m, LiDAR p95 8.8 m, a row of gabled bays. The map
  has Other, 12.1 m, 3 storeys, flat. Storeys, roof and height ✗. Cause unverified (the raster height there includes
  canopy at the hall's edge).

## Errors and causes

| Where | Map | Reality | Evidence | Cause |
|---|---|---|---|---|
| Railway strip (30,20)-(175,250), most of the 83 phantoms; e.g. #140-#164, #210-#215 | Terrace, House and Garage rectangles, 2-7 m, on 27 synthetic lots | trees and scrub; #155-#158 on the tracks | LiDAR HD 70-98 % vegetation returns, no class 6; photo canopy; OSM `railway=rail` | (a) `elevation.rs:286` + `lidar.rs:1239` + `roof_homes.rs:107`; (b) LiDAR HD classes, or the BD ORTHO IRC NDVI the pipeline already has |
| Platform (100-260, 60-240) | no surface; synthetic lots 104, 105, 118-121 with yards; no lights | 2.4 ha asphalt, 16 light masts | LiDAR ground at 4.4 m; photo; `bor_ptlum` | lots (a) `lots.rs` lots for phantom homes; paving (c) open ledger item (large paved photo piece → paved area) |
| Whole photo | shifted (+6, -6) | registered | intensity correlation (0,0) | (a) `detect.rs:288-295` |
| Pools (247.5,64.1) and (260.9,63.1) | drawn at (253.7,58.1) and (267.5,56.8) | in-ground pools | photo 2024 | (a) the shift |
| Driveways (227,89) 810 m² and (176,56) | photo driveways | roofs and the platform corner | LiDAR 48-61 % building returns | (a) the shift |
| 8 buildings cut (#7, #8, #12, #21, #29, #31, #62, #83) | 2-4 pieces each, House → Terrace pieces of 4-23 m² | one building each | BD TOPO / cadastre / OSM outline, one LiDAR roof | (a) `passages.rs:228`, `:238` |
| 5 attached échoppes (#31, #23, #88, #57, #12) | House | terraced, party walls both sides (8-12 m shared) | BD TOPO outlines touching | (a) kind from OSM `building=house`/`yes` only (`build.rs:237`); attachment not used |
| Annexes #90 (227,70) and #40 (262,86) | House | outbuildings (BD TOPO `Annexe`, 3.4-4.8 m, 1 level) | BD TOPO | (b) BD TOPO `usage_1` |
| #25 (80,43) | Apartments | commercial | BD TOPO | (b) BD TOPO `usage_1` |
| Walls, 19 of 22 | Plaster or Brick | stone, brick, concrete | BD TOPO codes | (a) `build.rs:572`; (b) BD TOPO `materiaux_des_murs` (fetched only for the survey) |
| Roof colour, 9 of 22 | charcoal or mix | clay barrel tile | BD TOPO `materiaux_de_la_toiture` = 10; photo terracotta | (a) `paint.rs:176` ignores `clay_tile` in Europe; `real.rs:227` reads colour from the shifted photo; `clay_tile_country` excludes France |
| Lights: 9 masts, e.g. (145.0,127.1), (192.6,90.7), (221.5,89.5) | none (18 generated, all dropped) | 8.3-8.8 m masts | `bor_ptlum` + LiDAR HD | (a) `street_furniture.rs:297`; (b) `bor_ptlum` as a `city_points` layer |
| Bollards: 50 in the box (213 in the bbox) along the platform and the new streets | none | 1 m posts | `cr_objet_mob_p` (POTE BAR_N) | (c) no prop kind; (b) the Métropole layer |
| Trees: 112 of 117 tops | missing | 3-15 m trees | LiDAR HD; 12 public trees (`ec_arbre_p`), 0 matched | (a) canopy read as roofs; crowns shifted |
| Platform edge wall (165,72)-(240,105) | none | 1.9-2.0 m fence or wall, ~80 m | LiDAR band continuous | (a) the 1 m MNS loses a 0.2 m wall; (b) LiDAR HD |
| Elevation fences: 206 m on nothing, 72 m on vegetation | ChainLink and Metal | nothing, scrub | LiDAR HD band | (a) 1 m raster edges; `real.rs:881` makes any measured top under 1.45 m ChainLink or Metal in `europe_central`, where lots are walled |
| Garden side lines AE0047, AE0052, AE0053 | generated wall | no wall (band support 0.06-0.16) | LiDAR band | (c) generated by the fill; a dense cloud's silence should lower the odds (as in `na_west`) |
| Garden side line AE0032 | generated wall on 23 % | planted wall or fence on 31 %, 2.7 m | LiDAR band, 100 % vegetation returns | (c) generated by the fill; type unverified |
| Fronts AE0033, AE0057 | none | gate wall, band 0.40-0.50, 1.6-2.3 m | LiDAR | (b) LiDAR HD (the 1 m raster misses it) |
| Decks (240.1,82.1) 53 m², (240.4,59.7) | LiDAR decks 0.64-0.85 m | ground and a shrub | LiDAR HD p50 0.02 m; 47 % vegetation | (a) `add_lidar_outbuildings` (`real.rs:631`) on the raster |
| Porches (221.4,86.4), (259.0,105.3) | on house roofs | roof | LiDAR 65-80 % building | (a) porches from the raster cloud |
| Sheds #227 (76,61), #230 (237,83) | sheds | a tree; bare paving | LiDAR 96 % vegetation; 0 returns over 0.5 m | (a) `real.rs:631` |
| Vacant Brazza parcels (lots 84, 88, 93, 94, 100) | residential lots with yards, fences, sheds #166, #167 | building sites and grass | photo; no BD TOPO building | (a) `parcels.rs:317` (`residential: \|_\| true`); (b) BD TOPO buildings per parcel |
| Hall #50/#106 | two overlapping copies (2,263 m² shared), 12.1 m, 3 storeys, flat | one hall, 8.4-8.8 m, 1 level, gabled bays | BD TOPO, LiDAR, OSM way 77920058 | duplicate: probably (a) `overture.rs:524-527` (centroid-only coverage test); height and storeys unverified |

## Detector recall

| Detector | Recall | Notes |
|---|---|---|
| OSM / Overture footprints | 1.00 (29 / 29 in the home lots; 25 / 25 in the box) | OSM here is the cadastre import |
| Elevation roofs (1 m raster) | 1.00 (18 / 18 homes measured) | p95 roof height within 1 m of LiDAR HD on 16 of 18 |
| Elevation storeys | 1.00 (15 / 15) | ambiguous échoppe attics left out |
| Elevation roof shape | 0.94 (16 / 17) | |
| LiDAR-roof buildings (`roof_homes`) precision | 0.10 (16 / 159 non-OSM buildings on LiDAR building returns) | |
| Elevation trees in map | 0.04 (5 / 117) | home lots 0 / 12; public trees 0 / 12 |
| Map trees on canopy (precision) | 0.70 (14 / 20) | |
| Elevation fences | 0.00 (0 of 98 m real fenced lot line) | precision 17 of 295 m |
| Elevation sheds precision | 0.06 (2 of 35 Shed-typed non-OSM buildings) | |
| Photo pools | 0.67 detected (2 / 3); 0 placed | 8.5 m off |
| Photo driveways | 0 / 1 | |
| Photo decks, beds, sheds | none real in scope | null |
| Lights within 5 m of a map lamp | 0 / 9 | |

## Fixes ranked by accuracy gain

1. **Read the IGN LiDAR HD point cloud in France.** It is keyless COPC; the tile index is the WFS layer
   `IGNF_LIDAR-HD_METADONNEE:metadata`, field `url_npl`. Use it instead of the MNS/RGE ALTI rasters (like 3DEP:
   classes, multiple returns, 17 pts/m²).
   - Removes ~80 phantom buildings and their 27 lots in this box. Buildings: 17 / 108 → about 17 / 25.
   - Gives the trees (117 tops against 5), the garden walls and fronts, the platform wall, the poles, and honest sheds
     and decks.
   - Stopgap where only a raster exists:
     - never run `roof_homes` or the roof test on a raster without a vegetation mask (the BD ORTHO IRC NDVI is
       already fetched);
     - skip `drop_unseen_tall_props` on raster clouds;
     - skip LiDAR fences, sheds and decks from a 1 m raster.
2. **Register the photo against source footprints only, and refuse a shift at the search edge.** Use OSM, Overture or
   parcel buildings, never LiDAR-roof ones. A national orthophoto (BD ORTHO, PDOK, DOP) is already registered, so
   cap it at ~1.5 m. Puts back the pools, patios, drives and roof colours: every photo object here is 8.5 m off.
3. **Carve passages through walls, not houses.** Cut a gap in a lot-line wall or fence before splitting a building,
   or leave walled gardens closed (animals climb 2 m walls). Fixes 8 of 25 buildings in the box and removes the
   4-23 m² "Terrace" households.
4. **Use BD TOPO in the build.**
   - It is already fetched in `extra_sources.rs`.
   - Fields: walls (3 / 22 → ~20 / 22), roof material, use (Annexe → garage or shed; commercial), storeys and
     height.
   - The parcel's residential flag can come from whether it holds a residential building. That fixes the Brazza
     sites and the platform lots.
5. **Roof colour in France from the roof code (or the registered photo).** Code 10 → clay tile, rendered terracotta.
   Honour `clay_tile` in `europe_central` instead of the 5-way draw (13 / 22 → ~22 / 22).
6. **Bordeaux Métropole layers as `city_points`.** `bor_ptlum` lights (9 / 9 seen; 18 in the register), the
   `cr_objet_mob_p` bins (6), and `ec_arbre_p` street trees (12 with height and crown). Bollards (213) would need a
   prop kind.
7. **Terrace when attached on both sides.** OSM/BD TOPO outlines sharing ≥ 3 m of wall on two sides → Terrace. Fixes
   5 of 18 homes.
8. **Wall, not chain link, for measured lines where lots are walled** (`real.rs:881`, with `walled_at`). In a dense
   cloud, let silence lower the generated wall odds. 4 of 16 side lines here are fenced in the map with no wall in
   the cloud.
9. **Large paved areas.** A 2.4 ha asphalt platform with light masts is open default ground. Read big
   non-vegetated, unroofed photo pieces as paving (open ledger item "parking lots drawn as grass").
