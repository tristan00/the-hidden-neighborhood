# MassGIS 15 cm orthophotos and fine back-yard detection

Notes for `crates/mapgen/src/ortho.rs` (fetch) and `crates/mapgen/src/detect_fine.rs` (detection and the merge
with NAIP). Written 2026-11-22. **Used** by `build_from_sources` (`Sources::fine`; `real::apply_aerial` merges its
detections with NAIP's, and `streets::measure` reads street widths off it); `load_area` fetches it in Massachusetts.

## The source

| | |
|---|---|
| Imagery | MassGIS **2025** statewide aerial imagery, flown 2025-03-18 to 2025-04-23 (14 days), leaf-off, cloud-free. 8-bit, 4-band, 15 cm (7.5 cm on Cape Cod). This is the newest keyless MassGIS imagery; the 2023 (`orthos2023`) and 2021 (`orthos2021`) layers are the same kind and are listed on the same server. |
| Colour service | `https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Aerial_Imagery_2025/MapServer` |
| Colour-infrared service | `https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Aerial_Imagery_2025_CIR/MapServer` (bands near-infrared, red, green in R, G, B: the near-infrared band is the tile's red channel) |
| Access | Keyless. Tile layers only (`capabilities: Map,TilesOnly,Tilemap`); there is no `ImageServer`/`exportImage` (the `.../ImageServer` URL answers 404). The alternative is the 1.5 km JPEG 2000 downloads listed by the `Color_2025_Aerial_Imagery_Index` feature layer (`services1.arcgis.com/hGdibHYSPO59RG1h/.../FeatureServer/0`, field `URL`), which need a JPEG 2000 decoder and are hundreds of MB; not used. |
| Tile request | `GET {service}/tile/{level}/{row}/{col}`, Web Mercator (EPSG:3857), 256 px tiles, standard ArcGIS Online / Google grid. Colour: level 20 (the layer's `maxLOD`; 0.149 m Mercator, 0.110 m on the ground at 42.4° N). Colour-infrared: level 19 (its `maxLOD`; 0.22 m on the ground). Format "Mixed": JPEG inside the state, PNG only where a tile has transparency (state edge); PNG tiles are treated as missing (black, "no data"). |
| Licence | ArcGIS item "Massachusetts 2025 Aerial Imagery (Tile Service)", licence field: *"No restrictions apply to these data. … Acknowledgement of MassGIS would be appreciated for products derived from these data."* Suggested credit (in `ortho::ATTRIBUTION`): "Aerial imagery: MassGIS (Bureau of Geographic Information), Commonwealth of Massachusetts EOTSS, 2025". |
| Coverage | Massachusetts only (`ortho::COVERS`, the same box as the MassGIS parcel provider). |

### What `ortho::fetch_cached(bbox, size, cache_dir)` does

1. Every colour tile at level 20 touching the square (plus a pixel of margin), fetched 6 at a time with `curl`
   (3 tries each): **132 tiles for Arlington, 121 for Framingham** (~19 kB each), then 36-42 colour-infrared
   tiles at level 19.
2. Bilinear resampling onto exactly the grid `aerial::Aerial` uses for NAIP: the map square in lat/lon, row 0 the
   north edge, columns and rows linear in longitude and latitude, at **0.15 m/px: 2000 × 2000 px for 300 m**
   (NAIP is 1000 × 1000 on the same square, so a NAIP pixel is exactly 2 × 2 fine pixels).
3. Saved as `ortho_massgis2025_{s}_{w}_{n}_{e}_rgb.jpg` (quality 90), `..._nir.jpg` (grey, quality 85) and a
   `.txt` note (date range, source). The returned `Aerial` is decoded from the saved JPEGs, so a fresh fetch and a
   cache hit give identical pixels. `date` = `2025-03-18/2025-04-23` (no per-tile date is published),
   `items` = the two service names. If the infrared layer fails, `nir` is all zero and NDVI falls back to the
   green-excess stand-in in `detect::ndvi`.

Measured: a fresh 300 m square takes **3.5 s** (≈ 175 tiles, ≈ 3.3 MB downloaded) and is byte-for-byte the same on
a second fetch; a cache hit is only the JPEG decode. Fixture files: Arlington 1.16 MB colour + 0.71 MB infrared,
Framingham 1.03 MB + 0.63 MB (each under 2.5 MB; 1.9 and 1.7 MB per place).

Tools: `mapgen ortho-fetch <lat> <lon> <size_m> <cache_dir>`; `mapgen us-fine <name|all> <out_dir> [tile_px]
[zoom] [kinds]` writes `detections.tsv`, a crop gallery per kind (`gallery_<Kind>_N.jpg`, 15 m round each
detection) and overlay tiles (detections, lot lines in yellow, footprints in red, a 10 m grid), and prints the
NAIP-alone and merged counts; `FINE_DEBUG=x,y` (map metres) makes every detector say why it dropped pieces near
that point; `mapgen us-fine-probe <name> <col,row>...` prints pixel features.

## What the leaf-off photo is like

* Spring colours: lawns barely green (Framingham) or still dormant tan (Arlington); leaf litter tan; deciduous
  trees are bare branches, so the ground under them shows (and so do their branch shadows). Evergreens are solid.
* On the infrared layer most built things have a **negative** NDVI: pool covers and trampoline mats about -0.25,
  roofs -0.05 to -0.2, paving -0.1; soil and litter about 0; dormant lawn +0.05; green lawn +0.2. So "not roof" for
  registration is NDVI > -0.04 here (NAIP uses > 0.12 in summer).
* Pools are under their winter covers (dark, green or blue tarps), so the photo sees a pool's outline but not
  water. Cars are everywhere and parked in different places than in the 2023 NAIP photo.
* The imagery is not a true ortho: tall roofs lean up to ~3 m away from their footprints, and shadows fall NNE
  (Arlington, measured 22° east of north) or NNW (Framingham, 22° west of north) depending on the flight.

## The detectors (all classical, `detect_fine::detect(photo, map)`)

Registration reuses `detect.rs` (`register_veg`, `lean_mask_upto`, `Raster`, hull/min-rect). Measured shift onto
the OSM footprints: Arlington (-1.5, -0.45) m, Framingham (+0.45, -0.15) m. Everything is judged against a robust
local background (annulus 2.5-6 m, buildings and ways left out). Order, each claiming its pixels:

| Kind | Rule in one line |
|---|---|
| Car | Three masks (brighter than the paving round it, darker, coloured) plus their union (white car split by a dark windscreen); car-width blobs split into cars along their length (4.9 m each) or side by side; a dark car's shadow trimmed off; must sit on paving, differ from it, be busy inside (windows) and not be a piece of a longer sidewalk strip. |
| Trampoline | Dark, smooth, round (6-22 m², roundness ≥ 0.68), NDVI < -0.03, a lighter pad on ≥ 5 of 8 sides, not a building's shadow; outline = circle 0.5 m beyond the dark mat. |
| Pool (covered) | Large smooth non-vegetation piece in a cover colour (dark, blue or green), 14-110 m², edge clearly distinct all round, not a building's shadow. |
| Hot tub | Dark compact square lid 1.6-2.9 m within 10 m of the house, casting a shadow. |
| Greenhouse (new kind) | Very light (> 185), unsaturated, slightly textured rectangle 2-40 m² off the house, casting a shadow. |
| Shed / garage | A compact roof-like rectangle (box mask, or a paving-coloured rectangle) off the house that casts a shadow (shadow-side/sun-side ring brightness < 0.85); garage if ≥ 18 m² and on a driveway or by a way. Returned separately as `outbuildings: Vec<(Vec<Vec2>, bool)>`. |
| Play set | Dark mulch pad 9-70 m² on the lawn (not paving), with a structure on it (bright / coloured / busy pixels 4-50 %) including some coloured plastic. |
| Raised bed | Soil darker and browner than the yard (≥ 18), crisp rectangle 0.6-2 × 1-7 m, smooth inside; in a row (a like neighbour side by side or end to end) or alone on clean ground; ≤ 30 m from the house; not a building's shadow. |
| Woodpile | Long narrow (≥ 2.2:1), busy, brown-grey block by a lot line or building that casts a shadow, not by a way, not in the woods. |
| Deck | Timber-coloured rectangle (fill ≥ 0.78, ≥ 2 m wide) against the house, casting a shadow. |
| Patio / driveway | Grey paving (NDVI < -0.03, red-blue < 16, smooth); driveway when it reaches within 2.5 m of a way; patio within 8 m of the house, smooth, on clean ground, not dark in a building's shadow. |
| Garden bed | Soil/mulch darker than the yard (≥ 20), solid, smooth inside, on clean ground, ≤ 20 m from the house, not a building's shadow. |

Bins and compost bins: **not attempted**. A wheelie bin is 0.6 × 0.7 m (4 × 5 px) and a compost cone 0.8 m; at
15 cm with JPEG blur they are indistinguishable from shrubs, AC units, steps and shadows. No new kind was added for
them. Fire pits are clearly visible in Framingham (stone rings 1.5-2 m) but were left out of scope (no kind).

### `merge(naip, fine)`

Same object = overlapping (a centroid inside the other, or IoU ≥ 0.2) and the same kind or the same family (water:
pool/hot tub; paving: patio/driveway/deck; beds: raised/garden). The fine outline replaces the NAIP one; NAIP
keeps what only it sees. A NAIP bed or patio under a fine trampoline/play set/woodpile/greenhouse is dropped. A
fine non-water object on a NAIP pool is dropped (spring cover misread). **Exception for water:** a fine pool or hot
tub with no NAIP pool under it is dropped (summer NAIP is the authority on open water; on the fixtures the
fine-only "pools" were shadows on paving), unless the NAIP list is empty.

## Results on the two fixtures

Counts (fine alone; NAIP alone; merged):

| Kind | Arlington fine | Arlington NAIP | Arlington merged | Framingham fine | Framingham NAIP | Framingham merged |
|---|---|---|---|---|---|---|
| Pool | 3 | 3 | 3 | 4 | 5 | 5 |
| Patio | 15 | 77 | 83 | 6 | 52 | 48 |
| Driveway | 39 | 45 | 61 | 21 | 16 | 25 |
| Deck | 0 | 6 | 6 | 1 | 6 | 7 |
| Raised bed | 5 | 7 | 12 | 3 | 8 | 11 |
| Garden bed | 23 | 54 | 75 | 7 | 68 | 74 |
| Trampoline | 1 | 0 | 1 | 1 | 0 | 1 |
| Play set | 0 | – | 0 | 1 | – | 1 |
| Woodpile | 1 | – | 1 | 2 | – | 2 |
| Car | 27 | – | 27 | 7 | – | 7 |
| Greenhouse | 0 | – | 0 | 1 | – | 1 |
| Hot tub | 0 | 0 | 0 | 0 | 0 | 0 |
| Outbuildings (shed/garage) | 2 / 0 | | | 2 / 0 | | |

Run time: 3.3-3.6 s per fixture (release), most of it registration and the per-building lean search.

### Hand check

Every fine detection was looked at in its crop gallery (15 m round it, outline drawn) and judged true, false or
unsure; recall was counted against objects I marked by eye in full-resolution views of the photo (four 150 m
quarters per fixture, plus 75 m tiles where needed). "Seen" counts only what is clear at 15 cm; small or shaded
objects I could not make out are not in it. Unsure detections are counted as false in the precision.

| Kind | Arlington: precision (true/detected) | recall (found/seen) | Framingham: precision | recall | Comment |
|---|---|---|---|---|---|
| Car | ~17/27 (63 %) | 5/18 in the NE quarter (~28 %) | 3/7 (43 %) | low (most driveway cars missed) | Misses white cars on light concrete and cars pressed against houses or each other; false ones are sidewalk pieces, shadows by houses, pool-cover edges, tree shadows on the cul-de-sac asphalt. |
| Raised bed | 2/5 (2 unsure) | 2/2 | 2/3 | 2/5 (the block of 3 oblong + 2 square beds) | Arlington's curved stone-walled terraces are not found (not timber rectangles). Lone beds in leaf litter are the false ones. |
| Garden bed | ~15/23 (65 %) | not measured | 4/7 | not measured | Mulch borders along fences and drives, mulched tree rings. Many foundation beds are dropped by the shadow rule; dark patches by houses remain the main error. |
| Pool (covered) | 1/3 | 1/4 | 4/4 | 4/6 | Arlington false ones are shadows on paving (the merge drops them: no NAIP pool there). Light grey kidney covers read as paving. |
| Trampoline | 0/1 (unsure: a round dirt patch) | – (none seen) | 1/1 | 1/1 | |
| Play set | – | – (none seen) | 1/1 | 1/1 | Found by its mulch pad; a play set on bare lawn would be missed. |
| Greenhouse | – | – | 0/1 (unsure: 1.5 m light box by the beds, greenhouse or plastic shed) | – | No certain greenhouse in either square. |
| Hot tub | – | – (none certain) | – | – | Nothing detected after tightening; an earlier version's only hit was a dark square of unknown use. |
| Woodpile | 0/1 (unsure: a strip between houses) | – | 0/2 (1 unsure along a garage wall, 1 false in the woods) | – | No woodpile was certain by eye in either square; treat this detector as unproven. |
| Deck | – | 0/1 (a pergola-covered deck seen, not found) | 1/1 | low | Tightened to need a rectangle that casts a shadow; dormant lawn next to houses has deck colours. |
| Patio | ~4/15 (~25 %) | not measured | 0/6 | not measured | **Weakest.** False ones are roof the footprint misses (leaning or unmapped wings) and long driveways or roads not reaching a mapped way. |
| Driveway | ~25/39 (~65 %) | most driveways touching a road | ~14/21 (~67 %) | most | False ones: shaded roof edges, grey litter in the woods. |
| Shed / garage | 0/2 | not measured | 1/2 (the shed on the pool deck) | not measured | Sheds on paving merge with the paving; small sheds under trees are missed. |

### Weak spots

* **Roofs not covered by the footprint** (lean up to ~3 m, unmapped porches and wings) show up as "patio" or
  "driveway" next to houses. LiDAR heights (or a roof/ground edge test) would fix this; until then prefer NAIP
  patios or drop fine patios that touch a footprint.
* **Cars**: recall is low, especially white cars on light concrete (they differ from it only by their edges and
  shadow) and cars touching each other or a house. A template search over orientations, or change detection
  against the 2023 NAIP photo (parked cars move), would help.
* Leaf-off **woods** are full of dark blotches; every soil/dark detector needs a "clean ground" ring test and a
  distance-to-house limit, which costs recall at the back of big wooded lots.
* Pools are covered in spring, so the fine photo only refines NAIP's pools; a light grey cover reads as paving.
* Thresholds were tuned on these two squares only (and the detector is sensitive to the JPEG quality: re-encoding
  at 82 instead of 90 moved a raised bed in or out). Expect to re-check on new places with `mapgen us-fine`.
* No bins, compost bins or fire pits.

Debug pictures from the hand check (galleries and tiles) are reproducible with
`mapgen us-fine all <dir> 1000 0.9`.
