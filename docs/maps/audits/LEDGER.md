# Audit ledger

One row per finding from the fidelity audits ([`PROMPT.md`](PROMPT.md)): what was fixed and where, and what is still
open. An open item that comes up again at a later place moves up.

## Fixed

| Finding | Seen at | Fix |
|---|---|---|
| Photo crowns doubled next to LiDAR tops; trees on cars, shrubs, lawn; heights guessed from crown size | Livermore, Atlanta | `real::apply_lidar`: LiDAR tops are the tree list where the cloud covers; photo crowns matched within a lean-sized radius (5 m), dropped when part of a crown a top stands for or over low canopy, kept small as young trees when the photo is 3+ years newer. Livermore 916 → 457 trees (~450 real), Atlanta 996 → 788 |
| No parcels in Georgia | Atlanta | Fulton County `OpenData/Tax_Parcels` in `parcels::PROVIDERS` (land use only) |
| Townhouse rows not split on unit parcels that cover part of their depth; stepped rows' long axis read across | Atlanta | `real::split_rows`: small unit lots that tile the row's length cut it; `long_axis` from the minimum-area rectangle |
| Parcel lots 1.75 m off the real fences | Livermore | `real::register_lots`: shift (±3 m) that puts lot lines on fence-height LiDAR returns, if all four quadrants agree. Livermore (-1.75, +0.50) |
| Sheds and garages tagged `building=house` drawn as 7 m homes with lots | Atlanta | `build::classify_building_in`: `house` under 40 m2 (NA) / 25 m2 is a garage or shed |
| Random clay tile | Livermore | Roof colour on the registered photo (`detect::roof_colour`): terracotta, or a warm roof where tile is the local roof. Livermore 43 tile (45 real) |
| Retyped rows keep Concrete or Brick walls | Livermore | `split_rows` and Other → House take the commonest home wall nearby |
| Two-storey homes read one storey (ground-floor skirt, garage wing) | Livermore | `lidar::roof_of`: eave from the main roof when most returns stand a storey above, or 1.5 m in past a skirt; rows use the upper eave of a two-part roof |
| Roof returns classed vegetation: no fit, 7 m default; oak returns push the ridge (12 m rise) | Atlanta | `roof_of` falls back to single returns 2-9 m up; house-like fits kept at low mask cover; ridge = p90 capped at a 35-degree pitch; median-height storeys where no fit |
| Lamps, poles, stop signs on parking aisles and private drives | Atlanta, Livermore | `Way::service`; no street furniture or lamps on service roads |
| Lamps and poles where a dense cloud shows nothing tall | Livermore | `street_furniture::drop_unseen_tall_props` (8+ returns/m2) |
| Photo hot tubs on RVs and cars; decks on drives, lawn, cars | Livermore, Atlanta | Checked against LiDAR height in `apply_lidar` |
| Hedge sections drawn through buildings after the hedge was cut | Livermore | `fill::cut_fences_where` removes the props with the cut |
| Lot-line fences generated at random (hedge, chain link, 1.2 m) where the cloud shows a board fence | Livermore | `fill::lidar_line`: a thin fence-height line is a fence at its measured height, a wide mass a hedge; western US low LiDAR fences are boards |
| Sheds, patio covers and decks the cloud shows, missing | Livermore | `add_lidar_outbuildings`: flat roofs 1.8-4.5 m (4-40 m2) and level platforms 0.3-1.2 m against a home. Livermore 33 sheds, 47 decks |
| OSM `service=driveway` drawn as an alley with a sidewalk; alleys with sidewalks | Atlanta | Driveways become paved strips; alleys have no sidewalk |
| Orchard and vineyard rows read as fences and sheds; OSM farm land never fetched | Fresno | Overpass query gains orchard, vineyard, farmland, woods, scrub (cache `overpass2_`); `AreaKind::Field`; no LiDAR fences (in or along a field), LiDAR or photo sheds, or photo yard objects there. Fresno fences 1,392 → ~670 m |
| Wall with shrubs against it missed; generated fences on the parcel line behind it | Fresno | `lidar::judge`: a long (8 m+), unbroken, level-topped line in a dense cloud is a fence even with plants beside it; the fill skips a lot line with a measured wall parallel within 9 m inside; a dense cloud's silence lowers fence odds (`lidar_silent` ≤ 0.3) |
| Two-storey houses with a one-storey garage wing drawn one storey | Fresno | `roof_of` records the upper eave of a two-part roof; houses use it when the upper part is 45 %+ of the roof |
| Street lights and hydrants placed by spacing rule | Fresno | `city_points.rs`: city point layers (Fresno lights and hydrants) replace the generated ones |
| House split into two terraced homes by a sliver over the next lot | Fresno | `split_rows`: a lot's share under a quarter of the biggest does not cut |
| Grey-brown concrete tile drawn as clay | Fresno | Photo registration up to 6 m (was 3: Fresno's NAIP is 4.6 m off); tile = the redder of two roof-colour groups where they separate |
| Houses with no drive to the street | Livermore, Atlanta, Fresno | `lots::street_drives`: from one end of the front to the kerb where the photo found none |
| ~80 phantom buildings on tree cover from a raster surface model | Bordeaux | `Cloud::raster`; `roof_homes` skips cells the photo shows as plants (`detect::veg_cells`) |
| Photo shifted 8.5 m (edge of the search, dragged by phantoms) | Bordeaux | A best shift on the search edge is rejected (Bordeaux now -0.2, 0.2) |
| Every street lamp dropped as unseen on a raster | Bordeaux | Rasters are no evidence for poles; no LiDAR sheds, decks or fence lines from a raster; raster silence does not lower fence odds |
| Passages leave 4-23 m2 house slivers as "terraces" | Bordeaux | `passages::cut` drops house pieces under 25 m2 |
| Walls 85 % render, roofs random in France; vacant parcels get yards | Bordeaux | `fr_buildings.rs`: BD TOPO walls, roof material, storeys, use; parcels with no residential building are not home lots |
| Clay-tile flag ignored outside North America when drawing roofs | Bordeaux | `paint::roof_for` draws tile wherever the map says tile; Europe and Australia get a tile prior the photo and registers override |
| Low measured lines drawn as chain link in walled regions | Bordeaux | All measured lines are walls there |
| No street lights | Bordeaux | Bordeaux Métropole `bor_ptlum` as a city point layer (Opendatasoft) |
| France's point cloud unused (1 m rasters only): no fences, sheds, decks; trees 5/132 | Bordeaux | `ign_lidar.rs`: IGN LiDAR HD tiles (keyless COPC LAZ, index `IGNF_LIDAR-HD_METADONNEE:metadata`) decoded in batches, reprojected from Lambert-93, thinned like 3DEP. Bordeaux: 1.03 M points, 53 measured lot fences, 32 sheds, 4 decks |
| Cloud nudged 1.4 m onto footprints in a block of attached rows | Bordeaux | `lidar::registration` refuses a shift that covers less of the footprints with roof returns (Bordeaux 0, Livermore 2.5 m and Fresno 2.0 m as the audits measured) |
| Échoppes attached on both sides typed House | Bordeaux | `mark_terraces` counts any sizeable non-outbuilding neighbour (25 → 33 terraces) |
| Hall drawn twice | Bordeaux | `real::drop_duplicate_buildings`: a building 70 %+ inside a bigger one is dropped |
| House missing from OSM and Overture | Atlanta | `us_structures.rs`: FEMA USA Structures footprints offered with Overture's (1120 Moreland now built) |
| Townhouse units with no pad | Atlanta | `lots::street_drives` gives each terraced unit a pad to the street or private drive it faces (Atlanta +12) |
| Hipped roofs drawn gabled | Fresno | `roof_of`: a "gable" whose ends come down to the eave is hipped (upper roof only on two-part roofs). Fresno 6 of 7 hipped |
| Closed woods drawn as lawn | Atlanta | `AreaKind::Wood` from OSM woods/forest and from LiDAR canopy over 10 m (400 m2+, off home lots) |
| Car parks and paved platforms drawn as lawn | Atlanta, Bordeaux | `AreaKind::Paved` from OSM `amenity=parking` (query and cache now `overpass3_`) and large paved photo pieces off home lots |
| No metal roofs | Atlanta | `Roof::metal` from OSM `roof:material`, BD TOPO roof code 3 and green or blue photo roofs; drawn as standing seam. The church is metal |
| Two OSM halves of one detached house typed as two terraced homes | Livermore | `real::join_home_halves`; on the registered lots the north row is now one house per lot |
| Garages and carports in a common typed House | Livermore | `real::retype_common_outbuildings` (4 in Livermore) |
| Generated patio fences and trees on HOA lawn | Livermore | Fill leaves a townhouse patio open where the photo shows lawn across its outline |
| Photo garden beds on lawn, asphalt, gravel | Atlanta, Livermore | A photo bed is at most 25 m2 and 3 m across |
| Arterials too narrow; divided roads unmeasured; one-sided sidewalks dropped | Livermore | Profiles skip a planted median; widths up to 2.2x OSM (30 m); lanes give 3.3 m each plus median and bike lanes; a sidewalk on either side counts. Livermore 8 of 14 roads measured (was 6) |
| No source on trees and fences | all | `Fence::source`, `Tree::source` and `Tree::height_measured`, reported by `mapgen sources` |
| A storey above a skirt not read | Livermore | `upper_core_eave`: walled upper part or a skirt ring under 1.5 m deep. Livermore #8 now two storeys |
| Stale pool and deck (2022 photo; gone by 2025) | Fresno | The photo was two years out of date: USDA's own NAIP service (`aerial::USDA_NAIP`, keyless) has each state's newest year, which the Planetary Computer copy lags (Fresno 2024-06-28 against 2022-06-20; Livermore 2024, Atlanta 2025). The pipeline now takes the newer. On it the 2022 pool is gone and both real pools land within 0.2 m. The 2021 LiDAR's 1 m ring is the old above-ground pool, standing on lawn in 2024: a platform 0.8 m+ up that a photo 3+ years newer shows as lawn is dropped. A round 1 m platform over water in the photo is an above-ground pool, not a deck. Sentinel-2 (10 m, every few days to 2026) was tested: it dates in-ground pools of 35 m2+ but cannot see a 19 m2 one |
| Livermore address unit "two storeys" | Livermore | The audit was half right. The block mixes unit types: the NSI parcel records (keyless) and sale listings give 906 sqft single-storey end units and 1,305 and 1,385 sqft two-storey middle units. The map already had exactly that: end units 2.7-2.8 m one storey, middle units 6.0 m two storeys. Recorded in `sources.md` (NSI `source=P`) |
| A street with a sidewalk on one side only gets one on both | Livermore | `Way::walk_sides` (both, left or right of the way's direction), drawn and walked per side (`world_mesh`, `surface`). `streets::measure` decides each side, and drops one only when 6+ profiles show none: on the 2024 photo Livermore's north street is 7.8 m with sidewalks on both sides, as in the audit, and no street in Fresno, Livermore or Atlanta is wrongly one-sided |
| Young trees (photo newer than LiDAR) count as measured heights | Atlanta | A young tree's 4 m is carried as a guessed height (`height_measured` false) |
| No Swiss source but OSM: lots, roofs, trees, fences, storeys all generated (89 % of objects) | Bern | `swiss.rs`: swissSURFACE3D point cloud (zipped LAS by STAC, rigorous LV95), SWISSIMAGE 10 cm (WMS, flight year from the tile metadata), AV parcels, buildings, pools and shelters (geodienste.ch WFS), GWR classes. Bern: lots IoU > 0.7 62 / 62 (was 8 / 52), trees 159 of 254 tops placed (18), heights within 2 m for 98 %, roof shape 63 / 68 (10), roof material 59 / 61 (27) |
| French IGN services and BD TOPO queried in Switzerland (their boxes take it in) | Bern | `swiss::covers` (a border polygon) keeps IGN imagery, rasters, LiDAR HD, BD TOPO and the French cadastre to France; `walled_at`'s France and Italy boxes no longer spill into Switzerland |
| Non-rectangular houses with no roof tag drawn flat (42 pitched homes as 7 m boxes) | Bern | `sim::map::pitched_roof`: an `Auto` house is pitched over the rectangle along its longest wall whatever its plan |
| `mansard` read as gabled | Bern | `build.rs`: a mansard slopes on four sides, so hipped |
| Flats tagged `residential`/`house`, a house tagged `apartments`, a garage tagged `yes` | Bern | `swiss::retype_osm` from the GWR class: kind 70 / 70 (63) |
| OSM outline 36 % too big; a house split into a house and a 19 m2 canopy; a 2020 outbuilding missing | Bern | `swiss::apply_to_osm`: survey outlines replace OSM's where IoU < 0.8, OSM pieces half on one survey building fold into it, the survey's buildings OSM lacks are added. Buildings 69 / 70 (67); the 70th is a passage gate through a garage |
| Row splits cut single houses into "terraces" along parcel lines | Bern | Where a building register outlines every building (the AV), rows are not split (`lib.rs`) |
| Gates cut through houses into courtyards and recessed entrances the 1 m grid saw as sealed | Bern (also Livermore, Bordeaux) | `passages::joins_fine`: a pocket that joins the open ground at 0.25 m gets no gate |
| Small garages read 7 m (the fit's shift slid them onto the house next door) | Bern | `lidar::roof_of`: a flat roof under 40 m2 whose top stands 1.5 m+ over its median takes the median (2.3 m, real 2.5 m) |
| LiDAR sheds over the ends of garages | Bern | A cloud shed a quarter or more on a mapped building is that building's roof (`real::share_on_buildings`) |
| Hedges drawn as boards, generated stone fronts and lot walls on open lines, whole lot edges fenced for a hedge along a third of them | Bern, Bordeaux | With a dense cloud (6+ returns/m2, a point survey) a lot line or front is bounded where and only where the cloud shows something standing on it (`fill::covered_runs`, `lots::front_boundaries_with`), as a hedge by vegetation class where the survey classes vegetation itself (swissSURFACE3D, IGN; `Grids::veg_share_along`), else where it is a wide mass; cells must hold returns at fence height (terrace steps gave "hedges"). Bern lot lines front 34 / 52, side 33 / 47, back 23 / 32 (audit 35, 32, 22), type 22 / 25 (2 / 8), height 23 / 25 (3 / 8) |
| Photo "driveways" on paving that touches only a footpath | Bern | A drive reaches a road or alley (`real::apply_aerial`): 50 in scope against the audit's 17+ (open pads it left unverified) |
| Storey line fixed at one eave height everywhere | Bern, Livermore | `lidar::storey_cut`: the place's own measured eaves set the line between one storey and two where they fall in two groups with a gap (Livermore 4.5 m, Bern 4.9-5.6 m), else 5.55 m. Livermore: 8 more two-storey homes read right |
| Every OSM multipolygon (forests, parks, multipolygon buildings) came without an outline: the query's `out geom tags` drops relation members | Duesseldorf | `fetch.rs`: `out geom` (cache `overpass4_`), and land use (residential, industrial, commercial, retail, railway) fetched for the rules below. Duesseldorf: the Eller Forst's 2.92 ha now Wood |
| A wood nothing observed is open ground | Duesseldorf | `fill::parks`: a wood with no photo or elevation survey gets trees about 8 m apart |
| Scrub drawn as a park, with benches | Duesseldorf | `natural=scrub` is `Wood` |
| Lamps on ways tagged `lit=no`; lamps on forest paths | Duesseldorf | `Way::unlit`/`lit` from OSM; no lamps on unlit ways, none on paths through woods or fields unless tagged lit. 9 of 10 wrong lamps gone, the `lit=yes` one kept |
| Sidewalks where OSM says none; on service tracks | Duesseldorf | `sidewalk=*` read (none, left, right, both, `sidewalk:left/right/both`), a street's tag carried to its untagged segments, no default sidewalk on service roads or unpaved ways |
| Kerb drains on gravel tracks | Duesseldorf | Drains only on paved roads with a sidewalk (`Way::unpaved` from `surface`, `tracktype`, `highway=track`) |
| A utility hut typed a home: the map's only household | Duesseldorf | `build::guessed_homes_on_other_land`: an untagged guessed home on mapped industrial, commercial, rail, forest or farm land, or small (< 80 m2) with no home-sized building within 80 m, is `Other`; with no land mapped either way the guess stands |
| No German source but OSM | Duesseldorf | `de.rs`: the national ALKIS-vereinfacht WFS (parcels, building functions, land use; NRW first), NRW 3D-Messdaten LiDAR (LAZ, UTM32), DOP10 with near-infrared (flight date per tile). Trees 447 of 575 tops placed (12), heights within 2 m for 438 |
| Wagons on a siding read as buildings and sheds | Duesseldorf | No LiDAR roof homes or sheds within 4 m of a track or on railway land; no LiDAR roof homes where a cadastre lists every building |
| Mapped fence drawn at the default 1.5 m | Duesseldorf | `real::measure_mapped_fences`: an OSM fence takes the height the cloud measures along it (the band's top under canopy): 1.99 m (2.0-2.1 m) |
| A 7.7 m2 box drawn 6 m | Duesseldorf | An untagged building under 20 m2 is at most 3 m by default |
| Footbridge on the ground | Duesseldorf | `Way::deck_m` from OSM `bridge` + `layer`, measured by the cloud (`real::measure_bridges`); the sim walks the deck, ramped at its ends, the client draws it on piers with railings (footpaths only; road bridges are not raised) |
| Photo widening a forest lane and service tracks to 8-10 m | Duesseldorf | Widening up to 2.2x for roads 8 m+ in OSM only; residential 1.3x, service roads not at all (tracks 4.5 m, real 3-3.5) |
| Dutch services queried in Germany | Duesseldorf | `borders::in_netherlands` keeps PDOK, AHN, BAG, BGT and CBS to the Netherlands |

## Conventions (decided, not open)

| Finding | Seen at | Decision |
|---|---|---|
| Bern: 10 homes "one storey under a tall roof" read 2-3 storeys; 6 two-storey blocks read 3 | Bern | The Bern audit's storeys are full storeys under the 30th-percentile ring eave. Its "one storey" homes have mansard or dormered attics: the cloud shows 67-degree-plus surfaces round their upper parts (steps of 1.2 m between 0.5 m cells on 94 % of their edge) and two (#66, #67) a main body walled to 8-11 m beside a low wing. The pipeline reads a walled upper part above a low eave as a storey everywhere, because from above a Californian skirt, a townhouse porch roof and a mansard attic are the same shape and the US audits and Massachusetts assessors count those as storeys. 7 of the 14 Bern disagreements match the building register's storey count, which counts attic storeys. Bern storeys 29 / 45 by the audit's rule |
| Duesseldorf: the 28 m2 hut 4.4 m against the audit's 3.5 m | Duesseldorf | The cloud's own roof returns over the outline stand 3.9 m (median) to 4.3 m (95th percentile, parapet) above the ground; the map takes the flat roof's top. Left as measured |

## Location rules made evidence-based (after the Bern audit)

- Fences and walls on lot lines and fronts: what a dense cloud shows decides presence and hedge or solid, in every
  region; the regional habit (`walled_at`, `hedged_at`, `desert_at`, `privacy_fenced_at`, front-wall rolls) is only a
  prior for lines no dense survey measures and for the material of a solid line (boards or masonry: a cloud cannot
  tell them apart).
- Storeys: the line between one storey and two comes from the place's own eaves (`lidar::storey_cut`), not North
  America against Europe.
- Roof eaves: one rule set everywhere (a Europe-only switch and a wall-line eave rule tried for Bern were removed: they
  broke Massachusetts assessor storeys and US skirts).
- The smallest home: 0.4 and 0.32 of the median home footprint of the place (`build::home_minimums`), the regional
  figures only where fewer than 12 homes are tagged.
- Kept as regional priors, with no measured stand-in: roof tile where the photo's roof colours do not split
  (`tile_roofs_common`), palms, street furniture kits, the fill's yard and outbuilding odds, porches generated in
  North America, home widths for splitting a roof block.

## Open

None. (Audits stopped after Duesseldorf at the user's request.)
