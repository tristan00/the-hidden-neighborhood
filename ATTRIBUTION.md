# Attribution

## Map data

Map data © OpenStreetMap contributors (https://www.openstreetmap.org/copyright), available under the
Open Database Licence (ODbL) 1.0 (https://opendatacommons.org/licenses/odbl/1-0/).

The OSM extracts the describer downloads (kept in the data folder's cache, not in the repository) and everything
derived from them (the stored `area::Area` descriptions, `MapData`, preview images) are a Derivative Database /
Produced Work of OpenStreetMap data and remain under the ODbL. The extracts are kept unchanged as the services
returned them (Overpass API, or the OSM API 0.6 `map` call converted to the same JSON shape; see
`docs/maps/PROVENANCE.md`); anyone who adapts them must keep this credit and share alike.

The game shows the credit in-game; every description carries it in its place's `attribution`
(`area_describer::OSM_ATTRIBUTION`, plus the other sources used), and mapgen copies it into `MapData::attribution`.

Overpass queries are made politely: one request per place, cached on disk.

The start menu's city map is OpenStreetMap's standard raster tiles (tile.openstreetmap.org), shown with the credit
"Map: (c) OpenStreetMap contributors" under the map and the ODbL line on every menu screen. Tiles are fetched with an
identifying User-Agent, at most 16 per city, and cached on disk for good (`<cache>/tiles/`); the committed
`fixtures/city/` (Guelph: tiles, a Nominatim answer and an Overpass extract) is the offline copy used by the menu checks
and is covered by the same licence and credit.

## US map sources (public domain or free to use)

* Aerial photographs: NAIP, USDA Farm Production and Conservation Business Center (public domain), through Microsoft
  Planetary Computer's keyless crop service.
* Aerial photographs, Massachusetts: MassGIS (Bureau of Geographic Information), Commonwealth of Massachusetts EOTSS,
  2025 aerial imagery ("No restrictions apply"; acknowledgement given here and in `MapData::attribution`).
* Elevation point clouds: USGS 3D Elevation Program (3DEP) LiDAR (public domain), from the `usgs-lidar-public` bucket.
* Lot lines and assessor records: MassGIS Property Tax Parcels; Wisconsin Statewide Parcel Map (V12).
* Chain-store points: AllThePlaces (alltheplaces.xyz), released under
  the CC-0 waiver; Overture Maps Foundation places (overturemaps.org), per source CDLA Permissive 2.0 (Meta, Microsoft,
  BrightQuery, Uberall, ...), Apache 2.0 (Foursquare) or CC0 (AllThePlaces), see docs.overturemaps.org/attribution.

The describer's cache keeps saved copies of these (cropped, resampled or thinned).

## Audio, art and fonts

Every asset in the game is **self-made**; nothing is downloaded, recorded or copied, so there is nothing
third-party to credit beyond the map data above and the engine.

* **Music and sound effects** (`crates/client/src/synth.rs`): computed in code at start-up from sine waves,
  seeded noise and envelopes. The four adaptive music layers (night bed, tension drone, heartbeat pulse, chase),
  the bin lid, dog bark, cat hiss, sprinkler, screen door, porch-light click, human shouts, stingers and the
  near-miss and caught sounds are all original synthesis. `urban_life --dump-audio DIR` writes them out as WAV files.
* **Models, textures and colours** (`models.rs`, `world_mesh.rs`, `ui/humans.rs`): generated procedurally from
  primitives; there are no image, mesh or texture files.
* **UI notes** use the font that ships with Bevy's `default_font` feature (Fira Mono, SIL Open Font Licence 1.1,
  bundled by the Bevy engine, MIT/Apache-2.0).
* **Shop signs** (`signs.rs`) are lettered at start-up with the computer's own system fonts (a bold sans and a bold
  serif, read from the system font folder, never shipped); where it has none, with a copy of that same Fira Mono
  (`crates/client/src/fonts/FiraMono-subset.ttf`, SIL Open Font Licence 1.1).
* **Surfaces** (`surface.wesl`): brick, paving, tile and the rest are patterns computed in the shader.
* **Engine and libraries**: Bevy (MIT OR Apache-2.0) and rodio (MIT OR Apache-2.0), used as libraries.
* **Floor-plan statistics**: the mapgen audit quotes summary figures (median room sizes, the share of en-suite
  bathrooms, bedrooms entered through a bedroom) measured on the 432 house plans of ResPlan (M. Abouagour and
  E. Garyfallidis, CC BY 4.0 by its LICENSE file). No plan data is stored or shipped.
