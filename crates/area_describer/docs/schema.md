# The area schema (`hidden_neighborhood.area/1`)

An `Area` describes a real square of the world as far as the world's data shows it. `area_describer` writes one
from a location and a size; `mapgen` makes a game map from one. It is plain JSON: store it, diff it, score it against
other data, or hand-edit it before gamifying. The types are in `crates/area/src/lib.rs`.

## What a value means

- Every value is a fact about the place, never a guess made for play. What no source shows is `null`.
- `known` says which surveys covered the place, and so what an empty list means:
  - `lot_lines`: lot lines come from a parcel register (a lot with `surveyed: false` was modelled from the
    photo, heights, buildings and streets);
  - `yards`: an aerial photo showed the yards, so a yard with no features has none;
  - `elevation`: `raster`, `cloud` or `dense_cloud`. With a dense cloud, a lot side with no barrier has none;
  - `fixtures`: kinds of street furniture a register records in full here (street lights, manholes, stop signs);
  - `street_surfaces`: a register drew the carriageways, footways, bays and planting as polygons, so public ground
    with no polygon is not one of them;
  - `public_trees`: a register lists the street and park trees.
- No value says where it came from: that is the describer's business.

**Units.**
- Metres east (x) and north (y) of the square's south-west corner. Heights are metres above the ground; bearings
  are degrees clockwise from north.
- An outline is a closed ring without its closing point; a line is a list of points; a point is `[x, y]`.

## Shape

```json
{
  "schema": "hidden_neighborhood.area/1",
  "place": {"lat": 42.444, "lon": -71.228, "size_m": 800.0, "region": "na_east", "country": "US", "attribution": "..."},
  "known": {"lot_lines": true, "yards": true, "elevation": "dense_cloud", "fixtures": []},
  "streets": [{"kind": "road", "line": [[659.7, 44.4], ...], "width_m": 13.5, "verge_m": 0.0, "sidewalk_m": 0.0,
               "sidewalk_sides": "both", "lit": null, "paved": true, "class": "residential"}],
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
        "trees": [{"position": [535.25, 17.25], "height_m": 6.37, "crown_radius_m": 3.48, "species": "Acer platanoides"}]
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
- `width_m`: kerb to kerb. `width_modelled: true` when the ground model read it from the photo, `sidewalk_modelled: true`
  for verge and sidewalk likewise; both are left out when false.
- `verge_m` and `sidewalk_m` where a photo or the map measured them (0 = none). `sidewalk_sides` says which side
  of the line's direction has the sidewalk.
- `deck_elevation_m`: a bridge deck's height. `bridge`: it is one.
- `kind` is also `steps` (a path of steps; `handrail` where mapped).
- `class`: what the way is for: `motorway`, `arterial`, `collector`, `residential`, `living_street`, `parking_aisle`,
  `pedestrian`, `footway`, `sidewalk`, `crossing`, `cycleway`, `track`, `bridleway`, `tram`, `railway`.
- `surface`: `asphalt`, `concrete`, `paving_stones`, `sett`, `gravel`, `dirt`, `grass`, `sand`, `rubber`,
  `artificial_turf`, `woodchips`, `wood`, `clay`; `sidewalk_surface` the same for its sidewalks.
- `smoothness`: `good`, `intermediate`, `bad`. `speed_limit_kph`, `lanes`, `oneway`, `foot_access`.
- `parking_left`, `parking_right`, `cycle_lane_sides`: as tagged, or as the registered surfaces beside the kerb show.
- `name`: the street's name as OpenStreetMap gives it (`"Massachusetts Avenue"`, `"Utrechtseweg"`), left out for an
  unnamed way.
- `aadt`: observed or modelled annual average daily traffic; `aadt_modelled: true` when filled by `aadt_prior.json`
  (omitted when false).

**Ground.** A polygon with `outline` and `holes`. Two families:
- *use* (what a place is): `park`, `pitch` (`sport`), `playground`, `field`, `wood` (`leaf_type`, `height_m`),
  `garden`, `car_park` (`capacity`). A use may lie over a cover or another use (a pitch in a park).
- *cover* (what is on the ground): `water`, `carriageway`, `footway`, `cycleway`, `parking_bay` (`capacity`),
  `speed_hump`, `platform`, `paved`, `grass`, `planting` (beds), `shrubs`, `bare`. Covers from different sources do not
  overlap. `paved` is paving whose use no source gives (yards, forecourts).

`surface` as for streets; `name` where mapped. A street's line and width say where it runs; its polygons, where a
register or cover raster gives them, say what the ground is.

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
  - `roof.material`: `clay_tile`, `metal`, `slate`, `shingle`, `bitumen`, `wood`, `glass`, `green`, or `other` (seen, and
    none of these);
  - `roof.colour`: `[r, g, b]` (sRGB 0-255), the median colour of the roof's pixels in the aerial photo, where the
    photo saw it (omitted otherwise);
  - `wall`: `brick`, `stone`, `concrete`, `glass`, `metal`, `wood` or `plaster` (the facing);
  - `frame`: `wood`, `masonry`, `concrete`, `steel` or `manufactured` (what carries it, from an assessor or the US
    structure inventory; a wood frame may be faced with anything);
  - `holes`: courtyards; `parts`: parts of it with their own height (`storeys`, `base_m`, `top_m`, `roof`);
  - `entrances` (`position`, `main`), `units`, `basement`, `solar` (panels mapped on it), `purpose` (what it is used as
    where more exact than `kind`: `church`, `library`, `hotel`).
- **Yard:**
  - `features`, with a `height_m` where measured: `pool`, `hot_tub`, `patio`, `driveway`, `deck`, `raised_bed`,
    `garden_bed`, `trampoline`, `play_set`, `woodpile`, `car`, `porch`, `greenhouse`, `shrub`, `canopy` (a canopy on a
    wall);
  - `barriers`: fences, walls and hedges on the lot or its line (`material`: `wood`, `metal`, `chain_link`,
    `brick` or `stone` where known);
  - `trees`: one per crown, with `height_m`, `crown_radius_m`, `trunk_diameter_m`, `species` (botanical name as
    recorded), `genus`, `leaf_type` and `leaf_cycle` where known.
- **Barrier `kind`:** `fence`, `wall`, `retaining_wall`, `guard_rail`, `hedge`.

**Outside any property.** `buildings`, `barriers` and `trees` (street and park trees).

**The street.**
- `fixtures`: one thing at a point, with `height_m`, `direction_deg` (which way it faces), `model` (its type in the
  source's own short word: `swing` for play equipment, `led` for a lamp, `R1` for a sign, `table` for traffic calming)
  and `text` (a sign's legend, a stop's name) where known.
  - street: `street_light`, `utility_pole`, `pole`, `mast`, `hydrant`, `manhole`, `drain` (gully, catch basin),
    `cabinet`, `transformer`, `bollard`, `gate`, `lift_gate`, `cycle_barrier`, `kerb_ramp`, `traffic_calming`,
    `turning_circle`, `mini_roundabout`, `planter`, `camera`;
  - signs and signals: `stop_sign`, `give_way`, `traffic_signals`, `speed_limit`, `speed_zone`, `traffic_sign`,
    `street_name_sign`, `information_board`;
  - crossings: `crossing` (marked) and `unmarked_crossing`, with `crossing.markings` (`marked`, `zebra`, `ladder`,
    `lines`, `dots`), `signals`, `island`, `tactile`, `raised`, `kerb`;
  - furniture: `bench`, `picnic_table`, `waste_bin`, `recycling`, `grit_bin`, `post_box`, `phone_box`, `cycle_stand`,
    `charging_point`, `ticket_machine`, `vending_machine`, `parking_meter`, `drinking_fountain`, `fountain`, `shelter`,
    `bus_stop`, `tram_stop`, `toilets`, `defibrillator`, `artwork`, `memorial`, `flagpole`;
  - play and sport: `play_equipment`, `fitness_equipment`.
- `kerbs`: kerb lines, `kind` `raised`, `lowered` or `flush` where known.
- `wires`: overhead `power` and `telephone` lines.
- `watercourses`: `river`, `canal`, `stream` or `ditch` lines, `culvert` where they run underground. The water one can
  see is `ground` `water`.
- `businesses`: the business in a building (`building` is its id), with brand, category and weekly hours where
  known; `brand` and `brand_wikidata` come from the place source, else from matching the name to a known chain (the
  Name Suggestion Index, then Wikidata chains, see the README); `brand_colour` (`[r, g, b]`, omitted when unknown) is the brand's main colour, taken from the brand's logo
  on Wikimedia Commons (Wikidata `P154`): the most common saturated colour of a 96 px thumbnail, else its most common
  dark colour.

**Area context (observed open datasets or `modelled: true` fallbacks).**
- `demographics`: small-area household statistics (`source`, `size` 1–5+ distribution, `mean_size`, `children`,
  `senior`, `no_car`, `second_car`, `owner_share`, `median_year_built`, `single_family_share`, `modelled`).
- `climate`: NASA POWER 2001–2020 climatology (`source`, `mean_temp_c`, `min_temp_c`, `max_temp_c`, `precip_mm_yr`,
  `humidity_pct`, `frost_months`, `arid`).
- `ecology`: local flora & fauna (`source`, `palm_share`, `evergreen_share`, `tree_genera`, `wildlife` counts for
  the 11 playable mammal species, `modelled`).
- `transit`: list of `TransitLine` (`name`, `mode`: `bus`/`tram`/`rail`/`subway`, `headway_min`, `stops`).
- `civic`: municipal schedules (`source`, `waste_day` 1=Mon..7=Sun).
- `drainage`: US-scoped storm-drain inlet spacing prior (`drain_spacing_m`, `modelled`).
