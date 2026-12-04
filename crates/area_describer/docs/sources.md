# Data sources

Known sources of data about a real neighbourhood (buildings, lots, yards, trees, streets, places), by region and by
what they give. Which of them the describer reads is in `src/gather.rs`.

Tags: **[live]** a keyless request was made and the answer is described; **[docs]** confirmed from the publisher's
pages or metadata, not queried; **[unverified]** from memory or a secondary source, so check before relying on it.
**KEY** means it needs an account or API key. Only geometry and building fields are requested,
never owner names.

## Worldwide and multi-country

- **OpenStreetMap (Overpass; OSM API as fallback)** [read whole]: one request per square for every tagged node, every
  way and every multipolygon or building relation, with inner rings. Streets (class, width, lanes, speed, surface,
  smoothness, steps, parking, sidewalks), ground (parks, grass, pitches with sport, playgrounds, beds, car parks, bays,
  platforms), buildings (parts, courtyards, entrances, `start_date`, flats, solar panels, purpose), barriers, kerbs,
  wires, watercourses with culverts, trees with species, and 60 kinds of street furniture, plus shops. Servers:
  `maps.mail.ru/osm/tools/overpass`, then `overpass.private.coffee`, then the OSM API `map` call. `overpass-api.de`
  answers 406 to generic clients and is not asked.
- **Overture buildings** (PMTiles `https://tiles.overturemaps.org/{release}/buildings.pmtiles`, or GeoParquet on S3):
  OSM conflated with Microsoft and Google ML footprints. Many tiles carry roof shape, roof height, roof material and
  floor counts (Munich: roof shape on 102 of 119 buildings). Coverage is uneven: 15 outlines in a 300 m square of
  Harrow semis, about half of Mosman's buildings.
- **Overture places** (`https://tiles.overturemaps.org/{release}/places.pmtiles`, keyless): 3 range requests, 161 kB,
  under 1 s per square. The most places, within 3–28 m of OSM; chains OSM and ATP lack. No hours, sparse brand field,
  some stale records. Details: [`brands_notes.md`](brands_notes.md).
- **AllThePlaces** (weekly PMTiles of store-locator scrapes, `https://data.alltheplaces.xyz/runs/latest.json`, CC-0):
  3 range requests, 42 kB, ~1.5 s per square. Chain stores with `brand:wikidata`, OSM-style categories and opening
  hours. A weekly run can miss whole chains.
- **Microsoft Global ML Building Footprints**: footprints and ML height estimates; footprints already folded into
  Overture.
- **Meta / WRI 1 m canopy height** [live, read] (`cog.rs`, `cover.rs`):
  `https://dataforgood-fb-data.s3.amazonaws.com/forests/v1/alsgedi_global_v6_float/chm/<quadkey>.tif`, keyless BigTIFF
  COGs read by HTTP Range requests (only the intersecting window). Canopy presence and height at 1 m from 2018–2020
  Maxar imagery; underestimates tall trees.
- **ESA WorldCover 10 m 2021 v200** [live, read] (`cog.rs`, `cover.rs`):
  `https://esa-worldcover.s3.eu-central-1.amazonaws.com/v200/2021/map/...` keyless COGs read by HTTP Range requests as
  global land-cover fallback when regional 1 m cover is absent (guarded with `!cover.coarse` so 10 m pixels never
  overwrite fine aerial lawns, canopy, soil or curb measurements).
- **Esri World Imagery** [live, read] (`models/imagery.json`):
  `https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}`, keyless final global
  imagery fallback (~0.6 m, up to 0.3 m in suburbs) when no national/regional orthophoto covers the square.
- **Global Bare-Earth DEM** [live, read] (`dem.rs`, `cog.rs`): Mapzen / AWS Terrain Tiles Terrarium PNGs
  (`https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png`) primary + **Copernicus GLO-30 DEM**
  COGs (`https://copernicus-dem-30m.s3.amazonaws.com/...`) fallback, tagged `Elevation::Raster` so bare-earth DEMs
  populate `Area.terrain` without overwriting building or canopy detection.
- **NASA POWER Climatology (2001–2020)** [live, read] (`climate.rs`):
  `https://power.larc.nasa.gov/api/temporal/climatology/point` (public domain, keyless): temperature (`T2M`, `T2M_MIN`,
  `T2M_MAX`), precipitation (`PRECTOTCORR`), humidity (`RH2M`), frost months and Köppen-based `arid` flag, driving
  `MapData::is_arid()`, client seasons, ground and vernacular architecture. Used instead of Open-Meteo (which
  rate-limits with HTTP 429).
- **GBIF Occurrence Facets & iNaturalist** [live, read] (`ecology.rs`):
  `https://api.gbif.org/v1/occurrence/search` matching all 11 playable mammal species, Arecaceae palm share, evergreen
  share and local tree genus distribution, with `https://api.inaturalist.org/v1/observations/species_counts` fallback.
- **Mobility Database GTFS Transit Catalog** [live, read] (`transit.rs`):
  `https://files.mobilitydatabase.org/feeds_v2.csv` streaming keyless GTFS zips (`stops.txt`, `routes.txt`, `trips.txt`,
  `stop_times.txt` with per-stop median daytime headway) tried first globally, with `transport.opendata.ch` (CH) and
  US BTS NTAD Stops (`TransitMode::Bus`) fallbacks.
- **JRC Digital Building Stock Model R2025** (EU-27, not CH, NO or UK) [live]:
  `https://jeodpp.jrc.ec.europa.eu/ftp/public/JRC-OpenData/DBSM/DBSM_Europe_R2025/per-country/dbsm-<country>-R2025.gpkg`,
  Per building: `height`, `epoch`, `use`, `floor_area_m2`, `area`, source flags. Epoch and use are partly
  modelled. Sizes: IE 1.8 GB, PT 3.2, DK 3.2, SE 3.5, AT 3.9, ES 10.9, FI 11.9, IT 25, DE 43 GB. HTTP range requests
  work, so a GeoPackage R-tree lookup can read one spot. Code lists in report JRC142133.
- **Sentinel-2 L2A** [live] (Planetary Computer STAC `sentinel-2-l2a` plus its crop service, keyless; also
  Element 84 Earth Search on AWS): 10 m, blue, green, red, near-infrared, a pass every few days since 2017. Too coarse
  to outline yard objects, but a pixel's water index against its neighbours, as a median over each summer's clear
  scenes, shows an in-ground pool of about 35 m2 or more and the year it appeared. Fresno, 2021-2026, 300 scenes: a
  37 m2 pool at +0.12 to +0.14 from 2022, none in 2021. A 19 m2 above-ground pool never showed, even while present.
- **Satellogic EarthView** [live] (`https://satellogic-earthview.s3.us-west-2.amazonaws.com/stac/catalog.json`,
  keyless): 1 m RGB and near-infrared, July-December 2022 only, scattered regions on five continents.
- **Street-level imagery**: Mapillary (KEY: free client token; Fresno County publishes its own captures there),
  KartaView (KEY), Panoramax (`https://api.panoramax.xyz/api/search?bbox=...`, keyless [live]; no photos in the
  Fresno or Livermore squares in November 2026). Shows front walls, fences, storeys and street furniture.
- **GHSL** built-up surface and height (10–100 m): coarse covariates.
- **GlobalBuildingAtlas** (TUM, Dec 2025, mediaTUM 1782307): 2.7 billion LoD1 buildings, heights from PlanetScope at
  3 m.
- **EUBUCCO v0.1**: European building stock; superseded by DBSM, which embeds it.
- **Eurostat GEOSTAT 2021 grid**: 1 km population only.
- **Pools and fences**: no open multi-country dataset exists. Partial sources: OSM, NL BGT, FR BD TOPO hedges, the
  Florida parcel `SPEC_FEAT_` value, county CAMA "extra features" tables, and detection from imagery and LiDAR.

## United States

**Buildings**
- **USACE National Structure Inventory 2022** [live, read]: only `source=P` rows (from the parcel record) are used, for
  storeys where no register gave them, dwelling units, basement and the frame class. `bldgtype` is what carries the
  house, not its facing (Tucson's stuccoed adobe rows are `W` or `M`), so it fills `frame`, never `wall`.
  `https://nsi.sec.usace.army.mil/nsiapi/structures?bbox=<closed lon,lat ring>&fmt=fc`, keyless, 0.4 s and 187 kB
  for 211 structures in a 400 m square; per-state GeoPackages also exist. Points with `bldgtype` (W wood, M masonry,
  S steel, C concrete, H manufactured), `found_type`, `found_ht`, `num_story`, `bldheight`, `occtype` (Hazus:
  `RES1-<n>S<NB|WB>` single family by storeys and basement, `RES2` manufactured, `RES3A` duplex, `RES3B` 3–4 units,
  ...), `resunits`, `sqft`, `ftprntsqft`, `med_yr_blt`, `usastrucid`, `cbfips`, `source`. Caveats: `med_yr_blt` is
  the census-block median; `source=H` records are modelled; points must be joined to footprints.
  `source=P` points carry the parcel record per unit: in Livermore's Chateau Common a
  row's 906 sqft end units are 1 storey and its 1,305 and 1,385 sqft middle units 2, as listings and the LiDAR say.
- **FEMA / ORNL USA Structures**
  (`https://services2.arcgis.com/FiaPA4ga0iQKduv3/arcgis/rest/services/USA_Structures_View/FeatureServer/0`, public
  domain): footprints with `OCC_CLS`, `PRIM_OCC`, `SEC_OCC`, `HEIGHT`, `SQMETERS`, `OUTBLDG`, `IMAGE_DATE`. Plain bbox
  queries timed out at 55 s; with an encoded geometry it matched 93 of 94 Austin homes. Per-state GDBs of hundreds
  of MB to GBs.
- **NREL ResStock housing characteristics** [live]:
  `https://github.com/NREL/resstock/tree/develop/project_national/housing_characteristics` (160 TSVs).
  Distributions by state and vintage: `Geometry Wall Exterior Finish.tsv` (brick light / medium-dark, vinyl, stucco,
  wood, fibre-cement, aluminium, each with colour), `Geometry Wall Type.tsv`, `Roof Material.tsv`, `Geometry Garage.tsv`,
  `Geometry Foundation Type.tsv`, `Geometry Stories.tsv`, `Geometry Building Type RECS.tsv`, `Vintage.tsv`. Per-sample
  metadata with county and PUMA: `s3://oedi-data-lake/nrel-pds-building-stock/end-use-load-profiles-for-us-building-stock/2024/resstock_amy2018_release_2/metadata/baseline.parquet`
  (218 MB). Survey-calibrated priors, not observations.

**Lots (tax parcels; keyless ArcGIS REST, one paged GeoJSON query per square, ~40–50 kB per 300 m)**

| Area | Service | Building fields |
|---|---|---|
| Massachusetts | `services1.arcgis.com/hGdibHYSPO59RG1h/.../Massachusetts_Property_Tax_Parcels/FeatureServer/0` | storeys, year built |
| Wisconsin | `services3.arcgis.com/n6uYoouQZW75n5WI/.../Wisconsin_Statewide_Parcels_DB/FeatureServer/0` | class only |
| Utah (every county, LIR schema) | `services1.arcgis.com/99lidPhWCzftIe9K/arcgis/rest/services/Parcels_<County>_LIR/FeatureServer/0` | `BUILT_YR`, `EFFBUILT_YR`, `FLOORS_CNT`, `CONST_MATERIAL`, `PROP_CLASS`, `PROP_TYPE`, `HOUSE_CNT`, `BLDG_SQFT` |
| Minnesota, Ramsey County | `gis.ramseycountymn.gov/.../CAD_AttributedParcelPoly_ViewOnly/FeatureServer/0` | storeys, year built |
| Minnesota (opt-in counties) | `enterprise.gisdata.mn.gov/.../plan_parcels_open/FeatureServer/0` | `dwell_type`, `home_style`, `garage`, `garagesqft`, `basement`, `num_units`, `fin_sq_ft` |
| Georgia, Fulton County (Atlanta) | `gismaps.fultoncountyga.gov/arcgispub/rest/services/OpenData/Tax_Parcels/MapServer/0` | `LUCode` (101 single family, 107 townhouse or condo unit, 100 vacant, 6xx exempt), `LivUnits`; unit parcels for townhouse rows |
| Georgia, City of Atlanta | `gis.atlantaga.gov/dpcd/rest/services/OpenDataService1/MapServer/25` (TaxParcel), `/10` (building footprints) | parcels inside the city; footprints OSM lacks |
| California, City of Fresno | `services2.arcgis.com/WkBUojyNPhsWOk1W/arcgis/rest/services/Parcels/FeatureServer/36`; `Existing_Land_Use/FeatureServer/19` | land use (farm, residential, vacant), lot width and depth, living area |
| Texas, Travis County | `taxmaps.traviscountytx.gov/arcgis/rest/services/Parcels/FeatureServer/0` | land use, year built |
| Texas, Collin County | `services2.arcgis.com/uXyoacYrZTPTKD3R/.../CCAD_Parcel_Feature_Set/FeatureServer/4` | geometry |
| Colorado, Denver | `services1.arcgis.com/zdB7qR0BtYrg0Xpl/.../ODC_PROP_PARCELS_A/FeatureServer/245` | geometry |
| Colorado (statewide) | `gis.colorado.gov/public/.../Colorado_Public_Parcels/FeatureServer/0` | land use only |
| California, Santa Clara | `services2.arcgis.com/tcv2cMrq63AgvbHF/.../Parcels_Public_View/FeatureServer/0` | geometry |
| California, Alameda | `services5.arcgis.com/ROBnTHSNjoZ2Wm1P/.../Parcels/FeatureServer/0` | geometry |
| California (CAL FIRE statewide) | `bz1uwWPKUInZBK94.svcs5.arcgis.com/.../CA_Statewide_Parcels_Public_view/FeatureServer/0` | geometry only |
| Florida (all 67 counties, DOR roll) | `services9.arcgis.com/Gh9awoU677aKree0/.../Florida_Statewide_Cadastral/FeatureServer/0` | `ACT_YR_BLT`, `EFF_YR_BLT`, `DOR_UC`, `NO_RES_UNT`, `NO_BULDNG`, `TOT_LVG_AR`, `LND_SQFOOT`, `CONST_CLAS`, `SPEC_FEAT_` (extra features incl. pools) |
| Maryland (SDAT) | `mdgeodata.md.gov/imap/rest/services/PlanningCadastre/MD_PropertyData/MapServer/0`; CAMA `.../MD_ComputerAssistedMassAppraisal/MapServer/0` | `YEARBLT`, `BLDG_STORY`, `BLDG_UNITS`, `RESITYP`, `DESCSTYL`, `DESCCNST`, `SQFTSTRC`, `LANDAREA`; polygons in a separate tax-map layer |
| North Carolina (NC OneMap) | `services.nconemap.gov/secure/rest/services/NC1Map_Parcels/MapServer/1` | `structyear`, `parusedesc`, `struct`, `gisacres` (varies by county) |
| New Jersey (MOD-IV) | `services2.arcgis.com/XVOqAjTOJ5P6ngMu/.../Parcels_Composite_NJ_WM/FeatureServer/0` | `YR_CONSTR`, `PROP_CLASS`, `BLDG_DESC` (e.g. "2SF1G"), `BLDG_CLASS`, `DWELL`, `CALC_ACRE` |
| New York (opt-in counties) | `services6.arcgis.com/EbVsqZ18sv1kVJ3k/.../NYS_Tax_Parcels_Public/FeatureServer/1` | `YR_BLT`, `PROP_CLASS`, `BLDG_STYLE_DESC`, `SQFT_LIVING`, `NBR_BEDROOMS`, `HEAT_TYPE_DESC`, `FRONT`, `DEPTH` |
| New York City | MapPLUTO bulk | `YearBuilt`, `NumFloors`, `BldgClass`, `LotArea` |
| Connecticut (CAMA + parcels) | `services3.arcgis.com/3FL1kr7L4LvwA2Kb/.../Connecticut_CAMA_and_Parcel_Layer_2025/FeatureServer/0` | `AYB`, `EYB`, `Model`, `State_Use_Description`, `Living_Area`, `Occupancy`, `Land_Acres` |

No open statewide layer with year built was found for TX, WA, VA, IN or AR (geometry, some land use). PA, OH, MI,
IL, GA and AZ have county services only; find the county's own service. The Livermore city parcel service no longer
answers.

Read since: San Francisco parcels, Cook County 2020 parcels, Washington Current Parcels. Listed here as not read:
Virginia VGIN parcels and centrelines, Fairfax County layers, St. Louis BASEMAP and tree inventory, Chicago's ArcGIS kerbs, Cook assessor
characteristics, King County, Tucson.

**Ground and streets**
- **NOAA C-CAP high-resolution impervious** [live, read]: 1 m, coastal US, by ImageServer export;
  includes ground under trees. Gives kerb-to-kerb widths, verges and sidewalks, and which yard paving is real. All zero
  inland (Virginia, Tucson, St. Louis).
- **City layers read** (`layers.rs`): San Francisco kerbs, signs, catch basins, kerb ramps, stops, speed limits, assessor
  roll and street trees; NYC kerbs, sidewalks and trees; Chicago building footprints;
  Fresno lights and hydrants. San Francisco's sidewalk widths are policy minima, not measurements, and are not read;
  nor are its 2013 canopy and kerb-zone rules.

**Imagery**
- **NAIP** from USDA's own image service [live]
  (`https://apps.geo.fpac.usda.gov/geo-imagery/rest/services/naip/conus_naip/ImageServer`, keyless): every state's
  newest year with near-infrared, often a cycle ahead of the Planetary Computer copy (Fresno and Livermore 2024 against
  2022, Atlanta October 2025 against 2023). The catalogue (`/query`, fields `year_ts`, `QQDATE`, `Name`) gives each
  tile's date. Ask `exportImage` with pixels square in degrees and resample, or the box is widened and the photo
  stretches north-south. Flight dates per state: USDA_FPAC-BC `<year>_<State>_Image_Dates` feature layers on
  ArcGIS Online. The old host `gis.apfo.usda.gov` refuses connections.
- **NAIP** via Planetary Computer (STAC search plus crop service, keyless): 0.3–0.6 m with near-infrared, contiguous
  US; three requests and ~0.6 MB per square. Shows pools, hot tubs, patios, driveways, decks, outbuildings and tree
  crowns. Too coarse for raised beds; one date per state cycle (check for drought or leaf-off). USGS's
  `imagery.nationalmap.gov/arcgis/rest/services/USGSNAIPPlus/ImageServer` catalogues the same years with download links.
- **MassGIS 2025 orthophotos** (keyless ArcGIS tile cache): 15 cm leaf-off with colour-infrared at 22 cm;
  ~132 + 42 tiles (3.3 MB, 3.5 s) per square. Shows raised beds, play sets, trampolines, cars, greenhouses, and the
  ground under deciduous trees. Precision and recall: [`ortho_notes.md`](ortho_notes.md).
- **USGS National Map imagery** (`basemap.nationalmap.gov`, keyless export): RGB, coarser than NAIP 2023.
- **Esri World Imagery**: 0.3 m or better in most US suburbs, dated captures (Livermore: 9 March 2026, 0.34 m).
- **State and county orthophotos**: many states and counties publish 15–30 cm imagery (Livermore city GIS has a 2024
  aerial). Search the state GIS portal for each place.

**Elevation**
- **USGS 3DEP LiDAR** (EPT/LAZ on the public `usgs-lidar-public` bucket, keyless; coverage from its boundary index):
  34–99 octree nodes (8–30 MB, 3–7 s) per square, but a full-density cloud for a place can take ~20 minutes. Gives
  roof shape, pitch, ridge direction, eave and ridge height, storeys, tree heights, fence and hedge lines, porches,
  decks, sheds. Almost all of the contiguous US; none at Plano TX. Details: [`lidar_notes.md`](lidar_notes.md).

**Other**
- **USGS NHD** (one ArcGIS query): creeks and channels.
- **HIFLD Electric Power Transmission Lines** [live, read] (`layers.rs`): overhead power transmission corridors.
- **ACS 5-year tract demographics** [live, read] (`demographics.rs`): Census TigerWeb tract GEOID
  (`tigerweb.geo.census.gov`) + Esri Living Atlas ACS 5-year FeatureServers (`ACS_Household_Size_Boundaries`,
  `ACS_Vehicle_Availability_Boundaries`, `ACS_Highlights_Population_Housing_Basics_Boundaries`,
  `ACS_Housing_Units_by_Year_Built_Boundaries`), keyless. The Census Bureau's own `api.census.gov` endpoint returns
  an HTML `Missing Key` error without a **KEY**.
- **State DOT AADT Traffic Counts** [live, read] (`traffic.rs`, `models/aadt.json`): 7 open keyless State DOT ArcGIS
  FeatureServers (NC, AZ, PA, FL, TX, WA, CA Caltrans).
- **Civic Waste Collection Schedules** [live, read] (`civic.rs`): Open Data DC DPW (`DAY`), Seattle SPU
  (`PCKUP_DAY`), and NYC DSNY (`FREQ_REFUSE`); elsewhere `TownPlan` keeps its deterministic weekday fallback.
- **US BTS NTAD National Transit Map Stops** [live, read] (`transit.rs`): fallback bus stops when no Mobility Database
  GTFS feed covers the square.
- **NLCD Tree Canopy Cover and fractional impervious** (30 m; MRLC WMS/WCS at `https://www.mrlc.gov/data-services-page`,
  CONUS zips, USGS S3) [docs]: neighbourhood-level canopy and impervious share. Clamp values outside
  0–100.
- **City open data** (street lights, signs, street trees, walls, year built). Search each city. Known:
  - City of Fresno (keyless, `services2.arcgis.com/WkBUojyNPhsWOk1W/arcgis/rest/services/`) [live]:
    `DPW_STREETLIGHTS_5G/FeatureServer/19` (street lights), `Fire_Hydrants_by_Zone/FeatureServer/18` (hydrants),
    `Addresses/FeatureServer/1`.
  - City of Livermore (`gis.cityoflivermore.net`): `Aerials/Aerial2024`, `CommunityDevelopment/StreetLights`,
    `PublicWorks/StreetSigns`, `PublicWorks/TreesMaintained`, `PublicWorks/Walls2023`,
    `WetUtilities/WaterMainsStructures` (hydrants), `CommunityDevelopment/YearBuilt`, `Lotlines`, `Buildings`
    [listed; timed out 2026-11-23].
- **Esri World Imagery Wayback** (dated releases of World Imagery, 0.3 m in most US cities): pick a release whose
  capture date suits (leaf-off, not a drought year).

## Canada

- **City parcels**: Toronto (`gis.toronto.ca/.../cot_geospatial27/MapServer/36`), Mississauga
  (`services6.arcgis.com/hM5ymMLbxIyWTjn2/.../Parcel/FeatureServer/0`), London ON
  (`maps.london.ca/.../OpenData_BaseMaps/MapServer/53`). Ontario province-wide parcels are Teranet (paid). BC
  ParcelMap BC is an open WFS. Québec's cadastre answers keyless.
- **Québec rôle d'évaluation foncière géoréférencé** [docs]:
  `https://www.donneesquebec.ca/recherche/dataset/roles-d-evaluation-fonciere-du-quebec`, yearly, GPKG / GeoJSON,
  owners redacted. Per unit: year built (`RL0307A`), storeys, detached / semi / row, dwellings, land use,
  lot area.
- **Municipal assessments** [unverified 2026 URLs]: Montréal (`annee_construction`, `etage_hors_sol`,
  `nombre_logement`), Vancouver (`YEAR_BUILT`), Calgary (year of construction), Toronto 3D massing (heights).
- **Imagery**: Ontario SCOOP/SWOOP/COOP 0.16 m with NIR
  (`ws.geoservices.lrc.gov.on.ca/.../GEO_Imagery_Data_Service_2023to2027/ImageServer`); Québec continuous imagery
  (WMS, RGB, `servicesmatriciels.mern.gouv.qc.ca/erdas-iws/ogc/wms/Imagerie_Continue`).
- **Elevation**: NRCan HRDEM 1 m DSM and DTM (WCS 1.1.1, `datacube.services.geo.ca/wrapper/ogc/elevation-hrdem-mosaic`).
- **Census 2021 by dissemination area** [live]: DA for a point from
  `geo.statcan.gc.ca/geo_wa/rest/services/2021/Digital_boundary_files/MapServer/12/query`, then StatCan SDMX
  `api.statcan.gc.ca/census-recensement/profile/sdmx/rest/data/STC_CP,DF_DA/...`. Dwelling type (single-detached,
  semi, row, duplex, apartments by height), tenure, period of construction, median income, density.
- **StatCan Open Database of Buildings**: footprints only.

## United Kingdom and Ireland

- **Environment Agency LiDAR composite 1 m DSM and DTM** (WCS 2.0.1, `environment.data.gov.uk/spatialdata/...`),
  almost all of England. Shows every roof where OSM and Overture have no outline (Harrow).
- **Environment Agency Vegetation Object Model 2022** (1 m canopy height) [live, read]: WCS 2.0.1
  `environment.data.gov.uk/spatialdata/vegetation-object-model/wcs`, coverage
  `ecae3bef-1e1d-4051-887b-9dc613c928ec__Vegetation_Object_Model_Elevation_2022`, EPSG:27700. A cloud tree it has no
  canopy for is dropped, unless it doubts over 15 % of a square's trees (Heckmondwike: it is older than the flight).
- **Trees Outside Woodland v2, Forest Research** [live, read]: OGC API per English region,
  `environment.data.gov.uk/spatialdata/national-trees-outside-woodland-map-v2/ogc/features/v1/collections/FR_TOW_V2_<Region>`.
  Lone trees (crown outline, heights), groups, small woods.
- **OS OpenMap Local and OS Open Greenspace** [live, read]: building outlines, woodland and water; parks, pitches,
  greens, play spaces. OSM is moved onto the OpenMap outlines where the two differ as a whole (Cambridge: 1.0 m east,
  2.5 m south; the point cloud then needs no shift at all).
- **Scottish Public Sector LiDAR** [live, read]: LAZ by 1 km tile on `srsp-open-data.s3.eu-west-2.amazonaws.com`,
  phases 1-6, newest first, listed by prefix.
- **Welsh Government LiDAR 2020-23** [live, read]: 1 m DSM and DTM GeoTIFFs by 1 km tile, links from the WFS catalogue
  `geonode:welsh_government_lidar_tile_catalogue_2020_2023` on `datamap.gov.wales`.
  **NRW Urban Trees 2018** points from the same server.
- **EA AIMS channels** [live, read]: main rivers with their culverts.
- **Not read**: NaPTAN (OSM had the same stops in all four places), planning.data.gov.uk, Cambridgeshire street lights,
  RoS parcels (image only), Panoramax (photos, no facts).
- **Imagery**: no keyless 0.5 m England-wide photo; Esri World Imagery as a fallback.
- **HM Land Registry INSPIRE Index Polygons** (freehold extents = lot lines, England and Wales) [live, read]:
  per-council GML zips in British grid via `https://use-land-property-data.service.gov.uk/`, no account.
- **EPC register, England and Wales**: `https://get-energy-performance-data.communities.gov.uk/`, bulk CSV per local
  authority or API, **KEY** (GOV.UK One Login). Per address: `PROPERTY_TYPE`, `BUILT_FORM` (detached, semi, mid- and
  end-terrace), `CONSTRUCTION_AGE_BAND`, `WALLS_DESCRIPTION`, `ROOF_DESCRIPTION`, `TOTAL_FLOOR_AREA`, `TENURE`,
  `MAIN_FUEL`; about two thirds of dwellings. Geolocate with OS Open UPRN (keyless). Scotland's EPC is separate.
- **Census 2021, LSOA21 via Nomis** [live, read] (`demographics.rs`): `api.postcodes.io` (LSOA21 lookup) + ONS
  Census 2021 via Nomis (`NM_2037_1` TS017 household size, `NM_2063_1` TS045 car or van availability, `NM_2023_1`
  TS003 household composition), keyless.
- **DfT National Road Traffic AADF** [live, read] (`traffic.rs`): `roadtraffic.dft.gov.uk/api/average-annual-daily-flow`
  keyless local-authority traffic counts.
- **OS NGD building attributes** (age, roof shape, materials): premium, public sector only. **Colouring Britain**:
  open, crowdsourced, sparse outside London.
- **Ireland**: CSO Census 2022 Small Area statistics (accommodation type, tenure, period built; keyless CSV and
  PxStat API); SEAI BER research data **KEY** [unverified]; DBSM Ireland.

## France

- **IGN Parcellaire Express** (WFS `data.geopf.fr/wfs/ows`): lot lines.
- **IGN CoSIA 2024-2026** [live, read] (WMS `IGNF_COSIA_2024-2026`): ground cover at 20 cm by colour:
  building, paved, pervious mineral, bare, water, pool, conifer, broadleaf, shrub, lawn. It decides the ground instead
  of the photo classes, gives public grass and gravel, and each tree its leaf type.
- **IGN BD TOPO roads, hydrography/culverts, power lines, vegetation, walls, sports grounds, car parks** [live, read]:
  includes `troncon_hydrographique` (with subterranean/culvert detection via `position_par_rapport_au_sol == "-1"` /
  `buse`) and `ligne_electrique`. Its `Haie` polygons are 3 m strips that cross roofs and are not read.
- **IGN BD ORTHO** 20 cm with IRC (WMS `data.geopf.fr/wms-r/wms`).
- **IGN high-resolution MNS and RGE ALTI** (WMS GeoTIFF): surface and terrain.
- **INSEE Mélodi RP & CSTB BDNB** [live, read] (`demographics.rs`): `geo.api.gouv.fr` commune lookup + INSEE Mélodi
  RP (`DS_RP_LOGEMENT_PRINC`, `DS_RP_MENAGES_COMP`, `DS_RP_MENAGES_PRINC`) + CSTB BDNB open API
  (`https://api.bdnb.io/v1/bdnb/donnees/batiment_groupe_complet/bbox`, EPSG:2154, keyless) for year built, units, and
  wall/roof materials. "Open Plus" tier is paid. Bulk per département on data.gouv.fr.
- **IGN BD TOPO bâtiment WFS** [live]: `TYPENAMES=BDTOPO_V3:batiment` on `data.geopf.fr/wfs/ows`, 0.8 s.
  `usage_1`, `nature`, `nombre_d_etages`, `nombre_de_logements`, `materiaux_des_murs`, `materiaux_de_la_toiture`
  (roof 1 tile, 2 slate, 3 zinc/metal, 4 concrete/flat; walls 1 stone, 2 millstone, 3 concrete, 4 brick, 5 block,
  6 wood, 0 unknown), `date_d_apparition`, `hauteur`, roof altitudes. Sceaux fill rates: height 98%, storeys 55%,
  materials 45%, date 43%. A `haie` (hedge) layer [unverified name].
- **IGN LiDAR HD** (keyless, classified point cloud, ~10-20 pts/m2, LAZ tiles of 1 km; e.g. Bordeaux flown
  2023-09-15 at 17 pts/m2) [live]: classes (ground, vegetation, building), so fences, sheds, decks and tree tops as
  with 3DEP.
- **Bordeaux Métropole open data** (Opendatasoft API, keyless,
  `opendata.bordeaux-metropole.fr/api/explore/v2.1/catalog/datasets/<id>/records?where=in_bbox(<field>,s,w,n,e)`)
  [live]: `bor_ptlum` street lights (field `geometrie`), `cr_objet_mob_p` street furniture (bollards, beacons, bins),
  `ec_arbre_p` public trees. A 5 cm city orthophoto exists behind a key.
- **INSEE Filosofi 200 m grid** [docs]: one national GeoPackage; income, owner households, households in houses vs
  flats, dwellings by age band, social housing. Keyless bulk.
- **ADEME DPE open data** (data.ademe.fr, keyless): per certificate year built, building type, envelope.

## Netherlands [live]

- **Kadaster BRK parcels** (WFS `service.pdok.nl/kadaster/kadastralekaart/wfs/v5_0`, or OGC API
  `api.pdok.nl/kadaster/brk-kadastrale-kaart/ogc/v1/collections/perceel/items`, 0.5 s).
- **PDOK Luchtfoto** 8 cm RGB and CIR (`service.pdok.nl/hwh/luchtfotorgb/wms/v1_0`, `.../luchtfotocir/wms/v1_0`).
- **AHN** 0.5 m DSM and DTM (WCS `service.pdok.nl/rws/ahn/wcs/v1_0`).
- **3D BAG** (`https://api.3dbag.nl/collections/pand/items?bbox=<RD box>`; tiles and WFS for bulk):
  `b3_dak_type`, roof heights (`b3_h_dak_*`, `b3_h_nok`), flat vs pitched roof area, `b3_opp_scheidingsmuur`
  (party-wall area, a terrace/semi signal), `oorspronkelijkbouwjaar`. Large boxes can return server errors; page in
  small boxes.
- **BAG** (`api.pdok.nl/kadaster/bag/ogc/v2/collections/pand`): use per dwelling, floor area, year built.
- **BGT** (`api.pdok.nl/lv/bgt/ogc/v1/collections`) [read]: `wegdeel` (carriageway, footway, cycleway, bays, humps,
  with surface), `begroeidterreindeel`, `onbegroeidterreindeel`, `waterdeel`, walls and fences, trees, lamp posts,
  manholes, bins, cabinets, furniture, canopies, culverts. Half the rows are superseded versions: `eind_registratie`
  and `termination_date` must be empty. Public ground is complete, private yards (`erf`) are one piece.
- **AHN5 point cloud** [live, read]: `geotiles.citg.tudelft.nl/AHN5_T/<sheet>_<01-25>.LAZ`, 1 x 1.25 km, about
  300 MB; sheets from `service.pdok.nl/rws/ahn/atom/downloads/dsm_05m/kaartbladindex.json`, tiles numbered from the
  north-west.
- **Rotterdam Bomen** (data.overheid.nl) [read]: species, height class, crown, trunk. Other
  `SB_Infra` layers: lights, gullies, signs, markings, benches.
- **CBS Wijken en Buurten 2024 WFS** [live, read] (`demographics.rs`):
  `service.pdok.nl/cbs/wijkenbuurten/2024/wfs/v1_0` for mean household size, single-person share, children, seniors,
  cars per household, owner share and single-family share (filtering negative sentinel codes).

## Germany

- **Sachsen (GeoSN)** [live, read]: ALKIS vereinfacht WFS
  (`geodienste.sachsen.de/aaa/public_alkis/vereinf/wfs`, box and CRS in EPSG:25833 only), LoD2 CityGML, DOM1 and DGM1 in
  2 km zips on `geocloud.landesvermessung.sachsen.de`, DOP20 RGB and CIR WMS.
- **Dresden** [live, read]: OGC API `kommisdd.dresden.de/net4/public/ogcapi/collections/`: `L1261` trees
  (species, age, height, crown, trunk), `L1512` buildings with storeys. Roof facets (`L1544`) and playgrounds (`L229`)
  are not read: LoD2 and OSM say the same.
- **Hessen**: DOP20 + CIR orthophotos (WMS `gds-srv.hessen.de/.../ogc-free-images.ows`); DOM1 + DGM1 (WCS
  `inspire-hessen.de/raster/dom1/ows`, `.../dgm1/ows`); ALKIS parcels answer in GML only.
- **State LoD2 building models** (CityGML, free bulk per state, 1–2 km tiles): `roofType` (1000 flat, 2100 shed,
  3100 gable, 3200 hip, 3300 half-hip, 3400 mansard, 3500 pyramid), `measuredHeight`, ALKIS `function`; storeys often
  empty; no year built. NRW (opengeodata.nrw.de), Berlin, Bayern (geodaten.bayern.de), Hessen, Niedersachsen,
  Sachsen-Anhalt, Rheinland-Pfalz, Saarland, Bremen, Schleswig-Holstein, Hamburg; Brandenburg, Sachsen, Thüringen,
  Mecklenburg-Vorpommern [unverified]; Baden-Württemberg unclear. BKG's national LoD2-DE is not public.
- **ALKIS parcels (Flurstücke)**: open in most states via WFS or bulk [unverified per state].
- **Zensus 2022 100 m Gitter** [live, read] (`demographics.rs`): Statistische Ämter Zensus 2022 100 m grid via Esri
  Deutschland FeatureServer (`Zensus2022_grid_final`: household size, age structure, ownership share, building era
  distribution; vehicle ownership is not published in Zensus 2022 so `no_car`/`second_car` remain `None` and fall back
  to the national `DE` row in `households.ron` or modelled fallback).
- Other state orthophotos and DSMs: search each state's geoportal (most publish DOP20 and DOM1).

## Belgium, Luxembourg, Switzerland, Austria

- **Flanders GRB** [live]: WFS `https://geo.api.vlaanderen.be/GRB/wfs`, layers `GRB:GBG` (buildings), `GRB:ADP`
  (parcels), `GRB:GBA` (annexes), `GRB:WGO` / `WBN` (roads); keyless. 3D GRB roof heights in bulk. Brussels UrbIS
  (with 3D). Wallonia PICC and federal CadGIS parcels [unverified].
- **Statbel** [docs]: building stock by statistical sector (closed / half-open / open, flats, construction period),
  income by sector.
- **Swiss GWR** [live]: `https://api3.geo.admin.ch/rest/services/ech/MapServer/identify?...&layers=all:ch.bfs.gebaeude_wohnungs_register`
  (LV95 box, 0.5 s, page with `limit`/`offset`); `gbauj` (year), `gbaup`, `gkat`, `gklas` (1110 single-dwelling, 1121
  two-dwelling, 1122 three-plus), `gastw` (storeys), `ganzwhg`, `garea`, heating. Bulk `https://public.madd.bfs.admin.ch/ch.zip`
  (950 MB) or per canton. **swissBUILDINGS3D 3.0** (LoD2 roofs, data.geo.admin.ch STAC, keyless). Read by
  `swiss.rs` with geometry in WGS84 (`sr=4326&returnGeometry=true&geometryFormat=geojson`): classes retype OSM's
  buildings (flats tagged `residential`, a house tagged `apartments`, garages tagged `yes`), and a parcel with no
  registered home is not a home's lot.
- **swissSURFACE3D** [live, used]: STAC `https://data.geo.admin.ch/api/stac/v0.9/collections/ch.swisstopo.swisssurface3d`,
  1 km tiles of zipped LAS 1.2 (about 137 MB each) in LV95, classified (1 unclassified, 2 ground, 3 vegetation, 6 building,
  9 water, 17 bridge), about 13-20 returns per m², flights 2017-2023 (Bern 2023-03-22, leaf-off). `swiss.rs` takes the
  newest flight per tile, unzips it (`swiss::unzip_first`, zip64 aware), reprojects by the rigorous LV95 projection
  (`swiss::lv95`, within 1 cm of PROJ) and thins it like 3DEP. Its vegetation class is reliable, so hedges are told
  from fences by class (`Grids::veg_classed`; IGN LiDAR HD too).
- **SWISSIMAGE 10 cm** [live, used]: WMS `https://wms.geo.admin.ch/` layer `ch.swisstopo.swissimage` (EPSG:4326, up to
  10,000 px), keyless; the flight year per 1 km tile from the identify layer `ch.swisstopo.images-swissimage-dop10.metadata`
  (`datenstand`; Bern 2024). Also STAC COGs `ch.swisstopo.swissimage-dop10`. No near-infrared.
- **Amtliche Vermessung (AV)** [live, used]: WFS `https://wfs.geodienste.ch/av_0/deu` (keyless for Bern and most
  cantons), GeoJSON only as `OUTPUTFORMAT=application/json; subtype=geojson`, `SRSNAME=EPSG:4326` gives lon/lat. Layers
  `RESF` (parcels: a `parcels::PROVIDERS` entry), `LCSF` (land cover: `Gebaeude` with `GWR_EGID`, `Wasserbecken`
  pools, gardens, paved), `SOSF` (single objects: `Unterstand` shelters, `Mauer` walls, mostly retaining walls at
  ground level). Its building outlines replace OSM's where they differ (IoU under 0.8) and fill buildings OSM lacks.
- **Swiss ARE Traffic Load & Open Transport Data** [live, read] (`traffic.rs`, `transit.rs`):
  `api3.geo.admin.ch` (`ch.are.belastung-personenverkehr-strasse`) for street AADT; `transport.opendata.ch` as transit
  stop fallback.
- **Stadt Bern tree register** (Baumkataster WFS at map.bern.ch): answers scripted clients with an access-denied
  page; not used.
- **Austria**: BEV Katastralmappe parcels (GPKG at data.bev.gv.at) [docs]; building age and use via DBSM
  Austria or Vienna open data; Statistik Austria grids [unverified].
- **Luxembourg**: geoportail.lu open data (buildings, cadastre, LiDAR) [unverified].

## Spain, Portugal, Italy

- **Spain Catastro INSPIRE** [live: feed]: buildings Atom `https://www.catastro.hacienda.gob.es/INSPIRE/buildings/ES.SDGC.BU.atom.xml`
  → per province → per municipality zip. `Building`: `dateOfConstruction`, `currentUse`, `numberOfDwellings`;
  `BuildingPart`: `numberOfFloorsAboveGround`. Parcels under `/INSPIRE/CadastralParcels/`. A few MB per town. The bbox
  WFS (`ovc.catastro.meh.es/INSPIRE/wfsBU.aspx`) rejects every request tried; use the zips. Navarra and the Basque
  provinces run their own services. Income: INE "Atlas de distribución de renta" per census section. Orthophotos and
  LiDAR: PNOA (CNIG) [unverified access].
- **Portugal**: INE BGRI 2021 census subsections (keyless GPKG: buildings by period, floors, residential use,
  tenure) [docs]; cadastre partly digital (BUPi); DBSM Portugal.
- **Italy**: Agenzia delle Entrate cadastral cartography (bulk GML of parcels and buildings per region
  since Feb 2025, plus a parcel WFS) [docs]; ISTAT census sections (buildings by material, epoch, floors) [docs];
  regional topographic databases (Lombardia DBT, Piemonte BDTRE, Emilia-Romagna) with building use and height; DBSM
  Italy.

## Nordics

- **Denmark BBR**: Datafordeler (`https://wfs.datafordeler.dk/bbr/wfs`, `bbr:Bygning_Current`, or GraphQL), **KEY**
  (free user and API key). Year built, use (120 detached, 130/131 terraced, 140 flats), wall material, roof material,
  storeys, built area [field names unverified]. Matrikel parcels also via Datafordeler.
- **Sweden**: Lantmäteriet building vectors with purpose (detached, linked, terraced, flats), open under EU HVD rules,
  via Geotorget **KEY** [docs]. SCB PxWeb API (keyless): DeSO tenure, dwelling type, income.
- **Norway**: Kartverket Matrikkelen building points (`bygningstype`: 111 detached, 121 two-dwelling, 131 terraced,
  142 block) and Eiendomskart Teig parcels via Geonorge [unverified]. FKB-Bygning is restricted. SSB grids
  keyless.
- **Finland**: Statistics Finland Paavo postal-area data (WFS `geo.stat.fi/geoserver/postialue/wfs`, keyless) [live]:
  income, tenure, dwelling type, building age. MML topographic database (use class, storeys) **KEY**; Helsinki HSY
  building WFS (year, facade material, storeys) [unverified]; national Ryhti interfaces [unverified].

## Australia and New Zealand

- **Parcels**: NSW cadastre (`portal.spatial.nsw.gov.au/.../NSW_Land_Parcel_Property_Theme/FeatureServer/8`),
  Queensland (`spatial-gis.information.qld.gov.au/.../LandParcelPropertyFramework/MapServer/8`); Vicmap Property via
  `opendata.maps.vic.gov.au` WFS [unverified layer]; South Australia via data.sa.gov.au; WA
  Landgate SLIP **KEY**.
- **Imagery**: NSW 7 cm (`maps.six.nsw.gov.au/.../NSW_Imagery/MapServer`), Queensland 10 cm
  (`spatial-img.information.qld.gov.au/.../LatestStateProgram_AllUsers/ImageServer`), both RGB only.
- **Elevation**: no keyless 1 m surface model (ELVIS needs an order form; Queensland has a 1 m DTM only).
- **ABS Census 2021 SA2** [live, read] (`demographics.rs`): SA2 lookup from
  `geo.abs.gov.au/arcgis/rest/services/ASGS2021/SA2/MapServer/0/query` + ABS SDMX Data API
  (`https://data.api.abs.gov.au/rest/data/`: `C21_G02_SA2`, `C21_G35_SA2`, `C21_G34_SA2`, `C21_G37_SA2`, `C21_G36_SA2`,
  `C21_G01_SA2`) for household size, vehicles, tenure, dwelling structure and age shares. No dwelling age.
- **Geoscape Buildings** (age, roof material, pools): paid.
- **New Zealand**: LINZ `nz-imagery` and `nz-elevation` public S3 buckets (COGs, keyless) [live]; LINZ Data
  Service building outlines and parcels **KEY**; Stats NZ Aotearoa Data Explorer **KEY**, bulk CSVs [unverified].

## Unavailable / skipped keyless sub-categories

The following candidate sub-categories could not be wired keyless end-to-end; each falls back cleanly to open global
sources, `households.ron`, or a holdout-clean modelled fallback (`priors.rs`):

- **US `api.census.gov` direct ACS API**: returns an HTML `Missing Key` error without an API key; solved via keyless
  TigerWeb + Esri Living Atlas ACS FeatureServers.
- **UK EPC (`epc.opendatacommunities.org`)**: requires user registration and HTTP Basic token authentication.
- **Canada StatCan DA Census 2021 & New Zealand Stats NZ Meshblock**: no uniform keyless per-bbox REST API returning
  household size and vehicle availability; fall back to `households.ron` and `demographics_fallback.json`.
- **Dynamic World / Google Earth Engine & <0.3 m commercial satellite imagery**: gated behind GCP auth or paid
  licenses; ESA WorldCover 10 m S3 COGs and Esri World Imagery (~0.6 m) serve as keyless global fallbacks.
- **Underground municipal storm-drain / sewer pipe networks & local low-voltage power/telecom poles**: no national or
  global open API exists (partially covered where cities publish open ArcGIS layers, FR BD TOPO subterranean
  watercourses and HIFLD/BD TOPO transmission lines).
- **Open-Meteo Archive API**: avoided due to strict HTTP 429 rate limits; NASA POWER Climatology is keyless, public
  domain and global.
- **US FHWA National HPMS single-layer service**: `HPMS_Public_Release` returned HTTP 499 (`Token Required`),
  `HPMS_National_2024_FullJoin_FHWA` timed out on spatial queries, and `HPMS_FULL_NC_2023/2025` returned HTTP 500;
  replaced with 7 fast open State DOT ArcGIS FeatureServers (`models/aadt.json`), UK DfT AADF, and Swiss ARE.
- **National / global municipal waste-collection schedules**: no uniform open API exists beyond municipal spatial
  layers (DC, Seattle, NYC); elsewhere `TownPlan` keeps its deterministic weekday fallback.
- **Pedestrian / commercial footfall counts**: no open keyless national or global API exists; omitted rather than
  synthesized.

## Accounts and keys to ask the user about

| Source | What it gives | What is needed |
|---|---|---|
| England and Wales EPC | age band, built form, wall and roof type, tenure for ~2/3 of homes | GOV.UK One Login account (free) |
| Denmark BBR (Datafordeler) | year, wall and roof material, use per building | user and API key (free) |
| Sweden Lantmäteriet (Geotorget) | building purpose, parcels | Geotorget account (free under HVD) |
| LINZ Data Service (NZ) | building outlines, parcels | account and API key (free) |
| Stats NZ Aotearoa Data Explorer | SA1 census | API subscription key (free) |
| Finland MML OGC API | building use class, storeys | API key (free) |
| SEAI BER research tool (IE) | dwelling age and type | registration [unverified] |
| US Census Bureau API | ACS tables (Census Reporter serves them without a key) | API key (free) |
| WA Landgate SLIP | parcels | account |
| BDNB Open Plus (FR) | higher rate limit | paid |
| California High-resolution Imagery Program (Hexagon 2024, 15 cm statewide; `services.hxgncontent.com/streaming/wmts`) | sharp 2024 imagery of every California square | a government (county or state) account; answers 401 without one |
| Mapillary | street-level photos: walls, fences, storeys, street furniture | free developer client token |
| KartaView | street-level photos | account and API key |
