# Workspace skeleton, deterministic sim core, replay and first playable Bevy scene

A Cargo workspace with a deterministic, replayable sim core and a first playable Bevy scene where an animal walks a test map.

## Spec

Cargo workspace with crates sim, mapgen (stub), client (Bevy, latest stable version that builds on Windows, binary pest_heist) and replay. sim: fixed 20 Hz step(&[Command]), seeded RNG, entity ids, World holding per-module state stubs for every module listed in VISION, MapData types (building footprints with kind/height, roads, paths, yards, parks, water, fences, props like bins), clock with day/night and species active-hours skip, action log saved to file with seed and map hash, per-tick state hash. A hand-made test MapData. Client: renders the test map in 3D, player animal moves with WASD/run/sneak, follow camera, per-feature ui plugin folder. ARCHITECTURE.md documents the APIs and how to add a module.

## Acceptance

- cargo build --workspace and cargo test --workspace pass
- cargo run -p pest_heist opens a window where an animal walks around the test map in 3D
- A recorded session replayed by the replay crate gives identical per-tick hashes; a test proves it
- The sim crate has no engine, wall-clock or OS-random dependency
