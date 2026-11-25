# Property predictor (prototype)

**Goal:** one hierarchical JSON per place (`DATA/properties/<place>.json`, [SCHEMA.md](SCHEMA.md)) that ties every property to its lot, its
buildings (floors, roof type, heights, year, use) and its yard (cover, pools, trampolines, sheds, play sets, lot-line
fences and hedges, trees, ...). Findings so far: [REPORT.md](REPORT.md).

**Approach:**
- every source a place has comes first (parcels, registers, OSM, lidar measurements);
- models and rules fill only what the sources don't map;
- every value names its source.

This is separate from map generation (`crates/mapgen`) and changes nothing there.

## Places

Five 2 km squares, chosen for their data sources: each has a photo of 20 cm or finer with near-infrared, lidar or a
surface model, register footprints, OSM holding 90–98% of the buildings, open parcels, and a register of storeys or
roof shapes.

| place | photo | elevation | truth beyond parcels |
|---|---|---|---|
| Needham MA, US | MassGIS 2025 15 cm leaf-off + CIR | USGS 3DEP lidar (EPT) | MassGIS structures, assessor storeys and style |
| Houten, NL | PDOK 8 cm + CIR | AHN 0.5 m | 3D BAG (flat or sloped, storey estimate, heights), BGT carports |
| Uster ZH, CH | SWISSIMAGE 10 cm | swissSURFACE3D, swissALTI3D 0.5 m | AV land cover (pools, walls, paving, gardens), GWR storeys, swissBUILDINGS3D roof faces |
| Münster-Hiltrup, DE | NRW DOP 10 cm + CIR | NRW DOM1, DGM1 | LoD2 roof types and heights, ALKIS buildings |
| Tournefeuille, FR | IGN BD ORTHO 20 cm + IRC | LiDAR HD MNS/MNT 0.5 m | BD TOPO storeys and heights; OSM pools |

**Splits:** the north half of each place is for training, the south-west quadrant for validation, and the
south-east quadrant for testing.

## Pipeline

```powershell
python tools/property/fetch.py all
```

```powershell
python tools/property/registers.py
```

```powershell
python tools/property/truth.py
```

```powershell
python tools/property/inputs.py
```

```powershell
python tools/property/targets.py
```

```powershell
python tools/property/net.py train --task scene --name scene_v1
```

```powershell
python tools/property/net.py train --task lot --name lot_v1 --crop 512
```

```powershell
python tools/property/buildings.py train --scene scene_v1
```

```powershell
python tools/property/detect.py
```

The full-density point clouds (3DEP, AHN5, swissSURFACE3D, NRW, LiDAR HD), and the features and models built on them:

```powershell
python tools/property/clouds.py
```

```powershell
python tools/property/surface.py targets
```

```powershell
python tools/property/net.py train --task surf --name surf_v2
```

```powershell
python tools/property/roofs.py features
```

```powershell
python tools/property/roofs.py train
```

```powershell
python tools/property/structures.py features
```

```powershell
python tools/property/structures.py clip
```

```powershell
python tools/property/structures.py train
```

```powershell
python tools/property/pools.py features
```

```powershell
python tools/property/pools.py train
```

```powershell
python tools/property/edges.py features
```

```powershell
python tools/property/edges.py train
```

```powershell
python tools/property/fuse.py --scene scene_v1 --lot lot_v1
```

```powershell
python tools/property/final.py
```

```powershell
python tools/property/viz.py --place uster_ch --n 4
```

The labeling pass for yard objects that no register has (decks, raised beds, trampolines and so on):

```powershell
python tools/property/label.py sample
```

```powershell
python tools/property/label.py render
```

Then write the labels to `labels/<place>.json`, and build them:

```powershell
python tools/property/label.py build
```

Data, models and outputs are in `%LOCALAPPDATA%\urban_life\property` (`places/`, `runs/`, `labels/`, `out/`).

| File | What |
|---|---|
| `common.py` | The five places, their 0.2 m grid and local metres, the split, the HTTP cache. |
| `fetch.py` | Input sources per place (photo, NIR, elevation, Overture, OSM) and parcels. |
| `registers.py` | Truth registers per place (footprints, storeys, roofs, yard surfaces). |
| `truth.py` | Registers harmonised into lots, buildings (floors, roof type, height) and yard types; roof type from 3-D faces. |
| `inputs.py` | The input stack on the grid (RGB+NIR, nDSM, 12 vector channels), aligned onto the footprints. |
| `align.py` | Offsets between photo, elevation and footprints. |
| `targets.py` | Training targets, with per-place lists of the yard classes each register maps completely. |
| `net.py`, `unet.py` | The multi-source networks: scene (buildings, roof type, yard classes) and ground surface at 0.2 m; lots at 0.4 m. |
| `buildings.py` | Per-building height, shape and roof features; the floors model. |
| `detect.py` | OWLv2-large boxes for yard objects over a whole place, RemoteCLIP second scores for pools. |
| `cues.py` | Hand-made cues from photo, NIR and height (water, huts, glass, wood, paving, round objects). |
| `clouds.py` | Full-density lidar per place, stored by 10 m cell with height above ground; windowed reads. |
| `surface.py` | Ground-surface truth (C-CAP, AV, BGT, CoSIA, OSM) for the surface model, and its scores. |
| `roofs.py` | Roof type from the point cloud (normals, facing vs the long axis, end drop), held out by place. |
| `structures.py` | Building roles (main, garage, carport, shed) from sources, else a classifier (size, height, walls in the cloud, RemoteCLIP). |
| `pools.py` | The pool check: water at ground level (cloud holes, class 9, nDSM, colour) on detector boxes. |
| `fences.py`, `edges.py` | What stands on each lot line: a narrow raised line of points within 1.6 m of it; the old nDSM profile rule; the source-label experiment and its spot-check sheet. |
| `fuse.py` | Sources first, models for the gaps: the working JSON with every value's source (`out/`), and `agreement.json` (models vs sources). |
| `final.py` | The product: the working JSON reshaped into property objects (`properties/`), without provenance. |
| `viz.py` | Spot-check images: a few properties' JSON drawn on the photo. |
| `gold.py`, `bench.py`, `review.py` | Contact-sheet gold set, the vision-model benchmark, per-class spot-check sheets. |
| `export.py`, `score.py` | The first, model-only export and its scores (superseded by `fuse.py`). |
| `label.py` | Segment-and-classify labeling with SAM (superseded by contact sheets and spot checks). |
