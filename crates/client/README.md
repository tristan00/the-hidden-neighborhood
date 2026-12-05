# Game client

The 3D game. It draws a real place and lets you play the rules in [mechanics](../mechanics/README.md) by hand,
while an agent can drive the same game through the JSON API.

```
hidden_neighborhood                                  the start menu: search an address, city or coordinates, pick an animal; or continue a save
hidden_neighborhood --place latlon:LAT,LON [--size M] [--seed N] [--species NAME] [--residents N] [--api PORT]
hidden_neighborhood --load SAVE_NAME [--api PORT]
```

* The menu asks for a place, a map size (200 to 800 m, 600 m unless changed) and an animal. Drag the box or use the
  arrow keys (Shift: bigger steps). "Continue" lists the saves in `<data_dir>/saves`.
* While a game starts, the menu lists every step with its time and, until the map is drawn, every data source as
  waiting, loading, loaded, cached, unavailable or not needed. The menu fetches the map data; the game process builds
  the map once and reports each `sim::progress` phase through `boot.rs`. A failed start says what to try, offers
  another go, and leaves the details in `<data_dir>/logs`.
* `--api PORT` serves the mechanics API on `127.0.0.1:PORT` from inside the window. Requests act on the game you
  are looking at, alongside the keyboard.

## Playing

Every key and mouse button is rebindable (Settings, from the title or Esc; kept in `<data_dir>/settings.txt`).
`prefs.rs` lists the defaults.

F12 takes a screenshot and F10 starts or stops a video (30 fps MP4 without sound, Windows only), in the menus too. Both are
kept in `<data_dir>/captures`.

* **Time never stops outdoors.** Esc opens the menu while the world runs. Only the shelter menu (Tab at a den
  mouth or your own claimed den) freezes time; at your own squad's den it adds tasks, operations, the squad and
  the rivals you know of.
* **HUD**: goal and its distance, gauges (health, stamina, satiety, hydration), what you
  carry, the clock, how alert people are, and a key prompt for each thing you can do here (including `Drink` at nearby
  water sources).
* **The map** (M) shows only ground you have been near. Squads appear once you find their den, or once your squad's
  intelligence work does; your den, your claimed dens and your task's place are marked.
* Menus work with the mouse or with the arrows and Enter.

## How it is built

* `play.rs`: starts or loads a `mechanics::game::Game`, the HUD, the keys, the squad menu and the API port.
  Keys and menu rows send the same command words as the API.
* `devlevel.rs`: `DevWorld` holds the `Game` and steps it at 20 Hz. The player's body runs ahead at 60 Hz on the
  same inputs, sent as one `steer` per step, and takes the game's word at every step; in a game it stops while
  time is frozen.
* `devlevel/view.rs`: people (residents, pedestrians, shop staff, shoppers), pets, household cars, passing traffic
  (cars, buses, delivery vans, trams), garage doors and every squad animal, drawn from the game's state. Animals that
  arrive or die appear and disappear.
* `drainage.rs`: builds 3D surface curb/grate inlets, culvert portals, outfalls and pedestrian/road underpasses, plus
  an underground storm-drain chamber and pipe network mesh revealed via shader terrain excavation wells (`DRAIN_WELLS`)
  and a dynamic underground camera cutaway (`drain_cut` in `surface.wesl`).
* `season.rs`, `ground.rs`, `vernacular.rs`: read `MapData::is_arid()` (from NASA POWER climatology) to adapt ground
  tints, grass dry/arid colouring, puddles and regional architectural finishes.
* `boot.rs`: progress and a map preview passed from the starting game to the menu.
* `capture.rs`, `mp4.rs`: the screenshot and video keys and the notice they show; H.264 through Media Foundation.
* `controls.rs`: the one place keys and mouse become a `Controls` (wish direction, run, sneak, jump, look, zoom);
  it is empty while `Pointer::captured` is false.
* `engine/track.rs`: shows each animal between the sim's 60 Hz steps (`Driver::past`), and absorbs leaps, bumps and
  steps into a decaying offset so nothing is drawn jumping.
* `engine/gait.rs`: one `Motion` per animal. A stride clock picks walk, trot, gallop, sneak, balance, climb or swim
  from the rig's own legs; paws are planted in the world and lift and land on the clock; the two ends of the body
  ride on the paws. `creature/limb.rs` bends each leg to its paw, `engine/chain.rs` whips the tail,
  `engine/splash.rs` draws ripples, splashes and the shake after a swim. The 8 nearest animals probe the ground under
  every paw, the rest stand on a slope plane.
* `engine/lab.rs`: `--gaitlab OUT.csv` runs every species, condition and gait with no window, and times 60 animals.
  `tools/locomotion.py` runs it and the keyed scenes against the limits in the script.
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
hidden_neighborhood --sandbox --map NAME|--bbox S,W,N,E [--size M] [--species ID] [--at X,Y] [--heading DEG]
           [--hour H] [--cam third|first|free] [--cam-pitch DEG] [--cam-distance M] [--screenshot OUT.png] [--quit-after S]
           [--press S[-S]:KEY[+KEY...]] [--fps N] [--trace OUT.csv] [--animal NAME|SPECIES:BCS]
hidden_neighborhood --dev-level garden --place latlon:LAT,LON [--script NAME] [--headless]
```

* **The sandbox** drives one animal with the sim's controller and no rules. Tab and 1-9 switch animal, F is the
  free camera, G the reach view, F3 the detail overlay, F4 a mark.
* **Scripts**: `--script course`, `--script route --route "X,Y .."` and `--script explore`.
* **Collision**: `--collision OUT.tsv` (with `--sandbox --bbox`) builds the place, drives a rat, a raccoon and a badger
  at every kind of drawn object and compares their bodies with the drawn triangles (`collision.rs`); `--crowd MIN` plays
  the town and counts overlapping bodies. `tools/collision_audit.py PLACES.json OUT` runs the first over many places.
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
