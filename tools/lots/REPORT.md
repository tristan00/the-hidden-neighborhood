# Predicting lot lines without parcels: one model per source

**Question.** Where no parcel service exists, can lot lines be predicted from the map data that is available
everywhere? To find out, I trained one small segmentation model per input source (aerial photo, building footprints,
OSM, elevation) on places that do have parcels, and scored each on whole held-out towns.

**Short answer.**
- Yes for detached-house suburbs. In the US, France and Sydney the best single source recovers 55–60% of lots as
  clean instances (panoptic quality 0.55–0.60). Boundary F1 within 1 m is 0.37–0.53.
- Not yet for Dutch row houses. Every 2D source merges 5–6 m wide lots into blocks. Only elevation separates them
  (PQ 0.42 vs ≤ 0.25).
- **Elevation** is the strongest source where it exists (NL and FR only).
- **Photo** is the best general source. **Footprints** are almost as good and transfer best to an unseen region.
- **OSM** is good where OSM mapping is complete and useless where it isn't (Sydney).
- The biggest gain came from how lots are cut apart, not from the network. A distance-to-line output with a peak
  watershed roughly halved merged lots. Larger training crops and a bigger encoder added a little more.

Everything is in `tools/lots/`; how to run it is in [README.md](README.md). The data, models and HTTP cache (22 GB)
are in `%LOCALAPPDATA%\urban_life\lots`. 38 training runs took about 4 GPU hours on the RTX 5090.

## 1. Data

**Areas.** 24 squares of 3 km on a 0.5 m grid (6000 × 6000 px), six per region:
- four for training, one for validation, one for testing;
- every split is a different town, so no test lot shares a neighbourhood with a training lot.

| region | labels from | photo | elevation |
|---|---|---|---|
| Netherlands | PDOK BRK cadastral parcels | PDOK Actueel ortho HR | AHN DSM − DTM (0.5 m) |
| France | IGN Parcellaire Express | IGN BD ORTHO | IGN LiDAR HD MNS − MNT |
| Massachusetts | MassGIS L3 parcels | NAIP (≈0.6 m) | — |
| New South Wales | NSW cadastre (lots only) | NSW imagery | — |

**Inputs.**
- Photos are resampled to 0.5 m.
- Footprints and OSM come from Overture (release 2026-11-18.0):
  - **Footprints:** a single 0/1 building channel.
  - **OSM:** 9 channels: OSM buildings, roads in three classes (major, minor, service), paths, fences and walls,
    hedges, residential land use, green land use.
- Roads and address points were left out (they can't stand alone; see the scope we agreed).

**Test towns.** Breda (NL), Cesson-Sévigné (FR), Shrewsbury MA (US), Figtree NSW (AU).
**Validation towns.** Apeldoorn, Olivet, Chelmsford, Lambton.

| region | split | km² | 128 m tiles | lots | median lot m² |
|---|---|---|---|---|---|
| nl | train | 36 | 2197 | 32,286 | 167 |
| nl | val / test | 9 / 9 | 549 / 549 | 6,577 / 4,910 | 189 / 179 |
| fr | train | 36 | 2197 | 29,561 | 398 |
| fr | val / test | 9 / 9 | 549 / 549 | 9,215 / 4,149 | 489 / 554 |
| us | train | 36 | 2197 | 18,720 | 692 |
| us | val / test | 9 / 9 | 549 / 549 | 2,125 / 2,727 | 1827 / 1280 |
| au | train | 36 | 2197 | 22,896 | 632 |
| au | val / test | 9 / 9 | 549 / 549 | 6,549 / 5,645 | 536 / 644 |

**Size.** In total: 144 km² of training area (about 8,800 tiles of 128 m, 103k lots), 24k validation lots and 17k
test lots. The test set is whole towns rather than tiles, so every region is scored on thousands of lots.

**Labels.**
- **What counts as a lot:** a parcel of 60–5000 m² that is not road-shaped (compactness 4πA/P² ≥ 0.12). In NSW only
  standard lots count.
- **Classes:** not a lot, lot interior, lot line (2 px either side), ignore.
- **Stacked parcels are ignored:** places where the largest-first and smallest-first rasterisations disagree
  (strata, overlapping parcels), after a 5 × 5 morphological opening so shared lines aren't caught.

**Registration.**
- Parcels are shifted (±3 m) onto the Overture footprints, choosing the shift that puts the fewest lot lines inside
  buildings.
- The photo is shifted (±4 m) so its edges best follow footprint outlines.
- The nDSM is shifted (±4 m) so the most of each footprint is above 2.5 m.

Without registration, NSW was off by several metres and lines fell through houses.

## 2. Model and how lots are cut out

**Network.**
- A U-Net on a torchvision ResNet encoder, ImageNet-pretrained. The first conv is adapted for 1- or 9-channel
  inputs.
- An extra full-resolution branch keeps thin lines sharp.
- Three-class output, plus a regression head for the distance to the nearest lot line (capped at 10 m).

**Training.**
- All training areas sit on the GPU, and each step cuts random crops (at least a quarter lot, under a fifth
  ignore).
- Augmentation: rotation and flips, plus brightness and contrast jitter on photos.
- Loss: cross-entropy (lot lines weighted ×3) plus smooth-L1 on the distance.
- AdamW, OneCycle, bf16, 20 epochs.
- Each run trains on 655 M pixels: 10k crops of 256 px, or 2.5k crops of 512 px.
- Training takes 4.5–7 minutes; scoring 8 whole towns takes about 1–2 more.

**Inference.** 512 px windows with 128 px overlap, tapered blending, and flip test-time augmentation.

**From pixels to lots.**
- **Without the distance head:** cores are lot pixels whose line probability is under a threshold tuned on the
  validation towns; every other lot pixel joins the nearest core.
- **With the distance head:** a watershed on the smoothed predicted distance, seeded at its peaks at least 0.6 m
  high (`h_maxima`). A 5 m row-house lot and a 30 m suburban lot each get one peak.
- **Oracle check:** feeding the true distance and classes through this step reproduces the parcels at PQ 0.97, so the
  instance step itself costs little.

## 3. Metrics

All metrics are computed per whole test town, with ignore pixels and a 10 m border left out.

| family | metric | what it says |
|---|---|---|
| pixel | lot IoU, line IoU, mIoU | lot vs not-a-lot mask; line pixels; 3-class mean |
| boundary | BF1 1 m, BF1 2 m | F1 of predicted lot lines within 1 / 2 m of a true line (both directions) |
| task | shared F1 1 m | the same for lines between two lots only: where fences and hedges stand |
| task | area err, merged, split | median relative area error; share of lots fused with a neighbour or cut in pieces |
| instance | PQ (= SQ × RQ), found @0.75 | panoptic quality at IoU > 0.5; share of lots recovered at IoU > 0.75 |
| blend | **score** = mean(PQ, BF1 1 m, shared F1 1 m) | one number for model choice |

How the metrics relate, over all 94 (run, test town) pairs:

| | score | PQ | RQ | SQ | BF1 1m | shared F1 | lot IoU | line IoU | merged |
|---|---|---|---|---|---|---|---|---|---|
| score | 1 | +0.89 | +0.85 | +0.74 | +0.93 | +0.90 | +0.21 | +0.72 | −0.63 |
| PQ | | 1 | +0.99 | +0.64 | +0.68 | +0.62 | +0.42 | +0.42 | −0.81 |
| BF1 1m | | | | | 1 | +0.94 | +0.10 | +0.86 | −0.38 |
| lot IoU | | | | | | −0.08 | 1 | −0.26 | −0.31 |

What this shows:
- **Pixel metrics are misleading for this task.** Lot IoU barely tracks instance quality (+0.42 with PQ, −0.08 with
  shared-line F1). For example, 512 px crops raised the photo model's lot IoU from 0.51 to 0.67 but its PQ only from
  0.42 to 0.44.
- **PQ is almost entirely recognition (RQ, r = 0.99), and RQ is driven by merges (r = −0.85).** SQ sits at 0.70–0.80
  in every run. Lots that are found are found well; the failure is neighbours fused together. Reporting `merged`
  next to PQ explains most of the score.
- **Line IoU tracks BF1 1 m closely (+0.86).** It is a cheap per-epoch proxy for line quality.
- **The blend works as intended.** It correlates ≥ 0.89 with each of its parts and 0.91 with found @0.75, and it
  rewards both instance recovery and line placement. Recommendation: choose models on `score`; report PQ, merged
  and shared F1 beside it.

## 4. Results per source

These are test-town means. NL and FR are the only regions with elevation, so elevation is averaged over two towns
and the others over four. Train s is training time in seconds.

| source | best run | score | PQ | BF1 1m | shared F1 | lot IoU | merged | train s |
|---|---|---|---|---|---|---|---|---|
| elevation (NL, FR) | crop 512 | **0.49** | **0.47** | 0.48 | 0.51 | 0.56 | 0.19 | 267 |
| photo | crop 512, ResNet-50 | 0.41 | 0.44 | 0.40 | 0.38 | 0.66 | 0.18 | 409 |
| footprints | crop 512, ResNet-50 | 0.38 | 0.43 | 0.35 | 0.36 | 0.65 | 0.21 | 409 |
| OSM | crop 512, ResNet-50 | 0.35 | 0.33 | 0.37 | 0.33 | 0.68 | 0.43 | 337 |

Per test town (score / PQ / merged), best run of each source:

| source | Breda NL | Cesson-Sévigné FR | Shrewsbury US | Figtree AU |
|---|---|---|---|---|
| elevation | **0.48 / 0.42** / 0.23 | 0.50 / 0.53 / 0.15 | — | — |
| photo | 0.35 / 0.25 / 0.47 | **0.57 / 0.59** / 0.16 | 0.43 / 0.57 / 0.05 | 0.28 / 0.37 / 0.05 |
| footprints | 0.30 / 0.18 / 0.57 | 0.42 / 0.46 / 0.19 | 0.38 / 0.54 / 0.04 | **0.43 / 0.55** / 0.04 |
| OSM | 0.30 / 0.17 / 0.61 | 0.49 / 0.52 / 0.20 | **0.45 / 0.58** / 0.03 | 0.14 / 0.05 / 0.89 |

**Elevation.**
- The only source that splits Dutch row houses. The nDSM shows each house's roof step and the garden walls between
  back gardens.
- On NL and FR together it beats the photo (0.49 vs 0.46 on the same two towns); nearly all of the gap is Breda.
- It exists only where a national lidar programme is open in bulk (AHN, IGN LiDAR HD). That is why NL and FR are
  its only regions here.

**Photo.**
- Best of the sources available everywhere, and best in France.
- In Figtree it scores well below footprints (0.28 vs 0.43). The Figtree test photo came from the NSW MapServer
  export, but three of the four Sydney training photos came from the NSW tile cache. It also needed a 4 m
  registration shift. That score is partly a source mismatch, not just the model.

**Footprints.**
- Close to the photo everywhere except France, and best in Sydney.
- Lot lines mostly run between houses, so footprint spacing and orientation alone place them well in detached
  suburbs.
- It can't see anything that has no building: rear lines, empty lots, gardens.

**OSM.**
- Matches the photo in the US (0.45 vs 0.43) and is close in France (0.49 vs 0.57), where OSM is mapped in detail.
- In Figtree, OSM buildings cover 1.5% of the area against Overture's 14%. The model then sees blocks without
  houses and merges 89% of lots.
- Its quality follows OSM mapping completeness, which varies by town and isn't known in advance.

**US lots.** They are large (median 1280 m² in the test town) and wooded. PQ is high (0.54–0.58: few merges), but
lines are placed less precisely (BF1 1 m ≈ 0.35–0.40) because rear lines run through tree canopy.

### Examples

In each image the parcel lines are green on the left; on the right the predicted lot lines are red and predicted
not-a-lot is darkened. Each is the 400 m window of its test town with the most lots.

Breda: photo (merges row houses into blocks) vs elevation (splits them):

![photo Breda](img/photo_nl_breda.jpg)
![elevation Breda](img/elevation_nl_breda.jpg)

Cesson-Sévigné, photo:
![photo Cesson-Sévigné](img/photo_fr_cesson_sevigne.jpg)

Shrewsbury, photo:
![photo Shrewsbury](img/photo_us_shrewsbury.jpg)

Figtree: footprints vs OSM (sparse OSM buildings → merged blocks):

![footprints Figtree](img/footprints_au_figtree.jpg)
![OSM Figtree](img/osm_au_figtree.jpg)

## 5. What made it better

Mean test score; each row changes one thing from the base run (256 px crops, ResNet-34, ImageNet weights, distance
head, 20 epochs).

| change | photo | footprints | OSM | elevation |
|---|---|---|---|---|
| base | 0.36 | 0.36 | 0.32 | 0.44 |
| without distance head (boundary-threshold cores) | 0.34 | 0.32 | 0.25 | 0.47 |
| without ImageNet weights | 0.33 | | | |
| ResNet-50 | 0.40 | 0.37 | 0.34 | 0.46 |
| 512 px crops (same pixels per epoch) | 0.40 | 0.38 | 0.34 | **0.49** |
| 512 px + ResNet-50 | **0.41** | 0.38 | **0.35** | |
| 512 px, without distance head | | | | 0.47 |
| 40 epochs | | | | 0.45 |

What helped:
- **Distance head with peak watershed.** The single largest fix.
  - Thresholding line probability gives diffuse, broken lines, so neighbours leak into each other. In the first pilot
    82% of lots were merged and PQ was 0.12.
  - Predicting how far each pixel is from its lot line, then seeding one region per distance peak, cut merges to
    0.20 (photo) and 0.21 (footprints), against 0.39 and 0.47 without it.
  - For OSM it is worth +0.07 score.
  - Elevation is the exception. Its line probability is already sharp (roof steps), so the plain threshold works as
    well (0.47 vs 0.44 at 256 px). At 512 px the order reverses (0.47 vs 0.49), so for elevation the choice doesn't
    matter.
- **Context (512 px crops = 256 m).** The biggest gain for the lot vs not-a-lot mask (lot IoU +0.15–0.21 for every
  source), because the network sees whole blocks with streets around them. Instance gains are smaller: score
  +0.02–0.05.
- **ImageNet pretraining** helps the photo model (0.36 vs 0.33).
- **ResNet-50.** Helps at 256 px (photo +0.04), but adds only about 0.01 on top of 512 px crops. Treat that as noise.

What didn't help:
- **Longer training:** 40 epochs scored 0.45 vs 0.44 at 20, for twice the time.

**Noise.** Each configuration was trained once (seed 0), and each region has one test town. Differences of about
0.01–0.02 between variants aren't meaningful.

## 6. Transfer to an unseen region

Train on three regions, test on the fourth. All runs use 512 px crops and ResNet-34. "In" is the matching
all-region run tested on the same town. Elevation can only be held out by training on the other single region (one
quarter of the data), so its drop is not comparable.

| source | Breda NL | Cesson-Sévigné FR | Shrewsbury US | Figtree AU |
|---|---|---|---|---|
| photo: in → out (score) | 0.34 → 0.22 | 0.56 → 0.50 | 0.43 → 0.24 | 0.28 → 0.28 |
| photo PQ | 0.24 → 0.11 | 0.59 → 0.50 | 0.58 → 0.27 | 0.37 → 0.34 |
| footprints (score) | 0.26 → 0.21 | 0.42 → 0.39 | 0.39 → 0.30 | 0.43 → 0.40 |
| footprints PQ | 0.13 → 0.09 | 0.46 → 0.42 | 0.55 → 0.39 | 0.55 → 0.49 |
| OSM (score) | 0.27 → 0.23 | 0.48 → 0.46 | 0.46 → 0.39 | 0.14 → 0.02 |
| elevation (score, 1 region) | 0.48 → 0.27 | 0.50 → 0.21 | — | — |

What this shows:
- **Footprints transfer best:** −0.03 to −0.09 score. Overture footprints look the same everywhere, so nothing about
  the input is regional.
- **The photo transfers unevenly.**
  - Fine into France and Sydney.
  - Halves in the US. US imagery is NAIP (coarser, different season and colour), and the held-out model no longer
    calls large wooded US lots "lots" (lot IoU 0.77 → 0.45).
  - A new region's imagery needs some local training data, or at least colour normalisation.
- **France is the easiest region to generalise to.** Its mix of detached houses and terraces sits between the
  others.
- **The Netherlands is the hardest.** Without Dutch training data, merges rise to 0.6–0.7.
- **Holding out Sydney kills the OSM model (0.02).** It never saw sparse OSM buildings in training. In regions with
  incomplete OSM, the OSM expert should not be trusted.

## 7. Failure modes and label caveats

- **Row houses (NL).** 5–6 m lots, lines that are party walls and narrow garden fences. Barely visible at 0.5 m from
  above; only the nDSM shows them. Photo and footprint models outline the block correctly and then cut it into
  irregular pieces (see the Breda images).
- **Large parcels count as not a lot.** Parcels over 5000 m² (industrial sites, apartment estates, schools) are
  labelled not-a-lot. Models still draw lots on business parks and apartment blocks, and these count as false
  positives. In Breda's industrial centre and Cesson-Sévigné's apartment estates the "errors" are mostly this.
  Marking such parcels as ignore would score that better, but would also teach less about where lots stop.
- **French copropriétés and NSW strata.** One parcel holds many dwellings, so the label is one large lot where the
  photo shows several houses. Those over 5000 m² fall in the caveat above.
- **Dutch gardens.** A back garden is sometimes a separate cadastral parcel from its house, so the true answer has an
  extra line no source can see.
- **Mixed photo sources (AU)** and **OSM completeness:** see sections 4 and 6.
- **One test town per region.** Each has 2.7k–5.6k lots, which is plenty for the metrics, but a single town's
  character (Breda's industry, Figtree's photo source) shows in the per-region numbers. More test towns per region
  would give more confidence in regional differences.

## 8. Future work

- **Combine sources** (out of scope here). Combine the experts by vote or rule, or train multi-input models.
  - Photo + footprints is the obvious pair everywhere.
  - Elevation + photo where lidar exists.
  - The per-region tables suggest which expert to trust where: elevation for row houses, footprints when OSM is
    sparse, photo in France.
- **More regions and towns.** The map generator's other parcel layers (more US states and counties, QLD, Ontario
  cities) can be added as areas without code changes beyond `AREAS` and `PARCELS`. Two or three test towns per
  region would make the regional numbers firmer.
- **England.** INSPIRE index polygons are open in bulk per council and would fit the same pipeline.
- **Address points.** Excluded for now because they can't stand alone. Their natural use is as instance seeds (one
  lot per address) in a combined model, which targets the merge failure directly.
- **Row houses.** Try 0.25 m inputs for the photo in dense areas, or a row-specific post-step that splits a block
  at regular widths along footprint party walls.
- **Repeat seeds** for the leading configurations, to put error bars on the 0.01–0.03 differences.
- **Use in the map generator.** Run the chosen expert per area and feed its lots to `synth_lots` where parcels are
  missing.

## Reproducing

Data, labels and inputs:

```powershell
python tools/lots/fetch.py all --workers 6
```

```powershell
python tools/lots/labels.py
```

One model:

```powershell
python tools/lots/train.py --source photo --name photo_c512r50 --crop 512 --bs 8 --tiles 2500 --enc resnet50 --epochs 20
```

Hold out a region:

```powershell
python tools/lots/train.py --source footprints --name xr_footprints_nonl --crop 512 --bs 8 --tiles 2500 --epochs 20 --train-regions fr,us,au --test-regions nl
```

The tables in this report:

```powershell
python tools/lots/results.py
```

```powershell
python tools/lots/results.py --regions
```

```powershell
python tools/lots/results.py --stats
```
