# The area schema (`urban_life.area/1`)

An `Area` describes a real square of the world as far as the world's data shows it. `area_describer` writes one
from a location and a size; `mapgen` makes a game map from one. It is plain JSON: store it, diff it, score it against
other data, or hand-edit it before gamifying. The types are in `crates/area/src/lib.rs`.

## What a value means

- Every value is a fact about the place, never a guess made for play. What no source shows is `null`.
- `known` says which surveys covered the place, and so what an empty list means:
  - `lot_lines`: lot lines come from a parcel register (a lot with `surveyed: false` was estimated from the streets
    and buildings);
  - `yards`: an aerial photo showed the yards, so a yard with no features has none;
  - `elevation`: `raster`, `cloud` or `dense_cloud`. With a dense cloud, a lot side with no barrier has none;
  - `fixtures`: kinds of street furniture a city records in full (street lights, hydrants).
- No value says where it came from: that is the describer's business.

**Units.**
- Metres east (x) and north (y) of the square's south-west corner. Heights are metres above the ground; bearings
  are degrees clockwise from north.
- An outline is a closed ring without its closing point; a line is a list of points; a point is `[x, y]`.

## Shape

```json
{
  "schema": "urban_life.area/1",
  "place": {"lat": 42.444, "lon": -71.228, "size_m": 800.0, "region": "na_east", "country": "US", "attribution": "..."},
  "known": {"lot_lines": true, "yards": true, "elevation": "dense_cloud", "fixtures": []},
  "streets": [{"kind": "road", "line": [[659.7, 44.4], ...], "width_m": 13.5, "verge_m": 0.0, "sidewalk_m": 0.0,
               "sidewalk_sides": "both", "lit": null, "paved": true, "deck_m": 0.0}],
  "ground": [{"kind": "wood", "outline": [...]}],
  "properties": [
    {
      "id": "p6",
      "lot": {
        "boundary": [[569.77, 0.0], [530.56, 0.0], ...], "area_m2": 830.88, "surveyed": true, "residential": true,
        "sides": [
          {"line": [[530.56, 0.0], [526.46, 16.58]], "barrier": null, "canopy": 0.41},
          {"line": [[526.46, 16.58], [529.58, 17.36]], "barrier": {"kind": "fence", "height_m": 2.02}, "canopy": 0.89}
        ]
      },
      "buildings": [
        {"id": "b135", "kind": "house", "footprint": [...], "eaves_m": 5.81, "ridge_m": 9.47, "storeys": 2.0,
         "roof": {"shape": "hip", "ridge_bearing_deg": 165.8, "material": "other"}, "wall": null, "year_built": 1956},
        {"id": "b421", "kind": "garage", "footprint": [...], "eaves_m": null, "ridge_m": null, "storeys": null,
         "roof": {"shape": null, "ridge_bearing_deg": null, "material": null}, "wall": null, "year_built": null}
      ],
      "yard": {
        "features": [{"kind": "patio", "outline": [...], "height_m": null}, {"kind": "garden_bed", "outline": [...], "height_m": null}],
        "barriers": [{"kind": "fence", "line": [...], "height_m": 2.02, "material": null}],
        "trees": [{"position": [535.25, 17.25], "height_m": 6.37, "crown_radius_m": 3.48}]
      }
    }
  ],
  "buildings": [],
  "barriers": [],
  "trees": [{"position": [312.0, 640.5], "height_m": 14.2, "crown_radius_m": 4.0}],
  "fixtures": [],
  "businesses": [{"building": "b12", "name": "...", "brand": "...", "brand_wikidata": "Q...", "category": "supermarket",
                  "hours": [[420, 1320], [420, 1320], [420, 1320], [420, 1320], [420, 1320], [480, 1320], [480, 1200]]}]
}
```

## Fields

**Streets.**
- `kind`: `road`, `service` (parking aisles, private access), `alley`, `path` or `rail`.
- `width_m`: kerb to kerb.
- `verge_m` and `sidewalk_m` where a photo or the map measured them (0 = none). `sidewalk_sides` says which side
  of the line's direction has the sidewalk.
- `deck_m`: a bridge deck's height.
- `name`: the street's name as OpenStreetMap gives it (`"Massachusetts Avenue"`, `"Utrechtseweg"`), left out for an
  unnamed way.

**Ground.** `park`, `water`, `field` (orchards, vineyards, farmland), `wood`, `paved` (car parks, paved yards),
`garden` (garden ground outside any lot).

**Properties.** A lot and what stands on it.
- **Lot `sides`:** the boundary as runs with the same barrier and tree cover.
  - `barrier`: what a point cloud measured standing on the line (`fence` or `hedge`, with its height).
  - `canopy`: the share of the line under trees in the photo.
- **Buildings,** largest first:
  - `kind`: `house`, `terrace` (a row house or a semi), `apartments`, `shop`, `school`, `restaurant`, `shed`,
    `garage` or `other`;
  - `eaves_m` and `ridge_m`: measured heights;
  - `storeys`: from a register, an assessor or the measured eave;
  - `roof.shape`: `flat`, `gable`, `hip`, `shed`, `half_hip`, `mansard`, `pyramid` or `complex`;
  - `roof.material`: `clay_tile`, `metal`, or `other` (seen, and neither);
  - `roof.colour`: `[r, g, b]` (sRGB 0-255), the median colour of the roof's pixels in the aerial photo, where the
    photo saw it (omitted otherwise);
  - `wall`: `brick`, `stone`, `concrete`, `glass`, `metal`, `wood` or `plaster`.
- **Yard:**
  - `features`, with a `height_m` where measured: `pool`, `hot_tub`, `patio`, `driveway`, `deck`, `raised_bed`,
    `garden_bed`, `trampoline`, `play_set`, `woodpile`, `car`, `porch`, `greenhouse`, `shrub`;
  - `barriers`: fences, walls and hedges on the lot or its line (`material`: `wood`, `metal`, `chain_link`,
    `brick` or `stone` where known);
  - `trees`: one per crown.

**Outside any property.** `buildings`, `barriers` and `trees` (street and park trees).

**The street.**
- `fixtures`: street furniture at points. `street_light` and `hydrant` where a city records them (complete for the
  kinds `known.fixtures` lists); `stop_sign`, `give_way`, `traffic_signals` and `crossing` (marked crossings only)
  where OpenStreetMap has them mapped, never complete, so never listed in `known.fixtures`.
- `businesses`: the business in a building (`building` is its id), with brand, category and weekly hours where
  known; `brand` and `brand_wikidata` come from the place source, else from matching the name to a known chain (the
  Name Suggestion Index, then Wikidata chains, see the README); `brand_colour` (`[r, g, b]`, omitted when unknown) is the brand's main colour, taken from the brand's logo
  on Wikimedia Commons (Wikidata `P154`): the most common saturated colour of a 96 px thumbnail, else its most common
  dark colour.
