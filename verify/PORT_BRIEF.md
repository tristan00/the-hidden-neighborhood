# Porting a feature from the earlier versions: brief for worktree agents

You work in your own git worktree of D:\urban_life (branch made for you). Commit your work on that branch when done
(several small commits are fine). Never push, never touch D:\urban_life itself (other sessions edit it live) except
reading, and except the shared download cache below.

## Where things are
- Current project (Rust): crates/mapmaker (src/concepts: one module per concept, run in defs/pipeline.toml order;
  src/core: claims, fusion, world, map.rs = the map format; src/sources: adapters; src/verify: coherence, holdouts,
  photos), crates/viewer (3D viewer), defs/*.toml and defs/concepts/*.toml (EVERY value code uses), sources/*.json
  (manifests), tools/*.py. PLAN.md describes design and verification; TASKS.md section D the decisions recorded by agents.
- What the earlier versions had and the current lacks: D:\urban_life\verify\remote_gap.md (section per area, ranked
  top 40 at "## The list"), D:\urban_life\verify\synthesis\rerank_1000.md (ranked ADOPT rows, false HAVEs, missing items).
- Earlier code: ORIGIN (remote master) at C:\Users\trist\AppData\Local\Temp\claude\s\358678412119\scratchpad\origin_master;
  V13 at C:\Users\trist\AppData\Local\Temp\claude\s\037561767653\scratchpad\head. Read the original implementation before
  porting; port the idea into the current architecture (concept module + defs + claims), not the old structure.

## Design rules (written by agents)
- No geography-locked logic (no country switches, no city names, no regional constants); no magic numbers in code:
  every value in defs with a comment saying where it comes from (a measurement, a standard, a publisher's document).
- Observed before inferred; never invent objects; anything inferred is flagged `inferred` and counted in the ledger
  (`w.ledger.infer`), anything missing reported (`w.ledger.gap`). No repair passes (fix a conflict where it starts).
  No silent fallbacks. No composite scores.
- Verification never uses the map's own input; no tuning on evaluation photos.
- Sources needing a key or account are not set up; data is fetched by code from URLs in manifests/defs; a failed fetch fails the build.
- No command may run longer than ~2-3 minutes (the owner, 2026-12-13: "you can never run tests more than a few minutes without my explicit approval"). No bulk downloads (> ~1 GB).

## Building and testing in your worktree
- `cargo build --release -p mapmaker` (and `-p viewer` only if you changed the viewer). First build ~3 min.
- Share the download cache: set `MAPMAKER_CACHE=D:/urban_life/out/cache` so sources already fetched are reused.
  Outputs go to your worktree's out/ (gitignored).
- Test places (defs/places.toml): `target/release/mapmaker build --place <id>` with ids clintonville, millbrook,
  oakley, victorian_village, east_sacramento, livermore, campbell, san_jose (US), saint_denis, montpellier (France).
  Each builds in 10-60 s from cache. `mapmaker check out/<id>` (coherence, must not get worse), `mapmaker verify
  --place <id>` (held-out sources, ~20 s), `cargo test --release -p mapmaker` (must pass).
- Look at results: `target/release/mapview.exe out/<id> --shot x.png --size 1280x720 --cam X,Y,YAW,PITCH[,Z]` or
  `--top --span 200`, then view the PNG.
- Report numbers before/after (ledger counts in out/<id>/ledger.json, check failures, holdout scores).

## Deliverable
Commits on your branch; a short section appended to your branch's TASKS.md describing what was ported, from which
earlier files, the numbers, and what is left. Final message: branch name, commit list, files touched, numbers.
Keep changes focused on your feature so branches merge cleanly; if you must touch a shared file (map.rs, mod.rs,
pipeline.toml), keep the edit small.
