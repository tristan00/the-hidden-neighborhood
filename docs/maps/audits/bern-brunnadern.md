# Map audit: 300 m square at 28 Müslinweg, Brunnadern, Bern 3006

Square centred on 46.934395, 7.466445 (bbox 46.933046,7.464469,46.935744,7.468421). This is the map the sandbox
builds for that box: `load_area(bbox, DEFAULT_SEED)`. `--seed 3` seeds only the explore script, so the map is the
same. Map coordinates are metres from the SW corner, y north. Audited 2026-11-24; no code was changed.

The square is a 1920s-1940s villa district in Bern's Kirchenfeld/Brunnadern quarter:
- detached and semi-detached houses on 400-600 m² parcels. Most have hipped clay or concrete tile roofs, 2 storeys
  under the eave or 1 storey under a tall roof, and hedged gardens;
- a few small blocks of 3-6 flats;
- a wide main road with trolleybus wires along the NE side;
- allotment gardens and an orchard in the SE corner;
- a school pavilion and a building site in the W.

"Within 100 m" means what reaches into x and y 50..250. That holds:
- 52 home parcels of the official survey (Amtliche Vermessung, AV), whose centroid is in that range;
- 70 AV buildings (54 homes, 14 garages, 2 school buildings, 1 other);
- the allotments, from (190,50) to (250,130).

## The short version

mapgen has no Swiss source except OSM. `mapgen sources` for this square gives:
- OSM: 131 buildings, 0 barriers, 0 trees, 1 pool;
- Overture: 122 footprints, all from OSM;
- lots: none ("no lot-line service covers this place");
- imagery: none. IGN BD ORTHO is tried and returns a blank image;
- elevation: none. IGN LiDAR HD and the IGN rasters are tried and return 0 % coverage;
- BD TOPO: 0 buildings.

So every lot, fence, tree, yard object, lamp, roof shape (122 of 136) and storey count is generated. The footprints
are excellent, because OSM here is the cadastre import. Almost everything on and around them is a default. Several
defaults are wrong for Bern:
- Bern falls inside the France box of `fill::walled_at`, so generated garden boundaries are 1.9 m stone walls.
- Houses whose outline is not a 4-point rectangle get a flat roof.
- Each roof gets clay tile at random, 7 times in 10.

Switzerland publishes everything needed for free, without a key: a classified LiDAR cloud, a 10 cm orthophoto,
the cadastre (parcels, pools, walls) and the building register.

## Top findings

1. **No parcels, photo or elevation in Switzerland: the lots are drawn from the street layout.**
   - The 67 map lots are all synthetic (`lots::synth_lots`, `lib.rs:320`).
   - Of the 52 AV home parcels in scope, 8 have a map lot with IoU ≥ 0.7 (median IoU 0.56). Two have none: 629 and
     1152, the parcel of the block of flats at (111,233).
   - Generated fences, yards, sheds and trees follow those lot lines, so they sit across real gardens. Example: the
     map's lot lines through the gardens of parcels 1209 and 1210 at (120-150, 190-225).
   - Cause:
     - (b) AV parcels via the keyless geodienste.ch WFS (`av_0`, layer `RESF`). It answered in under a second with all
       120 parcels.
     - (a) `gather.rs:142`: `parcels::providers_for` has no Swiss provider. `gather.rs:215`: the point cloud is
       read only in the US and France.
     - (a) `imagery.rs:63` and `elevation.rs:95`: the IGN providers' boxes cover Bern, so a request is made and
       returns blank or empty. The same holds for `fr_buildings.rs:27` and `ign_lidar.rs:14`.
2. **Roofs: 58 of 68 roof shapes are wrong; 42 pitched homes are drawn with flat roofs.**
   - In the swissSURFACE3D cloud, 38 of the 50 homes in scope have hipped roofs, 10 gabled, 1 skillion and 1 flat.
     12 of the 17 garages are flat.
   - The map has `RoofShape::Auto` on 122 of 136 buildings. `pitched_roof` (`sim/src/map/surface.rs:321-326`) gives
     Auto a gable only for a House, Garage or Shed whose footprint is a 4-point rectangle, and a flat roof otherwise.
   - 43 of the 50 homes have no tagged roof. None of them is drawn pitched: AV outlines carry bays, porches and
     offsets, so they are not rectangles, and the blocks are Apartments. 33 hipped, 9 gabled and 1 skillion home
     render as flat boxes 7 m tall.
   - 8 flat garages, which are rectangles, get gables.
   - 7 homes have a tagged roof, and 3 of those are wrong. #58 and #59 are tagged `mansard` and become Gabled, but
     they are hipped. #3 is tagged `gabled`, but the LiDAR and the 2024 photo show a flat roof.
   - Causes:
     - (a) `surface.rs:321-326`;
     - (a) `build.rs:325-330` maps `mansard` to Gabled;
     - (b) swissSURFACE3D, or swissBUILDINGS3D 3.0 (LoD2 roof shapes, same STAC).
3. **Generated garden boundaries are 1.9 m stone walls; the real ones are hedges.**
   - The lot lines were scored line by line, with the band test described under Method.
   - 35 of 131 real lot lines are fenced along half their length or more. 30 of those 35 are hedges (≥ 70 %
     vegetation returns), 1.6-2.3 m tall (median 1.9 m).
   - The 5 that are not hedges are board or metal fences. None is a masonry wall: the 19 AV `Mauer` objects in the
     square are retaining walls at ground level.
   - The map has 1,992 m of generated fence in scope: 916 m `Stone` (1.9 m walls), 435 m Hedge, 420 m ChainLink,
     221 m Metal. Only 249 m of it lies within 1 m of a real fenced line.
   - Of the 8 lines both fence, 2 have the right type and 3 a height within 0.5 m.
   - Cause (a): `fill.rs:95`. `walled_at`'s France box (lat 42.3-51.1, lon -4.9-7.7, excluding only
     lat > 47.6 with lon > 7.3) contains Bern, so `fill.rs:336` and `fill.rs:467` make lot boundaries rendered
     walls.
   - Cause (c) for the type: Swiss villa gardens are hedged. That is a better default here (`hedged_at`).
   - Cause (b): swissSURFACE3D shows each hedge with its height.
4. **Trees: 18 of 254 real trees placed; all 161 map trees are generated.**
   - The cloud (March 2023, leaf-off, branches still return) has 254 tops of 3 m or more in scope, 172 of them in
     the 52 home parcels.
   - The map has 69 trees in scope. 18 stand within 3 m of a top, and 38 stand on canopy of any kind.
   - Map heights are 7-13 m (median 10.2). Real tops are 3.7-17 m (median 5.7). Of the 19 matched pairs, 2 are
     within 2 m in height.
   - Cause (b): swissSURFACE3D (vegetation class 3), or SWISSIMAGE crowns. The city tree register (Baumkataster
     WFS) refuses scripted clients.
   - Cause (a): `fill.rs:588`, `fill.rs:945` and `fill.rs:1024` generate trees.
5. **Storeys and wall height: every house is 7 m to the eave; 10 homes are 1 storey under a tall roof.**
   - `build.rs:299` gives a House 7.0 m with no tags, and OSM `building:levels=2` also gives 7 m.
   - 45 homes and schools have a clear ring eave (LiDAR, roof edge). 32 of them are right: 2 storeys at a
     5.5-8.4 m eave.
   - 10 homes sit at 2.9-4.5 m: one storey under an 8.5-11 m ridge with attic rooms (#3, #66, #67, #70, #89, #91,
     #92, #93, #97, #100). The map draws them with two full storeys, mostly with a flat top.
   - The block #34 is drawn 10 m and 3 storeys (OSM `building:levels=3`); its eave is 6.5 m.
   - The two school pavilions (#56, #82, eaves 3.1-3.9 m) are drawn 9 m and 3 storeys.
   - The register (GWR `gastw`) counts the attic: 2-3 storeys for both families. It confirms the attic but cannot
     place the eave on its own.
   - Cause (b): swissSURFACE3D eaves via `lidar::roof_of`, which already does this for 3DEP and IGN.
6. **Kinds: six wrong, all of them fixable from the federal building register.**
   - #58, #59, #60 and #102 are GWR class 1122, 3-4 flats. OSM has them `building=residential`, which
     `build.rs:268` turns into House.
   - #3 is GWR 1110, a single house. OSM has it `building=apartments`, so the map has Apartments.
   - #132 at (247,207) is a 55 m² GWR garage (1242), untagged in OSM, which `build.rs:277` turns into House: a
     phantom household.
   - Cause (b): GWR `gklas` and `ganzwhg`. mapgen already fetches it, but only for the survey
     (`extra_sources.rs:684-720`).
7. **Roof material is a coin toss.**
   - The 2024 photo shows terracotta tile on 22 of the scored roofs and grey or dark tile, fibre cement or flat
     roofs on 39.
   - `build.rs:781-785` sets `clay_tile` on 70 % of buildings by a hash of the outline. 27 of 61 are right.
   - Cause (b): the SWISSIMAGE roof colour, via the same `detect::roof_colour` path as NAIP and BD ORTHO.
8. **Yard objects and street furniture are all generated and none is confirmed.**
   - 3 generated sheds stand on lawn, under trees or in allotment beds.
   - The 8 real sheds and shelters are missing:
     - 1 AV `Unterstand`;
     - 3 garden houses in the allotments and gardens;
     - a roofed shelter by the main road;
     - a 10 m² outbuilding from 2020 (AV #138, GWR, not in OSM);
     - a carport;
     - a pergola room.
   - A generated deck stands on lawn, and the one real timber deck (by the pool, (213,229)) is missing.
   - 1 of about 17 driveways is drawn (the OSM `service=driveway`). No driveway is generated, because
     `lots::street_drives` works on real lots only.
   - 24 street lamps are generated at spacing. At 8 of them the 13 pts/m² cloud shows nothing above 2.5 m within
     1 m, and 2 stand on garage roofs. The other 14 are under tree canopy (unverified).
   - Bern publishes no keyless street-light register that was found.
   - The pool is right: OSM has the AV pool (62 m², covered, (216,225)).

## Method and frames

- **Map**: a scratch dump tool outside the repository (scratchpad `bern/dump`, built into `target/audit` as
  `dump_bern.exe`).
  - It wrote every building, fence (with source), prop and tree (with source and whether its height was measured),
    yard object, lot and way, for two stages: `observe_sources` and `build_from_sources`. It used `DEFAULT_SEED`,
    with the sources from `gather`.
  - `mapgen sources 46.934395 7.466445 300` (about 7 min, mostly the places fetches) and `mapgen survey` were run
    from `target/audit`.
    - `sources`: 136 buildings, 67 lots, 166 fences (3,155 m, all generated), 161 trees (all generated), 126 yard
      objects (2 from OSM), 0 roofs or storeys measured, photo shift (0,0).
    - The dump gave the same counts.
    - The survey record carries `ch_gwr` (873 observations), which the map build does not use.
  - The client was not run.
- **Ground truth**:
  - **LiDAR**: swisstopo swissSURFACE3D, tile 2602_1198.
    - LAS 1.2 point format 1, zipped, 137 MB. Keyless STAC: `data.geo.admin.ch/api/stac/v0.9/collections/ch.swisstopo.swisssurface3d`.
    - Flown 2023-03-22 (GPS time 09:40-10:08), leaf-off.
    - 1.06 M points in the square: 12.6 pts/m², 6.9 ground pts/m².
    - Classes: 1 unclassified, 2 ground, 3 vegetation, 6 building.
    - The tile covers map x 32-300 and y 5-300. The W and S slivers are outside the scope.
    - Built from it:
      - a DTM at 0.5 m (lowest ground return, holes filled, median 5×5), checked against swissALTI3D 2025;
      - a building-class DSM;
      - a vegetation-height raster;
      - a 0.9-2.6 m fence band (returns of classes 1 and 3);
      - per-footprint eave (30th percentile of building returns within 1 m of the outline) and ridge (98th
        percentile);
      - roof facets (slope and aspect histogram: flat if 60 % of cells are under 12°, skillion if one aspect
        quadrant holds 75 %, hipped if the third quadrant holds 15 %+, else gabled).
  - **Sharpest photo**: swisstopo SWISSIMAGE 10 cm, tile 2602_1198, 2024 flight (spring: fruit trees in blossom). The
    tile index gives only the year. It is a keyless COG, resampled into the map frame at 0.2 m.
  - **Registers**:
    - AV of the Canton of Bern (geodienste.ch WFS `av_0`, keyless): `RESF` parcels; `LCSF` land cover (146
      buildings with EGID, 2 `Wasserbecken`, gardens, paved); `SOSF` single objects (19 `Mauer`, 2 `Unterstand`,
      3 other building parts).
    - GWR (`api3.geo.admin.ch` identify on `ch.bfs.gebaeude_wohnungs_register`): class, storeys, dwellings and period
      for 88 of the AV buildings. The others are outbuildings without an entrance.
    - OSM: the pipeline's cached extract.
  - Only coordinates and bounding boxes were sent to any service. No owner fields were requested.
  - **Not available**:
    - The Stadt Bern tree register WFS (`map.bern.ch/.../Baumkataster/MapServer/WFSServer`) answers a default
      client with an "Access Denied" policy page. No data was taken from it.
    - Panoramax has no street photos here, and Mapillary needs a key. So façade materials have no evidence.
- **Frames**: LV95 to map metres via pyproj (EPSG:4326 ↔ 2056; agrees with swisstopo's REFRAME service to 1.3 cm) and
  mapgen's `Projection`.
- **Offsets** (measured before scoring; reference: swissSURFACE3D):

| Pair | Offset (E, N) m | How |
|---|---|---|
| OSM footprints → LiDAR building class | (-0.5, +0.25) ± 0.25 | IoU over shifts (0.762 peak) |
| AV buildings → LiDAR building class | (-0.25, 0) ± 0.25 | IoU (0.757 peak); roof overhangs bias it |
| OSM footprints → AV buildings | (0, 0) | IoU 0.916 at zero; OSM is the AV import |
| AV parcel lines → LiDAR fence band | (-0.25, 0) ± 0.25 | band returns within 0.2 m of 0.5 m samples |
| SWISSIMAGE 2024 → AV land cover | (-0.3, +0.3) ± 0.3 | greenness vs AV garden/paved mask; ground-intensity correlation too weak (0.08, leaf-off cloud vs spring photo) |
| SWISSIMAGE 2024 → LiDAR | about (-0.5, +0.3) | the two above combined |
| Pipeline: LiDAR, photo and lot shifts | none | no cloud, photo or parcels |

  Every source agrees within half a metre. Roofs in the photo lean away from the nadir by up to about 1 m (not a
  true orthophoto), so roof colour was read on the footprint shrunk by 1 m.
- **Rules for scoring**:
  - Real items plus false map items make the total.
  - Buildings are right with IoU ≥ 0.7 in one piece.
  - Kind: GWR 1110/1121 → House or Terrace, 1122 → Apartments, 1242 or a small unregistered box → Garage or Shed,
    1263 → School, 1274 → Other.
  - Storeys: full storeys under the eave. Eave ≤ 4.6 m → 1, 5.5-8.4 m → 2. Eaves of 4.6-5.5 m are left out as
    unverified; there are 6.
  - Roof material: terracotta if 25 %+ of the roof pixels are red-orange; grey if ≤ 5 %. Roofs in between (brown,
    weathered or mossy) are unverified; there are 7.
  - Fences: each lot line is scored once (shared lines deduplicated). It is fenced in reality if half its 0.5 m
    samples have 3+ band returns within 0.45 m. It is fenced in the map if half its samples have a map fence within
    1 m.
  - Trees: LiDAR tops ≥ 3 m, local maxima 4.5 m apart.
- **Caveats**:
  - The cloud is 14 months older than the photo. No building or pool changed between them; AV #138 (built 2020) has
    no building-class returns but stands in the photo.
  - The leaf-off cloud undercounts some small deciduous crowns.
  - The fence band also catches parked cars on drives. Front lines are scored on the parcel line, so a hedge 0.5 m
    inside it still counts.
  - Façades cannot be seen from above, and there are no street photos, so walls are not scored. The map draws 43 of
    51 homes rendered, 4 brick and 4 stone. Rendered villas are the norm in Bern, but that is unverified.

## Scorecard (100 m scope)

| Item | Map | Reality (evidence) | Right / total |
|---|---|---|---|
| Buildings | 69 AV outlines present (OSM); #59 split into House + a 19 m² "Other" (#97); #3 outline 36 % too big | 70 AV buildings; #138 (10 m², 2020) missing from OSM | **67 / 70** |
| Kind | 4 blocks of flats as House, 1 house as Apartments, 1 garage as House | GWR class | **63 / 69** |
| Storeys | every house 2 (7 m eave); #34 3; schools 3 | LiDAR eave: 33 homes at 2, 10 at 1 under a tall roof; 2 schools at 1 | **32 / 45** |
| Roof shape | 52 drawn flat (43 untagged homes are not rectangles), 12 gabled (8 of them flat garages), 4 hipped | 41 hipped, 12 gabled, 2 skillion, 13 flat (LiDAR facets) | **10 / 68** |
| Roof material | `clay_tile` on 70 % by hash | photo: 22 terracotta, 39 grey or flat | **27 / 61** |
| Walls | Plaster 43, Brick 4, Stone 4 | no evidence | null |
| Front fences | 6 of 52 fronts fenced (3 stone, 3 metal) | 17 of 52 fenced, 15 of them hedges | **35 / 52** |
| Side fences | 10 of 47 fenced (5 stone walls, 4 chain link, 1 hedge), mostly on synthetic lines elsewhere | 9 of 47 fenced, 8 of them hedges | **32 / 47** |
| Back fences | 7 of 32 fenced (4 chain link, 2 hedge, 1 stone) | 9 of 32 fenced, 7 of them hedges | **22 / 32** |
| Fence height | 1.0-1.9 m | LiDAR p90 1.3-2.3 m | **3 / 8** within 0.5 m |
| Fence type | Stone, ChainLink, Metal, Hedge | 7 of the 8 both-fenced lines are hedges | **2 / 8** |
| Trees | 69 generated (18 on a top) | 254 LiDAR tops ≥ 3 m | **18 / 304**; home lots 14 / 172 |
| Pools | OSM pool at (216,225) | AV `Wasserbecken` 62 m², covered pool in the photo | **1 / 1** |
| Decks | generated deck prop on lawn (213.6,110.1) | timber deck by the pool (213,229), LiDAR p50 0.03 m | **0 / 2** (others unverified) |
| Beds | 1 generated 0.8 m² flower box against #86 | vegetable beds in several gardens and the allotments, not counted | null |
| Sheds | 3 generated sheds: (67.0,68.6) under trees, (89.5,96.2) lawn, (229.7,86.8) allotment beds | 8: AV `Unterstand` (149,66); garden houses (230.6,113.8), (238.4,123.0), (140.9,122.3); shelter (221,169); carport (243,203); pergola room (72,226); AV #138 (195,151) | **0 / 11** |
| Driveways | 1 (OSM service road at (129,243)) | ~17: 14 garages with a paved approach, the garage-row forecourt (158,52), the #7/#8 forecourt, the OSM drive | **1 / 17** (open pads beyond these unverified) |
| Street furniture | 24 lamps, 6 street signs, 1 post box, all generated | no register; at 8 lamps the cloud shows nothing over 2.5 m, 2 stand on garage roofs | **0 / 10** (14 lamps under canopy, signs and post box unverified) |

## Observed against generated

| Stage | Observed (`observe_sources`) | Generated (`build_from_sources` adds) |
|---|---|---|
| Buildings | 128 (OSM 127, Overture 1) | 8 generated sheds (6 %); 122 of 136 roofs `Generated`, 83 % with no tagged roof or levels |
| Lots | 67, all synthetic (no parcel service) | 0 more; 100 % of lot lines are generated |
| Fences | 0 | 166, 3,155 m (100 %; 1,992 m in scope) |
| Trees | 0 | 161 (100 %), none with a measured height |
| Yard objects | 2 (OSM pool, OSM driveway) | 124: 119 shrubs, 3 woodpiles, 2 flower boxes (98 %) |
| Street props | none | 24 + 15 lamps, 7 signs, 1 post box, 171 bins, 80 drains, 329 hedge props, 6 benches, 6 dumpsters, 10 composts |

Overall, 89 % of the map's objects (1,109 of 1,239) are generated.

## Lot by lot (home parcels in scope)

Abbreviations:
- map lot: the synthetic lot with the best IoU, then the IoU;
- buildings: AV id, map kind ✓/✗ against GWR, `st` map ✓/✗ real storeys under the eave, roof map shape ✓/✗ real
  (LiDAR), tile or grey ✓/✗ real (photo; "flat" = a flat roof);
- F/S/B: front, side and back lines, ✓ where map and reality agree (fenced or open), one mark per line, `-` none;
- trees: LiDAR tops / map trees in the parcel (tops with a map tree within 3 m).

| Parcel | Where | Map lot | Buildings | F/S/B | Trees |
|---|---|---|---|---|---|
| 1195 | 97,249 | 2 (0.33) | (home outside scope) | ✓/✓✗/✓ | 4/1 (0) |
| 1158 | 56,243 | 5 (0.57) | #47 House ✓, roof flat ✗ hipped, tile ✗ grey; #54 Garage ✓, roof flat✓, tile ✗ flat | ✓/✓✗/✗ | 0/0 (0) |
| 629 | 186,242 | none | #137 Garage ✓, roof flat ✗ hipped, tile ✗ grey | ✗/✗/✓ | 2/0 (0) |
| 1202 | 153,240 | 16 (0.01) | #58 House ✗ (GWR flats), st 2✓2, roof gabled ✗ hipped, tile✓ | ✗/✓/✓ | 6/0 (0) |
| 990 | 229,240 | 43 (0.05) | #9 Flats ✓, st 2✓2, roof flat ✗ gabled, grey✓; #10 Flats ✓, st 2✓2, roof flat ✗ gabled, tile ✗ grey | ✓/✓/✓ | 3/0 (0) |
| 1152 | 107,234 | none | #34 Flats ✓, st 3✗2, roof flat ✗ gabled, tile ✗ grey | ✗/✓/✗ | 4/0 (0) |
| 1159 | 64,233 | 64 (0.46) | #12 Garage ✓, roof gabled ✗ flat, grey✓; #48 House ✓, st 2✓2, roof flat ✗ hipped | ✓/✗✗/✓ | 4/0 (0) |
| 989 | 196,224 | 37 (0.60) | #7 House ✓, st 2✓2, roof flat ✗ hipped, tile✓; #8 Other ✓, roof flat ✗ skillion, tile ✗ grey | ✓/✓/✓ | 11/3 (1) |
| 1203 | 159,220 | 16 (0.83) | #59 House ✗ (GWR flats), st 2✓2, roof gabled ✗ hipped, tile✓ | ✗/✓✓/✓ | 8/2 (2) |
| 1160 | 77,218 | 63 (0.55) | #13 Garage ✓, roof gabled ✗ flat, tile ✗ flat; #49 House ✓, st 2✓2, roof flat ✗ hipped, tile ✗ grey | ✓/✗✗/✗ | 2/0 (0) |
| 1161 | 84,210 | 6 (0.55) | #50 House ✓, st 2✓2, roof flat ✗ hipped, tile ✗ grey | ✓/✓/✗ | 7/3 (0) |
| 1209 | 117,210 | 15 (0.55) | #6 Garage ✓, roof gabled ✗ flat, tile ✗ flat; #60 House ✗ (GWR flats), st 2✓2, roof flat ✗ hipped, tile ✗ grey | ✗/✓/✓ | 2/2 (0) |
| 1132 | 169,201 | 20 (0.27) | #3 Flats ✗ (GWR house), st 2✗1, roof gabled ✗ flat, tile ✗ flat | ✗/✓✓/✗ | 4/2 (1) |
| 2100 | 105,200 | 14 (0.01) | #78 House ✓, st 2✓2, roof flat ✗ hipped | ✗/✓/✗ | 3/0 (0) |
| 1210 | 141,198 | 21 (0.61) | #61 House ✓, st 2✓2, roof flat ✗ hipped, tile ✗ grey; #62 Garage ✓, roof gabled ✗ flat, grey✓ | ✗/✓✗/✓ | 2/0 (0) |
| 2555 | 236,194 | 36 (0.67) | #116 House ✓, st 2✓2, roof flat ✗ hipped, grey✓ | ✓/✓✗/✓✓ | 4/2 (0) |
| 2205 | 186,188 | 51 (0.76) | #5 Garage ✓, tile ✗ grey; #67 House ✓, st 2✗1, roof flat ✗ gabled, tile ✗ grey | ✓/✓✓/✓ | 3/1 (0) |
| 2101 | 108,185 | 14 (0.46) | #79 House ✓, st 2✓2, roof flat ✗ hipped; #87 Garage ✓, roof gabled ✗ hipped | ✓/✗✓/✓ | 2/0 (0) |
| 1236 | 150,182 | 20 (0.53) | #63 Garage ✓, roof gabled ✗ flat, tile ✗ flat; #64 House ✓, roof flat ✗ gabled, grey ✗ tile | ✓/✗✓/✗ | 2/1 (0) |
| 2206 | 191,180 | 52 (0.60) | #68 House ✓, st 2✓2, roof flat ✗ hipped, tile ✗ grey; #69 Garage ✓, roof flat✓, tile ✗ flat | ✗/✓✓/✓✗ | 1/0 (0) |
| 2150 | 118,170 | 62 (0.60) | #72 House ✓, st 2✓2, roof flat ✗ hipped, tile✓ | ✗/✓✗/✗ | 5/0 (0) |
| 2117 | 169,168 | 19 (0.63) | #1 Garage ✓, roof gabled ✗ flat, grey✓; #65 House ✓, st 2✓2, roof flat ✗ hipped, tile ✗ grey | ✓/✓✓/✓✗ | 3/0 (0) |
| 2292 | 204,165 | 49 (0.65) | #70 House ✓, st 2✗1, roof flat ✗ hipped, grey ✗ tile | ✗/✓✓/✓✓ | 4/1 (1) |
| 2151 | 126,164 | 22 (0.66) | #73 House ✓, st 2✓2, roof flat ✗ hipped, grey ✗ tile | ✓/✗✗/✓ | 0/2 (0) |
| 1163 | 224,159 | 50 (0.59) | #71 House ✓, st 2✓2, roof flat ✗ hipped, tile✓ | ✗/✓/✓ | 3/1 (0) |
| 2121 | 58,158 | 13 (0.79) | #93 House ✓, st 2✗1, roof flat ✗ hipped, grey ✗ tile | ✓/-/✓ | 1/2 (1) |
| 2138 | 179,158 | 18 (0.55) | #0 Garage ✓, roof gabled ✗ flat, grey✓; #2 House ✓, st 2✓2, roof hipped✓, tile ✗ grey | ✗/✓✗/✓✓ | 1/2 (0) |
| 2119 | 99,152 | 59 (0.43) | #83 House ✓, st 2✓2, roof flat ✗ hipped, tile✓ | ✓/✗✓/✗ | 3/1 (0) |
| 2152 | 139,150 | 61 (0.64) | #76 House ✓, st 2✓2, roof flat ✗ hipped, tile✓ | ✓/✗✓/✓ | 1/1 (0) |
| 2612 | 234,147 | 31 (0.47) | #103 House ✓, st 2✓2, roof flat ✗ hipped, grey ✗ tile | ✗/✓/✗ | 6/1 (0) |
| 2120 | 105,144 | 30 (0.43) | #84 House ✓, st 2✓2, roof flat ✗ hipped, grey ✗ tile | ✓/✓✓/✓ | 1/1 (0) |
| 2174 | 144,141 | 23 (0.62) | #77 House ✓, roof flat ✗ hipped, grey ✗ tile | ✓/✓✓/✗ | 2/2 (0) |
| 2137 | 68,131 | 12 (0.67) | #92 House ✓, st 2✗1, roof flat ✗ hipped | ✓/✓✓/- | 4/1 (0) |
| 2129 | 120,131 | 58 (0.59) | #80 House ✓, st 2✓2, roof flat ✗ hipped, tile✓ | ✓/✓✓/✓ | 4/0 (0) |
| 2215 | 191,129 | 17 (0.75) | #66 House ✓, st 2✗1, roof flat ✗ gabled, grey✓; #138 missing | ✗/✓✓/✗ | 3/0 (0) |
| 2153 | 158,125 | 60 (0.75) | #74 House ✓, st 2✓2, roof flat ✗ hipped, tile✓ | ✓/✓✗/✓ | 5/0 (0) |
| 2130 | 128,122 | 29 (0.60) | #81 House ✓, st 2✓2, roof flat ✗ hipped, tile ✗ grey | ✓/✓✓/✗ | 4/1 (0) |
| 2154 | 178,117 | 24 (0.84) | #75 House ✓, st 2✓2, roof flat ✗ hipped, tile✓ | ✓/✗/✗ | 3/2 (1) |
| 2671 | 246,117 | 48 (0.37) | (home outside scope) | ✓/✗✓/✓✓ | 2/1 (0) |
| 2127 | 83,115 | 11 (0.64) | #91 House ✓, st 2✗1, roof flat ✗ hipped, tile ✗ grey | ✓/✓/✓ | 0/4 (0) |
| 2594 | 210,115 | 25 (0.39) | #104 House ✓, st 2✓2, roof flat ✗ skillion, tile ✗ grey | ✓/✓✓/✓ | 5/0 (0) |
| 2190 | 142,107 | 57 (0.56) | #85 House ✓, st 2✓2, roof flat ✗ hipped, tile ✗ grey; #99 Garage ✓, roof flat ✗ gabled, tile ✗ grey | ✗/✓✗/✓ | 1/2 (0) |
| 2128 | 98,98 | 10 (0.66) | #90 House ✓, roof flat ✗ hipped | ✓/✓/✓ | 6/3 (0) |
| 2384 | 57,95 | 55 (0.53) | #95 House ✓, roof flat ✗ gabled, tile ✗ grey | ✓/✓✗/- | 2/1 (0) |
| 2574 | 181,90 | 26 (0.36) | #101 Garage ✓, roof flat✓, tile ✗ flat; #102 House ✗ (GWR flats), st 2✓2, roof flat ✗ gabled, tile✓ | ✓/✓✓/✓✓ | 3/0 (0) |
| 2191 | 146,88 | 28 (0.56) | #86 House ✓, st 2✓2, roof flat ✗ hipped, tile✓ | ✓/✗/✗ | 5/0 (0) |
| 2192 | 114,83 | 56 (0.76) | #88 House ✓, st 2✓2, roof flat ✗ hipped | ✓/✓/✗ | 2/3 (0) |
| 3882 | 70,81 | 7 (0.53) | #96 House ✓, roof flat ✗ gabled, grey✓ | ✓/✗✓/- | 4/0 (0) |
| 3658 | 172,79 | 27 (0.39) | #100 House ✓, st 2✗1, roof gabled✓, grey✓ | ✓/✓✓/✓ | 7/0 (0) |
| 2193 | 127,70 | 9 (0.79) | #89 House ✓, st 2✗1, roof flat ✗ hipped, tile✓ | ✗/-/✗ | 4/2 (1) |
| 2304 | 87,66 | 54 (0.51) | #97 House ✓, st 2✗1, roof hipped✓, grey✓ | ✓/✓✗/- | 3/0 (0) |
| 2305 | 108,55 | 8 (0.44) | #98 House ✓, roof hipped✓, grey✓ | ✓/-/✗ | 1/1 (0) |

Outside the home parcels:
- The school pavilions #56 (62,190) and #82 (83,172): kind ✓; storeys 3 ✗ 1. Roof #56 ✓ hipped (OSM); #82 is
  drawn flat ✗, but it is a gabled blue-roofed pavilion.
- The allotment gardens (190-250, 50-130): OSM has no `landuse` there, so they become two synthetic home lots
  (25 and 48, 982 and 1,319 m²) with yards. A generated shed stands in the beds, and 2 real garden houses are
  missing.

## Errors and causes

| Where | Map | Reality | Evidence | Cause |
|---|---|---|---|---|
| All 52 home parcels | synthetic lots, IoU median 0.56; parcels 629, 1152 have none | AV parcels | AV `RESF` | (b) AV via geodienste.ch WFS; (a) `gather.rs:142` no Swiss parcel provider |
| 43 homes, e.g. #61 (143,200), #74 (163,129), #103 (235,137) | flat roof, 7 m box | 33 hipped, 9 gabled, 1 skillion; eave 6-8 m or 3-4 m | LiDAR facets, photo | (a) `sim/src/map/surface.rs:321-326` (Auto = flat unless a 4-point rectangle); (b) swissSURFACE3D or swissBUILDINGS3D 3.0 |
| 8 garages, e.g. #0, #1 (180,166), #12, #13 (75,230), #62, #63 (141,185) | gabled | flat (green, gravel or membrane) | LiDAR 76-100 % of cells under 12° | (a) same Auto rule (rectangle → gable); (b) swissSURFACE3D |
| #58 (153,233), #59 (165,220) | gabled (OSM `mansard`) | hipped mansard | LiDAR | (a) `build.rs:325-330` maps `mansard` to Gabled |
| #3 (178,210) | Apartments, gabled (OSM) | single house (GWR 1110), flat roof, eave 3.5 m | GWR, LiDAR, photo 2024 | (b) GWR and LiDAR; OSM tags stale |
| #58, #59, #60, #102 | House | blocks of 3-4 flats (GWR 1122) | GWR `gklas`, `ganzwhg` | (a) `build.rs:268` (`residential` ≤ 220 m² → House); (b) GWR, fetched only for the survey (`extra_sources.rs:684-720`) |
| #132 (247,207) | House (a household) | 55 m² garage (GWR 1242), flat 2.2 m | GWR, LiDAR | (a) `build.rs:277` (`yes` 35-300 m² → House); (b) GWR |
| #59 (165,220) | House + 19 m² "Other" #97 at 6 m | one building | AV outline, one LiDAR roof | (a) OSM's two ways kept; not 70 % inside one another, so `drop_duplicate_buildings` keeps both |
| #138 (195,151) | missing | 10 m² outbuilding (GWR, 2020) | AV, GWR, photo | (b) AV `LCSF` buildings or GWR |
| 10 homes, e.g. #67 (189,192), #89 (128,77), #93 (52,147), #100 (172,82) | 2 storeys, 7 m walls | 1 storey under an 8.5-11 m ridge (eave 2.9-4.5 m) | LiDAR ring eave; GWR 2-3 incl. attic | (a) `build.rs:299` (House 7 m) and `building:levels=2` → 7 m (`build.rs:296`); (b) swissSURFACE3D eaves |
| #34 (111,233) | 3 storeys, 10 m | 2 storeys + attic, eave 6.5 m | LiDAR; GWR 3 | (a) OSM `building:levels=3` counts the attic; (b) LiDAR eave |
| Schools #56, #82 | 9 m, 3 storeys | 1-storey pavilions, eave 3.1-3.9 m | LiDAR | (a) `build.rs:304` School 9 m; (b) LiDAR |
| 34 roofs, e.g. #47, #49, #50, #61, #65, #68 (grey, drawn tile) and #64, #70, #73, #77, #84, #93, #103 (terracotta, drawn grey) | `clay_tile` by hash | photo colour | SWISSIMAGE 2024 | (a) `build.rs:781-785` (70 % tile prior); (b) SWISSIMAGE via `detect::roof_colour` |
| Lot boundaries, 916 m in scope, e.g. lines at (120-150, 190-225) | 1.9 m rendered stone walls | hedges 1.6-2.3 m, or open | LiDAR band, 84 % vegetation on fenced lines | (a) `fill.rs:95` (Bern inside the France box), `fill.rs:336`, `fill.rs:467`; (c) hedges are the local boundary |
| Fronts of 1152, 1202, 1209, 2193, 2138, 2215, 629 | none | hedged fronts 20-63 m long, 1.7-2.3 m | LiDAR band, photo | (b) swissSURFACE3D; (c) a hedge front is the local default |
| Fronts of 2292 (204,165) and 2206 (191,180) | metal and stone fronts | open (band 0.00) | LiDAR | (c) generated by the fill |
| 236 of 254 trees | missing; 51 generated trees on no top | 3-17 m trees and shrubs | LiDAR class 3 | (b) swissSURFACE3D; (a) `fill.rs:588`, `fill.rs:945`, `fill.rs:1024` generate |
| Sheds (67.0,68.6), (89.5,96.2), (229.7,86.8) | generated sheds | trees, lawn, allotment beds | photo, no LiDAR returns | (a) `fill.rs:906-911`; (b) swissSURFACE3D silence |
| 8 real sheds and shelters (listed in the scorecard) | missing | sheds, garden houses, carport | LiDAR building returns 2.2-3.8 m; AV `Unterstand`; photo | (b) swissSURFACE3D, AV `SOSF` |
| Deck (213.6,110.1) | generated deck | lawn | photo | (a) `fill.rs:575`/`898` |
| Deck (213,229) | missing | ground-level timber deck by the pool | photo; LiDAR p50 0.03 m | (b) SWISSIMAGE |
| ~16 driveways, e.g. to garages #6 (136,220), #62/#63 (141,185), #99 (143,119), #101 (176,86) | none | paved approaches | photo, AV garages | (a) `lots::street_drives` runs on real lots only; (b) AV parcels + SWISSIMAGE |
| 8 lamps, e.g. (136.8,60.8), (140.7,233.3), (111.0,218.5), (114.0,115.3) | 5-6 m lamps | nothing above 2.5 m within 1 m (cloud 8.5-16 pts/m² there) | swissSURFACE3D | (a) `fill.rs:1042`/`1053` spacing rule; `street_furniture.rs:295` would drop them with a cloud |
| Lamps (231.7,146.7), (184.3,103.7) | lamps | on garage roofs | LiDAR building returns | (a) as above |
| Allotments (190-250, 50-130) | two synthetic home lots (25, 48) with yards and a shed | allotment beds and orchard, no home | photo, AV (no building but garden houses) | (c) OSM has no `landuse` here (the query does ask for `allotments`, `fetch.rs:31`); AV `Gartenanlage` does not tell allotments from gardens; a lot with no building should not be a home lot (`lots::synth_lots`) |

## Detector recall

| Detector | Recall | Notes |
|---|---|---|
| OSM / Overture footprints | 0.99 (69 / 70) | the 70th is a 2020 outbuilding |
| Elevation roofs, storeys, trees, fences, sheds | none ran | no Swiss elevation source in `gather` |
| Photo detectors (pools, drives, decks, beds, sheds, roof colour) | none ran | no Swiss orthophoto in `imagery.rs` |
| Map trees on canopy (precision) | 0.55 (38 / 69) | generated |
| Map trees per LiDAR top | 0.27 (69 / 254) | |
| OSM pools | 1.00 (1 / 1) | |
| Street lamps | not measurable | no register; 8 of 24 contradicted |

## Fixes ranked by accuracy gain

1. **Read swissSURFACE3D in Switzerland.**
   - It is keyless: STAC `ch.swisstopo.swisssurface3d`, 1 km tiles of zipped uncompressed LAS (137 MB here),
     classified, about 13 pts/m², flown 2017-2023. `lidar::decode_las` already reads LAS 1.2. Only a zip reader
     (`miniz_oxide` is a dependency) and a Swiss tile lookup are needed.
   - Roof shape: 10 / 68 → about 60 / 68. Storeys: 32 / 45 → about 43 / 45.
   - Trees: 18 / 304 → most of 254.
   - Hedges, with heights and types: fences 89 / 131 lines and 2 / 8 types → most.
   - Real sheds and silent lawns: sheds 0 / 11 → most.
   - Unseen lamps would be dropped (`street_furniture.rs:295`).
2. **AV parcels (and more) from geodienste.ch.** Add the `av_0` WFS (keyless for Bern, most cantons alike) to
   `parcels::PROVIDERS`.
   - `RESF` gives the lot lines: 8 / 52 lots right → 52 / 52. That puts every fence, yard and drive on the real line,
     and lets `street_drives` and `register_lots` run.
   - `LCSF` `Wasserbecken` gives pools. `SOSF` gives `Unterstand` (shelters) and `Mauer` (retaining walls).
3. **Fix `Auto` roofs on footprints that are not rectangles** (`surface.rs:321`). Pitch them over the oriented
   rectangle as the measured shapes already are, instead of drawing them flat. Use hipped where hipped is the local
   default.
   - Even without LiDAR, 42 flat-drawn pitched homes would get a pitched roof.
   - Roof shape would go 10 / 68 → about 43 / 68 with hipped as the default here (33 hipped homes; unverified as a
     default elsewhere).
4. **Take Switzerland out of France.** Exclude CH (lat 45.8-47.8, lon 5.9-10.5) from `walled_at` (`fill.rs:95`),
   `fr_buildings::covers`, `ign_lidar::covers`, and the IGN boxes in `imagery.rs:63` and `elevation.rs:95`.
   - Generated garden boundaries become boards and hedges instead of 916 m of 1.9 m stone walls.
   - The pointless BD TOPO and IGN requests stop.
   - Add Swiss villa districts to `hedged_at`: 30 of 35 real fenced lines here are hedges.
5. **SWISSIMAGE 10 cm as the Swiss orthophoto.** It is a keyless STAC COG (`ch.swisstopo.swissimage-dop10`, 2024
   here), or the WMS `wms.geo.admin.ch` layer `ch.swisstopo.swissimage`. It is registered to the cadastre within
   0.5 m.
   - Roof material: 27 / 61 → about 55 / 61.
   - Pools, drives, decks, garden beds and sheds through the existing detectors. No near-infrared; greenness works
     in spring.
6. **Use the GWR in the build, not only the survey** (`extra_sources.rs:684`).
   - `gklas` 1122 → Apartments, 1242 → Garage, 1110/1121 → House: kind 63 / 69 → 69 / 69, and no phantom household
     in garage #132.
   - `gastw` minus an attic gives storeys where there is no cloud.
   - It also adds buildings OSM lacks (#138).
7. **Map `mansard` to Hipped, not Gabled** (`build.rs:325-330`), when the outline has no gable ends. 2 roofs here.
8. **No home lots without a home.** `synth_lots` makes the building-less allotment block two residential lots. A
   synthetic lot with no house on it should stay open ground (with AV parcels this follows from the building
   register).
