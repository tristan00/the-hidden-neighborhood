# Property JSON (urban_life.property/1.0)

`final.py` writes one file per place, `DATA/properties/<place>.json`. Each property is described as a thing:
- a lot with its boundary and what stands on it;
- its main buildings and outbuildings;
- a yard with its surfaces and features.

The file says nothing about how a value was found (registers, lidar, models). That record is kept in the working file,
described at the end.

**Units.**
- Coordinates are metres east (x) and north (y) of `place.origin`, the place's south-west corner (WGS84).
- Areas are m², heights are metres above the ground, and bearings are degrees clockwise from north.
- An outline is one closed ring `[[x, y], ...]`; a line is `[[x, y], ...]`; a position is `[x, y]`.
- Every list is present, even when empty. A value that is not known is `null` or left out (as `year_built` and `use`).

```json
{
  "schema": "urban_life.property/1.0",
  "place": {"id": "needham_us", "origin": {"lat": 42.274, "lon": -71.2521}, "size_m": 2000,
            "units": "metres east (x) and north (y) of origin; areas m2; angles degrees clockwise from north", "made": "2026-11-24"},
  "properties": [
    {
      "id": "p00057",
      "lot": {
        "boundary": [[302.66, 1166.38], ...],
        "area_m2": 1087.0,
        "street_frontage_m": 24.7,
        "edge_of_map": false,
        "sides": [
          {"faces": "street", "length_m": 24.7, "line": [[302.41, 1166.08], ...], "barrier": null},
          {"faces": "neighbour", "neighbour": "p00058", "length_m": 12.2, "line": [...], "barrier": {"type": "fence_or_wall", "height_m": 2.0}},
          {"faces": "neighbour", "neighbour": "p00058", "length_m": 8.1, "line": [...], "barrier": null}
        ]
      },
      "buildings": {
        "main": [
          {"id": "b1", "footprint": [...], "area_m2": 185.3, "height_m": {"eaves": 6.1, "ridge": 10.4}, "storeys": 2.5, "attic": true,
           "roof": {"shape": "complex", "pitch_deg": 37, "ridge_bearing_deg": 35}, "year_built": 2011, "use": "single_family"}
        ],
        "outbuildings": [
          {"id": "b2", "kind": "garage", "footprint": [...], "area_m2": 31.6, "height_m": {"eaves": 2.4, "ridge": 4.1}, "storeys": 1,
           "roof": {"shape": "gable", "pitch_deg": 30, "ridge_bearing_deg": 120}}
        ]
      },
      "yard": {
        "area_m2": 873.3,
        "surface_m2": {"lawn": 354.6, "planting": 57.6, "tree_cover": 366.8, "paving": 94.3, "water": 0.0, "bare": 0.0},
        "driveway": {"area_m2": 29.9, "parts": [[[297.5, 1165.9], ...]]},
        "patios": [{"outline": [...], "area_m2": 6.4}],
        "decks": [],
        "pools": [],
        "hot_tubs": [],
        "play": {"trampolines": [], "play_sets": []},
        "garden": {"raised_beds": [], "greenhouses": []},
        "carports": [],
        "inner_barriers": [{"type": "hedge", "line": [...], "length_m": 6.0}],
        "trees": [{"position": [289.5, 1175.1], "height_m": 5.0, "crown_m": 4.1}],
        "parked_cars": 0
      }
    }
  ]
}
```

## Fields

**Property `id`.** Unique within the place: `p` and a number.

**Lot.**
- **`boundary`:** the parcel's outline.
- **`street_frontage_m`:** the length of the sides that face a street.
- **`edge_of_map`:** true when the lot runs past the 2 km square, so it is cut.
- **`sides`:** the boundary in runs. A run is a stretch with the same neighbour and the same barrier.
  - **`faces`:**
    - `street`: no property on the other side, and a road within 15 m;
    - `neighbour`: another property, named in `neighbour`;
    - `open`: anything else (park, field, water).
  - **`barrier`:** `null` when nothing stands on the line. Otherwise `type` and `height_m`. The type is `fence`, `wall`
    or `hedge`, or `fence_or_wall` where the kind of a raised line is not known. The search for a barrier reaches
    1.6 m either side of the parcel line, because parcel lines are often off the real fence.

**Buildings.**
- **`main`:** the house, or houses, apartment blocks and other main buildings, largest first.
- **`outbuildings`:** each with a `kind`: `garage`, `carport`, `shed` or `other`.
- **Each building:**
  - `footprint`, `area_m2`;
  - `height_m`: `eaves` (where the roof starts, the 25th percentile of the roof's height) and `ridge` (its top);
  - `storeys`: whole storeys. In the US, a half storey (1.5, 2.5) is an attic or cape storey and sets
    `attic: true`. In the Netherlands it counts the attic as a storey;
  - `roof`:
    - `shape`: `flat`, `shed` (mono-pitch), `gable`, `hip`, `half_hip`, `mansard`, `pyramid` or `complex`;
    - `pitch_deg`: the slope of its sloped parts, 0 when flat;
    - `ridge_bearing_deg`: the main ridge's direction, 0–180, or `null` when flat;
  - **optional fields:**
    - `year_built`;
    - `use`: `single_family`, `two_family`, `multi_family`, `residential`, `mixed`, `commercial`, `industrial`,
      `public`, `agricultural`, `parking` or `accessory`.

**Yard.** The lot minus its buildings.
- **`surface_m2`:** what the ground is, summing to the yard area:
  - `lawn` (low vegetation and dormant lawn) and `planting` (beds and shrubs up to 2 m);
  - `tree_cover` (anything over 2 m that is not a building: crowns, also leafless);
  - `paving`, `water` and `bare`.
- **`driveway`:** paving that reaches the street, as one or more parts with their total area, or `null`.
- **Features with an outline and an area:**
  - `patios` (paving at the house);
  - `decks` (a raised platform at the house);
  - `pools` and `hot_tubs` (pools of 8 m² or less);
  - `play.trampolines` and `play.play_sets`;
  - `garden.raised_beds` and `garden.greenhouses`;
  - `carports` (open roofs mapped as yard structures; a carport that is a building is an outbuilding of kind
    `carport`).
- **`inner_barriers`:** fences, walls and hedges inside the lot, not on its boundary.
- **`trees`:** one per crown, with its height and crown width.
- **`parked_cars`:** cars standing on the lot in the photo.

## The working file (provenance)

`fuse.py` writes `DATA/out/<place>.json` before `final.py` reshapes it. It is for scoring and debugging, not for use.
Every value there carries:
- **`src`:** a register or dataset (`gwr`, `3dbag`, `nrw_lod2`, `av`, `bgt`, `osm`, `overture`, `cosia`, `parcels`),
  `lidar`, a model (`model:<run>`), or a rule (`rule:...`), joined with `+` where several agree;
- **`conf`:** for model values, the model's score.

`DATA/out/agreement.json` counts how often the models agree with the sources where both exist.
