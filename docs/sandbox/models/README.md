# Roster models

Each roster individual's model is generated from its traits, through the engine's model registry, in the chosen
(toon) style. Id: `animal:<species>:<bcs 1-9>:<age>` (`engine::source::individual_model_id(&Individual)`), resolved by
`IndividualSource` (`engine/source.rs`) and spawned at the individual's own length (`Traits::length_m`, so age and size
set the length). `models::Build::of(bcs, youth)` changes the species' procedural model:

| Trait | Effect on the model |
|---|---|
| Body condition (1-9, 5 ideal) | torso width and height: x1.0 at 5, x1.42 at 8 (Biscuit), x0.94 at 4; torso a little longer |
| Age (juvenile 1, subadult 0.4, adult/old 0) | legs up to 1.7x, head and ears up to 1.25x, torso slightly shorter: young animals are leggy and big-headed |
| Length (age and size roll) | the whole model scales to `Traits::length_m` |

The rig, pivots (body, head, four legs, tail) and the `Locomotion` / `Animator` interface are the species' own, so
animation works unchanged; the merged level of detail bakes it like any model. A creature is at most 16 draw calls
(`CREATURE_DRAW_CALLS`); the roster uses 16 (each leg is a thigh, a shin and a foot so the knee and the flat foot can move).

Every quadruped's legs are 1.45x the species table's (`models::LEG_GAIN`, R18-13: a gait needs legs to bend); the screenshots were re-taken after that.

Screenshots: `<name>-<back|side|front>.png` for Biscuit (fat adult raccoon), Pip (young squirrel), Ember, Moss, Tuck.
`powershell tools/capture_models.ps1` takes them, one `--sandbox --animal NAME --cam-yaw DEG --screenshot` run each;
wall seconds per run are in `capture-times.txt` (all about 9 s, limit 60).

Tests: `cargo test -p pest_heist individual` (`engine/individual_tests.rs`): girth grows with condition, length with
age, feet 0-2 cm above the surface for every species, age and condition, draw calls within budget, id resolution.

## Look (R18-17: cute, species-readable, polished)

Every animal part is a smooth-shaded ellipsoid (`Geo::blob_smooth`, vertex normals follow the surface), so the toon ramp
bands softly across a round body instead of showing facets. Heads are 1.22x, ears 1.15x, eyes are big dark beads with a
white catch-light (merged into the head mesh, so they cost no draw call). Legs are rounded, not boxes. Fur colours are
pushed through `models::cute()`: more chroma, lower value, so the style's `ANIMAL_TINT` lightening does not wash them out
to pale. Each animal stands on a soft dark contact pool (one flat ellipsoid on the root, under the feet) that stays on the
ground whatever the body does; it uses the draw call the eyes used to take, so a creature is still 16.

Before and after: `before-<name>-<view>.png` are the previous (faceted, pale) look, `<name>-<view>.png` the new one.
Same camera, same pavement, one sandbox run each, about 9 s (`capture-times.txt`, limit 60).

| Individual (species) | Markings and colours | Where it shows |
|---|---|---|
| Biscuit (raccoon) | black bandit mask round the eyes joined over the nose, pale brow and muzzle; tail ringed dark and grey-brown, dark tip; grey-brown fur, cream belly | mask: front; ringed tail: side (the back view looks straight down the tail) |
| Pip (grey squirrel) | big bushy tail arching over the back, pale fringe at the tip; white eye rings; warm grey fur, white belly | tail: side and back; eye rings: front |
| Ember (red fox) | white tail tip on an orange tail; dark socks on the feet; white chest and muzzle; orange fur, pointed ears | tail tip: side and back; socks: side and back; white chest: front |
| Moss (Virginia opossum) | white face with a pink nose, dark round ears, long bare pink rope tail; grey body | white face and pink nose: front; tail: side and back |
| Tuck (brown rat) | big pink-lined ears, long bare pink tail, pointed pink nose; warm brown fur, tan belly | ears: front and side; tail: side and back |
