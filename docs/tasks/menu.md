# New-run flow: pick a real place and a species

A player starts a run by picking a real place and a species eligible there.

## Spec

Title screen with the game's identity, then a place picker: preset places with small map previews plus free lat/lon or place-name search (Nominatim, rate-limited, cached) built through mapgen; then a species picker showing only species eligible for that region, with a short card about their life (active hours, diet, tricks). Starts a new seeded run; shows OSM attribution; can load and replay a saved action log from the menu. Loading screen while the map is built.

## Acceptance

- From the title screen a player can start runs in at least three preset places with different eligible species
- Starting the same place and seed twice gives the same map
- A saved run log can be replayed from the menu
