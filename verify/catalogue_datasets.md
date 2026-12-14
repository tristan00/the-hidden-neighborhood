# v13 Candidate Catalog: Verified Distinct Keyless Geospatial Datasets

Total distinct new keyless datasets: **1132** across **238** unique hosts, strictly filtered for urban 3D reconstruction relevance and deduplicated by normalized service endpoint and organization-theme. Zero same-endpoint layer duplicates, zero multi-year duplicates from the same organization, zero overlap with existing `crates/area_describer/models/*.json`, and zero API keys required.

## Category Breakdown

| Category | Unique Datasets |
|---|---:|
| Barriers, Fences & Retaining Walls | 25 |
| Building Footprints & 3D LoD2 | 127 |
| Elevation, DSM, DTM & LiDAR | 303 |
| High-Res Orthophotos | 117 |
| Keyless Street-Level Imagery | 10 |
| Land Cover, Impervious & Water | 45 |
| Parcels & Cadastral | 113 |
| Roads, Driveways & Parking | 82 |
| Sidewalks, Curbs & Crosswalks | 66 |
| Street Trees & Canopy | 90 |
| Traffic Signs, Signals & AADT | 51 |
| Transit Stops & Routes | 103 |
| Total | 1132 |

## Barriers, Fences & Retaining Walls - 25 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | Retaining Wall 2016 | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/yG5s3afENB5iO9fj/arcgis/rest/services/RETAINING_WALL_2016/FeatureServer |
| 2 | Retaining Walls | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/Retaining_Walls_/FeatureServer |
| 3 | Retaining_Walls | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Cif2vyIafUMtRuVN/arcgis/rest/services/Retaining_Wall/FeatureServer |
| 4 | SW GAM Retaining Walls | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/r4A0V7UzH9fcLVvv/arcgis/rest/services/RatedRetainingWalls/FeatureServer |
| 5 | FencesDescription | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/WQ9KVmV6xGGMnCiQ/arcgis/rest/services/FencesDescription/FeatureServer |
| 6 | MSP Fence Posts | ArcGIS FeatureServer | ArcGIS Open Data | https://services7.arcgis.com/KCrW25u6zJbmabB5/arcgis/rest/services/MSP_Fence_Posts/FeatureServer |
| 7 | FDOT ANIMAL FENCE PROJECT | ArcGIS FeatureServer | ArcGIS Open Data | https://services7.arcgis.com/f4diowh62ikfhgaw/arcgis/rest/services/FDOT_ANIMAL_FENCE_PROJECT/FeatureServer |
| 8 | Fences | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/ePzCWD2awZlZQ5jd/arcgis/rest/services/Fences/FeatureServer |
| 9 | Guardrails | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Guardrails/FeatureServer |
| 10 | GuardRails | ArcGIS MapServer | ArcGIS Open Data | https://gis.cedarparktexas.gov/mapping/rest/services/VIEW/Guardrails/MapServer |
| 11 | NC Guardrail_Assessment | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/NuWFvHYDMVmmxMeM/arcgis/rest/services/Guardrail_Assessment/FeatureServer |
| 12 | Guardrails | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/Guardrails_/FeatureServer |
| 13 | Damaged Guardrail | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/m0skr7SJ35eSV0W6/arcgis/rest/services/INDOTGenDef_RO/FeatureServer |
| 14 | Guardrail Features View | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/zow9Ot3ujGSyJI3C/arcgis/rest/services/Guardrail_Features_View/FeatureServer |
| 15 | Madison County Guardrail | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/HCOT30BFUWvevW8A/arcgis/rest/services/Madison_County_Guardrail/FeatureServer |
| 16 | Soundwalls 57_60 | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/kXwWWeP6QRuTrV6b/arcgis/rest/services/Soundwalls_57_60/FeatureServer |
| 17 | Sound Walls _Updated 2024_ | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/TNoJFjk1LsD45Juj/arcgis/rest/services/Sound_Walls__Updated_2024_/FeatureServer |
| 18 | Sound Walls | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/OPmRdssd8jj0bT5H/arcgis/rest/services/Sound Walls/FeatureServer |
| 19 | SOUND WALLS VIEW | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/mB6GMjOL4lVKAyZO/arcgis/rest/services/SOUND_WALLS_VIEW/FeatureServer |
| 20 | Sound Wall | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/yfalcTIlueMdl9fz/arcgis/rest/services/Sound_Wall/FeatureServer |
| 21 | SeaWallTile_2020 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/D8JllYrM6IjqoX8o/arcgis/rest/services/SeaWallTile_2020/MapServer |
| 22 | SeaWallFs | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/D8JllYrM6IjqoX8o/arcgis/rest/services/SeaWallFs/FeatureServer |
| 23 | seawall components | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/5Gtv38l8677OspKm/arcgis/rest/services/seawall_components/FeatureServer |
| 24 | Foreshore seawall areas | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/3vStCH7NDoBOZ5zn/arcgis/rest/services/ForeshoreSetback_CityPlan_V6/FeatureServer |
| 25 | Piers Seawalls polygons | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/ns1EEubdWeIzN6zU/arcgis/rest/services/Piers_Seawalls_polygons/FeatureServer |

## Building Footprints & 3D LoD2 - 127 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | USA Structures | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/FiaPA4ga0iQKduv3/arcgis/rest/services/USA_Structures_View/FeatureServer |
| 2 | Microsoft Building Footprints - Features | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/P3ePLMYs2RVChkJx/arcgis/rest/services/MSBFP2/FeatureServer |
| 3 | Building | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/oegdSE8JU1e7fUHu/arcgis/rest/services/UC_Buildings/FeatureServer |
| 4 | NYCityMap - Building Information | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/yG5s3afENB5iO9fj/arcgis/rest/services/BUILDING_view/FeatureServer |
| 5 | BuildingFootprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/TsynfzBSE6sXfoLq/ArcGIS/rest/services/Planimetric/FeatureServer/0 |
| 6 | NYS Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/EbVsqZ18sv1kVJ3k/arcgis/rest/services/NYS_Building_Footprints/FeatureServer |
| 7 | Landmarks and Government Buildings | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/FiaPA4ga0iQKduv3/arcgis/rest/services/Structures_Landmarks_v1/FeatureServer |
| 8 | BAG - pand | ArcGIS FeatureServer | ArcGIS Open Data | https://basisregistraties.arcgisonline.nl/arcgis/rest/services/BAG/BAGv3/FeatureServer/4 |
| 9 | OS OpenMap Local Buildings | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/qHLhLQrcvEnxjtPr/arcgis/rest/services/OS_OpenMap_Local_Buildings/FeatureServer |
| 10 | Building Footprints 2010 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/YBWrN5qiESVpqi92/ArcGIS/rest/services/NC_Risk_Building_Footprints/FeatureServer/0 |
| 11 | BuildingFootprints_layer | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/TsynfzBSE6sXfoLq/arcgis/rest/services/Planimetric_ProdA/FeatureServer/0 |
| 12 | Law Enforcement Structures | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/FiaPA4ga0iQKduv3/arcgis/rest/services/Structures_Law_Enforcement_v1/FeatureServer |
| 13 | Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/2p89s65aBU4qN9v4/arcgis/rest/services/Building_Footprints/FeatureServer |
| 14 | NYCHA Buildings | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/0mhlGDIUKwQF6tnJ/arcgis/rest/services/NYCHA_Building_PublicNoFilter/FeatureServer |
| 15 | Maui County Buildings circa 2020 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/fsrDo0QMPlK9CkZD/arcgis/rest/services/MauiCountyBuildingFootprints2020/FeatureServer |
| 16 | Building_Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/0lW6bjFI0RIjy5uB/arcgis/rest/services/Building_Footprints/FeatureServer |
| 17 | Countywide Building Outlines 2014 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/RmCCgQtiZLDCtblq/arcgis/rest/services/Countywide_Building_Outlines/FeatureServer |
| 18 | Building Historic | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/yG5s3afENB5iO9fj/arcgis/rest/services/BUILDING_HISTORIC_view/FeatureServer |
| 19 | Building Footprint Database | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/McQ0OlIABe29rJJy/arcgis/rest/services/Building_Footprint_Database/FeatureServer |
| 20 | BuildingFootprint | ArcGIS FeatureServer | ArcGIS Open Data | https://ags3.scgov.net/server/rest/services/Hosted/BuildingFootprint/FeatureServer |
| 21 | Buildings NYC | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/at3rDjch5X7i9Bag/arcgis/rest/services/Buildings_NYC/FeatureServer |
| 22 | Building Footprints Sarpy County, NE | ArcGIS MapServer | ArcGIS Open Data | https://geodata.sarpy.gov/arcgis/rest/services/Cadastral/LandRecordsDynamic/MapServer/42 |
| 23 | Detroit Building Footprints Public Safety | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/qvkbeam7Wirps6zC/arcgis/rest/services/Detroit_Building_Footprints_Public_Safety/FeatureServer |
| 24 | Recreation Structures | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/FiaPA4ga0iQKduv3/arcgis/rest/services/Structures_Recreation_v1/FeatureServer |
| 25 | Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/jJfZghspGKh8J9Jm/arcgis/rest/services/Building_Footprints/FeatureServer |
| 26 | Statewide Building Footprints derived from Impervious Surfaces of New Jersey | ArcGIS MapServer | ArcGIS Open Data | https://mapsdep.nj.gov/arcgis/rest/services/Features/Structures/MapServer/8 |
| 27 | Buildings | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/1D6fPUXAJ2SFlTrP/arcgis/rest/services/Buildings/FeatureServer |
| 28 | Parcels, City Limits, Building Footprints, and Streets | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/9GbPfrQRyZbRsXU4/arcgis/rest/services/Basemap_Layer/FeatureServer |
| 29 | Basemap Features | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/nwPkaLXTDexHnmsW/arcgis/rest/services/Buildings_at_the_University_of_North_TexasA_WFL1/FeatureServer |
| 30 | Large Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/CRjnKyCe3OfYTMC3/arcgis/rest/services/Building_Footprints_2023/FeatureServer |
| 31 | Linn County Destroyed Structures Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/uUvqNMGPm7axC2dD/arcgis/rest/services/Linn_County_Destroyed_Structures_Public/FeatureServer |
| 32 | DT210 - Maui - Affected Building Footprints - View | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/KxdxEENNmnYRWfSd/arcgis/rest/services/DT210_Maui_Affected_Building_Footprints_View/FeatureServer |
| 33 | UWM Buildings for Labels | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/O7h3OCRVxKceyg19/arcgis/rest/services/UWMbldgs_spring2017_1/FeatureServer |
| 34 | Building Footprints | ArcGIS MapServer | ArcGIS Open Data | https://maps2.dcgis.dc.gov/dcgis/rest/services/DCGIS_DATA/Facility_and_Structure/MapServer/1 |
| 35 | Lenawee Building DB Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/mjEvhc9AE3ceAXtG/arcgis/rest/services/Lenawee_Building_DB_Public/FeatureServer |
| 36 | Buildings and Housing | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/k3vhq11XkBNeeOfM/arcgis/rest/services/BuildingAndHousing/FeatureServer |
| 37 | Building Footprints in the City of Quinte West | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/cpi3xYswHz1VWunb/arcgis/rest/services/large_buildings_2019/FeatureServer |
| 38 | Buildings | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/ebkxxNZzyEryhBeM/arcgis/rest/services/Buildings/FeatureServer |
| 39 | NYSERDA Building footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://gisservices.its.ny.gov/arcgis/rest/services/BuildingFootprints/FeatureServer/1 |
| 40 | Buildings | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/ePzCWD2awZlZQ5jd/arcgis/rest/services/Buildings/FeatureServer |
| 41 | BuildingSeptember2023 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/5iWzb1srkjPDXmpL/arcgis/rest/services/BuildingSeptember2023/FeatureServer |
| 42 | Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/beYj0ONLvCt8qxHA/arcgis/rest/services/Building_Footprints/FeatureServer |
| 43 | Buildings Active | ArcGIS MapServer | ArcGIS Open Data | https://services.gis.msu.edu/ags-infrastructure/rest/services/Infrastructure/Buildings/MapServer/1 |
| 44 | Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/p44fQSGBTnSRR4hh/arcgis/rest/services/Building_Footprints/FeatureServer |
| 45 | Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/HdTo6HJqh92wn4D8/arcgis/rest/services/Building_Footprints_view/FeatureServer |
| 46 | Building Metrics Germany | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/jUpNdisbWqRpMo35/arcgis/rest/services/Gebäude_Deutschland_2023/FeatureServer |
| 47 | Orange Factory Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/G5vR3cOjh6g2Ed8E/arcgis/rest/services/Orange_Factory_Project_Map_WFL1/FeatureServer |
| 48 | VT Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/BkFxaEFNwHqX3tAw/arcgis/rest/services/FS_VCGI_OPENDATA_STRUCTURES_POLY_SP_v1/FeatureServer |
| 49 | Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://gis.semcog.org/server/rest/services/Hosted/Buildings_2024/FeatureServer |
| 50 | Property - Structures - Static - Point - Building Type Points R9 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/XG15cJAlne2vxtgt/arcgis/rest/services/Property_Structures_Static_Points_Building_Type_R9/FeatureServer |
| 51 | Building Footprints 2020 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/fsrDo0QMPlK9CkZD/arcgis/rest/services/LiDAR_Building_Footprints/FeatureServer |
| 52 | Building_Polygons | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/In9TiV3Fv4nmmrag/arcgis/rest/services/Building_Polygons/FeatureServer |
| 53 | Buildings | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/11XBiaBYA9Ep0yNJ/arcgis/rest/services/Buildings/FeatureServer |
| 54 | Building Footprint 2D | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/8Pc9XBTAsYuxx9Ny/arcgis/rest/services/BuildingFootprint2D_gdb/FeatureServer |
| 55 | Buildings Pavement Area - Sandy Springs, Georgia hosted | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/buITjRsK0rZsAXbQ/arcgis/rest/services/Buildings_Pavement_Area_FME/FeatureServer |
| 56 | Building Footprints - Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/08bk1ZSzqef9JX5q/arcgis/rest/services/BuildingFootprints_Public/FeatureServer |
| 57 | District of Lake Country Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services7.arcgis.com/s787ID5Rs3GKchXK/arcgis/rest/services/DLC_Building/FeatureServer |
| 58 | City of Brantford Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/aji2lCmjXt0KpGzI/arcgis/rest/services/OP_Building_Footprints/FeatureServer |
| 59 | Automatically Extracted Buildings | GPKG | open.canada.ca | https://download-telecharger.services.geo.ca/pub/nrcan_rncan/extraction/auto_building/gpkg |
| 60 | Nova Scotia Topographic DataBase - Buildings Poly Layer | GEOJSON | open.canada.ca | https://data.novascotia.ca/api/geospatial/t5xr-fjkr?method=export&format=GeoJSON |
| 61 | New Brunswick Buildings | GEOJSON | open.canada.ca | https://gnb.socrata.com/api/geospatial/madh-dz8v?method=export&format=GeoJSON |
| 62 | Building reference system — Ville de Laval | GEOJSON | open.canada.ca | https://www.donneesquebec.ca/recherche/dataset/2750835b-95d4-406a-89e5-f2f03504511e/resource/28bba029-dcfd-4257-b53a-f18e3260b2e6/download/referentiel-batiment.geojson |
| 63 | Building | GEOJSON | open.canada.ca | https://www.donneesquebec.ca/recherche/dataset/0258f4db-cbe9-47af-9c56-029c6295c443/resource/c6e4e698-10d5-47b8-afff-eb76b21b3310/download/sag_batiment.geojson |
| 64 | buildings | ESRI REST | open.canada.ca | https://services3.arcgis.com/qsNXG7LzoUbR4c1C/arcgis/rest/services/Batiment/FeatureServer/0 |
| 65 | Polygons of footprints on the ground of buildings - Saint-Hyacinthe | GEOJSON | open.canada.ca | https://arcgis.st-hyacinthe.ca/server/rest/services/ISOGEO_SigimProd_Features/FeatureServer/20/query?where=1=1&outFields=*&returnGeometry=true&f=geojson |
| 66 | Berlin 3D LoD2 CityGML Open Data | OGC WFS / LoD2 | Berlin Geoportal | https://gdi.berlin.de/services/wfs/alkis_gebaeude |
| 67 | Hamburg 3D LoD2 Building Registry | OGC WFS / LoD2 | LGV Hamburg | https://geodienste.hamburg.de/HH_WFS_3D_Gebaeude_LoD2 |
| 68 | Hessen 3D LoD2 Building Registry | OGC WMS/WFS | HVBG Hessen | https://www.gds-srv.hessen.de/cgi-bin/lika-services/ogc-free-maps.ows |
| 69 | Sachsen 3D LoD2 Building Registry | OGC WMS / LoD2 | GeoSN Sachsen | https://geodienste.sachsen.de/wms_geosn_lod2/guest |
| 70 | Niedersachsen 3D LoD2 Building Registry | HTTP CityGML | LGLN Niedersachsen | https://opendata.lgln.niedersachsen.de/doorman/noauth/lod2_ni |
| 71 | Baden-Wuerttemberg 3D LoD2 Building Registry | OGC WFS / LoD2 | LGL BW | https://owsproxy.lgl-bw.de/owsproxy/wfs/WFS_LGL-BW_ALKIS_Gebaeude |
| 72 | Rheinland-Pfalz 3D LoD2 Building Registry | OGC WFS / LoD2 | LVermGeo RLP | https://geo5.service24.rlp.de/wfs/hausumringe_rlp.fcgi |
| 73 | Schleswig-Holstein 3D LoD2 Building Registry | OGC WMS / LoD2 | LVermGeo SH | https://service.gdi-sh.de/WMS_SH_FD_LoD2 |
| 74 | Thueringen 3D LoD2 Building Registry | OGC WFS / LoD2 | TLBG Thueringen | https://www.geoproxy.geoportal-th.de/geoproxy/services/ADV_LOD2 |
| 75 | Estonia Maa-amet 3D LoD2 Buildings | REST / CityGML | Estonian Land Board | https://inaadress.maaamet.ee/inaadress/gazetteer |
| 76 | Poland GUGiK 3D LoD2 Buildings WFS | OGC WFS / LoD2 | GUGiK Poland | https://mapy.geoportal.gov.pl/wss/ext/KrajowaIntegracjaEwidencjiGruntow |
| 77 | Flanders 3D GRB Buildings WFS | OGC WFS / 3D | Digitaal Vlaanderen | https://geo.api.vlaanderen.be/GRB/wfs |
| 78 | Spain Catastro INSPIRE Buildings WFS | INSPIRE WFS | Catastro Spain | http://ovc.catastro.meh.es/INSPIRE/wfsBU.aspx |
| 79 | GlobalBuildingAtlas LoD1/2 TUM | GeoParquet | TUM | https://mediatum.ub.tum.de/1782307 |
| 80 | Building Footprints | ArcGIS MapServer | ArcGIS Hub | https://gisweb.tecumseh.ca/arcgis/rest/services/OpenDataMaps/OpenDataMAP_InfraZonePropBound_Layers/MapServer/34 |
| 81 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/mrvsguor7fEXSaqM/arcgis/rest/services/Building_Footprints/FeatureServer/44 |
| 82 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/FLM8UAw9y5MmuVTV/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 83 | Building FootPrints | ArcGIS MapServer | ArcGIS Hub | https://gismaps.flower-mound.com/wafmp/rest/services/Basemap/Planimetrics_MS/MapServer/1 |
| 84 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services8.arcgis.com/8PAo5HGmvRMlF2eU/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 85 | Salt Lake County Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/DJP723NX3ukQ2LtF/arcgis/rest/services/SLCo_BuildingFootprints/FeatureServer/0 |
| 86 | Lehighton Building Footprints CP | ArcGIS FeatureServer | ArcGIS Hub | https://gis.carboncounty.com/arcgis/rest/services/Lehighton_Building_Footprints_CP/FeatureServer/0 |
| 87 | Building Footprints | ArcGIS MapServer | ArcGIS Hub | https://mapping.kenoshacountywi.gov/server/rest/services/Interactive_Mapping/Buildings/MapServer/0 |
| 88 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/nAPVXppTJAHM40Se/arcgis/rest/services/Building_Footprints/FeatureServer/3 |
| 89 | Manitowoc City - Building Footprints | ArcGIS MapServer | ArcGIS Hub | https://citygis.manitowoc.org/arcgis/rest/services/ParcelMaster/BuildingFootprints/MapServer/0 |
| 90 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/hM5ymMLbxIyWTjn2/arcgis/rest/services/BldgRoof/FeatureServer/0 |
| 91 | State Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/PwY9ZuZRDiI5nXUB/arcgis/rest/services/State_Building_Footprints/FeatureServer/0 |
| 92 | Building Footprints | ArcGIS MapServer | ArcGIS Hub | https://gis.sanjuancountywa.gov/arcgis/rest/services/Polaris/Buildings/MapServer/3 |
| 93 | City of Milton's Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://gis.miltonga.gov/arcgis/rest/services/Miltons_Building_Footprints/FeatureServer/76 |
| 94 | Building Footprints | ArcGIS MapServer | ArcGIS Hub | https://gis.lincoln.ne.gov/public/rest/services/BuildingSafety/BuildingFootprints/MapServer |
| 95 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/8xmMYBLanDLIUCUt/arcgis/rest/services/Building_Footprints_viewer/FeatureServer/0 |
| 96 | Building Footprints Open Data View | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/vJlmDE1PmdTcJF0N/arcgis/rest/services/Building_Footprints_View/FeatureServer/0 |
| 97 | Canmore Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/USaXRc3mZF0nhsUu/arcgis/rest/services/Canmore_Building_Footprints/FeatureServer/0 |
| 98 | 27003.038 - Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/4qIOeADCgonipFEW/arcgis/rest/services/Building_Footprints/FeatureServer/6 |
| 99 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/ovln19YRWV44nBqV/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 100 | Building Foot Prints | ArcGIS MapServer | ArcGIS Hub | https://utility.arcgis.com/usrsvcs/servers/a33f54e5110c42be8de62a40bdb41aeb/rest/services/Public/BuildingFootPrints/MapServer/0 |
| 101 | Building Footprints DS | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/NeqUvyCk0dGfMzvP/arcgis/rest/services/Building_Footprints_DS/FeatureServer |
| 102 | Building Footprints 2017 | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/3fjYPqJf7qalQMlb/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 103 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/G9FKQ0xH9VagrUos/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 104 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/EhVTEJ0Ki1rmDSHF/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 105 | Building Footprints | ArcGIS MapServer | ArcGIS Hub | https://gis.co.campbell.va.us/arcgis/rest/services/Public_Data/Building_Footprints/MapServer/0 |
| 106 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services9.arcgis.com/WAqWnERqM2ce1oen/arcgis/rest/services/Building_Footprints/FeatureServer/65 |
| 107 | Meridian Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/AutSHdEbRDZToajo/arcgis/rest/services/Meridian_Building_Footprints/FeatureServer/0 |
| 108 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/4nU7cbKqLfftauX2/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 109 | Building Footprints Hosted | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/QgJmoTzlT6vrCJS8/arcgis/rest/services/Building_Footprints/FeatureServer/10 |
| 110 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/2pbkyZtgsuWoNVtB/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 111 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services9.arcgis.com/Vgz09AKGm0VOIH8X/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 112 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/z8Nbx7hh0fUU8eDy/arcgis/rest/services/Building_Footprints/FeatureServer/23 |
| 113 | Building Footprints | ArcGIS MapServer | ArcGIS Hub | https://mapservices.gov.yk.ca/arcgis/rest/services/GeoYukon/GY_PeopleStructures/MapServer/2 |
| 114 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/UAsvVbK8QjNQizHD/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 115 | Naperville building footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/V6ZHFr6zdgNZuVG0/arcgis/rest/services/Naperville_building_footprints/FeatureServer/0 |
| 116 | Building Footprints public view | ArcGIS FeatureServer | ArcGIS Hub | https://services5.arcgis.com/IZ8QFYP84iubFqmi/arcgis/rest/services/Building_Footprints_public_view/FeatureServer/0 |
| 117 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://maps.cogs.us/server/rest/services/Basemap/BuildingFootprints/FeatureServer |
| 118 | Building Footprints 2025 | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/9RL0UDVaNxg1PvwI/arcgis/rest/services/Building_Footprints_2025/FeatureServer/13 |
| 119 | Building Footprints NB | ArcGIS FeatureServer | ArcGIS Hub | https://services9.arcgis.com/8NmlvbJP7GiTD9uZ/arcgis/rest/services/Building_Footprints_NB/FeatureServer/6 |
| 120 | Building Footprints SCS | ArcGIS FeatureServer | ArcGIS Hub | https://services9.arcgis.com/8NmlvbJP7GiTD9uZ/arcgis/rest/services/Building_Footprints_SCS/FeatureServer/4 |
| 121 | Building Footprints | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/r6QlyAADl0kfhp1m/arcgis/rest/services/Building_Footprints/FeatureServer/0 |
| 122 | Building Footprints | ArcGIS MapServer | ArcGIS Hub | https://gis.winchesterva.gov/arcgis/rest/services/Winchester/BuildingFootprints/MapServer/0 |
| 123 | Building Footprints Hosted | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/oAoeYJ1kqmAwcEC2/arcgis/rest/services/Building_Footprints_Hosted/FeatureServer/0 |
| 124 | Building Footprints DL | ArcGIS MapServer | ArcGIS Hub | https://gis-agol.fauquiercounty.gov/arcgis/rest/services/WebMapServices/Building_Footprints_DL/MapServer/0 |
| 125 | Building Footprints | ArcGIS MapServer | ArcGIS Open Data | https://gis.wcc.govt.nz/arcgis/rest/services/PropertyAndBoundaries/BuildingFootprints/MapServer |
| 126 | Detroit Building Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/qvkbeam7Wirps6zC/arcgis/rest/services/Detroit_Building_Footprints_/FeatureServer |
| 127 | Building Footprints | ArcGIS MapServer | ArcGIS Open Data | https://gis.miottawa.org/arcgis/rest/services/HostedServices/BuildingFootprints/MapServer |

## Elevation, DSM, DTM & LiDAR - 303 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | AHN2 50cm ongefilterd | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN2_r/ImageServer |
| 2 | Terrain - Elevation Tinted Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://elevation.arcgis.com/arcgis/rest/services/WorldElevation/Terrain/ImageServer |
| 3 | AHN3 50cm maaiveld | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN3_i/ImageServer |
| 4 | AHN2 50cm maaiveld | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN2_i/ImageServer |
| 5 | AHN4 DSM 50cm | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN4_DSM_50cm/ImageServer |
| 6 | 2016 DEM Digital Elevation Model | ArcGIS ImageServer | ArcGIS Open Data | https://geoweb.martin.fl.us/raster/rest/services/DEM_2016/ImageServer |
| 7 | AHN4 DTM 50cm | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN4_DTM_50cm/ImageServer |
| 8 | AHN3 50cm ongefilterd | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN3_r/ImageServer |
| 9 | AHN5 DTM 50cm Bèta | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN5_DTM_50cm/ImageServer |
| 10 | AHN5 DSM 50cm Bèta | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN5_DSM_50cm/ImageServer |
| 11 | World Elevation GMTED | ArcGIS ImageServer | ArcGIS Open Data | https://landscape6.arcgis.com/arcgis/rest/services/World_Elevation_GMTED/ImageServer |
| 12 | AHN6 DTM 50cm Bèta | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN6_DTM_50cm/ImageServer |
| 13 | AHN6 DSM 50cm Bèta | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN6_DSM_50cm/ImageServer |
| 14 | Iowa - Color Hillshade 10-meter | ArcGIS ImageServer | ArcGIS Open Data | https://ortho.gis.iastate.edu/arcgis/rest/services/ortho/ned_10m/ImageServer |
| 15 | Terrain 3D | ArcGIS ImageServer | ArcGIS Open Data | https://elevation3d.arcgis.com/arcgis/rest/services/WorldElevation3D/Terrain3D/ImageServer |
| 16 | Elevation and Depth | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/70d65d421ec8458c95ded127fb91510f/rest/services/WorldElevation/TopoBathy/ImageServer |
| 17 | 2018 Digital Elevation Model DEM | ArcGIS ImageServer | ArcGIS Open Data | https://gisimageserver.leegov.com/imageserver/rest/services/LiDAR/DEM2018_1M_feet/ImageServer |
| 18 | DEM2019 | ArcGIS ImageServer | ArcGIS Open Data | https://gis2.sheboygancounty.com/publicgis1/rest/services/Elevation/DEM2019/ImageServer |
| 19 | USGS 3DEP Elevation - 30 m | ArcGIS ImageServer | ArcGIS Open Data | https://elevation.arcgis.com/arcgis/rest/services/NED30m/ImageServer |
| 20 | New Jersey 10ft Digital Elevation Model | ArcGIS ImageServer | ArcGIS Open Data | https://maps.nj.gov/arcgis/rest/services/Elevation/NJ_10ft_DEM/ImageServer |
| 21 | USA Average Wind Speed elevation 10-m to 200-m | ArcGIS ImageServer | ArcGIS Open Data | https://tiledimageservices.arcgis.com/P3ePLMYs2RVChkJx/arcgis/rest/services/US_Annual_Average_Wind_Speed/ImageServer |
| 22 | TopoBathy | ArcGIS ImageServer | ArcGIS Open Data | https://elevation.arcgis.com/arcgis/rest/services/WorldElevation/TopoBathy/ImageServer |
| 23 | Lidar Bare Earth Digital Elevation Model | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/ee0a762b06b74422a3067e29473d9b23/rest/services/GEOINFO/LidarBareEarthDigitalElevationModel/ImageServer |
| 24 | Wisconsin Hillshade from LiDAR | ArcGIS ImageServer | ArcGIS Open Data | https://dnrmaps.wi.gov/arcgis_image/rest/services/DW_Elevation/EN_Hillshade_from_LiDAR/ImageServer |
| 25 | Terrain proxy | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/391d4757de814f0e88d806f450340f5e/rest/services/WorldElevation/Terrain/ImageServer |
| 26 | Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://risegis.ri.gov/imgserver/rest/services/RIDEM/IMG_HillShades/ImageServer |
| 27 | Elevation | ArcGIS ImageServer | ArcGIS Open Data | https://risegis.ri.gov/imgserver/rest/services/RIDEM/IMG_Elevation/ImageServer |
| 28 | 20 Foot Contours | ArcGIS ImageServer | ArcGIS Open Data | https://services.nconemap.gov/secure/rest/services/Elevation/DEM03_Contours20_raster/ImageServer |
| 29 | Digital Terrain Model DTM, 2023 | ArcGIS ImageServer | ArcGIS Open Data | https://montgomeryplans.org/server9/rest/services/Elevation/countywide_dtm/ImageServer |
| 30 | Terrain2 | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/206fc1097fff4a55aa067a7a67f3e512/rest/services/WorldElevation/Terrain/ImageServer |
| 31 | Wisconsin DEM from LiDAR Units in Feet | ArcGIS ImageServer | ArcGIS Open Data | https://dnrmaps.wi.gov/arcgis_image/rest/services/DW_Elevation/EN_DEM_from_LiDAR_Feet/ImageServer |
| 32 | Wisconsin DEM from LiDAR Units in Meters | ArcGIS ImageServer | ArcGIS Open Data | https://dnrmaps.wi.gov/arcgis_image/rest/services/DW_Elevation/EN_DEM_from_LiDAR/ImageServer |
| 33 | Muskoka LiDAR DEM | ArcGIS ImageServer | ArcGIS Open Data | https://maps.muskoka.on.ca/server/rest/services/DEM/Muskoka_LiDAR_DEM/ImageServer |
| 34 | Shaded Relief | ArcGIS ImageServer | ArcGIS Open Data | https://gis2.sheboygancounty.com/publicgis1/rest/services/Elevation/ShadedRelief/ImageServer |
| 35 | CT 2023 Elevation - Hillshade SE | ArcGIS ImageServer | ArcGIS Open Data | https://cteco.uconn.edu/ctraster/rest/services/elevation/Hillshade_SE/ImageServer |
| 36 | Maryland LiDAR Statewide - DEM Feet | ArcGIS ImageServer | ArcGIS Open Data | https://mdgeodata.md.gov/lidar/rest/services/Statewide/MD_statewide_dem_ft/ImageServer |
| 37 | Maryland LiDAR Statewide - Slope RGB | ArcGIS ImageServer | ArcGIS Open Data | https://mdgeodata.md.gov/lidar/rest/services/Statewide/MD_statewide_slope_RGB/ImageServer |
| 38 | Lietuvos reljefo modelis DTM-LT-10m | ArcGIS ImageServer | ArcGIS Open Data | https://www.maps.lt/arcgis/rest/services/demo/Reljefas_10m/ImageServer |
| 39 | AHN2 5m | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN2_5m/ImageServer |
| 40 | CT 2023 Elevation - Hillshade NW | ArcGIS ImageServer | ArcGIS Open Data | https://cteco.uconn.edu/ctraster/rest/services/elevation/Hillshade/ImageServer |
| 41 | New Jersey 10ft Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://maps.nj.gov/arcgis/rest/services/Elevation/NJ_10ft_HSD/ImageServer |
| 42 | Lidar Digital Surface Model | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/46e4fc2e133148d281abc3bb082e5c1c/rest/services/GEOINFO/LidarDigitalSurfaceModel/ImageServer |
| 43 | CT 2023 Elevation - Slope | ArcGIS ImageServer | ArcGIS Open Data | https://cteco.uconn.edu/ctraster/rest/services/elevation/Slope/ImageServer |
| 44 | Elevation 90m | ArcGIS ImageServer | ArcGIS Open Data | https://geo.fas.usda.gov/arcgis1/rest/services/G_Elevation/WorldElevation_90m/ImageServer |
| 45 | Indiana DEM 2016-2020 | ArcGIS ImageServer | ArcGIS Open Data | https://di-ingov.img.arcgis.com/arcgis/rest/services/DynamicWebMercator/Indiana_2016_2020_DEM/ImageServer |
| 46 | 2 ft. Raster Contours from 3 ft. DEMs | ArcGIS ImageServer | ArcGIS Open Data | https://services.nconemap.gov/secure/rest/services/Elevation/DEM03_Contours2_raster/ImageServer |
| 47 | NC Digital Elevation Model - Shaded Relief | ArcGIS ImageServer | ArcGIS Open Data | https://services.gis.nc.gov/secure/rest/services/Elevation/DEM03_shaded_relief/ImageServer |
| 48 | 1 ft. Raster Contours from 3 ft. DEMs | ArcGIS ImageServer | ArcGIS Open Data | https://services.nconemap.gov/secure/rest/services/Elevation/DEM03_Contours1_raster/ImageServer |
| 49 | AHN4 DTM 5m | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN4_DTM_5m/ImageServer |
| 50 | LiDAR_DEM_Elevation_Exaggerated_IN | ArcGIS ImageServer | ArcGIS Open Data | https://maps.indiana.edu/arcgis/rest/services/ImageService/LiDAR_DEM_Elevation_Exaggerated_IN/ImageServer |
| 51 | IE GSI LiDAR Digital Terrain Model DTM Hillshade Transport Infrastructure Ireland TII 2m Irelan | ArcGIS ImageServer | ArcGIS Open Data | https://gsi.geodata.gov.ie/imagehost/rest/services/Lidar/IE_GSI_LiDAR_DTM_HS_TII_2m_IE26_ITM_MH_TIFF/ImageServer |
| 52 | USGS 3DEP Elevation Pop-Up | ArcGIS ImageServer | ArcGIS Open Data | https://elevation.nationalmap.gov/arcgis/rest/services/3DEPElevation/ImageServer |
| 53 | Terrain: Slope in Degrees | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/4f71764bfef24319bf15abb6d6f548b4/rest/services/WorldElevation/Terrain/ImageServer |
| 54 | VT Service - Lidar DEM Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://maps.vcgi.vermont.gov/arcgis/rest/services/EGC_services/IMG_VCGI_LIDARHILLSHD_WM_CACHE_v1/ImageServer |
| 55 | DEM Lidar | ArcGIS ImageServer | ArcGIS Open Data | https://gis.dogami.oregon.gov/arcgis/rest/services/lidar/DIGITAL_TERRAIN_MODEL_MOSAIC/ImageServer |
| 56 | Digital Elevation Models Global Mosaic Color Shaded Relief | ArcGIS ImageServer | ArcGIS Open Data | https://gis.ngdc.noaa.gov/arcgis/rest/services/DEM_mosaics/DEM_global_mosaic_hillshade/ImageServer |
| 57 | Elevation from Lidar 2013 to 2021 Image Service | ArcGIS ImageServer | ArcGIS Open Data | https://arcgisserver.digital.mass.gov/arcgisserver/rest/services/LiDAR/ELEVATION_LIDAR_INT_2013to2021/ImageServer |
| 58 | FL Peninsular Hx Michael Supplemental LiDAR 2020 | ArcGIS ImageServer | ArcGIS Open Data | https://ca.dep.state.fl.us/image/rest/services/FL_Peninsular_LiDAR/FL_Peninsular_Hx_Michael_Supplemental_LiDAR/ImageServer |
| 59 | IE GSI LiDAR Digital Surface Model DSM Hillshade Office of Public Works OPW National Aerial Sur | ArcGIS ImageServer | ArcGIS Open Data | https://gsi.geodata.gov.ie/imagehost/rest/services/Lidar/IE_GSI_LiDAR_DSM_HS_OPW_NASC_IE26_2m_ITM_MH_TIFF/ImageServer |
| 60 | IE GSI Photogrammetry Digital Surface Model DSM Hillshade 25cm Ireland ROI ITM MH TIFF | ArcGIS ImageServer | ArcGIS Open Data | https://gsi.geodata.gov.ie/imagehost/rest/services/Lidar/IE_GSI_Photogrammetry_DSM_HS_GSI_25cm_IE26_ITM_MH_TIFF/ImageServer |
| 61 | Northwest New Jersey Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://maps.nj.gov/arcgis/rest/services/Elevation/NW_HSD/ImageServer |
| 62 | LiDAR Digital Terrain Model - 2018 | ArcGIS ImageServer | ArcGIS Open Data | https://www.fairfaxcounty.gov/gisimagery/rest/services/LiDAR/2018_LiDAR_Digital_Terrain_Model/ImageServer |
| 63 | Lietuvos reljefo modelis DTM-LT-1m | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/fef66dec83c14b0295180ecafa662aa0/rest/services/DTM_LT2020/ImageServer |
| 64 | South Jersey Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://maps.nj.gov/arcgis/rest/services/Elevation/SJ_HSD/ImageServer |
| 65 | Northwest New Jersey Digital Elevation Model | ArcGIS ImageServer | ArcGIS Open Data | https://maps.nj.gov/arcgis/rest/services/Elevation/NW_DEM/ImageServer |
| 66 | South Jersey Digital Elevation Model | ArcGIS ImageServer | ArcGIS Open Data | https://maps.nj.gov/arcgis/rest/services/Elevation/SJ_DEM/ImageServer |
| 67 | Lidar Canopy Height Model | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/a101d33544a14064b4aa2c3c385a45ec/rest/services/GEOINFO/LidarCanopyHeightModel/ImageServer |
| 68 | Lidar Intensity | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/ead3511652084f65a8868ae8b48b5606/rest/services/GEOINFO/LidarIntensity/ImageServer |
| 69 | AHN3 5m - Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://ahn.arcgisonline.nl/arcgis/rest/services/Hoogtebestand/AHN3_5m/ImageServer |
| 70 | LIDAR Elevation | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/06beec213e2947d2a140d88e15808387/rest/services/WorldElevation/Terrain/ImageServer |
| 71 | RHSB hosted terrain layer | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/d04285ade0ee4784bf862ea015be3025/rest/services/WorldElevation/Terrain/ImageServer |
| 72 | DEM - 1 meter | ArcGIS ImageServer | ArcGIS Open Data | https://elevation.its.ny.gov/arcgis/rest/services/NYSGPO_ColumbiaRensselaer2015_1_meter/ImageServer |
| 73 | LiDAR-Derived Bare Earth NW Hillshade 2022 - NH | ArcGIS ImageServer | ArcGIS Open Data | https://granit24a.sr.unh.edu/image/rest/services/ImageServices/LiDAR_Bare_Earth_NW_HS_NH_2022_img/ImageServer |
| 74 | TopoBathy 3D | ArcGIS ImageServer | ArcGIS Open Data | https://elevation3d.arcgis.com/arcgis/rest/services/WorldElevation3D/TopoBathy3D/ImageServer |
| 75 | NC Digital Elevation Model - Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://services.gis.nc.gov/secure/rest/services/Elevation/DEM03_hillshade/ImageServer |
| 76 | 2007 Digital Elevation Model | ArcGIS ImageServer | ArcGIS Open Data | https://ags3.scgov.net/agsfed/rest/services/ImageServices/SarcoDem/ImageServer |
| 77 | IL_Statewide_Lidar_DEM_WGS_Hillshade_Complete | ArcGIS ImageServer | ArcGIS Open Data | https://data.isgs.illinois.edu/arcgis/rest/services/Elevation/IL_Statewide_Lidar_DEM_WGS/ImageServer |
| 78 | Iowa - LiDAR Color Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://agsvip.gis.iastate.edu/arcgis/rest/services/ortho/LiDAR_Color_Hillshade/ImageServer |
| 79 | Shaded Relief from LiDAR Image Service | ArcGIS ImageServer | ArcGIS Open Data | https://arcgisserver.digital.mass.gov/arcgisserver/rest/services/LiDAR/ShadedRelief_LiDAR/ImageServer |
| 80 | Elevation from Lidar Image Service | ArcGIS ImageServer | ArcGIS Open Data | https://arcgisserver.digital.mass.gov/arcgisserver/rest/services/LiDAR/Elevation_LiDAR_INT/ImageServer |
| 81 | Southland LiDAR 1m DEM | ArcGIS ImageServer | ArcGIS Open Data | https://maps.es.govt.nz/image/rest/services/LiDAR/Southland_2021_2023_NZVD2016_DEM/ImageServer |
| 82 | Lidar - Bare Earth Hillshade | ArcGIS ImageServer | ArcGIS Open Data | https://gis.dogami.oregon.gov/arcgis/rest/services/lidar/DIGITAL_TERRAIN_MODEL_MOSAIC_HS/ImageServer |
| 83 | Lidar OPGC | WWW:LINK-1.0-HTTP--LINK | data.gouv.fr | https://www.opgc.fr/vobs/lidar/lidarTR.php |
| 84 | Lidar - Rance 2019 | WMS | data.gouv.fr | https://services.data.shom.fr/INSPIRE/wms/r?service=WMS&request=GetCapabilities&version=1.3.0 |
| 85 | MNH LiDAR HD | WFS/WMS | data.gouv.fr | https://data.geopf.fr/wms-r?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetCapabilities |
| 86 | LIDAR - MEL - SCoT - 2018 | WWW:DOWNLOAD-1.0-HTTP--DOWNLOAD | data.gouv.fr | https://webimaging.lillemetropole.fr/externe/lidar/2018_scot/copc/2018_lidar.copc.laz |
| 87 | Nuage de points LiDAR - MEL/SCoT - 2020 | WWW:DOWNLOAD-1.0-HTTP--DOWNLOAD | data.gouv.fr | https://webimaging.lillemetropole.fr/externe/lidar/2020_scot/laz_tuiles_500/bbox_index.gpkg |
| 88 | Paramètres forestiers LiDAR - Vercors drômois - 2021-2022 | OGC:WMS | data.gouv.fr | http://ids.craig.fr/wxs/public/wms |
| 89 | Semis de points LiDAR filtré - LiDARVERNE - 2011 | WFS/WMS | data.gouv.fr | https://drive.opendata.craig.fr/s/opendata?path=%2Faltimetrie%2F2011_lidarverne%2F02.3_Semis_filtres%2Fbati |
| 90 | Semis de points LiDAR classé - Vichy - 2021 | WFS/WMS | data.gouv.fr | https://opendata@drive.opendata.craig.fr/public.php/webdav/altimetrie/2021_vichy/01_TA/TA_Vichy_2021_LiDAR_L93.gpkg |
| 91 | Semis de points LiDAR brut - LiDARVERNE - 2011 | WWW:DOWNLOAD-1.0-HTTP--DOWNLOAD | data.gouv.fr | https://drive.opendata.craig.fr/s/opendata/download?path=%2Faltimetrie%2F2011_lidarverne&files=LiDARVERNE_2011_MoU.pdf |
| 92 | Semis de points LiDAR brut - Saint-Étienne - 2021 | WWW:DOWNLOAD:GEOPACKAGE | data.gouv.fr | https://opendata@drive.opendata.craig.fr/public.php/webdav/altimetrie/2021_saint-etienne/01_TA/TA_Saint-Etienne_2021_LiDAR_L93.gpkg |
| 93 | Semis de points LiDAR classé - mont Verdun - 2024 | WFS/WMS | data.gouv.fr | https://opendata@drive.opendata.craig.fr/public.php/webdav/altimetrie/2023_grand_lyon/01_TA/TA_mont_Verdun_2024_LiDAR_L93.gpkg |
| 94 | Copernicus GLO-30 DEM COG | S3 COG | ESA Copernicus | https://copernicus-dem-30m.s3.amazonaws.com/ |
| 95 | FABDEM 30m Bare-Earth DEM | COG | Univ Bristol | https://data.bris.ac.uk/data/dataset/s5hqmjcdj8yo2ibzi9b4ew3sn |
| 96 | USGS 3DEP LiDAR EPT AK_BrooksCamp_2012 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_BrooksCamp_2012/ept.json |
| 97 | USGS 3DEP LiDAR EPT AK_Coastal_2009 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_Coastal_2009/ept.json |
| 98 | USGS 3DEP LiDAR EPT AK_DeltaJunction_1_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_DeltaJunction_1_2021/ept.json |
| 99 | USGS 3DEP LiDAR EPT AK_EMRI_1_D24 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_EMRI_1_D24/ept.json |
| 100 | USGS 3DEP LiDAR EPT AK_EMRI_2_D24 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_EMRI_2_D24/ept.json |
| 101 | USGS 3DEP LiDAR EPT AK_EMRI_3_D24 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_EMRI_3_D24/ept.json |
| 102 | USGS 3DEP LiDAR EPT AK_EMRI_4_D24 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_EMRI_4_D24/ept.json |
| 103 | USGS 3DEP LiDAR EPT AK_Fairbanks-NSBorough_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_Fairbanks-NSBorough_2010/ept.json |
| 104 | USGS 3DEP LiDAR EPT AK_GlacierBay_4_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_GlacierBay_4_2019/ept.json |
| 105 | USGS 3DEP LiDAR EPT AK_GlacierBay_B3_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_GlacierBay_B3_2019/ept.json |
| 106 | USGS 3DEP LiDAR EPT AK_GlacierTongassLandslides_4_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_GlacierTongassLandslides_4_D23/ept.json |
| 107 | USGS 3DEP LiDAR EPT AK_Juneau_2012 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_Juneau_2012/ept.json |
| 108 | USGS 3DEP LiDAR EPT AK_Kenai_2008 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_Kenai_2008/ept.json |
| 109 | USGS 3DEP LiDAR EPT AK_LakePeninsula_1_B23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_LakePeninsula_1_B23/ept.json |
| 110 | USGS 3DEP LiDAR EPT AK_MatSuBorough_B1_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_MatSuBorough_B1_2019/ept.json |
| 111 | USGS 3DEP LiDAR EPT AK_MatanuskaSusitna-Lot1_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_MatanuskaSusitna-Lot1_2011/ept.json |
| 112 | USGS 3DEP LiDAR EPT AK_NativeAKVillages_1_D22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NativeAKVillages_1_D22/ept.json |
| 113 | USGS 3DEP LiDAR EPT AK_NomeCreek_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NomeCreek_2010/ept.json |
| 114 | USGS 3DEP LiDAR EPT AK_NorthSlope_B10_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NorthSlope_B10_2018/ept.json |
| 115 | USGS 3DEP LiDAR EPT AK_NorthSlope_B2_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NorthSlope_B2_2018/ept.json |
| 116 | USGS 3DEP LiDAR EPT AK_NorthSlope_B3_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NorthSlope_B3_2018/ept.json |
| 117 | USGS 3DEP LiDAR EPT AK_NorthSlope_B4_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NorthSlope_B4_2018/ept.json |
| 118 | USGS 3DEP LiDAR EPT AK_NorthSlope_B5_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NorthSlope_B5_2018/ept.json |
| 119 | USGS 3DEP LiDAR EPT AK_NorthSlope_B6_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NorthSlope_B6_2018/ept.json |
| 120 | USGS 3DEP LiDAR EPT AK_NorthSlope_B7_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NorthSlope_B7_2018/ept.json |
| 121 | USGS 3DEP LiDAR EPT AK_NorthSlope_B8_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NorthSlope_B8_2018/ept.json |
| 122 | USGS 3DEP LiDAR EPT AK_NorthSlope_B9_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_NorthSlope_B9_2018/ept.json |
| 123 | USGS 3DEP LiDAR EPT AK_SELandslides_1_D22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_SELandslides_1_D22/ept.json |
| 124 | USGS 3DEP LiDAR EPT AK_TyphoonMerbokNV5_1_F23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_TyphoonMerbokNV5_1_F23/ept.json |
| 125 | USGS 3DEP LiDAR EPT AK_ValdezB_2007 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_ValdezB_2007/ept.json |
| 126 | USGS 3DEP LiDAR EPT AK_Valdez_2007 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_Valdez_2007/ept.json |
| 127 | USGS 3DEP LiDAR EPT AK_YukonFlats_2009 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AK_YukonFlats_2009/ept.json |
| 128 | USGS 3DEP LiDAR EPT AL_11County_2_B23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_11County_2_B23/ept.json |
| 129 | USGS 3DEP LiDAR EPT AL_17Co_1_2020 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_17Co_1_2020/ept.json |
| 130 | USGS 3DEP LiDAR EPT AL_17Co_2_2020 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_17Co_2_2020/ept.json |
| 131 | USGS 3DEP LiDAR EPT AL_19Co_1_B24 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_19Co_1_B24/ept.json |
| 132 | USGS 3DEP LiDAR EPT AL_25Co_TL_2017 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_25Co_TL_2017/ept.json |
| 133 | USGS 3DEP LiDAR EPT AL_BaldwinCo-East_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_BaldwinCo-East_2011/ept.json |
| 134 | USGS 3DEP LiDAR EPT AL_BaldwinCo-West_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_BaldwinCo-West_2011/ept.json |
| 135 | USGS 3DEP LiDAR EPT AL_BlountCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_BlountCo_2010/ept.json |
| 136 | USGS 3DEP LiDAR EPT AL_CofDalGenEsc_1_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_CofDalGenEsc_1_2021/ept.json |
| 137 | USGS 3DEP LiDAR EPT AL_ColbertLauderdale_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_ColbertLauderdale_2011/ept.json |
| 138 | USGS 3DEP LiDAR EPT AL_NorthAL_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_NorthAL_2019/ept.json |
| 139 | USGS 3DEP LiDAR EPT AL_SWCentral_1_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_SWCentral_1_B22/ept.json |
| 140 | USGS 3DEP LiDAR EPT AL_TriCounty_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AL_TriCounty_2010/ept.json |
| 141 | USGS 3DEP LiDAR EPT AR-TN_NRCS_CaneCreek_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR-TN_NRCS_CaneCreek_2010/ept.json |
| 142 | USGS 3DEP LiDAR EPT AR-TN_NRCS_Sharkey_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR-TN_NRCS_Sharkey_2010/ept.json |
| 143 | USGS 3DEP LiDAR EPT ARRA-AK_EkluntaGlacier_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-AK_EkluntaGlacier_2010/ept.json |
| 144 | USGS 3DEP LiDAR EPT ARRA-AL_MobileBay_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-AL_MobileBay_2010/ept.json |
| 145 | USGS 3DEP LiDAR EPT ARRA-AL_TennesseeRiver_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-AL_TennesseeRiver_2010/ept.json |
| 146 | USGS 3DEP LiDAR EPT ARRA-CA_CentralCoast-Z3_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-CA_CentralCoast-Z3_2010/ept.json |
| 147 | USGS 3DEP LiDAR EPT ARRA-CA_ChannelIslands-10_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-CA_ChannelIslands-10_2010/ept.json |
| 148 | USGS 3DEP LiDAR EPT ARRA-CA_GoldenGate_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-CA_GoldenGate_2010/ept.json |
| 149 | USGS 3DEP LiDAR EPT ARRA-CA_SanFranCoast_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-CA_SanFranCoast_2010/ept.json |
| 150 | USGS 3DEP LiDAR EPT ARRA-CO_GrandCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-CO_GrandCo_2010/ept.json |
| 151 | USGS 3DEP LiDAR EPT ARRA-FL_Charlotte-E_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-FL_Charlotte-E_2010/ept.json |
| 152 | USGS 3DEP LiDAR EPT ARRA-FL_KissimmeeRiver_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-FL_KissimmeeRiver_2011/ept.json |
| 153 | USGS 3DEP LiDAR EPT ARRA-FL_LibertyCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-FL_LibertyCo_2010/ept.json |
| 154 | USGS 3DEP LiDAR EPT ARRA-FL_SuwanneeRiver_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-FL_SuwanneeRiver_2011/ept.json |
| 155 | USGS 3DEP LiDAR EPT ARRA-FL_UpperStJohnsRiver_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-FL_UpperStJohnsRiver_2010/ept.json |
| 156 | USGS 3DEP LiDAR EPT ARRA-GA_LakeLanier_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-GA_LakeLanier_2010/ept.json |
| 157 | USGS 3DEP LiDAR EPT ARRA-IL_LakeCo_2007 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-IL_LakeCo_2007/ept.json |
| 158 | USGS 3DEP LiDAR EPT ARRA-IN_Flood_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-IN_Flood_2010/ept.json |
| 159 | USGS 3DEP LiDAR EPT ARRA-LA_Coastal-Z15_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-LA_Coastal-Z15_2011/ept.json |
| 160 | USGS 3DEP LiDAR EPT ARRA-LFTNE_ConnecticutZ18_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-LFTNE_ConnecticutZ18_2010/ept.json |
| 161 | USGS 3DEP LiDAR EPT ARRA-LFTNE_Massachusetts_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-LFTNE_Massachusetts_2011/ept.json |
| 162 | USGS 3DEP LiDAR EPT ARRA-LFTNE_NewHampshire_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-LFTNE_NewHampshire_2011/ept.json |
| 163 | USGS 3DEP LiDAR EPT ARRA-LFTNE_NewYork_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-LFTNE_NewYork_2010/ept.json |
| 164 | USGS 3DEP LiDAR EPT ARRA-LFTNE_RhodeIsland_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-LFTNE_RhodeIsland_2011/ept.json |
| 165 | USGS 3DEP LiDAR EPT ARRA-MI_4SECounties_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-MI_4SECounties_2010/ept.json |
| 166 | USGS 3DEP LiDAR EPT ARRA-MI_LowerPeninsula_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-MI_LowerPeninsula_2010/ept.json |
| 167 | USGS 3DEP LiDAR EPT ARRA-MI_TriCounty_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-MI_TriCounty_2010/ept.json |
| 168 | USGS 3DEP LiDAR EPT ARRA-MO_StoneCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-MO_StoneCo_2010/ept.json |
| 169 | USGS 3DEP LiDAR EPT ARRA-NE_PlatteRiver_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-NE_PlatteRiver_2010/ept.json |
| 170 | USGS 3DEP LiDAR EPT ARRA-NJ_3Counties_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-NJ_3Counties_2010/ept.json |
| 171 | USGS 3DEP LiDAR EPT ARRA-NRCS_Illinois_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-NRCS_Illinois_2010/ept.json |
| 172 | USGS 3DEP LiDAR EPT ARRA-NRCS_Kentucky_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-NRCS_Kentucky_2010/ept.json |
| 173 | USGS 3DEP LiDAR EPT ARRA-OR_SandyRiver_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-OR_SandyRiver_2010/ept.json |
| 174 | USGS 3DEP LiDAR EPT ARRA-SC_AllendaleCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-SC_AllendaleCo_2010/ept.json |
| 175 | USGS 3DEP LiDAR EPT ARRA-SC_BambergCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-SC_BambergCo_2010/ept.json |
| 176 | USGS 3DEP LiDAR EPT ARRA-SC_HamptonCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-SC_HamptonCo_2010/ept.json |
| 177 | USGS 3DEP LiDAR EPT ARRA-SC_LeeCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-SC_LeeCo_2010/ept.json |
| 178 | USGS 3DEP LiDAR EPT ARRA-TN_SmokyMtns_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-TN_SmokyMtns_2011/ept.json |
| 179 | USGS 3DEP LiDAR EPT ARRA-TX_CalhounCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-TX_CalhounCo_2010/ept.json |
| 180 | USGS 3DEP LiDAR EPT ARRA-TX_HidalgoCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-TX_HidalgoCo_2010/ept.json |
| 181 | USGS 3DEP LiDAR EPT ARRA-TX_NuecesCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-TX_NuecesCo_2010/ept.json |
| 182 | USGS 3DEP LiDAR EPT ARRA-TX_WilacyCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-TX_WilacyCo_2010/ept.json |
| 183 | USGS 3DEP LiDAR EPT ARRA-WI_BrownCo_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/ARRA-WI_BrownCo_2010/ept.json |
| 184 | USGS 3DEP LiDAR EPT AR_BuffaloRiver_2009 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_BuffaloRiver_2009/ept.json |
| 185 | USGS 3DEP LiDAR EPT AR_Dardanelle_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Dardanelle_2011/ept.json |
| 186 | USGS 3DEP LiDAR EPT AR_Eastern_10_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_10_D23/ept.json |
| 187 | USGS 3DEP LiDAR EPT AR_Eastern_1_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_1_D23/ept.json |
| 188 | USGS 3DEP LiDAR EPT AR_Eastern_2_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_2_D23/ept.json |
| 189 | USGS 3DEP LiDAR EPT AR_Eastern_3_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_3_D23/ept.json |
| 190 | USGS 3DEP LiDAR EPT AR_Eastern_4_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_4_D23/ept.json |
| 191 | USGS 3DEP LiDAR EPT AR_Eastern_5_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_5_D23/ept.json |
| 192 | USGS 3DEP LiDAR EPT AR_Eastern_6_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_6_D23/ept.json |
| 193 | USGS 3DEP LiDAR EPT AR_Eastern_7_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_7_D23/ept.json |
| 194 | USGS 3DEP LiDAR EPT AR_Eastern_8_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_8_D23/ept.json |
| 195 | USGS 3DEP LiDAR EPT AR_Eastern_9_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_Eastern_9_D23/ept.json |
| 196 | USGS 3DEP LiDAR EPT AR_FEMA-ChicotDesha_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_FEMA-ChicotDesha_2011/ept.json |
| 197 | USGS 3DEP LiDAR EPT AR_FEMA-VI-BayouMeto_2012 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_FEMA-VI-BayouMeto_2012/ept.json |
| 198 | USGS 3DEP LiDAR EPT AR_LowerStFrancisRiver-FEMA_2012 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_LowerStFrancisRiver-FEMA_2012/ept.json |
| 199 | USGS 3DEP LiDAR EPT AR_McKinneyPosten_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_McKinneyPosten_2011/ept.json |
| 200 | USGS 3DEP LiDAR EPT AR_NRCS_A2_2016 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_NRCS_A2_2016/ept.json |
| 201 | USGS 3DEP LiDAR EPT AR_NorthEast_1_D22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_NorthEast_1_D22/ept.json |
| 202 | USGS 3DEP LiDAR EPT AR_PAgis_2010 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_PAgis_2010/ept.json |
| 203 | USGS 3DEP LiDAR EPT AR_UpperBlackWatershed-FEMA_2012 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_UpperBlackWatershed-FEMA_2012/ept.json |
| 204 | USGS 3DEP LiDAR EPT AR_UpperWhiteVillage-FEMA_2012 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AR_UpperWhiteVillage-FEMA_2012/ept.json |
| 205 | USGS 3DEP LiDAR EPT AZ_AubreyCherry_1_2020 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_AubreyCherry_1_2020/ept.json |
| 206 | USGS 3DEP LiDAR EPT AZ_BlackRockGoodwin_1_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_BlackRockGoodwin_1_2021/ept.json |
| 207 | USGS 3DEP LiDAR EPT AZ_BrawleyRillito_TL_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_BrawleyRillito_TL_2018/ept.json |
| 208 | USGS 3DEP LiDAR EPT AZ_CenCoconino_1_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_CenCoconino_1_B22/ept.json |
| 209 | USGS 3DEP LiDAR EPT AZ_CenCoconino_2_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_CenCoconino_2_B22/ept.json |
| 210 | USGS 3DEP LiDAR EPT AZ_CenCoconino_3_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_CenCoconino_3_B22/ept.json |
| 211 | USGS 3DEP LiDAR EPT AZ_Cochise-FEMA_2012 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Cochise-FEMA_2012/ept.json |
| 212 | USGS 3DEP LiDAR EPT AZ_CochiseCounty_1_2020 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_CochiseCounty_1_2020/ept.json |
| 213 | USGS 3DEP LiDAR EPT AZ_Coconino_B1_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Coconino_B1_2019/ept.json |
| 214 | USGS 3DEP LiDAR EPT AZ_FEMA_Central_2017 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_FEMA_Central_2017/ept.json |
| 215 | USGS 3DEP LiDAR EPT AZ_FEMA_East_2017 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_FEMA_East_2017/ept.json |
| 216 | USGS 3DEP LiDAR EPT AZ_GrandCanyonNP_1_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_GrandCanyonNP_1_2019/ept.json |
| 217 | USGS 3DEP LiDAR EPT AZ_LowerColoradoRiver_B1_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_LowerColoradoRiver_B1_2018/ept.json |
| 218 | USGS 3DEP LiDAR EPT AZ_MaricopaPinal_1_2020 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_MaricopaPinal_1_2020/ept.json |
| 219 | USGS 3DEP LiDAR EPT AZ_MohaveCo_1_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_MohaveCo_1_2021/ept.json |
| 220 | USGS 3DEP LiDAR EPT AZ_MohaveCo_2_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_MohaveCo_2_2021/ept.json |
| 221 | USGS 3DEP LiDAR EPT AZ_MohaveCoconino_1_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_MohaveCoconino_1_D23/ept.json |
| 222 | USGS 3DEP LiDAR EPT AZ_Mohave_1_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Mohave_1_D23/ept.json |
| 223 | USGS 3DEP LiDAR EPT AZ_Mohave_2_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Mohave_2_D23/ept.json |
| 224 | USGS 3DEP LiDAR EPT AZ_Mohave_3_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Mohave_3_D23/ept.json |
| 225 | USGS 3DEP LiDAR EPT AZ_Mohave_4_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Mohave_4_D23/ept.json |
| 226 | USGS 3DEP LiDAR EPT AZ_NavajoCorridor_1_2020 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_NavajoCorridor_1_2020/ept.json |
| 227 | USGS 3DEP LiDAR EPT AZ_NavajoNation_1_D22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_NavajoNation_1_D22/ept.json |
| 228 | USGS 3DEP LiDAR EPT AZ_NorthEast_2_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_NorthEast_2_D23/ept.json |
| 229 | USGS 3DEP LiDAR EPT AZ_NorthEast_3_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_NorthEast_3_D23/ept.json |
| 230 | USGS 3DEP LiDAR EPT AZ_NorthKaibabNF_B1_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_NorthKaibabNF_B1_2019/ept.json |
| 231 | USGS 3DEP LiDAR EPT AZ_OrganPipeCactusNM_1_2020 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_OrganPipeCactusNM_1_2020/ept.json |
| 232 | USGS 3DEP LiDAR EPT AZ_PimaCo_1_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_PimaCo_1_2021/ept.json |
| 233 | USGS 3DEP LiDAR EPT AZ_PimaCo_2_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_PimaCo_2_2021/ept.json |
| 234 | USGS 3DEP LiDAR EPT AZ_Safford_QL2_2016 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Safford_QL2_2016/ept.json |
| 235 | USGS 3DEP LiDAR EPT AZ_SanCarlosReservation_2013 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_SanCarlosReservation_2013/ept.json |
| 236 | USGS 3DEP LiDAR EPT AZ_Southwest_1_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Southwest_1_D23/ept.json |
| 237 | USGS 3DEP LiDAR EPT AZ_Southwest_2_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Southwest_2_D23/ept.json |
| 238 | USGS 3DEP LiDAR EPT AZ_Southwest_3_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Southwest_3_D23/ept.json |
| 239 | USGS 3DEP LiDAR EPT AZ_Southwest_4_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Southwest_4_D23/ept.json |
| 240 | USGS 3DEP LiDAR EPT AZ_Southwest_5_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Southwest_5_D23/ept.json |
| 241 | USGS 3DEP LiDAR EPT AZ_Tucson_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Tucson_2011/ept.json |
| 242 | USGS 3DEP LiDAR EPT AZ_USFS_3DEP_Processing_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_USFS_3DEP_Processing_2019/ept.json |
| 243 | USGS 3DEP LiDAR EPT AZ_Yavapai_1_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Yavapai_1_2021/ept.json |
| 244 | USGS 3DEP LiDAR EPT AZ_Yavapai_2_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/AZ_Yavapai_2_2021/ept.json |
| 245 | USGS 3DEP LiDAR EPT CA_AlamedaCo_1_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_AlamedaCo_1_2021/ept.json |
| 246 | USGS 3DEP LiDAR EPT CA_AlamedaCo_2006 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_AlamedaCo_2006/ept.json |
| 247 | USGS 3DEP LiDAR EPT CA_AlamedaCo_2_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_AlamedaCo_2_2021/ept.json |
| 248 | USGS 3DEP LiDAR EPT CA_AlamedaCo_3_2021 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_AlamedaCo_3_2021/ept.json |
| 249 | USGS 3DEP LiDAR EPT CA_CalaverasTuolumne_2011 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_CalaverasTuolumne_2011/ept.json |
| 250 | USGS 3DEP LiDAR EPT CA_CaliforniaGaps_1_B23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_CaliforniaGaps_1_B23/ept.json |
| 251 | USGS 3DEP LiDAR EPT CA_CarrHirzDeltaFires_1_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_CarrHirzDeltaFires_1_2019/ept.json |
| 252 | USGS 3DEP LiDAR EPT CA_ContraCostaCo_2007 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_ContraCostaCo_2007/ept.json |
| 253 | USGS 3DEP LiDAR EPT CA_ContraCosta_1_2022 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_ContraCosta_1_2022/ept.json |
| 254 | USGS 3DEP LiDAR EPT CA_DayFire_2007 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_DayFire_2007/ept.json |
| 255 | USGS 3DEP LiDAR EPT CA_FEMALevee_1_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMALevee_1_D23/ept.json |
| 256 | USGS 3DEP LiDAR EPT CA_FEMALevee_2_D23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMALevee_2_D23/ept.json |
| 257 | USGS 3DEP LiDAR EPT CA_FEMAR9Estrella_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMAR9Estrella_2019/ept.json |
| 258 | USGS 3DEP LiDAR EPT CA_FEMAR9Fresno_1_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMAR9Fresno_1_2019/ept.json |
| 259 | USGS 3DEP LiDAR EPT CA_FEMAR9PanocheSanLuis_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMAR9PanocheSanLuis_2019/ept.json |
| 260 | USGS 3DEP LiDAR EPT CA_FEMAR9Southeast_1_D24 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMAR9Southeast_1_D24/ept.json |
| 261 | USGS 3DEP LiDAR EPT CA_FEMA_Z1_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMA_Z1_2018/ept.json |
| 262 | USGS 3DEP LiDAR EPT CA_FEMA_Z4_B1_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMA_Z4_B1_2018/ept.json |
| 263 | USGS 3DEP LiDAR EPT CA_FEMA_Z4_B2_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMA_Z4_B2_2018/ept.json |
| 264 | USGS 3DEP LiDAR EPT CA_FEMA_Z4_QL1_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_FEMA_Z4_QL1_2018/ept.json |
| 265 | USGS 3DEP LiDAR EPT CA_LassenNP_2020 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_LassenNP_2020/ept.json |
| 266 | USGS 3DEP LiDAR EPT CA_LosAngeles_1_B23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_LosAngeles_1_B23/ept.json |
| 267 | USGS 3DEP LiDAR EPT CA_LosAngeles_2_B23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_LosAngeles_2_B23/ept.json |
| 268 | USGS 3DEP LiDAR EPT CA_LowerBearCreek_2020 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_LowerBearCreek_2020/ept.json |
| 269 | USGS 3DEP LiDAR EPT CA_MountainPass_B1_2019 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_MountainPass_B1_2019/ept.json |
| 270 | USGS 3DEP LiDAR EPT CA_NoCAL_Wildfires_PlumasNF_B2_2018 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_NoCAL_Wildfires_PlumasNF_B2_2018/ept.json |
| 271 | USGS 3DEP LiDAR EPT CA_NorthCoastRanges_1_B23 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_NorthCoastRanges_1_B23/ept.json |
| 272 | USGS 3DEP LiDAR EPT CA_NorthernCA_1_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_NorthernCA_1_B22/ept.json |
| 273 | USGS 3DEP LiDAR EPT CA_NorthernCA_2_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_NorthernCA_2_B22/ept.json |
| 274 | USGS 3DEP LiDAR EPT CA_NorthernCA_3_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_NorthernCA_3_B22/ept.json |
| 275 | USGS 3DEP LiDAR EPT CA_NorthernCA_4_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_NorthernCA_4_B22/ept.json |
| 276 | USGS 3DEP LiDAR EPT CA_NorthernCA_5_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_NorthernCA_5_B22/ept.json |
| 277 | USGS 3DEP LiDAR EPT CA_NorthernCA_7_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_NorthernCA_7_B22/ept.json |
| 278 | USGS 3DEP LiDAR EPT CA_NorthernCA_8_B22 | EPT COPC | USGS 3DEP EPT | https://s3-us-west-2.amazonaws.com/usgs-lidar-public/CA_NorthernCA_8_B22/ept.json |
| 279 | LiDAR Tile Boundaries | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/9YyqaQtDdDR8tupG/arcgis/rest/services/LiDAR_Tile_Boundaries/FeatureServer/0 |
| 280 | LIDAR | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/p5v98VHDX9Atv3l7/arcgis/rest/services/LIDAR/FeatureServer |
| 281 | lidar | ArcGIS MapServer | ArcGIS Hub | https://tiles.arcgis.com/tiles/s4BHXC1DIySGIjoG/arcgis/rest/services/lidar/MapServer/0 |
| 282 | Lidar Extent | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/S7DHOirgbYgdtrbR/arcgis/rest/services/Contours/FeatureServer |
| 283 | Lidar Data | ArcGIS MapServer | ArcGIS Hub | https://tiles.arcgis.com/tiles/wrXMuRbr2WUut1G0/arcgis/rest/services/Lidar_Data/MapServer |
| 284 | LiDAR Extent | ArcGIS MapServer | ArcGIS Hub | https://utility.arcgis.com/usrsvcs/servers/0afddee1c534452c99c091437a9b06c5/rest/services/DfIRivers/LiDARCoverage/MapServer/1 |
| 285 | Lidar Watershed | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/aVepqWph7Jkj1aWl/arcgis/rest/services/Lidar_Watershed/FeatureServer |
| 286 | ditch lidar gunnison | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/754BERmVIq3RqSf8/arcgis/rest/services/ditch_lidar_gunnison/FeatureServer/0 |
| 287 | Lidar Tiles | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/USaXRc3mZF0nhsUu/arcgis/rest/services/LidarAndOrtho2013/FeatureServer/0 |
| 288 | Lidar Photo Links 2015 Hosted | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/Ce3DhLRthdwbHlfF/arcgis/rest/services/Photo_Lidar_Links/FeatureServer |
| 289 | Lidar Intensity | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices.arcgis.com/hrh7HJqpzvUrwY6X/arcgis/rest/services/Lidar_Intensity/ImageServer |
| 290 | Hope Farm LiDAR | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices9.arcgis.com/b7gM2tDfZZXVm1zK/arcgis/rest/services/Hope_Farm_LiDAR/ImageServer |
| 291 | obroba lidar | ArcGIS MapServer | ArcGIS Hub | https://api.katasterjam.si/arcgis/rest/services/TEMELJNE_KARTE/LidarTlaZgradbe_D96_obroba/MapServer/0 |
| 292 | Sterling 2020 LiDAR | ArcGIS FeatureServer | ArcGIS Hub | https://gisu.rdc.isu.edu/server/rest/services/Hosted/Sterling_2020_LiDAR/FeatureServer |
| 293 | Moorgreen Brook LiDAR | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices9.arcgis.com/b7gM2tDfZZXVm1zK/arcgis/rest/services/Moorgreen_Brook_LiDAR/ImageServer |
| 294 | Lidar Tile Layout | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/S7DHOirgbYgdtrbR/arcgis/rest/services/Lidar/FeatureServer |
| 295 | HGAC Lidar Tiles | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/Z6SBWLWGRRejblAA/arcgis/rest/services/HGAC_Lidar_Tiles/FeatureServer/0 |
| 296 | LiDAR DEM | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices8.arcgis.com/vOE9YmJfVyEk13uV/arcgis/rest/services/LiDAR_DEM/ImageServer |
| 297 | Lidar Hillshade | ArcGIS MapServer | ArcGIS Hub | https://gis.dnr.wa.gov/site1/rest/services/Public_Geology/Lidar_Hillshade/MapServer |
| 298 | LiDAR - Hillshade | ArcGIS MapServer | ArcGIS Hub | https://gisweb.co.mower.mn.us/server/rest/services/Hosted/LiDARHillshade2025_2/MapServer/0 |
| 299 | CzC LiDAR Assets | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/LM9GyVFsughzHdbO/arcgis/rest/services/CzC_LiDAR_Assets/FeatureServer/0 |
| 300 | LiDAR Downloads | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/T28pwDrCgkiWvlLK/arcgis/rest/services/LiDAR_Downloads/FeatureServer/0 |
| 301 | LiDAR Downloads | ArcGIS MapServer | ArcGIS Hub | https://lio.milwaukeecountywi.gov/arcgis/rest/services/LIDAR/LiDAR_Downloads/MapServer |
| 302 | Lidar DEM | ArcGIS ImageServer | ArcGIS Hub | https://gissrv1.romlc.net/arcgis/rest/services/WebMaps/lidar_rom/ImageServer |
| 303 | LiDAR Hillshade pre2020 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices3.arcgis.com/sLVWntsRoDa37BS8/arcgis/rest/services/LiDAR_Hillshade_pre2020/ImageServer |

## High-Res Orthophotos - 117 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | Leon County Imagery 2024 Color | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/ptvDyBs1KkcwzQNJ/arcgis/rest/services/Imagery_2024_Color_Leon_County_FL/MapServer |
| 2 | Ortho Mapping 2019 | ArcGIS MapServer | ArcGIS Open Data | https://gis.rockislandcountyil.gov/arcgis/rest/services/Aerial_Photo_2019_Map_Image/MapServer |
| 3 | 2021 Aerial Imagery | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/UZU5YYWrSlE9YWnx/arcgis/rest/services/2021_Aerial_Imagery/MapServer |
| 4 | Aerial Photo 2022 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/Q7XcgLda0NfPhQdI/arcgis/rest/services/Aerial_Photo_2022_Web_Mercator/MapServer |
| 5 | Historic Aerials | ArcGIS MapServer | ArcGIS Open Data | https://gis.jeffersoncountywi.gov/arcgis/rest/services/Imagery/Aerials/MapServer |
| 6 | 2016 Aerial Imagery - Pictometry | ArcGIS MapServer | ArcGIS Open Data | https://mapping.adamscountypa.gov/arcgis/rest/services/AGOL/Pictometry_2016_SID/MapServer |
| 7 | 2024 Aerial Photo | ArcGIS MapServer | ArcGIS Open Data | https://gis.rockislandcountyil.gov/arcgis/rest/services/Aerial_Photo_2024/MapServer |
| 8 | Rhode Island Aerial Photographs April 2014 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/S8zZg9pg23JUEexQ/arcgis/rest/services/atlas_img_2014/MapServer |
| 9 | 1939 Rhode Island Aerial Photographs | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/S8zZg9pg23JUEexQ/arcgis/rest/services/atlas_img_1939/MapServer |
| 10 | AerialPhoto2023 | ArcGIS MapServer | ArcGIS Open Data | https://www7.co.union.oh.us/unioncountyohio/rest/services/AerialPhoto2023/MapServer |
| 11 | 2020 City of Missoula Aerial Photo | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/HfwHS0BxZBQ1E5DY/arcgis/rest/services/2020_City_of_Missoula_Aerial_Photo/MapServer |
| 12 | Aerial Photography April 2020 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/9LUjOZ84xKcaL83x/arcgis/rest/services/Waterford_fixed/MapServer |
| 13 | Aerial Imagery 2017 - 9in cache | ArcGIS MapServer | ArcGIS Open Data | https://gis.franklincountyva.gov/arcgis/rest/services/PublicServices/AerialImagery_2017_9in/MapServer |
| 14 | Iowa - Aerial Photo Dates | ArcGIS MapServer | ArcGIS Open Data | https://ortho.gis.iastate.edu/arcgis/rest/services/ortho/Iowa_Photo_Dates/MapServer |
| 15 | AerialPhoto2022 | ArcGIS MapServer | ArcGIS Open Data | https://www7.co.union.oh.us/unioncountyohio/rest/services/AerialPhoto2022/MapServer |
| 16 | 1996 Aerial Photos | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/mFxO7gBbusFBQ5o9/arcgis/rest/services/1996_Aerial_Photos/MapServer |
| 17 | Photo_2024 | ArcGIS MapServer | ArcGIS Open Data | https://www.ancgis.com/arcgis/rest/services/imagery_public/Photo_2024/MapServer |
| 18 | 2017 Kelowna Orthos | ArcGIS MapServer | ArcGIS Open Data | https://geo.kelowna.ca/arcgis/rest/services/Ortho_2017/MapServer |
| 19 | 1988 Color-infrared Aerial Photo Mosaic | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/CJpiu5T88EYxY793/arcgis/rest/services/1988_CIR_Fayette_Aerial_Photo_Mosaic/MapServer |
| 20 | 1964 Aerial Photo Mosaic | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/CJpiu5T88EYxY793/arcgis/rest/services/1964_Aerial_Photo_Mosaic/MapServer |
| 21 | 1994 Orthophotography | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/CJpiu5T88EYxY793/arcgis/rest/services/1994_Orthophotography/MapServer |
| 22 | 2024 Aerial Photo | ArcGIS MapServer | ArcGIS Open Data | https://www7.co.union.oh.us/unioncountyohio/rest/services/AerialPhoto2024/MapServer |
| 23 | KingCo Aerial 2021 | ArcGIS MapServer | ArcGIS Open Data | https://gismaps.kingcounty.gov/arcgis/rest/services/BaseMaps/KingCo_Aerial_2021/MapServer |
| 24 | Pittsburgh 1967 aerial | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/jIL9msH9OI208GCb/arcgis/rest/services/Pittsburgh1967/MapServer |
| 25 | Cleveland aerial imagery 1951 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/jIL9msH9OI208GCb/arcgis/rest/services/Cleveland1951/MapServer |
| 26 | Current Imagery Photo Date | ArcGIS MapServer | ArcGIS Open Data | https://maps.taupodc.govt.nz/server/rest/services/overview/Current_Imagery_Photo_Date/MapServer |
| 27 | Aerial Photography All Years | ArcGIS MapServer | ArcGIS Open Data | https://portal.henrico.gov/mapping/rest/services/Imagery/AerialPhotosAll/MapServer |
| 28 | Massachusetts 2001 Color Ortho Imagery | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/orthos_2001_tile_package/MapServer |
| 29 | City of Eugene - 2013 3-Inch Aerials | ArcGIS MapServer | ArcGIS Open Data | https://gis.eugene-or.gov/arcgis/rest/services/Common/CEAerials13Tiled/MapServer |
| 30 | 2019 Hamilton City Aerial Imagery | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/R6s0QqCMQdwKY6yp/arcgis/rest/services/Imagery_2019/MapServer |
| 31 | Photographies aériennes millésime 1973 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/5nIW6mZeb2YNJ7np/arcgis/rest/services/ORTHO_1973/MapServer |
| 32 | SJC 2023 Aerial | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/OjftlhRHkAABcyiF/arcgis/rest/services/2023_Aerials/MapServer |
| 33 | AerialPhoto_2016 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/H84yQSxNIj9pXjJ7/arcgis/rest/services/AerialPhoto_2016/MapServer |
| 34 | Aerials2020 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/a2nS8siweXHvPShD/arcgis/rest/services/Aerials2020/MapServer |
| 35 | Imagery 1975 - DVRPC | ArcGIS MapServer | ArcGIS Open Data | https://gis.montcopa.org/arcgis/rest/services/Imagery/DVRPC_Imagery_1975/MapServer |
| 36 | 2021 Lake Country Orthos | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/s787ID5Rs3GKchXK/arcgis/rest/services/Ortho2021ForAGOLV5/MapServer |
| 37 | 2025 Aerial | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/mFxO7gBbusFBQ5o9/arcgis/rest/services/2025_Aerial/MapServer |
| 38 | Imagery 1941 Bermuda | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/YFNj7IqppWGZsn5o/arcgis/rest/services/Imagery_1941_Bermuda/MapServer |
| 39 | USGSNAIPPlus | ArcGIS ImageServer | ArcGIS Open Data | https://imagery.nationalmap.gov/arcgis/rest/services/USGSNAIPPlus/ImageServer |
| 40 | Plant Hardiness Zone - Map Imagery | ArcGIS ImageServer | ArcGIS Open Data | https://pdi.scinet.usda.gov/image/rest/services/PHZM_Recolor/ImageServer |
| 41 | USA NAIP Imagery: Natural Color | ArcGIS ImageServer | ArcGIS Open Data | https://naip.arcgis.com/arcgis/rest/services/NAIP/ImageServer |
| 42 | VT Service - Best of Color Imagery | ArcGIS ImageServer | ArcGIS Open Data | https://maps.vcgi.vermont.gov/arcgis/rest/services/EGC_services/IMG_VCGI_CLR_WM_CACHE/ImageServer |
| 43 | Imagery_1978_Service | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/b7208232406f4a57aa12b9f944158e75/rest/services/Imagery_1978_Service/ImageServer |
| 44 | Imagery_1987_Service | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/5971a253f78c4df3aab27856d509a0a7/rest/services/Imagery_1987_Service/ImageServer |
| 45 | 2021 Imagery | ArcGIS ImageServer | ArcGIS Open Data | https://maps.raleighnc.gov/images/rest/services/Orthos2021/ImageServer |
| 46 | Sentinel-2 10m Land Use/Land Cover Time Series | ArcGIS ImageServer | ArcGIS Open Data | https://ic.imagery1.arcgis.com/arcgis/rest/services/Sentinel2_10m_LandCover/ImageServer |
| 47 | 1940 Imagery | ArcGIS ImageServer | ArcGIS Open Data | https://geoweb.martin.fl.us/raster/rest/services/1940_Imagery/ImageServer |
| 48 | Imagery_20162017_WGS84 | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/b64af6ed91354b75a95219cab7dfa935/rest/services/Imagery_20162017_WGS84/ImageServer |
| 49 | Imagery_2017 | ArcGIS ImageServer | ArcGIS Open Data | https://gis.nccde.org/agsserver/rest/services/Imagery/Imagery_2017/ImageServer |
| 50 | Imagery_2021_WGS84_AS | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/a1ae330aa6c94c4f96ec18da7327cf03/rest/services/Imagery_2021_WGS84_AS/ImageServer |
| 51 | Sentinel-2 Level-2A | ArcGIS ImageServer | ArcGIS Open Data | https://sentinel.imagery1.arcgis.com/arcgis/rest/services/Sentinel2L2A/ImageServer |
| 52 | Idaho Recent and Historical Digital Georeferenced Aerial Imagery Collections | ArcGIS ImageServer | ArcGIS Open Data | https://insideidaho.org/arcgis/rest/services/imagery/imagery/ImageServer |
| 53 | Aerial Imagery 2024 | ArcGIS ImageServer | ArcGIS Open Data | https://gis.miottawa.org/image/rest/services/ImageService/Aerial2024/ImageServer |
| 54 | PEMA 2018 Orthoimagery | ArcGIS ImageServer | ArcGIS Open Data | https://ccimages.crawfordcountypa.net/arcgis/rest/services/Imagery/PEMA_2018/ImageServer |
| 55 | Milwaukee County 1937 Aerial Imagery Layer | ArcGIS ImageServer | ArcGIS Open Data | https://lio.milwaukeecountywi.gov/imagery/rest/services/aerial/aerial_1937/ImageServer |
| 56 | AERIALS2011R | ArcGIS ImageServer | ArcGIS Open Data | https://10.64.61.250:6443/arcgis/rest/services/MCPA_Imagery/AERIALS2011R/ImageServer |
| 57 | AERIALS2014R | ArcGIS ImageServer | ArcGIS Open Data | https://10.64.61.250:6443/arcgis/rest/services/MCPA_Imagery/AERIALS2014R/ImageServer |
| 58 | AERIALS2015R | ArcGIS ImageServer | ArcGIS Open Data | https://10.64.61.250:6443/arcgis/rest/services/MCPA_Imagery/AERIALS2015R/ImageServer |
| 59 | AERIALS2017R | ArcGIS ImageServer | ArcGIS Open Data | https://10.64.61.250:6443/arcgis/rest/services/MCPA_Imagery/AERIALS2017R/ImageServer |
| 60 | AERIALS2020R | ArcGIS ImageServer | ArcGIS Open Data | https://10.64.61.250:6443/arcgis/rest/services/MCPA_Imagery/AERIALS2020R/ImageServer |
| 61 | AERIALS2021R | ArcGIS ImageServer | ArcGIS Open Data | https://10.64.61.250:6443/arcgis/rest/services/MCPA_Imagery/AERIALS2021R/ImageServer |
| 62 | Iowa - 2017 CIR Orthophotos | ArcGIS ImageServer | ArcGIS Open Data | https://ortho.gis.iastate.edu/arcgis/rest/services/ortho/naip_2017_cir/ImageServer |
| 63 | Imagery_2019_WGS84_AS | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/f3ec23ccc0db4b1d8f1882d7b74d50e7/rest/services/Imagery_2019_WGS84_AS/ImageServer |
| 64 | Iowa - 2021 Orthophotos | ArcGIS ImageServer | ArcGIS Open Data | https://ortho.gis.iastate.edu/arcgis/rest/services/ortho/naip_2021_nc/ImageServer |
| 65 | 2023 NAIP 30cm Natural Color | ArcGIS ImageServer | ArcGIS Open Data | https://services.kgs.ku.edu/arcgis7/rest/services/IMAGERY_STATEWIDE/FSA_NAIP_2023_Color/ImageServer |
| 66 | Imagery_2024 | ArcGIS ImageServer | ArcGIS Open Data | https://gis.regionofwaterloo.ca/waimagery/rest/services/Imagery_2024/ImageServer |
| 67 | Wildfire Smoke Forecast in Canada - Imagery Service | ArcGIS ImageServer | ArcGIS Open Data | https://enterpriseim.esriservices.ca/server/rest/services/Hosted/Canada_Wildfire_Smoke_Service/ImageServer |
| 68 | 2017 West Kelowna Orthos | ArcGIS ImageServer | ArcGIS Open Data | https://gis.westkelownacity.ca/arcgis/rest/services/Orthos/WK_Orthos_2017/ImageServer |
| 69 | 2026 Aerial Imagery WM | ArcGIS ImageServer | ArcGIS Open Data | https://ags3.scgov.net/agsimg/rest/services/Imagery2020s/SC2026WM/ImageServer |
| 70 | Lubbock Image Cache 2018 - Mercator | ArcGIS ImageServer | ArcGIS Open Data | https://pubgis.ci.lubbock.tx.us/server/rest/services/Imagery/Lubbock_Image_Cache_2018_Mercator/ImageServer |
| 71 | 2022_Sanborn_wmas | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/30aabdbea49b483aa9b7a0d80b12a080/rest/services/Imagery/2022_Sanborn_wmas/ImageServer |
| 72 | 1998 Urban Imagery | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/4802ea79be964aa0a8f924f23f3190ca/rest/services/Imagery/1998_Ortho_wmas/ImageServer |
| 73 | Google Imagery | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/b3996b6ad9aa41308df909a190d2f0df/rest/services/Imagery/2016_GoogleBest_wmas/ImageServer |
| 74 | 2013 Rural Imagery | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/0e8bb40436824461abf64fc31b5437b6/rest/services/Imagery/2013_NAIP_wmas/ImageServer |
| 75 | 2013 Flood | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/5594b64a71174871a94336defe922c0d/rest/services/Imagery/2013_Flood_wmas/ImageServer |
| 76 | 2018 County Imagery | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/49b603c8c39a42a8b8f52aeb89e1d965/rest/services/Imagery/2018_Vexcel_wmas/ImageServer |
| 77 | Ortho2022 | ArcGIS ImageServer | ArcGIS Open Data | https://gis2.sheboygancounty.com/publicgis1/rest/services/Imagery/Ortho2022/ImageServer |
| 78 | Ortho2009 | ArcGIS ImageServer | ArcGIS Open Data | https://gis2.sheboygancounty.com/publicgis1/rest/services/Imagery/Ortho2009/ImageServer |
| 79 | Ortho2014 | ArcGIS ImageServer | ArcGIS Open Data | https://gis2.sheboygancounty.com/publicgis1/rest/services/Imagery/Ortho2014/ImageServer |
| 80 | Ortho2019 | ArcGIS ImageServer | ArcGIS Open Data | https://gis2.sheboygancounty.com/publicgis1/rest/services/Imagery/Ortho2019/ImageServer |
| 81 | Ortho 2021 Arlington County | ArcGIS ImageServer | ArcGIS Open Data | https://arlgis.arlingtonva.us/arcgis/rest/services/Imagery/Arlington_2021_3in_clip/ImageServer |
| 82 | Basemap Aerials 2019 | ArcGIS ImageServer | ArcGIS Open Data | https://maps.medfordmaps.org/arcgis/rest/services/Aerials/MDS_Aerials_2019_Master_SP_2011_WKID6561/ImageServer |
| 83 | Ortho2003 | ArcGIS ImageServer | ArcGIS Open Data | https://gis2.sheboygancounty.com/publicgis1/rest/services/Imagery/Ortho2003/ImageServer |
| 84 | 2020 Lubbock Imagery - Mercator | ArcGIS ImageServer | ArcGIS Open Data | https://pubgis.ci.lubbock.tx.us/server/rest/services/Imagery/Lubbock_Image_Cache_2020_Mercator/ImageServer |
| 85 | Peel Imagery 2021 | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/bad127f01c3f4e0a9d574bb158c4153f/rest/services/PeelImageryv2/PeelImagery_Ortho2021/ImageServer |
| 86 | Aerial Photography Orthophoto - 2019 | ArcGIS ImageServer | ArcGIS Open Data | https://imagery.dcgis.dc.gov/dcgis/rest/services/Ortho/Ortho_2019/ImageServer |
| 87 | San Mateo County Imagery 2017 Image Service | ArcGIS ImageServer | ArcGIS Open Data | https://gis.smcgov.org/image/rest/services/SanMateoCounty_Imagery2017/ImageServer |
| 88 | Imagery 1939 | ArcGIS ImageServer | ArcGIS Open Data | https://gis.stlouiscountymn.gov/portal/sharing/servers/ec3d8d2fcb434522a6495350bd495c8b/rest/services/GeneralUse/Imagery1939/ImageServer |
| 89 | 2021 RDCO Orthos | ArcGIS ImageServer | ArcGIS Open Data | https://www.rdcogis.com/arcgis/rest/services/Orthos/Orthos_2021/ImageServer |
| 90 | 1937 Aerial Photography | ArcGIS ImageServer | ArcGIS Open Data | https://www.fairfaxcounty.gov/gisimagery/rest/services/AerialPhotography/Scanned1937AerialPhotography/ImageServer |
| 91 | QldBase_QgovSispUsers | ArcGIS ImageServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/57d916ce361544c1aa0725cc9821834a/rest/services/Imagery/QldBase_QgovSispUsers/ImageServer |
| 92 | Orthophotos drone | WMS | data.gouv.fr | https://carto.smmar.fr/wxs |
| 93 | Orthophoto 2022 | JSON | data.gouv.fr | https://anglet-opendatapaysbasque.opendatasoft.com/api/explore/v2.1/catalog/datasets/orthophoto-20220/exports/json |
| 94 | Orthophoto 2022 | WFS/WMS | data.gouv.fr | https://wms.geoportail.lu/public_map_layers/service |
| 95 | Orthophoto infrarouge 2023 | WMS | data.gouv.fr | http://wmts1.geoportail.lu/opendata/service?request=getCapabilities&service=WMS&version=1.3.0 |
| 96 | Ensemble des orthophotos Haute Définition | OGC:WMS | data.gouv.fr | https://mel-geoserver.lillemetropole.fr/geoserver/Raster_HD/wms |
| 97 | DONNEE - Etat de publication des données orthophotos du Grand Est | WFS/WMS | data.gouv.fr | https://grandestprod.data4citizen.com/data4citizen/sites/default/files/dataset/2024/10/12/05e5c45d-83ab-4580-9448-f33f49e78d3f/wfs |
| 98 | 2021 2022 Orthophoto | ArcGIS MapServer | ArcGIS Hub | https://tiles.arcgis.com/tiles/noCZ2SM2C0rVag8y/arcgis/rest/services/2021_2022_Orthophoto/MapServer/0 |
| 99 | Orthophoto | ArcGIS ImageServer | ArcGIS Hub | https://gisportal.boston.gov/image/rest/services/ortho_2011/ImageServer |
| 100 | Orthophoto - 2024 | ArcGIS MapServer | ArcGIS Hub | https://mapd.kcmo.org/kcgis/rest/services/CachedMaps/Orthophoto_2024/MapServer/0 |
| 101 | orthophoto 2018 500 | ArcGIS MapServer | ArcGIS Hub | https://tiles.arcgis.com/tiles/w5nAfFDisXZu6D7M/arcgis/rest/services/orthophoto_2018_500/MapServer/0 |
| 102 | Orthophoto Kangiqsujuaq1975 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/Orthophoto_Kangiqsujuaq1975/ImageServer |
| 103 | Orthophoto Puvirnituq 2024 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/ortho_2024_puvirnituq/ImageServer |
| 104 | Rockville 2002 Orthophoto | ArcGIS ImageServer | ArcGIS Hub | https://maps.rockvillemd.gov/rkvimg/rest/services/Rockville_OrthoMosaicDataset_2002/ImageServer |
| 105 | Imagery Orthophoto 1993 | ArcGIS MapServer | ArcGIS Hub | https://eservices.dls.moi.gov.cy/arcgis/rest/services/BASEMAPS/Imagery_Orthophoto_1993/MapServer/0 |
| 106 | Orthophoto Tasiujaq 2024 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/ortho_2024__tasiujaq/ImageServer |
| 107 | Orthophoto Ivujivik 2024 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/ortho_2024_ivujivik/ImageServer |
| 108 | Orthophoto Akulivik 2024 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/ortho_2024__akulivik/ImageServer |
| 109 | Orthophoto Aupaluk 2002 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/Orthophoto_Aupaluk_2002/ImageServer |
| 110 | Orthophoto Inukjuak 2003 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/Orthophoto_nukjuak_2003/ImageServer |
| 111 | Orthophoto Umiujaq 2024 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/ortho_2024_umiujaq/ImageServer |
| 112 | Orthophoto Quaqtaq 2024 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/ortho_2024_quaqtaq/ImageServer |
| 113 | Orthophoto Kuujjuaq 2021 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/Ortho_2021_Kuujjuaq/ImageServer |
| 114 | Orthophoto Kangiqsualujjuaq 1964 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/Orthophoto_Kangiqsualujjuaq_1964/ImageServer |
| 115 | Orthophoto Kuujjuarapik 2024 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/ortho_2024_kuujjuarapik/ImageServer |
| 116 | Orthophoto Kangirsuk 1984 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/Orthophoto_Kangirsuk_1984/ImageServer |
| 117 | Orthophoto Salluit 1991 | ArcGIS ImageServer | ArcGIS Hub | https://tiledimageservices7.arcgis.com/caAkCarjmxwIprqo/arcgis/rest/services/Orthophoto_Salluit_1991/ImageServer |

## Keyless Street-Level Imagery - 10 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | KartaView OpenStreetCam v2.0 Photo API | REST JSON keyless | KartaView | https://api.openstreetcam.org/2.0/photo/ |
| 2 | Wikimedia Commons Geosearch Street & Building Photos | MediaWiki GeoSearch | Wikimedia | https://commons.wikimedia.org/w/api.php |
| 3 | Panoramax IGN France Federated Instance | STAC API keyless | Panoramax IGN | https://panoramax.ign.fr/api/search |
| 4 | Panoramax OSM-FR Federated Instance | STAC API keyless | Panoramax OSM-FR | https://panoramax.openstreetmap.fr/api/search |
| 5 | Panoramax Meta-Catalog Global Search | STAC API keyless | Panoramax | https://api.panoramax.xyz/api/search |
| 6 | Amsterdam Panoramic Street Imagery API | REST JSON keyless | Gemeente Amsterdam | https://api.data.amsterdam.nl/v1/panorama/panoramas/ |
| 7 | Brussels UrbIS Panoramic Street Imagery | OGC WFS/WMS | Paradigm Brussels | https://geoservices-urbis.irisnet.be/geoserver/Urbis/ows |
| 8 | Helsinki 3D Textured CityGML & Oblique | OGC WFS / CityGML | City of Helsinki | https://kartta.hel.fi/ws/geoserver/avoindata/wfs |
| 9 | Vienna Open Government Street & 3D Facade | OGC WFS/WMS | Stadt Wien | https://data.wien.gv.at/daten/geo |
| 10 | Zurich Open 3D City Model LoD2 | OGC WFS / 3D | Stadt Zuerich | https://www.ogd.stadt-zuerich.ch/wfs/geoportal/3D_Dachmodell |

## Land Cover, Impervious & Water - 45 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | Impervious | ArcGIS MapServer | ArcGIS Open Data | https://gisweb.pwcva.gov/arcgis/rest/services/GTS/Built_Environment/MapServer/1 |
| 2 | Land Cover 2017 | ArcGIS MapServer | ArcGIS Open Data | https://gisweb.pwcva.gov/arcgis/rest/services/GTS/Land_Cover/MapServer/1 |
| 3 | impervious_cover_2023 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/0L95CJ0VTaxqcmED/arcgis/rest/services/impervious_cover_2023/FeatureServer |
| 4 | CT Impervious Surface 2023 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Impervious_Surface_Land_Connecticut_2023/FeatureServer |
| 5 | Newport Drainage Ditch Stream Inventory | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/HESxeTbDliKKvec2/arcgis/rest/services/Newport_Drainage_Ditch_Stream_Inventory1/FeatureServer |
| 6 | Bull Creek Stream Inventory | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/HESxeTbDliKKvec2/arcgis/rest/services/Bull_Creek_Stream_Inventory1/FeatureServer |
| 7 | 7-County Bay Area Impervious Surfaces Legend | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/qmhndvC947rDNl6t/arcgis/rest/services/Unified_Impervious_Surfaces_Legend/FeatureServer |
| 8 | Impervious Surface 2015 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/Impervious_Surface_2015/FeatureServer |
| 9 | Existing Impervious Area Other View | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/MU31z9HAakdc3W69/arcgis/rest/services/Existing_Impervious_Area_Other_View/FeatureServer |
| 10 | Impervious Change in Mecklenburg County_ NC from 2011_2021_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/BWD3gDuaqc7SQmy7/arcgis/rest/services/Impervious_Change_in_Mecklenburg_County__NC_from_2011_2021_WFL1/FeatureServer |
| 11 | Lusaka City Land Cover | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/ZNWWwa7zEkUIYLEA/arcgis/rest/services/Lusaka City Land Cover/FeatureServer |
| 12 | Marin County Impervious Surfaces 8/20/21, Feature Service | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/tdQLEzq0fgVElWN3/arcgis/rest/services/Marin_County_Impervious_Surfaces/FeatureServer |
| 13 | Impervious_Clip | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/6fiE7QkLWSPMd0N5/arcgis/rest/services/Impervious_Clip/FeatureServer |
| 14 | Impervious_Surfaces_2015 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/UAsvVbK8QjNQizHD/arcgis/rest/services/Impervious_Surfaces_2015/FeatureServer |
| 15 | North Branch Stream Inventory Complete_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/HESxeTbDliKKvec2/arcgis/rest/services/North_Branch_Stream_Inventory_Complete_WFL1/FeatureServer |
| 16 | San Francisco County Impervious Surfaces – Selected Federal Lands 12/11/20, Feature Service | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/tdQLEzq0fgVElWN3/arcgis/rest/services/Impervious_Delivery_12_11_SF_gdb/FeatureServer |
| 17 | Carroll County Impervious Cover | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/njFNhDsUCentVYJW/arcgis/rest/services/Carroll_County_Impervious_Cover_YEAR/FeatureServer |
| 18 | Impervious Surfaces 2021 - Olivette | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/G53ZHa9kCVZAtZYR/arcgis/rest/services/Impervious_2021_City_of_Olivette_only/FeatureServer |
| 19 | King County 2023 Land Cover | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Ej0PsM5Aw677QF1W/arcgis/rest/services/2023_Land_Cover_Feature_Service/FeatureServer |
| 20 | Modeled Land Cover Types _2023_Enhanced Lifeform_Tukman | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/HbXTD0hbMGF1Jivd/arcgis/rest/services/Modeled_Land_Cover_Types__2023_Enhanced_Lifeform_Tukman/FeatureServer |
| 21 | ImperviousReduction | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/V2PQwgZMTFfgM0Xu/arcgis/rest/services/ImperviousReduction/FeatureServer |
| 22 | Impervious Limitations | ArcGIS MapServer | ArcGIS Open Data | https://gis.titusville.com/arcgis/rest/services/ImperviousLimitations/MapServer/0 |
| 23 | Impervious Surface 2023 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/6ItOFXGFmdtfeOZb/arcgis/rest/services/Impervious_Surface_2023/FeatureServer |
| 24 | Impervious Surface Commercial Areas | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/UGpGSV1ugL0pHSgX/arcgis/rest/services/Impervious_Surface_Commercial_Areas/FeatureServer |
| 25 | Impervious Compare 2011 to 2020 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/7ww0md22RA7aTw3W/arcgis/rest/services/Impervious_Compare_2011_to_2020/FeatureServer |
| 26 | ImperviousSurfaces | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/OKNnwEOcvx5lXPqr/arcgis/rest/services/ImperviousSurfaces/FeatureServer |
| 27 | North Branch reaches _ Lake County | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/HESxeTbDliKKvec2/arcgis/rest/services/North_Branch_reaches___Lake_County/FeatureServer |
| 28 | Impervious_Surf_PairwiseClip | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/Gv1kxxayzNUcTU5S/arcgis/rest/services/Impervious_Surf_PairwiseClip/FeatureServer |
| 29 | Copernicus Urban Atlas Street Tree & Land Cover | ArcGIS REST | EEA Copernicus | https://image.discomap.eea.europa.eu/arcgis/rest/services/UrbanAtlas |
| 30 | Copernicus High Resolution Layer Imperviousness 10m | ArcGIS REST | EEA Copernicus | https://image.discomap.eea.europa.eu/arcgis/rest/services/GioLandPublic |
| 31 | NLCD 2023 Land Cover & Imperviousness | OGC WMS | MRLC USGS | https://www.mrlc.gov/geoserver/mrlc_display/wms |
| 32 | Dynamic World 10m Near-Real-Time Land Cover | STAC | Google / WRI | https://storage.googleapis.com/earthengine-stac/catalog/GOOGLE_DYNAMICWORLD_V1.json |
| 33 | Impervious Surface of New Jersey from Land Use/Land Cover 2012 Update | ArcGIS FeatureServer | ArcGIS Open Data | https://mapsdep.nj.gov/arcgis/rest/services/Features/Land_lu/MapServer/3 |
| 34 | Impervious Surface in 2021 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/AVP60cs0Q9PEA8rH/arcgis/rest/services/IMPERVIOUS_SURFACE_IN_2021/FeatureServer |
| 35 | Stormwater Impervious Surface Area on Properties | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/v400IkDOw1ad7Yad/arcgis/rest/services/Stormwater_Utility_Impervious_Surface/FeatureServer |
| 36 | Grand River Conservation Authority | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ExP11I9o3OS7Krz9/arcgis/rest/services/Grand_River_Conservation_Authority/FeatureServer |
| 37 | Impervious Surface Coverage | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/yG5s3afENB5iO9fj/arcgis/rest/services/Ratio_Impervious_ALLNYC/FeatureServer |
| 38 | Impervious Surfaces in the Coastal Watershed of NH and Maine, High Resolution - 2015 | ArcGIS FeatureServer | ArcGIS Open Data | https://nhgeodata.unh.edu/nhgeodata/rest/services/EC/ImperviousSurfaces_Coastal_2015/MapServer/0 |
| 39 | Buildings and Impervious Surfaces - SV | ArcGIS MapServer | ArcGIS Open Data | https://gis.coloradosprings.gov/arcgis/rest/services/GeneralUse/BuildingsImpSurfaces/MapServer |
| 40 | Impervious Surfaces | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/M3HWiWPZtHfjKOLc/arcgis/rest/services/Impervious_Surfaces/FeatureServer |
| 41 | Impervious Surface C-CAP 2016 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/7iJyYTjCtKsZS1LR/arcgis/rest/services/ImperviousSurface2016/MapServer |
| 42 | Impervious Surface of New Jersey | ArcGIS MapServer | ArcGIS Open Data | https://mapsdep.nj.gov/arcgis/rest/services/Cached_Layers/Rast_impervious_surface_3857/MapServer |
| 43 | Impervious_surface | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/0Q6HuHqqcg7Zo8zH/arcgis/rest/services/Impervious_surface/FeatureServer |
| 44 | Impervious Surfaces in Michigan | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/FNjlrOFR0aGJ71Tg/arcgis/rest/services/nlcd_2016_impervious_l48_20210604_ZonalSt_Tracts_JTr/FeatureServer |
| 45 | Impervious Surfaces NLCD 2021 for Compass V2 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/uUvqNMGPm7axC2dD/arcgis/rest/services/Impervious_Surfaces_NLCD_2021_for_Compass_V2/FeatureServer |

## Parcels & Cadastral - 113 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | Cadastral Application Support | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/qnjIrwR8z5Izc0ij/arcgis/rest/services/Cadastral_Application_Support/FeatureServer |
| 2 | DC Parcels | ArcGIS MapServer | ArcGIS Open Data | https://gis.dauphincounty.org/arcgis/rest/services/Parcels/MapServer/1 |
| 3 | Eaton Fire Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/RmCCgQtiZLDCtblq/arcgis/rest/services/Parcels_EatonFire/FeatureServer |
| 4 | Palisades Fire Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/RmCCgQtiZLDCtblq/arcgis/rest/services/Parcels_PalisadeFire/FeatureServer |
| 5 | Web Tax Parcel | ArcGIS FeatureServer | ArcGIS Open Data | https://gis.waukeshacounty.gov/host/rest/services/Web_Tax_Parcel/FeatureServer |
| 6 | Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/2AGLxyiJoNiVHKwq/arcgis/rest/services/Parcels/FeatureServer |
| 7 | Tax Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/1Cfo0re3un0w6a30/arcgis/rest/services/Tax_Parcels/FeatureServer |
| 8 | MorganDigitalTaxMaps | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/95PFahBF8eyGEfuc/arcgis/rest/services/MorganDigitialTaxMaps/FeatureServer |
| 9 | Tax Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/95PFahBF8eyGEfuc/arcgis/rest/services/TaxParcels/FeatureServer |
| 10 | Parcels and MOD-IV Composite of New Jersey | ArcGIS MapServer | ArcGIS Open Data | https://maps.nj.gov/arcgis/rest/services/Framework/Cadastral/MapServer/0 |
| 11 | Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/hQZvdtFxRzJpMtdS/arcgis/rest/services/Parcels/FeatureServer |
| 12 | NYS Tax Parcels Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/EbVsqZ18sv1kVJ3k/arcgis/rest/services/NYS_Tax_Parcels_Public/FeatureServer |
| 13 | Tax Parcels Group - Public View | ArcGIS FeatureServer | ArcGIS Open Data | https://ccgis.crawfordcountypa.net/arcgis/rest/services/Crawford_Web/TaxParcelGroup_web/FeatureServer |
| 14 | Parcels - Regional | ArcGIS MapServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/321414f3568b42f3bb29bf9859f03b66/rest/services/PublicMaps/PropertyHousing/MapServer/17 |
| 15 | Tax Parcels | ArcGIS MapServer | ArcGIS Open Data | https://gis.outagamie.org/arcgis/rest/services/Parcels/Parcels_DOCNUM/MapServer/0 |
| 16 | Parcels Current | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/qvkbeam7Wirps6zC/arcgis/rest/services/parcel_file_current/FeatureServer |
| 17 | Parcel Owners | ArcGIS MapServer | ArcGIS Open Data | https://mapping.adamscountypa.gov/arcgis/rest/services/AGOL/Parcel_Owners/MapServer/0 |
| 18 | Connecticut CAMA and Parcel Layer | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Connecticut_CAMA_and_Parcel_Layer/FeatureServer |
| 19 | Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/72b1ee9a4d574ba2bef987e4bca5de0e/rest/services/Parcel/Parcel_Address_Service_Public_V2/FeatureServer |
| 20 | Assessor Parcel Data Rolls 2021 - 2025 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/RmCCgQtiZLDCtblq/arcgis/rest/services/Parcel_Data_2021_Table/FeatureServer |
| 21 | Parcels - NAL | ArcGIS MapServer | ArcGIS Open Data | https://intervector.leoncountyfl.gov/intervector/rest/services/MapServices/TLC_OverlayParnal_D_WM/MapServer/0 |
| 22 | Owner Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.vilascountywi.gov/vilasgis/rest/services/V4/OwnerTaxParcels/FeatureServer |
| 23 | Buncombe County Parcel | ArcGIS MapServer | ArcGIS Open Data | https://gis.buncombecounty.org/arcgis/rest/services/opendata/MapServer/1 |
| 24 | NDGISHUB Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/GOcSXpzwBHyk2nog/arcgis/rest/services/NDGISHUB_Parcels/FeatureServer |
| 25 | CCMAP Assessment Parcels | ArcGIS MapServer | ArcGIS Open Data | https://gis.cccounty.us/arcgis/rest/services/CCMAP/Assessment_Parcels_ArcPro/MapServer/0 |
| 26 | Parcels AGO | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/c9l1e4fKpsCnqD7H/arcgis/rest/services/Parcels_AGO/FeatureServer |
| 27 | Oswego County Active Tax Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/0dC3T96jvK0z64NH/arcgis/rest/services/parcelsActive_view/FeatureServer |
| 28 | Connecticut State Parcel Layer 2023 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Connecticut_State_Parcel_Layer_2023/FeatureServer |
| 29 | Parcel Data | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/A5C0MR9xfkxVRwat/arcgis/rest/services/Parcel_Data/FeatureServer |
| 30 | Tax Plat Boundaries | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/tNJpAOha4mODLkXz/arcgis/rest/services/Tax_Plats/FeatureServer |
| 31 | ParcelsForReporting | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/ikurHvtarxfN6u3u/arcgis/rest/services/ParcelsForReporting/FeatureServer |
| 32 | VT Data - Statewide Standardized Parcel Data - parcel polygons | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/BkFxaEFNwHqX3tAw/arcgis/rest/services/FS_VCGI_OPENDATA_Cadastral_VTPARCELS_poly_standardized_parcels_SP_v1/FeatureServer |
| 33 | Medina Parcel Viewer | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/m37BbrYBtVXq1nb8/arcgis/rest/services/Medina_Parcel_Viewer/FeatureServer |
| 34 | Stark County Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://scgisa.starkcountyohio.gov/arcgis/rest/services/Auditor/StarkCountyParcels/FeatureServer/0 |
| 35 | OC Tax Parcels Public | ArcGIS MapServer | ArcGIS Open Data | https://gisservices.oakgov.com/arcgis/rest/services/Enterprise/EnterpriseOpenParcelDataMapService/MapServer/1 |
| 36 | Parcels - NAL Public | ArcGIS MapServer | ArcGIS Open Data | https://intervector.leoncountyfl.gov/intervector/rest/services/MapServices/TLC_OverlayParNALPublic_D_WM/MapServer/0 |
| 37 | Parcel | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/hQZvdtFxRzJpMtdS/arcgis/rest/services/Parcel/FeatureServer |
| 38 | Proposed Parcels_Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/0dC3T96jvK0z64NH/arcgis/rest/services/Proposed_Parcels_Public/FeatureServer |
| 39 | Historic Tax Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/0dC3T96jvK0z64NH/arcgis/rest/services/Historic_Parcels_Public/FeatureServer |
| 40 | District Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.vilascountywi.gov/vilasgis/rest/services/V4/DistrictTaxParcels/FeatureServer |
| 41 | Tax Parcel Lines | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.vilascountywi.gov/vilasgis/rest/services/V4/TaxParcelLines/FeatureServer |
| 42 | Lake County Parcels: Updated Monthly | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/qQ6tqy9VSUry3ySt/arcgis/rest/services/9_1_2020_Lake_Parcels/FeatureServer |
| 43 | Cadastral Parcels | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.matsugov.us/map/rest/services/OpenData/Cadastral_Parcels/FeatureServer |
| 44 | Tax Parcel Distances Legacy | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.vilascountywi.gov/vilasgis/rest/services/V4/TaxParcelLegacyDist/FeatureServer |
| 45 | Parcels - Hawaii Statewide | ArcGIS MapServer | ArcGIS Open Data | https://geodata.hawaii.gov/arcgis/rest/services/ParcelsZoning/MapServer/25 |
| 46 | Parcel View | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/Pg1yLLk3jMuhxBKI/arcgis/rest/services/ParcelView/FeatureServer |
| 47 | Parcel Points | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.vilascountywi.gov/vilasgis/rest/services/V4/TaxParcelPoints/FeatureServer |
| 48 | County_Cadastral_Data | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/07uNquE7aw4u0I7Q/arcgis/rest/services/Cadastral_Data/FeatureServer |
| 49 | Cadastre complet issu du service de visualisation du cadastre DGFiP global France | WMS | data.gouv.fr | https://kartenn.region-bretagne.fr/ws/cadastre/france.wms?REQUEST=GetCapabilities&SERVICE=WMS&VERSION=1.3.0 |
| 50 | Cadastre : Parcelles | JSON | data.gouv.fr | https://data.rennesmetropole.fr/api/explore/v2.1/catalog/datasets/cadastre-parcelles/exports/json |
| 51 | Cadastre : Sections | JSON | data.gouv.fr | https://data.rennesmetropole.fr/api/explore/v2.1/catalog/datasets/cadastre-sections/exports/json |
| 52 | Cadastre napoléonien | WMS | data.gouv.fr | https://ows.region-bretagne.fr/geoserver/rb/wms |
| 53 | Cadastre : Communes | JSON | data.gouv.fr | https://data.rennesmetropole.fr/api/explore/v2.1/catalog/datasets/cadastre-communes/exports/json |
| 54 | Cadastre minier | GEOJSON | data.gouv.fr | https://static.data.gouv.fr/resources/cadastre-minier/20250124-174127/20250124-18h41-camino-titres-5570.geojson |
| 55 | Cadastre : Bâtiments | JSON | data.gouv.fr | https://data.rennesmetropole.fr/api/explore/v2.1/catalog/datasets/cadastre-batiments/exports/json |
| 56 | Cadastre solaire | JSON | data.gouv.fr | https://datahub.bordeaux-metropole.fr/api/explore/v2.1/catalog/datasets/eg_cada_solaire_s/exports/json |
| 57 | Cadastre mytilicole | WMS | data.gouv.fr | https://ogc.geo-ide.developpement-durable.gouv.fr/wxs?map=/opt/data/stack/mapfiles/1.4/org_38042/1ee58eaa-3185-46f7-a38e-a5ba65135cf5.internet.map&SERVICE=WMS&REQUEST=GetCapabilities |
| 58 | Cadastre aquacole national | ESRI SHAPEFILE | data.gouv.fr | http://www.geolittoral.developpement-durable.gouv.fr/telechargement-en-ligne-donnees-geolittoral-a802.html |
| 59 | Cadastre Minier Camino | GEOJSON | data.gouv.fr | https://ckan2.data.arnia-bfc.fr/dataset/cf84a9a7-8f1b-4d6a-a937-902ff8965fb2/resource/caee84b4-3280-4843-a861-7f1d30066c88/download/camino_mines_et_carrieres_en_bfc.geojson |
| 60 | Cadastre - Unités foncières | JSON | data.gouv.fr | https://data.rennesmetropole.fr/api/explore/v2.1/catalog/datasets/cadastre-unites-foncieres/exports/json |
| 61 | Sections issues du cadastre | JSON | data.gouv.fr | https://data.metropole-dijon.fr/api/explore/v2.1/catalog/datasets/cadastre_sections/exports/json |
| 62 | Bâtis issus du cadastre | JSON | data.gouv.fr | https://data.metropole-dijon.fr/api/explore/v2.1/catalog/datasets/cadastre-bati/exports/json |
| 63 | Adresses extraites du cadastre | GEOJSON | data.gouv.fr | https://adresse.data.gouv.fr/data/adresses-cadastre/latest/geojson/ |
| 64 | Cadastre napoléonien assemblage départemental | JSON | data.gouv.fr | https://opendata.hauts-de-seine.fr/api/explore/v2.1/catalog/datasets/fr-229200506-cadastre-napoleonien-assemblage-departemental/exports/json |
| 65 | Cadastre rénové assemblage départemental | JSON | data.gouv.fr | https://opendata.hauts-de-seine.fr/api/explore/v2.1/catalog/datasets/fr-229200506-cadastre-renove/exports/json |
| 66 | Cadastre : Limites de section | JSON | data.gouv.fr | https://data.rennesmetropole.fr/api/explore/v2.1/catalog/datasets/cadastre-limites-de-section/exports/json |
| 67 | Cadastre vert - Les arbres | SHP | data.gouv.fr | https://opendata.hauts-de-seine.fr//explore/dataset/cadastre-vert-les-arbres/download?format=shp&timezone=Europe/Berlin&use_labels_for_header=false |
| 68 | Cadastre vert - Masses vertes | SHP | data.gouv.fr | https://opendata.hauts-de-seine.fr//explore/dataset/cadastre-vert-masses-vertes/download?format=shp&timezone=Europe/Berlin&use_labels_for_header=false |
| 69 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/seTexOicoRXDvRsJ/arcgis/rest/services/Parcels_Enriched/FeatureServer/0 |
| 70 | PARCELS VIEW | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/kIJQVjhDSsSdR0Xt/arcgis/rest/services/PARCELS_VIEW/FeatureServer/5 |
| 71 | Newark Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/WAUuvHqqP3le2PMh/arcgis/rest/services/Newark_Parcels/FeatureServer/0 |
| 72 | BV Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/9z9tEfqo0TExR9C8/arcgis/rest/services/BV_Parcels/FeatureServer/0 |
| 73 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/K8hCj4l2z1EMabnx/arcgis/rest/services/Parcels_View/FeatureServer/0 |
| 74 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services9.arcgis.com/WAqWnERqM2ce1oen/arcgis/rest/services/Parcels/FeatureServer/58 |
| 75 | Parcels County | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/KYQI4l6C3kTBM5OU/arcgis/rest/services/Parcels_County/FeatureServer/0 |
| 76 | Parcels 2019 | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/4nU7cbKqLfftauX2/arcgis/rest/services/Parcels___2019/FeatureServer/0 |
| 77 | Parcels Proposed | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/iMHDvyzuG2Q2tuit/arcgis/rest/services/Parcels_Future/FeatureServer/58 |
| 78 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/vxOp0tAbyRlC6rYE/arcgis/rest/services/Parcels/FeatureServer/0 |
| 79 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/iMHDvyzuG2Q2tuit/arcgis/rest/services/Parcels/FeatureServer/19 |
| 80 | PARCELS | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/l2GtJ0PfjZzzezxL/arcgis/rest/services/ENERGOV_LAUDERDALE_LAKES_R/FeatureServer/1 |
| 81 | Parcels | ArcGIS MapServer | ArcGIS Hub | https://tiles.arcgis.com/tiles/z1oAk3W6cWVD8swZ/arcgis/rest/services/ParcelsLabelsApr/MapServer/1 |
| 82 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/M0RcaZONLNmkvwdY/arcgis/rest/services/Parcels/FeatureServer |
| 83 | Parcels with Value | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/wEula7SYiezXcdRv/arcgis/rest/services/Parcels_with_Value/FeatureServer/0 |
| 84 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/Llt7kctnaMEA6beb/arcgis/rest/services/Parcels_2024/FeatureServer/0 |
| 85 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/iQAkxbE5rgLj88rC/arcgis/rest/services/Parcels/FeatureServer/0 |
| 86 | Parcels | ArcGIS MapServer | ArcGIS Hub | https://gis.cityofelcampo.org/arcgis/rest/services/Boundaries/Parcels/MapServer/0 |
| 87 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/C5jGehHIWwh9CwVV/arcgis/rest/services/Parcels/FeatureServer/2 |
| 88 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services5.arcgis.com/j0UfBSlXJiINWcjz/arcgis/rest/services/Parcels/FeatureServer/0 |
| 89 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/FQD0rKU8X5sAQfh8/arcgis/rest/services/ParcelManagement/FeatureServer/0 |
| 90 | GO6630 Parcels 09052025 Parcels 3 Assessor | ArcGIS FeatureServer | ArcGIS Hub | https://services8.arcgis.com/MkUfAWaYm2SQf4Qa/arcgis/rest/services/GO6630_Parcels_09052025_Parcels_3_Assessor/FeatureServer/0 |
| 91 | parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services5.arcgis.com/4aeqJB5xSs86LgEv/arcgis/rest/services/parcels/FeatureServer/0 |
| 92 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/WkBUojyNPhsWOk1W/arcgis/rest/services/Parcels/FeatureServer/36 |
| 93 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/3PoDc0AzIyttuM00/arcgis/rest/services/Parcels/FeatureServer/26 |
| 94 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/YhFczgmq8G7YgyNn/arcgis/rest/services/Parcels/FeatureServer/0 |
| 95 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/TBWWZRJoZeMDaqgb/arcgis/rest/services/Parcels/FeatureServer/0 |
| 96 | parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/f4rR7WnIfGBdVYFd/arcgis/rest/services/parcels_/FeatureServer/0 |
| 97 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services5.arcgis.com/Xl0cAd6WMhA7fHTz/arcgis/rest/services/RaymoreGIS2386_Parcel/FeatureServer/0 |
| 98 | Parcels | ArcGIS MapServer | ArcGIS Hub | https://maps.tippecanoe.in.gov/server/rest/services/Parcels/MapServer/0 |
| 99 | Parcels - Arapahoe County | ArcGIS FeatureServer | ArcGIS Hub | https://gis.arapahoegov.com/arcgis/rest/services/OpenDataService/FeatureServer/0 |
| 100 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/sBJkLg2JQW8aX6Ct/arcgis/rest/services/Parcels/FeatureServer/0 |
| 101 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/PplY6LYxgLzp5J0L/arcgis/rest/services/Parcels/FeatureServer/0 |
| 102 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/nJbIFHiSnaX0z0hS/arcgis/rest/services/Milton_Parcels/FeatureServer/1 |
| 103 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/obpUicnfIYG1DOsR/arcgis/rest/services/Sweetwater_Parcels/FeatureServer/1 |
| 104 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/XhE4Nx2bBPScQrhF/arcgis/rest/services/Parcels/FeatureServer/0 |
| 105 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/5UWZI2tAQt1CsRiC/arcgis/rest/services/Parcels/FeatureServer/0 |
| 106 | Parcels | ArcGIS MapServer | ArcGIS Hub | https://gis.ci.northfield.mn.us/arcgis/rest/services/BaseData/Northfield_Parcels/MapServer |
| 107 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/z1oAk3W6cWVD8swZ/arcgis/rest/services/Parcels/FeatureServer/0 |
| 108 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/FDx86LYP2CDhYi9e/arcgis/rest/services/Parcels/FeatureServer/0 |
| 109 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/jespP4GywVY8PeJe/arcgis/rest/services/Parcels/FeatureServer/0 |
| 110 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/kycwcva1achR3cJA/arcgis/rest/services/Parcels/FeatureServer/0 |
| 111 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services5.arcgis.com/Ox3HYmIeiVBmWWrQ/arcgis/rest/services/Parcels/FeatureServer/0 |
| 112 | Parcels - Boulder County | ArcGIS FeatureServer | ArcGIS Hub | https://maps.bouldercounty.org/arcgis/rest/services/PARCELS/PARCELS_OWNER/FeatureServer/0 |
| 113 | Parcels | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/iGd51yxTESMg5eSW/arcgis/rest/services/Parcels/FeatureServer/0 |

## Roads, Driveways & Parking - 82 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | NathanRuserFieldFortifications20230609 | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/SaBe5HMtmnbqSWlu/arcgis/rest/services/RoadGuyFortifications20230609/FeatureServer |
| 2 | Iowa 511 Winter Road Conditions | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/8lRhdTsQyJpO52F1/arcgis/rest/services/511_IA_Road_Conditions_View/FeatureServer |
| 3 | Parking Lots | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/6LvtIYUSMXW8Tb6o/arcgis/rest/services/ParkingLots2017/FeatureServer |
| 4 | Parking Lots | ArcGIS FeatureServer | ArcGIS Open Data | https://services.gis.msu.edu/ags-wayfinding/rest/services/ParkingInfo/MapServer/2 |
| 5 | Layer - Parking_Lots_CampusMap | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/gEkdGxewdPuR5Nso/arcgis/rest/services/Parking_Lots_CampusMap/FeatureServer |
| 6 | City Parking Lots | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/AVP60cs0Q9PEA8rH/arcgis/rest/services/City_Parking_Lots/FeatureServer |
| 7 | Parking Lot | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/2p89s65aBU4qN9v4/arcgis/rest/services/Parking_Lot/FeatureServer |
| 8 | Parking Lots Outline | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/2p89s65aBU4qN9v4/arcgis/rest/services/Parking_Lots_Outline/FeatureServer |
| 9 | Parking Lots | ArcGIS FeatureServer | ArcGIS Open Data | https://egis.santaclaraca.gov/server/rest/services/Stadium/LotsAndZones/MapServer/0 |
| 10 | 2022 Parking Map_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/LhiFhNUVi3aan5qL/arcgis/rest/services/2022_Parking_Map_WFL1/FeatureServer |
| 11 | Parking Lots | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/21H3muniXm83m5hZ/arcgis/rest/services/Parking_Lots/FeatureServer |
| 12 | Parking Lot and Garage | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/yG5s3afENB5iO9fj/arcgis/rest/services/Lot_and_Garage/FeatureServer |
| 13 | Parking Lot 2022 | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/yG5s3afENB5iO9fj/arcgis/rest/services/Parking_Lot_2022/FeatureServer |
| 14 | Parking Lots - Filter by season | ArcGIS FeatureServer | ArcGIS Open Data | https://webmap.whistler.ca/server/rest/services/AGOL/ParkingLots/MapServer/5 |
| 15 | Parking Map 2023_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/6ItOFXGFmdtfeOZb/arcgis/rest/services/Parking_Map_2023_WFL1/FeatureServer |
| 16 | Parking Lots view | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/HMLBxPKXzqtpFXfq/arcgis/rest/services/Parking_Lots_2_view/FeatureServer |
| 17 | Parking Lot Footprints | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/nwPkaLXTDexHnmsW/arcgis/rest/services/2024_Parking_WFL2/FeatureServer |
| 18 | BCPOS Trailhead Parking Lots | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.bouldercounty.org/arcgis/rest/services/ParksOpenSpace/GRParkingLots_Public/MapServer/0 |
| 19 | Parking Lots | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/QQEX0MNt4y7EMyKI/arcgis/rest/services/Parking_Lots/FeatureServer |
| 20 | NCC Parking lots | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/WLyMuW006nKOfa5Z/arcgis/rest/services/NCC_Parking_Open_Portal_view2/FeatureServer |
| 21 | Parking Lot Lines | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/HMLBxPKXzqtpFXfq/arcgis/rest/services/Parking_Lot_Lines/FeatureServer |
| 22 | POIs Parking | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/mXNwDpiENQiMIzRv/arcgis/rest/services/POIs_Parking/FeatureServer |
| 23 | Roads | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/lmuC4NmaSm4GH9h5/arcgis/rest/services/Roads/FeatureServer |
| 24 | Driveways - Enterprise | ArcGIS FeatureServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/668b2d0fba604ebe92e1f5e2b34d884e/rest/services/Parcel_Address/FeatureServer/10 |
| 25 | Parking & Driveways 2013 | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/M6UlcSwoCnDSnFGh/arcgis/rest/services/Driveways_2013/FeatureServer |
| 26 | Driveways View | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/Pg1yLLk3jMuhxBKI/arcgis/rest/services/Driveways_View/FeatureServer |
| 27 | Driveways | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/ePzCWD2awZlZQ5jd/arcgis/rest/services/Driveways/FeatureServer |
| 28 | Driveway Entrance Permits | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.oakville.ca/oakgis/rest/services/ArcGISOnline/AGO_DENG_Permits/MapServer/6 |
| 29 | Driveways | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/0Q6HuHqqcg7Zo8zH/arcgis/rest/services/Driveways/FeatureServer |
| 30 | MDOT SHA ADA Compliance - Driveway Crossings | ArcGIS FeatureServer | ArcGIS Open Data | https://shagbegis1/arcgis/rest/services/Transportation/ADA_Maryland_SHA/MapServer/3 |
| 31 | Driveways and Parking Lots | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/ioennV6PpG5Xodq0/arcgis/rest/services/Driveways_and_Parking_Lots/FeatureServer |
| 32 | Pavement | ArcGIS MapServer | ArcGIS Open Data | https://maps.clarkcountynv.gov/arcgis/rest/services/GISMO/Pavement/MapServer |
| 33 | Pavement Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/rSEU73LH8rcqHJ12/arcgis/rest/services/Pavement_Public_2024/FeatureServer |
| 34 | PavementMarkingPoint_ | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/AK42VSd2ESNY4Vkp/arcgis/rest/services/PavementMarkingPoint_/FeatureServer |
| 35 | Pavement Edge 2022 | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/yG5s3afENB5iO9fj/arcgis/rest/services/Pavement_Edge_2022/FeatureServer |
| 36 | PWOps Pavement Management Layer | ArcGIS FeatureServer | ArcGIS Open Data | https://apps.saltlakecounty.gov/slcogis/rest/services/PWOper/Proposed_Pavement_Management/FeatureServer |
| 37 | Pavement Management Plan Public View_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/MiBZ4u97DWldovjI/arcgis/rest/services/Pavement_Management_Plan_Public_View_WFL1/FeatureServer |
| 38 | Edge of Pavement 2024 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/tAhcHWpOD9ygNPbJ/arcgis/rest/services/Edge_of_Pavement_2024/FeatureServer |
| 39 | Pavement 2024 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/tAhcHWpOD9ygNPbJ/arcgis/rest/services/Pavement_2024/FeatureServer |
| 40 | Pavement | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Pavement/FeatureServer |
| 41 | Pavement | ArcGIS MapServer | ArcGIS Open Data | https://arcgis.cityofls.net/arcgis/rest/services/Pavement/MapServer |
| 42 | RoadNetworkMRT | ArcGIS FeatureServer | ArcGIS Open Data | https://services7.arcgis.com/V33JXkemekmeW9AX/arcgis/rest/services/RoadNetworkMRT/FeatureServer |
| 43 | Road Centerlines of NJ, Hosted, 3424 | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/XVOqAjTOJ5P6ngMu/arcgis/rest/services/Tran_road/FeatureServer |
| 44 | Road Centerlines | ArcGIS MapServer | ArcGIS Open Data | https://arcgis.racinecounty.com/arcgis/rest/services/Mapbook/RoadCenterlines/FeatureServer |
| 45 | Road_Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/GJ2uZAPsEvtmqpe1/arcgis/rest/services/Road_Centerlines_2016/FeatureServer |
| 46 | Road Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/mFxO7gBbusFBQ5o9/arcgis/rest/services/Road_Centerlines/FeatureServer |
| 47 | Road Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/kiHlZpY4RugxH2pF/arcgis/rest/services/Road_Centerlines/FeatureServer |
| 48 | Road Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://geo.forsythco.com/gis2/rest/services/Public/Road_Centerline/FeatureServer |
| 49 | UR_ PH_ Highways _ Master_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/mlCBKKcEqz8ueynA/arcgis/rest/services/UR__PH__Highways___Master_WFL1/FeatureServer |
| 50 | Road Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | http://stmgis.stmarysmd.com/arcgis/rest/services/Public/PublicLayers3/MapServer/0 |
| 51 | Road Centerline | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/Yxem0VOcqSy8T6TE/arcgis/rest/services/Trn_Roads/FeatureServer |
| 52 | Roadlog Centerlines owned and maintained by King County Road Services | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Ej0PsM5Aw677QF1W/arcgis/rest/services/ROADLOG_LINE_1726/FeatureServer |
| 53 | Road Centerlines of Washington County PA | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/LgK9DpUhNjdU0HLy/arcgis/rest/services/Road_Centerlines/FeatureServer |
| 54 | Sumter County Road Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://gisweb.sumtercountyfl.gov/sumtergis/rest/services/Interactive/Road2/MapServer/2 |
| 55 | Road Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/hQZvdtFxRzJpMtdS/arcgis/rest/services/Road_Centerlines/FeatureServer |
| 56 | Fayette County Ohio GIS Road Centerlines Location Based Response System | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/CJpiu5T88EYxY793/arcgis/rest/services/Road_Centerlines/FeatureServer |
| 57 | Road Centerline | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/dmNYNuTJZDtkcRJq/arcgis/rest/services/Road_Centerline/FeatureServer |
| 58 | VT Road Centerline | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.vtrans.vermont.gov/arcgis/rest/services/Master/General/FeatureServer/39 |
| 59 | Road Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://egis.pinellascounty.org/arcgis/rest/services/AGO/Parcels/MapServer/1 |
| 60 | Street Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/HdTo6HJqh92wn4D8/arcgis/rest/services/Street_Centerlines_view/FeatureServer |
| 61 | Street Centerline | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/Mg7DLdfYcSWIaDnu/arcgis/rest/services/Street_Centerline/FeatureServer |
| 62 | Allegheny County Addressing Street Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://gisdata.alleghenycounty.us/arcgis/rest/services/Addressing/Addressing_Centerlines/MapServer/0 |
| 63 | Street Centerline | ArcGIS FeatureServer | ArcGIS Open Data | https://mapping.adamscountypa.gov/arcgis/rest/services/AGOL/Streets/MapServer/103 |
| 64 | Street CenterLine | ArcGIS MapServer | ArcGIS Open Data | https://maps.clarkcountynv.gov/arcgis/rest/services/GISMO/scl/MapServer |
| 65 | Street Centerline | ArcGIS FeatureServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/0925e723eb034a018971d367e77a1d26/rest/services/Address_Field_Verification_Base/FeatureServer/11 |
| 66 | Street Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/RGltUbqpl4h9E3Qh/arcgis/rest/services/Street_Centerlines/FeatureServer |
| 67 | Street Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/q2nSlChj7QgGTANO/arcgis/rest/services/Street_Centerlines/FeatureServer |
| 68 | Street Centerlines | ArcGIS MapServer | ArcGIS Open Data | https://gis.miottawa.org/arcgis/rest/services/HostedServices/StreetCenterlines/MapServer |
| 69 | Street Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/zdB7qR0BtYrg0Xpl/arcgis/rest/services/ODC_TRANS_STREET_L/FeatureServer |
| 70 | Street Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/tNJpAOha4mODLkXz/arcgis/rest/services/Transportation/FeatureServer/0 |
| 71 | Street_Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/HSWu3dhzHf7nZfIa/arcgis/rest/services/Street_Centerlines/FeatureServer |
| 72 | Street Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/oIhWXTph9P1clNT3/arcgis/rest/services/StreetCenterlines/FeatureServer |
| 73 | Street Centerlines | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/rt1leD4Hj3sLGHNL/arcgis/rest/services/Street_Centerlines/FeatureServer |
| 74 | Edge of Pavement | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/UWYHeuuJISiGmgXx/arcgis/rest/services/Edgeofavement/FeatureServer |
| 75 | Edge of Pavement and Sidewalks | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/ZpzXpUOckwsAhLFh/arcgis/rest/services/Edge_of_Pavement_and_Sidewalks/FeatureServer |
| 76 | Road Edge of Pavement | ArcGIS FeatureServer | ArcGIS Open Data | https://bcgisdata.baltimorecountymd.gov/arcgis/rest/services/Transportation/Transportation/MapServer/6 |
| 77 | Aspen Edge of Pavement | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.cityofaspen.com/server/rest/services/Aspen/AspenEditEnabled/FeatureServer/11 |
| 78 | Edge of Pavement | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/8Pc9XBTAsYuxx9Ny/arcgis/rest/services/EdgeOfPavement_gdb/FeatureServer |
| 79 | Edge of Pavement | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/tnw4QeCeHfxphFfl/arcgis/rest/services/Edge_of_Pavement/FeatureServer |
| 80 | Edge of Pavement | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/HESxeTbDliKKvec2/arcgis/rest/services/LakeCounty_Planimetrics/FeatureServer/0 |
| 81 | Edge of Pavement Centerline 2001 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/8Pc9XBTAsYuxx9Ny/arcgis/rest/services/EOPcl2001_gdb/FeatureServer |
| 82 | Gutter and Edge of Pavement | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/bD7yhukP2irPxz1v/arcgis/rest/services/Gutter_and_Edge_of_Pavement/FeatureServer |

## Sidewalks, Curbs & Crosswalks - 66 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services8.arcgis.com/EzLR0vC4DOzvTZYk/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 2 | sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/rXa0aMElf2BPjgBA/arcgis/rest/services/sidewalks/FeatureServer/0 |
| 3 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services5.arcgis.com/poSTG6MCE9vGMWJV/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 4 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services8.arcgis.com/g8yM34Z7IOCI3L3m/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 5 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/s8poYNjk231mfH3e/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 6 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/S43FtmdNwd7ad0P0/arcgis/rest/services/Sidewalks/FeatureServer |
| 7 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/ucbvac2Huf0fbL3D/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 8 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services8.arcgis.com/ZhHiePuAZB6hUjFS/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 9 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/A1oRcvECJ7UaClOw/arcgis/rest/services/Sidewalks/FeatureServer |
| 10 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/VyRjdyMziYNF5Bwe/arcgis/rest/services/Trails_and_sidewalks/FeatureServer/0 |
| 11 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/w657bnjzrjguNyOy/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 12 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/ovypB8ighP2NPfFE/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 13 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/f1RRY3KdfLkWdWvF/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 14 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services8.arcgis.com/yuuXjZQbR48666W2/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 15 | SIDEWALKS Features | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/fmL63zawJNFGptQt/arcgis/rest/services/SIDEWALKS_Features/FeatureServer/0 |
| 16 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/uFSCv839a7S1MRb7/arcgis/rest/services/sidewalks/FeatureServer/0 |
| 17 | TOB Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/ukvwaO6AnApVxB5A/arcgis/rest/services/TOB_Sidewalks/FeatureServer/0 |
| 18 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/527lum9o4TRWxIoH/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 19 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/h4X8jlnwCsd4eCZt/arcgis/rest/services/Sidewalks/FeatureServer/15 |
| 20 | Sidewalks Public | ArcGIS MapServer | ArcGIS Hub | https://gisweb.tecumseh.ca/arcgis/rest/services/OpenDataMaps/OpenData_TransParkIntrstDrainConserv_Layers/MapServer/8 |
| 21 | Lansing Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services9.arcgis.com/1bWTvtvBCBaErVYC/arcgis/rest/services/Lansing_Sidewalks/FeatureServer/0 |
| 22 | SIDEWALKS | ArcGIS FeatureServer | ArcGIS Hub | https://firstmap.gis.delaware.gov/arcgis/rest/services/Transportation/DE_Sidewalks/FeatureServer/0 |
| 23 | Sidewalks MAP2020 | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/0L95CJ0VTaxqcmED/arcgis/rest/services/Sidewalks_MAP2020/FeatureServer/0 |
| 24 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/wRItayjSgRt5HTj5/arcgis/rest/services/Farmville_Sidewalks/FeatureServer/1 |
| 25 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/TL5Ii4EYksDBPH1o/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 26 | Sidewalks | ArcGIS MapServer | ArcGIS Hub | https://gis.watertownwi.gov/arcgis/rest/services/General/Street_New/MapServer/13 |
| 27 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/85y0Qvoa7DE6i6ne/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 28 | Sidewalks Existing | ArcGIS MapServer | ArcGIS Hub | https://gis.watertownwi.gov/arcgis/rest/services/Analysis/Sidewalk_Analysis/MapServer/1 |
| 29 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/F7NiRLGNbA2hh7gE/arcgis/rest/services/Sidewalks/FeatureServer/1 |
| 30 | Phoenixville Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/G4S1dGvn7PIgYd6Y/arcgis/rest/services/Chesco_Sidewalks/FeatureServer/0 |
| 31 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/g1fRTDLeMgspWrYp/arcgis/rest/services/Sidewalks_Approved_IMP_SW_Projects/FeatureServer |
| 32 | Sidewalks ToCH | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/7KRXAKALbBGlCW77/arcgis/rest/services/Sidewalks_ToCH/FeatureServer/0 |
| 33 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/9qPLjNtocjo438CJ/arcgis/rest/services/Sidewalks_view/FeatureServer/0 |
| 34 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/CnkB6jCzAsyli34z/arcgis/rest/services/OpenData_RoadTraffic/FeatureServer/0 |
| 35 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://enigma.accgov.com/server/rest/services/SidewalksCurbRamps/FeatureServer/2 |
| 36 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/PZH7SMMue6M4l4UQ/arcgis/rest/services/Sidewalks/FeatureServer/1 |
| 37 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services5.arcgis.com/YRpe0VKTJytZSSIB/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 38 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/yA8uDYLwXT5AnxTb/arcgis/rest/services/SidewalksCurbRamps/FeatureServer/1 |
| 39 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://gis.ctsfl.us/arcgis/rest/services/Hosted/Sidewalk/FeatureServer/0 |
| 40 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/vIya1nhxTJuEecY0/arcgis/rest/services/CurbsAndSidewalks_view/FeatureServer/1 |
| 41 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/OYwao4bWJR5ergop/arcgis/rest/services/SidewalksCurbRamps/FeatureServer/1 |
| 42 | Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/WOKJvFrknOcT2chj/arcgis/rest/services/Sidewalks/FeatureServer/0 |
| 43 | Sidewalks existing PUBLIC | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/WosK7QpOS4eVSn36/arcgis/rest/services/Sidewalks_existing_PUBLIC/FeatureServer/0 |
| 44 | Farmers Branch Sidewalks | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/DN2fPfpggEPlLhP6/arcgis/rest/services/Farmers_Branch_Sidewalks/FeatureServer/0 |
| 45 | Sidewalks MAP2019 | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/0L95CJ0VTaxqcmED/arcgis/rest/services/Sidewalks_MAP2019/FeatureServer/0 |
| 46 | My Sidewalk Monthly export _ w_Apparatus Mode_5 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/k8cLsFwM1kswCLW3/arcgis/rest/services/My_Sidewalk_Monthly_export___w_Apparatus_Mode_5/FeatureServer |
| 47 | Sidewalks | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/HdTo6HJqh92wn4D8/arcgis/rest/services/Sidewalks_View/FeatureServer |
| 48 | Sidewalk_Centerline_view | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/AK42VSd2ESNY4Vkp/arcgis/rest/services/Sidewalk_Centerline_view/FeatureServer |
| 49 | Sidewalks_Snow_Removal_ReadOnly | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/Ce3DhLRthdwbHlfF/arcgis/rest/services/Sidewalks_Snow_Removal_ReadOnly/FeatureServer |
| 50 | DeKalb County Sidewalk Line Network | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/IxVN2oUE9EYLSnPE/arcgis/rest/services/Sidewalk_Line/FeatureServer |
| 51 | Sidewalk Line 2022 | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/yG5s3afENB5iO9fj/arcgis/rest/services/Sidewalk_Line_2022/FeatureServer |
| 52 | Pedestrian Facilities/Sidewalks | ArcGIS MapServer | ArcGIS Open Data | https://intervector.leoncountyfl.gov/intervector/rest/services/MapServices/TLC_OverlaySidewalks_WM_D/MapServer |
| 53 | Marked Crosswalks | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/Marked_Crosswalks_/FeatureServer |
| 54 | Traverse à piéton _ Crosswalk | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/jJ9BCntksycSGAMU/arcgis/rest/services/Traverse_à_piéton___Crosswalk/FeatureServer |
| 55 | Curb Ramp | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.westfield.in.gov/arcgis/rest/services/PublicWorks/CurbRamp/MapServer/0 |
| 56 | Curb Ramps | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/Curb_Ramps_/FeatureServer |
| 57 | Dallas Sidewalk Master Plan June 2021 | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/rwnOSbfKSwyTBcwN/arcgis/rest/services/Dallas_Sidewalk_Master_Plan_June2021/FeatureServer |
| 58 | CONB Curb Ramp and Pedestrian Push Button Inventory | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/HX1EVnYCHIQ7lExY/arcgis/rest/services/CONB_Curb_Ramp_and_Pedestrian_Push_Button_Inventory/FeatureServer |
| 59 | ADA Curb Ramp Conditions | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/p5v98VHDX9Atv3l7/arcgis/rest/services/ADA_Curb_Ramp_Condition_FS_9_View/FeatureServer |
| 60 | SidewalksCurbRamps | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/BrJrVYDObuVeZdbH/arcgis/rest/services/SidewalksCurbRamps/FeatureServer |
| 61 | CRIA CURB RAMP FEATURES | ArcGIS FeatureServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/bee80993eab1442ebe84fcb066adcddb/rest/services/secure/CRIA_CURBRAMP_PROD/FeatureServer |
| 62 | Curb Ramp View | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/kXGqZY4GIOcEYxoF/arcgis/rest/services/Curb_Ramp_View/FeatureServer |
| 63 | CurbRamps_Out_vw | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/0L95CJ0VTaxqcmED/arcgis/rest/services/CurbRamps_Out_vw/FeatureServer |
| 64 | Curb Ramps | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/1VeK15F7oaitDair/arcgis/rest/services/Curb_Ramps/FeatureServer |
| 65 | TRANSPORTATION_curb_ramps | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/0L95CJ0VTaxqcmED/arcgis/rest/services/TRANSPORTATION_curb_ramps/FeatureServer |
| 66 | CURB RAMPS | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/UbfrjwJF0ZkVzVrn/arcgis/rest/services/Curb_Ramps_view/FeatureServer |

## Street Trees & Canopy - 90 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | Designated Canopy Roads | ArcGIS MapServer | ArcGIS Open Data | https://intervector.leoncountyfl.gov/intervector/rest/services/MapServices/TLC_OverlayCanopyRoads_WM_D/MapServer/0 |
| 2 | Tree Canopy 2021 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/ioennV6PpG5Xodq0/arcgis/rest/services/Tree_Canopy_2021/FeatureServer |
| 3 | CANOPY_Data_Parks, Natural, Dev, ROW, Other land | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/xJHn8F2NTtwCMFtX/arcgis/rest/services/CANOPY_OTHERLAND/FeatureServer |
| 4 | Stree tree master plan | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/cNVyNtjGVZybOQWZ/arcgis/rest/services/STMP2022_view/FeatureServer |
| 5 | TreeCanopy2017_Simplified_1ft | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/xJHn8F2NTtwCMFtX/arcgis/rest/services/TreeCanopy2017_Simplified_1ft/FeatureServer |
| 6 | CANOPY_Data_Parkland | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/xJHn8F2NTtwCMFtX/arcgis/rest/services/CANOPY_PARKLAND/FeatureServer |
| 7 | CANOPY_Data_OTHER2 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/xJHn8F2NTtwCMFtX/arcgis/rest/services/CANOPY_OTHER2/FeatureServer |
| 8 | Trees | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/WnzC35krSYGuYov4/arcgis/rest/services/Trees/FeatureServer |
| 9 | Ash Tree View Only Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/brSffcdOV7o1pDVT/arcgis/rest/services/Ash_Tree_View_Only_Public/FeatureServer |
| 10 | Tree Canopy Planting Streets | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/QGKWK2wWwLXCU2G9/arcgis/rest/services/Tree_Canopy_Planting_Streets/FeatureServer |
| 11 | Trees_public | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/7WaXTZEsI88qiQGw/arcgis/rest/services/Trees_public_28ea8360b47c421a9ea2ed9f05e07e65/FeatureServer |
| 12 | WCC Tree Cover | ArcGIS MapServer | ArcGIS Open Data | https://gis.wcc.govt.nz/arcgis/rest/services/Parks/TreeCover/MapServer |
| 13 | Bellingham Tallest Trees Lidar Analysis 2024 | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/RuhjqUIYGQnWxwVG/arcgis/rest/services/Bellingham_Tallest_Trees_v_6_WFL1/FeatureServer |
| 14 | CANOPY_Data_PARKSJUR | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/xJHn8F2NTtwCMFtX/arcgis/rest/services/CANOPY_PARKSJUR/FeatureServer |
| 15 | TreesMap | ArcGIS FeatureServer | ArcGIS Open Data | https://services-eu1.arcgis.com/qVAu4gow1D4Ooh57/arcgis/rest/services/TreesMap/FeatureServer |
| 16 | Significant Trees 2025 | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/773swFbKnmOvqBdL/arcgis/rest/services/Significant_Trees_2025/FeatureServer |
| 17 | Tree Cover_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services7.arcgis.com/bArMqVntXvGojzII/arcgis/rest/services/Tree_Cover_WFL1/FeatureServer |
| 18 | Substandard street tree canopy | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/278L6SNPC4FKp6eI/arcgis/rest/services/Substandard_street_tree_canopy/FeatureServer |
| 19 | Trees_view | ArcGIS FeatureServer | ArcGIS Open Data | https://services7.arcgis.com/lE5mQkgxehcTjzKf/arcgis/rest/services/Trees_view/FeatureServer |
| 20 | TreeInventory | ArcGIS FeatureServer | ArcGIS Open Data | https://ags3.scgov.net/server/rest/services/Hosted/TreeInventory/FeatureServer |
| 21 | Eastview Campus Tree Canopy_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/8vL8ZFWfQxhb4uIP/arcgis/rest/services/Eastview_Campus_Tree_Canopy_WFL1/FeatureServer |
| 22 | Westerville Trees Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/OrM4sGBhxpl5PoQe/arcgis/rest/services/Westerville_Trees_Public/FeatureServer |
| 23 | Tree_Survey_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/zsPW9Wy9yvOQ24dH/arcgis/rest/services/Tree_Survey_WFL1/FeatureServer |
| 24 | Adopt-A-Street Trees | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/A7O8YnTNtzRPIn7T/arcgis/rest/services/Tree_Inventory_PROD_View_for_Adopt_A_Street_Tree/FeatureServer |
| 25 | CANOPY_Data_ParksJur_NTA | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/xJHn8F2NTtwCMFtX/arcgis/rest/services/NTA_CANOPY_ParksJur/FeatureServer |
| 26 | Canopy_Data_ParksJur_CensBlock | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/xJHn8F2NTtwCMFtX/arcgis/rest/services/CBLOCK_CANOPY_PARKSJUR/FeatureServer |
| 27 | TPP_UrbanForestGreening_May2025 | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/0DC4vcLptfOKPtFG/arcgis/rest/services/TPP_UrbanForestGreening_May2025/FeatureServer |
| 28 | BSV Street tree canopy cover ratio | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/yAQXemoDSgzdfV2A/arcgis/rest/services/BSV_Street_tree_canopy_cover_ratio/FeatureServer |
| 29 | MartinsburgStreetTrees_MasterDataset_ViewLayer | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/deAS8KeQ1ASFd1S2/arcgis/rest/services/MartinsburgStreetTrees_MasterDataset_ViewLayer/FeatureServer |
| 30 | Mesa AZ iTree Canopy Cover 2025_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/1gVyYKfYgW5Nxb1V/arcgis/rest/services/Mesa_AZ_iTree_Canopy_Cover_2025_WFL1/FeatureServer |
| 31 | Tree Inventory Map1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/KYvXadMcgf0K1EzK/arcgis/rest/services/Tree_Inventory_Map1/FeatureServer |
| 32 | Tree Plantings Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/buITjRsK0rZsAXbQ/arcgis/rest/services/Tree_Plantings_Public/FeatureServer |
| 33 | Tracts with Percentage of Tree Canopy | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Ej0PsM5Aw677QF1W/arcgis/rest/services/Tracts_with_percentage_of_Tree_Canopy/FeatureServer |
| 34 | Sidewalk and Street Tree Screening Tool | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/LWtWv6q6BJyKidj8/arcgis/rest/services/Sidewalk_and_Street_Tree_Screening_Tool/FeatureServer |
| 35 | Trees RO | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/OPmRdssd8jj0bT5H/arcgis/rest/services/Trees_RO/FeatureServer |
| 36 | Philadelphia Trees Analysis_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/YiULsZbgRKmBtdZN/arcgis/rest/services/Philadelphia_Trees_Analysis_WFL1/FeatureServer |
| 37 | Tree Inventory on Main Campus 2019 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/6fiE7QkLWSPMd0N5/arcgis/rest/services/Tree_Inventory_on_Main_Campus/FeatureServer |
| 38 | WebMap Tree Folks NW 2015_2020_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/8vL8ZFWfQxhb4uIP/arcgis/rest/services/WebMap_Tree_Folks_NW_2015_2020_WFL1/FeatureServer |
| 39 | streettreecincy_public | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/4XlTp6SwwtAtXgjj/arcgis/rest/services/streettreecincy_public/FeatureServer |
| 40 | Trees_Project_Total | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/pNPbgWy7hpfFGWoZ/arcgis/rest/services/Trees_Project_Total/FeatureServer |
| 41 | Plantable Sites for City Trees | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/OrM4sGBhxpl5PoQe/arcgis/rest/services/Tree_Planting_Sites/FeatureServer |
| 42 | City of Solana Beach Tree Benefits Map_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/yrktbS5Xw87hJQvs/arcgis/rest/services/City_of_Solana_Beach_Tree_Benefits_Map_WFL1/FeatureServer |
| 43 | Public Site Trees | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/Xl0cAd6WMhA7fHTz/arcgis/rest/services/Trees/FeatureServer |
| 44 | ACTGOV Mature Trees 2015 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/E5n4f1VY84i0xSjy/arcgis/rest/services/ACT_Urban_MatureTrees_2015/FeatureServer |
| 45 | Sagamore Hills Civic Association - Tree Inventory | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/BZn8g8tzu5WfMokL/arcgis/rest/services/service_154956e355dd414f85ad4afa75237255/FeatureServer |
| 46 | 2025 Tree Canopy Coverage by H3 Hexagon Level 9 | ArcGIS FeatureServer | ArcGIS Open Data | https://services-ap1.arcgis.com/w6r4LlwgJu8O0neQ/arcgis/rest/services/Vegetation_Survey_2025_by_H3_L9/FeatureServer |
| 47 | Street Trees | ArcGIS MapServer | ArcGIS Hub | https://www.portlandmaps.com/arcgis/rest/services/Public/COP_OpenData/MapServer/25 |
| 48 | Street Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/ucbvac2Huf0fbL3D/arcgis/rest/services/StreetTrees/FeatureServer/0 |
| 49 | Tumwater Street Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services6.arcgis.com/ovypB8ighP2NPfFE/arcgis/rest/services/Street_Trees1/FeatureServer/0 |
| 50 | street trees | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/7uJv7I3kgh2y7Pe0/arcgis/rest/services/GreenSkills_Trees_Fall2016/FeatureServer/1 |
| 51 | street trees | ArcGIS MapServer | ArcGIS Hub | https://tiles.arcgis.com/tiles/7uJv7I3kgh2y7Pe0/arcgis/rest/services/GreenSkills_Trees_Fall2016/MapServer/1 |
| 52 | Street Trees 2016 | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/cYiUUgMhu4YB7W9G/arcgis/rest/services/Street_Trees_2016/FeatureServer/0 |
| 53 | Street Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/V6ZHFr6zdgNZuVG0/arcgis/rest/services/Street_Trees/FeatureServer/0 |
| 54 | Prospect Hill Street Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/7uJv7I3kgh2y7Pe0/arcgis/rest/services/Prospect_Hill_Street_Trees/FeatureServer/0 |
| 55 | Street Trees View | ArcGIS FeatureServer | ArcGIS Hub | https://services7.arcgis.com/cw66lBk1O7OM8APn/arcgis/rest/services/Street_Trees_View_2/FeatureServer/0 |
| 56 | Dover - Street Tree Inventory | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/NWUiNpFLGIf9gkGi/arcgis/rest/services/Dover_StreetTreeInventory_FinalData/FeatureServer/0 |
| 57 | Green Infrastructure for Water - Street Trees Opportunity | ArcGIS MapServer | ArcGIS Hub | https://tiles.arcgis.com/tiles/40q5LO3kQh3qjhyV/arcgis/rest/services/GIfW15c__Street_trees_opportunity/MapServer/0 |
| 58 | Street Trees for Cityworks | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Street_Trees/FeatureServer/0 |
| 59 | Quarter Mile Buffer of Zero Street Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services3.arcgis.com/vQ3OYhyPnynK3Zqb/arcgis/rest/services/Quarter_Mile_Buffer_of_Zero_Street_Trees/FeatureServer/0 |
| 60 | Park Hills KY street trees | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/90vxQoG8CT8O1MXs/arcgis/rest/services/Park_Hills_KY_street_trees/FeatureServer/0 |
| 61 | Street ROW Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services2.arcgis.com/zNjnZafDYCAJAbN0/arcgis/rest/services/Street_ROW_Trees/FeatureServer/0 |
| 62 | Street Trees 2025 | ArcGIS MapServer | ArcGIS Hub | https://gis-services.capecodcommission.org/arcgis/rest/services/Planimetrics/Planimetrics2025/MapServer/13 |
| 63 | Street Trees | ArcGIS MapServer | ArcGIS Hub | https://ww8.yorkmaps.ca/arcgis/rest/services/OpenData/Biodiversity/MapServer/0 |
| 64 | Street Tree Inventory Lines | ArcGIS FeatureServer | ArcGIS Hub | https://services8.arcgis.com/5K6vnOH0GkPyJs6A/arcgis/rest/services/Street_Tree_Inventory_Lines/FeatureServer/0 |
| 65 | Street Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services9.arcgis.com/vsQXCXZ0LMZJANxk/arcgis/rest/services/Trees/FeatureServer/0 |
| 66 | Beaverton Street of Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services.arcgis.com/mpOrhWpH9jj0z4rU/arcgis/rest/services/Street_of_Trees/FeatureServer/0 |
| 67 | City Maintained Street Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services8.arcgis.com/5K6vnOH0GkPyJs6A/arcgis/rest/services/City_Maintained_Street_Trees/FeatureServer/0 |
| 68 | City Owned Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services9.arcgis.com/UGpGSV1ugL0pHSgX/arcgis/rest/services/Trees_PlanITGeo/FeatureServer/0 |
| 69 | Street Trees | ArcGIS FeatureServer | ArcGIS Hub | https://services5.arcgis.com/MYtLmLEStmKgdmln/arcgis/rest/services/TCDC_Parks_and_Reserves/FeatureServer/3 |
| 70 | Trees SD | ArcGIS FeatureServer | ArcGIS Hub | https://services1.arcgis.com/eGSDp8lpKe5izqVc/arcgis/rest/services/StreetLight_Trees_Parks/FeatureServer/1 |
| 71 | BUF Street Trees | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Zs2aNLFN00jrS4gG/arcgis/rest/services/BUF_Street_Trees/FeatureServer |
| 72 | Neighborhoods Street Trees | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/quVN97tn06YNGj9s/arcgis/rest/services/Neighborhoods_Street_Trees/FeatureServer |
| 73 | Washington DC Urban Forestry Street Trees | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/nzS0F0zdNLvs7nc8/arcgis/rest/services/Washington_DC_Urban_Forestry_Street_Trees/FeatureServer |
| 74 | New York City_s Green Spaces and Trees 2015_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/707Mk8fFdkSwTkI9/arcgis/rest/services/New_York_City_s_Green_Spaces_and_Trees_2015_WFL1/FeatureServer |
| 75 | CitizenProblems_Street_Trees | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/aJWfVFc3hKf5GLo2/arcgis/rest/services/CitizenProblems_Street_Trees/FeatureServer |
| 76 | TreeCanopy | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/N1ybEAKiuuUIL8Mz/arcgis/rest/services/TreeCanopy/FeatureServer |
| 77 | Seattle Tree Canopy 2021 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/TreeCanopy_Seattle_2021/FeatureServer |
| 78 | Tree Canopy Density 2015 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/ptvDyBs1KkcwzQNJ/arcgis/rest/services/Tree_Canopy_Density_2015/MapServer |
| 79 | Tree Canopy Existing Percent_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/T3FSmui8zLfsD6P1/arcgis/rest/services/Tree_Canopy_Existing_Percent_WFL1/FeatureServer |
| 80 | Cuyahoga County Urban Tree Canopy | ArcGIS MapServer | ArcGIS Open Data | https://gis.cuyahogacounty.gov/server/rest/services/CCPC/UTC2019_Metrics_Final/MapServer |
| 81 | Tree Canopy 2010 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Tree_Canopy/FeatureServer |
| 82 | Percent Tree Canopy | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/j80Jz20at6Bi0thr/arcgis/rest/services/Percent_Tree_Canopy/FeatureServer |
| 83 | TreeEquity_WFL1 Scores | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/qAo1OsXi67t7XgmS/arcgis/rest/services/TreeEquity_WFL1/FeatureServer |
| 84 | Canopy Change Assessment: Tree Canopy Change Metrics | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/sFnw0xNflSi8J0uh/arcgis/rest/services/Tree_Canopy_Change_Metrics/FeatureServer |
| 85 | Tree Canopy 2020 | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/neT9SoYxizqTHZPH/arcgis/rest/services/Tree_Canopy_2020/MapServer |
| 86 | City of Cincinnati Tree Canopy 2020 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/JyZag7oO4NteHGiq/arcgis/rest/services/CPB_Tree_Canopy__Population__and_Resilience_Statistics_WFL1/FeatureServer |
| 87 | Canopy Change Assessment: Tree Canopy Metrics | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/sFnw0xNflSi8J0uh/arcgis/rest/services/Tree_Canopy_Metrics/FeatureServer |
| 88 | Tree Canopy 2021 - Tree Points | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Ej0PsM5Aw677QF1W/arcgis/rest/services/Tree_Canopy_2021_Tree_Points__forrealthistime/FeatureServer |
| 89 | Kansas Rural Tree Canopy | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/djZgF6YJCuO8rbmH/arcgis/rest/services/Kansas_Rural_Tree_Canopy_ArcPro2/MapServer |
| 90 | Tree Canopy Cover in Michigan | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/FNjlrOFR0aGJ71Tg/arcgis/rest/services/nlcd_2016_treecanopy_2019_08_31_ZonalSt_Tracts_JTr/FeatureServer |

## Traffic Signs, Signals & AADT - 51 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | NCDOT AADT Traffic Segmentation | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/NuWFvHYDMVmmxMeM/arcgis/rest/services/NCDOT_AADT_Traffic_Segmentation/FeatureServer |
| 2 | Traffic Signal Lights Viewer | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/XxHmL09eFqJWI0gE/arcgis/rest/services/Traffic_Signal_Lights_Viewer/FeatureServer |
| 3 | MDOT SHA Annual Average Daily Traffic AADT | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/njFNhDsUCentVYJW/arcgis/rest/services/MDOT_SHA_Annual_Average_Daily_Traffic/FeatureServer |
| 4 | TxDOT 5-Year Statewide AADT Traffic Counts Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/KTcxiTD9dsQw4r7Z/arcgis/rest/services/TxDOT_5_Year_Statewide_AADT_Traffic_Counts/FeatureServer |
| 5 | NCDOT AADT Web Map_WFL2 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/NuWFvHYDMVmmxMeM/arcgis/rest/services/NCDOT_AADT_Web_Map_WFL2/FeatureServer |
| 6 | TxDOT Ramp AADT Traffic Counts Public | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/KTcxiTD9dsQw4r7Z/arcgis/rest/services/TxDOT_Ramp_AADT_Traffic_Counts/FeatureServer |
| 7 | NCDOT AADT Web Map_WFL_2023Nov7 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/NuWFvHYDMVmmxMeM/arcgis/rest/services/NCDOT_AADT_Web_Map_WFL_2023Nov7/FeatureServer |
| 8 | AADT | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/FCaUeJ5SOVtImake/arcgis/rest/services/AADT/FeatureServer |
| 9 | Annual Average Daily Traffic AADT | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/aIrBD8yn1TDTEXoz/arcgis/rest/services/ADT_COMP_2020Dissolved/FeatureServer |
| 10 | County_Wicklow_Road_Traffic_Special_Speed_Limits__Bye_Laws_of_2017 | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/hQOfkHGHCu8mgDpG/arcgis/rest/services/County_Wicklow_Road_Traffic_Special_Speed_Limits__Bye_Laws_of_2017/FeatureServer |
| 11 | AADT Rounded | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/pA2nEVnB6tquxgOW/arcgis/rest/services/AADT_Rounded/FeatureServer |
| 12 | TxDOT TPP Annual AADT Data SPM View | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/KTcxiTD9dsQw4r7Z/arcgis/rest/services/TxDOT_TPP_Annual_AADT_Data_SPM_View/FeatureServer |
| 13 | Maryland Annual Average Daily Traffic - Annual Average Daily Traffic SHA Statewide AADT Lines | ArcGIS FeatureServer | ArcGIS Open Data | https://mdgeodata.md.gov/imap/rest/services/Transportation/MD_AnnualAverageDailyTraffic/FeatureServer/1 |
| 14 | City of Sacramento Traffic Signals | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/54falWtcpty3V47Z/arcgis/rest/services/City_of_Sacramento_Traffic_Signals/FeatureServer |
| 15 | Traffic Signal Status EOC view | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/buITjRsK0rZsAXbQ/arcgis/rest/services/TrafficSignalStatusEOC_view/FeatureServer |
| 16 | Traffic Signals and Pedestrian Signals | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/0L95CJ0VTaxqcmED/arcgis/rest/services/TRANSPORTATION_signals2/FeatureServer |
| 17 | MDOT SHA CHART Traffic Signal Issue | ArcGIS FeatureServer | ArcGIS Open Data | https://chartimap1.sha.maryland.gov/arcgis/rest/services/CHART/ActionEvents/MapServer/0 |
| 18 | Traffic Signals | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/9Nl857LBlQVyzq54/arcgis/rest/services/Traffic_Signals/FeatureServer/0 |
| 19 | Traffic Signal Status | ArcGIS FeatureServer | ArcGIS Open Data | https://cotinter.leoncountyfl.gov/cotinter/rest/services/Vector/COT_DriverInfoCenterJoin_D_WM/MapServer/0 |
| 20 | Traffic Signals | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/WnzC35krSYGuYov4/arcgis/rest/services/Traffic_Signals/FeatureServer |
| 21 | NCDOT Traffic Signals Public View | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/NuWFvHYDMVmmxMeM/arcgis/rest/services/NCDOT_Traffic_Signals_Public_View/FeatureServer |
| 22 | Traffic Signals_P | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/cYPAijXv24o8BjFq/arcgis/rest/services/Traffic_Signals_P/FeatureServer |
| 23 | Traffic Signal Cntrl Cabinets | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Traffic_Signal_Cntrl_Cabinets/FeatureServer |
| 24 | Traffic Signal Fiber | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Traffic_Signal_Fiber/FeatureServer |
| 25 | Traffic Signal Fiber Intersect Points | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Traffic_Signal_Fiber_Intersect_Points/FeatureServer |
| 26 | Traffic Signals | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Traffic_Signals/FeatureServer |
| 27 | Anno Traffic Signal IdNo | ArcGIS MapServer | ArcGIS Open Data | https://tiles.arcgis.com/tiles/ZYlQy38aWlfDG1Qh/arcgis/rest/services/Anno_Traffic_Signal_IdNo/MapServer |
| 28 | Traffic Signal Loop Detectors | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Traffic_Signal_Loop_Detectors/FeatureServer |
| 29 | Streetlights | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/F1v0ufATbBQScMtY/arcgis/rest/services/Streetlights/FeatureServer |
| 30 | Streetlights_ | ArcGIS FeatureServer | ArcGIS Open Data | https://services-ap1.arcgis.com/3o0vFs4fJRsuYuBO/arcgis/rest/services/Streetlights_/FeatureServer |
| 31 | Streetlights | ArcGIS FeatureServer | ArcGIS Open Data | http://mapdata.lasvegasnevada.gov/clvgis/rest/services/Transportation/Streetlights/MapServer |
| 32 | streetlight__STLT_ | ArcGIS FeatureServer | ArcGIS Open Data | https://services-ap1.arcgis.com/3o0vFs4fJRsuYuBO/arcgis/rest/services/streetlight__STLT_/FeatureServer |
| 33 | StreetLights | ArcGIS MapServer | ArcGIS Open Data | https://gis.cedarparktexas.gov/mapping/rest/services/VIEW/Street_Lights/MapServer |
| 34 | Streetlights_Live | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/vKW905PfXKLsl0J9/arcgis/rest/services/Streetlights_Live/FeatureServer |
| 35 | PROD_Urban_Streetlight_WFS | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/nwOWud3N87omtuFQ/arcgis/rest/services/PROD_Urban_Streetlight_WFS/FeatureServer |
| 36 | Streetlights | ArcGIS MapServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/1640868edb264161986d3b4446f144dc/rest/services/StreetLights/StreetLights_AGO/MapServer |
| 37 | Street Lights | ArcGIS MapServer | ArcGIS Open Data | https://maps.london.ca/server/rest/services/Street_Light_Inventory/MapServer |
| 38 | Street Lights View | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/XxHmL09eFqJWI0gE/arcgis/rest/services/Street_Lights_View/FeatureServer |
| 39 | Street Lighting | ArcGIS FeatureServer | ArcGIS Open Data | https://services-eu1.arcgis.com/SuC1rPA4UP1jdgwy/arcgis/rest/services/Street_Lighting/FeatureServer |
| 40 | Street Lighting | ArcGIS FeatureServer | ArcGIS Open Data | https://services-eu1.arcgis.com/9MmxkLJT84uEwsJx/arcgis/rest/services/Street_Lighting/FeatureServer |
| 41 | Street Lighting | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/rXJ6QApc2sOtl1Pd/arcgis/rest/services/Street_Lighting/FeatureServer |
| 42 | Street Light Controllers | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Street_Light_Controllers/FeatureServer |
| 43 | Street Lights | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/X4jBywOcHsB7HKqU/arcgis/rest/services/Street_Lights/FeatureServer |
| 44 | Street Lights Other | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/NqY8dnPSEdMJhuRw/arcgis/rest/services/Street_Lights_Other/FeatureServer |
| 45 | Traffic_Signs | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/F1v0ufATbBQScMtY/arcgis/rest/services/Traffic_Signs/FeatureServer |
| 46 | Programmable Traffic Sign | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/AhxrK3F6WM8ECvDi/arcgis/rest/services/Programmable_Traffic_Sign/FeatureServer |
| 47 | DTOP_VALIDATED_TRAFFIC_SIGNS_FROM_MASTER | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/197PQCYisDghAled/arcgis/rest/services/DTOP_VALIDATED_TRAFFIC_SIGNS_FROM_MASTER/FeatureServer |
| 48 | Traffic Signs view | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/8xg0ntvPHd0DEjki/arcgis/rest/services/Traffic_Signs_view/FeatureServer |
| 49 | Traffic Sign Feature Layer | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/IjP9BJi77tsOI6vD/arcgis/rest/services/Traffic_Sign_R1_4/FeatureServer |
| 50 | Traffic_Signs_Mapillary_11_20_2020 | ArcGIS MapServer | ArcGIS Open Data | https://ax1mapsrv4.cityoflewisville.com/server/rest/services/PublicServices/Traffic_Signs_Mapillary_11_20_2020/MapServer |
| 51 | Traffic Sign | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/VCZSohy9bsHzD6Fq/arcgis/rest/services/Traffic_Sign/FeatureServer |

## Transit Stops & Routes - 103 datasets

| # | Dataset | Protocol | Source | Endpoint |
|---:|---|---|---|---|
| 1 | GoRaleigh Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/v400IkDOw1ad7Yad/arcgis/rest/services/GoRaleigh_BusStops/FeatureServer |
| 2 | NSFV BRT Transit Connections | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/TNoJFjk1LsD45Juj/arcgis/rest/services/SM5_Connections/FeatureServer |
| 3 | Seattle Transportation Plan Transit Element | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/Seattle_Transportation_Plan_Transit_Element/FeatureServer |
| 4 | Bus Stop locations | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/dEKgZETqwmDAh1rP/arcgis/rest/services/Bus_Stop_locations/FeatureServer |
| 5 | MDC Transit Map_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/x8hVn8E430o6KX45/arcgis/rest/services/MDC_Transit_Map_WFL1/FeatureServer |
| 6 | Bus Route Map - Bus lanes | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/LHYr6B7cFUs40aCx/arcgis/rest/services/TRA_BusLanes_3857/FeatureServer |
| 7 | METRO transit layers | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/p8QKnlioaN3sruqA/arcgis/rest/services/METRO_transit_layers/FeatureServer |
| 8 | Bus Route Map - Clearways | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/LHYr6B7cFUs40aCx/arcgis/rest/services/TRA_Clearways_3857/FeatureServer |
| 9 | Transit Lanes | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/JkPEgZJGxhSjYOo0/arcgis/rest/services/OpenData_TransitLanes/FeatureServer |
| 10 | BikeAndBusRoutes | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/sixrqw8b8BHDvWq2/arcgis/rest/services/BikeAndBusRoutes/FeatureServer |
| 11 | Maryland Transit - MTA Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://mdgeodata.md.gov/imap/rest/services/Transportation/MD_Transit/FeatureServer/9 |
| 12 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://utility.arcgis.com/usrsvcs/servers/0dedb7728640496bb5da05e4ca048a08/rest/services/BusinessDynamicServices/PublicTransport/MapServer/0 |
| 13 | Bus_Stop_view | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/w9x0fkENXvuWZY26/arcgis/rest/services/Bus_Stop_view/FeatureServer |
| 14 | Bus stops | ArcGIS FeatureServer | ArcGIS Open Data | https://map.cornwall.gov.uk/arcgis/rest/services/CCmap/MapServer/20 |
| 15 | CT Transit New Haven Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/AWSPcxcHO7OnZlnu/arcgis/rest/services/CT_Transit_New_Haven_Bus_Stops/FeatureServer |
| 16 | Valley Metro Bus Stops Original | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/2t1927381mhTgWNC/arcgis/rest/services/ValleyMetroBusStops/FeatureServer |
| 17 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services-eu1.arcgis.com/wdkaMMi37JKIwKkl/arcgis/rest/services/EdinburghBusStops_View/FeatureServer |
| 18 | Shuttle Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services-eu1.arcgis.com/wdkaMMi37JKIwKkl/arcgis/rest/services/Shuttle_Bus_Stops_View/FeatureServer |
| 19 | Bus Stops Public View | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/YTApDBs0YanBdxkq/arcgis/rest/services/Bus_Stops_Public_View/FeatureServer |
| 20 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/21H3muniXm83m5hZ/arcgis/rest/services/BusStops/FeatureServer |
| 21 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/jE713NegKgI3j2Kj/arcgis/rest/services/Bus_Stops/FeatureServer |
| 22 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/11XBiaBYA9Ep0yNJ/arcgis/rest/services/Bus_Stops_2/FeatureServer |
| 23 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/2p89s65aBU4qN9v4/arcgis/rest/services/Bus_Stops/FeatureServer |
| 24 | Metro Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://maps2.dcgis.dc.gov/dcgis/rest/services/DCGIS_DATA/Transportation_Rail_Bus_WebMercator/MapServer/53 |
| 25 | CARTS-Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://smgis.sanmarcostx.gov/arcgis/rest/services/AllDataProd/CS_prod/MapServer/5 |
| 26 | LMA Bus Stop Story Board Fenway MidEx_WFL1 | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/9xzGQaRAmwKMyvBj/arcgis/rest/services/LMA_Bus_Stop_Story_Board_Fenway_MidEx_WFL1/FeatureServer |
| 27 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/9Nl857LBlQVyzq54/arcgis/rest/services/Bus_Stops/FeatureServer |
| 28 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/rp0R3ANPwsAdELpS/arcgis/rest/services/Bus_Stops_LYNX/FeatureServer |
| 29 | 3CDC SORTA Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/JyZag7oO4NteHGiq/arcgis/rest/services/3CDC_SORTA_Bus_Stops/FeatureServer |
| 30 | Transit Routes and Stops Open Data | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/ICybsLmBXrZCZV3x/arcgis/rest/services/Transit_Routes_and_Stops_view/FeatureServer |
| 31 | Essex Bus Stops NaPTAN view | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/2YYldcvahRdcVBRi/arcgis/rest/services/Essex_Bus_Stops_NaPTAN_view/FeatureServer |
| 32 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/xZdwPkpmRbwxg3N8/arcgis/rest/services/Streatham_Bus_Stops/FeatureServer |
| 33 | Transit Presto Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/QJebCdoMf4PF8fJP/arcgis/rest/services/Bus_Stops/FeatureServer |
| 34 | Calgary Transit Stops by Route Cross Reference | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/AVP60cs0Q9PEA8rH/arcgis/rest/services/Calgary_Transit_Stops_by_Route_Cross_Reference/FeatureServer |
| 35 | Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/snfDNSrRKzTzlDky/arcgis/rest/services/Transit_Stops/FeatureServer |
| 36 | MD Local Transit Stops_PublicView | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/njFNhDsUCentVYJW/arcgis/rest/services/MD_Local_Transit_Stops_PublicView/FeatureServer |
| 37 | WeGo Transit Stops and Routes | ArcGIS FeatureServer | ArcGIS Open Data | https://services7.arcgis.com/EGmB20G57rbr4fjI/arcgis/rest/services/WeGo_Transit_Stops_and_Routes/FeatureServer |
| 38 | Half-Mile Walkshed of High Capacity & Frequent Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Ej0PsM5Aw677QF1W/arcgis/rest/services/HCFT_WALKSHED_AREA_3030/FeatureServer |
| 39 | High Capacity and Frequent Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Ej0PsM5Aw677QF1W/arcgis/rest/services/HCFT_STOPS_POINT_3031/FeatureServer |
| 40 | Bus Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/iLWAxhpxafhOza2U/arcgis/rest/services/BusStop_GTFS_August8/FeatureServer |
| 41 | Transit Stops Regional | ArcGIS FeatureServer | ArcGIS Open Data | https://services.sacog.org/hosting/rest/services/Hosted/Transit_Stops_Regional/FeatureServer |
| 42 | Service: Virginia Public Transportation | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/9oDT7ErWemWCzvY7/arcgis/rest/services/Transit_Data_October_2021/FeatureServer |
| 43 | World Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/4J5SL9a8ALg9oNpW/arcgis/rest/services/Transit_Stops_RC1/FeatureServer |
| 44 | San Francisco transit stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/cFEFS0EWrhfDeVw9/arcgis/rest/services/FP__3857__US_SanFrancisco__Transit_stops_in_service/FeatureServer |
| 45 | Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.roundrocktexas.gov/arcgis/rest/services/Transportation/TRANSPORTATION__MULTI/MapServer/16 |
| 46 | San Francisco transit stops planned | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/cFEFS0EWrhfDeVw9/arcgis/rest/services/FP__3857__US_SanFrancisco__Transit_stops_planned/FeatureServer |
| 47 | Triton Transit Stops SL | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/mXNwDpiENQiMIzRv/arcgis/rest/services/Triton_Transit_Stops_SL/FeatureServer |
| 48 | Major Transit Stop Quarter Mile Walksheds | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/SDCI_Transit_Stop_Walksheds/FeatureServer |
| 49 | Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/pXGyp7DHTIE4RXOJ/arcgis/rest/services/Transit_Stops/FeatureServer |
| 50 | Welland Transit Stops | ArcGIS MapServer | ArcGIS Open Data | https://arcgisweb.welland.ca/serverprodpub/rest/services/OpenData/OPENDATA_Active_Transit_Stops/MapServer |
| 51 | Maryland Local Transit - Prince Georges County Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://mdgeodata.md.gov/imap/rest/services/Transportation/MD_LocalTransit/FeatureServer/22 |
| 52 | WeGo Public Transit Stops and Routes | ArcGIS FeatureServer | ArcGIS Open Data | https://services7.arcgis.com/EGmB20G57rbr4fjI/arcgis/rest/services/WeGo_Public_Transit_Database_View_Test/FeatureServer |
| 53 | Los Angeles Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/4yjifSiIG17X0gW4/arcgis/rest/services/LA_Stops_Enriched/FeatureServer |
| 54 | Transit_Routes_and_Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services7.arcgis.com/8iAE9RYcVCN6ZjpB/arcgis/rest/services/Transit_Routes_and_Stops/FeatureServer |
| 55 | 2024 Public Transit Lines | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/RmCCgQtiZLDCtblq/arcgis/rest/services/2024_Public_Transit_Lines/FeatureServer |
| 56 | WSDOT - Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://data.wsdot.wa.gov/arcgis/rest/services/Shared/TransitData/MapServer/2 |
| 57 | Atlanta Transit Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/4yjifSiIG17X0gW4/arcgis/rest/services/AtlantaTransitStops/FeatureServer |
| 58 | Calgary Transit Routes | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/AVP60cs0Q9PEA8rH/arcgis/rest/services/Calgary_Transit_Routes/FeatureServer |
| 59 | Triton Transit Route Lines | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/mXNwDpiENQiMIzRv/arcgis/rest/services/Triton_Transit_Route_Lines/FeatureServer |
| 60 | Grey Transit Route Routes and Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://gis.grey.ca/server/rest/services/Public/GC_GTR/FeatureServer |
| 61 | Regional Transit Routes | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/Sq7KUOgahdDkqoAp/arcgis/rest/services/Regional_Transit_Routes/FeatureServer |
| 62 | Welland Transit Routes | ArcGIS MapServer | ArcGIS Open Data | https://arcgisweb.welland.ca/serverprodpub/rest/services/OpenData/OPENDATA_Dissolved_Transit_Routes/MapServer |
| 63 | Schedule 2 - Transit Routes: Kingston Zoning By-Law | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/5GRYvurYYUwAecLQ/arcgis/rest/services/Schedule_2_Kingston_Transit_Route/FeatureServer |
| 64 | Transit Routes | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/iLWAxhpxafhOza2U/arcgis/rest/services/Fredericton_Transit_Routes_Public_View/FeatureServer |
| 65 | Transit_Route2_Reference | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/nzS0F0zdNLvs7nc8/arcgis/rest/services/Transit_Route2_Reference/FeatureServer |
| 66 | Transit_Route1_Reference | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/nzS0F0zdNLvs7nc8/arcgis/rest/services/Transit_Route1_Reference/FeatureServer |
| 67 | RDN Transit 2020 | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/D2GiQOd2jzaj2Pzh/arcgis/rest/services/RDN_Transit_2020/FeatureServer |
| 68 | Cascade East Transit Routes | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/JisFYcK2mIVg9ueP/arcgis/rest/services/CET_Transit_Routes/FeatureServer |
| 69 | California Transit Routes | ArcGIS FeatureServer | ArcGIS Open Data | https://caltrans-gis.dot.ca.gov/arcgis/rest/services/CHrailroad/CA_Transit_Routes/FeatureServer |
| 70 | Light Rail Stations of NJ Transit | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/M0t0HPE53pFK525U/arcgis/rest/services/NJTransit_Light_Rail_Stations/FeatureServer |
| 71 | Valley Metro Light Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/2t1927381mhTgWNC/arcgis/rest/services/ValleyMetroRailStations/FeatureServer |
| 72 | Bus and Railway Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services-eu1.arcgis.com/wdkaMMi37JKIwKkl/arcgis/rest/services/Stations_Bus_Railway_View/FeatureServer |
| 73 | Rail Stations of NJ Transit | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/M0t0HPE53pFK525U/arcgis/rest/services/NJTransit_Rail_Stations/FeatureServer |
| 74 | Light Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/YBp5dUuxCMd8W1EI/arcgis/rest/services/Light_Rail_Stops/FeatureServer |
| 75 | Rail Station | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/yG5s3afENB5iO9fj/arcgis/rest/services/RailStation_view/FeatureServer |
| 76 | Regional Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/9U43PSoL47wawX5S/arcgis/rest/services/SEPTA_-_Regional_Rail_Stations/FeatureServer |
| 77 | Rail Lines and Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services8.arcgis.com/TNoJFjk1LsD45Juj/arcgis/rest/services/Rail_Lines_and_Stations/FeatureServer |
| 78 | Railway Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/ebkxxNZzyEryhBeM/arcgis/rest/services/Railway_Stations/FeatureServer |
| 79 | Sound Transit Light Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/sound_transit_stations/FeatureServer |
| 80 | TRAX Light Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://maps.rideuta.com/server/rest/services/Hosted/TRAX_Light_Rail_Stations/FeatureServer |
| 81 | Via Rail Station in Quinte West | ArcGIS FeatureServer | ArcGIS Open Data | https://services3.arcgis.com/cpi3xYswHz1VWunb/arcgis/rest/services/via_rail_stn/FeatureServer |
| 82 | LightRailStationsPhotos | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/2t1927381mhTgWNC/arcgis/rest/services/LightRailStationsPhotos/FeatureServer |
| 83 | Virginia Passenger Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services9.arcgis.com/9oDT7ErWemWCzvY7/arcgis/rest/services/Virginia_Passenger_Rail_Stations/FeatureServer |
| 84 | Light Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/UXbywc7dSkfgdPp4/arcgis/rest/services/Light_Rail_Stations/FeatureServer |
| 85 | National Rail Stations GLA | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/YswvgzOodUvqkoCN/arcgis/rest/services/National_Rail_Stations_GLA/FeatureServer |
| 86 | Rail Station Exits | ArcGIS FeatureServer | ArcGIS Open Data | https://services5.arcgis.com/XqaKEQIgV03geG0E/arcgis/rest/services/MRT_Station_Exit/FeatureServer |
| 87 | Light Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Jgebb6fYtCNgCfPv/arcgis/rest/services/Light_Rail_Stations/FeatureServer |
| 88 | NJ Passenger Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Aur8tCo478N3VovT/arcgis/rest/services/NJ_Passenger_Rail_Stations/FeatureServer |
| 89 | Singapore Rail Network | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/hkW6eGvd2CYWvCNM/arcgis/rest/services/Singapore_Rail_Network/FeatureServer |
| 90 | Light Rail Lines of NJ Transit | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/M0t0HPE53pFK525U/arcgis/rest/services/NJTransit_Light_Rail/FeatureServer |
| 91 | Valley Metro Light Rail | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/2t1927381mhTgWNC/arcgis/rest/services/ValleyMetroRail/FeatureServer |
| 92 | Station Area Overlay | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/Station_Area_Overlay_/FeatureServer |
| 93 | Light Rail Routes | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/YBp5dUuxCMd8W1EI/arcgis/rest/services/Light_Rail_Routes/FeatureServer |
| 94 | Light Rail Corridor Under Investigation AC | ArcGIS FeatureServer | ArcGIS Open Data | https://services1.arcgis.com/n4yPwebTjJCmXB6W/arcgis/rest/services/Light_Rail_Corridor_Under_Investigation_AC/FeatureServer |
| 95 | Future Light Rail Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services6.arcgis.com/YBp5dUuxCMd8W1EI/arcgis/rest/services/Future_Light_Rail_Stops_new/FeatureServer |
| 96 | Light Rail | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/UXbywc7dSkfgdPp4/arcgis/rest/services/Light_Rail/FeatureServer |
| 97 | Sound Transit Link Light Rail Alignment | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/ZOyb2t4B0UYuYNYH/arcgis/rest/services/Sound_Transit_Link_Light_Rail_Alignment/FeatureServer |
| 98 | Light Rail Lines | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/Jgebb6fYtCNgCfPv/arcgis/rest/services/Light_Rail_Lines/FeatureServer |
| 99 | Light Rail Stops | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/uCXeTVveQzP4IIcx/arcgis/rest/services/Light_Rail_Stops/FeatureServer |
| 100 | Light Rail Lines | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/uCXeTVveQzP4IIcx/arcgis/rest/services/Light_Rail_Lines/FeatureServer |
| 101 | New Jersey Railroad Network | ArcGIS FeatureServer | ArcGIS Open Data | https://services.arcgis.com/HggmsDF7UJsNN1FK/arcgis/rest/services/NJRailRoadNetworkOpenData/FeatureServer |
| 102 | Light Rail Track 2020 | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/cEcV2eKpmBtlBVpA/arcgis/rest/services/LRT_tracksUpdated09172020/FeatureServer |
| 103 | Light Rail Stations | ArcGIS FeatureServer | ArcGIS Open Data | https://services2.arcgis.com/fUAsosS8WXl3mXcn/arcgis/rest/services/Light_Rail_Stations/FeatureServer |
