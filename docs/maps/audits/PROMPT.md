# Map fidelity audit prompt

Send once per location; fill `{ADDRESS} {LAT} {LON} {SLUG}`.

---

Audit the generated map against reality for the 300 m square at {ADDRESS} ({LAT}, {LON}). No code edits. Write `docs/maps/audits/{SLUG}.md` and `{SLUG}.json`; reply with the scorecard and paths.

1. Context: `ARCHITECTURE.md` (mapgen), `docs/maps/sources.md` (all known sources; search beyond it when it falls short). Tools: `mapgen sources`, `mapgen survey`, sandbox `--seed 3`. Rebuild only into `--target-dir target/audit`.
2. Split observed from generated: dump `observe_sources` vs `build_from_sources`.
3. Ground truth: LiDAR (DTM, canopy height, 0.9–2.6 m fence band) and the sharpest registered photo (note date). First measure offsets between parcels, OSM, photo and LiDAR.
4. Go lot by lot within 100 m and give right/total for: buildings, kind, storeys, roof shape and material, walls, front/side/back fences (position, height, type), trees, pools, decks, beds, sheds, driveways, street furniture. Also give each detector's recall.
5. For each error give the position, map vs reality, the evidence, and the cause: (a) source had it and the pipeline lost it (file:line); (b) unused source would show it (name it); (c) no source shows it (better default). Mark anything without evidence `unverified`.
6. End with fixes ranked by accuracy gain.

JSON: `{place, truth, offsets_m, scores:{category:{right,total}|null}, recall, generated_share}`, same keys every place.
