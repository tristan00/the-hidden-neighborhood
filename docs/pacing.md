# First-hour pacing and species tricks

Design target (docs/VISION.md): the first real hour is **lonely, tense survival**. A new animal explores, nearly
starves, gets spotted, finds a den, and meets the first other animal by about day 10. Crew forms from day 10-15.

Days are the game's own day numbers (the run starts on day 1, at the species' active-hours start). One game day
is 24 game hours; a raccoon is active 19:00-05:00, so a "day" of play is about ten game hours.

## Beats

| # | Beat | Target | What makes it happen | Scripted run (seed 1 / seed 11) |
|---|---|---|---|---|
| 1 | Alone and uneasy | day 1 | Start hungry and thirsty (`start_hunger`, `start_thirst`); nobody to meet (`first_contact_day`) | explores the streets; crew animals ignore a stranger |
| 2 | Spotted | day 1-3 | People are out at dusk; awareness builds with noise and sight (humans tuning) | spotted on day 2 (h2) in both runs |
| 3 | First meal | day 1-3 | Hunger rises 0.035/h awake (raccoon x1.0); the bot waits until 0.55 | first meal day 2 (h2) |
| 4 | Den | day 2-6 | Standing still at a den site for 5 s claims it (`dens::CLAIM_TICKS`); sleeping in the open risks capture 4%/h | den claimed day 2 (h3) |
| 5 | Nearly starving | day 3-7 | Bins hold only 2 meals, regrowth 1/day, so a bot that eats at 0.45-0.55 still peaks near 0.7-0.9 | peak hunger 0.82 (seed 1), 0.88 (seed 11); starving begins at 0.9 |
| 6 | First tricks | day 3-9 | Doing: eating at bins, drinking, lingering at props | `wash_food_in_water` day 3 |
| 7 | First contact | day 7-10 | The crew keep their distance until `first_contact_day`; then meeting is by proximity (5 m awake, 3 m asleep) | day 8 (seed 1), day 7 (seed 11) |

"Nearly starves" is a measured property of the run, not a scripted event: the headless test asserts the peak
hunger was at least 0.6 and below `starving_at` (0.9), so the player is weak and slowed (`starving_speed_factor`) but
not dead.

## Tuning values

`assets/data/pacing.ron` (new, read by `sim::pacing::Pacing`, validated with named errors):

| Value | Setting | Why |
|---|---|---|
| `start_hunger` | 0.20 | "You start alone, hungry and scared": a fifth of the way to starving, below any warning word |
| `start_thirst` | 0.15 | Water is the faster clock (0.05/h): 0.15 buys ~2 hours more than starting at 0.30, which killed a player who never drank within 1.3 days |
| `first_contact_day` | 7 | Seven lonely days; the first meeting then lands on day 7-9 once the player wanders near anyone, i.e. by about day 10 |

Applied in `Sim::with_tuning` (so `Sim::new`, the client session and replay agree) and in `CrewState::meet`.
Valid ranges: starts in 0.0..=0.6, `first_contact_day` in 1..=15; anything else is rejected at load.

Existing values the pacing leans on (unchanged, in `assets/data/tuning.ron` and `sim::dens`):

| Value | Setting |
|---|---|
| hunger / thirst / fatigue per hour | 0.035 / 0.05 / 0.04 |
| starving_at, dehydrated_at | 0.9, 0.9 |
| bin / dumpster / tree / garden / pet bowl stock | 2 / 6 / 3 / 2 / 1 meals, regrow 1 per day |
| unsafe_found_permille_per_hour | 40 (sleeping in the open: about 43% to be found over a 14 h day) |
| capture days, health after | 2-4 days, 0.3 (badly hurt below 0.4: a second capture kills) |
| den claim | 100 ticks (5 s) standing still |

## Verified by the headless run

`crates/sim/tests/first_days.rs` plays ten days through the public `Command` API only: a scripted bot that
explores a fixed tour, drinks and eats when its needs pass a threshold (0.55 on day 1, then 0.45), keeps 12 m from
people and pets, runs from anyone alerted, finds a den before the first dawn, sleeps there, and from day 6 walks to
the nearest crew animal. Seeds 1, 3 and 11 are asserted: alive on day 10, peak hunger in 0.6..0.9, spotted by day 3,
den by day 6, first contact between `first_contact_day` and day 10, at least one trick learned. The same seed gives
the same state hash.

Survey of seeds 1-12 (`cargo test -p sim --test first_days survey -- --ignored --nocapture`):

| Outcome | Seeds |
|---|---|
| alive on day 10 with a den and first contact | 1, 2, 3, 8, 9, 11 |
| alive with a den, no contact by day 10 (the bot did not catch up with anyone in time) | 6, 12 |
| died (second capture while badly hurt, or thirst after a capture) | 4, 5, 7, 10 |

So a careful but unskilled player usually survives and the first ten days are dangerous, as intended; four of twelve
bot runs die, almost always from the capture rule (wake in a bin next to the same household, still hurt, and get
caught again). If that proves too harsh for real players, the lever is `capture.health_after` or waking away from
people, not the pacing values above.

## Tricks

Tricks are things the species could plausibly learn and they only ever **unlock interactions**: nothing in
`tricks.ron` can name a stat, and the loader rejects unknown fields. See `assets/data/tricks.ron` and `docs/species.md`.

- Learned by **doing**: eating at a kind of source (`AteBin`, `AteTree`, ...), drinking, sleeping through a day,
  being spotted (debounced to once per 5 s), or lingering within 2.5 m of a prop for N seconds (`NearBin`, `NearDrain`, ...).
- Learned by **watching**: spending N seconds within 8 m of an awake crew animal of a named species. Every trick keeps
  at least one Doing way so it is learnable in any region. `read_bin_day` (learn which night bins go out) can be learned
  by watching gulls, crows, pigeons or ibis.
- First-hour pace: the cheapest tricks (`wash_food_in_water`: 3 drinks; `open_latch`: 2 bin meals; `freeze_still`: being
  spotted twice) arrive on days 3-9, so the first hour is mostly survival with the first hint of cleverness; the
  expensive ones (`unhook_bungee`: 90 s at bins, `tip_bin`: 4 bin meals, `read_bin_day`: 5 bin meals) come later.
- Examples: raccoon `unhook_bungee`, `open_latch`, `tip_bin`; rat `gnaw_through_bag`, `climb_pipe`; fox `dig_under_fence`,
  `freeze_still`; opossum `play_dead`; grey squirrel `bypass_feeder_baffle`.
- The sim journals `TrickLearned { trick }`; `ui/tricks.rs` shows a note ("Now you can open a latch.").
  Other modules ask `TricksState::can(Interaction)`; nothing is pushed to them.
