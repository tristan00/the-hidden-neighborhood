# Attribution

## Map data

Map data © OpenStreetMap contributors (https://www.openstreetmap.org/copyright), available under the
Open Database Licence (ODbL) 1.0 (https://opendatacommons.org/licenses/odbl/1-0/).

The bundled neighbourhood extracts in `crates/mapgen/data/` and everything derived from them
(`MapData`, the preview images in `docs/maps/`) are a Derivative Database / Produced Work of OpenStreetMap
data and remain under the ODbL. The extracts are redistributed unchanged from the services that returned them
(Overpass API, or the OSM API 0.6 `map` call converted to the same JSON shape; see
`docs/maps/PROVENANCE.md`); anyone who adapts them must keep this credit and share alike.

The game shows the credit in-game; every imported map carries it in `MapData::attribution`
(`mapgen::OSM_ATTRIBUTION`).

Overpass queries are made politely: one request per place, cached on disk, bundled for the presets.
