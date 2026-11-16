# Full-season headless soak, replay verification and integration fixes

A full season plays headlessly for every preset, replays identically, and integration and balance issues are fixed or recorded.

## Spec

A headless bot that plays a whole 60-day season per preset place through the real Command API (explore, eat, den, recruit, raid, sabotage), and a test suite: no panics, the replay of each run reproduces every tick hash, run length and pacing land near VISION targets, performance within budget. Fix integration bugs found; record balance findings in docs/balance.md.

## Acceptance

- Soak runs for every preset complete and replay identically
- docs/balance.md lists measured pacing against VISION targets
- cargo test --workspace passes
