# The pinned fox ("too smooth to grip") and the camera at the Guelph glass walls

Two spots on the offline Guelph fixture (the 800 m box centred on the city, `fixtures/city`), map metres
**(364, 430)** and **(343, 461)**, each stand about half a metre from a glass-walled building (5-7 m high, so a
smooth wall: a fox cannot climb it). There the fox used to stand still with the red "too smooth to grip" line on
the HUD and the camera's view was bad. Both are fixed.

## The pin: cause

There were two causes. The first fix dealt with only one of them.

**1. Sliding one map axis at a time (fixed first).** `traverse::body::ground_step` tried the step as asked. If a
wall blocked it, the step slid along one map axis at a time (`slide_x`, then `slide_y`). The Guelph walls are
diagonal: the wall at (364, 430) runs at 124 degrees. Pushed at such a wall, both axis components point partly into
it, so neither slide moves. A push within a hair of an axis was worse: west is `cos 180 = -1`, `sin 180 = -8.7e-8`.
The nanometre slide along the other axis "succeeded", which ended the search. Before that fix, a 4 s push moved
the fox 0.6 m west from (364, 430), 0.8 m south, 0.6 m west from (343, 461), and 0.4-0.6 m at 250 degrees.
`ground_step` now turns a blocked step away from the push, 5 degrees at a time and up to 85 degrees each way, and
takes the first free turn, scaled by the cosine of the turn.

**2. A push at or near right angles to a wall (the pin the review found).** The bearing sweep at 5 degree steps
(10 s each, metres from the spot) after fix 1:

| spot | bearings left under 5 m | worst |
|---|---|---|
| (364, 430) | 200-230 | 0.49 m at 210 and 215 |
| (343, 461) | 195-230 | 0.39 m at 225 and 230, 0.63 m at 215 and 220 |

The main wall at (343, 461), from (346.6, 454.8) to (342.9, 460.6), runs at 123 degrees, so its right angle is at
213 degrees. A second wall meets it there: the corner of building 195 has a 0.7 m jog, (342.9, 460.6) to
(342.4, 461.1), at 137 degrees. Building 426 then carries on at 126 degrees. The jog faces 227 degrees, and the fox
pushed at 215-230 ends up flush against it, 0.24 m from the corner. Both ways out along the jog, 137 and 317
degrees, are 88-92 degrees from a 225 degree push. That is beyond the 85 degree search, so the fox stopped dead at
(342.72, 460.73). At (364, 430) the fox stops in the same way at (363.58, 429.75), where the main wall's right
angle is 214 degrees.

So the old claim that "only a push exactly at right angles to a wall stops the animal" was wrong. The animal crawls
along a wall at the share of the push that points along it, `sin` of the angle off the wall's right angle. Within
about 12 degrees of that angle the crawl is under 20 % of its speed, which `Driver::tick` counts as stalled, so it
auto-mounts (`MOUNT_AFTER_S`). The glass refuses the climb, the animal stays stalled, and the climb is tried and
refused again every 1.5 s: "too smooth to grip", 6-7 times in 10 s. Between about 12 and 25 degrees off, it crawled
at 20-40 % of its speed: never stalled, but still not 5 m from the spot in 10 s.

## The pin: fix

The cause is in the controller, so the fix is there too (`drive::Driver::tick`): **a wall the animal cannot get
past turns it along the wall.**

- A stalled push still tries the climb first, so a wall the animal can climb is climbed
  (`fox_pushed_at_a_rough_wall_climbs_it`).
- If the climb is refused, or there is nothing to climb, the animal turns along the wall. It also turns along it
  when a wall holds it under half its speed for 0.3 s, which is longer than the 0.12 s before a climb is tried.
- It turns to the side with the smaller free turn (`Driver::free_turn`: 5 degree steps up to 170 degrees, each
  checked by `traverse::can_step_to` at 5, 10 and 15 cm) and keeps the speed asked for.
- It keeps that side, and finds the smallest free turn again every tick, so it follows corners and jogs. It stops
  when the push changes by more than 20 degrees, the animal leaves the ground, or the free turn drops under 12
  degrees (the wall is no longer in the way).
- An animal boxed in on both sides stays where it is.

The refusal is now logged at most once per push.

Tests:

- `drive::guelph::fox_leaves_both_spots_at_every_bearing`: every bearing 1 degree apart, 720 pushes from the two
  spots. Each one is 5 m away within 10 s and has at most one refused climb.
- `fox_pushed_at_a_diagonal_wall_slides_along_it`: the axis-push case from fix 1.
- `fox_pushed_at_a_rough_wall_climbs_it`.

## The camera

The camera was pulled in along its line to the animal and then lifted over the roof, which at these spots put
it a metre or so from the fox, looking steeply down at a roof or a wall. It now turns round the animal to the
nearest side with an open view (`drive::clear_camera`), stays 20 cm from any wall, eases by turning round the
animal rather than cutting through it (`drive::ease_offset`), and the audit counts frames within 10 cm of a wall
as well as frames inside one.

## The check

`tools/check_probe.ps1` (about 90 s budget, offline) runs `--script probe` on the Guelph fixture:

    pest_heist --sandbox --bbox 43.542460,-80.254290,43.549650,-80.244365 --cache-dir fixtures/city         --animal Ember --script probe --spot 364,430@180/205/212/220 --spot 343,461@180/215/225/230

At each spot the camera turns once round the fox (6 s). Then, starting from the spot each time, the fox is driven
at each bearing given: west (`180`, the push behind fix 1) and the three pushes nearest the wall's right angle,
which pinned it until fix 2. It must be 5 m away within 10 s every time (`probe.rs`). The bearings are kept in step
with `drive::guelph::PROBE_SPOTS`.

Result of the last run:

- West: 5.8 s and 5.9 s. The pushes near the right angle: 3.6-3.8 s.
- "too smooth to grip": 5 times over the 8 pushes.
- Camera: 0 of 6785 frames inside a building and 0 within 10 cm of a wall.
- Whole run: 53 s.

The same script also runs the Pip and Biscuit course runs: 0 camera-inside frames, and every expected transition
logged. The cargo tests cover the same on the standalone course (`scripted_squirrel_run_logs_transitions_...`,
`fat_raccoon_is_refused_...`) and the traverse crate (including the route tests).
