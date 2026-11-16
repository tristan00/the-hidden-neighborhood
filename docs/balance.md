# Balance and soak findings

Measured by the headless soak bot (`crates/replay/src/soak.rs`) playing whole runs through the public
`Command` API: explore, eat, drink, den, meet and feed the crew, pitch raids and mischief, split loot, sabotage,
take over. Every run is recorded (seed, species, map hash, every command, every tick hash) and replayed on a
freshly built map. Targets are from `docs/VISION.md` ("Run structure").

Reproduce:

```
cargo test -p replay --test soak                                   # the suite (about 25 s)
cargo run -p replay --release --bin soak -- --days 60 --seed 3     # all presets, one seed, reports + replay verdict
SOAK_SEEDS=12 cargo test -p replay --release --test soak survey -- --ignored --nocapture   # the tables below
SOAK_TRACE=1 cargo run -p replay --release --bin soak -- --preset toronto-annex --seed 1   # bot trace
```

A game hour is 360 ticks, so a 60-day season is about 216,000 active ticks (the inactive hours are skipped).
Species per preset: raccoon (Toronto), fox (London), brushtail possum (Melbourne), rat (New York), stone marten
(Berlin, Amsterdam). Seeds 1-12. "Day" is the in-game day number a run reached.

## Headline

* **No run panics, none sends a command the sim refuses, and every run replays hash-for-hash** (84 runs in the
  table below, plus the suite's own runs; the text form of a log round-trips too).
* **The bot does not survive a season on any real preset.** 72 of 72 preset runs end in death, median day 5-10
  (longest: London day 39, New York day 17). So the
  "complete" soak run for a preset ends by death, not at day 60, and the late-game pacing below could only be
  measured on the small test map, where the bot lives long enough. This is a bot limit and also a balance
  finding (dense real maps are very hard on a careful but unskilled player, see "Findings").
* **Late-game pacing is much faster than VISION** wherever the bot got there (test map): sabotage clears every
  household within one or two nights of the first, takeover starts on day 27-34, not in the last ten days.

## Measured pacing against VISION

Test map (200 m x 200 m, 6 households, raccoon), 12 seeds, 60-day season:

| VISION target | Measured |
|---|---|
| First real hour: lonely survival, hungry, scared, spotted, a den | first meal day 2 (2-6), den day 2 (2-6), first drink day 2, spotted day 4.5 (2-7), first trick day 3 (2-9) |
| Crew forms from roughly day 10-15 | first contact day 7 (7-9; `first_contact_day` is 7), three crew met by day 8 (7-14): **3-7 days earlier than VISION** |
| Mischief / raids from ~day 25 | first pitch day 12.5 (9-16, 4 of 12 seeds), first scheme success day 21.5 (17-26, 2 of 12): needs cred 10 and ten shares of food, so it is the bot's feeding pace that gates it, not days |
| Sabotage from ~day 40 | first sabotage day 30 (26-31, 3 of 12): **10 days earlier**. The bot starts sabotaging after its first raid success or on day 30, whichever is first (seed 9 had no raid, so day 30 is the bot's own gate); after that 47-80 sabotages within a day or two drive all 6 households out |
| Takeover in the last ~10 days | takeover started day 31 (27-34, 3 of 12 seeds): **a month early**; the other 9 seeds died first |
| Whole season 60 days | no seed outlived day 34 |
| Deaths | 9 of 12: captured (4), starved (3), thirst (1), exposure (1) |

Real presets (12 seeds each, outcome "Died" for all):

| Preset | Households | Day reached (min / median / max) | Cause of death | First capture (median day) | First contact | us/tick (bot + sim, release) |
|---|---|---|---|---|---|---|
| toronto-annex | 348 | 4 / 6 / 12 | captured 12 | 5.5 | none | 264 |
| london-hackney | 115 | 5 / 9.5 / 39 | captured 12 | 6 | 5 of 12 seeds, day 8 (7-10); 1 seed reached a raid (day 12) and sabotage (day 12-36) | 85 |
| melbourne-fitzroy | 611 | 4 / 5 / 7 | captured 12 | 5 | none | 417 |
| newyork-parkslope | 1011 | 3 / 5 / 17 | captured 11, illness 1 | 5 | none | 875 |
| berlin-prenzlauerberg | 28 | 4 / 5.5 / 7 | exposure 9, captured 3 | 6 | none | 1083 (the bot's own BFS dominates; sim alone ~30) |
| amsterdam-jordaan | 393 | 2 / 5 / 12 | thirst 6, captured 6 | 5 | none | 491 |

Before day 6 the early beats of `docs/pacing.md` do hold on the real maps: first drink day 2, first meal day 2
(5 of 12 in Melbourne), den day 2 (when found), spotted on day 1-3. What breaks is the second capture.

## Integration bugs found and fixed

1. **Simulation speed on real maps (found by the first Toronto run: 24 ms per tick, 1000 ticks took 24 s).**
   A season needs about 216,000 ticks, i.e. over 80 minutes for one Toronto run, and the 20 Hz game would
   already have dropped frames. Causes and fixes (all keep behaviour: routes are the same length, the state hash
   function is the only thing that changed values):
   * `find_path` tested every building on the map for every pair of visibility-graph nodes. It now gathers the
     obstacles near the search box once, rejects by bounding box, skips endpoint tests for nodes already known to
     be free, and runs A* instead of Dijkstra (`humans/nav.rs`; a unit test compares route length against the
     old algorithm on 600 random pairs).
   * `MapData::is_blocked` was a linear scan of all buildings and lakes, called several times per walker per
     tick. `MapData::build_index` adds an 8 m grid (called by `Sim::new`; a stale index is detected when the
     number of buildings or areas changes; `is_blocked_scan` is the reference and a test compares them on
     40,000 random points per preset).
   * The per-tick state hash mixed one byte at a time (a third of a tick in Berlin); whole words are mixed now.
   * Dog-walk leader lookup and window-light update were quadratic in households; now one pass.
   Result, sim only, idle player, release/optimised: Toronto 23.7 ms to 0.27 ms per tick, New York 49 ms to
   about 0.9 ms, Berlin 0.12 ms to 0.03 ms. A full Toronto season is about a minute now.
2. **Berlin and Amsterdam spawned the player in a sealed courtyard / pocket.** The spawn was the map centre.
   In Berlin that was a 344 m2 walled-in courtyard with no water or food within reach: every Berlin run died of
   thirst. In Amsterdam the centre was in a pocket cut off by canals (about 8% of the map). `mapgen` now moves
   the spawn to the nearest open ground inside the largest connected stretch (`open_ground_spawn`, only when the
   centre is not already in it; the Berlin and Amsterdam preview PNGs in `docs/maps` were regenerated). Test:
   the spawn of every preset reaches more than 20,000 m2.

## Findings not fixed (recorded for the next balance pass)

Bugs:

* ~~**Route failures storm.**~~ Fixed (R7-29). The cause was twofold: `find_path` only looked 20 m beyond the box
  spanned by its two ends, so any detour round a long block "failed", and each failed search is the slowest
  search. Routes that leave that box are now planned on a 1 m grid (150 m margin), walkers wait 5 s before
  searching again for a goal that moved after a failure, a chase with no route is called off, and a failure between two walled-off regions
  is cached as a (region, region) pair (`humans::Unreachable`), so later walkers skip the search and the event.
  The soak asserts at most 100 `RouteFailed` events per run on every preset (New York seed 1: 17).
* ~~**Sealed courtyards.**~~ Fixed (R7-29). `mapgen::passages::open_passages` runs after the fill: every walled-off
  patch with food in reach or 20 m2 of ground gets a 2.6 m gate cut through the building ring (with a footpath
  through it), or a footbridge over canals, until it joins the largest patch (the spawn's). Tests bound the
  unreachable food at 10% on every preset (it is 0 on all six). Buildings are cut, not deleted: the largest
  piece keeps the house, the rest become `Other` outbuildings.
* ~~**A chasing dog never gives up.**~~ Fixed (R7-29). A chase now ends after `CHASE_MAX` (30 s) even with the
  player in sight, the chaser searches, and cannot be provoked into chasing again for `CHASE_CALM` (30 s).
* **Capture rule is lethal on dense maps.** A second capture while badly hurt kills, and the player wakes in a
  bin near the same crowd, often within a minute of game time: 56 of 72 preset deaths are captures (the rest
  are exposure 9, thirst 6, illness 1). On the test map (6 households) 4 of 12 seeds still die captured. Same lever as `docs/pacing.md`:
  `capture.health_after`, or wake away from people and reset nearby minds.
* **Exposure deaths in Berlin (9 of 12)** (the player now gets `ExposureWarning` toasts at 35%, 15% and 0% warmth;
  the reachability fixes above target the cause) and thirst deaths in Amsterdam (6 of 12): in both the bot could not
  reach a den or water (its trace shows route after route abandoned as walled off). The cause was not
  diagnosed further; start with the reachability numbers above.

Balance:

* **No time gating on the late game.** Sabotage needs only that the player stands within 14 m of a home; each
  (household, scheme) has a one-hour cooldown, eight schemes, tolerance 100-140 per household. One determined night empties a
  6-household map. VISION expects sabotage around day 40 and takeover in the last ten days; from the first
  sabotage to the takeover took 1-3 days (test seed 8: raid and first sabotage day 26, takeover started day 27).
  Candidate levers: a minimum crew/cred for sabotage, a per-night limit, bigger tolerance, slower sweeps.
* **Crew forms early**: first contact day 7 and three crew by day 8 against VISION's day 10-15 (the bot walks
  to the nearest animal from day 6; a human player would take longer).
* **Cred is the bottleneck for schemes**: cred 10 for the first bin run needs about ten shares; the bot averaged
  day 12 for its first pitch and day 21 for its first success.

## Bot limits (so the numbers are read correctly)

The bot is a careful, unremarkable player: it keeps 12 m from people, 16 m from pets, runs from anyone who has
noticed it, eats at 0.45 hunger, lies low at its den during the evening rush and when badly hurt, and treats
unreachable goals by leaving them alone for 6,000 ticks. It does not use tricks on purpose, never relays calls,
and picks one scheme at a time. Its deaths are therefore an upper bound on how hostile the maps are only for
this style of play; the soak's job (panics, determinism, replay, speed, reachability) does not depend on it.

## Soak bot survival survey (R7-31: evade capture, drink, shelter)

Survey: 6 presets x seeds 1-6, 60-day season (`SOAK_SEEDS=6 cargo test -p replay --release --test soak survey -- --ignored --nocapture`).
The bot still uses only the public `Command` API (it reads the world, sends `Command`s through `Recorder::step`).
It keeps out of sight lines and light, drinks at thirst 0.5 (0.25 before bedtime), goes to a den early (further
dens earlier), and lies low in the evening rush. "Day" is the day the run ended on (61 = season complete).

| Preset | Days reached, seeds 1-6 | Median | Ends |
|---|---|---|---|
| toronto-annex | 61, 15, 61, 61, 10, 36 | **48.5** | 3 seasons completed, captured 2, illness 1 |
| london-hackney | 61, 28, 9, 33, 11, 15 | **21.5** | 1 season completed, captured 5 |
| melbourne-fitzroy | 61, 14, 21, 20, 41, 10 | **20.5** | 1 season completed, captured 4, thirst 1 |
| berlin-prenzlauerberg | 19, 9, 22, 22, 11, 9 | 15 | captured 2, thirst 2, exposure 2 |
| newyork-parkslope | 5, 6, 5, 7, 8, 5 | 5.5 | captured 5, illness 1 |
| amsterdam-jordaan | 5, 5, 8, 7, 6, 6 | 6 | thirst 4, captured 2 |

Toronto, London and Melbourne meet the target (median at least day 20). Melbourne's margin is thin (20.5) and the
run is deterministic, so it only moves if the sim, the maps or the bot change.

### Remaining early deaths and their map causes

* **New York (all 6 die by day 8, 5 by capture):** the densest map (1011 households). `RouteFailed` events run to
  1,700-8,800 per run in 5 of 6 seeds (walkers whose door, kerb or yard sits in a sealed pocket retry forever),
  and only 1 of 6 runs ever claimed a den (`den` milestone day 2 in seed 5 only): the bot sleeps in the open or
  in a household's reach, is found, and the second capture while hurt is fatal. Cause: **route failures plus no
  den site outside household reach** (64 of 2418 food sources are in sealed courtyards; the rest is wall-to-wall
  yards). First capture is day 4-7.
* **Amsterdam (thirst 4 of 6, by day 5-8):** first drink on day 2, then the bot cannot get a second drink. Cause:
  **water and food unreachable**: the spawn's open ground is cut off by canals (about 85% of food sources, 2311 of
  2735, are on other islands, and the canals themselves are not drinkable from the pocket's edge), so the nearest
  reachable water is a pet bowl in a household yard. No contact with crew in any seed (0 of 6).
* **Berlin (day 9-22):** two thirst deaths (days 9 and 19) and two exposure deaths (days 9 and 11, no captures at
  all) are **sealed courtyards** (706 of 1065 food sources unreachable) with water and warm dens outside the
  reachable patch; the two captured runs (day 22) lasted longest because they found a crew early (first contact
  day 7-10).
* **Toronto/London/Melbourne early deaths (days 9-15) are captures** near households with dogs in the evening rush
  and **route failures** in London (up to hundreds per run); Melbourne seed 4 died of thirst on day 20 when its
  only reachable source was a pet bowl.

These need map fixes (cut passages through sealed courtyards and canal pockets, place water outside them, keep
den sites away from households) and the capture-rule levers already listed above; the bot cannot walk through them.
