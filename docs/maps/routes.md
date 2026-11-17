# Routes: what mapgen adds so a neighbourhood can be moved through

The map is made from the neighbourhood, not copied from it. After the OpenStreetMap import, the procedural fill
(`crates/mapgen/src/fill.rs`: yards, fences and hedges, sheds, decks, garages, bins, trees) and the passages
(`passages.rs`: gates through sealed building rings), `mapgen::features::add_features` adds, from the seed alone:

| Feature | What it is | How it is made |
|---|---|---|
| **Gap** (open gate) | full-height, 0.9 m opening in a fence | 25 % of fence runs that face an alley or path; plus any cut to give a garden its second way in |
| **Hole** | 8-16 cm wide, 12-30 cm tall, at ground level (dug under) or 5-40 cm up | 12 % of fence runs of 4 m or more; in `uk_ireland` and `europe_central` also a 13 x 13 cm "hedgehog highway" in 10 % of fences between two gardens |
| **Entrances** | every garden (`AreaKind::Yard`) has at least 2 ways in | open boundary counts one entrance per full 6 m; fence openings count one each; gates are cut into the garden's own fence where open ground lies outside |
| **Hedges** | a hedge yard gets a `FenceMaterial::Hedge` fence (1.2 m, no top to stand on) next to its hedge props, so a hedge stops a body and a gap in it is a way in | `fill.rs`; the client and the preview draw the props, not the fence |
| **Drainpipes** | climbable to the eave of a house, PVC (8 kg load) or cast iron (40 kg) | one per ~9 m of wall that looks onto a yard or alley (at least one per house with such a wall), never on glass or metal walls or road-facing walls |
| **Trees** | a `Tree` record (height 6-14 m, crown 2-4 m, lowest branch 2.0 m, 2.8 m for street trees) for every tree prop | seeded |
| **Roof gaps** | alley gaps of 0.3-4.5 m between two roofs within 3 m in height, not across a road; crossings whose two ends are within 1.5 m of an earlier one are the same crossing (a cut-up building leaves a fan of slivers) | `sim::map::derive_roof_links`, stored in `MapData::roof_links` |
| **Houses** | every House, Terrace and Apartments building has open ground within 1 m of a wall | `passages::open_houses` cuts a 2.6 m corridor to any that are walled in by other buildings |

Sheds, bins and trees come from the fill. All of it is deterministic: the same seed gives the same features
(`content_hash` covers them) and another seed gives different ones. It applies to the presets and to fetched
places alike (both go through `build_from_overpass_json_sized`).

## Counts per preset

`cargo run -p mapgen -- stats all` (default seed `0x5EED0001`, 600 m bundled extracts; `mapgen stats <preset>` prints the
same counts for one preset with the fill and import reports):

| preset | yards | min entrances | gaps | holes (dug) | climbables (pipes + trees) | roof gaps |
|---|---|---|---|---|---|---|
| toronto-annex | 157 | 2 | 53 | 51 (17) | 475 (189 + 286) | 520 |
| london-hackney | 81 | 2 | 38 | 18 (9) | 294 (79 + 215) | 213 |
| melbourne-fitzroy | 63 | 2 | 36 | 18 (8) | 647 (507 + 140) | 594 |
| newyork-parkslope | 208 | 2 | 149 | 68 (23) | 440 (200 + 240) | 537 |
| berlin-prenzlauerberg | 8 | 2 | 1 | 3 (2) | 242 (152 + 90) | 1431 |
| amsterdam-jordaan | 25 | 2 | 15 | 10 (6) | 65 (19 + 46) | 6594 |

Climbables are drainpipes plus trees. A roof gap is a pair of roofs an animal might jump; whether a given one can is
decided per animal by `traverse::judge`.

## Checks

* `crates/traverse/tests/routes.rs`: on every preset and on a cached fetched place (`cache/overpass_37.2871_-121.9449_600.json`)
  every garden and every house is reachable by some individual of the sandbox roster (`traverse::coverage`, a
  ground flood that uses `judge` for fence openings, climbing over fences, wall, pipe and tree climbs, and roof jumps),
  and every garden has 2 or more entrances. The same seed twice gives identical features; another seed gives different ones.
* `crates/traverse/src/reach.rs` unit tests show the flood is not vacuous: a chain-link garden with no opening lets nobody in,
  a 12 x 20 cm hole lets in the squirrel, opossum and rat but not the raccoon or fox, a gate lets in all.
* `cargo test --release -p traverse --test build_time`: map plus traversal build at the default 800 m size stays inside the
  sandbox budget's cold-load limit of 10 s (audit, "Budget"). Measured on the audit machine: New York 1.35 s, Hackney 0.77 s
  (the map build alone was 0.75 s before these features; they add about 0.6 s on the densest preset).

## Overhead screenshots

`pest_heist --sandbox --overhead` looks straight down and marks the generated routes (`crates/client/src/route_markers.rs`; the
markers are bigger than the real things so they read from above): green pillar = gate gap, pink block = hole, yellow pillar =
drainpipe up to its eave, violet slab = roof gap (jump). Trees are the map's own.

* `docs/maps/routes-london-hackney.png`: `--map london-hackney --overhead --at 85,420 --cam-distance 55 --hour 12`
* `docs/maps/routes-newyork-parkslope.png`: `--map newyork-parkslope --overhead --at 185,692 --cam-distance 60 --hour 12`

(each with `--screenshot FILE.png --screenshot-at 3 --quit-after 5`; 800 m maps, default seed.) The main game's overhead blueprint
draws the same routes in its own colours, under the fog of what the player has not explored.
