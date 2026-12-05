# Hidden Neighborhood

A Rust workspace. Each component is its own program with its own document.

| component | crate | document |
|---|---|---|
| Area describer: a real place → a stored description (`area::Area`), with keyless open datasets (census, climate, ecology, DEM, AADT, GTFS, civic) and holdout-clean modelled fallbacks | `crates/area_describer`, `crates/area` | [crates/area_describer/README.md](crates/area_describer/README.md) |
| Map generation: a description → a game map (3D storm drains & underpasses, unified garages & interiors, verticality) and the people's plan (living streets, transit, acts and reflexes) | `crates/mapgen` | [crates/mapgen/README.md](crates/mapgen/README.md) |
| Simulation, low level: 3D bodies and motion (voids, drains, canopies, service wires), the map, people, traffic and cameras carrying out the plan | `crates/sim` | [crates/sim/README.md](crates/sim/README.md) |
| Game rules: survival (hunger, thirst/drinking, water & expanded food sources), squads, initiatives, tasks and operations, territory, diplomacy, combat, human attention, rewilding; the JSON API | `crates/mechanics` | [crates/mechanics/README.md](crates/mechanics/README.md) |
| Game: the 3D client (with underground storm-drain cutaway, HUD hydration, climate-driven ground and living streets), playable by hand and through the API | `crates/client` | [crates/client/README.md](crates/client/README.md) |

The describer's reference documents are in [crates/area_describer/docs/](crates/area_describer/docs/):
- the stored schema;
- the data sources by region;
- how it is scored against registers it never reads.

## How each component is checked

Each component is checked on its own task, with a command (exit code 1 on a hard failure):

| component | command | what it measures |
|---|---|---|
| area describer | `python tools/property/compare.py score` | its stored descriptions of five novel places against registers it never reads ([evaluation](crates/area_describer/docs/evaluation.md)) |
| mapgen | `mapgen audit AREA.json... [--seeds N]` | valid and deterministic maps; everything the description says kept; invented fences against the odds it claims; every yard reachable and entered; a coherent neighbourhood: a household in every home against the census, cars that stay on drives and streets, garages with drives, front doors with a way out, whole fences, garden chores on the person's own lot, yards with what is usual there ([mapgen](crates/mapgen/README.md#checking-it-mapgen-audit-auditrs)) |
| reach | `cargo run -p mechanics --release --bin reach -- AREA.json...` | every garden and house reached by some roster animal on real maps |
| rules on set locations | `cargo run -p mechanics --release --bin mechanics -- AREA.json...` | stealth measured against the people's senses; mischief tasks played and scored; errands; sabotage; a player-led squad operation; a trick learned by doing |
| client | `powershell -File tools/check_client.ps1` | the dev level's three requirement scripts run on a real place ([client](crates/client/README.md#the-sandbox-and-dev-levels)) |

`crates/place` joins the first two steps for the client and mechanics.

Downloaded and derived data never goes in the repository. It lives in `HIDDEN_NEIGHBORHOOD_DATA`, else
`%LOCALAPPDATA%\hidden_neighborhood` (Windows) or `~/.local/share/hidden_neighborhood`.

```powershell
cargo run --release -p area_describer -- 42.444 -71.228 800 lexington.json
```

```powershell
cargo run --release -p mapgen -- lexington.json --png lexington.png
```

```powershell
cargo run --release -p hidden_neighborhood -- --place latlon:42.444,-71.228 --species raccoon
```
