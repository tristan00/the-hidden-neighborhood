# Three soft cartoon styles, compared

The three directions from `docs/sandbox/style-research.md` are built as engine styles (`crates/client/src/engine/styles.rs`),
covering the world's colours, the animal, the sky and the lighting, and are switchable in the sandbox (`V`, or
`--style ID`). The old realism look is the fourth column, as the baseline.

| Style id | Direction | What it is |
|---|---|---|
| `pastel` | B in the research: flat pastel + AO | Brighter, creamier colours, strong soft ambient light, screen-space ambient occlusion, a gentle lilac lift in the shade. No lines, no ramp. |
| `toon` | A: toon ramp + outlines | Four soft steps of light, a plum ink line where depth jumps, candy-bright colours, blue-violet shade. |
| `painterly` | C: gradient painterly | Smooth warm-light / cool-shade gradient by luminance, coloured shadow lift, thick tinted fog, a faint pigment line, a little paper grain. |
| `realism` | the old default | Unchanged render. |

## The pictures

The same three views, day (13:00) and night (23:00), in each style: `<style>-<view>-<day|night>.png`, 24 files, taken by
`pwsh tools/capture_styles.ps1` on `london-hackney` (800 m, raccoon). The views:

| View | Where | What it is for |
|---|---|---|
| street | `--at 394,402 --heading 80` (the spawn) | animal on a pavement, road, kerb and a terrace across the street |
| garden | `--at 74,372 --heading 135 --cam-distance 4` | a yard between a wooden fence run and a house, a tree, grass and a pond |
| rooftop | `--at 440,343 --heading 315 --cam-distance 5 --cam-pitch 25 --cam-eye 0.5` | animal on a flat roof edge, looking over the drop to the street and a park |

Side by side (top left realism, top right pastel, bottom left toon, bottom right painterly):

| | Day | Night |
|---|---|---|
| street | `sheet-street-day.png` | `sheet-street-night.png` |
| garden | `sheet-garden-day.png` | `sheet-garden-night.png` |
| rooftop | `sheet-rooftop-day.png` | `sheet-rooftop-night.png` |

Every capture is one process start to exit: load, 4 s of run, a screenshot, exit. The wall time of each is in
`capture-times.txt`: all 24 are between 9.7 and 10.0 s (the limit is 60 s).

## Frame cost

p99 frame time from a 45 s sandbox run of each style (`tools/measure_styles.ps1`, which calls `tools/measure_sandbox.ps1`):
`london-hackney`, 800 m, release build, 1280x720 window, RTX 5090, hour 13, the street view and the garden view, three
runs each, **median of the three p99s** (the individual runs are in `frame-times-*.txt`).

The machine is shared: other agents' runs use the GPU and CPU at the same time, and a single run can land on a bad stretch
(one realism run and one pastel run in the street set show a p99 of 17 ms for that reason; the medians drop them). The
second pair of columns is the same runs with `--no-vsync`, two runs each (median of two is the lower), because at 144 Hz
vsync every frame is 6.95 ms and the numbers cannot tell styles apart.

| Style | p99 street, vsync | p99 garden, vsync | p99 street, no vsync | p99 garden, no vsync | Budget (`audit.md`) |
|---|---|---|---|---|---|
| `realism` | 7.75 ms | 7.56 ms | 3.90 ms | 3.84 ms | p99 < 33 ms |
| `pastel` | 7.66 ms | 7.56 ms | 3.49 ms | 3.58 ms | p99 < 33 ms |
| `toon` | 7.67 ms | 7.54 ms | 3.85 ms | 3.84 ms | p99 < 33 ms |
| `painterly` | 7.49 ms | 7.51 ms | 3.75 ms | 3.83 ms | p99 < 33 ms |

Draw calls in view are 137 (street) and 178 (garden) in every style: styles add no meshes. The extra cost of a soft style
is one full-screen pass (the post pass; SSAO for `pastel`) and no MSAA plus FXAA, and at 1280x720 on this GPU none of that
is measurable against the noise: all four are within 0.5 ms of each other, a tenth of the budget. It will cost more on a
weaker GPU or at 4K (a full-screen pass scales with pixels); the research's estimate of 0.2-1 ms per pass at 1080p on a
mid GPU stands, and was not measured here.

## Judgement

Scores 1 (poor) to 5 (excellent), from the 24 pictures. Frame cost is 5 for every style: the differences are inside the
noise and all are far inside the budget, so it does not separate them.

| Style | Cuteness | Polish | Readability: fences, roof edges, walls | Frame cost | Total |
|---|---|---|---|---|---|
| `realism` | 1 | 3 | 2 | 5 | 11 |
| `pastel` | 4 | 3 | 3 | 5 | 15 |
| `toon` | 4 | 4 | 5 | 5 | **18** |
| `painterly` | 3 | 2 | 2 | 5 | 12 |

* **`realism`** is clean, but flat grey and low-contrast: it is the least cute and the walls and the road are the same
  value, so edges are read from shadows alone.
* **`pastel`** is the softest and the friendliest by day; the AO shows as soft shade under window sills (rooftop day sheet). It is the weakest of the three at telling things apart: a tan fence on tan ground, a
  grey roof on a grey road have no line between them, and at night the animal is a pale ghost. Its look is the one most
  dependent on the map's colours being authored well.
* **`toon`** is the brightest and the crispest. The ink line gives every fence top, roof edge, wall corner, tree and the
  animal a clear silhouette at a glance, which is the main thing the player needs from an animal's-eye camera, and four soft
  steps of light read as a toy, not a mock-up. Its faults are fixable at the cause and are named in the style guide: thin grass is inked
  solid, shade can still go very dark on dark map colours, and at night the ink disappears into the dark.
* **`painterly`** has the nicest light by day (warm highlight, cool shade) but is the muddiest: low contrast, so edges and
  gaps have the least definition of the three, and the grain is noisy at night. It needs the most hand-painted assets to
  pay off, which the research already warned about.

## Decision

**`toon` is the default.** `DEFAULT_STYLE_ID = "toon"` in `engine/style.rs`, first in the V cycle, and `ActiveStyle::default`
uses it, so the game and the sandbox start in it with no flag. `--style realism` selects the old look. The style guide is
`docs/sandbox/style-guide.md`; it fixes the palette, shapes, outlines, lighting, the do/don't rules and how gaps and
holes read, and lists where the running product breaks them today.

## Re-running

```
cargo build --release -p urban_life
pwsh tools/capture_styles.ps1                       # 24 captures + capture-times.txt
pwsh tools/contact_sheet.ps1                        # the six sheets
pwsh tools/measure_styles.ps1 -View street -Runs 3  # frame-times-street.txt (add -NoVsync for the uncapped pair)
```
