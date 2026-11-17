# Render engine layer

Everything about how the world looks and how things get into it goes through `crates/client/src/engine/`. Four parts,
each behind a small interface, so a later task adds a style, a model or an animation by writing one value or one `impl`
and registering it. Nothing else is edited.

| Part | File | The interface | Today |
|---|---|---|---|
| Style | `engine/style.rs`, `styles.rs`, `look.rs`, `post.rs` | `Style` (palette, materials, lighting, post effects), `StyleRegistry`, `ActiveStyle`; the post pass `StylePost` | `toon` (the default, see `style-guide.md`), `pastel`, `painterly`, `realism` (the old default) |
| Model sources | `engine/source.rs` | `trait ModelSource`, `ModelRegistry` | `ProceduralSource` (every species, people, pets from `models.rs`) |
| Animation | `engine/anim.rs` | `LocoState`, `LocoIntent`, `trait Animator` | `GaitAnimator` (procedural walk cycle, one pose per state) |
| Batching + LOD | `engine/crowd.rs` | `Crowd::add(id, at, size)` | near = rigged model, far = merged mesh per cell |

`EnginePlugin` (added by the game and by the sandbox) installs the registries and the systems that apply them.

## Sandbox controls

| What | How |
|---|---|
| Cycle styles | **V** |
| Start in a style | `--style toon` / `pastel` / `painterly` / `realism` |
| Camera pitch (degrees) and look-at height (m) | `--cam-pitch DEG`, `--cam-eye M` (with `--cam-distance M`, `--at X,Y`, `--heading DEG`) |
| Add N crowd models and slowly orbit the camera | `--stress N` |
| Save a screenshot at a time | `--shot FILE.png@SECS` (repeatable) |
| Press a key at a time (V, F, F3) | `--press SECS:KEY` (repeatable) |

Every style, day and night, in the same street, garden and rooftop view is in `docs/sandbox/styles/` (see its README).
`pwsh tools/capture_styles.ps1` takes them (each capture is one run under 60 s); `pwsh tools/contact_sheet.ps1` puts the
styles side by side. The old pair in `docs/sandbox/engine/` comes from one 8 s run, switched by the key:

```
pest_heist --sandbox --map london-hackney --species raccoon --at 152,25.5 --heading 80 --hour 13 \
  --shot docs/sandbox/engine/style-1-current.png@3 --press 4:V --shot docs/sandbox/engine/style-2-pastel-stub.png@6 --quit-after 8
```

`style-1-current.png` is the realism look (then called `current`); `style-2-pastel-stub.png` is the throw-away stub that
the real styles replaced.

## How a style works

Meshes carry only neutral vertex colours. A mesh entity that uses a styled material carries `StyleRole(MatRole)`
(`Map`, `Water`, `Creature`, `Eye`), and `style::skin` is the single place that says what each role looks like under a
style. When `ActiveStyle` changes, `apply_style` re-skins every role-tagged material and the camera's bloom, saturation
and exposure; `lighting.rs` scales sun, ambient, fog, shadows and sky through `styled_sky`. No mesh is rebuilt, so
switching is free and works at any map size. New role-tagged entities are skinned the frame they appear.

Not styled (deliberately): lit windows, lamp bulbs, light pools, the sky dome's shape (its top colour is styled). Their
colours still follow the time of day.

**The style post pass** (`engine/post.rs`, `post.wgsl`) is how toon ramps, outlines and gradient grading work without a
custom material: one full-screen pass after tonemapping that reads the colour and the depth buffer. It does, in order, a
soft luminance ramp (`Ramp`), a luminance-keyed colour gradient with a coloured shadow lift and paper grain (`Grade`), and
depth outlines (`Outline`; the second difference of reverse-z depth, which is zero on any plane, so floors never get lines).
A style with none of them set skips the pass. The pass needs the depth texture, so styles that use it (and styles that use
SSAO) switch the camera to `Msaa::Off` and turn FXAA on; realism keeps 4x MSAA. `apply_style` also sets the tone mapper,
SSAO (`PostEffects::ssao`) and bloom per style. Lighting has night ambient scale and sun/ambient tints, and the sky dome's
top colour (`Palette::sky_zenith`) is rebuilt when the style changes.

Limit: the ramp acts on the finished picture's luminance, not on N dot L inside the material, so it also flattens albedo
contrast a little (a dark brick wall and a dark shadow step together). That is why it is mixed in to 0.85, not fully. A
ramp inside the material would need an `ExtendedMaterial` for every role (a larger change, not made).

## How-to 1: add a style

1. Write a `Style` value. Start from `Style::realism()` and change fields; every field has a neutral value.

   ```rust
   pub fn clay() -> Style {
       let mut s = Style::realism();
       s.id = "clay";
       s.label = "Clay";
       s.palette.map_tint = Color::linear_rgb(1.1, 1.0, 0.9);
       s.materials.map_roughness = 1.0;
       s.lighting.ambient_scale = 1.8;
       s.post.saturation = 0.8;
       s
   }
   ```
2. Register it once: `app.world_mut().resource_mut::<StyleRegistry>().register(style::clay())`, or add it to the
   `vec![...]` in `StyleRegistry::default`. It is now in the V cycle and `--style clay` selects it.
3. Check it with `pwsh tools/capture_styles.ps1 -Styles clay` and `pwsh tools/measure_styles.ps1 -Styles clay`.
   `engine/tests.rs` already proves a registered style joins the cycle and re-skins materials.

Rules: a style value is data only; if you need a new knob, add a field to `Palette`, `MaterialParams`, `LightingParams`
or `PostEffects` with a neutral default in `Style::realism()` and handle it in `skin`, `styled_sky` or `apply_style`.
`the_realism_style_is_the_look_the_game_used_to_have` pins the realism values, so a refactor cannot change that look. The
default is `DEFAULT_STYLE_ID` in `style.rs`; the guide in `style-guide.md` names it and a test checks that.

## How-to 2: add a model (a source, or one more procedural model)

A model is an id string. Ids resolve to the latest registered source that `has` them, so a new source can also override
a procedural model with the same id.

**A new source** (a glTF loader, say):

1. `impl ModelSource for GltfSource` with `name`, `has(id)`, `natural_size_m(id)` and `spawn(cx, id, size_m, at, name)`.
   `spawn` builds a root entity at `at` scaled to `size_m`, with children for the meshes. Contract: stand on y = 0,
   face -Z, and put `StyleRole(MatRole::Creature)` (or `Map`) on every mesh entity so styles reach it. Use
   `cx.meshes`, `cx.mats`, `cx.commands` only.
2. Register it: `registry.register(Box::new(GltfSource::new(...)))`. Done: `registry.spawn(...)` and the crowd both use it.
3. The merged level of detail needs nothing: the registry bakes any source by spawning it into a scratch world and
   merging its non-emissive meshes in rest pose (`bake_by_spawning`). A source may override `baked(id)` to return a
   cheaper mesh (a hand-made low-poly stand-in, say).

`engine/tests.rs::a_dummy_model_source_registers_and_renders_without_editing_other_modules` is a 25-line complete example.

**One more procedural model**: add the species to `assets/data/species.ron` and an arm in `models.rs::spec_for_species`
(people and pets: `Human`/`Pet` plus `spec_for_human`/`spec_for_pet`). Ids: species id, `human:<label>`, `pet:<label>`
(spaces as dashes: `pet:black-cat`).

Spawn: `registry.spawn(&mut SpawnCx { commands, meshes, mats }, id, size_m, transform, name)`. Numerous things go in the
crowd instead: `crowd.add(id, transform, size_m)`.

## How-to 3: add an animation

The owner of a creature says what it is doing; an animator turns that into a pose. The states mirror the traversal design
(`traversal.md` 7.2): `Idle, Walk, Run, Sneak` (ground), `Climb` (`Mode::Climbing`), `Airborne` (`Mode::Airborne`),
`Recovering` (`Mode::Recovering`), `Squeeze` and `Drop` (the `LinkKind`s that need their own pose).

1. **Feed states.** Each frame the controller sets `LocoIntent { state, speed, stride }` on the creature. The sandbox does
   this in `animate_player`; when the traverse crate's `Body` arrives, map `Mode` and the active `LinkKind` to a
   `LocoState` there (`LocoState::ground(gait, speed)` does the ground cases). Nothing else about the controller matters.
2. **Write the animator.**

   ```rust
   struct ClimbCycle { t: f32 }
   impl Animator for ClimbCycle {
       fn name(&self) -> &str { "climb-cycle" }
       fn apply(&mut self, i: &AnimInput, pose: &mut Locomotion) {
           // i.state, i.speed, i.stride, i.dt in; pose.phase / pace / sneak / flying out.
       }
   }
   ```
3. **Attach it**: `commands.entity(e).insert(Animation(Box::new(ClimbCycle { t: 0.0 })))`. Without `Animation` the
   built-in `GaitAnimator` is used. `models::animate_creatures` turns `Locomotion` into limb, tail and wing rotation.
   A glTF source's animator would instead drive an `AnimationPlayer`; it still receives the same `AnimInput`.

A quadruped with a `Gait` component (the sandbox animal: `IndividualTraits` on the creature makes `engine::gait::attach_gait` add it)
is animated by `engine/gait.rs` instead: individual traits in, hip, knee and ankle rotations out, with `LocoIntent` carrying the extra inputs
it needs (`vz`, `vh`, `surface`, `progress`). See `docs/sandbox/animation.md`.

`target_pose` is the table of poses per state for the built-in animator; the dummy-animation test sends every state
through the interface and checks it arrives in order.

Fixed along the way: the sandbox never ran `animate_creatures`, so its animal's legs did not move. It does now, through
this interface.

## Batching and level of detail

`Crowd` takes any number of `(id, transform, size)` members. Each update (when the camera moved or members changed):

* The `near_max` (3) nearest members within `near_range` (12 m, with 25% hysteresis) are spawned as full rigged models
  from the registry, about sixteen draw calls each, animated like the player.
* Every other member is baked (once per id) and merged into one mesh per 64 m cell, one draw call per cell in view. A
  cell is rebuilt only when its membership changes.

So the cost of a crowd is about `3 x 8 + cells in view`, whatever its size. The 200-model stress run drew 3 rigs and 6
(London) or 8 (New York) cells, 39-40 dynamic draw calls in view.

Limits: a merged member does not animate (it is a rest pose; distant animals are small), and a cell rebuild merges up to
about 30 models in one frame, which shows as the single 50-57 ms frame in the stress runs. Chunking the rebuild across
frames is the next step if it matters. The main game's own spawn sites (`animal.rs`, `gallery.rs`, `ui/crew.rs`, `menu.rs`)
still call `models::spawn_model`, which is `ProceduralSource`'s implementation; their meshes are role-tagged, so styles
already reach them, but they do not go through the registry yet.

## Stress run against the audit Budget

`pest_heist --sandbox --map M --species raccoon --size 800 --stress 200 --hour 13 --quit-after 45`, through
`tools/measure_sandbox.ps1 -Size 800 -Seconds 45 -Extra @("--stress","200","--hour","13")`, same machine as
`audit.md` (RTX 5090, 144 Hz vsync, release build), default map size 800 m, 200 registered models scattered within 55 m of
the spawn, camera turning 0.35 rad/s so level of detail changes during the run.

| Run | Load | Static draw calls | In view (static + dynamic) | p99 frame | avg / max frame | Peak WS | Triangles (map) | Below-surface warnings |
|---|---|---|---|---|---|---|---|---|
| london-hackney | 5.3 s | 343 | 155 (116 + 39) | **17.86 ms** | 11.19 / 57.30 ms | 1.77 GB | 6.78 M | 0 |
| newyork-parkslope | 5.9 s | 351 | 168 (128 + 40) | **17.72 ms** | 9.85 / 51.37 ms | 1.85 GB | 9.75 M | 0 |

Budget (`audit.md`): p99 under 33 ms; draw calls in view at most 200; static at most 400; load under 10 s; memory at
most 2.5 GB. All met. Raw lines: `docs/sandbox/engine/stress-results.txt`. Average frame time is higher than the quiet
6.95 ms because a 144 Hz vsync steps in 6.9 ms units and the crowd pushes some frames to the next step; p99 stays inside the
budget. One run per preset; frame times on this machine are noisy (see `audit.md`).

## Tests

`cargo test -p pest_heist engine` (9 tests): dummy source registers and renders; dummy animator receives all nine states;
gait animator pose per state; realism style pinned, default style and guide agree, palette in code matches the guide; V cycles styles, a later-registered style joins the cycle and
re-skins materials; a 200-member crowd costs fewer than 60 meshes.
