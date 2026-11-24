# Lot segmentation experiment (prototype)

Can lot lines be predicted where no parcel service exists? This trains one small segmentation model per input
source on places that do have parcels (the Netherlands, France, Massachusetts, New South Wales) and scores each on
whole held-out areas. Findings: [REPORT.md](REPORT.md).

```powershell
python tools/lots/fetch.py all --workers 6
```

```powershell
python tools/lots/labels.py
```

```powershell
python tools/lots/train.py --source photo --name photo_base
```

`runq.py` runs a list of training runs one after another: `python tools/lots/runq.py "name: --source photo --bw 6" ...`.
Data, runs and the HTTP cache live in `%LOCALAPPDATA%\urban_life\lots` (about 25 GB with every area), not in the
repository. A `STOP` file in that folder stops the queue between runs.

| File | What |
|---|---|
| `common.py` | The 24 areas (3 km squares, 0.5 m grid), their local projection, the cached HTTP getter. |
| `fetch.py` | Downloads per area: parcels (labels), aerial photo, elevation (NL, FR), Overture vectors. |
| `labels.py` | Parcels to lot labels (registered onto the building footprints), the photo and elevation registered the same way, vector sources rasterised as inputs. |
| `train.py` | U-Net on a ResNet encoder, trained on crops cut on the GPU; whole-area inference and scoring. |
| `metrics.py` | Probabilities to lot instances, and every score (pixel, boundary, task, instance, blend). |
| `runq.py` | Sequential run queue. |
| `results.py` | The report's tables: per run, per region, metric correlations, dataset figures. |
| `REPORT.md`, `img/` | The experiment report and its example images. |
