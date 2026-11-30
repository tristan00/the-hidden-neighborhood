# mechanics

The game rules. `Play` wraps the low-level `sim::Sim`: every body still moves by the sim's body rules and every
person still carries out the map generation's plan. This crate adds the animals, their squads and everything the
player can do. `Game` wraps a `Play` with queued actions, navigation and saves; the 3D client and the JSON API
both drive a `Game`, so they share all rules and validation.

## The game in one page

* You are one wild animal, spawned at night on public ground somewhere random, in no squad.
* **Survive**: hunger, thirst, fatigue, warmth, health and ailments (`survival.rs`). Eat and drink at sources,
  rest in a shelter. Capture, or collapse, means waking days later in the rubbish, hurt; a badly hurt animal
  that is captured again, starves or is mauled dies, and that ends the game.
* **Squads** (`squad.rs`): 3 to 8 per map, each one species, 4 to 6 animals, with a headquarters on public ground
  beside a shelter its species uses. A few loners belong to nobody. Stand at a headquarters and join; any species
  may join any squad.
* **Initiatives**: food, intelligence, resource, sabotage, territory, diplomacy. Every squad runs food; the
  rest come in an order that differs per squad, one more for each member beyond the first. Each has one leader, a
  quota of open tasks and the animals allocated to it.
* **Tasks**: one animal, one place, one objective. Taken and handed in at headquarters.
* **Operations** (`ops.rs`, `assets/data/operations.ron`): several animals with roles (raider, lookout, carrier,
  distraction) and one or more sequenced steps, aimed at a place a rival holds or at one target kind
  (`ops::Target`): a household thing (trash can, barbecue, pet bowl, compost heap, dumpster, raised bed, garden
  furniture, washing line; the street bins, compost and dumpsters no household owns count too), a deck or a
  bench. The six-animal catering delivery is laid out on a deck. Animals with a role stay at their post until
  the haul starts.
* **Standing**: cred, experience per initiative, skills and attributes (`profile.rs`), the same for every animal.
  20 cred and 3 finished jobs in a domain let you lead its operations; 40 cred and 6 jobs let you take an
  initiative from a leader with less cred; 70 cred and at least the leader's let you take the squad.
* **Territory** (`territory.rs`), **diplomacy** (`diplomacy.rs`), **combat** (`combat.rs`), **human attention**
  (`awareness.rs`) and **rewilding** (`sabotage.rs`) are described below.
* Time is one to one with real time (20 ticks a second). It freezes only while the shelter menu is open at a den
  mouth or a claimed den; sleeping through the day advances it.
* **Discovery**: `SquadsState::known` holds the squads the player has found, by coming within 12 m of a den or
  through a finished intelligence task of its own squad.

## Play (`lib.rs`)

```rust
let mut play = Play::new(SimConfig { seed, species }, map, plan)?;
play.check(&Command::Join)?;
let hash = play.step(&[Command::Move { x: 1000, y: 0, gait: Gait::Run }, Command::Interact])?;
```

* `check` is the one validation every command passes, in the client, the API and `step`.
* A tick takes any number of movement commands the sim accepts, one `Interact`, one `Call` and one other action.
* Hard rules, as in the sim: seeded `Rng`s only, ordered collections, every state field hashed. `state_hash`
  covers the sim and every module.

### Commands (`command.rs`)

The words are the log format, the API's `act` vocabulary and what the client's menu sends.

| Words | Does | Needs |
|---|---|---|
| `move X Y GAIT`, `steer` and three of `X Y GAIT FLAGS` (`j` jump, `h` held, `-` neither), `jump`, `eat T`, `stop_eating`, `job KIND T`, `knock T`, `chatter`, `skip` | the sim's own commands | |
| `use` | eat or drink at a source; else eat what you carry or from the stash | hungry or thirsty |
| `collect` | take a portion of food (or bedding, on a gather task) into your carry | room to carry |
| `deposit` | hand in what you carry | at your headquarters |
| `join`, `leave` | squad membership | at a headquarters to join |
| `task ID`, `drop` | take or drop a task | at headquarters to take |
| `join_op ID`, `lead_op ID` | take a role in, or the lead of, a planned operation | at headquarters; cred to lead |
| `role WHO ROLE\|-`, `start_op`, `delegate WHO`, `invite SQUAD`, `cancel_op ID` | run an operation you lead | |
| `post_op TEMPLATE X Y` | plan an operation near a point (decimetres) | you run its initiative |
| `post DOMAIN X Y`, `assign TASK WHO`, `cancel TASK` | create, hand out and cancel tasks | you run the initiative |
| `lead_initiative DOMAIN`, `relinquish`, `lead_squad` | claim or give up leadership | standing, at headquarters |
| `quota DOMAIN N`, `allocate WHO DOMAIN`, `appoint DOMAIN WHO` | squad leader: create (N>0), prioritise or disband (N=0) initiatives, move manpower, appoint leaders | squad leader |
| `call KIND WHO\|- X Y` | `warn`, `come`, `escape`; `follow`, `stay`, `decoy`, `attack`, `send-scout`, `send-forage` | authority over the animal |
| `bite WHO`, `claw WHO` | attack an animal in reach | cooldown |
| `feed WHO`, `recruit WHO` | share carried food; ask a loner to join | beside the animal |
| `gift`, `propose alliance\|merge SQUAD` | diplomacy | at the other headquarters |
| `sabotage KIND HOUSEHOLD` | wear a household down | in reach, unwatched |

### Step order (part of the determinism contract)

1. Refuse every step once the run has ended. Check all commands.
2. Survival sets the gait the body allows; ailments and load scale the move. A loaded animal is louder.
3. The action, then `use`, then the call.
4. `step_survival`, knacks, `step_crew`, `step_calls`, `step_squads` (planning, NPC jobs, the player's task),
   `step_ops`, `step_combat`, `step_sabotage` (and rewilding), `step_tricks`, `step_awareness`.
5. `Sim::step`: the people, every body's move, the clock.
6. Merge the sim's events, sleep a skipped day, resolve captures, `step_dens`.

## Modules

### Animals (`crew.rs`) and standing (`profile.rs`)

* Each animal has a species, a home, hunger, health, a `Profile` and maybe a squad. Awake, it forages or wanders;
  asleep, it goes home. It flees people and feared dogs. The player has the same `Profile`.
* **Attributes** (strength, agility, senses, nerve) start at 0.3 to 0.7 and grow slowly with the skills that use
  them. **Skills** (foraging, stealth, scouting, sabotage, hauling, leadership, fighting) grow with use.
* What they change: carry capacity and load speed (strength, hauling), noise (stealth), watch time (scouting),
  sabotage noise, operation heat (the leader's leadership), nerve under heat and in a fight, damage and dodging.
* **Carry**: a species-set weight, one cargo kind at a time (food or bedding). A full load slows you by up to a
  third and makes noise as you move.
* **Movement**: NPC animals path on the people's walk grid. One that makes no progress for 8 seconds hops to its
  next waypoint, or to its goal if that is within 25 m. This stands in for squeezing and climbing.

### Squads, tasks and leadership (`squad.rs`, `lead.rs`)

* **Tasks**: forage (carry food from a source to the stash), observe (watch a household unnoticed; it becomes
  scouted), sabotage (one act at a scouted household), gather (carry bedding home), watch (hold a lookout post),
  claim (stand at a rival's food source), envoy (carry a gift of food to another squad), recruit (win a loner).
* **Indoor tasks** (`indoors.rs`), worth double and given only to members with 10 cred. They are a chain:
  observe a household from outside (it becomes scouted), survey it (get inside, see three rooms and leave
  unseen; it becomes mapped), then either the larder (take food from its kitchen and bring it to the stash) or a
  ransack (the ninth sabotage act, done from inside the kitchen; it wakes the house and completes when you are
  out). They are only offered for homes your species can get into and out of through a real opening.
* Scouting feeds the rest: sabotage tasks and household operations only target scouted households.
* NPC leaders top their initiative up to its quota every minute and plan an operation every 15 minutes or so.
  Tasks and planned operations expire at noon. NPC members take a task from their own initiative first.
* **Stash**: food and bedding at headquarters. Members eat there; eating 2 kg more than you brought costs cred.
  Bedding raises rest quality at headquarters, where every member may rest whatever its species.
* **Rewards**: up to 3 cred and a job's experience per task (a fifth of that for one on the doorstep, half
  again for one 75 m out), 4 per operation, 4 more to its leader; a blown operation costs 1.
* **Relationships**: a bond between any two animals. Feeding raises it, attacking lowers it, a shared operation
  raises it for everyone in it. A bond with the leader steadies an animal's nerve; a bond with a loner (and a
  full stash, and cred) decides whether it lets itself be recruited.
* **Daily review**: an NPC with 70 cred and 10 more than the leader takes the squad; an eligible NPC with 10
  more cred takes an initiative. This applies to a squad or initiative the player leads too. A hungry member of a
  squad with an empty stash deserts. New loners drift in at the map edge.
* **Authority**: you may give orders to a squad mate you outrank, or to anyone in an operation you lead.

### Operations (`ops.rs`)

* A planned operation gathers at headquarters (`my_post` is headquarters until it starts). Its leader assigns
  roles a species can fill and starts it; an NPC leader does so a minute after posting, once it is awake.
  Everyone heads to a post; the time allowed grows with the distance.
* Each step needs its role in place. Heat rises with people and dogs near the target, faster without a lookout,
  slower with a distraction or a skilled leader. Animals bail when heat passes their nerve; heat 1 blows it.
* When the lookout raises the alarm an NPC leader pulls out with what is done; a player leader decides (`escape`).
* Carriers (or raiders) haul what they can carry home; the stash gets it. A player part carries its own share.
* Sabotage operations wear the household down. Territory operations take a place a rival holds, and sour
  relations with it as soon as work starts.
* **Joint operations**: an allied squad's animals may take roles; the haul is split by head, and success raises
  relations.

### Territory (`territory.rs`)

* **Lookout posts**: one tall tree or lamp per 60 m cell, plus fully rewilded homes. A squad holds a post or a
  food source by using it; holds lapse after 2 days.
* **Influence** per 30 m cell: headquarters 3, outposts and held posts 2, held sources 1, each member present
  0.5, fading with distance. The squad with most holds the cell; its margin over the next is its grip.
* There are no borders. On ground a hostile squad holds, its awake animals confront intruders they notice.
  Sneaking, stealth and squad mates near you shrink the distance at which they do.

### Diplomacy (`diplomacy.rs`)

* Relations between two squads run from -1 to 1 and drift to 0. Neighbours within 120 m sour slowly. Gifts,
  joint operations, taken places, attacks and killings move them. At -0.3 a squad is hostile.
* **Alliance**: relations 0.5 and at least half the other's strength. **Absorption**: an ally, relations 0.8,
  1.5 times its strength; its animals, stash and holds join yours and its headquarters becomes an outpost.
  Strength is members, plus stash over 5, plus cred over 100.
* The player proposes at the other headquarters as squad leader. NPC squads with a diplomacy initiative propose
  by the same terms each day, and never absorb a squad the player leads.

### Combat (`combat.rs`)

* `bite` (slow, heavy, may leave a limp or infection) and `claw` (quick, light) reach 1.8 m. Damage scales with
  relative mass, strength and fighting skill; agility dodges.
* An attacked animal fights back or, once its health is below what its nerve bears, runs home. Squad mates within
  15 m join in. NPCs spare an animal that flees or is nearly dead, so most fights end in a rout; death comes from
  a heavy blow on a weakened animal.
* Attacking another squad's animal sours relations; killing one sours them more; attacking a squad mate costs
  cred. A dead NPC is gone for good. A mauled player dies like any other death: game over.
* An operation leader's `attack` order sends a squad mate at the nearest outsider.

### Human attention (`awareness.rs`)

* **Awareness** per 40 m cell rises when people are alerted, find damage or add defences, whoever caused it, and
  fades by a fifth a day. **Notoriety** per animal rises when it is seen or recorded and fades by a tenth a day.
* Awareness where you stand plus half your notoriety is how sharp people are towards you.
* At 0.5 a household fits a **camera**: animals near its door are recorded. At 0.6 notoriety people **search**
  for you that day. At 0.8 a cell gets **animal control** by day: animals out in it are hurt and sent home, and
  the player may be captured.

### Indoors (`indoors.rs`)

* A house is entered through its real openings (cat flap, open door or window, gaps and vents by body size); a
  closed inner door stops anything that cannot fit under it. `SquadsState::ways` holds, per household, the rooms
  the player's species can reach from outside through doors, worked out when you join a squad.
* **Food stashes** (pantry 3 kg, feed sacks 2, kitchen bin 0.75, worktop and pet food 0.5; a fridge stays shut)
  are taken with `collect` from 1.3 m, up to what you can carry; they refill each day.
* **People at home** hear you: walking adds to their stir, running five times as much, sneaking nothing; three
  times as fast when someone is up. At full stir, or when someone awake on your floor has a line of sight to you
  within 8 m (through open doorways, never through a wall or a shut door), you are seen: the area's awareness and
  your notoriety rise, a survey there fails, and you have 20 s to get out before you are caught (the usual
  capture, which fails any indoor task). An empty house is safe, and so is a crawlspace, basement or attic: only
  an animal on a lived-in storey is heard or seen.
* A body cannot pass a house wall or a shut door by jumping at it; an animal gets in by walking through an
  opening it fits or by climbing the wall to one within reach (`sim::motion::body`). A hop only catches a ledge
  when the way to it is clear at the ledge's own height, and a body under a floor (in a crawlspace, under a
  shed) cannot step up through it (`Interior::floors_at`).

### Sabotage and rewilding (`sabotage.rs`)

* Each home has a tolerance; nine sabotage acts wear it down; sweeps and street meetings push back. At 0 the
  household moves out with its pets and the home becomes a shelter. Nothing here harms a person or pet.
* An empty home **rewilds** at 2, 5 and 8 days: its garden stock grows, then a fruiting patch and a puddle
  appear, then the house becomes a lookout post and the area's awareness clears.
* NPC squads sabotage a household at most once a day.

### Survival, dens, calls, tricks

Unchanged in substance: `survival.rs` (needs, ailments, sources, sleep, capture), `dens.rs` (claiming and
improving a den, discovery by its household), `calls.rs` (signals and orders, the decoy), `tricks.rs` (unlocks
learned by doing or watching).

## Game (`game.rs`) and the JSON API (`api.rs`)

`Game::start(GameSpec { place, size_m, seed, species, residents })` builds the level, puts the player on random
public ground and records every step. `act(words)` queues a command after checking it. `goto X Y GAIT` walks
an animal's route outdoors (`sim::motion::Paths`: half-metre cells, through fence gaps and openings the body
fits, over fences it can climb, keeping a metre clear of drainpipes and trunks the body would otherwise mount
and of every way into a building the animal fits);
`goto X Y GAIT LEVEL` also takes the way in and the doors and stairs to a point inside a building
(`sim::motion::indoors::route`, preferring low entries, coming at the entry square-on from 1.2 m out and
leaving the same way). It reports `arrived` or `blocked`; `go DX DY GAIT`
steers by hand and `stop` ends either.

`serve [PORT]` (default 7878) and the client's `--api PORT` both speak one JSON object per line:

| `cmd` | Fields | Returns |
|---|---|---|
| `start` | `place`, `size`, `seed`, `species`, `residents` | the first observation (headless only) |
| `load` | `name` | starts from a save on disk by replaying it (headless only) |
| `reset`, `pause`, `resume` | | |
| `act` | `do`: command words, or `goto`/`go`/`stop`/`rest` | an error if the rules refuse it |
| `check` | `do` | whether it would be allowed, or why not |
| `step` | `ticks`, `until: "arrived"` | new events, tick, nav state, `over` |
| `observe` | | what the player can know: itself, objective, what is within 45 m, task, operation, and `indoors` (room, people home and awake, stir, time left once seen, stashes on this floor) |
| `squad`, `territory`, `templates`, `events` (`since`) | | the squad menu, the influence map, operation kinds, the journal |
| `save`, `restore` | `name` | a snapshot in memory and a replayable log on disk |
| `debug` | | everything: all squads and animals, sources, targets, homes (with the ways in, rooms and stashes your species can reach), cameras, state hash |
| `stage` | `do`: `teleport X Y`, `cred N`, `xp D N`, `need hunger V`, `relation A B V`, `skip HOURS`, `evict H`, ... | sets up a scenario; a staged game saves to memory only |

`replay SAVE` rebuilds a save from its log and checks every tick's hash.

## Checks

* `python tools/scenarios.py` starts `serve` and plays 29 scenarios through the API: survival, walking, joining
  and foraging, every task kind, the indoor tasks walked from headquarters (a larder raid, a survey by the cat
  flap and one by an open window, a kitchen ransack, being caught), leading and joining operations (the
  six-animal one, a dumpster dive on a map that has dumpsters, compost and bench), initiative and squad
  leadership, alliance and absorption, a joint operation, hostile ground, combat, death, cameras and animal
  control, rewilding, save and restore, and NPC squads left to themselves. `--attach --port N` runs them against
  a running client; it stops with an error if the port is not answering.
* `python tools/scenarios.py full_progression` plays one unstaged game from spawn to squad leader. On the test
  map it finishes on seeds 3, 5 and 7 (107,460, 112,300 and 513,220 ticks). On seed 11 it becomes squad leader
  unhurt but neither operation it leads comes off in 600,000 ticks: its rats lose their nerve and bail.
* `cargo run -p mechanics --release --bin mechanics -- AREA.json...` (`tasks.rs`): stealth against the people's
  senses, the mischief tasks, errands, sabotage, a player-led bin run, a trick.
* `cargo run -p mechanics --release --bin reach -- AREA.json...`: every garden and house reached by some animal.

## Decisions made without asking

* Headquarters stand on public ground next to the shelter, so a player on foot can always reach them.
* `goto` plans on a grid built once per game; something that appears later (a parked car) is not on it, and
  `goto` then sidesteps, replans and in the end reports `blocked`.
* NPC bodies that cannot get through hop forward, as described above.
* Indoor tasks need an entry you can also leave by (a hop or a climb up to it, and a way back up from the floor
  inside): on the test map, of 29 homes, an opossum has 11, a raccoon 15 and a rat 16, mostly open windows; two
  have a cat flap. The scenarios go in by a cat flap and by an open window.
* The unattended agent does not take indoor tasks: it has no judgement about who is home.
* A map only offers the operations it has targets for: a block of houses with no park has no bench, and only
  shops and flats have dumpsters.
* Leading the squad or an initiative can be lost to an NPC with more standing.
* Saves on disk are the action log; loading replays it, which is slow for long games.
* The player is one of the 11 mammals. Birds form squads but cannot be played: the sim has no flying player.
