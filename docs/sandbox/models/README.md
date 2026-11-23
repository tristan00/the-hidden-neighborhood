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

Tests: `cargo test -p urban_life individual` (`engine/individual_tests.rs`): girth grows with condition, length with
age, feet 0-2 cm above the surface for every species, age and condition, draw calls within budget, id resolution.

## Look (R18-17: cute, species-readable, polished)

Every animal part is a smooth-shaded ellipsoid (`Geo::blob_smooth`, vertex normals follow the surface), so the toon ramp
bands softly across a round body instead of showing facets. Heads are 1.22x, ears 1.15x, eyes are big dark beads with a
white catch-light (merged into the head mesh, so they cost no draw call). Legs are rounded, not boxes. Fur colours are
pushed through `models::cute()`: lower value, so the style's `ANIMAL_TINT` lightening does not wash them out to pale;
the warm cast the lit side picks up (`LIT_CAST`) is divided out in linear light so greys render grey, not peach or
lavender; chroma is lifted only for clearly coloured fur (fox orange), never for near-greys. Whites and inks are untouched. Each animal stands on a soft dark contact pool (one flat ellipsoid on the root, under the feet) that stays on the
ground whatever the body does; it uses the draw call the eyes used to take, so a creature is still 16.

Before and after: `before-<name>-<view>.png` are the previous (faceted, pale) look, `<name>-<view>.png` the new one.
Same camera, same pavement, one sandbox run each, about 9 s (`capture-times.txt`, limit 60).

Only markings that show in at least one of the three views are listed; each is visible in every view named for it.

| Individual (species) | Markings and colours | Where it shows |
|---|---|---|
| Biscuit (raccoon) | black bandit mask round the eyes, joined over the nose; white brow blaze and pale muzzle; tail ringed black and off-white with a black tip; mid-grey fur | mask, brow and muzzle: front; ringed tail: side (the back view sees the tail end-on, rings as arcs); grey fur: all |
| Pip (grey squirrel) | big bushy tail arching over the back, white fringe at the tip; big white eye rings; grey fur | tail and white tip: side and back (the front view sees the tail rising behind the head); eye rings: front and side; grey fur: all |
| Ember (red fox) | white tail tip on an orange tail; dark grey socks on the feet; white throat and chest; orange fur, pointed ears | tail tip: side and back; socks: side and back; white throat and chest: front and side; orange fur and pointed ears: all |
| Moss (Virginia opossum) | white face with a pink nose; dark round ears; long bare pink rope tail; grey body | white face and pink nose: front and side; dark ears: front; tail: side and back; grey body: all |
| Tuck (brown rat) | big round ears with pink lining; pink nose; long bare pink tail; warm brown fur | ear lining: front only (from the side the ear shows its brown back and round outline); pink nose: front and side; tail: side, back and front; warm brown fur: all |
