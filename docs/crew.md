# Crew animals, cred and trust (sim `crew`, client `ui/crew.rs`)

Every species living in the map's region (`species.ron`, mammals and birds) has two individuals. Each has a
home in a shelter type its species uses, sleeps there outside the species' active hours, forages at places
that offer something in its diet, gets hungry faster the smaller it is, and runs home from people (by species
stance and personality) and from dogs it fears. Nobody is player-controlled.

Meet an animal by coming within 5 m while it is awake (3 m if asleep). Then:

| Cause | Trust (animal) | Cred (neighbourhood, 0..100) |
|---|---|---|
| `G` share food with a not-very-hungry animal | up a little | up a little |
| `G` feed a hungry animal (hunger >= 0.6) | up more | up more |
| `P` promise, then bring food by the due day | up | up |
| promise not kept in 2 days | down | down |
| away from a trusting animal for 2-5 days (patience) | down, once per lapse | down |
| captured | down for every met animal (skittish ones more) | down |
| bad loot split (`CrewState::split_loot`) | down (greedy ones more) | down |
| fair split | up a little | up |

All constants are at the top of `crates/sim/src/crew.rs`. Failures (`ShareFailed`) are journaled with a reason.
`CredTier::of(cred)` gives the tier the `calls` module unlocks call types with. Other modules call
`CrewState::help` (a favour done for an animal) and `CrewState::split_loot` (dividing scheme loot).
