# Property objects from plentiful data: first version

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
