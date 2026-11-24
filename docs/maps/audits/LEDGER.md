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

## Open

None. The next place may be audited.
