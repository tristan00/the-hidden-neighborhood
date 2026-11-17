# The pinned fox ("too smooth to grip") and the camera at the Guelph glass walls

Two spots on the offline Guelph fixture (the 800 m box centred on the city, `fixtures/city`), map metres
**(364, 430)** and **(343, 461)**, each stand about half a metre from a glass-walled building (5-7 m high, so a
smooth wall: a fox cannot climb it). There the fox used to stand still with the red "too smooth to grip" line on
the HUD and the camera's view was bad. Both are fixed.

## The pin: cause

`traverse::body::ground_step` tried the step as asked, and if a wall blocked it, **slid along one map axis at a
time** (`slide_x`, then `slide_y`), skipping an axis whose step component was exactly 0.

1. The Guelph walls are diagonal (the wall at (364, 430) runs at 124 degrees). Pushed at it, both axis components
   point partly into the wall, so both slides are blocked: no movement.
2. Worse, a push within a hair of an axis (west is `cos 180 deg = -1`, `sin 180 deg = -8.7e-8`) has a tiny but
   non-zero other component. That slide "succeeded" by moving about a nanometre, which counted as moved and ended
   the search, so the animal never slid along the wall at all.
3. A stopped animal pushing at a wall is "stalled", so the controller auto-mounts (`MOUNT_AFTER_S`): it tries to
   climb the glass, is refused every 1.5 s, and the HUD keeps showing "too smooth to grip". The fox looks pinned
   in that state although the way out along the wall was free.

Measured before the fix (fox pushed for 4 s, metres moved): west from (364, 430) 0.6, south 0.8; west from
(343, 461) 0.6, south 0.6; south-south-west (250 deg) pushes 0.6 and 0.4. After: west 3.5 m from both spots, south-south-west 3.6-3.7 m, and
every one of these at least 2 m (the test).

## The pin: fix

`ground_step` now slides along the wall at any angle: if the step is blocked it is turned away from the push in
5 degree steps (alternating sides, up to 85 degrees) and the first free turn is taken, scaled by the cosine of the
turn. This replaces the axis slides (it covers them: along an axis-aligned wall the free turn is the axis slide).
Only a push exactly at right angles to a wall stops the animal, as it should. Test:
`drive::guelph::fox_pushed_at_a_diagonal_wall_slides_along_it`.

## The camera

The camera was pulled in along its line to the animal and then lifted over the roof, which at these spots put
it a metre or so from the fox, looking steeply down at a roof or a wall. It now turns round the animal to the
nearest side with an open view (`drive::clear_camera`), stays 20 cm from any wall, eases by turning round the
animal rather than cutting through it (`drive::ease_offset`), and the audit counts frames within 10 cm of a wall
as well as frames inside one.

## The check

`tools/check_probe.ps1` (about 90 s budget, offline) runs `--script probe` on the Guelph fixture:

    pest_heist --sandbox --bbox 43.542460,-80.254290,43.549650,-80.244365 --cache-dir fixtures/city \
        --animal Ember --script probe --spot 364,430@180 --spot 343,461@180

At each spot the camera turns once round the fox (6 s), then the fox is driven west (`@180`, the bearing that
pinned it) and must be 5 m away within 10 s (`probe.rs`). Result: 5.8 s and 5.9 s; 0 of about 3600 frames with the
camera inside a building and 0 within 10 cm of a wall; whole run about 31 s. The same script also runs the Pip and
Biscuit course runs (0 camera-inside frames, transitions logged). The cargo tests cover the same on the standalone
course (`scripted_squirrel_run_logs_transitions_...`, `fat_raccoon_is_refused_...`) and the traverse crate.
