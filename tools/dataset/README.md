# Homes dataset (prototype)

What real sources say about homes, lots and neighbourhoods, place by place, so regional choices in map generation
(house types, storeys, age, roofs, materials, lot sizes, fences, pools) can come from data instead of one-off rules.

```powershell
python tools/dataset/homes_dataset.py run tools/dataset/places_baseline.csv --out $env:LOCALAPPDATA\urban_life\dataset\baseline --workers 8
```

```powershell
python tools/dataset/homes_dataset.py report --out $env:LOCALAPPDATA\urban_life\dataset\baseline
```

Stop a run with Ctrl-C, or by creating a file named `STOP` in the output folder. Places already written are kept, and
a rerun skips them (`--redo` collects them again). HTTP answers are cached in `OUT/cache`, so a rerun is quick.

## Output (`OUT/`)

| File | What |
|---|---|
| `places/<id>.json` | One place: each source's status and timing, place figures (climate, census, mapped fences and pools), every home with its harmonised values, the source of each, and all sources' values where they differ (`by_source`). |
| `homes.csv` | One row per building with its harmonised values and its place's covariates. Filter on `home` (`yes`, `probable`, `no`). |
| `places.csv` | One row per place: counts, built share, climate, census figures, metres of mapped fence, wall and hedge. |
| `sources.csv` | Per place and source: answered or not, items, seconds, error. |
| `report.md` | Which sources answered, what is known for what share of homes by country, how often sources agree where they overlap, and a per-place summary. |

## How it works

* **No map build.** The old survey (`mapgen survey-run`) ran mapgen's whole observed pipeline per place (OSM import,
  photo download and detection, elevation rasters) and recorded the pipeline's outputs. This tool queries each
  source directly for a 400 m square (`--half 200`), which takes seconds, not minutes.
* **Every source at once.** All adapters that cover a place run in parallel, each with its own time budget
  (`sources.ADAPTERS`). A source that is slow or fails is recorded as such and the place is written anyway. Climate
  and census are adapters like the others, so no second pass is needed afterwards.
* **Nothing unvalidated is recorded as an observation.** There is no photo or LiDAR detection here yet. Those
  detectors have never been measured (the Livermore audit found the fence detector sees about 10% of fences). They
  come back in only as adapters with a measured recall (see "Next").
* **Absent is not false.** A value no source gives stays empty. Mapped fences and pools (OSM, BGT) are lower bounds,
  and the report says where nothing of the kind is mapped at all.
* **Every value keeps its source.** The winning value per field follows `PRECEDENCE` in `homes_dataset.py`. Every
  other source's value is kept in `by_source`, and the report measures how often each pair of sources agrees.
* **Footprints and joins.** Footprints come from national registers first (BAG, BD TOPO), then OSM, then FEMA, then
  Overture's non-OSM footprints. Point sources (NSI, GWR, BDNB, 3D BAG) attach to the footprint they stand in, or
  to one within 4 m. US parcels attach by the building's centre. "Shares a wall" (`attached_to`) is measured from the
  footprints.

## Sources

| Adapter | Where | Gives |
|---|---|---|
| `osm` (OSM API map call) | everywhere | footprints; building type, levels, roof shape, material and colour, start date where tagged; fences, walls and hedges; pools; trees |
| `overture` (GeoParquet via DuckDB) | countries without a footprint register | Microsoft, Google and Esri footprints OSM lacks |
| `climate` (NASA POWER climatology, MERRA-2) | everywhere | monthly normals, Köppen class, frost days |
| `us_nsi` (USACE National Structure Inventory) | US | occupancy (single family, duplex, multi, manufactured), storeys, structural frame, foundation, dwellings, census-block median year |
| `us_fema` (FEMA USA Structures) | US | footprints, occupancy, measured height |
| `us_parcels` (statewide parcel layers) | FL, NJ, NY, CT, NC | year built, lot size (and so yard), living area, style, use |
| `us_census` (Census geocoder, ACS via Census Reporter) | US | tract density, income, tenure, units in structure, year-built bands |
| `nl_bag`, `nl_3dbag`, `nl_bgt`, `nl_cbs` | NL | footprints, year built, dwellings; roof type, storeys, heights, party walls (from AHN LiDAR); mapped fences, walls and hedges; neighbourhood figures |
| `fr_bdtopo`, `fr_bdnb` | FR | footprints, use, storeys, dwellings, height; year built, wall and roof material |
| `ch_gwr` | CH | year built, building class, storeys, dwellings |
| `gb_census` (postcodes.io, Nomis) | England and Wales | detached, semi, terraced and flats shares; tenure |
| `ca_census`, `au_census`, `fi_paavo` | CA, AU, FI | dwelling-type shares, tenure, income, building age |

Sources that need an account (England's EPC, Denmark's BBR, HM Land Registry, Finland's MML, LINZ) are not used.
Each needs the user's decision to sign up.

## Baseline (2026-11-23)

`places_baseline.csv`: 56 spots in 17 countries (21 US states, 5 Canadian provinces, 5 Australian states and 14
European and New Zealand cities), chosen so that every adapter runs somewhere. With an empty cache the whole run
took **53 s** (8 at a time), and 11 s from the cache. Result: 5,882 homes plus 2,551 untyped footprints of house
size, out of 11,470 buildings. Every source answered in every place except one StatCan request, which overran its
40 s budget and was recorded as failed.

What the overlap checks caught (kept in the report, so a regression shows up):

* **Storeys are counted differently.** 3D BAG says 3 where OSM says 2 on 59 Dutch row houses: it counts the attic
  floor. The Swiss GWR runs about one higher too. Those registers go in `storeys_register`, not `storeys`.
* **OSM heights in Tampa are wrong** (10–11 m on single-storey houses; FEMA's LiDAR heights say 3–4 m). FEMA comes
  first for height.
* **Building type agrees well**: 95–100% between OSM, NSI, FEMA, BAG, GWR and BD TOPO (house vs flats vs other).
  BAG and OSM year built agree on 535 of 535 buildings.

Gaps the report shows: no per-building year built in Britain, Ireland, Germany, Belgium, the Nordics, Spain or
Italy; roof and wall materials almost nowhere but France; lot sizes only in five US states; fences and pools only
where mapped. Four US spots have too few homes and should be moved (the report lists them).

## Next

1. **Measure before adding detectors.** Hand-check about 30 lots in a few places against the sharpest photo and
   LiDAR, and score the photo and LiDAR detectors (fences, hedges, pools, decks, roof colour). Only then add them as
   adapters, each with its recall recorded, so shares can be corrected.
2. **More registers where the report shows gaps.** Germany's LoD2 roofs, Spain's Catastro (per-town zips), the EU
   building stock model (JRC DBSM: height, epoch, use), more US statewide parcels.
3. **Scale the place list.** Sample cities from GeoNames and points within them, and keep the first point with
   enough homes (the run already records how many homes each point has).
