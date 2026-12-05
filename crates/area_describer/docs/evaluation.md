# Evaluation

The describer is scored on its stored descriptions alone, with no game map in between, against registers it never
reads (`tools/property/compare.py`).

## Running it (`python tools/property/compare.py score`)

Scores the stored descriptions of the novel places (`common.EVAL`: Lexington US, Zeist NL, Winterthur CH, Paderborn
DE, Balma FR) inside the central 700 m against registers the describer does not read. A missing description is made
with `target/release/area_describer.exe LAT LON 800 <data_dir>/areas/<place>_800.json`. The property pipeline
(`fuse.py --withhold`) is scored beside it. Results: `%LOCALAPPDATA%\hidden_neighborhood\property\compare\results.json`.

Truth per attribute: roof shape from swissBUILDINGS3D faces, NRW LoD2 codes and 3D BAG flat/sloped (CH, DE, NL);
storeys from GWR (CH); ridge height from LoD2, swissBUILDINGS3D and 3D BAG (CH, DE, NL); yard surface per 0.2 m
pixel from C-CAP 2016, AV land cover, CoSIA and BGT (US, CH, FR, NL); pools from CoSIA (FR); lot-line barriers from
BGT fences, walls and hedges and AV walls, recall only (NL, CH); carports from BGT "overkapping" (NL); public trees
from BGT tree points, recall only (NL). BGT, CoSIA and C-CAP are now read (`layers.rs`, `cover.rs`), so in Zeist, Balma and US coastal places those rows no
longer withhold anything; use Lexington (inland of C-CAP's high-resolution cover), Winterthur and Paderborn for
independent scores. Yard objects no source maps get counts only; `compare.py sheet --cls <class>`
makes a blind spot-check sheet, and `compare/judged_<class>.json` adds a precision.

## Results

The describer against the registers it does not read, beside the Python property pipeline (`fuse.py --withhold`,
trained in the same regions) as a reference. Values per place in the order the truth column names them. "Rules
alone" is the describer before its learned models (`AREA_DESCRIBER_NO_MODELS=1`); scored 2026-11-25.

| attribute | truth | describer | rules alone | property pipeline |
|---|---|---|---|---|
| footprints matched | registers (all five) | 100, 100, 100, 99, 99 % | same | 100 % |
| flat vs sloped | 3D BAG (Zeist), LoD2 (Paderborn), swissBUILDINGS3D (Winterthur) | 81, 91, 97 % | 81, 88, 96 % | 81, 90, 97 % |
| roof shape, exact | LoD2 (Paderborn), swissBUILDINGS3D (Winterthur) | **68, 86 %** | 57, 75 % | 69, 90 % |
| storeys (Winterthur, 351) | GWR | **53 % exact, 95 % within 1** | 37 %, 91 % | 53 %, 93 % |
| roof height MAE | 3D BAG p70 (Zeist), LoD2 ridge (Paderborn), swissBUILDINGS3D (Winterthur) | 1.14, 0.96, 0.75 m | 1.14, 0.96, 0.74 m | 1.10, 0.87, 0.56 m |
| yard ground per 0.2 m pixel | C-CAP (Lexington), BGT (Zeist), AV (Winterthur), CoSIA (Balma) | 71, 68, 70, 72 % | same | 88, 82, 86, 93 % |
| water in yards, IoU | same | 0.15, 0.52, 0.39, 0.60 | same | 0.50, 0.06, 0.00, 0.56 |
| pools (Balma, 73) | CoSIA | precision 72 %, recall 77 % | same | 86 %, 69 % |
| walls and fences found | BGT (Zeist, 4.8 km), AV walls (Winterthur, 3.8 km) | 0.3 % (claims 0.2 km), 54 % (claims 20 km) | same | 26 % (48 km), 46 % (26 km) |
| public trees found (Zeist, 926) | BGT | 52 % | same | 29 % |
| carports (Zeist, 249) | BGT | none (no carport kind) | same | 6 % |

Yard ground: a lot is lawn but for its features and paved ground, as the gamifier draws it. In Zeist the describer
reports only the barriers it measures (the BGT walls are mostly off lot lines, and the cloud there is a raster); the
generated ones are the gamifier's.

## The learned models (`models.rs`)

Trained on describer dumps of 25 squares, five 800 m squares in each training place (`common.PLACES`), by
`tools/property/describer_models.py`. Validation is inside the training places; the
novel places above are the test.

**Roof shape** (gradient boosting, 75 features of the footprint, the surface model, the plane fit and the roof
returns' normals).
- Held-out south halves, north halves trained: Hiltrup 71 % exact (plane-fit rule 62 %), Uster 81 % (rule 74 %).
- Trained in one country, scored in the other: Uster to Hiltrup 69 % (rule 68 %), Hiltrup to Uster 60 % (rule 74 %).
  The registers draw the line between hip and complex differently, so a model only beats the rule with its own
  country's labels. Both countries train the shipped model.
- Country flags changed nothing and are left out.
- Not used on a raster surface model. On AHN (Zeist), flat vs sloped fell from 81 % to 75 % with it.

**Storeys** (gradient boosting, the same features plus the eave, the place's one-storey cut, kind, country; used only in
Switzerland, France and Germany). Whole held-out places, exact, model / rule: Winterthur 70 / 47 % (GWR), Balma 78 / 75 %
(BD TOPO), Paderborn 84 / 69 % (OSM levels). With its country absent from training it loses to the rule (41 / 47, 58 / 75,
44 / 69 %), hence the gate. Most of the Swiss gain is GWR counting the attic: the rule read 3-storey houses as 2.

A roof the rules cannot measure has no shape and counts as wrong. The model gives a shape to every footprint with roof
returns.

## Roles (`tools/lots`)

Trained and scored on whole areas apart (`tools/lots/areas.txt`), home / garage / shed / other, exact, model / rule: mean of
12 OSM-tagged test areas 0.900 / 0.799; register truth in Zeist, Winterthur, Paderborn and Balma 0.966, 0.842, 0.852, 0.970
/ 0.911, 0.770, 0.634, 0.906.

## Lots, ground and streets (`tools/lots`)

Trained on 48 areas of 2-3 km in 10 countries (ground: 21 areas in 8), scored on whole areas that are in no training set
and at least 8 km from one. The rule is what each model replaced, run on the same input.

| | held-out areas | model | rule |
|---|---|---|---|
| lots: panoptic quality | 16 | **0.654** | 0.343 |
| lots: boundary F1 at 1 m | 16 | **0.623** | 0.328 |
| lots: homes whose lot has IoU 0.75 or more | 16 | **0.642** | 0.160 |
| carriageway width MAE | Zeist, Breda, New York | **0.9, 1.0, 1.0 m** | 3.2, 2.8, 2.4 m (class default 1.9, 1.9, 3.2 m) |
| sidewalk present or not | Zeist, Breda, New York | **92, 88, 100 %** | 17, 39, 2 % |
| sidewalk width MAE | Zeist, Breda, New York | **0.9, 0.8, 0.9 m** | 0.9, 1.1, 1.6 m on the few it measures |
| yard ground right (`detect::classes`) | Zeist, Shrewsbury, Winterthur, Balma | **79, 88**, 67, 90 % | 68, 77, **68, 92** % |

Lots win in all 16 areas (0.49-0.76 against 0.02-0.59 PQ); weakest in Baltimore's 4 m rows and in Mechelen's old town. Without
height they lose 0.006 PQ, without photo and height 0.06; photo alone, with no map, still gives 0.47. Not shipped: roof shape
from the photo (flat or sloped 0.82 in Zeist, where always sloped is 0.90; 0.89 in Winterthur against 0.66), storeys from
the footprint (exact share within 0.03 of always two in most areas and 0.23 below it in Washington).
The yard scores count unclassified pixels (shadow) as wrong and bare soil as pervious; pools in Balma lose a little (water IoU
0.64 against 0.71) because the new planes are 0.5 m instead of 0.4 m.

## Holdout isolation and climate-conditioned priors (`tools/holdout_guard.py`, `tools/env_cache.py`)

All training scripts enforce geographic holdout isolation via `tools/holdout_guard.py`, excluding training rows within
10 km of `TEST_PLACES` (`tools/pick_test_places.py`), all presets (`models/presets.json`), and cached user areas, and
within 5 km of `EVAL_SITES`. `tools/env_cache.py` caches NASA POWER 2001–2020 climatology (0% feature NaN rate across
training and held-out splits; Open-Meteo is never queried).

### New modelled-fallback models (held-out site/city splits)

| model | training data | held-out score | baseline |
|---|---|---|---|
| `demographics_fallback.json` (`tools/train_demographics_fallback.py`) | 260 squares across US, NL, GB, FR, AU (189 train / 71 test) | `mean_size` MAE **0.2335**; `children` **0.0742**; `senior` **0.0672**; `no_car` **0.1154**; `second_car` **0.1067**; `owner_share` **0.1511** (`p1_share`, `median_year_built`, and `single_family_share` are not exported) | 0.2592 / 0.0851 / 0.0753 / 0.1959 / 0.1471 / 0.1567 |
| `aadt_prior.json` (`tools/train_aadt_fallback.py`) | 13 train / 6 test cities across US (7 DOTs), UK DfT, CH ARE (8,757 train / 4,415 test roads) | micro `log1p` MAE **0.7343**; macro-city MAE **0.8367**; within-2× **66.2%** | 0.7422 / 0.9021 / 65.6% |
| `ecology_fallback.json` (`tools/train_ecology_fallback.py`) | 266 global GBIF + NASA POWER sites (208 train / 58 test) | `palm_share` MAE **0.0360**; `evergreen_share` **0.0792**; 11 playable mammal accuracies **87.9–100%** (9/10 top tree genera beat baseline) | 0.0619 / 0.1756 / 48.3–91.4% |
| `drainage_fallback.json` (`tools/train_drainage_fallback.py`) | US-only municipal storm-drain layers (Boston, Seattle, Tampa, Pasadena) + Cape Cod Planimetrics 2025 (54 train / 4 held-out sites) | `drain_spacing_m` MAE **21.34 m** (manhole spacing was not modelled or exported for lack of a clean multi-city holdout beating both baselines) | rule 36.06 m / median 24.99 m |

### Retrained climate-conditioned existing priors (holdout-clean)

| script | models | held-out highlights | baseline |
|---|---|---|---|
| `tools/building_priors.py` | `height_prior`, `rise_prior`, `storeys_prior`, `roof_prior`, `roof_material_prior`, `wall_prior`, `style_prior` (235,212 rows) | eaves MAE **4.31 m** (chained), rise **1.97 m**, storeys **0.91**, roof shape **67.4%**, roof material **83.5%**, wall **68.5%**, style **84.0%** | 5.71 m / 2.16 m / 1.53 / 32.3% / 25.7% / 14.1% / 9.4% |
| `tools/street_priors.py` | `street_width.json`, `street_sidewalk.json` (11,076 planimetric + 113,684 Overture roads) | width MAE **1.58 m** (with cross); sidewalk accuracy **76.3%** | 2.07 m / 54.2% |
| `tools/surface_priors.py` | `surface_prior.json` (35,494 train / 3,345 test) | US sharp **69.6%**, US NAIP **56.1%**, EU BGT **90.5%** | 40.8% / 39.7% / 5.1% |
| `tools/interior/train_interior.py` | `crates/mapgen/models/interior_priors.json` (163,903 train / 53,307 test; 4,761 holdout rows dropped) | bedrooms MAE **0.545**, bathrooms **0.431**, `has_basement` **73.3%**, `has_garage` **74.6%** | 0.761 / 0.732 / 66.1% / 65.6% |
