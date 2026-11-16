# Learnable species-plausible tricks and first-hour pacing

The player animal learns species-plausible tricks that unlock interactions, and the first hour is paced as lonely survival.

## Spec

sim tricks module plus ui/tricks.rs. Tricks are learned by doing or by watching crew (e.g. raccoon: unhook bungee, open latch, tip bin; rat: gnaw through plastic, climb pipes; fox: dig under fence, freeze still; possum: play dead; squirrel: feeder bypass; learn bin-day timing from birds). They unlock new interactions, never bigger stats. Tune the first hour so a new player explores, nearly starves, gets spotted, finds a den and meets the first animal by about day 10.

## Acceptance

- Every trick in data is plausible for its species and unlocks an interaction, tested
- A scripted headless run of the first 10 days reaches a den and first contact without dying
- docs/pacing.md records the first-hour beats and tuning values
