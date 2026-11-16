# Survival loop

Implements `docs/tasks/survival.md`: `crates/sim/src/survival.rs`, `crates/sim/src/tuning.rs`,
`assets/data/tuning.ron`, `crates/client/src/ui/survival.rs`.

## Needs

Hunger, thirst and fatigue run 0 (fine) to 1 (worst); warmth runs 1 (warm) to 0 (freezing); health 1 to 0 (dead).
Everything per game hour (360 ticks, 18 real seconds), scaled per species (`species:` list in `tuning.ron`; every
playable species must be listed). Standing still in a den drains hunger and thirst at `rest_drain_factor`.

| need | awake | reaches damage at | damage per hour |
|---|---|---|---|
| hunger | +0.035 | 0.9 (starving: Starvation ailment, slower) | 0.04 |
| thirst | +0.05 | 0.9 | 0.08 |
| fatigue | +0.04 (x2 running) | 1.0; at 0.85 you cannot run | 0.02 |
| warmth | -0.03 (x1.5 with mange) | 0.0 | 0.03 |

Death cause priority: thirst, starvation, cold, exhaustion, illness. Starvation clears when hunger falls below 0.5.

## Food and water

`F` in the client sends `Command::Interact`. Sources come from the map and the households:

* Food (by diet item, checked against the species' `diet` in `species.ron`): bins and dumpsters (scraps), fruit trees
  (fruit), gardens = yards (vegetation, fruit, invertebrates, seeds, grain), pet bowls at the door of every household
  with a pet (pet food), dropped takeaway at benches (scraps). Each has stock that regrows by 1 per day.
* Water: ponds, drains (unlimited), puddles (random spots, stock 2), pet bowls.
* Failed use is journaled as `UseFailed`: nothing near, food not in your diet, picked clean, not hungry or thirsty.
* Raiding a bin or dumpster is noise (6 m) humans can hear; scavenged food and drain or puddle water carry a 6%
  chance of Poisoning.
* Not modelled yet (the map has no such features): compost heaps, bird feeders, rain-made puddles.

## Rest and dens

* Standing still in a den recovers fatigue and warmth and heals at half rate. `Enter` (outside active hours) sleeps to
  the next active hours: in a den that is full rest and healing; in the open it restores fatigue at 40%, never heals,
  loses warmth and each hour has a 4% chance of being found and captured.
* A "den" is a spot the species really uses (`species.ron` shelters): sheds, garages, house decks, drains, trees, hedges
  at yard edges, burrows at park edges. This is a stand-in until the dens module adds claiming; swap `den_at`.
* Healing per sleeping hour is `rest_heal_per_hour / (1 + number of ailments)`, and only with hunger and thirst
  below the damage thresholds. Ailments are cured by den rest time (poisoning also wears off awake).
* After sleeping the sim journals `Rested(RestSummary)`; the client shows it as the den summary card.

## Capture, ailments, death

* Triggers: a human reaching the player (`PlayerCaught` from `sim::humans`), a chasing pet within 1.3 m,
  sleeping in the open, and `survival::capture_player(.., PestControl)` for other modules.
* Health at or above `badly_hurt_below` (0.4): the animal wakes 2-4 days later (RNG) at the start of the next active
  hours in the nearest bin or dumpster, health 0.3 (badly hurt), hunger and thirst capped at 0.65, with 1-2 new
  ailments (limp, mange, infection, poisoning; Starvation if it was starving). Crew trust falls 0.04 per day lost
  (`SurvivalState::crew_trust`) and `HumansState::vigilance` rises 0.25 (max 1.5): humans notice faster and react more
  to noise.
* Health below 0.4 when captured: death. The run ends with a `RunSummary` (`RunEnded`), `step` returns `RunOver`.
* Limp rules out running and slows (x0.7); starvation slows (x0.85); mange doubles heat loss; infection and
  poisoning drain health.

## Season

The season ends once `season_days` (60) days are complete: when the clock rolls to day 61 the run ends with
`SeasonComplete` and day 60 in the summary. A capture that carries the clock past the end also ends it.

## Client

`ui/survival.rs`: needs bars (Fed, Watered, Rested, Warm, Health; green to red, with a word when it is bad), ailment
list with notes, den status, "Night N of 60", the nearest food and water with distance and compass direction, green and
blue glints floating over edible food and drinkable water within 38 m, the `F  eat from the bin` prompt, short toasts
for what just happened, and cards for the den summary, capture and the end of the run. `F` eats or drinks; `Enter`
sleeps (the existing HUD prompt appears outside active hours).

## Balance notes

A night of active hours drains about 0.35 hunger and 0.5 thirst, so the player needs a drink or two and a meal or two
each night. A fully starved raccoon dies about 25 game hours (7.5 real minutes) after starvation begins. These
numbers are first guesses: the season-soak task should record measured pacing in `docs/balance.md`.
