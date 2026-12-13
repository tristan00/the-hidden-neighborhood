# LATE-2 edit log: what the lost work did (12-11T17:19Z to 12-12T08:24Z)

Source: `LATE-2.edits.txt` (8,137 lines, 389 entries). Sessions: `92cd75e3` (12-11T17:19 to 12-12T02:12), `b5dae093` (12-12T03:05 to 08:24), and the interiors subagent `b5dae093/agent-ab22ddc01b8b8e607`, which worked in a scratch worktree (`int_wt`). Its files were copied into the main tree at 04:55.

None of this code survives: it was uncommitted when the deletion happened. In the "where" column, the file is the repo path the edit touched, and `Lnnnn` is the line in LATE-2.edits.txt where the edit text sits. Line numbers in the v13 head tree cannot be given, because the head tree predates these edits.

"Evidence it worked" counts only what is visible in the log. Most commands piped build, test or audit output to the screen, but the log records the commands, not their output. So the usual answer is "none in log", even where an audit was run.

## 1. Capabilities

| id | area | capability (what it produces or does, concretely) | where (path : log lines) | inputs/data/models used | evidence it worked | red flags |
|---|---|---|---|---|---|---|
| L2-01 | ground-cover/terrain | Water, Footway, Paved and Bare area polygons get a measured `colour` sampled from the aerial photo. It samples a grid of about 900 points (`step = sqrt(area/900)`, at least m_per_px), skips tree crowns (r+1 m), and needs at least 20 px. Paved: keep pixels where `t[1] < max(t0,t2)+8 && luma>=60 && chroma < (R>=G>=B ? 0.42 : 0.16)*hi`, then trimmed_median(0.3,0.85). Water: trimmed_median(0.15,0.75), kept only if luma<130. The client renders the colour through `vernacular::seen(t)` (t/1.6), with surface type from paving_table. | crates/area_describer priors.rs `tint_ground` : L42-L108, L891-L951, L1231, L2182-L2203, L2344-L2353, L2603, L2814 ; client ground.rs, vernacular.rs `seen` | aerial RGB, gain correction, tree crowns | none in log | Aerial-photo colour sampling feeds the render directly. Magic chroma and luma thresholds (`0.42 : 0.16`, `luma<130`). |
| L2-02 | sidewalks/curbs | Rail-fence placement: the crest is stepped back 0.5 m at a time until it is at least 2.2 m off the track and off roads (`outer_half+0.6`). Fence kept only where `dist_to_way > 2.0`. | crates/mapgen/src/boundaries.rs : L109-L127, L513-L537 | OSM railways and roads | none | none |
| L2-03 | other (locale) | Describer `country()` remaps CH by coordinates: `FR if lon<7.2, IT if lat<46.4, DE if lat>47.5&&lon<9.55 else AT`. NL becomes `DE if lon>6 else BE`. At 00:05, `country_at` border refinements were added (CH, an NL staircase, a BE diagonal, FR east/Pyrenees, DE exclusions), with test `border_towns_get_their_country`. | crates/area_describer export.rs : L219-L237 ; area country_at : L2510-L2565 | lat/lon only | One test was added. Its assertion that (47.56,7.59) is "CH" appears to contradict the 17:45 remap. | Geography-locked hand-drawn borders. The CH remap folds Switzerland into neighbouring countries by lat/lon cutoffs. |
| L2-04 | props/street-furniture | Bicycles. `cycling_for(country)` table: NL .27, DK .16, DE .11, BE/SE .10, CH/FI .08, AT/JP .07, IT .04, FR .03, US/CA/AU/NZ .01, else .02. Client `street_bikes`: cap = cycling*360. Step = (1.2/cycling).clamp(6,48), ×0.7 with a cycle lane. Bikes stand on the sidewalk band (search from width/2+0.4 in 0.5 m steps), within 10 m of a shop/restaurant/apartments or on a cycle lane, with 2.6 m car clearance, set perpendicular to the kerb, in groups of 1+seed%(1+cycling*20) spaced 0.75 m. Rack bikes = min(4, cycling*25+seed%2). bicycle_rental becomes a CycleStand "rental" with 4 bikes. Cycle stands wanted +cycling*60. | area cycling_for ; SiteVernacular.cycling ; MapData::cycling() ; client world_mesh.rs street_bikes, fixtures.rs, found.rs : L238-L346, L1194, L2170-L2185, L2321 | country code, OSM shops/amenities, cycle lanes | none | Per-country table. Invented objects (bikes placed without observation). |
| L2-05 | fences/walls/hedges | Probability that an observed fence material is used raised from 0.65 to 0.85. | crates/mapgen/src/enclosure.rs : L414 | OSM fence material | none | Magic number |
| L2-06 | vegetation/trees | Leaf and grass shader tint. Final leaf saturation 0.62 (path: 0.7, 0.58, 0.48, 0.62). `aerial_tint = street_tint * vec3(0.43,0.64,0.51)` mixed by `cam_hi` (camera height). street_tint (1.12,1.08,1.14)/(1.32,1.18,1.24). Reflectance ×(1-0.6*cam_hi). Grass saturation 0.84 to 0.66. Tuned with vegstat.py (green share/mean/sat of eval photos from run v16_i_rs) and crowncol.py/crown250.py (crown colour in 250 eval aerial photos). | client assets leaf.wesl, grass.wesl : L456-L512, L538-L567, L2853-L2891 | eval photos | Only the eval statistics the scripts printed. | Tuned to eval photos (5.1). Camera-height-dependent tint (`cam_hi`). |
| L2-07 | facades/windows/materials | Window/balcony counts: feature `seed%4 < (Historic\|Interwar ? 1 : 2)`. Bays: `e.len>=11 → 2 else 1`. Window shine `0.16+0.84*grazing`. Set right after a window-count analysis of eval photos. | client buildings.rs, surface.wesl : L568-L599 | era, seed | none | Eval-driven; seed-random |
| L2-08 | roofs | Sim roof rise: `(short*(0.3+0.1*attic)).clamp(0.9+2*min(attic,1), 3.2+1.6*attic)`, with attic = roof.levels clamped to 0..2. | crates/sim surface.rs : L600-L615 | roof:levels | none | Magic numbers |
| L2-09 | interiors | Kitchen fit-out. Counters extend from the sink/stove anchors, up to 3×0.6 m each side. Counters and sinks may sit under windows whose sill is above top+0.03. Inner-wall clearance is `INNER_WALL_HALF_M + BASEBOARD_M` (fix 3.5). KitchenBin removed and the bin stashed under the Sink. Kitchen needs `area >= 12.0` (was 8.5). Dresser 1.3×0.42 added. Skids get no crawlspace. | crates/mapgen furnish.rs, interior.rs ; sim/client furniture : L952-L1174, L1175, L1334-L1367 | room geometry | none | none |
| L2-10 | interiors | Kitchen floor always wood (`mix(floor_wood, candy(168,122,78), 0.4)`); worktops (176,146,112)/(168,134,98). Chosen after running the "JuanMa360/room-classifier" model on eval kitchen renders (roomcls.py). | client indoor.rs : L1253-L1280, L2712-L2730 | HF room classifier on eval renders | Only the classifier scores | Tuned to the eval classifier (5.1). |
| L2-11 | props/street-furniture | US-style mast arms only for US/CA/MX (`SiteVernacular.mast_arms`), and only where width ≥ 8.5 or the road is Arterial. Poles slimmed (radius 0.2 to 0.14). Car parks of at least 600 m² get lamps on a 30 m grid, 16 m spacing. | area, fixtures.rs, props.rs, street_furniture.rs : L1281-L1327 | country, OSM car parks | none | Country list |
| L2-12 | buildings/footprints | Storey heights. per/base = 2.7/0.4 for House/Shed/Garage/Greenhouse, else 3.1/0.6. want = floor(storeys)*per + base. With no observed eaves, height = clamp(want, …). With observed storeys and no parts, if height < floor(storeys)*per*0.8 and want ≤ 2*height, then height = want, and `rise_from` = want if ridge−want ≥ 1.5. PITCHED_RISE_M 0.85. Garage/Shed/Greenhouse modelled storeys capped at 1. | crates/mapgen import.rs : L1328, L1407-L1431, L2488, L5814-L5846, L6365 | OSM levels/height, LiDAR ridge | none | Repair pass that overwrites measured height |
| L2-13 | buildings/footprints | Footprints, part outlines and holes go through `clamp_poly` unsimplified; `shell()` simplify_ring 0.2 removed. | crates/mapgen import.rs : L13-L41 | OSM/Overture outlines | none | none |
| L2-14 | lots/parcels | Front grading (FRONT_M 8, FRONT_GRADE 0.12). A paved building's base is capped at street-side ground z + STOOP_M + 0.12·d. Free ground within 8 m of roads is clamped to base−0.6..base+0.42. Foundation foot = max(ground_floor+0.12, 0.32). | crates/mapgen grading.rs ; client buildings.rs : L1380, L1491-L1820, L1832 | terrain DEM | none | Repair pass on terrain |
| L2-15 | streets | Backdrop roads: drawn roads heading out of the map are extended 420 m (`ROAD_ON_M`) as carriageway plus pavement strips. Backdrop trees skip ways. | crates/mapgen backdrop.rs : L1717-L1764 | OSM | none | Magic constant |
| L2-16 | data-source | Overture road/rail filter. Span-weighted "gone" share (tunnel, under_construction, abandoned, disused, level<0) of at least 0.5 means skip. Bridge only if the is_bridge span is at least 1.0. | crates/mapgen overture.rs : L1926-L1986 | Overture transportation | none | none |
| L2-17 | lighting/rendering | Fix for blank renders: AutoExposure speed 150 to 90; `Time<Virtual>` max_delta 1/30 s at Startup; exposure range back to (-8..=8). | client camera.rs, lighting.rs : L2005-L2128 | none | none (blank renders in run v16_m_250 were the trigger) | `set_max_delta` may have been inserted twice (once by Bash, once by Edit) |
| L2-18 | facades/windows/materials | Stone palette warmed: `[[224,206,170],[214,190,148],[206,192,164],[226,216,192],[196,172,138],[176,166,150]]` | assets/data/palettes.json : L2179 | eval photos (per LOST_WORK 5.1) | none | Tuned to eval photos (5.1) |
| L2-19 | facades/windows/materials | Wall prior: plaster regions move the brick probability into stucco (`p[pl]+=p[br]; p[br]*=0.04`). Plaster countries: CH AT IT ES PT GR SI HR IE, plus DE/FR when lat<51.2. US stucco box `lat<31&&lon>-88 \|\| lon<-104.5&&lat<42`. | area_describer priors.rs : L2206-L2320 | country, lat/lon | none | Geography-locked lat/lon boxes |
| L2-20 | props/street-furniture | Tram catenary: wire 5.8 m above non-bridge tram rails, poles every 30 m at offsets ±3.6/6/8.5 m, arm 6.1 m. | client world_mesh.rs : L2228-L2273, L2469 | OSM tram railways | none | Invented poles (inferred from tram tags) |
| L2-21 | lighting/rendering | Span lamps hung 7.2 m up across the street between facades (buildings ≥7.5 m; back ≤4.5, front 4..16, total ≤18) for DE/AT/CH only. | area SiteVernacular.span_lamps ; fixtures.rs : L2376-L2438 | country, buildings | none | Country list |
| L2-22 | streets | Bridge-end ramps: wing length `(h-base)*10`, clamped to 1.5..6. | client ground.rs : L2442-L2468 | bridge heights | none | none |
| L2-23 | markings/crossings | Shared `Way::lane_lines(drives_left, bridge)` returning `LaneLine {Centre, Lane, Edge{left,muted}}`. The client paints a yellow centre line where centerline_yellow, a yellow far edge on one-way motorways, and muted edges at 25% toward the road colour. The audit uses the same function. | crates/sim map.rs ; client ground.rs ; mapgen audit.rs : L2606-L2711 | OSM lanes, country | none | none |
| L2-24 | markings/crossings | A crossing is pruned unless it is narrow (<2.5 m, unmarked, unsignalled) or both landings (±(w/2+0.45)) are hard and in bounds. | crates/mapgen lib.rs : L2731-L2743 | OSM crossings, surfaces | none | none |
| L2-25 | roofs | Roof reflectance for shingle/pantile/membrane set to 0.24; slate 0.44 to 0.24. Paint colour clamp 24..220 / 16..228. | client tex/mod.rs, paint.rs : L2795-L2813 | eval photos (5.1) | none | Tuned to eval photos (5.1) |
| L2-26 | lots/parcels | Garage drives. A* over a DriveGrid that knows lot ownership (FOREIGN_COST 6). A drive reaches the street directly (weight 1.0) or through grid.route from squeeze points (weight 1.6), within GARAGE_REACH_M 50; STRAY_M allows 6 m on foreign lots. Unreachable or doorless garages become `shed()` (Other if ≥4 m tall, else Shed). | crates/mapgen lots.rs, lib.rs : L3008-L3163, L3184-L3288, L3480-L3530 | lots, roads, garages | none in log | Repair pass (changes building type) |
| L2-27 | fences/walls/hedges | `area::front_bounds_for(country, median year)` gives the shares of front boundaries (wall, hedge, picket) for eras <1945, <1975 and later, per region. US/CA [[.02,.08,.10],[0,.03,.03],[0,.03,.02]]; GB/IE [[.45,.25,.15],[.30,.20,.10],[.08,.12,.05]]; AU/NZ [[.15,.15,.30],[.15,.15,.30],[.05,.10,.10]]; else [[.30,.25,.25],[.30,.25,.25],[.10,.25,.20]]. Enclosure: walled → wall 0.9; desert/dense core → none. | area ; mapgen priors/enclosure.rs : L3480-L3600, L4384-L4459 | country, median year_built | none | Per-country tables. An earlier version put region logic inside mapgen (a 5.4 dead end). |
| L2-28 | driveways/walks | A driveway is accepted on paving evidence alone (the `!sure` filter was dropped). A "driveway" containing at least 2 road samples (one per STRIP_M) is treated as a street strip. | crates/mapgen paving.rs : L3590-L3599, L4745-L4760 | aerial paving, roads | none | none |
| L2-29 | ground-cover/terrain | Cover rings: the largest traced ring is the outer, the rest become holes. Overture land rings with opposite winding become holes. Köppen BW*/BSh decides arid (precipitation formula otherwise). Crown suppression `sup = r*CROWN_GAP` (1.5). | describer cover.rs, overture.rs, climate.rs : L3600-L3628, L4326-L4363, L4993-L5014 | Overture, Köppen | none | none |
| L2-30 | roofs | LiDAR: FITTED_SHARE 0.7 (roof fits that explain less are discarded). Skillion only if the across-profile off-plane RMS ≤ max(0.2*rise, 0.25). | lidar/roofs.rs, lidar/mod.rs : L4326, L4643-L4678 | LiDAR points | none | Use site of FITTED_SHARE not in log |
| L2-31 | props/street-furniture | Kerb furniture. Speed signs on major or speed-tagged roads with len ≥ SPEED_SIGN_M*0.5. Undated mailboxes use the median year; KERB_MAIL_YEAR 1960. No poles on streets where at least half of the 10 m samples are within 60 m of an alley. Lamp spacing 55 m for US/CA/AU/NZ, else 32 m. Telephone poles (GB/IE) every 70 m on residential roads; drop lines to ≤8 buildings. Give-way junctions false for US CA MX BR AR CO PE CL ZA JP. | street_furniture.rs, fixtures.rs, area : L3967, L4530-L4546, L4993, L5250-L5271, L5751-L5794, L5894-L5945 | country, year_built, OSM | none | Country lists; invented poles and signs |
| L2-32 | streets | Turning circles at road ends (turn_start_m/turn_end_m) stamped DRIVE\|ROAD. USUAL_SURFACE_SHARE 0.75: untagged roads take the usual surface. | drivable.rs, streets.rs : L4974-L4992, L6145-L6179 | OSM | none | none |
| L2-33 | buildings/footprints | House and terrace eaves = 0.4 + 2.7×storeys (HOME_BASE_M/HOME_STOREY_M); other buildings use the GBDT height model. | describer priors.rs : L5130-L5208 | storeys, GBDT model | none | LOST_WORK 3.3 says the audit eave row was redefined to match. The redefinition is not in this log. |
| L2-34 | vegetation/trees | Tree genus is a weighted pick from ecology.tree_genera. SHRUB pixels with LiDAR height <0.3 m become NONE. Yard tree tops use canopy height and need TREE_M ≥ 3.0. NIR photo (`leafy`) is passed to apply_lidar. | features.rs, yard.rs, describer lib.rs : L5074, L5437, L5619-L5637, L5723-L5741 | ecology, LiDAR, NIR | none | none |
| L2-35 | parking (streets) | Kerb parking occupancy: TAKEN 0.15, TAKEN_NO_DRIVE 0.83, capped at 0.94. No kerb parking on unfronted through or one-way roads. | parking.rs : L1677, L6080-L6094 | lots with/without drives | none | Invented parked cars |
| L2-36 | interiors | Interiors subagent work, copied in at 04:55. Rooms grow into unclaimed floor (GROW_M 1.5). Spanning-tree doors (door_spot in 0.2 m steps, avoiding stairs). `connect_floor` relabels rooms. A basement only below a stair foot; attic rooms only with a hatch. Stairs chain (each flight starts at the previous top). `roomy()` relabels undersized rooms as Storage. A root hall if area<9. fronts.rs gives a garage front only when there is no interior. | mapgen interior.rs, interior/{layout,buildings,envelope}.rs, sim map/fronts.rs : L3005-L6141 (agent entries), L6142 | footprints, storeys | none in log (viewer `interior.exe` runs, output not logged) | none |
| L2-37 | interiors | Wing stairs: each separate wing of an upper floor gets its own flight from a reached room below, which must fit inside both rooms (`inset_stair(rc).outline ... inside`) and must not overlap other landed flights. Flights chain through `tops`. A one-storey house keeps an integral garage only if ≥ DWELLING_MIN_M2 30 of floor remains. A missing Bedroom/Bathroom is recast from a spare room (`pick_spare`). | mapgen interior/buildings.rs, layout.rs, interior.rs : L6952-L7059, L7063-L7125, L7137-L7208 | room plates | none | none |
| L2-38 | infra/setup | Mapgen performance. `build_index()` after settle/parks/stores/signage changes. Index cache reused when only non-surface yard objects were appended (`surface_matches`, `surface::indexed`). Grid patch picks the cached surface with the smallest dirty set. `plots::entrances` runs in parallel (`sim::par::map`). Parks use a spatial Keepout grid (REACH_M 4) instead of linear scans. Corridors are batched by domain (06:06). | placing.rs, sim map/index.rs, surface.rs, grids.rs, plots.rs, parks.rs, stores.rs, signage.rs, furnishing.rs : L6436-L6484, L6574-L6945 | none | Hash checks ran (`stores in … hash` old vs new exe); output not logged. LOST_WORK: Rotterdam 287.6 s to 28.3 s. | none |
| L2-39 | sidewalks/curbs | Sidewalk fitting rewrite. `walks_drawn` is decided per tier (residential vs larger streets). `bld_clear` casts a ray every 1.5 m against building walls (CLEAR_REACH_M 7) and ignores the tightest eighth (PINCH_SHARE 8). A side tagged "no sidewalk" gets one anyway if homes front it at row-house spacing (ROW_HOMES). When a wanted walk has no room, the carriageway narrows down to `least_width`: lanes × 2.25 (residential) or 2.75, at least 3.0, plus cycle lanes and parking. It never goes below PASS_M 2.9 + 2.2 per kerb with observed parked cars. Walks under 0.7 m are dropped. Street-tree trunks narrow the carriageway (needs VERGE_TREES trunks). `clamp_sidewalks_to_buildings` densifies to PINCH_M 6. | crates/mapgen/src/streets.rs, lib.rs : L7279-L7425, L7479-L7565, L7608-L7616, L7667-L7739, L7826-L7871, L7973-L8018 | OSM sidewalk tags, buildings, fences, detected Car features | none in log (audits ran into aud_sq*/; diffs not logged) | Narrows measured road widths to fit sidewalks (repair pass). Car features come from aerial detection, which ties road width to photo detections. |
| L2-40 | vegetation/trees | Tree pits: verge spots need `kerb_edge(q) >= PIT_SETBACK_M` (0.3). A reorientation of the pit toward the kerb (08:21) was reverted at 08:24. | placing.rs : L7721-L7724, L8058-L8134 | kerb distance | none | none |
| L2-41 | fences/walls/hedges | A lot outline that laps an alley is fenced along the alley edge. Made hedges in Park/Field (no longer Wood) are dropped. | enclosure.rs : L7451-L7457, L7768-L7794 | alleys, areas | none | none |
| L2-42 | vegetation/trees | Wild-park logs, rocks, brambles and understory are not placed inside residential lots (`garden()`). | parks.rs : L7937-L7963 | lots | none | none |
| L2-43 | eval/verification | Audit changes. The coherence fence-gap check now also counts alleys as explaining a gap. The ground audit's "ragged paved" check now only counts `a.modelled` areas. | audit/coherence.rs, audit/ground.rs : L7795-L7797, L7964-L7966 | none | none | Audit rows redefined in the same commits as the generator changes they score (5.1 pattern) |
| L2-44 | ground-cover/terrain | Lawn/canopy colour from aerial photos (LAWN_SEEN [83,97,58] from lawncol.py on eval aerials). Reverted twice (19:43 and 22:42). NDVI gates were tried and reverted at 02:06/02:11. | priors/client : L666-L999, L1578-L1653, L2152-L2167, L2814-L2988 | eval aerials | n/a (reverted) | Eval-photo tuning (5.4 dead end) |

## 2. Changes in the edit log: final state, LOST_WORK item, reverts

Final state means the last edit wins. R means reverted inside the log. "3.x" refers to LOST_WORK_SINCE_DEC5.md section 3; "5.x" refers to section 5.

### 92cd75e3 (12-11T17:19 to 12-12T02:12)
| time | file(s) | final state | LOST_WORK item | reverted? |
|---|---|---|---|---|
| 17:19 | client buildings.rs | Stoop riser always painted `k.paint(frame_dark, frame_s, frame_v)`; the `traditional` Stone override was removed. | none | no |
| 17:21 | mapgen import.rs | `shell()` removed; outlines go through unsimplified `clamp_poly`. | none | no |
| 17:25/18:00 | mapgen stores.rs | street_face also triggers on an unmodelled Footway area (plaza), probing at offsets 0, 3.2 and 7.2 m. | none | no |
| 17:25 to 01:10 | describer priors.rs `tint_ground`; client ground.rs, vernacular.rs | Aerial area colour (L2-01). | 3.1 road_tone from aerial; 3.4 water per-polygon tint | no |
| 17:30/18:13 | boundaries.rs | Rail-fence offset (L2-02). | 3.2 rail-fence offset | no |
| 17:45 | describer export.rs | CH/NL country remap (L2-03). | none (geo hack) | Not reverted in the log. The 00:05 border test contradicts it, so it may have been changed in an edit that is not logged. |
| 17:46 to 23:24 | area, client world_mesh/fixtures/found, street_furniture | Bikes by cycling share (L2-04). | none listed | no |
| 17:58 | enclosure.rs | Fence material probability 0.85. | 3.2 | no |
| 18:03 | street_furniture.rs | `main_street` (no wires, ≥3 commercial buildings within outer_half+6) makes a pole predicate return false. | 3.1 kerb furniture (partly) | no |
| 18:06 to 01:17 | leaf.wesl, grass.wesl | Eval-tuned tints with `cam_hi` (L2-06). | 3.4 leaf/grass colours matched to eval photos; 5.1 | Values moved back and forth; the last state was saturation 0.62. |
| 18:51/18:52 | client buildings.rs, surface.wesl | Window/balcony/bay counts and shine (L2-07). | 3.3 shop-front rules (adjacent) | no |
| 18:54 | sim surface.rs | Attic-aware roof rise (L2-08). | 3.3 | no |
| 19:03 to 19:43, 21:32 to 22:42 | priors/client | Lawn/canopy colour from aerials. | 5.4 dead end | R (both times) |
| 19:33 to 20:47 | furnish.rs, interior.rs, sim/client furniture | Kitchen fit-out, inner-wall clearance fix, no crawlspace for skids (L2-09). A sink/stove swap at 19:50 was reverted at 19:52. | 3.5 | Partly (swap reverted) |
| 20:18 / 00:39 | client indoor.rs | Kitchen floor always wood (L2-10). Kitchen tiles changed at 01:31 and reverted at 02:04; room light counts reverted at 00:53. | 3.5 / 5.1 | Floor kept; tiles and lights reverted |
| 20:26 | area, fixtures, props, street_furniture | Mast arms for US/CA/MX, slimmer poles, car-park lamps (L2-11). | 3.1 kerb furniture | no |
| 20:32 to 05:35 | import.rs | Storey height clamps (L2-12). An eave clamp by storeys (22:15) was reverted. | 3.3 storey-height consistency clamps; observed storeys not overwritten | Partly |
| 20:34 | fixtures | Underground hydrant drawn as a flat plate. | none | no |
| 20:52/21:57 | client buildings.rs | Foundation foot (L2-14). | none | no |
| 20:56 | client furniture.rs | Wooden fruit bowl with 6 fruits. | none | no |
| 21:18 to 21:51 | grading.rs | Front grading (L2-14). | none | no |
| 21:34 | parking.rs | No kerb parking on unfronted through/one-way roads. | 3.1 kerb parking | no |
| 21:39 | backdrop.rs | 420 m backdrop roads (L2-15). | 3.1 backdrop roads 420 m | no |
| 22:06 to 22:13 | overture.rs | Tunnel/disused filter (L2-16). | 3.1 Overture tunnel/disused filter | no |
| 22:17 to 22:38 | camera.rs, lighting.rs | Blank-render fix (L2-17). | 3.8 auto-exposure fix | Exposure-range test reverted; fix kept |
| 22:57 | palettes.json | Warmer stone palette (L2-18). | 5.1 stone palette | no |
| 23:06 to 23:21 | describer priors.rs | Stucco/plaster wall prior (L2-19). | 3.3 (materials) | no |
| 23:11/23:55 | client world_mesh.rs | Tram catenary (L2-20). | none | no |
| 23:30 | road_tone | Road colour desaturated 60% toward grey. | 3.1 road_tone | no |
| 23:35 | area, fixtures | Span lamps for DE/AT/CH (L2-21). | none | no |
| 23:43 | client ground.rs | Bridge-end ramps (L2-22). | 3.1 bridge-end ramps | no |
| 00:00 | enclosure.rs | wall_fence uses `h.height` instead of 1.9. | 3.2 | no |
| 00:05 | area country_at | Border refinements and test (L2-03). | none | no |
| 00:20 | client ground.rs | Gravel colour `candy(100,94,86)`. | none | no |
| 00:31 | sim map.rs, client ground.rs, audit.rs | Shared `lane_lines` (L2-23). | 3.1 shared Way::lane_lines | no |
| 00:46 | mapgen lib.rs | Crossing pruning (L2-24). | 3.1 crossings on soft landings pruned | no |
| 01:03 | client tex/mod.rs, paint.rs | Roof reflectance 0.24 (L2-25). | 5.1 roof reflectance | no |
| 01:10 to 02:11 | real.rs, cover.rs, lib.rs | NDVI/tree_green_ok gates. | 3.4 NDVI gates | R (backups restored) |
| 01:12 | paint.rs | Facade scale refactor, no behaviour change. | none | no |

### b5dae093 (12-12T03:05 to 08:24)
| time | file(s) | final state | LOST_WORK item | reverted? |
|---|---|---|---|---|
| 03:08 to 03:28 | lots.rs, lib.rs | Garage drives A*, unreachable garages become sheds (L2-26). DBG_GAR debug prints added; their removal is not seen in the log. | 3.2 garage drives A* DriveGrid | no |
| 03:23 to 03:34 | priors (mapgen) then area `front_bounds_for` | Front boundary shares by country and era (L2-27). | 3.2 front_bounds_for; 5.4 (region logic in mapgen) | The mapgen region switch was replaced by the area function |
| 03:25/03:45 | paving.rs | Driveway evidence (L2-28). | 3.1 driveways really street pavement | no |
| 03:26 to 03:59 | cover.rs, overture.rs, climate.rs | Rings, holes, Köppen arid, crown gap (L2-29). | 3.4 cover.rs fixes; Overture land_cover | no |
| 03:28 | area | lamp_spacing_for 55/32 m. | 3.1 kerb furniture | no |
| 03:32 | gpu_worker | LEAN_TO_M skillion filter (partly unlogged). | none | R |
| 03:32/03:39 | lidar roofs.rs, mod.rs | FITTED_SHARE 0.7, skillion RMS test (L2-30). | 3.3 LiDAR roof fits discarded <70% | no |
| 03:37 to 04:36 | street_furniture, fixtures, area | Speed signs, mailboxes 1960, alleyed poles, give-way, telephone poles (L2-31). | 3.1 kerb furniture by era, give_way_junctions_for, GB/IE telephone poles | no |
| 03:56 | drivable.rs | Turning circles (L2-32). | 3.1 turning circles drivable | no |
| 04:03 to 04:27 | features.rs, yard.rs, describer lib.rs | Genus pick, shrub/tree LiDAR gates, NIR (L2-34). | 3.4 | no |
| 04:07 to 04:09 | describer priors.rs | Home eave formula (L2-33). | 3.3 home eave 0.4+2.7×storeys | no |
| 04:12/05:35 | import.rs | Outbuildings capped at 1 storey. | 3.3 | no |
| 04:20 | layers.rs | Concrete/Metal frame no longer mapped to wall. | 3.3 masonry frames rule out timber walls (adjacent) | no |
| 04:44 | parking.rs | Kerb occupancy (L2-35). | 3.1 kerb parking occupancy | no |
| 04:55 | interior*, fronts.rs | Interiors subagent work (L2-36). | 3.5 interiors reachability/stair chaining/one-room garages | no |
| 04:57 | streets.rs | Usual-surface rule (L2-32). | 3.1 usual-surface rule | no |
| 05:08 | describer priors.rs | A driveway colour is rejected if green dominates. | 3.2 | no |
| 05:09 | interior | door_at refactor (fallback front at `f.to_world(w*0.5,-1)`). | 3.5 | no |
| 05:49 to 07:10 | placing, parks, stores, signage, sim index/surface, grids, plots, furnishing | Performance (L2-38). All profiling instrumentation was restored from backups via restore.py. | 3.8 mapgen perf Rotterdam 287.6 to 28.3 s | Instrumentation reverted; fixes kept |
| 07:20 to 07:29 | interior/buildings.rs, layout.rs, interior.rs | Wing stairs, 30 m² rule for integral garages, bedroom/bathroom recast (L2-37). | 3.5 | no |
| 07:31 to 08:19 | streets.rs, lib.rs | Sidewalk fitting rewrite (L2-39). NOWALK/SHARE debug was always added via backups and restored. | 3.1 kerb_span sidewalk fitting (Malpas audit 55.1% to 4%) | Debug only reverted |
| 07:46 / 07:59 | enclosure.rs | Hedges, alley fences (L2-41). | 3.2 enclosure | no |
| 07:52 to 08:24 | placing.rs, lib.rs | Tree-pit setback (L2-40). The BARE/PITTRY debug was restored. The 08:21 pit reorientation was reverted at 08:24. | 3.4 tree pits squared to kerb | Reorientation R; setback kept |
| 07:59 / 08:16 | audit/coherence.rs, audit/ground.rs | Audit checks redefined (L2-43). | 5.1 pattern (audit rows redefined) | no |
| 08:16 | parks.rs | `garden()` exclusion (L2-42). | 3.4 canopy wood only off residential lots (adjacent) | no |
| 03:41 to 08:19 | crates/mapgen/README.md, area_describer README | Documentation for most of the above. Some of it describes code whose edits are not in this log. | n/a | no |

Not code: the scratch eval tooling (rend2.py, mkrun2.py, vegstat.py, crowncol.py, crown250.py, lawncol.py, roomcls.py, describe250.py), the viewer binaries in `$S/view` (interior, stairs, paved), and the audit scripts (one_audit*.sh). At 00:13, eight site directories were deleted in eval run v16_o_250.

## 3. Coverage

| path | total_lines | ranges_read |
|---|---|---|
| C:\Users\trist\AppData\Local\Temp\claude\s\292049254075\scratchpad\synth\LATE-2.edits.txt | 8137 | 1-8137 (all, including the long lines 2633 and 3006) |
| D:\urban_life\LOST_WORK_SINCE_DEC5.md | not counted | 209-520, 632-741 (section 3 and section 5) |
| C:\Users\trist\AppData\Local\Temp\claude\s\292049254075\scratchpad\synth\READER_BRIEF.md | not counted | all |
| v13 head tree (C:\Users\trist\AppData\Local\Temp\claude\s\037561767653\scratchpad\head) | n/a | not read; the edits were clear enough from the log context |

Tab-separated version:

```
C:\Users\trist\AppData\Local\Temp\claude\s\292049254075\scratchpad\synth\LATE-2.edits.txt	8137	1-8137
D:\urban_life\LOST_WORK_SINCE_DEC5.md	?	209-520,632-741
```

The log line ranges in the "where" columns come from the entry timestamps. For the 92cd75e3 entries they are approximate to within one entry.

Open questions:
- Was the CH remap kept, given that the border test contradicts it?
- Was the `set_max_delta` line inserted twice?
- Were the DBG_GAR debug prints ever removed?
- Where is FITTED_SHARE used?
- The README text documents some behaviour whose edits are not in this log.
