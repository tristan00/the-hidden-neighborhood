# mapgen: from a described place to a game map and a week

mapgen is step 2 of map making. Step 1 (`area_describer`) writes an `area::Area` (`urban_life.area/1`, see
`crates/area/README.md`). mapgen turns it into the game map `sim::map::MapData` and, for a level, plans the people's
week (`gamify/`). It never looks at the world itself. It keeps every value the area gives, uses the place's usual
value where the area says a value is unknown, and adds only what play needs and no survey gives.

**Determinism.** The same area and seed always give the same map and the same `MapData::content_hash()`. Each random
stage has its own PCG stream (seed xor a module salt; one per building for interiors); priors use a position hash;
passages use no randomness. Iteration is in index order, with no hash maps. Another seed gives other fences, openings, cars and interiors on the same real parts.

## Running it

```
mapgen AREA.json [--seed N] [--png OUT.png]
mapgen week AREA.json [--seed N] [--when "YYYY-MM-DD HH:MM"] [--residents N] [--garden]
mapgen audit AREA.json... [--seeds N]
mapgen probe AREA.json X,Y [X,Y ...] [--r R] [--seed N]
mapgen props AREA.json [KIND]
```

- The first form prints the counts of what the map holds, the time taken and the hash. `--png` writes a top-down
  preview (2 px per metre, north up; `png.rs`). The default seed is `DEFAULT_SEED` (`0x5EED_0001`).
- `probe` says what each layer put at each point (map metres; the client's F4 mark gives them): the description's
  property there (lot size and sides, buildings, yard features, barriers) and the ground; the map's areas, lots,
  buildings, fences (with where they came from), yard objects and props within `R` m (default 12); and the town
  plan's property and household for the home there (its share, doors, things). For looking into a reported problem.
- `props` lists every prop on the map (`Hydrant 12.30 44.10`), or those of one kind.
- `week` also runs phase 2 and prints its report: the calendar and daylight, the homes and the census row their
  households are drawn from, what was added, the cars and where they are kept, the first 12 households person by
  person (role, car, what they do at the start), and the totals. Defaults: `--when "2026-05-16 14:00"` (local clock
  time), every home peopled, the `Life` stage. `--residents N` (for tests) gives households only to the N
  best-described homes (a block of flats is one home with all its flats); `--garden` asks for the `GardenSit` stage.

## Checking it (`mapgen audit`, `audit.rs`)

`audit` measures mapgen against its own job on stored descriptions (default 3 seeds). Hard checks exit 1:

| promise | check |
|---|---|
| valid, deterministic | every seed passes `MapData::validate`; the same seed twice gives the same hash; different seeds differ; lots identical across seeds |
| keeps what the area says | every area building on the map (footprint within 0.5 m and 5 %; a piece carved for a passage counts), its measured eave (0.25 m), storeys and roof shape; every lot; 90 %+ of each listed barrier's length within 0.3 m of a fence, leaving out stretches through or within 0.7 m of a wall or across a driveway (the fill cuts those); yard features by kind; 99 %+ of trees within 0.5 m |
| playable | every yard's open ground joins the spawn's; no garden (a yard with open ground: a lot its building covers whole is none) fenced all round with no opening |
| coherent (`audit/coherence.rs`: phase 2 with its defaults on the first seed) | every lived-in home (house or terrace of 30 m2 or more, block of flats) has a household; people per household within 10 % of the country's census row; no car route over lawn, path or building, nor across a fence line (0 m); no car parked off a driveway, garage, paving or street; 90 %+ of garages (12 m2 or more) open onto a drive that joins a road or alley; 98 %+ of homes have a walkable path from the front door to the street; no missing fence panel (a gap with no leaf, outside hedges); at most 5 % of fenced house lots with an unexplained gap (open, with no gate, no drive crossing, no wall, road or path, no woodland edge and no survey that measured it open); every garden act (watering, weeding, mowing, sitting out) on the actor's own lot; back yards hold at least 80 % of the regional yard model's count for their size, and at most 5 % of those with room are empty; every lived-in house has something an animal can meddle with; street-name signs at named streets say their real names (90 %+), every name on one a street within 25 m; mapped stop and give-way signs and signals on a public road placed near their spot (80 %+), marked crossings on a road painted (90 %+), and 90 %+ of signs with a facing facing along a road |

Reported, not failed:
- sheds lost whole to a passage;
- real buildings and measured fences across seeds (generated sheds change which courtyards passages open, so which real buildings are carved);
- generated fence on lines a dense cloud shows open (`front_boundaries_with` walls a whole front where half of it was seen);
- the share of unlisted lot lines fenced, against the regional odds behind houses (over all lines, so lower by design);
- yards with fewer than `MIN_ENTRANCES` ways in;
- gardens boxed in by buildings (courtyards, entered through the house: nothing to hang a gate on);
- households with children, with someone 65+, with a dog, with a cat, against the census row (within 6 points);
- cars kept more than 30 m from their own front door (the kerb near flats fills up);
- fence stubs (pieces under 1.5 m with a free end) and gates;
- houses with three or more things;
- how far a garden act's spot lies from the nearest thing or bed of its lot.

Results on the five stored novel places (Zeist, Winterthur, Lexington, Paderborn, Balma; 3 seeds), 2026-11-25:
- Valid, deterministic and seed-stable lots everywhere. Measured eaves, storeys, roof shapes, lots, yard features and
  trees are kept everywhere; 96-99.5 % of listed barriers' length.
- **Coherence**, before (phase 2 peopled 5 homes, one person each) and now:
  - households in lived-in homes: 0.3-1.7 % before, 100 % now (295-2824 households; 1.98-2.54 people each, within
    3 % of the census row; the shares with children, someone 65+, a dog and a cat within 6 points of it);
  - car routes over lawn, paths and buildings: 64-463 m for 5 cars before; 0 m and no fence line crossed now (379-1527
    cars);
  - garages (12 m2+) opening onto a drive that joins a street: 15-57 % before, 94-99 % now;
  - homes with a walkable way from the front door to the street: 88-97 % before, 98.9-100 % now;
  - missing fence panels: 33-188 before, none now (gates hang leaves); fenced house lots with an unexplained gap:
    0-3.5 % before, 0-3.2 % now;
  - things per back yard: 0.8-2.4 against a prior of 5.8-7.0 before (16-41 % of yards with room empty), 5.3-8.5 now
    (0.2-3.3 % empty); every lived-in house has things animals can meddle with (7.7-10.3 each; 5 houses in all had
    any before).
- **Open:**
  - fixed since: a passage no longer removes homes (it removed a row of three 34 m2 terraces in Zeist whole), and no
    garden is fenced shut (5 were: 4 in Zeist, 1 in Balma). What is left without a way in is 0-4 courtyards a place
    boxed in by buildings (or a wall with a building right behind it), entered through the house;
  - 1-7 garages a place have no drive: hemmed in by buildings, their street off the map, or carved by a passage after
    their drive was laid;
  - up to 1.1 % of homes (Zeist) open onto courtyards that buildings, or two fences in a row, close off: their people
    walk through;
  - 9 fenced lots in Paderborn keep an open stretch the audit cannot put down to a gate, drive, wall, road or survey;
  - near blocks of flats the kerb fills up: up to 38 % of cars (Zeist) are kept more than 30 m from their door, and a
    household whose car finds no place within reach goes without one.

**Library.**
- `gamify_area(&Area, seed) -> Result<MapData, Error>`: the whole map (`Error::Area`: unreadable area;
  `Error::Invalid`: the result fails `MapData::validate`). `test_map(seed)`: the hand-made map with interiors.
- `surveyed_lots(&Area)`: how many lots are register parcels; they come first in `MapData::lots`.
- `gamify::gamify(&mut MapData, surveyed_lots, &Options) -> Result<Gamified, String>`: phase 2 (the `TownPlan` with
  every home's household, the gardener, chair, pots and report). It changes the map too: things replace the bins and
  compost they came from, the households' cars leave the photo's car spots, play sets join the yard objects, and a
  door shut in by fences gets a gate.
- `stores::apply_hours(&mut MapData, day, minute)`: opens the front doors of stores open then and shuts the others.
  Call it before building the traversal world.

**Callers.** `crates/place` is the glue: `place::at(lat, lon, size, seed)` reads the stored description
(`area_describer::store()`), an error if the square was never described, then calls `gamify_area`; `in_box`, `load`
(`test-map`, presets) and `map_for_log` build on it. Only the menu describes a new square, as its own step
(`place::describe_if_new`). The client and replay use `place`; the describer and mapgen never call each other.

## Stage order of `gamify_area`

Each step works on what the previous ones left. Fence cuts come before openings, which refer to fences by index.

| # | Step | Module |
|---|---|---|
| 1 | Regional flags (`walled_at`, `hedged_at`, `desert_at`, `privacy_fenced_at`); import, `Evidence`, crowns | `fill.rs`, `import.rs`, `priors.rs` |
| 2 | Porches (North America, Australia, New Zealand) where none is recorded | `porches.rs` |
| 3 | Alley aprons, street drives, then drives carried on to the street | `lots.rs` |
| 4 | The fill: lot fences, yards and their contents, outbuildings, bins, street and park props | `fill.rs` |
| 5 | A drive for every garage (the fill's back garages too) | `lots.rs` |
| 6 | Fence cleanup: fences inside hedges, across driveways, through buildings, across carriageways | `fill.rs` |
| 7 | Front boundaries with garden gates; measured lot sides the fill left | `lots.rs`, `fill.rs` |
| 8 | Passages through sealed blocks, then a way in to every sealed house; fence holes they left closed; fence ends put onto the fence or wall they stop short of; then the regional look of every barrier the data leaves undescribed (`dress_fences`) | `passages.rs`, `fill.rs`, `priors.rs` |
| 9 | Dumpsters behind stores; after street furniture, benches by takeaway shops | `stores.rs` |
| 10 | Fence openings, garden entrances, drainpipes, tree records, roof links | `features.rs` |
| 11 | Palms; parked cars, bay windows, foundation planting, street furniture, mapped signage | `lots.rs`, `parking.rs`, `bays.rs`, `planting.rs`, `street_furniture.rs`, `signage.rs` |
| 12 | Recorded fixtures replace generated ones of their kind; interiors of every building | `lib.rs`, `interior.rs` |
| 13 | Spawn (walkable spot nearest the centre in the largest open patch), then `validate` | `lib.rs` |

### Import and priors (`import.rs`, `priors.rs`)

- Streets become roads, alleys, paths and railways with their widths, verge, sidewalk, lighting, paving and deck.
  Ground becomes map areas (`garden` is `AreaKind::Yard`). Businesses become `Store`s, with the category's default
  hours where none are recorded. Pools and hot tubs also add a `Water` area (blocks walking, holds water).
- A barrier listed twice on a shared line is imported once. Observed yard features retain their kind, footprint and
  supplied height, including front decks and features outside registered properties.
- Surveyed lots come first; map lot `i` is property `i` in that order. A lot takes its storeys and year from its
  main building.
- A value the area gives always wins. For a missing one, `priors.rs` gives the regional habit:
  - **Height:** storeys x 3 + 1 m, else a value per kind (house 7 m, terrace 9 m, flats 15 m, shed 2.5 m).
  - **Walls:** an unknown wall comes from the place's brick/wood/render/stone mix (`priors::wall`), by country
    (`MapData::country`, else guessed from the coordinates) and region within it, the building's kind and its era
    (its year, else its lot's): for example the US South mostly brick, New England siding, the Bay Area siding,
    the rest of California render, pre-1919 American houses more often frame and interwar ones brick or stucco,
    American rows and flats brick in the East; Britain brick, with stone and render in Scotland, Wales, the South
    West and the countryside (`priors::rural`: under 15 homes, or buildings on under 12 % of the land outside
    parks, woods, fields and water); the Netherlands and Belgium brick; northern Germany brick, the Rhineland
    mostly render, the south render; France render (Haussmann flats stone, the north brick); Switzerland and Austria
    render, villages also timber; Scandinavia timber. Buildings sharing walls (`attached_groups`: rows, semis, a
    garage on its house) take one wall, roof covering and year; houses that share walls count as a terrace. A wall
    the area records in the group, else the agreeing walls (75 %+) of three or more recorded buildings of the kind
    within 100 m, win over the mix. A group draws from its street side's hash 75 % of the time (`street_key`), so a
    street run mostly matches. A brick or stone group gets one colour from the place's brick (London and East Anglian
    stock yellow, else red; New York brownstone before 1919) unless the area gives one; the Netherlands, Belgium and
    Denmark keep the client's own brick and rendered upper storeys. Flats, restaurants, schools, garages and other
    buildings are rendered where render is half the mix or more, else take their kind's default wall.
  - **Roofs:** an unseen pitched roof is clay tile for most render houses in the US tile states (California, the
    desert Southwest, south Texas, Florida), and for 70 % of roofs in Europe and Australia; drawn per group and
    street side like walls. An unknown roof shape
    stays `Auto` and is marked `Source::Generated`.
  - **Barriers:** a wall of unknown material is stone where lots are walled, else brick. A fence of unknown
    material is chosen by region, height and whether it faces a road (`fence_material`); where lots are walled,
    every fence is stone. Unknown heights: hedge 1.4 m, chain link and metal 1.2 m, others 1.5 m.
- A hedge is a fence record (at least 1 m, `top_width_cm = 0`: no top to walk on) that stops a body, plus a `Hedge`
  prop every 1.8 m that the client draws.
- `Evidence` keeps each lot's measured sides for the fill: `runs` (stretches with a barrier), `seen` (what stands
  along most of a line, if anything covers half of it), `canopy` (share under trees), and whether the survey was a
  cloud (`elevation`) or a dense cloud (`dense`: a side with nothing measured has nothing).

### The fill (`fill.rs`)

The fill works on a 1 m occupancy grid. Buildings, water, roads, paths and railways block it. Real yard objects,
trees and fences are soft: a yard may cover them, but nothing generated is put on them. Existing yards are kept.
Measured fence fragments preserve their extents, gaps, height transitions and hedge transitions. Generated
fragments on a lot line may bridge gaps up to 4 m when they cover a quarter of the side or form at least three pieces;
buildings, water, roads, paths and driveways prevent such joins. Observed fragments do not imply a continuous enclosure.
A generated fence goes only where no fence or hedge stands within 0.35 m (neighbours fencing a shared side, a
measured hedge on the line): the covered stretches are left out, uncovered pieces of 0.8 m or more are laid; measured
lot-side barriers likewise go in once for a side two lots share.
`Style` gives the regional rates: yard depth, fence height, hedge, shed, deck, garage, compost and woodpile odds,
bins per house, front or back bins, dumpsters or bin rows, lamp spacing, lot-fence odds, chain-link share.

**A house on a real lot.** The lot is the yard (where two homes share a lot, each takes its own part of it, split
along the bisector of their middles, and is treated as below). Its back and side lines behind the house's front are
fenced in runs, never along a road, never where a fence already stands, never twice on a shared line. Whether the back
garden is enclosed, and whether by a hedge, is decided **once for the lot**, so its back and sides are one run of one
material:
- A **dense cloud** decides alone: a line is bounded where something was measured on it, as a
  hedge where it is vegetation, at its measured height (0.8-2.4 m), and a line with nothing measured is open. A
  bounded fragment keeps its measured extent. Unmeasured gaps and height or material transitions remain distinct.
- Otherwise a measured barrier along most of a line is fenced at its height; a hedge reads as a hedge, a tall one
  (1.45 m or more) as boards (or stone where walled). A measured fence on any of the lot's lines makes it enclosed
  (95 %).
- A lot a cloud covered but showed nothing on is enclosed with only the `lidar_silent` share of the regional
  `lot_fence_back` odds (0.15 in eastern North America, 0.95 in the West; at most 0.3 with a dense cloud); with no
  survey, the regional odds apply. An enclosed lot fences every line in the lot's material (or hedge); an open one
  none.
- A line under trees (canopy over 0.65) is often left open as a woodland edge (the one gap such a run may have).
  Canopy over the lot's lines raises the hedge odds.
- A measured wall a few metres inside the lot, parallel to the line, is the real boundary: no second fence.

The lot's material is chosen once per garden: boards or chain link; where walled, a 1.9 m rendered wall (92 % in the
desert) or wire mesh. **Region flags:** `walled_at` (France but Flanders and the Rhine border, Iberia, Italy, not
Switzerland; the desert), `hedged_at` (Denmark, southern Scandinavia: 70 % hedges where nothing was measured),
`desert_at` (block walls), `privacy_fenced_at` (Texas, Oklahoma: boards on 95-97 % of lines, even unseen ones).

**Contents** (`yard_model`: per region, the chance of each kind in a back yard with room for it). Each lot is looked
at on its own: a kind the photo or cloud shows on that lot is not added again. Paving or a deck (North America and
Australia: 45 % decks, Britain 30 %, elsewhere 15 %) against the back wall; a shed in a back corner by a lot line (30 m2 of open back yard or
more, no shed or garage on the lot); one or two planted beds along a lot line; a raised bed (20 m2+); a greenhouse;
compost (by a lot line, else anywhere behind the house); a woodpile; a garden drain; bins in the local style (behind the house where bins go at the back, in front of
a narrow British front, else beside the house toward the back). Trees only where no survey saw the yard (a lot the
photo or cloud shows nothing on at all; crowns are what they see best). Phase 2 adds what belongs to the household
(see below). `yard_prior` is the count the model expects for a yard of a given size (what `audit` holds yards to).

**Other homes.** A lot with three or more homes is a common (a townhouse or condo development's shared parcel): its
edge is fenced like a back line, the whole lot is lawn (the shared green), and each home gets a patio of its own; in
phase 2 each home's share of the lot is kept within 5 m of its walls (`homes::PRIVATE_PATIO_M`), so a household's
chairs, barbecue and pets stay on its patio and entry, not across the shared green. A lot with two homes is split between them (above); another home-like building on a lot (a garage tagged as
a house) gets no yard. A house with no lot gets a back yard (front toward the nearest street,
shrunk to free ground; a footprint over 12 m wide is cut into ~7 m plots) with its fence or hedge and contents by
the regional odds. Shops, schools and flats get bins or dumpsters.

**Streets and parks.** Lamps at the regional spacing (not on service or unlit ways, nor paths in woods or fields),
kerb drains every 28 m where there is a sidewalk, street trees on roads 5 m or wider without a photo. A park of
200 m2 or more gets a bench per 1500 m2 or part of it, six at most (and trees and a pond without a photo). A wood no survey covered gets a tree every 8 m.

The fill never moves or removes buildings, roads, water or ground (only `passages.rs` cuts buildings and water).
Fences are **cut**, measured lines too, before the openings are added:
- `drop_fences_in_hedges`: a fence within 0.6 m inside a hedge over its whole length (the same boundary twice).
- `open_driveways`: fence across a driveway (or within 0.8 m of its end) for 2 m or more is removed and the fence
  split; a fence alongside a drive (a side line, or on its edge) stays.
- `cut_fences_in_buildings`: fence, wall or hedge passing through a building is removed there (and within 0.6 m
  along a wall).
- `cut_fences_on_carriageways`: a line drawn across a street or alley is cut to the kerb and 0.4 m past it; one
  along the kerb stays.

After the passages, `heal_fences` closes the holes nothing explains any more: two ends of one kind facing each other
along a line are joined where the stretch between is clear (no wall within 0.6 m, water, carriageway, path or drive)
and both fragments are generated with a gap under 1.5 m, or the gap lay along a building the passages took away. New pieces are appended, so openings keep
their fences. Then `join_fence_ends` puts generated fence ends that stop short of another fence or a wall (within 1 m, with
no road, path, drive or water between) onto it: each step above lays fence only where none stands within 0.3-0.35 m and cuts at
walls on a 0.2 m step (or 0.6 m off a wall it runs along), so without it no corner, T or wall joint closed.

### Lots: drives, fronts, palms (`lots.rs`)

- `alley_aprons` (North America): a house whose back faces an alley within 15 m gets a driveway from the alley to a
  rear corner (a parking pad), unless the photo already shows one there.
- `street_drives` (North America, Australia): a detached house with no drive gets one from the garage end of its
  front to the kerb, 3.2 m wide (5.6 m for a house over 14 m), unless something is in the way.
- `connect_drives`: a drive that stops short of the street (a photo drive ending at the lot line) is carried on to
  the carriageway or alley, straight out or straight to the nearest carriageway (within 20 m, nothing solid in the
  way), else round what is in the way (within 30 m).
- `garage_drives` (after the fill): every garage of 12 m2 or more that no drive meets in front of a wall gets the
  shortest drive (2.6 m wide) from one of its walls to a street or alley, round anything solid, within 150 m; a car
  squeezes straight out between neighbours first (a garage in a row). A garage the fill made that no drive reaches
  becomes a shed. `garage_door_of` puts the garage door on the wall whose ground in front is that drive (or the
  street it stands on); the interior hangs it there.
- `front_boundaries_with`: the front line is the lot edge the door's way out crosses. `priors::front` gives the
  odds: walled countries 95 % (a 1.6 m wall, or a hedge), American historic rows 50 % (railings), other American
  homes 13 % (a 1 m picket or chain link), British terraces 90 % (a 0.8 m brick wall, or a hedge), other British
  homes 73 % (brick wall, hedge or picket), the Low Countries 60 % (a hedge or a 0.5 m brick wall), Australia and
  New Zealand 55 %, German-speaking countries 75 % (railings, hedge or picket). A dense cloud decides instead, as on
  the back lines. A front stops 0.3 m short of driveways (pieces under 1.5 m are left out); none is built through a
  building, in the street (a parcel drawn to the road's middle), where a fence stands, or on a front under 2.5 m. The
  piece the door's path crosses has a 1.1 m gate there (`OpeningKind::Gate`, a hung leaf): 60 % shut (a 9 cm gap
  under it), else standing open; where the path is less than 0.7 m from the piece's end, that piece is left out.
- `make_palms`: Florida and coastal southern California (55 % of street trees, 30 % of yard trees), the desert,
  the Gulf coast and southern Iberia (40 % and 18 %).

### Passages (`passages.rs`)

`open_passages` labels ground on a 1 m grid and joins every pocket that matters (20 m² or more, or food within 2 m)
to the largest patch, unless it already joins at 0.25 m. A cut is the shortest run of blocked cells (at most 30 m),
2.6 m wide, with a footpath through it: an archway through buildings, a footbridge over water. The largest piece
keeps the building; other house pieces become terraces (homes of their own); pieces under 4 m² and house slivers
under 25 m² are dropped. A home under 60 m² is never cut (`small_home`): the corridor would leave only slivers and the home would
be gone, so the search for the shortest cut routes round it, through sheds, garages and bigger buildings. `open_houses` cuts the same corridor to every home with no open ground within 1 m.

- A building a passage carves away entirely is removed, and every store's `building` index is remapped after it
  (a store on the removed building moves to the nearest remaining piece of it). Before, every store after a removed
  building sat on the wrong building.

### Routes and features (`features.rs`)

- **Gates** (0.9 m): 25 % of fence runs of 2 m or more within 4 m of an alley or path. A gate is
  `OpeningKind::Gate`, a leaf on hinges: 45 % stand open (the whole height passes), the rest are shut with a 9 cm
  gap under the leaf. In a hedge it is a worn gap to a path, with no leaf (`Gap`). People open any gate.
- **Holes** (`Hole`): 12 % of runs of 4 m or more, 8-16 cm wide, 12-30 cm tall, at the ground or 5-40 cm up.
- **Small gaps by material**: under boards (3.5-8 cm, three runs in four), a missing board (12-22 cm, 3 %), lifted
  chain link (10-25 cm, 8 %), worn hedge (10-30 cm, 35 %), a drainage gap in brick or stone (6-12 cm, 5 %). Chain-link
  mesh (5 cm) and railings (11 cm) are see-through and passable along their length to a body that fits.
- **Hedgehog highways** (Britain, central Europe): a 13 x 13 cm hole in 10 % of fences between two gardens.
- **Entrances:** every yard gets 2 ways in or more (one per full 6 m of open boundary, one per opening). Gates (as
  above) are hung in its fence where open ground lies outside, and taken back when they lead nowhere. Where a gate
  can go is `gate_runs`: stretches of fence along the yard's edge (up to 1 m inside the lot line; a fence running on
  past the corners counts only along the edge; consecutive segments merge), a gate wide, with open ground 0.6 m
  either side. After placement, `access.rs` checks 0.5 m routes around buildings, solid yard objects and fences.
  Gates reconnect inaccessible garden components to public ways or connected sections of the same yard; access
  through a neighbouring yard is not sufficient. Small animal holes do not count as human entrances.
- **Drainpipes:** one per 9 m of wall facing a yard or alley (at least one per such building), 30 cm from a corner,
  up to the eave (3 m at least). Never on glass or metal walls, road-facing walls, a corner closed by another
  building, or where a fence meets the wall. Cast iron 60 % in Britain and central Europe, else 30 %; the rest PVC.
- **Tree records:** one per tree prop. Measured height and crown are kept; a photo crown gets a height to match;
  generated trees are 6-14 m with 2-4 m crowns. Trunk radius 5 cm + 1 cm per metre of height. Lowest branch 2.0 m,
  2.8 m for street trees, never above 40 % of the height (a 2.5 m sapling branches at 1 m).
- **Roof links:** `sim::map::derive_roof_links`, stored in `MapData::roof_links`.

### The rest of the outside

- `porches.rs` (North America; Australia and New Zealand verandas), whether or not a survey measured the place, for
  houses without a recorded porch: built before 1950 or of unknown age 60 % (50 %), newer 25 % (15 %); a terrace
  house 40 % of that (stoops are more usual). Centred on the door, 45-95 % of the wall wide, 1.5-2.4 m deep as free
  ground allows; `steps.rs` gives it steps like a raised deck.
- `priors::dress_fences`: a barrier with no form, colour or base gets its place's look. North American low or front
  boards are pickets, white 75 % of the time; a quarter of eastern privacy fences are white vinyl. In the countryside
  back boards are post and rail. A walled country's front wall of 1.2 m or more is, 65 % of the time, a
  rendered dwarf wall (0.5-0.9 m) under railings (white PVC, black or grey), else a rendered wall 75 % of the time.
  A brick wall takes its house's brick; a front railing stands on a low kerb.
- `stores.rs`: dumpsters beside the back wall of every store building, unless one stands within 4 m; a bench by
  the door of half the takeaway shops (fast food, cafe, bakery, ice cream).
- `parking.rs`: explicit parking sides and orientation override width priors; no-parking is honored, and traffic
  lanes and cycle lanes keep their space. Unknown roads infer two sides from 9.5 m or one from 7.2 m (5.2 m one-way);
  where most homes along a road (flats count per unit) have no drive or garage, from 8 m and 6 m. Each kerb slot is
  taken 20 % of the time plus 65 % times that share of homes without off-street parking.
  Oriented car footprints and kerb access avoid mapped crossings, driveways, buildings, paths, hydrants and transverse
  junctions. Observed cars are kept.
- `bays.rs` (Britain and Ireland, 80 % of homes): a canted bay beside the door, 0.75 m deep. Narrow fronts mostly
  get a one-storey bay (3.1 m top), wider ones a two-storey one (5.6 m).
- `planting.rs`: shrubs and flower boxes in 1.6 m slots along the walls of houses, terraces and flats of up to four
  storeys, by region and side (North America: front 95 %, street side 75 %, side 35 %, back 10 %, 95 % of slots;
  elsewhere 85 % of slots). Never on yard objects, verges, fence lines, gateways, pipe feet, tree trunks, the
  door's way in, or a passage it would close to under 2.1 m.
- `stores.rs`: each store building of 400 m2 or more takes as its entrance (`Building::entrance`, honoured by
  `door_of`) the wall of 10 m or more with the most paving or driveway in front of it (sampled 4-34 m out): a
  supermarket opens onto its car park, not onto the street behind it. Dumpsters stand round the side.
- `street_furniture.rs`: every street-name sign at a junction says the real names of the public streets that meet
  there (the description's street names, `MapData::sign_names`, one entry per name with the way its street leaves the
  junction; the audit checks each name is a street within 25 m);
  North America: hydrants every ~90 m, name and stop signs at junctions (each stop sign faces the traffic coming up
  to it: `MapData::prop_facing`), kerbside mailboxes in front of post-war houses. Utility poles every ~38 m, on one
  side of a named street, in older (pre-1975) areas of North America and Australia unless rows and flats are 40 % of
  the homes (wires underground or in the alleys), in French suburbs and villages (15+ houses, under 25 % rows and
  flats) and in the British countryside. Britain: name plates and pillar boxes. The Continent: name blades and post boxes. All solid props, off
  carriageways, buildings, fences and doors.
- `signage.rs`: the traffic control the description records where OpenStreetMap has it mapped (`area::FixtureKind`
  `stop_sign`, `give_way`, `traffic_signals`, `crossing`). A stop or give-way sign goes on the drivers' kerb (right;
  left in Britain, Australia and New Zealand) of the arm it stands on, facing the traffic coming up to the nearest
  junction; traffic signals get a pole on the near kerb of each arm of their junction (both directions at a signalled
  crossing away from one); a marked crossing on a road becomes a `MapData::crossings` stripe set (zebra outside North
  America, lines and a ladder in it). Generated stop signs within 25 m of a mapped sign or signal are dropped; where
  nothing is mapped they stay. Points more than 3 m off every public road are left out.
- Where `known.fixtures` lists street lights or hydrants, the city's records replace the generated ones.

## Interiors (`interior.rs`)

Every building gets a `sim::map::Interior` from its footprint, storeys, kind, region and year, in its own frame (along
the front wall, inward from it). Interiors only add `MapData::interiors`.

- **Levels:** `Basement`, `Crawlspace`, `Storey` (2.5 m clear, squeezed to fit under the eave, 2.1 m at least;
  3.6 m for shops and schools), `Attic` (a pitched roof with 0.9 m of room). Foundations by region: eastern North
  America basement 70 %, crawlspace 20 %; western North America 20 % and 60 %; Britain crawlspace 55 % (air bricks);
  central Europe cellar 60 %; Australia and New Zealand crawlspace 55 %. Sheds sit on skids 70 % of the time.
- **Garage doors** go on the wall onto the garage's drive (`lots::garage_door_of`), else the wall nearest a road.
- **Houses** (`house`): the plan follows the footprint's main wall direction, front at the door. A hall runs back
  from the front door (2 m wide with stairs, 1.65 m in a house under 5 m wide, 1.2 m without stairs); the stairs
  hug one hall wall from 1.7 m in and switch back over each other and over the basement flight. `stairs` looks
  for the longest run that stays inside the footprint and clear of a bedroom corridor's mouth, along either
  wall and further down the hall; where the hall itself has no such place (it lies along a slanted wall) the
  flight runs a metre inside the rooms beside it and the partitions it crosses are opened. Each side of the hall
  is sized by the part of it inside the footprint, and its rooms share the real floor area, not the bounding
  box's depth. It is a column of rooms (`living`, `sleeping`, `cottage` give the cells by depth):
  on the ground floor of a house with an upstairs, living room at the front, kitchen at the back, a dining room
  between or across the hall, a 1.5 m service strip (WC by the hall, utility beyond) and an office or family room
  where there is depth; in a one-storey house the wider side is living room and kitchen (utility behind it) and
  the other is bedrooms with a bathroom strip; upstairs, bedrooms, a bathroom at the end of the landing (houses
  9.5 m deep or more) or in a strip, and an en-suite with a closet off the first bedroom in houses of 170 m2 or
  more. A side 6.8 m wide or more gets a cross corridor with bedrooms front and back (`wing`); a side 9 m wide or
  more is never one column of strips: its day rooms keep the 4 to 7.5 m by the hall and the rest is a corridor
  with rooms off it (bedrooms in a one-storey house), or, where it is under 7 m deep, one row of rooms along a
  back corridor. A small house (a side 4.6 m wide, under 7 m deep) is two rows of two: kitchen and living room,
  bathroom and bedroom. A second side too small for a bedroom is a utility room. Bedrooms follow
  floor area (1 under 70 m2, 2 under 110, 3 under 190, 4 under 280, else 5); spare ones become an office, a
  second living room, a closet or a second bathroom. A cell that is mostly outside the footprint, too small
  for its use or under 1.2 m wide becomes storage or utility, and a missing kitchen, living room, bedroom or bathroom is recast
  from an optional room (`recast`). Room outlines are clipped to the footprint.
- **Doors** (`floor`): every room gets one door from the best room already reached: the hall first, then living,
  dining and kitchen, a bedroom only as a last resort, never through a bathroom; an en-suite only from a bedroom
  beside it. A bedroom that gives the only way into another becomes an office, and a second bathroom reached
  only from the kitchen becomes a utility room. No door opens onto the stairs or onto a wall with no floor behind
  it; a room with under a metre of free wall gets a 66 cm door. Kitchen and dining room join through a doorway, or with no wall at all (homes
  from 1985 on, a third of older ones). A closet that gets no door is left out. The back door goes into the
  utility room, kitchen or hall; a cat flap is cut beside it, not instead of it; windows keep clear of both doors.
- **Other buildings:** flats are a central stair with flats about 7 m deep either side; shops are a front and back
  room (units side by side for several stores); schools a corridor. Inner walls have open doorways or closed doors
  (a 1.5 cm gap under them).
- **Furniture** (`furnish`, after doors and windows are known) stands along each room's real walls, never in a
  doorway, on a stair or tall in front of a window: sofa facing the TV with a coffee table, bed with bedside
  tables, wardrobe and chest, a kitchen run of fridge, stove, worktop and sink with pantry and bin (a table where
  there is room), dining table and chairs, toilet and basin with a bath or shower by floor area, desk and chair,
  washer and sink; smaller pieces are tried where the usual ones do not fit, and a piece may stand up to 30 cm
  off a skewed wall. Solid except tables, chairs, desks and workbenches (walked under). Half the garages hold a car.
  **Windows:** a 1 m pane every ~3 m of wall 2.4 m or longer.
- `mapgen rooms AREA.json OUT.png [--from K] [--count N] [X,Y ...]` (`floorplan.rs`) draws labelled floor plans.
  `mapgen audit` (`audit/interiors.rs`) checks houses of 45 m2 or more: all four essential rooms (98 %), rooms
  reached from the front door (97 %), front doors into a hall or living room (90 %), no bathroom off a kitchen or
  bedroom through another (one house in ten), room proportions (90 %), fittings (90 %), nothing standing in a
  door. All seven real areas the audit is run on pass every check. A further line compares median room sizes,
  en-suite bathrooms and bedrooms entered only through a bedroom with ResPlan's 432 house plans (CC BY 4.0;
  single-floor South Asian villas with no halls, dining or utility rooms labelled, so only the rule that a
  bedroom is not a passage to another is enforced; the sizes and the 57 % of bathrooms en suite are reported,
  not matched).
- **Stashes:** pantry, fridge, fruit, kitchen bin, pet bowl (35 % of kitchens), feed sacks, shop and restaurant stock.
- **Passages** (`PassageKind`) are boxes with an aperture; a body that does not fit finds them solid. Ways in
  (`is_entry`): the gap under every outside door; an open front door (1.5 %); cat flaps (Britain 25 %, Australia 20 %,
  central Europe 12 %, North America 6 %); open windows and broken ones (1.2 % before 1950, else 0.4 %); vents with
  lost flaps (30 %); holes round pipes (38 %); torn crawlspace vents (7 %); broken air bricks (12 %); gaps under shed
  sides and garage doors; basement windows (1.2 % per wall); soffit gaps (8 %), gable vents (7 %), roof vents (4 %).
  Hidden ones (`is_hidden`): wall cavities in timber-frame walls (5 cm in brick cavity walls after 1930), holes from
  them into rooms, a pipe chase from the bottom level to the attic, ducts with registers (forced-air heating, 75 % of
  eastern North American houses), joist gaps over a crawlspace, a loft hatch (15 % of attics). A duct trunk, its
  branches and a joist gap keep 0.55 m inside the outer walls (`kept`: the longest run of the line that is), so
  none is a hole through a wall of an L-shaped or wedge-shaped house; the audit counts any that are.
- Passages with no room for themselves (an assessor's storeys under a low measured roof) are dropped.

## Phase 2: the people's week (`gamify.rs`, `gamify/`)

`gamify::gamify` decides everything the one simulation only plays back (`sim::humans`: the people and pets on the same bodies and rules as the animals). It returns a `TownPlan` (`sim::humans::plan`: `HouseholdPlan`, `Resident`, `PetPlan`, `Thing`, cars, garage doors, the walk and cover grid).

- **Homes** (`homes.rs`): every house and terrace of 30 m² or more and every block of flats, with its lot (a lot
  several homes share is split between them along the bisectors of their middles; else an 8 m box), its front door
  (the interior's outside door nearest the road whose step reaches a street on foot, else a point on its wall that
  does), the kerb that way out reaches, its back door (only one on open ground), its garage (an attached one, else
  the garage building of 12 m² or more on its part of the lot nearest the house) and door, the driveway in front of
  the garage door (else the one nearest the house), and its yard objects and props, front and back. Score: real
  parcel 2 (estimated lot 0.5), back door, garage and driveway 1 each, a photographed car, bins and three or more rooms
  0.5 each, 0.4 per front (up to 4) and back (up to 6) object, 0.3 per observed object (up to 8), and up to 1.5 for
  open back garden (per 20 m²). The score orders homes for `--residents` and for the gardener: of the best-scored
  homes (not flats) with a back garden with room for a chair and pots, the gardener's is the one with the fewest
  other homes within 25 m (`GARDEN_CROWD_M`); its chair gets its own eight seeded pots, front, beside and behind,
  wherever there is room for them. So the garden is a private one where there is one (in Irvine's Verano
  Place the first candidate was a townhouse in a courtyard shared by 26 buildings, with five neighbours out in it).
- **A way out for every door:** a front door that opens onto ground fences close off from every street gets a gate
  (shut, a leaf) in the fence nearest it whose far side leads to one.
- **Households** (`people.rs`, `census.rs`): one in every house and terrace, one per flat in a block (a flat per
  75 m² of 80 % of the floor, 2-60). Each is drawn from the row of `assets/data/households.ron` for the country the
  place is in (`census::country_at`: US, Canada, Britain, the Netherlands, Germany, Switzerland, France, Australia;
  the EU row elsewhere). Each row names its sources (ACS 2022, Census 2021, ONS 2023, CBS 2023, Mikrozensus 2022,
  BFS 2022, INSEE 2020, ABS 2021, EU-SILC 2022; AVMA, FEDIAF and national pet surveys) and gives the share of
  households of 1-5+ people, with children under 18, with someone 65+, with a dog, with a cat, without a car, and
  with a second car.
  - Size from the row's distribution (5+ is 5 or 6). A senior household (everyone 65+) with the odds that give the
    row's share with someone 65+: one- and two-person households, plus a grandparent in 8 % of bigger ones.
    Children in the share of the others that gives the row's share with children (more likely the bigger the
    household; a two-person household with a child is a single parent; one parent in 18 % of families). A play set
    or trampoline the photo shows on the lot makes children 90 % likely; beds it shows make the adults keener
    gardeners.
  - Ages: siblings 1-4 years apart, parents 24-38 years older than the eldest, couples within 3 years.
  - **Roles** follow age and household: under 18 a child; 18-24 a student 60 % of the time; 25-64 a commuter (68 %),
    home worker (17 %), shift worker (10 %) or carer (5 %); one of two adults stays home as carer 35 % of the time
    where there is a child under 6; 65 and over retired. A family's eldest adult is never a student.
  - **Tendencies** (`sim::humans::Tendencies`) per person: watchful rises with age; territorial with the gardener share
    and age; children are curious; the gardener share by role (retirees 0.55, home workers and carers 0.35,
    commuters 0.25, shift workers 0.2, children 0.12, students 0.1) times the region's taste (Britain 1.25, central
    Europe 1.1); tidiness at random; chronotype about the role's habit (students 50 minutes late, retirees 30 early),
    ± 45 minutes.
  - **Reflexes** (`gamify/reflexes.rs`, `sim::humans::Reflexes`) are how each person and pet reacts. Mapgen sets them
    from the tendencies; the sim reads nothing else.
    - Alertness is `0.6 + 0.8 * watchful`.
    - A curious person (0.3 or more) investigates a loud noise within 30 m for 3.5 s, and comes out of the house for
      one. Dogs investigate too.
    - A territorial person (0.35 or more) and every dog chase what they spot. A cat chases only an animal up to 1.1
      times its own length. Everyone else shoos for 2.5 s.
    - The highest each can reach: a person 1.4 m, a dog 0.8 m, a cat 2.5 m.
    - A chase is lost after 3 s unseen, and given up after 14 s or 28 m.
    - Calm-downs: 15 s after shooing, 30 s after a catch.
    - Vigilance runs ×1.5 for 90 s after a chase or a found mess. Rising from a seat takes 0.8 s; a look lasts 3 s.
  - **Resolve and defences**: a household whose mean territoriality is above 0.55 has resolve 1, else 2. Its defence
    ladder puts step `n` of each place's list up at `1 + n * resolve` incidents:
    - bin: bungee, brick;
    - garden: motion light, mesh, trap;
    - pet door;
    - den: pest control, cleared.

    Acts spent asleep are flagged `asleep`.
  - **Pets**: a dog with the row's share (a second in 20 % of dog homes), a cat likewise (a second in 35 %).
  - **Cars**: none with the row's share of car-free households (60 % of it for a house with a garage or drive, 160 %
    for a flat); else one, and a second where two adults drive with the row's second-car share. Students drive
    30 % of the time.
- **Duties** shared out in each household: the school run (children 4-10 outside North America, and under-4s with no
  carer at home: by the carer, else a home worker, else a retiree, else the first adult; North American children take
  the school bus at the kerb), the dog walks (morning and evening, by one adult or two), and the bins (the tidiest
  adult, out the evening before the place's collection day and in again when emptied).
- **Things** (`sim::humans::Thing`), on every lived-in lot, on ground its people reach from their doors (the bin and
  pots by the front door never within 0.9 m of the way from the door to the street):
  - where its people do their garden work: beside their own beds (else on open ground behind the house), always on
    their own part of the lot and reached from their doors; the front pots are watered from the lot;
  - the bins and compost on the lot become things and leave the static map; raised beds grow vegetables in spring
    and summer; a bin by the front corner where there is none; flower pots by the front door;
  - in a back yard with 6 m² of open ground, what the household keeps by the regional yard model
    (`fill::yard_model`): a garden table and two chairs, a barbecue, a washing line (20 m²+), one to five pots on the
    patio, pet bowls where there is a dog or cat, a kennel where there is a dog, and a play set or trampoline (a yard
    object) where children under 12 live and the photo shows neither (45 m²+);
  - the gardener's corner: the best-scored house among the leaders whose garden takes a chair (open garden over 3 m
    behind the house, clear for 2.3 m, about 6 m from the back door, reachable from behind) has a senior household;
    one of them (sees 28 m, hearing 0.85) is the gardener with the chair, a table and 8 pots (3 in front, 2 beside,
    3 behind, 6 seeds each).
- **Cars** (`roads.rs`, `drivable.rs`): each household's cars are kept, best first, in its garage (the first
  household of a home), on its driveway (two deep on a drive 9.5 m long or more), on the photo's car spots on its lot,
  at the kerb in front (the nearest free spot within 72 m on its side of the road), or in a bay of a car park (paved
  ground) within 120 m. A place is used only if both drives, out and back in, stay on ground a car may drive on
  (`drivable::Ground`: carriageways with their verge and sidewalk, alleys, driveways, paving, garages) and cross no
  fence line where no opening 2 m wide lets them through. A car with no such place is not kept (the household goes
  on foot). The drive out reverses from the garage bay through the door onto the drive, follows the drive's centre
  line (`roads::drive_line`) to the street or alley, then the network to an exit within 4 m of the map's edge; the
  drive home is the same in reverse, nose first. The network has the roads and the alleys; a way whose end lies
  within 4 m of another's side joins it there; a stretch a fence stands across (or a joining link over lawn) is
  closed to cars. Lanes: 1.6 m off the centre line on the region's side (left in Britain, Ireland, Australia, New
  Zealand), a quarter of the width on a narrower road, the middle of an alley or a lane under 4.4 m. Speeds:
  street 8.5, corner 3.5, driveway 2.2, garage 1.2 m/s.
- **Weeks** (`week.rs`, `sun.rs`): seven days of acts for every role, by weekday, season (by hemisphere) and
  daylight (NOAA sunrise and sunset in local clock time, time zone guessed from the place):
  - commuters leave about 7:24 (after the school run if it is theirs) and return about 17:36; home workers work in
    the office or dining room, lunch outside, the gym on Thursdays; carers do the school run, housework, the garden
    with the little one, the shopping on Tuesdays and Fridays and the afternoon school pick-up; shift workers work
    17:30-01:30; students go to classes from about 9:30 to 16:00 and out on Friday and Saturday nights; retirees potter in the
    garden in the morning, shop on Tuesdays and Fridays and sit in the garden chair on warm light afternoons;
    children go to school 7:39-15:18 on foot (or by the school bus at the kerb in North America; under-4s to nursery
    unless a carer is home), play in the garden after school and at weekends, and go to bed by age;
  - the chronotype moves each person's day earlier or later (work and school times by half as much); the gardener
    share decides how often they are out in the garden and for how long; tidy people bring the bins in when they come home
    the day they are emptied, others late that evening;
  - every walk is a path on the walk grid (else a wider search, else by way of the home's kerb, else through the
    house); a trip without a car walks out of the front door to the kerb and along the sidewalk off the map;
  - the plan is fast-forwarded: a person starts in the last lasting act (stay, sit, away) begun by the start time.
- **Pets** (`week::pet_week`): dogs are let out into the back garden first and last thing and walked on the street
  with their walker (the same path, at the same time); cats go out in the morning, roam their own yard and the
  neighbours' (within 45 m, over the fences) and are shut in at dusk. An animal shut indoors is `Away`.
- **Grids** (`grids.rs`, 0.5 m cells): walk (walls, water, fences but gates and full-height gaps, hedges, shrubs,
  beds, pools, sheds, cars, things) and cover height (solid barriers, shrubs, cars, bins, pots; not chain link or
  railings).
- **Stage:** `Life`, or `GardenSit` (the gardener is in the chair at the start, whatever the routine; the report
  notes winter or darkness; it fails when no home has room for the chair).

## Module map

| File | Role |
|---|---|
| `lib.rs`, `main.rs` | `gamify_area` stage order, `test_map`, `surveyed_lots`, `open_ground_spawn`; the CLI |
| `import.rs`, `priors.rs` | Area to MapData's real parts, `Evidence`, crowns; regional habits for unknown values |
| `fill.rs` | Yards, lot fences, outbuildings, bins, street and park props; region flags; fence cuts |
| `lots.rs` | Alley aprons, street drives, front boundaries and gates, palms |
| `passages.rs` | Ground patches; archways and footbridges into sealed blocks and houses |
| `features.rs` | Gates, holes, small gaps, hedgehog highways, entrances, drainpipes, tree records, roof links |
| `porches.rs`, `bays.rs`, `planting.rs` | Porches, bay windows, foundation planting |
| `parking.rs`, `street_furniture.rs`, `signage.rs`, `stores.rs` | Parked cars; street furniture; mapped stop and give-way signs, signals and crossings; dumpsters and store hours |
| `interior.rs` | Every building's levels, rooms, walls, furniture, stashes, windows and passages |
| `png.rs` | Top-down preview and PNG encoder |
| `audit.rs`, `audit/coherence.rs` | `mapgen audit`: the map against its promises; the neighbourhood's coherence |
| `gamify.rs` | Phase 2: households in every home, things, cars and their places, people and pets, the `TownPlan` |
| `gamify/homes.rs`, `roads.rs`, `drivable.rs` | Homes as scored properties, their doors and kerbs; road and alley graph, drive routes, lanes, sidewalk walks; where a car may drive |
| `gamify/census.rs`, `people.rs`, `reflexes.rs` | The census table (`assets/data/households.ron`); households, ages, roles, tendencies, reflexes, defence ladders, pets, cars |
| `gamify/week.rs`, `sun.rs`, `grids.rs` | Each role's week and each pet's; calendar and daylight; walk and cover grids |
