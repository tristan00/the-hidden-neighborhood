# Evaluation

The describer is scored on its stored descriptions alone, with no game map in between, against registers it never
reads (`tools/property/compare.py`).

## Running it (`python tools/property/compare.py score`)

Scores the stored descriptions of the novel places (`common.EVAL`: Lexington US, Zeist NL, Winterthur CH, Paderborn
DE, Balma FR) inside the central 700 m against registers the describer does not read. A missing description is made
with `target/release/area_describer.exe LAT LON 800 <data_dir>/areas/<place>_800.json`. The property pipeline
(`fuse.py --withhold`) is scored beside it. Results: `%LOCALAPPDATA%\urban_life\property\compare\results.json`.

Truth per attribute: roof shape from swissBUILDINGS3D faces, NRW LoD2 codes and 3D BAG flat/sloped (CH, DE, NL);
storeys from GWR (CH); ridge height from LoD2, swissBUILDINGS3D and 3D BAG (CH, DE, NL); yard surface per 0.2 m
pixel from C-CAP 2016, AV land cover, CoSIA and BGT (US, CH, FR, NL); pools from CoSIA (FR); lot-line barriers from
BGT fences, walls and hedges and AV walls, recall only (NL, CH); carports from BGT "overkapping" (NL); public trees
from BGT tree points, recall only (NL). Yard objects no source maps get counts only; `compare.py sheet --cls <class>`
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
| yard ground per 0.2 m pixel | C-CAP (Lexington), BGT (Zeist), AV (Winterthur), CoSIA (Balma) | **83, 77, 83, 91 %** | 71, 68, 70, 72 % | 88, 82, 86, 93 % |
| water in yards, IoU | same | 0.14, 0.51, 0.39, 0.60 | 0.15, 0.52, 0.39, 0.60 | 0.50, 0.06, 0.00, 0.56 |
| pools (Balma, 73) | CoSIA | precision 72 %, recall 82 % | 72 %, 77 % | 86 %, 69 % |
| walls and fences found | BGT (Zeist, 4.8 km), AV walls (Winterthur, 3.8 km) | 0.3 % (claims 0.2 km), 54 % (claims 20 km) | same | 26 % (48 km), 46 % (26 km) |
| public trees found (Zeist, 926) | BGT | 52 % | same | 29 % |
| carports (Zeist, 249) | BGT | none (no carport kind) | same | 6 % |

Yard ground: a lot is lawn but for its features and paved ground, as the gamifier draws it. In Zeist the describer
reports only the barriers it measures (the BGT walls are mostly off lot lines, and the cloud there is a raster); the
generated ones are the gamifier's.

## The learned models (`models.rs`, `surface.rs`)

Trained on describer dumps of 25 squares, five 800 m squares in each training place (`common.PLACES`), by
`tools/property/describer_models.py` and `describer_surface.py`. Validation is inside the training places; the
novel places above are the test.

**Roof shape** (gradient boosting, 75 features of the footprint, the surface model, the plane fit and the roof
returns' normals).
- Held-out south halves, north halves trained: Hiltrup 71 % exact (plane-fit rule 62 %), Uster 81 % (rule 74 %).
- Trained in one country, scored in the other: Uster to Hiltrup 69 % (rule 68 %), Hiltrup to Uster 60 % (rule 74 %).
  The registers draw the line between hip and complex differently, so a model only beats the rule with its own
  country's labels. Both countries train the shipped model.
- Country flags changed nothing and are left out.
- Not used on a raster surface model. On AHN (Zeist), flat vs sloped fell from 81 % to 75 % with it.

**Storeys** (gradient boosting, the same features plus the eave, the place's one-storey cut, the rule's answer, kind,
country). Held-out south halves: Uster 57 % exact (eave rule 35 %), Needham 56 % (57 %), Tournefeuille 78 % (76 %).
Most of the Swiss gain is GWR counting the attic: the rule read 3-storey houses as 2.

**Ground surface** (U-Net, 0.4 m: photo, NIR, masks, height above ground). Held-out squares: Needham 87 %, Houten
87 %, Uster 91 %, Tournefeuille 96 % of known ground cells. The Python pipeline's network: 86, 85, 90, 94 % on its
test quadrants. On the novel places the network alone gets 86.5 % of Winterthur's yard pixels right, more than the
Python pipeline's description (85.5 %). What is lost on the way to the description, and the gaps that remain:
- **Winterthur, Balma (2-3 points behind).** A yard's ground is said through features (driveways, patios, beds, pools)
  and paved ground, and about 2 % more of the yards is under the describer's footprints than under the pipeline's
  (`says_something` 95 % against 97.5 %).
- **Lexington (4 points).** The network reads 0.6 m NAIP; the pipeline used the 15 cm leaf-off MassGIS photo. The
  network alone gets 83.7 %.
- **Zeist (5 points).** The Dutch training truth (BGT in Houten) leaves private yards unknown, so the network has
  seen few Dutch yards. The network alone gets 74.5 %.
- Without the height plane: the same within a point on Needham and Tournefeuille, 0.7 points lower on Houten and
  0.4 lower on Uster, with Uster's water IoU 0.46 against 0.61.

A roof the rules cannot measure has no shape and counts as wrong. The model gives a shape to every footprint with roof
returns.
