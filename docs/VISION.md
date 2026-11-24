# Urban Life — vision and shared conventions

Every task in this repo builds toward this. Read it before you start; keep to the conventions.

## The game in one paragraph

You are an urban pest — a raccoon in Toronto, a fox in London, a brushtail possum in Melbourne, a rat in New York, a stone marten in Berlin — in a neighbourhood built from real OpenStreetMap data around a place you pick. You start alone, hungry and scared. You learn the streets, the bins, the dogs, the people's habits; you find water and a den. You meet other animals, earn cred and trust, and start pulling schemes: bin raids, then mischief, then sabotage of the neighbourhood itself, until the humans give up and leave and the place goes back to nature. Nobody is ever attacked. A scheme is a tense heist in the open world, and the comedy comes from everyone — animals and humans — behaving consistently.

## Pillars (what "good" means, not merely "working")

1. **Tension of being small.** Every human, dog and porch light matters. Being seen is the main fear, hunger the second.
2. **Communication, not control.** You signal, ask, send and relay. Orders arrive late, animals get distracted, trusted friends do it right. The overhead view shows what you *know*, never gives unit control.
3. **A neighbourhood that remembers.** Humans have routines, notice things, remember where, and adapt (bungee cords, motion lights, traps, pest control, clearing dens).
4. **Real animals.** Real activity hours, diets, senses, abilities and shelters; tricks are things that species could plausibly learn, never stat boosts.
5. **Real places.** OSM data where it exists; believable procedural fill (bins, fences, sheds, decks, drains, gardens) where it runs out.
6. **Its own identity.** Stylised low-poly diorama at night: warm window light, sodium streetlamps, cool moonlit shadow; chunky readable silhouettes; hand-written-looking UI notes ("the Hendersons put a brick on the bin lid"). Not a template, not a web app.

## Run structure

- One run ≈ one season = 60 in-game days, ~3 real hours. Each day plays only the species' active hours (~3 real minutes); rest is skipped with a short den summary.
- First real hour: survival and exploration alone. Crew forms from roughly day 10–15; mischief ~day 25; sabotage ~day 40; takeover attempt in the last ~10 days.
- Caught → wake days later in a bin/dumpster, hurt; ailments accumulate; crew trust drifts down; human alertness rises. Caught again while badly hurt → death, run over. Every run starts fresh.

## Architecture

Cargo workspace:

| crate | owns |
|---|---|
| `crates/sim` | Deterministic simulation. No engine, no wall clock, no OS randomness. Pure Rust. |
| `crates/mapgen` | OSM fetch/cache/bundled extracts → `sim::map::MapData`, plus procedural fill. |
| `crates/client` | Bevy app (binary `urban_life`): rendering, input, UI, audio. Reads sim state, sends `Command`s. |
| `crates/replay` | CLI: replay an action log and verify per-tick state hashes. |

Data files (species, tricks, scheme templates, tuning) live in `assets/data/*.ron`, loaded by `sim` (the client passes the text in; sim does no file IO itself so callers can embed data).

### Determinism rules (sim crate)

- Fixed tick (20 Hz sim time). All state changes happen inside `Sim::step(&[Command])`.
- One seeded RNG stream owned by the sim (e.g. `rand_pcg`/own PCG); never `thread_rng`, never wall time.
- No `HashMap`/`HashSet` iteration in sim logic — use `BTreeMap`, `Vec`, or `IndexMap` with deterministic insertion.
- Floats are allowed (same binary/platform), but no parallel reductions; iterate in stable entity-id order.
- Every player `Command` is logged with its tick; the log + seed + map hash replays to identical per-tick state hashes. Sim-internal events (caught, scheme success, defence added) are also written to an event journal for UI and debugging.

### Module ownership in `crates/sim/src`

`core` (tick, rng, ids, log, hash), `map`, `clock`, `species`, `survival`, `humans`, `pets` (inside humans ok), `dens`, `crew`, `calls`, `schemes`, `loot`, `sabotage`, `tricks`. Each system is a module with its own state struct inside `World` and a `step_*` function called from the fixed schedule in `sim::step`. Touch other modules only through their public API.

Client UI per feature lives in `crates/client/src/ui/<feature>.rs` and is registered as a Bevy plugin, so feature tasks can add their UI without editing each other's files.

## Licensing

Map data: OpenStreetMap © OpenStreetMap contributors, ODbL — show attribution in-game and in `ATTRIBUTION.md`. Use Overpass API politely (cache everything, one request per place). Bundle small extracts for preset places so the game runs offline.
