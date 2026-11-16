# Crew animals, cred and trust, and calls that are communication not control

The player meets animals, earns cred and trust, and commands them only through calls that arrive late and work better with trust.

## Spec

sim crew and calls modules plus ui/calls.rs (call wheel). NPC animals of local species (mammals and birds) with their own needs, schedules and personalities. Neighbourhood cred and per-animal trust, earned by sharing, helping, keeping promises; lost by abandoning, being caught, bad splits. Call tiers unlocking with cred: signals (warning, come here, escape route), directed requests (send a trusted animal to a place to do a specific thing), relayed calls through the crew (birds relay far). Orders travel with delay by distance and relay, can be misheard, ignored or forgotten when the animal is distracted by food or threats; reliability scales with trust. No direct unit control anywhere.

## Acceptance

- Tests show the same order carried out more reliably and faster by a high-trust animal than a low-trust one
- Relayed calls reach animals out of earshot with added delay
- In the client the player can meet animals, gain trust and use each call tier
