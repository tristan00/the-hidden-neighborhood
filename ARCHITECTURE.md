# Architecture

A Rust workspace of four strictly separated stages, each scored independently, that turns open geospatial feeds and imagery into a deterministic fixed-step simulation and a Bevy 3D world.

## 1. Four-Stage Pipeline

Each stage consumes only its upstream contract as read-only input, owns one responsibility, and has its own scorecard so a failure cannot hide across a boundary.

1. **Stage 1 — Claim Aggregation (`sources*`, `observe*` → `area.json`)**
   - Fetches open feeds, runs CV/ML readers (aerial land cover, street-side facade and object detection), registers rasters and vectors, and fuses claims by priority and authority into an observed-area record.
   - Unobserved fields stay explicitly `None` with source provenance; there are no silent coarse fallbacks, rule-based guesses, or terrain reshaping.
   - Records low-cardinality area attributes inferred from data or models (driving side, marking convention, climate, overhead-wire prevalence, neighbor statistics).
   - No source is mandatory. Outages, timeouts, and rate limits degrade gracefully and never abort or skip a site; manifests are only dropped when an endpoint is proven permanently gone.
   - Low coverage is closed in order: fix broken dataset or model wiring, then integrate missing open datasets, then add models.
   - Street photos are split deterministically per photo: observation reads the train split everywhere, `verify/photos` scores only the unseen holdout.
   - Scorecard: holdout accuracy plus per-field coverage and visual completeness against street and aerial imagery.
2. **Stage 2 — World Completion (`fill` → `map.json`)**
   - Reads `area.json` and synthesizes only what is unrecorded: storeys, roofs, materials, facades, interiors, lots, sidewalks, markings, lamps, yard structures, parked cars.
   - Attribute-driven: house-specific observations first, then local neighbor distributions and Stage 1 area attributes, then one global default. Country allowlists and regional switches are forbidden.
   - Scorecard: semantic coherence, with observed and synthesized contributions tracked separately.
3. **Stage 3 — 3D Geometry (`render_{ground,buildings,plants,things}`)**
   - Reads `map.json` and builds terrain grading, surfaces, curbs, bridges, building shells and interiors, plants, barriers, and props on a single height contract (`Surface.lift`, shared with the runtime `SurfaceIndex`).
   - No palette or horizon synthesis happens here.
   - Scorecard: mesh invariants on real built geometry and headless renders compared against street photos.
4. **Stage 4 — Runtime (`game`, `sim`, `render`)**
   - Compiles `game.json`, runs the deterministic fixed-step sim, and presents it through Bevy: calendar and weather driven lighting, PBR materials, rigged animal figures, and the unified menu-to-play flow.
   - Scorecard: replay determinism, studio contact sheets, and frame-time and memory budgets, complemented by hands-off cold-start `first-15-min-playtest` sessions that generate hypotheses rather than gate releases.

## 2. Crate Topology

```text
sources/*.json ──► sources_{core,raster,points} ──► sources ──┐
                                                              ▼
defs/**/*.toml ──► map ◄── observe_{buildings,streets,lots,land} + concepts ──► observe
                    │                                                              │
                    ▼                                                              ▼
                  fill ──► game ──► sim (fixed-step + FNV-1a replay hash) ◄── map.json / game.json
                            │
                            └──► render_kit / render_{ground,buildings,plants,things} ──► render (bin: hidden_kingdom)
                                                                                         cli (bin: mapmaker) + verify
```

- **Ingest:** `sources_core` (HTTP, projection, geocoding, manifest schema, disk cache with cross-process locking), `sources_raster`, `sources_points`, and `sources` (vector, tabular, ecological, street-photo adapters). Behavior comes from declarative JSON manifests under `sources/`, not per-city Rust.
- **Schema and observation:** `map` owns the canonical schema, projection, TOML def loader, ledger, integrity check, wildlife biogeography, and calendar. `observe` fuses claims; `observe_*` and `concepts` extract domains in the order set by `defs/pipeline.toml`.
- **Synthesis:** `fill`, scheduled by `defs/pipeline.toml` and parameterized by `defs/fill/*.toml`.
- **Game and simulation:** `game` compiles `game.json` from `map.json` and `defs/game/*.toml`. Wildlife generation runs **local habitat presence & expected density** (`wildlife/presence.rs`, fusing regional range/GBIF with the 500×500 m site's actual landcover/structures) in parallel with a **physical shelter survey** (`wildlife/shelters.rs`, extracting candidate ground, wall-foot, under-structure, tree, and roof hosts), feeding a single downstream **Minimum Remaining Values + farthest-point den assignment** (`wildlife/dens.rs`) and population settling (`wildlife/population.rs`). `sim` is the headless simulation (bodies, solids, nav, senses, unified `Awareness::{Unknown, Discovered, InSight}` player-perception queries, minds, kingdoms, unified `Quest` system, traffic) with deterministic RNG, FNV-1a state hashing, and a JSON-lines replay API.
- **Presentation and tooling:** `render_kit` (mesh builder, triangulation, text), the `render_*` emitters, `render` (single-window Bevy app: `AppState::{Menu, Building, LoadingWorld, Playing}`), `cli` (`mapmaker`), and `verify` (coherence, holdout, photo, and determinism checks).

## 3. Runtime Presentation

- **Shaders (`crates/render/src/material/`):** `world.wesl` extends Bevy PBR with surface uniforms, interior cutaway volumes, drain cutouts, procedural wetness, puddles, rain ripples, snow, water, and foliage translucency, all scaled to the view exposure. `sway.wesl` applies wind displacement from vertex-colour weights and stays consistent with motion-vector prepass for TAA.
- **Batching and streaming:** `ChunkBatcher` merges static world parts per spatial cell, material, and visibility bucket; `stream/pack.rs` deduplicates and quantizes vertex data; `ModelLibrary` caches static glTF models and skinned figure assets driven by `play/figures.rs`.
- **Ground contract:** `SurfaceIndex` is the one runtime lookup for raised-surface height so vehicles, props, entities, and the camera all ground the same way.
- **Quality presets (`quality.rs`):** `Low`..`Ultra` configure shadows, ambient occlusion, anti-aliasing, vegetation ranges, texture size, and culling from one spec, monotonic across tiers. `Graphics` holds a separate level for shadows, lighting effects, view distance, plants and textures; the preset sets all five, and mixed levels show as Custom. Every tier shares the same sky light, exposure and colour grading, so tiers differ in detail and not in mood.
- **Animal models (`tools/anatomy.py`, `tools/blender/`):** each species is a table of body volumes. `wild_mammals.py` and `wild_birds.py` run Blender (`sculpt.py`) to sculpt one skin and grow strand or feather cards (`coats.py`, `plumes.py`), then add eyes, ears, claws, skeleton and clips. Set `BLENDER` to the program path if it is not in the default place.
- **Defs:** Every render def struct denies unknown fields, so a stale or misspelled key in `defs/**/*.toml` fails loudly at load.

## 4. Tooling & Operational Hygiene

- **Build and cache:** `observe::build` fingerprints `defs/**/*.toml`, `sources/**/*.json`, `defs/pipeline.toml`, and the build area; stale `map.json` and `game.json` are purged automatically, and `MAPMAKER_FRESH` forces a rebuild.
- **Headless and live modes:** `hidden_kingdom` supports `--headless`, `--poses`, `--shot`, `--sheet`, and `--figures`; `sim::replay` exposes a stdin/stdout API and deterministic replay logs; `mapmaker` covers `build`, `check`, `verify`, `game`, `photos*`, `views`, `report`, and map inspection.
- **`tools/dev.py`:** The regression driver over the stratified site list (`defs/site_list.toml`, `defs/dev.toml`): `pick` and `run` for the working set, `sample` for quick checks on unseen sites, `show` for history, and `hygiene` for the fast advisory scan (Cargo dependency, Python lint, and dead-helper checks).
- **`code-hygiene-audit` skill:** An on-demand, read-only audit (fast sweep, Clippy JSON, coverage-based dead-code review, profiling) that produces a prioritized cleanup proposal for approval. Its metrics are diagnostic signals, never blocking thresholds, and nothing is deleted from a coverage report alone; callers are inspected first.
- **Asset generation:** Blender headless scripts under `tools/blender/` and font, audio, and icon scripts under `tools/assets/` produce figures, vehicles, flora, props, and UI assets; `tools/eval_models.py` checks the GLBs. Python CV/ML and geospatial helpers under `tools/` serve Stage 1.
- **Reference corpus:** `references/` holds curated model and animation stills for every species and the person figure.

## 5. Core Technical Principles

- **No comments or docs in code:** Documentation lives only in `AUDIT.md`, `ARCHITECTURE.md`, and `GAME_DESIGN.md`.
- **Single path:** Every behavior has one canonical implementation. Superseded modules, legacy launchers, and parallel fallbacks are deleted rather than kept behind flags; a retained fallback must be rare and justified.
- **Deterministic and verified:** Identical inputs give byte-identical `map.json` and `game.json` (`mapmaker report --determinism`); `map::integrity::check` gates map emission; `sim` verifies fixed-step determinism through replay hashes.
- **Data over code:** Tunables, sources, and pipeline order are declarative TOML and JSON with strict schemas.
- **Budgets at runtime:** Performance is judged by measured frame time and memory, not by static build-time caps; stalled remote I/O fails fast per source without truncating open datasets.
- **Simple saves:** Persistence stays a minimal quick save/load of player and world state.
</Content>
