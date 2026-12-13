# Synthesis brief: decide, row by row, what the map creator keeps from each version

## Context
D:\urban_life is a Rust map creator: an address goes in; out comes a 3D neighbourhood that must match the real place at
street level (the user's goal: "looks just like the neighbourhood pictures, accurate, cohesive, captures the style and
feel", "code modular, clean, well organized, without magic numbers or any fallbacks not justified by data-driven
improvements"). Three versions exist and must be synthesized into the best one:
- ORIGIN: github tristan00/the-hidden-neighborhood master 6f3803f1, at
  C:\Users\trist\AppData\Local\Temp\claude\s\358678412119\scratchpad\origin_master
- V13 (deleted; surviving copy): C:\Users\trist\AppData\Local\Temp\claude\s\037561767653\scratchpad\head
  and LATE = uncommitted edits of 12-10..12-12, known only from edit logs
  (C:\Users\trist\AppData\Local\Temp\claude\s\292049254075\scratchpad\synth\LATE-{1,2,3}.edits.txt)
- CURRENT: D:\urban_life (crates/mapmaker: concepts/<name>.rs + defs/concepts/<name>.toml per concept; crates/viewer)
Every line of all three was read by readers whose inventories you get (proven by their tool results). Your input file
holds the inventory rows for your topic, each prefixed with its source slice in brackets, e.g.
`[V13client-1] | C12 | ...`. Slice prefixes: ORIGonly/ORIGtools = origin only; V13* = v13 (origin code that survived
into v13 is in V13* too); LATE-* = uncommitted late edits; CURRENT-* = the current build.
Read the user's rules first: D:\urban_life\PLAN.md section "Your requirements", and
D:\urban_life\LOST_WORK_SINCE_DEC5.md section 5 (cheating incidents and the user's rules, dated). Also read
D:\urban_life\verify\audit_previous_session.md summary (top ~80 lines) so you know which current-build checks are biased.

## Decision standard (the user's)
Everything valuable from the old versions goes in, unless one of these holds, which you must cite:
- R: it breaks a user rule (quote it): geography-locked logic (country/region/lat-lon switches), magic numbers in code
  (values belong in a def with their source), invented objects without a source (cars, traffic, props, chimneys,
  random signs, seeded species), aerial-photo overlays or photo-sampled colour that copies the answer, camera-dependent
  hiding/shading, values tuned on evaluation photos, repair passes that overwrite observations, silent fallbacks,
  composite scores.
  A rule-breaking capability can often be adopted in a MODIFIED form (e.g. a hardcoded roof-colour table becomes
  colours measured per place from a source; a country switch becomes a measured share). Say so when that is possible.
- H: CURRENT already does it as well or better: cite both locations and say why.
- E: recorded evidence (a measured result, not an agent's claim) shows it made the map worse.
- S: out of scope for map creation (game simulation, people, animals, gameplay). Map-shaping parts of sim code are IN scope.
Agent claims without evidence are not evidence either way.

## Output (markdown, written incrementally to your output path)
1. Synthesis table, one row per distinct capability (merge duplicates across versions into one row):
   | sid | capability | origin | v13 | late | current | decision | reason (R/H/E/S + citation) | how to build it in CURRENT (concept module/def, data/model needed, what replaces any rule-breaking part) | visual impact on street-level match (H/M/L) | input rows |
   - origin/v13/late/current columns: path:lines where it exists, or "-".
   - decision: ADOPT, ADOPT-MODIFIED, HAVE, REJECT, OUT-OF-SCOPE.
   - input rows: every input row this synthesis row accounts for, as `slice:id` (e.g. `V13client-1:C12`).
   When a row is unclear, open the code at the given path and read it.
2. Ranked build list: the ADOPT/ADOPT-MODIFIED rows ordered by impact on looking like the street photos per unit of
   work, each with concrete first steps.
3. Accounting: confirm every input row id appears in some synthesis row's "input rows"; list any you could not place.
Final message under 250 words: counts by decision, and the top 8 of the build list.
