# Style guide: soft toon diorama

The game's default look is **`toon`**: a stylised low-poly diorama drawn as a soft cartoon. Warm cream sun, blue-violet
shade, a plum ink line round things, four soft steps of light, candy-bright colour, and at night a deep violet blue lit
by amber windows. It replaces the old realism look (`--style realism` still selects that one).

Why this and not the other two is in `docs/sandbox/styles/README.md`, with all four looks side by side and the frame
cost. In one line: it is the only one of the three that draws the edges the player has to read (fence tops, roof edges,
wall corners, gaps), and it is as cheap as the others.

Everything here that has a number or a colour is in code, `crates/client/src/engine/look.rs`, and the default style
(`engine/styles.rs::toon`) is built from it. A test (`the_style_guide_lists_every_palette_entry_and_value`) fails if this
page and the code disagree, so change them together.

## Who it is for, and the mood

A cosy comedy heist (VISION.md: "nobody is ever attacked", "stylised low-poly diorama at night: warm window light,
sodium streetlamps, cool moonlit shadow, chunky readable silhouettes"). The player is a small animal looking up at a big
street, so the picture has to be (1) friendly, (2) readable at a glance from animal height, and (3) still a place you
could believe in. Think a toy street under a lamp, not a photograph and not a flat-shaded mock-up.

## Palette

Two kinds of entry. A **swatch** is a colour a thing should read as (sRGB). The world-style task authors the map's vertex
colours towards these. A **tint** is a multiplier the style applies to whatever the geometry carries (linear RGB, 1 = no
change).

### Swatches

| Name | Hex | Used for |
|---|---|---|
| `INK` | #3F284F | every outline; the deepest any colour may go (never black) |
| `GRASS_LIT` | #B4E37A | grass and parks in light |
| `GRASS_SHADE` | #5FA58B | the same grass in shade: bluer, not darker grey |
| `PAVEMENT` | #FFF1D8 | pavements, kerbs, steps, roof-edge caps |
| `ROAD` | #C0B6BD | road surface (lilac grey, the quietest colour on the map) |
| `WALL_PERIWINKLE` | #ABB7DC | walls, cool family |
| `WALL_CORAL` | #E78E90 | walls, warm family (brick) |
| `WALL_BUTTER` | #F2D58A | walls, light family (render, stone) |
| `FENCE_WOOD` | #E0AD87 | wooden fences; hedges use `GRASS_SHADE` |
| `WATER` | #6CC4D0 | ponds, puddles, canals |
| `CANOPY` | #58B968 | tree crowns and bushes in light |
| `SKY_HORIZON` | #CFE3FF | day sky at the horizon |
| `SKY_TOP` | #78BEFF | day sky overhead |
| `WINDOW_GLASS` | #85AAED | unlit window glass by day |
| `WINDOW_GLOW` | #FFD27A | lit windows and lamps at night: the warmest, brightest thing |
| `GAP_RIM` | #FFF1D8 | the lit lip of a gap an animal can pass |
| `WAY_IN` | #FFC857 | a small warm accent inside a gap an animal can pass; used nowhere else |

Rules for colour:

* **Homes wear what they are made of** (`paint::facade`): brick in reds, browns and buff with pale mortar courses; lap
  siding in soft painted colours with a shadow line under each board and pale corner boards; render in creams, ochres
  and pale blues; stone a warm grey. The map decides the material per house from OSM's `building:material` or the local
  mix (`mapgen::build::facade_material`), so Plano reads as brick, Minneapolis as siding, Sacramento as stucco. Pitched
  roofs take the local roofing (`paint::roof_for`: asphalt shingle, slate, clay tile) with course lines along each face.
  Other buildings keep the **three families of wall** (cool, warm, light), alternating along a street.
* **Saturation is high but value is high too**: every surface in light sits between 55 % and 95 % brightness. Nothing is
  pure white (the brightest is `PAVEMENT`, cream) and nothing is black (the darkest is `INK`).
* **The road is the quietest colour**, the animal and the things it can use (doors, bins, gaps) the loudest.
* **Warm = light, cool = shade, everywhere.** Never a grey shadow, never a brown one.

### Tints

| Name | Linear RGB | What it does |
|---|---|---|
| `MAP_TINT` | 1.4, 1.32, 1.3 | multiplies the map's vertex colours: brighter, a touch warm |
| `ANIMAL_TINT` | 1.35, 1.28, 1.22 | multiplies animal and person colours: lighter than the world around them |
| `WATER_TINT` | 0.9, 1.4, 1.7 | multiplies water: cool and clear |
| `SUN_TINT` | 1, 0.96, 0.88 | the sun is warm cream; the moon keeps its blue under the same tint |
| `AMBIENT_TINT` | 0.95, 0.98, 1.05 | sky light fills shade with blue |
| `SKY_MIX` | 0.9, 1, 1.15 | the clear colour is pulled towards this product by `SKY_PULL` |
| `SKY_ZENITH` | 0.55, 0.7, 1 | the dome's top as a multiple of its horizon colour: deeper and bluer overhead |
| `SHADE` | 0.95, 0.96, 1.03 | shadows lean blue-violet |
| `LIGHT` | 1.05, 1, 0.94 | highlights lean warm |
| `LIFT` | 0.15, 0.1, 0.3 | the colour dark areas are pulled toward: violet, never grey or black |

## Shape language

* **Chunky and few, but recognisable.** Big flat planes, bevel-free corners, trees as one or two faceted blobs on a
  straight trunk. A thing keeps the few shapes that say what it is: a car has a hood, a sloped windscreen, a cabin and
  round wheels (sedan, SUV or pickup); a home has window frames, a garage door where a driveway meets it, shutters
  where the place has them; a chain-link fence is see-through mesh, railings are bars, a hedge is a leafy row along its
  line. Detail beyond that comes from colour, not geometry.
* **Silhouette first.** Anything the player must use or avoid (fence top, roof edge, step, bin, door, gap) is read from
  its outline alone with the colours turned off. If it is not, change its shape before its colour.
* **Round the animals, square the world.** Animals and people are the only soft, round forms in the picture; everything
  else is planar. That is what makes them the subject.
* **Windows are always the same size to the eye**: about one quarter of a floor's height wide, in a regular grid. The grid
  is how a player counts storeys and judges a climb.

## Proportions and scale

* Everything is true scale in metres (a fence is 1.8 m, a kerb 14 cm). The look is **not** allowed to cheat sizes: the
  traversal rules depend on them.
* **Animal-eye camera** (follow camera: 1.4-4.5 m behind, 0.2-0.6 m up, 57 degrees field of view). At that height a
  fence panel fills the screen, so a panel's colour must be calm and its top edge must be inked.
* Lines are `OUTLINE_PX` = 1 pixel wide at 720p-1080p, fading out between 45 m and 170 m. Close things are drawn like a
  picture book, the far city like a backdrop.
* A swatch patch should be at least about 40 cm across in the world before it earns its own colour; smaller things take
  the colour of the surface they sit on (kerb, step) or the ink.

## Materials

* **Everything is matte** (roughness 1, reflectance 0.02). No specular highlights on the map, anywhere. Water is the one
  exception: roughness 0.3, a little sheen, so a puddle reads as wet.
* **No textures, no normal maps.** Flat vertex colour only, so the toon ramp is the only shading.
* Animals get a flat glow (`ANIMAL_GLOW` = 0.05 linear grey) so they never fall into a shadow. It is not a rim light and
  not an outline; do not add either.

## Lighting and mood

* **One light source** (sun by day, moon by night) plus a sky-blue fill (`AMBIENT_TINT`). Shadows are on, a little soft.
* **Four soft steps of light** (`RAMP_STEPS` = 4). Each step's edge is soft (`RAMP_SOFTNESS` = 0.14), the ramp is mixed in
  to `RAMP_MIX` = 0.85 and the darkest step by day never goes below `RAMP_FLOOR` = 0.5 of the brightest. By night nothing is stepped:
  the ramp fades out below a luminance of about 0.12, so the dark stays smooth and the lines and the warm windows carry
  the picture.
* **Day**: warm cream light, blue shade, a pale sky blue to a deeper blue overhead (`SKY_HORIZON` to `SKY_TOP`).
* **Day** sun is `DAY_SUN` = 0.72 times the realism look's, so roofs, pavement and road at midday stay in their swatch
  instead of washing out to white.
* **Night** is deep violet-blue (ambient is `NIGHT_AMBIENT` = 2.6 times the realism look's). The warmest, brightest things
  are lit windows and lamps (`WINDOW_GLOW`, always amber, never white). The animal is the only other thing lighter than its
  surroundings.
* The sky and the fog are pulled `SKY_PULL` = 0.4 of the way to `SKY_MIX`. Distance fog takes the sky colour, never grey. Bloom is low (0.08): lamps glow a little, nothing blooms.

## Outlines

* Colour `INK` (a plum, not black), width `OUTLINE_PX` = 1, drawn where depth jumps (the second difference of depth, so a
  flat floor never gets lines): silhouettes against what is behind them, fence and roof edges, the edge of one wall in
  front of another.
* Threshold `OUTLINE_THRESHOLD` = 0.1; fade `OUTLINE_FADE_NEAR_M` = 45 to `OUTLINE_FADE_FAR_M` = 170 m.
* **Not outlined**: creases where two surfaces meet at an angle at the same depth (a wall meeting the ground: the colour
  change does that), the sky, anything farther than the fade.
* **Thin things** (grass blades, wires, rails) are narrower than the line. Today they come out as ink slivers (see
  "Where the running product breaks this", below); the rule is that a feature narrower than about 3 px at the animal's
  camera is drawn in its colour with no outline.

## Gaps and holes

A gap is the one thing in this world a player must find, so it is the only place the style is allowed to draw
attention to itself.

* **Read as an opening, not a missing wall.** Through a hole you see whatever is behind it (the next yard, the street),
  lit normally, with the ink line running all round the rim. Nothing is filled black, because black reads as a texture
  and not a hole.
* **A gap an animal can pass** (fence hole, squeeze, drain, gap under a gate) has a lit lip: a `GAP_RIM` band 3-5 cm
  wide on the bottom edge, and a small `WAY_IN` accent (a short warm mark on the far side) so it is findable from
  3 m. `WAY_IN` is used for nothing else, ever.
* **A gap an animal cannot pass** (a chain-link square, a window) has the ink rim and nothing else.
* **Fence gaps and missing boards**: the gap's width is the true width. Never widen a gap to make it read; thin it with
  the rim colour instead.
* **Roof-to-roof gaps** (alleys): the roof edges on both sides carry a `PAVEMENT` cap 20 cm deep, so the two take-off
  edges are the lightest thing in the view, and the drop between them is `GRASS_SHADE`/`SHADE`-tinted ground fading into
  the sky colour with distance, not into black. The ink line runs along both edges.
* **Drops** (a ledge, the edge of a roof): the same cap, and the depth line below it does the rest.
* The map today has no fence openings (`MapData::openings` is empty on `london-hackney`, `docs/sandbox/audit.md`), so none
  of the pictures in `docs/sandbox/styles/` show one; these rules are for the world-style task to apply.

## Do and don't

| Do | Don't |
|---|---|
| Colour surfaces from the swatches; push warm into light and cool into shade | Use grey, brown or black for shadow, or any pure white |
| Keep geometry as simple as it is now and let outlines and colour carry detail | Add bevels, trim, normal maps or textures |
| Ink anything the player must read (fence tops, roof edges, steps, gaps) | Outline thin features (grass, wires) or lines closer than 3 px |
| Make the animal the lightest, roundest thing in a shadowed view | Give the animal a rim light or an outline of its own |
| Fade lines and detail with distance | Draw the far city with the same lines as the near street |
| Light night with amber windows and lamps against violet | Light night with white or grey ambient |
| Keep true scale; change colour, not size, to make something readable | Widen a gap or thicken a fence for readability |
| Add a style by writing one `Style` value and registering it | Branch the world meshes per style |

## Reference images

All in `docs/sandbox/styles/`, `toon-` prefix, taken by `tools/capture_styles.ps1`. The side-by-side sheets
(`sheet-<view>-<day|night>.png`) show the same view in every style.

| Rule | Picture |
|---|---|
| Palette, soft steps, warm light and cool shade, readable fence run | `toon-garden-day.png` |
| Roof edge, wall corners, a drop to the street, cap and ink | `toon-rooftop-day.png` |
| Animal at street level, pavement and road | `toon-street-day.png` |
| Night: violet blue, amber windows, no stepping | `toon-street-night.png`, `toon-garden-night.png` |
| Night from a roof | `toon-rooftop-night.png` |
| What the other directions look like | `sheet-garden-day.png`, `sheet-rooftop-day.png`, `sheet-street-night.png` |

## Where the running product breaks this style

Judged on the captures taken before the world was repainted. Items 2, 3, 4, 5, 7 and 8 are fixed in the build that
carries `docs/sandbox/neighbourhood/` (thin things skip the outline; windows, walls, caps, fences, openings come from the swatches).
Items 1 and 6 stand.

Each item is a rule above, the picture it shows in, and the cause, so it can be fixed at the cause.

| # | Where it breaks | Rule broken | Seen in | Cause and who fixes it |
|---|---|---|---|---|
| 1 | The shade polygon on the lawn is a dark grey-teal, close to black, and the animal standing in it is a pale ghost with dark legs | "Never a grey shadow", "the animal is the lightest thing", shade never below `RAMP_FLOOR` | `toon-street-day.png` | The map's grass is dark green and the sun shadow takes it to a luminance under 0.06, where the ramp floor has faded out (it fades so that night is not lifted). World-style task: lighter, bluer vertex colours for ground; or a floor that follows daylight instead of luminance (engine) |
| 2 | Grass blades are inked solid, so a lawn is a spray of dark slivers, and blade tips on the pale lawn read as dirt | "Thin things are not outlined" | `toon-garden-day.png` | Blades are about 1-2 px wide and the line is 1 px with a 1 px search offset on each side. Engine: skip the outline for blade meshes (a role or a depth-bias flag); not done |
| 3 | Window panes are navy with black mullions | "Nothing is black", windows are holes in the colour | `toon-street-day.png`, `toon-rooftop-day.png` | Most likely the window mesh carries near-black vertex colours, which the 1.4 tint leaves dark (not checked in `world_mesh.rs`). World-style task: window colours from `WINDOW_GLASS` |
| 4 | A roof edge is one thin ink line: the roof top and the road below are the same grey-lilac, so the drop barely reads, and there is no `PAVEMENT` cap | "Roof edges carry a cap", "drops" | `toon-rooftop-day.png` | The roof mesh has no cap band and its colour is `ROAD`-like. World-style task (cap geometry and colour) |
| 5 | One wall is a saturated cobalt, brighter and more purple than `WALL_PERIWINKLE`; other walls are almost white | "Three families of wall", values 55-95 % | `toon-rooftop-day.png` (left), `toon-street-day.png` | Most likely the walls carry realism-era greys and blue-greys; the 1.4 tint and the shade grade push the shaded ones to cobalt and the lit ones to cream (not checked per wall). World-style task: author wall colours from the three wall swatches |
| 6 | At night the ink line disappears against the dark ground and walls, so a roof edge or a fence top is not outlined in the picture | "Ink anything the player must read" | `toon-rooftop-night.png`, `toon-garden-night.png` | `INK` (#3F284F) is nearly the night ground colour. Not a bug in the style, a limit of it: at night edges must be read by lit caps (`PAVEMENT`) and by lit windows, which is more reason for the cap in 4. Engine could brighten the line at night; not done |
| 7 | Hedges and trees are dark green with no visible ink along their top, the fence is one flat tan | "Silhouette first" | `toon-garden-day.png` | Fence boards are not separated in colour; the vertical posts are the only structure. World-style task (board colour variation, a lighter top board) |
| 8 | There are no fence openings on the map, so the gap rules have never been drawn | "Gaps and holes" | none | `MapData::openings` is empty on this map. Applied by the world-style task |


## How to change it

* Palette and shared numbers: `engine/look.rs`, then this page. `cargo test -p urban_life engine` checks they match.
* A new look: a `Style` value in `engine/styles.rs`, registered in `all()`, selected with `--style ID` or V; capture it with
  `pwsh tools/capture_styles.ps1 -Styles ID` and measure it with `pwsh tools/measure_styles.ps1`.
* Which style is the default: `DEFAULT_STYLE_ID` in `engine/style.rs` (and it must be first in `styles::all()`).
