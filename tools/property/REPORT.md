# Property objects from plentiful data: first and second versions

**Goal.** One JSON per place that ties every property to its lot, its buildings (floors, roof type, heights, year,
use) and its yard (cover, pools, trampolines, sheds, play sets, lot-line fences and hedges, trees, ...).

**Approach.**
- Every source the place has is used first.
- Models fill only what the sources don't map.
- Every value names its source.

This first version targets places where data is plentiful; robustness to missing sources comes later. Code is in
`tools/property/` ([README](README.md), [SCHEMA](SCHEMA.md)). Outputs are in
`%LOCALAPPDATA%\urban_life\property\out\<place>.json`, with `agreement.json` and spot-check images in `out/viz/`.

## Places

Five 2 km squares, chosen for their sources and never for earlier map work. All have:
- a photo of 20 cm or finer, with near-infrared except Uster;
- lidar or a surface model at 0.5–1 m;
- register footprints;
- OSM holding 90–98% of the buildings;
- open parcels.

| place | properties | registers used |
|---|---|---|
| Needham MA (US) | 2,347 | MassGIS structures; assessor storeys, year, use |
| Houten (NL) | 6,173 | 3D BAG (roof flat or sloped, storey estimate, heights, year); BGT carports and walls |
| Uster ZH (CH) | 2,521 | AV footprints, pools, walls, sheds; GWR storeys, year, use; swissBUILDINGS3D roof faces |
| Münster-Hiltrup (DE) | 3,658 | NRW LoD2 roof types and heights, function |
| Tournefeuille (FR) | 3,674 | BD TOPO storeys, heights, use; OSM pools (794) and fences |

## Where each part of the JSON comes from

| part | sources first | then models and rules |
|---|---|---|
| lot | parcels | lot model (0.4 m, distance-to-line watershed) only where no parcel covers a building |
| lot edges | OSM / AV / BGT fences, walls, hedges | lidar + photo profile across each 4 m segment: fence/wall, hedge, none, and height |
| building footprint | register, then Overture | building blobs from the scene model |
| floors | register | gradient-boosted model on lidar height and shape features |
| roof type | register (LoD2, swissBUILDINGS3D faces, 3D BAG) or OSM | scene model; where it never saw roof truth, model + lidar veto |
| heights | lidar (always measured) | — |
| year built, use | register | — |
| pools | AV, OSM | OWLv2-large, confirmed by RemoteCLIP or the water colour |
| trampoline, play set, raised bed, greenhouse, shed, car | OSM where tagged | OWLv2-large with thresholds and lidar/size checks from spot checks |
| hot tub | — | a pool detection of 8 m² or less |
| patio, driveway, deck | — | rules on photo + lidar (grey flat paving touching the house / the street; raised flat platform at the house) |
| trees | OSM | lidar peaks in vegetation, one per crown |
| yard cover | — | NIR (or greenness) + lidar: lawn, planted, canopy, water, paved, bare |

## Choosing the vision models (little hand labeling)

**Gold set.** 96 yards on four contact sheets, marked for clearly visible pools, trampolines, sheds and cars.
Decks, patios, raised beds, play sets, greenhouses and hot tubs are rarely clear at this scale; they were left
unlabelled.

**Six local models scored on it** (AUC / best F1):

| model | pool | trampoline | shed | car | s / 96 chips |
|---|---|---|---|---|---|
| OWLv2-large | 0.73 / 0.60 | **0.97 / 0.86** | **0.84** / 0.40 | **0.98 / 0.89** | 70 |
| RemoteCLIP ViT-L | **0.98 / 0.75** | 0.67 | 0.64 | 0.84 | 48 |
| OWLv2-base | 0.85 / 0.46 | 0.77 | 0.76 | 0.98 | 20 |
| SigLIP 2 | 0.67 | 0.80 | 0.60 | 0.72 | 67 |
| Grounding DINO | 0.77 | 0.56 | 0.30 | 0.89 | 131 |
| Qwen2.5-VL-7B | 0.67 | 0.50 | 0.46 | 0.82 | 594 |
| hand-made cues (colour, height) | 0.69 | 0.46 | 0.70 | 0.50 | — |

These rest on 3–7 positives per class, except cars (28), so read the ranking as direction, not precision.

**Kept:**
- OWLv2-large as the detector (about 2 minutes per 4 km² on the RTX 5090);
- RemoteCLIP and the water cue as second votes for pools;
- the lidar height cue as a check on sheds.

**Thresholds** came from one spot-check sheet per class: 24 detections across score bands, about one image each.

| class | what the sheet showed |
|---|---|
| trampoline | ≥ 0.5 always right; 0.3–0.5 half right, the misses being round above-ground pools (now vetoed by the water colour) |
| pool | ≥ 0.4 always right; lower scores need a second vote |
| shed | also boxes houses and benches; now needs a small box standing 1.8–4.5 m in the lidar |
| raised bed, play set, greenhouse | about 70% right from 0.25–0.3, with size caps |
| hot tub, patio, deck | unusable: the detector calls pools "hot tubs", public squares "patios", lumber piles "decks"; replaced by rules |

## How well the models agree with the sources (where both exist)

| check | result |
|---|---|
| floors model vs register (exact / within one storey) | Needham 59% / 99%, Uster 75% / 97%, Tournefeuille 88% / 100% |
| roof type, scene model vs register (held-out quadrant) | Uster 74%, Hiltrup 58% exact; flat vs sloped 79–95% |
| roof type where the model never saw roofs | called 56% (Needham) and 64% (Tournefeuille) of pitched houses "flat"; the lidar veto brings this to 0% and 7% (lidar alone says 4%) |
| lidar height vs register height | 0.9–1.4 m mean difference (Swiss register heights recomputed from the terrain model: the 3-D models' ground sits about 3 m low) |
| pools: detector finds source pools | Tournefeuille 670 of 794 OSM pools (84%); Uster 23 of 69 AV pools (winter photo, covered pools) |
| lot edges: lidar flags source-mapped fences/walls/hedges | 12–35% (0.5–1 m surface models miss most thin board fences) |

## Second pass: the weak parts (v0.3)

Every weak part from the first pass was reworked. Each fix is scored against sources, on a held-out quadrant or on a
place the model never saw. Nothing new was hand-labelled.

**New inputs.**
- **Full-density lidar clouds for all five places** (`clouds.py`): 9–25 points per m², every return, height above
  the DTM, shifted onto the footprints like the nDSM. Sources: 3DEP EPT, AHN5 (GeoTiles), swissSURFACE3D 2024, NRW
  3D-Messdaten, LiDAR HD.
- **Surface truth:**
  - C-CAP 2016 1 m land cover (MassGIS / NOAA) for Needham;
  - IGN CoSIA 2024–2026 (0.2 m land cover) for Tournefeuille;
  - BGT road parts and terrain parts for Houten;
  - Swiss AV land cover for Uster;
  - OSM roads, driveways and parking everywhere.
- **Role truth the registers already had:**
  - NRW function codes in Hiltrup: carport 51009_1611, canopy 1610, garages 2460–2465;
  - Swiss AV "Unterstand" (open shelters, so carports, not sheds);
  - Overture's OSM building classes.

| weak part | what changed | before | after |
|---|---|---|---|
| yard cover, driveways, patios (leaf-off / winter) | surface model (`surf_v2`: paved, pervious, water, bare), 0.2 m, multi-source input, trained on the truth above; driveways and patios cut from its paving; OSM driveways label the paving they cross | yard pixels right on the test quadrant: Needham 33 %, Houten 45 %, Uster 55 %, Tournefeuille 33 %; lawn IoU in Needham 0.07 | Needham 86 %, Houten 85 %, Uster 90 %, Tournefeuille 94 %; lawn IoU in Needham 0.68 |
| roof type without a register | point-cloud classifier (`roofs_v1`): normals, where slopes face relative to the long axis, ridge-end drop, plane groups | on a place never seen: the lidar rule 40 % (Hiltrup) and 50 % (Uster) exact; the scene model in its own place 58 % / 74 % | on the place never seen: 69 % (Hiltrup), 68 % (Uster) exact; flat vs sloped 87 % / 92 %, and 90 % against 3D BAG in Houten |
| pools (Houten ~110 false) | verifier on every detector box (`pools_v1`): cloud holes and class 9, ground-level height, colour and NIR, detector scores | old rule on a place never seen: Tournefeuille 86 % right / 28 % found, Uster 29 % / 18 % | Tournefeuille 92 % / 66 %, Uster 49 % / 59 %; Houten 21 pools kept from 538 boxes, Hiltrup 13 |
| lot-line fences | the cloud, searched ±1.6 m from the parcel line for a narrow line of points 0.6–3 m high | the nDSM rule saw 11–31 % of source-mapped barriers | 65–73 % of source-mapped barriers (sample of 600 per place), 60 % in the full Uster run |
| carports outside NL, building roles | role from the register or OSM class, else a classifier (size, height, wall points along the outline, RemoteCLIP) trained in place | size rule: no carports at all; main buildings right 67–92 % | test quadrants: main 62–100 % found / 85–100 % right; carports Uster 97 / 85, Houten 65 / 77, Hiltrup 74 / 64; Hiltrup garages 84 / 61 |

**What did not work, and is kept out of the JSON.**
- **The surface model does not carry over to a place it never trained on.**
  - Leaving Needham out: 65 % of its yard pixels right (the old rule had 33 %).
  - Leaving Uster out: 28 % (the old rule had 55 %).
  - So it is used only where the place has surface truth. Hiltrup has none for lawns and gardens (only OSM roads and
    water), so its cover is the model's extrapolation.
- **Learning "looks like a mapped barrier" from OSM fences failed** (AUC 0.50–0.62). Most unmapped lot lines are
  fenced too: in Tournefeuille the unmapped lines show nearly as much raised structure as the mapped ones. The
  physical test above replaced it.
- **Fence versus hedge** stays weak (the right kind 29–64 % against source labels). Mesh fences return many echoes,
  like hedges, and the source labels mix "fence with hedge". A barrier is called a hedge only where the photo is green
  along the line.
- **Roles across countries:** a role model trained on other places confuses garages, carports and sheds (each register
  defines them differently). The model is trained in place. In Needham and Tournefeuille, where almost no register
  names a role, a carport needs a score of 0.7.

## What the spot checks show

**Good:**
- lots, footprints, floors and heights;
- roof types where a register gives them;
- pools and trampolines from the detector;
- hedges along lot lines (Tournefeuille, Houten);
- trees.

**Weak:**
- **Roof type where no register exists** is model plus lidar veto: mostly gable/complex on houses, with some hips
  read as gable and an occasional "shed".
- **Driveways and patios** from rules:
  - in leaf-off photos (Needham, March) dormant lawn looks like paving;
  - tightening the paving test removed those false driveways but now misses most real ones.
- **Fences** on lot lines: lidar sees few board fences. OSM supplies them where mapped (Tournefeuille 408).
- **Carports:** the scene model's carports are used only in Houten, the one place it was trained.
- **Houten pools:** about 110 detected in a town with few pools; not yet checked, likely ponds and blue objects.
- **Yard cover** in leaf-off or winter photos counts dormant lawn as bare.

## Next

- **Driveways and patios:** test OWLv2 "driveway" / "paved patio" phrasing per region, and a small segmentation model
  trained on OSM driveways (`service=driveway`, mapped in many US towns).
- **Fences:** classify lot-line profiles with a small model trained on the OSM / AV / BGT edges as positives; try the
  full-density point clouds (3DEP, AHN, LiDAR HD, swissSURFACE3D) instead of 0.5 m surface models.
- **Roof type off-register:** fit planes to the point cloud (RANSAC) rather than raster slopes. The scene model could
  also be retrained with the lidar rule's labels in unseen regions.
- **Polygons for detected objects:** SAM inside each OWLv2 box, so pools and trampolines get their outline instead of
  a box.
- **Spot-check sheets for the remaining weak classes** (Houten pools, decks), one image each.
