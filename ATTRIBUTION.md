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

The start menu's map is OpenStreetMap's standard raster tiles (tile.openstreetmap.org), shown with the ODbL credit.
Its search uses Nominatim, then the US Census Geocoder (public domain) for US house numbers Nominatim lacks. Tiles are fetched with an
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
* Lot lines: San Francisco Parcels (ODC PDDL); Cook County parcels 2020 (public domain); Washington State Current Parcels
  (Washington Geoportal, informational use).
* San Francisco kerbs, signs, inlets, kerb ramps, stops, speed limits, assessor roll and street trees: City and County of
  San Francisco (ODC PDDL). NYC kerbs, sidewalks and trees: NYC Open Data.
* Building Footprints: City of Chicago. This uses data that has been modified for use from its original source,
  www.cityofchicago.org, the official website of the City of Chicago. The City of Chicago makes no claims as to the
  content, accuracy, timeliness, or completeness of any of the data provided; it is subject to change at any time and is
  used at one's own risk.
* National Structure Inventory 2022: US Army Corps of Engineers. Impervious cover: NOAA C-CAP high-resolution land cover
  (public domain).
* Lot lines, other: NYC Department of City Planning MapPLUTO; Fulton County (Georgia); UGRC Land Information Records, Salt
  Lake County; Ramsey County and MnGeo open parcels (Minnesota); Travis and Collin Central Appraisal Districts (Texas);
  City and County of Denver; Colorado public parcels (OIT); Santa Clara County; Alameda County; California statewide
  parcels (CAL FIRE).
* Buildings: FEMA USA Structures. City of Fresno street lights and hydrants.
* Brands: name-suggestion-index; Wikidata.
* Chain-store points: AllThePlaces (alltheplaces.xyz), released under
  the CC-0 waiver; Overture Maps Foundation places (overturemaps.org), per source CDLA Permissive 2.0 (Meta, Microsoft,
  BrightQuery, Uberall, ...), Apache 2.0 (Foursquare) or CC0 (AllThePlaces), see docs.overturemaps.org/attribution.

## European map sources

* Netherlands: BGT via PDOK (CC0); AHN5 point cloud, GeoTiles.nl, TU Delft (CC0); Bomen Rotterdam, Gemeente Rotterdam
  (public domain); Luchtfoto, 3DBAG, Kadastrale kaart as before.
* Germany: ALKIS, LoD2, DOM1, DGM1 and DOP20, Landesamt fuer Geobasisinformation Sachsen (dl-de/by-2-0); Stadtbaeume and
  Gebaeude, Landeshauptstadt Dresden (dl-de/by-2-0).
* France: CoSIA and BD TOPO, IGN (Licence Ouverte 2.0).
* England: Trees Outside Woodland v2, Forest Research; Vegetation Object Model 2022 and AIMS, Environment Agency. Great
  Britain: OS OpenMap Local and OS Open Greenspace, Crown copyright and database right. Scotland: Scottish Public Sector
  LiDAR. Wales: Welsh Government LiDAR 2020-23, Urban Trees 2018, Natural Resources Wales. All Open Government Licence v3.

* Netherlands: Actueel Hoogtebestand Nederland, Rijkswaterstaat via PDOK (CC0). France: BD ORTHO, RGE ALTI and MNS, LiDAR HD and Parcellaire
  Express, IGN (Licence Ouverte 2.0); Bordeaux Metropole street lights. England: National LIDAR Programme, LiDAR
  Composite and Vertical Aerial Photography, Environment Agency; INSPIRE index polygons, HM Land Registry, Crown copyright
  and database rights (Open Government Licence v3); local authority districts, ONS.
* Germany: 3D-Messdaten, ALKIS and DOP10, Geobasis NRW (dl-de/zero-2-0); DOP20, DOM20, DGM1 and LoD2, Bayerische
  Vermessungsverwaltung (CC BY 4.0); DOP20, DOM1 and DGM1, Hessische Verwaltung fuer Bodenmanagement und
  Geoinformation (DOP20: dl-de/zero-2-0).
* Switzerland: swissSURFACE3D and SWISSIMAGE, swisstopo (Open Government Data); building register (GWR), Federal
  Statistical Office; Amtliche Vermessung, cantons via geodienste.ch.

## Canadian and Australian map sources

* Canada: HRDEM, Natural Resources Canada (Open Government Licence - Canada); imagery, Ontario Ministry of Natural
  Resources (Open Government Licence - Ontario) and Imagerie continue, Gouvernement du Quebec; property boundaries, City of
  Toronto and City of Mississauga (their Open Government Licences); parcels, City of London (Ontario).
* Australia: NSW Imagery and NSW Land Parcel and Property Theme, NSW Spatial Services (CC BY 4.0); Land Parcel Property
  Framework and imagery, includes material (c) State of Queensland (CC BY 4.0).

The describer's cache keeps saved copies of these (cropped, resampled or thinned).

## Audio, art and fonts

Every asset in the game is **self-made**; nothing is downloaded, recorded or copied, so there is nothing
third-party to credit beyond the map data above and the engine.

* **Music and sound effects** (`crates/client/src/synth.rs`): computed in code at start-up from sine waves,
  seeded noise and envelopes. The four adaptive music layers (night bed, tension drone, heartbeat pulse, chase),
  the bin lid, dog bark, cat hiss, sprinkler, screen door, porch-light click, human shouts, stingers and the
  near-miss and caught sounds are all original synthesis. `urban_life --dump-audio DIR` writes them out as WAV files.
* **Models, textures and colours** (`creature/`, `people/`, `car/`, `bike.rs`, `flora/`, `world_mesh.rs`, `tex/`): generated procedurally from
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

## Training data of the describer's models

The describer ships five models, `crates/area_describer/models/{roof,storeys,roles}.json` and `{lots,ground}.w8`; none of the
data below is redistributed.

* `roof.json` (`tools/property/describer_models.py`): roof labels from LoD2, Geobasis NRW (dl-de/zero-2-0; Hiltrup) and
  swissBUILDINGS3D, swisstopo (Open Government Data; Uster); outlines from OpenStreetMap (ODbL) and the registers; heights
  from 3D-Messdaten, Geobasis NRW (dl-de/zero-2-0) and swissSURFACE3D, swisstopo (Open Government Data).
* `storeys.json` (`tools/lots/storeys.py`): storeys from the building register GWR, Federal Statistical Office (free use,
  source named; Uster), BD TOPO, IGN (Licence Ouverte 2.0; Tournefeuille) and OpenStreetMap (ODbL; Hiltrup); heights from
  swissSURFACE3D, swisstopo, LiDAR HD, IGN (Licence Ouverte 2.0) and 3D-Messdaten, Geobasis NRW (dl-de/zero-2-0).
* `roles.json` (`tools/lots/roles.py`): building outlines and tags, roads and land use from Overture Maps and OpenStreetMap
  contributors (ODbL), in the training areas of `tools/lots/areas.txt`.
* `lots.w8`, `ground.w8` (`tools/lots/net.py`, `ground_net.py`; ImageNet start): parcels from Kadaster, IGN, swisstopo cantons
  (geodienste.ch), Geobasis NRW, Digitaal Vlaanderen, Maa- ja Ruumiamet, GUGiK, NSW and Queensland Spatial Services, Vicmap, City
  of Toronto and US state, county and city services (Pima County, Philadelphia and Colorado among them); imagery from PDOK
  Beeldmateriaal, IGN BD ORTHO, SWISSIMAGE, NRW DOP, Digitaal Vlaanderen, PNOA, GUGiK, NSW, Queensland and NAIP; heights from
  AHN, IGN and USGS 3DEP; ground from BGT, Amtliche Vermessung, CoSIA, NOAA C-CAP and DC planimetrics; Overture Maps (ODbL).
