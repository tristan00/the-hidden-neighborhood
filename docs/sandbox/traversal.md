# Traversal: how an individual animal moves through the 3D map

Design for the sandbox (`--sandbox`, see `ARCHITECTURE.md`). It settles the rules before code. It builds on
`sim::map::MapData` (flat 2D today: buildings with a height, fences with a height, props) and
`assets/data/species.ron` (`length_cm`, `mass_kg`, `speed`, `squeeze_cm`, `abilities`).

**Principle.** An animal does not have a "can climb" flag. It has a *body* (an individual's numbers), and each
piece of map geometry asks that body one question: *does this fit / reach / hold you?* The answer is a number
(a margin), so the same fence hole is a squeeze for one animal and a doorway for another, and the player can be
told *why* ("hole 12 cm, you need 13.3 cm").

Contents: 1 Where traits come from · 2 What traits limit · 3 Map features and how mapgen makes them ·
4 Worked examples · 5 Roster · 6 Parametric models · 7 Rust types · 8 Build order and tests

---

## 1. Where an individual's traits come from

Four inputs. Nothing else; no hidden stat.

| Input | Type | Effect |
|---|---|---|
| Species data | `species.ron` row | the adult baseline: `length_cm`, `mass_kg`, `speed`, `squeeze_cm`, `abilities`. New per-species field `jump_ms` (take-off speed, below). |
| Age | `AgeStage` + months | size factor and vigor (table below) |
| Body condition | `bcs: u8` 1..=9 (veterinary body-condition score, 5 = ideal) | mass, girth, how much of the mass is muscle |
| Seed | `u64` | small, fixed rolls: size ±5 %, vigor ±4 %, coat. Same seed → same animal, always. |

| Stage | size factor (`age_f`) | vigor | notes |
|---|---|---|---|
| Juvenile | 0.75–0.85 | 0.92 | light and small, a bit clumsy |
| Subadult | 0.90–0.95 | 0.98 | |
| Adult | 1.00 | 1.00 | |
| Old | 1.00 | 0.85 | stiff joints: jumps and climbs shorter |

Derived numbers (`Traits::derive`, all `f32`; `size = age_f × size_roll`):

```
length_cm  = species.length_cm * size
condition  : mass_mult = 1 + 0.12*(bcs-5)      girth_mult = 1 + 0.08*(bcs-5)
mass_kg    = species.mass_kg * size^3 * mass_mult
lean       = clamp(1 / mass_mult, 0.6, 1.05)   // muscle share of the mass; thin animals get a small bonus
vigor      = stage vigor * (1 + seed_roll)      // seed_roll in -0.04..0.04
squeeze_cm = species.squeeze_cm * size * girth_mult      // smallest hole width the body passes
power      = sqrt(lean) * vigor                  // one number scaling every effort
take_off_ms = species.jump_ms * power            // m/s
run_ms      = species.speed.run * power
run_up_ms   = min(0.25*species.speed.run, 1.5) * power   // speed gained from a >=3 m run-up, added to the jump
```

Reasoning: muscle power scales with muscle mass, but a jump has to lift the whole body, so take-off speed scales
with the **muscle fraction** (`lean`), not with size. A fat animal is not weaker in absolute terms; it carries
dead weight. A thin juvenile jumps nearly as well as an adult. Fat also widens the body, which is why condition
hits squeezing hardest (`girth_mult`) and jumping less.

`jump_ms` (new species field, m/s, adult lean): raccoon 3.0, grey squirrel 4.6 (arboreal leaper), red fox 3.8,
brown rat 2.6, Virginia opossum 2.2. Other species: set from the same references as `docs/species.md`; tuned
by play, validated `0.5 < jump_ms < 6`.

## 2. What the traits limit

Every limit is a pure function `fn(&Traits, &Feature) -> Verdict`.

```
Verdict = Clear(margin)   // margin >= 1.15: no penalty
        | Stretch(margin) // 1.00..1.15: allowed, animal is slowed (0.8 s recover)
        | No(Reason)      // < 1.00: the route link does not exist for this body
margin = ability / demand
```

**Jump (gap + height difference).** `gap` = horizontal distance edge to edge, `dz` = landing height minus
take-off height (negative = drop). With launch angle `θ` searched over 15°–45° (a roof edge does not allow a
steeper launch):

```
vx = take_off_ms*cosθ + run_up_ms     (run_up_ms only if >= 3 m of flat run-up before the edge)
vy = take_off_ms*sinθ
t  = (vy + sqrt(vy² - 2*9.81*dz)) / 9.81         // time to come down to the landing height
x(θ) = vx * t
reach = max_θ x(θ) + 0.5 * length_m              // forepaws grab: half a body length
margin = reach / gap
```
**Hop-up** (reach a ledge from standing, no run): `hop = take_off_ms²/(2*9.81) + 0.7*length_m`.

**Climb.** Needs the `Climb` ability, then the surface and the body must agree:

| Surface | Rule |
|---|---|
| Rough wall (brick, stone, wood, plaster) | `Climb` ability and `mass_kg <= 15` (claws): the whole wall, up to the eave. Smooth wall (glass, metal, painted concrete): never. |
| Drainpipe | `pipe.diameter_cm <= 2.0 * paw_span_cm` (paw span = `0.18 * length_cm`) **and** `mass_kg <= pipe.load_kg`. Margin = `load_kg / mass_kg`. |
| Tree trunk | climbable from the ground to the canopy for any `Climb` species; the lowest branch is a surface. |
| Fence side | wood/metal rails: climbable. Chain-link: climbable (fingers in the mesh), slow. Brick wall fence: as rough wall. |
| Pitched roof | walkable up to 40° (claws); 40–50° is `Stretch`; steeper than 50° the animal slides, so the roof counts as a wall face. |

Climb speed = `0.4*run_ms` on rough wall and trees, `0.25*run_ms` on pipes.

**Squeeze** (hole or gap in a fence, hedge base, drain mouth). The opening has width `w` and height `h` (cm):

```
margin = min(w / squeeze_cm,  h / (1.3 * squeeze_cm))
```
The body is flatter than wide, hence `1.3`. `Clear` if both ≥ 1.15. Fat bodies do not compress:
`girth_mult` is already in `squeeze_cm`.

**Fence top.** (Fence sides are climbable as in the table above.) Walkable when `top_width_cm >= 0.08 * length_cm` (a board fence cap of 9 cm holds a raccoon,
a 3 cm wire top holds only a squirrel). Mounting the top needs `hop >= fence.height - 0.25` or a Climb of the
fence side. Falling off the top on the other side is a drop; drops up to `4 * length_m` are free, beyond that
the animal takes the fall slowly (no damage; this is a sandbox).

**Drop.** Any edge downwards: `Clear` up to `6 * length_m`, `Stretch` up to `10 * length_m`, otherwise `No`
(the planner does not offer it; the player can still step off and gets a visible "hard landing").

## 3. Map features and how mapgen makes them

All features become *surfaces* (ground, tops, roofs, branches: walkable) and *links* (climb, jump, squeeze,
drop) in the traverse graph. Mapgen emits the raw geometry into `MapData` (section 7); traverse turns it into
the graph, so animals of any body share one map.

| Feature | In MapData | How mapgen derives or places it |
|---|---|---|
| **Ground** | existing: roads, paths, alleys, areas; z = 0 everywhere | Unchanged flat terrain. `is_blocked` still refuses building footprints and water; water is a swim surface (needs `Swim`). New: surface kind (asphalt, grass, gravel) per area, from the existing `Area`/`Way` classes, only for footstep sound; no gameplay effect. |
| **Fence tops** | `Fence` gains `material`, `top_width_cm` | OSM `barrier=fence|wall|hedge|retaining_wall` ways (today `build.rs` sets `fences: vec![]`: import them, ≥ 5 m long). Height: OSM `height`, else 1.8 m fence, 2.0 m wall, 1.2 m hedge. Material: `fence_type=wood|metal|chain_link|...`, `wall=brick|stone`; default by region style `fill.rs::Style` (wood). `top_width_cm`: wood 9, brick 22, metal rail 3, chain-link 0 (not walkable), hedge 0. Fences made by `fill.rs` (yard boundaries) get material `wood`, or `hedge` when it already places hedges. |
| **Walls** | `Building` gains `wall: WallKind`, `eave_height` | Footprint edges already exist. Wall kind: OSM `building:material`/`building:facade:material` (brick, stone, concrete, glass, metal, wood, plaster); default from `BuildingKind`: House/Terrace brick, Apartments concrete, Shop glass ground floor then brick, Shed wood, Garage concrete block. Climb grade: Rough = brick/stone/wood/plaster, Smooth = glass/metal/painted concrete. |
| **Roofs** | `Building.roof: Roof` | OSM `roof:shape` (flat, gabled, hipped, skillion), `roof:height`, `roof:angle`, else by kind: House gabled 35°, Terrace gabled 30°, Apartments/Shop/School flat, Shed skillion 10°, Garage flat. Ridge runs along the longest side of the footprint's bounding rectangle. `eave_height = height - rise`, rise from `roof:height` or `0.5*short_side*tan(pitch)`. Flat roofs get a 0.4 m parapet (walkable, not a barrier). OSM `height` is the whole height including roof, matching today's `building_height`. |
| **Drainpipes** | `drainpipes: Vec<Drainpipe>` | Not in OSM. Placed by `fill.rs`, seeded: on each building with `eave_height >= 3 m`, one pipe per ~9 m of wall on faces that look onto a yard or alley (never on glass/metal faces, never on faces onto a road), at least one per building if any such face exists; Terrace: one per party wall on the rear face. Material: PVC (`load_kg` 8, diameter 6.5–8 cm) in 70 % of cases, cast iron (`load_kg` 40, diameter 8–11 cm) for pre-1950 style regions (`uk_ireland`, `europe_central`, Amsterdam/Berlin presets 60 %). Reaches the eave. |
| **Trees** | `trees: Vec<Tree>`, each pointing at an existing `Prop::Tree` | OSM `natural=tree` nodes, `height`, `circumference` (trunk radius = `circumference/(2π)`), `diameter_crown`; defaults: height 9 m, trunk radius 0.15 m, crown radius `0.35*height`. Trees placed by `fill.rs` (yards, street lines, parks) get seed rolls: height 6–14 m, crown radius 2–4 m. Lowest branch 2.0 m (street trees 2.8 m, so smooth trunk + no hop-up gives no free access). The canopy is a walkable disc at `0.6*height`, radius = crown radius. |
| **Roof-to-roof jumps over alleys** | `roof_links: Vec<RoofLink>` | Derived from footprints after fill. For each pair of buildings whose polygon-to-polygon distance is ≤ 4.5 m (found with the existing obstacle grid, 8 m cells), sample facing edges every 0.5 m, take the closest pair as `from`/`to`. `gap_m` = that horizontal distance measured eave to eave; `dz` = `to.eave_height - from.eave_height`. Keep links with `gap_m <= 4.5` and `|dz| <= 3`. No road between (a link across a road is allowed only for `alley`/`path` ways, not `roads`). Species decide at run time whether each link exists for their body (section 2). A link whose both ends can only be reached via another link is still stored; the check below counts only reachability. |
| **Fence gaps** | `openings: Vec<Opening>` with `kind: Gap` | (1) OSM `barrier=gate` / `entrance` nodes on a fence: opening the full height of the fence, `width = gate width` (default 1.0 m). (2) Where two fence polylines' end points are 0.3–2.5 m apart, the space between is a Gap, full height. (3) `fill.rs` places an "open gate" gap at 8 % of yards on the side facing an alley, 0.9 m wide. |
| **Fence holes** | `openings: Vec<Opening>` with `kind: Hole` | Not in OSM. Placed by `fill.rs`: 12 % of fence segments ≥ 4 m long get a hole (`w` 8–16 cm from the seeded rng, uniform; `bottom` 0 for half of them (rot/dug under), 5–40 cm otherwise; `h` 12–30 cm). In `uk_ireland` and `europe_central`, a further 10 % of side fences between neighbouring gardens get a "hedgehog highway": `w` 13 cm, `h` 13 cm, `bottom` 0 (a documented practice, see `docs/species.md`). |

**Mapgen checks** (extend `crates/mapgen/tests`, like `passages.rs`):
every `roof_link` has `gap_m <= 4.5` and finite height difference; each map has at least one drainpipe, one tree
whose canopy comes within `roof_link`-style reach of an eave or none (reported, not required); fence openings sit
inside their fence's length; the same seed gives the same openings (determinism; `content_hash` covers them).

**Sandbox course.** Real maps will not have a 2.3 m roof gap and a 12 cm hole next to each other, so the
differences between the roster animals could go unseen. `mapgen::sandbox_course(&mut MapData, seed)` (called
only by sandbox mode) adds, within 30 m of `spawn`: two garage roofs 2.3 m apart (level, 3.0 m), a 1.8 m
board fence with a 12 cm × 20 cm ground hole and a rail cap 9 cm wide, a 7 cm PVC drainpipe (load 8 kg) onto a
garage roof, and a tree 2.4 m from the second garage. Every addition is plain `MapData` content.

## 4. Worked examples

Roster numbers from section 5, formulas from sections 1–2. `g = 9.81`.

### 4a. Roof gap: two garage roofs 3.0 m high, level (`dz = 0`), 2.3 m apart; flat run-up available

Biscuit (fat raccoon): `take_off = 3.0*sqrt(0.735)*1.0 = 2.57 m/s`, `run_up = min(1.5, 1.5)*0.857 = 1.29 m/s`.
Best angle 45°: `vx = 2.57*0.707 + 1.29 = 3.11`, `vy = 1.82`, `t = 2*1.82/9.81 = 0.371 s`,
`x = 1.15 m`. Grab `0.5*0.642 = 0.32 m`. `reach = 1.47 m`. `margin = 1.47/2.3 = 0.64` → **No**
("gap 2.3 m, you reach 1.5 m"). (The run-up is already included; a standing jump would be shorter.)

Pip (young squirrel): `lean = 1.05` (cap), `power = sqrt(1.05)*0.92 = 0.943`.
`take_off = 4.6*0.943 = 4.34`, `run_up = min(1.25, 1.5)*0.943 = 1.18`.
At 45°: `vx = 3.07 + 1.18 = 4.25`, `vy = 3.07`, `t = 0.626 s`, `x = 2.66 m`. Grab `0.5*0.208 = 0.10`.
`reach = 2.76 m` (the search finds the 45° bound). `margin = 2.76/2.3 = 1.20` → **Clear**: jumps, no penalty.

Same two at a 2.0 m gap with the target 0.6 m lower (`dz = -0.6`), as a boundary case: Biscuit
at 45° `vy = 1.82`, `t = (1.82 + sqrt(1.82² + 2*9.81*0.6))/9.81 = 0.58 s`, `x = 3.11*0.58 = 1.81 m`, reach `1.81 + 0.32 = 2.13 m`, margin 1.07 →
**Stretch** (he makes it, lands with a 0.8 s recover). Pip's margin is 1.71, Clear. Taking the same gap
level instead (`dz = 0`) the margin for Biscuit is 0.74 → No. So a few centimetres of height decide it, and the
player sees which.

### 4b. Fence hole: 12 cm wide, 20 cm tall, at ground level

Biscuit: `girth_mult = 1.24`, `size = 1.07` → `squeeze = 10.0*1.07*1.24 = 13.3 cm`.
`margin = min(12/13.3, 20/(1.3*13.3)) = min(0.90, 1.16) = 0.90` → **No** ("hole 12 cm, you need 13.3 cm").
He is not stuck: the planner offers *Climb the fence side + walk the cap + Drop* (cap 9 cm ≥ 0.08*64 = 5.1 cm).
A lean adult raccoon (`bcs 5`, `size 1.0`) has squeeze 10.0 cm, margin 1.20 → Clear: he *is* the fence hole's
animal. Fat in autumn is exactly why Biscuit cannot follow.

Pip: `girth_mult = 0.92`, `size = 0.80` → `squeeze = 5.0*0.80*0.92 = 3.7 cm`.
`margin = min(12/3.7, 20/(1.3*3.7)) = min(3.26, 4.16) = 3.26` → **Clear**; Pip does not slow down.

### 4c. Drainpipe onto the roof (why access matters)

PVC pipe, 7 cm, `load_kg 8`. Paw span for Biscuit `0.18*64 = 11.6 cm`, `7 <= 2.0*11.6` ✓; mass
`11.66 kg > 8` → margin `0.69` → **No** (the brackets would pull out). Pip: mass 0.25 kg, margin 32 → Clear.
Biscuit's route to the roof is a tree, or a cast-iron pipe (load 40, margin 3.4).

## 5. The sandbox roster (5 individuals)

Fixed, authored data in `assets/data/sandbox_roster.ron`; each has `species`, `age`, `bcs`, `seed`,
`size` (the product `age_f × size_roll` they would roll, fixed for display and tests), and `blurb`.
The sandbox picks one with `--animal NAME` (default `biscuit`). Region of the map need not match.

| Name | Species | Age | bcs | size | Mass kg | Squeeze cm | Take-off m/s | Run m/s | Gap reach, level m | Hop-up m | Story |
|---|---|---|---|---|---|---|---|---|---|---|---|
| **Biscuit** | raccoon | adult | 8 | 1.07 | 11.7 | 13.3 | 2.57 | 5.1 | 1.5 | 0.79 | Autumn fatty: strong, can open anything, can't go through small holes or up flimsy pipes. |
| **Pip** | grey squirrel | juvenile (5 mo) | 4 | 0.80 | 0.25 | 3.7 | 4.34 | 4.7 | 2.8 | 1.10 | Small and springy; roofs and fences are play; can't carry anything. |
| **Ember** | red fox | adult | 4 | 1.00 | 4.4 | 13.8 | 3.89 | 12.3 | 2.8 | 1.25 | Lean and fast: long gaps, no wall climbing, big squeeze. |
| **Moss** | Virginia opossum | old (6 yr) | 6 | 1.00 | 3.9 | 8.6 | 1.77 | 1.8 | 0.7 | 0.47 | Slow and stiff: climbs, but cannot jump a gap; roofs only by a pipe or branch. |
| **Tuck** | brown rat | adult | 5 | 1.00 | 0.40 | 2.5 | 2.60 | 3.0 | 1.1 | 0.50 | Smallest: every hole is a door, but a 1.1 m hop is a mountain. |

(`reach` includes the grab. Take-off already includes `lean`, `vigor`.)
The roster covers all four axes the system has: a heavy animal (Biscuit), a light one (Pip), a fast one
(Ember), a limited one (Moss), and the narrowest (Tuck). On the sandbox course (section 3):

| | roof gap 2.3 m | hole 12 cm | PVC pipe |
|---|---|---|---|
| Biscuit | No (0.64) | No (0.90) | No (0.69) |
| Pip | Clear (1.20) | Clear (3.26) | Clear (32) |
| Ember | Clear (1.19) | No (0.87) | Clear (1.8) |
| Moss | No (0.29) | Clear (1.39) | Clear (2.0) |
| Tuck | No (0.47) | Clear (4.8) | Clear (20) |

## 6. Parametric models made from traits

The client's `models.rs` already builds each species from a base model scaled to `species.length_cm`
(`model_size_m`, `species_length_m`). A new `BodyParams` (computed from `Traits`, client-side only) drives the
same builder:

| Param | From | Effect on the model |
|---|---|---|
| `length_m` | `length_cm/100` | uniform scale of the base model |
| `girth` | `girth_mult` | scale of the body's width and height (not length) |
| `belly_sag` | `max(0, bcs-5)/4` | belly ellipsoid lowered by up to 0.25 of body height; legs look shorter |
| `leg_scale` | `1 - 0.12*belly_sag` | shorter legs when fat (visual only; speeds come from `Traits`) |
| `head_scale` | `1 + 0.35*(1-age_f)/0.25` clamped 1..1.35 | juveniles: bigger head, bigger eyes relative to the body |
| `tail_scale` | `age_f` | tail length |
| `coat` | `seed` | hue/value shift of the species palette (±6 %), a mask for markings (mask, stripes): deterministic |
| `gait` | `run_ms`, `vigor` | stride frequency and bob (heavy animal: slower, wider stance) |

No new meshes: it is scale/offset/colour on the species rig (`Rig`, `Locomotion`). Hash of the params is
printed in `--debug`, so a screenshot test can assert that Biscuit's width is greater than a lean raccoon's.

## 7. Rust types

### 7.1 Traits (crate `traverse`, `crates/traverse`; depends only on `sim`; no Bevy, no `HashMap`)

```rust
pub enum AgeStage { Juvenile, Subadult, Adult, Old }

/// What the roster file holds; also what `--animal` resolves to.
pub struct Individual {
    pub name: String,
    pub species: String,           // id in species.ron
    pub age: AgeStage,
    pub bcs: u8,                   // 1..=9, 5 ideal
    pub seed: u64,
    pub size: Option<f32>,         // pins age_f * size_roll; None = derive from age and seed
}

/// Everything the traverse rules read about a body. Pure function of (Species, Individual).
#[derive(Clone, Debug, PartialEq)]
pub struct Traits {
    pub length_cm: f32,
    pub mass_kg: f32,
    pub girth_mult: f32,
    pub lean: f32,
    pub vigor: f32,
    pub squeeze_cm: f32,
    pub take_off_ms: f32,
    pub run_up_ms: f32,
    pub walk_ms: f32,
    pub run_ms: f32,
    pub abilities: Vec<sim::species::Ability>,
}
impl Traits { pub fn derive(s: &sim::species::Species, who: &Individual) -> Traits; }
```

### 7.2 Traverse API

```rust
pub struct Vec3 { pub x: f32, pub y: f32, pub z: f32 }          // z up; x,y as MapData

/// Built once per map: surfaces and candidate links, independent of any animal.
pub struct World3D { /* surfaces: Vec<Surface>, links: Vec<Link>, grid index */ }
impl World3D { pub fn build(map: &sim::map::MapData) -> World3D; }

pub struct SurfaceId(pub u32);
pub enum SurfaceKind { Ground, WaterSurface, FenceTop, Roof, Branch, WallFace, Pipe, Trunk }
pub struct Surface { pub kind: SurfaceKind, pub height: f32, pub poly: Vec<Vec2>, pub pitch_deg: f32 }

pub enum LinkKind {
    Walk,
    Climb { grip: Grip },                       // wall / pipe / trunk / fence side
    Jump { gap_m: f32, dz: f32 },               // roof<->roof, branch<->roof, fence top<->roof
    Squeeze { w_cm: f32, h_cm: f32 },           // opening in a fence, hedge base, drain mouth
    Drop { dz: f32 },
}
pub enum Grip { Rough, Smooth, Pipe { diameter_cm: f32, load_kg: f32 }, Trunk, Mesh }
pub struct Link { pub from: SurfaceId, pub to: SurfaceId, pub at: Vec3, pub kind: LinkKind }

pub enum Reason { TooWide, TooTall, GapTooWide, TooHeavy, NoAbility, TooSmooth, TooSteep }
pub enum Verdict { Clear { margin: f32 }, Stretch { margin: f32 }, No(Reason) }

/// The per-link question. Total, no randomness, no allocation.
pub fn judge(t: &Traits, link: &Link) -> Verdict;
/// A human line for the HUD, e.g. "hole 12 cm, you need 13.3 cm".
pub fn explain(t: &Traits, link: &Link) -> String;

pub struct Route { pub steps: Vec<(SurfaceId, LinkKind)>, pub cost: f32 }
/// Shortest route over links that are not `No`, cost = time (distance/speed; Stretch adds 0.8 s).
pub fn plan_route(w: &World3D, t: &Traits, from: Vec3, to: Vec3) -> Option<Route>;

/// Player-body controller; replaces the 2D `step_controller` in the sandbox.
pub enum Mode { Ground, Climbing { on: SurfaceId, along: f32 }, Airborne { vel: Vec3 }, Recovering { left_s: f32 } }
pub struct Body { pub pos: Vec3, pub heading: f32, pub mode: Mode }
pub struct Intent { pub dir: Vec2, pub run: bool, pub jump: bool, pub climb: bool }
pub struct StepReport { pub verdict: Option<(LinkKind, Verdict)>, pub landed: bool, pub blocked_by: Option<Reason> }
pub fn step_body(w: &World3D, t: &Traits, b: &mut Body, i: &Intent, dt: f32) -> StepReport;
```
`step_body` uses `judge` for every link attempt (jump key near an edge: take the best-angle arc against the
nearest `Jump` link's landing; climb key at a wall: `Climb`; walking into an opening: `Squeeze`), so the player
body and `plan_route` can never disagree.

### 7.3 MapData additions (`crates/sim/src/map.rs`)

```rust
pub enum RoofShape { Flat, Gabled, Hipped, Skillion }
pub struct Roof { pub shape: RoofShape, pub pitch_deg: f32, pub ridge_deg: f32 }   // ridge direction, degrees from +x
pub enum WallKind { Brick, Stone, Concrete, Glass, Metal, Wood, Plaster }

pub struct Building {
    pub kind: BuildingKind,
    pub footprint: Vec<Vec2>,
    pub height: f32,                 // total, as today
    pub eave_height: f32,            // NEW: where the wall ends and the roof starts
    pub wall: WallKind,              // NEW
    pub roof: Roof,                  // NEW
}

pub enum FenceMaterial { Wood, Metal, ChainLink, Brick, Stone, Hedge }
pub struct Fence {
    pub points: Vec<Vec2>,
    pub height: f32,
    pub material: FenceMaterial,     // NEW
    pub top_width_cm: f32,           // NEW: 0 = not walkable
}

pub enum OpeningKind { Gap, Hole }
/// A cut in fence `fence`, measured along its polyline in metres.
pub struct Opening { pub fence: u32, pub s0: f32, pub s1: f32, pub bottom_cm: f32, pub top_cm: f32, pub kind: OpeningKind }

pub enum PipeMaterial { Pvc, CastIron }
pub struct Drainpipe { pub pos: Vec2, pub building: u32, pub top_m: f32, pub diameter_cm: f32, pub material: PipeMaterial }
impl Drainpipe { pub fn load_kg(&self) -> f32 { match self.material { PipeMaterial::Pvc => 8.0, PipeMaterial::CastIron => 40.0 } } }

pub struct Tree { pub prop: u32, pub height_m: f32, pub trunk_radius_m: f32, pub crown_radius_m: f32, pub lowest_branch_m: f32 }

/// Precomputed alley crossing between two roofs; `from`/`to` are eave points on the facing edges.
pub struct RoofLink { pub a: u32, pub b: u32, pub from: Vec2, pub to: Vec2, pub gap_m: f32, pub dz: f32 }

pub struct MapData {
    /* existing fields ... */
    pub openings: Vec<Opening>,      // NEW
    pub drainpipes: Vec<Drainpipe>,  // NEW
    pub trees: Vec<Tree>,            // NEW
    pub roof_links: Vec<RoofLink>,   // NEW
}
```
Rules for the additions:
* `Default`/constructors set values that reproduce today's behaviour (`Wood`, `top_width_cm 9`, `Flat`, no openings);
  every existing map still validates.
* `validate()` rejects: an `Opening` whose fence index or `s0..s1` is out of range, `bottom_cm >= top_cm`, a pipe
  on a missing building, `eave_height > height`, a `RoofLink` with non-finite numbers.
* `content_hash()` and the map-hash line in the action log must include the new fields, or replay stays blind
  to them (the rule in `ARCHITECTURE.md` "Adding a module").
* `is_blocked` is unchanged; fences stay non-blocking for the sim (only the sandbox's `traverse` enforces them).
  That keeps the sim hash and existing logs untouched.
* Species data: `species.ron` gets `jump_ms: f32` (validated), `species.rs` parser accepts and requires it.

### 7.4 Mapgen additions

```rust
// crates/mapgen
pub fn derive_roof_links(map: &mut MapData);                     // from footprints, after fill
pub fn place_pipes_and_holes(map: &mut MapData, region_style: &Style, rng: &mut Pcg);   // inside fill.rs
pub fn sandbox_course(map: &mut MapData, seed: u64);             // only for --sandbox
```
Everything is seeded and iterated in index order, as `fill.rs` and `passages.rs` already do.

## 8. Build order and tests

1. `species.ron` + `jump_ms`; `traverse::Traits::derive` with unit tests that reproduce every number in section 5.
2. `judge` with tests that reproduce sections 4a–4c (margins 0.64, 1.20, 0.90, 3.26, 0.69; Biscuit at the
   2.0 m / -0.6 m gap is `Stretch`).
3. MapData types, `validate`, hashing; mapgen features and `sandbox_course`; tests: same seed, same map.
4. `World3D::build`, `plan_route` (Biscuit routes round the hole over the fence top; Pip goes through it).
5. `step_body` replaces `step_controller` in the sandbox; HUD line from `explain`.
6. Parametric models.

Open numbers to tune by play (all in one `tuning` struct, not scattered): the 1.15 clear margin, the 0.8 s
recover, `jump_ms` per species, the 0.08 cap-width ratio, PVC load 8 kg.

## 9. As built (`crates/traverse`)

Implemented: `Traits::derive`, the roster (in Rust, `traverse::roster()`, not a RON file), `judge`/`explain`, `World3D::build`
(including derived roof links), `step_body` (walk, sneak, squeeze, fence-top running, climbing, jumping, mantling, falling) and
the sandbox course (`traverse::course::add_course`). Differences from the sections above:

* `Building` gains only `wall`; roof shape and eave height stay derived by `sim::map::pitched_roof`, so there is one source of
  roof heights. Fences gain `material` and `top_width_cm`; `MapData` gains `openings`, `drainpipes`, `trees`, `roof_links`
  (all validated and hashed). `species.ron` has the required `jump_ms`.
* A `Prop::Tree` without a `Tree` record gets the default tree (9 m, canopy 5.4 m).
* An authored individual (`size: Some`) has no seed rolls; vigor and size rolls apply only when `size` is `None`.
* Not built: `plan_route`, the parametric models.
* Mapgen now emits openings, entrances, pipes, tree records and roof links (`docs/maps/routes.md`). Roof-link derivation lives in
  `sim::map::derive_roof_links` (mapgen and `World3D::build` share it; the world derives them itself when `MapData::roof_links` is empty).
  `traverse::coverage` (`reach.rs`) floods the ground per individual with the same `judge` rules and is what the route tests use.
* Tests: `crates/traverse/tests/{movement,fuzz,build_time}.rs`. The build-time limit (1 s) is enforced in release builds only
  (`cargo test --release -p traverse`); the 800 m world builds in about 45 ms.

## 10. Driving it in the sandbox (`crates/client/src/drive.rs`, `reach_view.rs`, `sandbox.rs`)

`--sandbox` now moves the animal with `traverse::step_body` at a fixed 60 Hz tick; the old flat controller stays only for its tests.
The sandbox map gets the course (section 3) on a flat grass patch near the spawn (`sandbox::course_origin`).

| Key | Does |
|---|---|
| WASD, Shift, Ctrl | walk relative to the camera, run, sneak |
| Space | the one jump key: takes the roof gap ahead with the best arc if there is one, else a plain hop |
| (walk into it) | auto-mount: pushed up against a fence, wall or pipe for 0.12 s, or heading at a tree or pipe, the animal climbs it if its body can; a refused squeeze does not turn into a climb |
| Tab, 1-9 | next roster individual, or that one; the model is swapped and the body stands where the last one stood (or back at the start if it cannot stand there) |
| G | reach view: blue = ground, roofs, fence tops and canopies this body can get to; red = cannot (`reach_view.rs`, the same flood the route tests use) |
| L, O | roster ledger (mass, squeeze, take-off, run, level gap reach, hop-up, ground reached, roofs reached), O cycles the sort column |
| F3 | detail overlay: body numbers, mode, last six log lines |

What is on screen unasked is one panel: who, where (ground, fence, tree, roof N), the last move's verdict in the `explain` words
("hole 12 x 20 cm, you need 13.3 x 17.2 cm") for four seconds, and the keys. The rest sits behind G, L and F3.

**Camera.** The follow camera pulls in where its line to the animal would enter a building and is lifted 10 cm over a roof it
would graze (`drive::clear_camera`), both before and after easing. "Building" means everything drawn (`drive::solids_over`):
walls and roof over the footprint, a pitched roof's overhang from the eave up to the roof surface (found from the
`pitched_roof` corner quad, not the wall footprint), a flat roof's parapet, and the chimney or rooftop units
(`world_mesh::roof_boxes`, shared with the mesh). The line cut, the lift and the audit all use that one test.
Every frame it is checked against those volumes;
`sandbox: camera inside a building or roof: 0 of N frames` is printed on exit.

**Log.** Every transition is a line: `transition ground -> fence (climb)`, `alley jump: gap 2.3 m, you reach 2.8 m: you make it`,
`refused squeeze: ...`, `refused alley jump: ...`, `gait run -> sneak`, `roster switch: Biscuit -> Pip`.

**Scripted run.** `--sandbox --script course [--animal NAME] [--press SECS:TAB] [--shot-on roof@2:FILE.png]` walks the course
(garden, hole, fence, tree, roof, alley jump, roof, sneak) with the same legs for every animal and exits 1.5 s after the last one.
Squirrel run: `docs/sandbox/driving/run-pip.log` (35 s); fat raccoon with a Tab press: `run-biscuit.log`. Pictures in the same folder:
`camera-on-roof.png`, `reach-biscuit.png`, `reach-pip.png`, `ledger.png`.
`cargo test --release -p urban_life` runs both scripts headless at 1/60 s frames and asserts the log lines and zero camera frames inside buildings.

Found on the way: `World3D::stand_height` only counted a canopy within the trunk radius, so a tree top could not be stood on;
it now uses the crown radius (`World3D::canopies_at`).
