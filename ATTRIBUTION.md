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

The start menu's city map is OpenStreetMap's standard raster tiles (tile.openstreetmap.org), shown with the credit
"Map: (c) OpenStreetMap contributors" under the map and the ODbL line on every menu screen. Tiles are fetched with an
identifying User-Agent, at most 16 per city, and cached on disk for good (`<cache>/tiles/`); the committed
`fixtures/city/` (Guelph: tiles, a Nominatim answer and an Overpass extract) is the offline copy used by the menu checks
and is covered by the same licence and credit.

## Audio, art and fonts

Every asset in the game is **self-made**; nothing is downloaded, recorded or copied, so there is nothing
third-party to credit beyond the map data above and the engine.

* **Music and sound effects** (`crates/client/src/synth.rs`): computed in code at start-up from sine waves,
  seeded noise and envelopes. The four adaptive music layers (night bed, tension drone, heartbeat pulse, chase),
  the bin lid, dog bark, cat hiss, sprinkler, screen door, porch-light click, human shouts, stingers and the
  near-miss and caught sounds are all original synthesis. `pest_heist --dump-audio DIR` writes them out as WAV files.
* **Models, textures and colours** (`models.rs`, `world_mesh.rs`, `ui/humans.rs`): generated procedurally from
  primitives; there are no image, mesh or texture files.
* **UI notes** use the font that ships with Bevy's `default_font` feature (Fira Mono, SIL Open Font Licence 1.1,
  bundled by the Bevy engine, MIT/Apache-2.0).
* **Engine and libraries**: Bevy (MIT OR Apache-2.0) and rodio (MIT OR Apache-2.0), used as libraries.
