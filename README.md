# urban_life

A Rust workspace. Each component is its own program with its own document.

| component | crate | document |
|---|---|---|
| Area describer: a real place → a stored description (`area::Area`) | `crates/area_describer`, `crates/area` | [crates/area_describer/README.md](crates/area_describer/README.md) |
| Map generation: a description → a game map and the people's plan (their acts and reflexes) | `crates/mapgen` | [crates/mapgen/README.md](crates/mapgen/README.md) |
| Simulation, low level: bodies and motion, the map, people carrying out the plan; how the client draws it | `crates/sim`, `crates/client` | [crates/sim/README.md](crates/sim/README.md) |
| Mechanics, middle level: survival, crew and squad, calls, schemes, sabotage, tricks, and tasks run on set locations | `crates/mechanics`, `crates/client` | [crates/mechanics/README.md](crates/mechanics/README.md) |
| Game | `crates/client` | [crates/client/README.md](crates/client/README.md) |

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
| reach | `cargo run -p mechanics --release --bin reach -- AREA.json...` | every garden and house reached by some roster animal on real maps ([mechanics](crates/mechanics/README.md#reach-on-real-maps---bin-reach)) |
| determinism | `cargo run -p mechanics --release --bin soak -- --preset toronto-annex --ticks 40000 --twice` | a headless run replays tick for tick, and plays identically twice from a freshly built level; no refused commands ([mechanics](crates/mechanics/README.md#action-log-and-replay-logrs-replayrs)) |
| mechanics | `cargo run -p mechanics --release --bin mechanics -- AREA.json...` | stealth measured against the people's senses (gait, light, cover, surface noise, a dog's nose); eight mischief tasks played and scored (seed raids, a decoy raid, bins, a dug bed, a bbq, a pet bowl); scout and forage errands; sabotage; a trick learned by doing ([mechanics](crates/mechanics/README.md#tasks-on-set-locations-tasksrs-cargo-run--p-mechanics---release---bin-mechanics----areajson)) |
| client | `powershell -File tools/check_client.ps1` | the headless walk's saved log replays tick for tick; the garden dev level's requirement scripts (sneak-behind, eat-front, decoy) pass on a real place |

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
cargo run --release -p urban_life -- --sandbox --map london-hackney
```
