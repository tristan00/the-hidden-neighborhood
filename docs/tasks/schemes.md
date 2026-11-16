# Schemes: pitch in the open world, heist execution, loot, caches and splits

Schemes are pitched to gathered animals and then run live in the open world as tense heists, with loot carried, cached and split.

## Spec

sim schemes and loot modules plus ui/schemes.rs. Scheme templates in assets/data/schemes.ron, from food raids (bin run, BBQ grab, pet-food heist, delivery van) to mischief (garden dig, porch pumpkins, pool party). The player gathers animals at a spot and pitches: target, roles, signal and escape route drawn on the overhead view; each animal accepts based on cred, trust, species and the loot. Execution happens live in the open world through calls; tension builds via human alertness, a heat indicator and stingers. Loot has weight and must be carried, cached (others can raid caches) and split; generous or greedy splits change trust.

## Acceptance

- Tests: a pitched raid with enough trust is carried out by NPCs following their roles; greedy splits lower trust
- Loot can be cached and an NPC raids an unguarded cache
- In the client a full bin-raid scheme can be pitched, run and split
