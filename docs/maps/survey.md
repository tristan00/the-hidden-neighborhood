# The neighbourhood survey

Regional choices in map generation (roof shapes and colours, storeys, lot sizes, fences and hedges, pools and decks,
trees) should come from what real places look like, not from rules added one place at a time. The survey records
what the map sources **measured** about homes, lots and streets across many places, adds neighbourhood covariates
(climate, census), and summarises it into tables that generation can query, and a model can be fitted to.

## Pipeline

| Step | Command | Writes |
|---|---|---|
| Plan | `mapgen survey-plan cities15000.txt places.csv` | Candidate spots: per country its quota of cities (`survey::QUOTAS`), spread over states/regions, 6 spots per city at random bearings out to a radius that grows with the city. City list: GeoNames `cities15000` (CC BY 4.0). |
| Survey | `mapgen survey-run places.csv OUT --workers=5` | `OUT/places/<city>.json`: per city, the first candidate whose square is residential (Overture footprints: at least 25 buildings, most 40-450 m2, under half the ground built). Resumable; failures in `OUT/errors.log`; cities with no residential candidate get `<city>.none`. |
| Covariates | `mapgen survey-covariates OUT` | `OUT/covariates/<city>.json`: climate everywhere (Open-Meteo climate API, EC-Earth3P-HR 1991-2020: monthly normals, frost and hot days, Koppen-Geiger class) and, in the US, census tract and ZCTA figures (Census Bureau geocoder; ACS 5-year via Census Reporter: income, density, median year built, home value, tenure, units in structure, year-built bands, heating fuel). |
| Tables | `mapgen survey-stats places.csv OUT` | `OUT/homes.csv` (one row per home with its place's covariates) and `OUT/summary.csv` (one row per place: observed shares and medians, each with the count it rests on). |
| One spot | `mapgen survey LAT LON` | One record to stdout. |

Data lives under `%LOCALAPPDATA%\urban_life\survey` (not in the repo). Each place downloads into its own cache,
deleted after the record is written (`--keep-cache` keeps it).

The baseline is 70 cities (`baseline.csv`: 30 US cities in 30 states, 40 elsewhere across 18 countries); the full
plan (`places.csv`) is 750 cities.

## What a record holds

A survey runs only the map build's observed stages (`observe_sources` in `lib.rs`): the OSM import with Overture's
and the LiDAR roofs' buildings, lot lines (parcels, else drawn from the street layout and marked `synth`), the
photo's detections, raster surface models (and 3DEP point clouds with `MAPGEN_SURVEY_LIDAR=1`), street widths.
Nothing generated is recorded, and every value names its source: `osm`, `overture`, `lidar`, `photo`, `assessor`, or
`none`.

Per home: position, kind (house, terrace, apartments), attached, footprint area and source, OSM/Overture tags (building,
wall and roof material, colours, height, roof height, levels, Overture subtype), storeys and year built with
sources, roof shape and pitch (LiDAR or tags), roof colour (median photo RGB of the roof, with the share of the roof
seen). Per lot: source, area, open area, front setback, outbuildings, trees, canopy share (LiDAR or photo), fence
cover on the front, side and back lines (share fenced, share hedged, mean height, metres sampled), OSM fence kinds,
and the photo's yard objects (pools, hot tubs, patios, decks, driveways, trampolines, play sets, greenhouses, beds).
Per place: sources and their notes, building counts by kind and origin, road widths, sidewalk and verge shares,
alleys, tree count.

## Caveats

- **Detection is not truth.** A fence or deck the LiDAR or photo missed is recorded as absent. The LiDAR fence
  detector misses many board fences (Austin: 9% of back lines found fenced, where nearly all are), so fence shares
  must be corrected for recall before they drive generation.
- **Coverage differs by place.** The photo detectors run on NAIP (US) and the national orthophotos; LiDAR roofs only
  where an elevation source covers. Statistics must use only places where a value could be observed (the `photo`,
  `lidar` and `parcels` flags, and the per-value sources).
- **Synthetic lots** (`synth`) follow the street layout; their areas and setbacks are estimates, not observations.
