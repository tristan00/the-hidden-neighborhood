# Map audit: 300 m square at Am Kleinforst, Vennhausen, Düsseldorf 40627

Square centred on 51.200668, 6.861177 (bbox 51.199319,6.859024,51.202017,6.86333). This is the map the sandbox
builds for that box: `load_area(bbox, DEFAULT_SEED)`. `--seed 3` seeds only the explore script, so the map is the
same. Map coordinates are metres from the SW corner, y north. Audited 2026-11-24; no code was changed.

The square is not a neighbourhood. It is the SW edge of the **Eller Forst**, a broadleaved city forest, with no homes:
- the forest covers the north two thirds;
- Am Kleinforst, a narrow unlit lane with no sidewalks, runs diagonally from (0,182) to (300,0);
- a 10-space hikers' car park (Wanderparkplatz, OSM and ALKIS) is at (225-259, 57-82);
- south of the lane:
  - an industrial brownfield of scrub and young woodland, fenced off along the lane;
  - a construction site cleared between 2022 and 2025;
  - the Kikweg footbridge (Hundertmeterbrücke) over the rail lines of the Eller yard;
  - allotment garden houses in the SW corner.

"Within 100 m" means what reaches into x and y 50..250. That holds:
- 4.0 ha of land. ALKIS land use (Nutzung) splits it 73 % forest (Wald, Laubholz), 21 % industrial land, 4.5 %
  road and 1.1 % car park;
- 2 buildings: two small ALKIS "Gebäude für Wirtschaft oder Gewerbe", a 7 m² box at (195,55) and a 28 m² flat-roofed
  hut at (210,57);
- 575 LiDAR tree tops ≥ 3 m, 470 of them in the forest;
- 2 fence lines (OSM, along the lane);
- 3 road and path ways.

No home lot reaches the scope. So the lot categories (front, side and back fences, pools, decks, beds, sheds,
driveways) have nothing to score. The audit is about the ground cover, trees, the lane and the street furniture,
which make up almost all of this map.

## The short version

mapgen has no German source except OSM. `mapgen sources 51.200668 6.861177 300` gives:
- OSM: 4 buildings, 3 barriers, 0 trees;
- Overture: 5 footprints (1 not from OSM);
- lots: the **Dutch** Kadaster (PDOK) is asked and has "no parcels in the square";
- imagery: **PDOK Luchtfoto** is asked and returns a blank image;
- elevation: **AHN** is asked and returns 0 % coverage, and no point cloud is read in Germany;
- survey extras: `nl_bag`, `nl_3dbag`, `nl_bgt` and `nl_cbs` are asked too.

Düsseldorf lies inside the Netherlands box (50.75-53.7 N, 3.2-7.25 E) that every PDOK provider uses.

So the map is OSM ways and footprints plus generation:
- the 68 trees, 50 street props, 1 lot and 2 of the 7 fences are generated: 92 % of objects;
- the forest is missing;
- the only household is a phantom.

North Rhine-Westphalia publishes everything needed for free, without a key:
- a 22 pts/m² point cloud (3D-Messdaten, 2022);
- a 10 cm RGBI orthophoto (DOP10, 7 April 2025), as JP2 tiles and as a WMS that answers in EPSG:4326;
- the cadastre (ALKIS vereinfacht WFS): parcels, building function and land use.

## Top findings

1. **The forest is missing: 73 % of the scope is drawn as open ground with 5 trees.**
   - ALKIS land use calls 2.92 ha of the scope Wald (Laubholz). OSM maps it as the Eller Forst multipolygon
     (relation 2731801, `landuse=forest`, `leaf_type=broadleaved`). The cloud has 85 % canopy over 10 m there and
     470 tree tops, median 24 m.
   - The map has no `Wood` area anywhere. Of its 68 trees, 5 stand in the forest. None is north of y = 184.
   - Cause (a), `fetch.rs:38`: the Overpass query ends `out geom tags;`. The `tags` level drops relation members, so
     the relation arrives with tags and bounds only, and `osm.rs:82` finds no outer ways.
     - Checked live on overpass-api.de: `out geom tags` returns the relation with 0 members.
     - `out geom(<bbox>)` returns 15 members with 261 points.
     - This hits every relation the query asks for: forest and wood multipolygons, building relations, water and
       parks.
   - Cause (c): even with the area, `fill.rs:1105-1112` scatters trees in `Park` areas only, so a `Wood` area with no
     LiDAR gets a leaf-litter floor and no trees.
2. **Trees: 12 of 575 placed; heights about half the real ones.**
   - The 27 map trees in scope are all generated:
     - 22 come from `natural=scrub` read as Park (`build.rs:489`, then `fill.rs:1111`, area / 300, capped at 70);
     - the rest are street trees along the lane (`fill.rs:1072-1075`).
   - 12 stand within 3 m of a LiDAR top and 17 stand on canopy.
   - Map heights are 6.5-13.9 m (median 10.1). Real forest tops have a median of 24.3 m (p10 11.4, p90 27.8).
     1 of the 12 matched pairs is within 2 m.
   - Cause (b): NRW 3D-Messdaten (keyless LAZ) gives every top and its height.
3. **Street lamps along unlit ways: 9 of the 10 lamps in scope stand on ways OSM tags `lit=no`.**
   - Lamps on the lane: (183.9,84.6), (207.6,61.4), (240.0,53.7) on way 29014080, and (114.2,123.4), (137.8,100.0)
     on way 434997148.
   - Lamps on the forest footway and cycleway: (51.6,178.3), (101.3,154.1), (148.3,125.6), (203.4,110.4).
   - At three of them the sky is open and the cloud has 1-4 returns above 3.5 m within 1 m: (207.6,61.4),
     (240.0,53.7) and (114.2,123.4). A lamp post at 22 pts/m² gives more than that.
   - The 2025 photo shows no post or post shadow along the open stretch x 195-250.
   - The only lamp on a `lit=yes` way is (72.5,147.4) on way 152452357. It stands under canopy: unverified.
   - Cause (a): `fill.rs:1061-1068` places lamps on every non-service road and `fill.rs:1082-1085` on every path
     2 m or wider. Neither reads `lit`.
   - Cause (b): the cloud would let `street_furniture.rs:295` (`drop_unseen_tall_props`) drop them.
4. **The lane gets 1.8 m sidewalks on both sides; it has none.**
   - The photo shows 5.2-6.8 m of asphalt (the map's 6.5 m is right) with gravel or grass verges and no footway.
   - OSM tags the west segment `sidewalk=no`.
   - Cause (a): `Way::new` gives every way `DEFAULT_WALK_M` (`sim/src/map.rs:179`). `build.rs:911-916` zeroes it
     only for alleys and never reads `sidewalk=*`.
   - The two gravel service tracks also get 1.8 m sidewalks and kerb drains.
   - Cause (b): the photo-based `streets::measure` would decide each side, but there is no photo here.
5. **The map's only household lives in a demolished utility hut on a construction site (outside the 100 m scope).**
   - OSM way 105913885 is a 38 m² `building=yes` at (225,30), traced from ALKIS. ALKIS calls it
     "Gebäude für Wirtschaft oder Gewerbe".
   - In the 2022 cloud it is a flat roof 2.7-2.8 m up. On the 2025 photo the ground there is bare and bulldozed.
   - The map makes it a 7 m House:
     - with a clay gable roof;
     - with a synthetic 468 m² lot and Yard (`lib.rs:342`, `lots::synth_lots`);
     - with 84 m of chain link and 12 m of metal fence (generated);
     - with a bin;
     - so the sim populates it as a household.
   - Cause (a), `build.rs:293-297`: an untagged building of at least 35 m² (the regional minimum, `build.rs:246`) is a
     House.
     - Nothing here is residential: ALKIS land use is industrial, forest, rail and road. OSM has no residential
       landuse within 300 m.
   - Cause (b): ALKIS `GebaeudeBauwerk.funktion`.
6. **Scrub drawn as a park, with benches.**
   - OSM `natural=scrub` (way 105913886, 0.96 ha, (0-152, 42-169)) is a fenced industrial brownfield: 59 % canopy over
     3 m, median 8.9 m.
   - `build.rs:489` makes it Park. `fill.rs:1113` puts 2 benches in scope on it, at (81.3,84.4) and (62.0,75.2), in
     young woodland and on bare ground with no path. Another 4 are outside the scope.
   - Drains are put on the unpaved tracks (`fill.rs:1070`): (159.8,92.3), (151.6,65.1) and (59.5,59.8) on gravel.
7. **The Netherlands boxes take in Düsseldorf.**
   - Four providers make requests that return nothing for this square:
     - parcels: `parcels.rs:311`;
     - imagery: `imagery.rs:63`, 8 blank 56 kB tiles cached;
     - elevation: `elevation.rs:65`;
     - the survey extras: `extra_sources.rs:171-174`.
   - The Swiss and French cases were fixed with `swiss::covers`; the Dutch boxes still run to 7.25 E, which covers the
     Lower Rhine as far as Düsseldorf, Duisburg and Krefeld.
8. **What is right.**
   - The two buildings in scope are present, from OSM and Overture. Their outlines are within 0.1-0.3 m of ALKIS
     (IoU 0.95; 0.52 for the 7 m² box), they are typed as non-homes and drawn with flat roofs.
   - The car park is a Paved area of 370 m² in scope, against ALKIS 427 m².
   - The lane runs within 0.5 m of the photo's centreline.
   - The OSM fence along the lane is where the cloud shows a 2.0 m line.
   - The ditch (Kikweg Graben) is drawn as water where ALKIS has a Graben.

## Method and frames

- **Map**: a scratch dump tool outside the repository (scratchpad `dus/dump`, built into `target/audit` as
  `dump_dus.exe`, the Bern tool with a new name).
  - It wrote every building, fence (with source), prop and tree (with source and whether its height was measured),
    yard object, area, lot and way, for two stages: `observe_sources` and `build_from_sources`. It used
    `DEFAULT_SEED`, with the sources from `gather`.
  - `mapgen sources 51.200668 6.861177 300` and `mapgen survey 51.200668 6.861177` were run from
    `target/audit/release`.
  - `sources` and the dump agree: 5 buildings, 1 lot, 7 fences (365 m OSM, 96 m generated), 68 trees (all
    generated), 0 yard objects, 0 roofs or storeys measured, photo shift (0,0).
  - The client was not run.
- **Ground truth**:
  - **LiDAR**: Geobasis NRW 3D-Messdaten, tile `3dm_32_350_5674_1_nw.laz` (155 MB, keyless:
    `opengeodata.nrw.de/produkte/geobasis/hm/3dm_l_las/3dm_l_las/`).
    - Tile metadata (`3dm_meta.zip`): acquired 2022-02-26 (leaf-off), ETRS89/UTM32, DHHN2016 heights. GPS times run
      to 2022-04-16, so some strips may be later.
    - 3.03 M points in the square plus margin: 22.0 pts/m², 7.4 ground pts/m².
    - Classes: 1 (everything above ground, unclassified), 2 ground, 9 water, 17 bridge, 18 noise, 20, 26 (synthetic
      ground). There is **no building or vegetation class**, so hedges and fences cannot be told apart by class as in
      Switzerland and France.
    - Built from it:
      - a 0.5 m DTM (lowest class 2/26 return, holes filled, median 5×5);
      - a max-return DSM and its height above ground;
      - tree tops: local maxima ≥ 3 m in a 4.5 m window on a Gaussian-smoothed canopy model;
      - a 0.9-2.6 m fence band;
      - poles: narrow columns 3.5-12 m with an empty 1-2.5 m ring, within 8 m of a road.
  - **Sharpest photo**: Geobasis NRW DOP10, tile `dop10rgbi_32_350_5674_1_nw_2025.jp2`, flown **2025-04-07**.
    - 10 cm RGB + near-infrared, rectified on a surface model (bDOM), so roofs and the bridge deck stand where they
      are. Trees were starting to leaf; blackthorn and cherry were in blossom.
    - Decoded with imagecodecs and resampled into the map frame at 0.1 m.
    - The same imagery answers keylessly as WMS `https://www.wms.nrw.de/geobasis/wms_nw_dop` (layers `nw_dop_rgb`,
      `nw_dop_cir`, `nw_dop_nir`; EPSG:4326, JPEG; tested).
  - **Cadastre**: ALKIS vereinfacht WFS `https://www.wfs.nrw.de/geobasis/wfs_nw_alkis_vereinfacht` (keyless, GML 3.2,
    EPSG:25832).
    - `ave:GebaeudeBauwerk`: 8 buildings with `funktion`.
    - `ave:Flurstueck`: 8 parcels.
    - `ave:Nutzung`: 11 land-use pieces (Wald Laubholz, Industrie und Gewerbe, Straßenverkehr, Platz/Parkplatz,
      Bahnverkehr, Graben, Kleingarten).
  - **OSM**: the pipeline's cached extract `overpass3_51.2007_6.8612_300.json`, plus one live query to test the
    relation output (finding 1).
  - Searched and not found: a Düsseldorf street-light register (the city publishes traffic signals and tree fellings,
    not lamps). The city tree register covers street trees, not the forest.
- **Frames**: the map frame is mapgen's equirectangular projection (R = 6371008.8 m) about the centre. UTM32 points
  were converted with pyproj (EPSG:25832 to 4326) and then by the same formula.

### Offsets

| Pair | Offset (x, y) m | How |
|---|---|---|
| OSM / Overture footprints → ALKIS | (0.0, 0.0) (centroids within 0.06-0.3 m, IoU 0.95-0.97) | the 38 m² and 28 m² buildings |
| ALKIS → LiDAR | (0.0, 0.0) | best shift of the outline over single-return roof points, ±2 m at 0.25 m: 0 for the 28 m² and 38 m² buildings, (0.5,-0.25) for the 7 m² box under shrub |
| Photo → LiDAR | (0, 0) ± 0.5 | bridge deck edges from the cloud (4-9 m returns) drawn on the photo fall on the deck edges. Canopy correlation gives (1.0,-1.5) at r = 0.45, unreliable across three years of tree growth and the clearing |
| Parcel line → LiDAR fence band | (0.2, 0.35) | the parcel 90 boundary runs 0.4 m NE of the fence; the band's median is 0.1 m from the OSM fence |
| OSM lane centreline → photo | within 0.5 | asphalt cross-sections on the open stretch |
| Pipeline shifts (LiDAR, photo, lots) | none (no LiDAR, photo or parcels used) | |

## Scorecard (100 m scope)

| Item | Map | Reality (evidence) | Right / total |
|---|---|---|---|
| Buildings | (195,55) Shed 8 m² (OSM); (210,57) Other 28 m² (Overture) | the same two ALKIS buildings; both stand in the 2022 cloud; (210,57) has a mossy flat roof on the 2025 photo; (195,55) is under shrub | **2 / 2** |
| Kind | Shed; Other | ALKIS: both "Gebäude für Wirtschaft oder Gewerbe" (a 1.9 m box and a 3.5 m hut): non-homes | **2 / 2** |
| Storeys / height | Shed 2.5 m; Other 6.0 m | LiDAR: 1.9 m and 3.5 m (single-return flat tops), one storey each | **1 / 2** |
| Roof shape | both flat (`Auto`, not rectangles, not homes) | both flat (LiDAR spread 0.1-0.4 m) | **2 / 2** |
| Roof material | flat-roof colour (the `clay_tile` flag is set on (210,57) but not drawn on a flat roof) | grey with moss on the photo; (195,55) not visible | **1 / 1** |
| Walls | Wood; Concrete | no evidence | null |
| Front / side / back fences | | no home lots in scope | null |
| Boundary fences (not scored in JSON) | OSM fence along the lane (221 m + 21 m) | the cloud shows a 2.0-2.1 m line where it is open (x 150-207 and 215-233), within 0.1 m of the OSM line | 2 / 2 lines placed |
| Fence height | 1.5 m | 2.01 m and 2.11 m (band p50 on open stretches) | **0 / 2** |
| Fence type | Wood boards | a dark, solid-looking shadow on the 21 m stretch; mesh or board cannot be told | null (unverified) |
| Trees | 27 generated (12 on a top, 17 on canopy) | 575 LiDAR tops ≥ 3 m (470 forest, 77 scrub, 28 other); at most 11 may be gone by 2025 | **12 / 590** |
| Pools, decks, beds, sheds, driveways | none | none on any home lot (there are none); the car park access is a parking aisle | null |
| Street furniture | 10 lamps, 2 benches, 10 drains, 1 street sign | 9 lamps on `lit=no` ways (3 under open sky with nothing in the cloud or the photo); benches in scrub and bare ground; 3 drains on gravel tracks | **0 / 14** (1 lamp on the `lit=yes` segment, 7 road drains and the sign unverified) |

Ground cover is not a scorecard row, but it is the largest error here:
- **Forest**: none drawn; 2.92 ha real (73 % of the scope).
- **Car park**: right (370 / 427 m²).
- **Brownfield**: drawn as Park (0.70 ha in scope); it is industrial land (ALKIS), fenced, under scrub and young
  woodland.

## Observed against generated

| | `observe_sources` | `build_from_sources` (final) | Generated in the final map |
|---|---|---|---|
| Buildings | 5 (4 OSM, 1 Overture) | 5 | 0 footprints; heights and roofs of all 5 (2 have `building:levels`) |
| Areas | 5 Park (scrub, allotments), 1 Paved, 17 Water (ditch) | + 1 Yard (phantom lot) | the Yard |
| Lots | 0 | 1 (468 m², `synth_lots`) | 1 |
| Fences | 4 OSM, 365 m | 7, 461 m | 2 (84 m chain link, 12 m metal), both on the phantom lot; **none in scope** |
| Trees | 0 | 68 | 68 (heights all generated) |
| Street props | 0 | 18 lamps, 9 benches, 20 drains, 2 signs, 1 bin | all 50 |
| Yard objects | 0 | 0 | 0 |

The map is 92 % generated by object count (121 of 131: 1 lot, 2 fences, 68 trees, 50 props). In scope, all 27 trees
and all 23 props are generated.

## Errors

| Position | Map | Reality | Evidence | Cause |
|---|---|---|---|---|
| Forest, x 0-300, y ~100-300 (2.92 ha of scope) | open ground, 5 trees | broadleaved forest, 470 tops, median 24 m | ALKIS Nutzung Wald Laubholz; OSM relation 2731801; LiDAR 85 % canopy > 10 m; photo | (a) `fetch.rs:38` `out geom tags;` drops relation members, `osm.rs:82` gets no outers; (c) no generated trees in `Wood` (`fill.rs:1105-1112` serves Park only); (b) NRW 3D-Messdaten tops |
| Trees in scope, e.g. tops at (151.3,214.8) 25.7 m, (97.3,192.3) 26.1 m, (199.3,162.8) 25.6 m | none | 24-28 m crowns | LiDAR tops | as above |
| 15 of 27 map trees, e.g. scrub (60-150, 60-130) | trees placed off any top | young woodland 9 m median, or bare ground | LiDAR, photo | (a) `build.rs:489` scrub → Park, `fill.rs:1111` random scatter; (b) LiDAR |
| Matched trees (12) | 6.5-13.5 m | 8-18 m (11 of 12 more than 2 m off) | LiDAR tops | (c) default heights; (b) LiDAR |
| Lamps (207.6,61.4), (240.0,53.7), (114.2,123.4) | 6 m street lamps | none: 1-4 returns above 3.5 m within 1 m at 22 pts/m², open sky, no post or shadow on the photo | LiDAR, photo, OSM `lit=no` | (a) `fill.rs:1061-1068` ignores `lit`; (b) the cloud and `street_furniture.rs:295` would drop them |
| Lamps (183.9,84.6), (137.8,100.0), (51.6,178.3), (101.3,154.1), (148.3,125.6), (203.4,110.4) | street lamps (4 of them on forest paths) | ways tagged `lit=no`; under canopy, so the cloud cannot confirm | OSM | (a) `fill.rs:1061-1068`, `fill.rs:1082-1085` (any path 2 m or wider) |
| Lamp (72.5,147.4) | street lamp | segment tagged `lit=yes`; under canopy | OSM | unverified |
| Lane Am Kleinforst (0,182)-(300,0) | 6.5 m road with 1.8 m sidewalks on both sides, drains at 28 m | 5.2-6.8 m asphalt, verges, no footway; west segment `sidewalk=no` | photo, OSM | (a) `sim/src/map.rs:179` default walk, `build.rs:911-916` never reads `sidewalk=*` |
| Gravel tracks (133-158, 24-94), (59-133, 23-63) | 4.5 m service roads with sidewalks and drains (159.8,92.3), (151.6,65.1), (59.5,59.8) | ~3-3.5 m unpaved tracks | photo | (a) `build.rs:443-450` (`service` → 4.5 m road), `fill.rs:1070` drains on every road; (c) no sidewalk or gully on an unpaved or untagged-surface service way outside built-up land |
| Benches (81.3,84.4), (62.0,75.2) | benches | young woodland and bare ground, no path, fenced industrial land | photo, ALKIS Industrie und Gewerbe | (a) `build.rs:489` scrub → Park, `fill.rs:1113`; (c) no benches in scrub |
| Brownfield (0-152, 42-169) and (146-269, 0-85) | Park (lawn floor) | industrial land under scrub and woodland (2022), partly cleared (2025) | ALKIS, LiDAR, photo | (a) `build.rs:489`; (c) scrub as rough ground or wood |
| (210,57) height | 6.0 m (Other default) | 3.5 m flat | LiDAR | (c) default height for Other; (b) LiDAR |
| (195,55) height | 2.5 m | 1.9 m | LiDAR | within the default's range; (b) LiDAR |
| OSM lane fence, open stretches | 1.5 m Wood | 2.0-2.1 m, type unverified | LiDAR band | (c) default `barrier=fence` height; (b) LiDAR |
| *Outside scope:* (225,30) | 7 m House, clay gable, 468 m² lot, Yard, bin, 96 m generated fence, a household | 2.8 m flat utility hut in 2022, demolished by April 2025 | ALKIS funktion, LiDAR, photo | (a) `build.rs:293-297` (`yes` ≥ 35 m² → House), `lib.rs:342` `synth_lots`; (b) ALKIS `funktion`, land use |
| *Outside scope:* Hundertmeterbrücke (140,0)-(234,46) | 1.5 m path on the ground | footbridge, deck 6.6 m over the ground (LiDAR), across the rail yard, with 39 steps at its NE end | OSM `bridge=yes`, `layer=1`; LiDAR deck | (a) `build.rs:452` paths ignore `bridge`/`layer` |
| *Outside scope:* allotments SW corner | 2 sheds, no roofs | 2 garden houses + 3 ALKIS Überdachungen (canopies) | ALKIS | (b) ALKIS |
| *Requests:* PDOK parcels, Luchtfoto, AHN, BAG, 3D BAG, BGT, CBS | asked for a German square | the Netherlands ends ~30 km west | `sources` output | (a) `parcels.rs:311`, `imagery.rs:63`, `elevation.rs:65`, `extra_sources.rs:171-174` (box to 7.25 E) |

## Detector recall

No detector ran: there is no photo, point cloud or parcel layer in the build. The footprints are the only observed
objects:
- footprints: 2 / 2 in scope, 5 / 8 in the square (the 3 allotment canopies are missing);
- map trees on canopy: 17 / 27 in scope (0.63);
- map trees per LiDAR top: 0.05;
- real lights: none in scope (the lane is unlit), so lamp recall is null.

## Fixes ranked by accuracy gain

1. **Fetch relation members** (`fetch.rs:38`): `out geom tags;` → `out geom;` (or `out body geom;`), and bump the
   cache prefix. With the members, 2.92 ha of scope becomes `Wood`, and so does every forest, park or building
   mapped as a multipolygon anywhere. Add a default canopy for `Wood` with no cloud: trees about 8 m apart, 15-28 m,
   broadleaved where `leaf_type` says so (here 160 tops/ha). That would take trees from 12 / 590 to roughly half placed
   within 3 m, though still generated.
2. **Read NRW** (all keyless, all tested here):
   - 3D-Messdaten LAZ tiles, UTM32, 22 pts/m², through the IGN/Swiss path with an UTM32 reprojection. It gives the
     575 tops and their heights, the 2.0 m fence, the 3.5 m hut, and the cloud that drops unseen lamps. NRW classes
     only ground, so roofs and hedges need the shape rules, not `veg_classed`.
   - DOP10 WMS (RGB, CIR) as an `imagery.rs` provider.
   - ALKIS WFS: parcels as a `parcels::PROVIDERS` entry; building `funktion` to type outbuildings and keep homes off
     industrial land; `Nutzung` Wald as `Wood`.
   - The same state also publishes LoD2 roofs.
3. **Respect `lit=no`** (`fill.rs:1061-1068`, `1082-1085`): no lamps on ways tagged unlit, and none on paths in woods
   or fields. 9 of 10 lamps in scope go.
4. **Read `sidewalk=*`** (`build.rs:911-916`): `no`/`none` → `walk_m` 0, `left`/`right` → `walk_sides`; no default
   sidewalk on service roads and tracks. Fixes the lane and both tracks; no drains on unpaved ways.
5. **No untagged home without homes around it** (`build.rs:293`): an untagged `building=yes` is a House only on
   residential land (OSM landuse, a parcel class, or other homes within ~100 m). This removes the phantom household
   and its lot, fences and bin. Out of scope here, but it is the map's only household.
6. **Scrub is not a park** (`build.rs:489`): rough ground with shrubs and small trees, no benches.
7. **Keep the Dutch providers in the Netherlands**: a border test like `swiss::covers` for `parcels.rs:311`,
   `imagery.rs:63`, `elevation.rs:65` and `extra_sources.rs:171-174`. This saves 9+ empty requests per Lower Rhine
   square; it does not change accuracy by itself.
8. **Bridges** (`build.rs:452`): a `bridge=yes` path with `layer` ≥ 1 is raised (or at least not walkable at grade
   across the rails). Outside the scope here.
