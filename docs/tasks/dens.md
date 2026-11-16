# Dens, shelter types, den improvement and spreading territory

Species claim realistic shelters, improve dens, lose them to humans, and the crew settling nearby spreads territory.

## Spec

sim dens module plus ui/dens.rs. Candidate den sites come from map features matched to species shelter types (under decks and sheds, attics and roof voids, drains, burrows under hedges, hollow trees, garages). Claiming and improving a den (bedding, food stash, second exit, hidden entrance) changes safety and rest quality. Humans find dens from noise, smell and droppings and clear them (blocking, one-way doors, pest control); the player must move. Crew animals settle in dens near the player's; owned dens make territory that spreads across blocks and shows on the overhead view.

## Acceptance

- Tests: a species only claims shelter types it really uses; a discovered den gets cleared by humans
- Territory grows as crew settle and is visible on the overhead map
- Den state is deterministic and in the state hash
