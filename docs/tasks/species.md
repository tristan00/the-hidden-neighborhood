# Species, regions and ecology data with loader

Real-ecology data for playable ground mammals and crew birds, with regional eligibility, loaded and validated by the sim.

## Spec

assets/data/species.ron and a sim species module that loads and validates it. Playable ground mammals with regional eligibility (raccoon, red fox, brown rat, Virginia opossum, common brushtail possum, stone marten, grey squirrel, others that fit). Crew-only birds (pigeon, crow, gull, magpie, Australian white ibis, common myna, sulphur-crested cockatoo...). Per species, from real ecology: active hours, diet, senses (sight, smell, hearing, night vision), size, speed, carry capacity, abilities (climb, dig, squeeze through gaps, swim, open lids, fly), shelter types it uses, how it deals with humans and pets, learnable plausible tricks, and how people regard it. A function lists eligible playable and crew species for a region code.

## Acceptance

- Data loads and validates in tests; every region code has at least two playable species
- docs/species.md briefly cites the ecological basis for each species
- The eligibility query is unit tested
