# urban_life

A Rust workspace. Each component is its own program with its own document.

| component | crate | document |
|---|---|---|
| Area describer: a real place → a stored description (`area::Area`) | `crates/area_describer`, `crates/area` | [crates/area_describer/README.md](crates/area_describer/README.md) |
| Map generation: a description → a game map and the people's plan (their acts and reflexes) | `crates/mapgen` | [crates/mapgen/README.md](crates/mapgen/README.md) |
| Simulation, low level: bodies and motion, the map, people carrying out the plan | `crates/sim` | [crates/sim/README.md](crates/sim/README.md) |
| Game rules: survival, squads, initiatives, tasks and operations, territory, diplomacy, combat, human attention, rewilding; the JSON API | `crates/mechanics` | [crates/mechanics/README.md](crates/mechanics/README.md) |
| Game: the 3D client, playable by hand and through the API | `crates/client` | [crates/client/README.md](crates/client/README.md) |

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
| game, through the API | `python tools/scenarios.py` | 29 scenarios played through the JSON API: survival, tasks of every kind, indoor tasks walked from headquarters (a larder raid, surveys by cat flap and by window, a kitchen ransack, being caught), operations (the six-animal one, a dumpster dive, and one on each target kind the maps gained), initiative and squad leadership, diplomacy, territory, combat, death, human attention, rewilding, save and restore, NPC squads on their own ([mechanics](crates/mechanics/README.md#checks)) |
| full progression | `python tools/scenarios.py full_progression` | one unstaged game from a night spawn to squad leader |
| client | `powershell -File tools/check_client.ps1` | the scenario suite passes against a running game window, in two passes (an opossum, then a raccoon for the indoor scenarios); the dev level's three requirement scripts run on a real place, where one passes at present ([client](crates/client/README.md#the-sandbox-and-dev-levels)) |

`crates/place` joins the first two steps for the client and mechanics. Data licences: [ATTRIBUTION.md](ATTRIBUTION.md).

Downloaded and derived data never goes in the repository. It lives in `URBAN_LIFE_DATA`, else
`%LOCALAPPDATA%\urban_life` (Windows) or `~/.local/share/urban_life`.

```powershell
cargo run --release -p area_describer -- 42.444 -71.228 800 lexington.json
```

```powershell
cargo run --release -p mapgen -- lexington.json --png lexington.png
```

```powershell
cargo run --release -p urban_life -- --place latlon:42.444,-71.228 --species raccoon
```
