# Game client

The 3D game. It draws a real place and lets you play the rules in [mechanics](../mechanics/README.md) by hand,
while an agent can drive the same game through the JSON API.

```
urban_life                                  the start menu: pick a place and an animal, or continue a save
urban_life --place latlon:LAT,LON [--size M] [--seed N] [--species NAME] [--residents N] [--api PORT]
urban_life --load SAVE_NAME [--api PORT]
```

* The menu's "Main game" starts a game on the middle 600 m of the chosen box; "Continue a saved game" lists the
  saves in `<data_dir>/saves`.
* `--api PORT` serves the mechanics API on `127.0.0.1:PORT` from inside the window. Requests act on the game you
  are looking at, alongside the keyboard. `python tools/scenarios.py --attach --port PORT` runs the scenario suite
  against it.

## Playing

| Input | Does |
|---|---|
| mouse | look (the cursor is captured; Esc frees it, then click the ground or the map to walk there) |
| WASD, Shift, Ctrl or right button | move, run, sneak |
| Space or left button | jump |
| F | the thing to do here: join the squad whose headquarters this is, hand in your load, give a gift, eat or drink |
| R | carry off a portion of food (or bedding, on a gather task) |
| Tab | the squad menu; time is frozen while it is open |
| T | sleep through the day, once your active hours are over |
| H (hold) | let time pass while you sit in a shelter, where it is otherwise frozen |
| B, N | bite, claw the nearest animal in reach |
| G, Y | feed the nearest animal from your load, ask the nearest loner to join |
| 1 to 5 | orders to the nearest squad mate you have authority over: follow, stay, attack, decoy; 5 calls everyone out |
| F5, F9 | save, load ("quick") |
| wheel, C, M, F11 | zoom, camera, full map, fullscreen |

* **Top left**: your objective, with its distance. A ring on the ground and a dot on the minimap mark it.
* **Below it**: day and time, rank, cred, notoriety, how alert people are here, whose ground you are on.
* **Bottom**: health and needs, what you carry, what F and R would do now.
* **Indoors** the bottom panel adds the room you are in and how far the people at home have stirred; once you
  are seen it counts down the seconds you have to get out. R takes food from a pantry, bin or bowl within reach.
* **Top centre**: what just happened.
* **Squad menu** (Up, Down, Enter): your squad, its initiatives and who works for each, then every action the
  rules allow you right now: take or drop a task, join or lead an operation, give roles and start it, post tasks
  and plan operations for an initiative you lead, hand tasks out, set quotas, move and appoint animals, propose
  an alliance or absorption at another headquarters, leave. A row is only listed when `Play::check` accepts it.

## How it is built

* `play.rs`: starts or loads a `mechanics::game::Game`, the HUD, the keys, the squad menu and the API port.
  Keys and menu rows send the same command words as the API.
* `devlevel.rs`: `DevWorld` holds the `Game` and steps it at 20 Hz under the sandbox's 60 Hz body driver; in a
  game it skips steps while time is frozen.
* `devlevel/view.rs`: people, pets, cars, garage doors and every squad animal, drawn from the game's state.
  Animals that arrive or die appear and disappear.
* `sandbox.rs`, `engine/`, `lighting.rs`, `world_mesh.rs`, ...: the world, the camera and the animal models.
* `indoor.rs`, `indoor/furniture.rs`: the inside of the building you are in, as one mesh for all its levels:
  floors and ceilings (cut at stairwells), walls, skirting, door casings and leaves, windows you can see out of
  with curtains or blinds, stairs with handrails, a model for every furniture kind, rugs, pictures, plants and
  ceiling lamps. An open outside door stands open, inside and out, and an open window has its lower sash
  raised; a shut door is drawn shut. Floor and wall finishes go by room kind and vary per house
  (`surface.wesl`: floorboards, carpet, ceramic). Indoor surfaces are lit in the shader from a list of lamps: a
  lamp lights its own room and spills through open doorways, never through a partition, and the sun does not
  reach them. The mesh is built once when you enter (3 to 4 ms for a large house); changing floor or dusk only
  rewrites the lamp list. People at home are drawn on the floor they are on: sleepers on a bed, the others
  standing in their room. Partition walls stop the third-person camera (`drive::solids_over`).

## The sandbox and dev levels

```
urban_life --sandbox --map NAME|--bbox S,W,N,E [--size M] [--species ID] [--at X,Y] [--heading DEG]
           [--hour H] [--cam third|first|free] [--cam-pitch DEG] [--cam-distance M] [--screenshot OUT.png] [--quit-after S]
urban_life --dev-level garden --place latlon:LAT,LON [--script NAME] [--headless]
```

* **The sandbox** drives one animal with the sim's controller and no rules. Tab and 1-9 switch animal, F is the
  free camera, G the reach view, F3 the detail overlay, F4 a mark.
* **Scripts**: `--script course`, `--script route --route "X,Y .."` and `--script explore`.
* **Dev levels** run the requirement scripts (sneak-behind, eat-front, decoy) on a real place. On the test place
  sneak-behind passes; eat-front and decoy fail: they were written for a gardener alone in the garden, and the
  household drawn there has a second person out pottering, who spots the animal before the script's moment.
* **Marks** (`marks.rs`): F4 writes a block to `<data_dir>/marks/marks.md` with the position, the surface, the
  lot and what is around, and a screenshot. `mapgen probe AREA.json X,Y` explains a spot.

## Not there yet

* Sound: the old event-driven audio went with the old game mode.
* Territory is shown as text (whose ground you stand on); the API's `territory` has the full map.
* Rewilded homes change the rules (food, water, a lookout post) but are not yet drawn differently.
* Fights have no attack animation; hits and misses are reported in text.
* Indoors: people and your animal are still lit by engine lights, limited to the lamps of your room and the rooms
  joined to it by an open doorway. Pets at home use the people's placement and have not been seen in a
  screenshot. When anyone in a house is asleep its bedroom ceiling lights are off.
