# Survival loop: hunger, thirst, den, capture, ailments and death

The player animal must eat, drink and rest in a den; capture means waking hurt in the trash, and capture while badly hurt ends the run.

## Spec

sim survival module plus ui/survival.rs. Needs (hunger, thirst, fatigue, warmth) drain by species. Food sources match diet (bins, compost, pet bowls, bird feeders, fruit trees, gardens, dropped takeaway); water sources (puddles, ponds, pet bowls, drains). Rest is only safe in a den. Capture by humans, pets or pest control: the animal wakes days later in a bin, badly hurt; ailments (limp, mange, infection, poisoning, starvation) accumulate and slow recovery; meanwhile crew trust drifts down and human alertness rises. Capture while badly hurt kills and ends the run with a summary. Active-hours day loop with skip through rest and a den summary card. The season ends at day 60 with an outcome.

## Acceptance

- Tests: starvation and capture paths behave as specified; a second capture while badly hurt ends the run
- In the client a new player can find food and water, rest, and see needs, ailments and the day skip
- Season length and drain rates live in assets/data/tuning.ron
