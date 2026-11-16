# Humans and pets with routines, perception, memory and adaptive defences

Humans and pets follow routines, perceive, remember incidents and escalate defences consistently.

## Spec

sim humans module. Households assigned to homes with believable daily routines (work, school, bins out on collection night, dog walks, late smokers, BBQ, night-shift worker); dogs and cats with territories and their own senses. Perception: vision cones with light levels, hearing of noise events, pets' smell. Suspicion states (unaware, curious, searching, chasing) with readable tells. Memory of incidents per location and per species; defences adapt in escalating, consistent steps: bin bungee or brick, motion lights, fence mesh, closed pet doors, traps, pest control, clearing found dens. The same human always reacts the same way, which is where the comedy comes from. Client shows humans, pets and their reaction tells via ui/humans.rs.

## Acceptance

- Unit tests: a household follows its routine across days; a raided bin leads to a defence on that bin
- A headless test shows a human noticing the player in light but not in shadow at the same distance
- Defences and memories persist across days and are in the state hash
