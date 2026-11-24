# Property JSON (v0.2)

What `fuse.py` writes for one place: every property with its lot, its buildings and what is in its yard.

**Design.** Every source the place has comes first: parcels, building registers, open datasets, OSM. Lidar heights
are measurements. Models fill only what the sources do not give, and every value says where it came from in `src`:
- a dataset: `parcels`, `ma_assessor`, `3dbag`, `bag`, `gwr`, `av`, `swissbuildings3d_faces`, `nrw_lod2`, `bdtopo`,
  `bgt`, `osm`;
- a measurement: `lidar` (heights and trees from the surface model), `lidar+photo` (lot edges);
- a model: `model:<run>` (`model:scene_v1`, `model:lot_v1`, `model:owlv2l`). A second signal that agreed is appended,
  as in `model:owlv2l+water` or `osm+model:owlv2l`.

**Coordinates.** Local metres: x east, y north, origin at `place.origin` (the south-west corner, WGS84).
- Polygons are lists of rings, outer ring first: `[[[x, y], ...], ...]`.
- Lines are `[[x, y], ...]` and points are `[x, y]`.

```json
{
  "schema": "urban_life.property/0.2",
  "place": {"id": "uster_ch", "origin": [47.339, 8.700], "size_m": 2000, "made": "2026-11-24",
            "models": {"scene": "scene_v1", "lot": "lot_v1"},
            "inputs": {"photo": "SWISSIMAGE 10 cm RGB", "elevation": "swissSURFACE3D / swissALTI3D 0.5 m", "footprints": "registers + Overture", "osm": "Overpass 2026-11"}},
  "properties": [
    {
      "id": "uster_ch/p00042",
      "lot": {
        "polygon": [[[x, y], ...]], "area_m2": 612.0, "src": "parcels", "clipped": false,
        "edges": [
          {"line": [[x, y], [x, y]], "kind": "hedge", "height_m": 1.6, "src": "lidar+photo", "neighbour": "uster_ch/p00043"},
          {"line": [[x, y], [x, y]], "kind": "wall", "height_m": null, "src": "av", "neighbour": null},
          {"line": [[x, y], [x, y]], "kind": "none", "height_m": null, "src": "lidar+photo", "neighbour": "uster_ch/p00051"}
        ]
      },
      "buildings": [
        {
          "id": "uster_ch/p00042/b1", "role": "main", "footprint": [[[x, y], ...]], "area_m2": 141.0, "footprint_src": "av",
          "height_m": {"eave": 6.1, "ridge": 10.4, "src": "lidar", "register": 10.9},
          "floors": {"value": 3, "src": "gwr"},
          "roof": {"type": "gable", "src": "swissbuildings3d_faces", "pitch_deg": 38, "ridge_azimuth_deg": 122},
          "year_built": {"value": 1968, "src": "gwr"},
          "use": {"value": "two-family house", "src": "gwr"}
        }
      ],
      "yard": {
        "area_m2": 403.0,
        "cover": {"lawn": 0.41, "planted": 0.12, "tree_canopy": 0.18, "water": 0.02, "paved": 0.22, "bare": 0.05},
        "cover_src": "photo NIR/greenness + lidar",
        "objects": [
          {"id": "uster_ch/p00042/y1", "type": "pool", "src": "av+model:owlv2l", "polygon": [[[x, y], ...]], "area_m2": 32.0},
          {"id": "uster_ch/p00042/y2", "type": "trampoline", "src": "model:owlv2l", "conf": 0.41, "polygon": [[[x, y], ...]], "area_m2": 12.6},
          {"id": "uster_ch/p00042/y3", "type": "tree", "src": "lidar", "point": [x, y], "height_m": 9.5, "crown_m": 6.0}
        ]
      }
    }
  ],
  "unassigned": {"buildings": [], "objects": []}
}
```

**Value lists.**
- **Building `role`** (by size within the lot for now): `main`, `garage`, `shed`, `outbuilding`.
- **Roof `type`:** `flat`, `shed` (mono-pitch), `gable`, `hip`, `half_hip`, `mansard`, `pyramid`, `complex`.
- **Floors** count whole storeys. In the US, a half storey (1.5, 2.5) means an attic or cape storey and sets
  `attic: true`. 3D BAG's storey count includes the attic; it carries a `note` saying so.
- **Lot edge `kind`:** `fence`, `wall`, `hedge` (from a source), `fence_or_wall`, `hedge` (from lidar and photo, which
  cannot tell a fence from a wall), `none`. `neighbour` is the property on the other side, or null for a street or
  open land.
- **Yard object `type`:**
  - polygons: `pool`, `carport`, `trampoline`, `play_set`, `greenhouse`, `deck`, `patio`, `raised_bed`, `hot_tub`,
    `car`;
  - lines: `fence`, `wall`, `hedge` (away from the lot edges);
  - points: `tree`.

  Objects from the detector carry `conf` (its score) and a box polygon for now.
- **Yard `cover`:** shares of the yard (the lot minus its buildings), which sum to 1.

**Hierarchy.**
- A property is a parcel that is lot-sized or holds a building. Where no parcel covers a building, the lot model's
  lot is used (`src: model:lot_v1`).
- A building belongs to the lot that holds most of its footprint.
- A yard object belongs to the lot that holds its centre.
- Anything else goes to `unassigned`.
