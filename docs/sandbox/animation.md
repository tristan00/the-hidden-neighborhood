# Animal animation

How the sandbox animal moves, and why. Code: `crates/client/src/engine/gait.rs` (pure maths, no ECS), driven through the
engine's animation interface (`engine/anim.rs`: `LocoIntent` in, pose out) and applied to the rig by `models.rs`
(`animate_creatures`). Frame strips from the sandbox are in `docs/sandbox/anim/` (`tools/capture_anim.ps1`).

## Principles

1. **Motion comes from what the animal is doing.** The stride phase advances with *distance travelled*
   (`speed * dt / stride`): a fast animal cycles fast, a stopped one stops, a stalled one against a wall does not
   run on the spot. The jump reads the *vertical speed* for its air pose. The landing squash is driven by the
   *impact speed*. The crouch reads the *windup* the controller reports.
2. **Traits set the numbers.** `GaitParams::from_traits` takes the individual's `Traits` and gives:

   | Number | From | Effect |
   |---|---|---|
   | `gleg` = 0.28 x length | age and size roll | stride and cadence (a juvenile steps shorter and quicker than an adult, though its drawn legs are longer) |
   | `heavy` = girth - 1 | body condition | shorter strides, more paws down (longer duty factor), lower lift, a waddle, a deeper and slower landing squash, a sag in the jump crouch |
   | `power` = sqrt(lean) x vigor | condition, age | cadence ceiling `f_max`, jump crouch depth, bounce, squash spring frequency |
   | `take_off_ms` | traits | crouch depth and windup time (`jump_crouch`, `jump_windup_s`), the air pose's timeline |

   Stride length is the Froude relation (`v^2 / g*leg`) bounded by `f_max` (cadence ceiling: shorter legs, higher) and by
   what the drawn legs can reach (`reach`): a stance is only as long as the legs can carry, so at a run the stride is
   a bound (short contact, long flight) and not a blur.
3. **A planted paw is fixed to the surface.** In stance a paw's position along the surface falls by exactly the distance
   the body moved. Swing paws lift (height from the gait and weight) and land where the next stance starts. If the
   legs cannot reach (after a landing, a turn) the body sits lower until they can; it rises again as the paws come home.
4. **Every paw is placed by two-bone IK** on a model with hip, knee and ankle pivots (front legs bend like elbows, hind
   legs like knees), and the foot is held flat to the surface it is on (tilted on a pipe). `models::LEG_GAIN` makes the species'
   legs 1.45x longer than before, because a gait needs legs to bend.
5. **Climbing and balance are the same gait on another surface.** The gait runs in a *travel frame* that is the
   surface: ground, fence top, wall (the body pitched 90 degrees onto it), pipe or trunk (paws wrap round it). Climbing
   is the lateral-sequence walk, paw over paw, on the wall plane; balance is the slow gait with the paws brought in to a
   line along the plank (a 10 cm fence top), the body swaying and the tail counter-swinging.

## States

`LocoState` (11): Idle, Walk, Run, Sneak, Climb, Airborne, Recovering, Squeeze, Drop, **Anticipate**, **Balance**.

| State | Pose |
|---|---|
| Idle | stands with paws under the hips, breathes, sniffs; a paw that is off its place steps back, one at a time |
| Walk / Run | lateral-sequence walk blending into a trot (diagonal pairs) with speed (Froude); body bob, pitch, head bob, tail up when running |
| Sneak | low body (0.72 of normal height), short slow strides, head down, tail low |
| Anticipate | the jump key is down: body sinks by `jump_crouch` and rocks back, head lifts, tail curls down; the animal keeps 30 % of its speed (a gather step) and takes off when the crouch ends (`Driver::windup`, max 0.2 s) |
| Airborne | rising: hind paws push behind, front reach forward and up; top: all four gather; falling: legs extend forward and down to meet the ground; the body pitches with the velocity and levels for the landing; the tail trails |
| Recovering | after a hard landing, a deep crouch that eases up, head low |
| Climb | pitched onto the wall, pipe or trunk, paw over paw; on a mantle the picture catches up with the body over 0.1 s instead of popping |
| Balance | on a fence top: paws on a line, low and slow, body roll and tail counterweight |
| Squeeze | belly-low crawl |

Landing: when the state leaves Airborne the paws plant where the air pose had them, the impact speed gives the squash spring an
impulse sized so its peak is `landing(v).peak`, and a heavy body's spring is slower and less damped.

## What the gait tests checked (since deleted)

| Test | What it checked |
|---|---|
| `gait_frequency_stride_and_jump_crouch_follow_age_and_body_condition` | fat adult / lean adult / lean juvenile raccoons: stride, duty, cadence, cadence ceiling, jump crouch, windup time, landing squash differ as their traits imply; Biscuit vs Pip |
| `planted_paws_do_not_slide_at_walk_and_run` | all five roster animals at their own walk and run speeds, 6 s each: the worst paw drag over one contact is under 10 % of the stride (measured 0 to 4.3 %, the 4.3 on the rat, whose legs are 2 cm) |
| `planted_paws_do_not_slide_while_climbing_or_balancing` | the same on a wall and on a fence top |
| `every_pose_keeps_the_paws_on_their_surface_and_never_inside_it` | every roster animal in every state on ground, fence top, wall, thin pipe and thick trunk, 10 s each (about 30,000 poses): no paw inside or below the surface (1 mm tolerance); a planted paw within 2 cm of it; swing paws stay above the fence top |
| `the_jump_crouches_flies_and_squashes_without_the_paws_entering_the_ground` | crouch (planted paws, body sinks), a ballistic flight (paws above the ground) and the squash after it, for all five |
| `landing_squash_follows_impact_speed_and_weight` | double the impact, deeper squash; fat deeper than lean |
| `the_rigs_paws_are_where_the_pose_puts_them` | the spawned rig's real transform chain puts each sole within 2 mm of the pose's forward kinematics, so the surface tests measure what is drawn |

The surface tests used the same forward kinematics the renderer runs, in the root's frame, against surfaces defined
independently of the animator (a plane, a plank box, a wall plane, a cylinder). Transitions between surfaces (the
0.1 s blend from the ground pose onto a wall) are not sampled; steady poses are.

## Known limits

* The small animals' drawn legs are very short even after `LEG_GAIN` (a rat's are 2 cm), so their walk is a quick scurry
  and a fast climb leaves one paw down on average, not three.
* The climb speed comes from the traversal rules (0.25 to 0.4 of run speed), so a squirrel scrambles at 1.9 m/s with
  a cadence of about ten steps a second.
* Birds and people keep the old swing-the-hips animation; only quadrupeds with a `Gait` (the sandbox animal) use this.
