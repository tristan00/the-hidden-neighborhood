# Late-game sabotage and the final takeover that rewilds the neighbourhood

Late-game sabotage drives households out without harming anyone, leading to a final takeover that rewilds the neighbourhood.

## Spec

sim sabotage module plus ui/sabotage.rs. Sabotage schemes that make the place less liveable without harming anyone: gnaw garden lights or car wiring, nest in attics, undermine fences, block drains to flood gardens, spoil deliveries, constant night noise, dig up lawns. Each household has a tolerance; when it breaks they sell up and leave; empty homes overgrow and become dens and territory. Humans counter-escalate (pest-control sweeps, neighbourhood meeting). A final takeover scheme with the whole crew targets the last holdouts; success ends the run with the rewilded neighbourhood shown in an epilogue flyover. Nothing ever attacks humans or pets.

## Acceptance

- Tests: repeated sabotage drives a household out and its home becomes overgrown territory
- A scripted run can reach and win the takeover
- No action in data or code harms a human or pet
