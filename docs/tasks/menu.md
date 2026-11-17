# New-run flow: pick a real place and a species

A player starts a run by picking a real place and a species eligible there.

## Spec

Title screen with the game's identity, then one start screen (redesigned in R18-15): type a city name (Nominatim, rate-limited, cached; never lat/lon), see its OSM map with a movable box the size of the default map, pick an animal eligible for that region (with its active hours, diet and tricks at a glance) and a mode, sandbox or main game. Starts a new seeded run; shows OSM attribution; can load and replay a saved action log from the menu. Loading screen while the map is built.

## Acceptance

- From the title screen a player can start runs in at least three preset places with different eligible species
- Starting the same place and seed twice gives the same map
- A saved run log can be replayed from the menu
