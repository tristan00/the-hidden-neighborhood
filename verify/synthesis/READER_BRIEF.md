# Reader brief: inventory one slice of the map creator's versions

Project: D:\urban_life, a Rust map creator (an address goes in; out comes a 3D neighbourhood that should match the real
place at street level). There are three versions to combine:
- ORIGIN: GitHub tristan00/the-hidden-neighborhood, master 6f3803f1 (2026-12-05), cloned read-only.
- V13 / DELETED: the code as committed on 2026-12-10 (v13), a surviving copy; plus code edits made 12-10..12-12 that were
  never committed and survive only as edit commands in old transcripts.
- CURRENT: the rebuild in D:\urban_life (crates/mapmaker, crates/viewer, defs/, sources/).
The goal is to merge the best of all three. Your job is one slice: read every line of it and record what it does, so
nothing is lost in the merge. Complete coverage matters more than speed: the user has been burned repeatedly by agents
who skimmed and then claimed coverage.

## What to read
Your prompt gives a list file. For a `*.files.txt` list: line 1 is `# base: <dir>`, then `<lines>\t<relative path>`
per file. Read EVERY file in full with the Read tool (use offset/limit for long files: every line range must be
covered). For a `*.edits.txt` file: it is a time-ordered log of file-changing commands (Edit/Write tool inputs and
shell commands) from old sessions; read all of it, in chunks.
Do not edit anything outside your own output files. Do not build or run the project.

## What to write (write incrementally: append findings to your output file after every few files, so nothing is
## lost if your context runs short)
Output path is in your prompt. Markdown, sections:

1. **Capabilities**: one row per distinct capability, in this table:
   | id | area | capability (what it produces or does, concretely) | where (path:line-range) | inputs/data/models used | evidence it worked (only if visible in code/tests/comments; else "none in code") | red flags |
   - area is one of: data-source, model, streets, sidewalks/curbs, markings/crossings, lots/parcels, fences/walls/hedges,
     driveways/walks, buildings/footprints, roofs, facades/windows/materials, vegetation/trees, ground-cover/terrain,
     water, props/street-furniture, lighting/rendering, camera/viewer, interiors, game-sim, eval/verification, infra/setup, other.
   - Be concrete and specific ("hip/gable roof meshes from LoD2 planes with eave overhang", not "roof stuff").
     Include the algorithms and key parameters, and where parameters come from (data, def file, hardcoded).
   - red flags: geography-locked logic (country/region switches), hardcoded magic numbers, values tuned to eval photos,
     aerial-photo overlays/blending (ortho_albedo, MapView, map_colour), camera-dependent hiding, invented objects
     (cars, traffic, props without a source), silent fallbacks (`.ok()`, `try/except: pass`, defaults that hide a
     missing source), repair passes, composite scores. Quote the line.
2. **For edit logs only**: per change, the final state of the code it produced (the last edit of a file region wins),
   which of the LOST_WORK_SINCE_DEC5.md items (section 3) it implements, and whether a later edit reverted it.
3. **Coverage**: a TSV block, one line per file: `path<TAB>total_lines<TAB>ranges_read` (e.g. `1-2000,2001-3120`).
   For edit logs: the byte or line ranges of the log you read. Every file of your list must appear, fully covered.
   If you could not read something, say so explicitly. Never claim coverage you did not do.

Final message (under 250 words): counts of files/lines read, the 10 most valuable capabilities, the worst red flags.
