# Plan (user, 2026-11-30)

Order is fixed. A stage starts only when the one before it is done properly.

Goal: a described place matches reality and the generated map is a cohesive neighbourhood. The sim's look is good enough.
The project is exploratory: licences block nothing. Never delete data, models, checkpoints or features without the user's yes.
Places the user tests (TEST_PLACES in pick_test_places.py, and any address the user names) are never used to build or tune.
A source or model counts only when its values are measured in the finished map (reality.py, survival.py).
Any score above 50% is suspect until checked (user, 2026-11-30): state it per county, beside the score of guessing the
commonest answer, one match per object at half overlap, false finds on unlabelled ground counted, and where possible
against a source the model never saw. tools/yard/audit.py and tools/roofs.py do this.

1. **Detection from sharp aerial photos.** Serious computer vision: decks, sheds, driveways, raised beds, bushes, lawns,
   garages, patios, pools, fences, trees and so on. Scored per object on places never trained on, then carried to the map.
2. **Predictive models.** Where detailed photos or assessor records give labels, learn to predict those objects and
   attributes from the data every place has, and use that where the detail is missing.
3. **New photo places.** A new sample with good picture coverage (parks, backs of houses, other angles). Describe, generate,
   run around the properties in the sandbox, and judge each for accuracy against the pictures and for cohesion.

## Stage 1 targets

Each is detected only where a source labels it. `labels` names the survey used to train and score it.

| target | labels | output |
|---|---|---|
| house outline, wings | Cape Cod, Fairfax, Connecticut, King buildings | area |
| building height, storeys | Fairfax TOP/GROUND_ELEV, records, LiDAR | number |
| roof surface: every face, ridge, hip, valley, wing, dormer and drop | LiDAR planes; checked against published 3D models | 3D faces |
| house style: colonial, ranch, cape, split level, raised ranch, bungalow ... | Connecticut, MassGIS, Fairfax records | class |
| roof cover, wall material | Connecticut, Fairfax records | class |
| solar installation | Cape Cod | area |
| garage, shed | Arlington Heights, Cambridge outbuildings; small buildings on home lots elsewhere | area |
| driveway and its surface; parking lot, parking space | Cape Cod, Fairfax, Connecticut, King | area |
| walkway, sidewalk and its surface | Cape Cod, Fairfax, Connecticut, King | area |
| deck, patio, steps | Cape Cod, Fairfax, King | area |
| pool, in and above ground | Cape Cod, Fairfax, Connecticut, King | area |
| lawn, shrub, planting strip, tree canopy, grassland, sand, bare | Cape Cod, King | area |
| tree | Cape Cod points | point |
| fence, hedge, retaining wall, stone wall, other wall, guardrail | Cape Cod, Easton | line |
| street edge, curb, curb cut, median, crosswalk and road paint | Cape Cod | line, area |
| utility pole, street light, sign, flag pole, signal, hydrant, bollard, bench, post box, utility box | Cape Cod points | point |
| storm inlet, manhole, culvert, open drain | Cape Cod points and lines | point, line |
| pond, marsh, stream, cranberry bog, dock, seawall | Cape Cod | area, line |
| raised bed, trampoline, play set, hot tub, car | none surveyed: labelled by looking at photos | area |

A point target smaller than about three pixels in the photo (sign, hydrant, bollard, post box) may not be visible; its score
decides whether it is kept.
