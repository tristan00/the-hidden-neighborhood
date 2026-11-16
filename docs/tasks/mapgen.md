# Real-geography neighbourhood from OpenStreetMap with believable procedural fill

Any chosen lat/lon becomes a believable ~600 m neighbourhood from OpenStreetMap, with offline presets and deterministic procedural fill.

## Spec

mapgen turns a chosen lat/lon into MapData for a ~600 m square neighbourhood. Fetch via Overpass API with disk cache; bundle extracts for at least 5 preset places in different regions (e.g. Toronto, London, Melbourne, New York, Berlin) so the game works offline. Project to local metres; classify buildings (detached house, terrace, apartment, shop, restaurant, school), roads, alleys, footpaths, parks, water, railway. Where data runs out, fill deterministically from the seed: lots and backyards, fences, sheds, decks, garages, bins/dumpsters in local style, compost, drains, trees, hedges, ponds, streetlights. Output a region code used for species eligibility and an attribution string. Include a CLI that writes a top-down PNG preview.

## Acceptance

- Offline tests build MapData from every bundled extract and the result has houses, yards, bins and streets
- Same place and seed give an identical map hash
- Preview PNGs for the presets look like plausible neighbourhoods (committed under docs/maps)
- ATTRIBUTION.md credits OSM under ODbL
