# Soft, cute, cartoonish render styles in Bevy 0.20 — desk research

Scope: desk report only. Nothing here was benchmarked. **All frame-cost numbers are my estimates from how the techniques work, not measured or sourced figures**; no source found gives ms costs for these effects in Bevy. Prototypes should measure them.

## Evidence quality (read first)

| Claim | Support |
|---|---|
| Bevy 0.20 released 2026-10-08; headline is rewritten Solari path tracer (macOS/Metal), WESL shader adoption | Secondary coverage only ([AlternativeTo](https://alternativeto.net/news/2026/10/bevy-0-20-brings-major-rendering-shading-and-ui-enhancements-to-open-source-game-engine/), [Byteiota](https://byteiota.com/bevy-0-20-solari-macos-wesl-shaders/), [Bevy 0.20 post](https://bevy.org/news/bevy-0-20/) — search returned the URL but I did not read its full text). The [0.19→0.20 migration guide](https://bevy.org/learn/migration-guides/0-19-to-0-20/) looked like a placeholder. **Re-verify API names against 0.20 docs before prototyping.** |
| Bevy 0.19 added contact shadows (`ContactShadows` camera component, per-light `contact_shadows_enabled`; screen-space raymarch; TAA helps) | Moderate: [GameFromScratch](https://gamefromscratch.com/bevy-0-19-released/), [official example](https://bevy.org/examples/3d-rendering/contact-shadows/), [AlternativeTo 0.19](https://alternativeto.net/news/2026/6/bevy-0-19-brings-next-gen-scenes-faster-rendering-contact-shadows-and-new-feathers-widgets/) |
| Bevy has SSAO (`ScreenSpaceAmbientOcclusion`, quality presets; Custom slice_count trades noise vs. performance) | Good: [ssao example](https://www.github.com/bevyengine/bevy/blob/main/examples/3d/ssao.rs), [docs.rs source](https://docs.rs/bevy/0.17.3/src/ssao/ssao.rs.html). Interaction with custom materials unconfirmed. |
| `ExtendedMaterial`/`MaterialExtension` modifies StandardMaterial's PBR shader; plain `Material` can override the fragment shader | Good: [extended material example](https://bevy.org/examples/shaders/extended-material/), [screenspace texture example](https://bevy.org/examples/shaders/shader-material-screenspace-texture/) |
| Irradiance volumes (ambient cubes), light probes and lightmaps exist; don't double-add diffuse where lightmapped | Moderate/weak: [bevy_light probe source](https://docs.rs/crate/bevy_light/0.19.0-rc.2/source/src/probe.rs), [mixed lighting example mirror](https://git.adamlamers.com/PublicArchive/bevy/src/branch/create-pull-request/patch/examples/3d/mixed_lighting.rs) (unofficial mirror) |
| Community Bevy toon/outline crates exist but lag versions | [bevy_outline_post_process](https://docs.rs/bevy_outline_post_process) (Bevy 0.14, whole-screen only), [bevy_edge_detection_outline](https://rust-digger.code-maven.com/crates/bevy_edge_detection_outline) (0.17.2+, depth/normal/colour), [bevy_simpletoon](https://docs.rs/crate/bevy_simpletoon/0.1.4) (0.15/0.16). None confirmed for 0.20 — treat as reference code to port. |
| Inverted-hull outline: cheap, fails on hard edges/concavities | Good but non-Bevy: [Kodeco UE4 tutorial](https://www.kodeco.com/92-unreal-engine-4-toon-outlines-tutorial), [Flax tutorial](https://docs.flaxengine.com/manual/graphics/tutorials/additional-render-pass.html). No Bevy-specific example found; needs a custom material with front-face culling + normal extrusion. |

Cost baseline (my assumption): a full-screen pass at 1080p is roughly 0.1–0.5 ms on a mid desktop GPU, more on integrated/mobile. Inverted hull adds one extra draw per outlined mesh (different material, so not batched with the original). A depth/normal prepass re-draws opaque geometry once.

## Directions

### A. Toon ramp + outlines (Wind Waker / Zelda-like)
- **References:** Wind Waker. A forum reply claims a step function rather than a gradient ([Unity forum](https://discussions.unity.com/t/single-shade-toon-cast-and-received-shadows-for-a-stylized-look/666395), anecdotal); general background on [Wikipedia: Cel shading](https://en.wikipedia.org/wiki/Cel_shading). Hard-edged cel with black outlines reads "cartoonish" more than "soft", so use a softened ramp.
- **Bevy work:** `ExtendedMaterial<StandardMaterial, ToonExt>` with a WGSL/WESL fragment that quantises N·L through a 2–4 step ramp texture (smoothstep edges for softness), keeping Bevy shadows. Outlines either (1) post-process: depth+normal prepass and a full-screen Sobel pass (port [bevy_edge_detection_outline](https://rust-digger.code-maven.com/crates/bevy_edge_detection_outline)), or (2) inverted-hull material.
- **Expected cost (estimate):** shading adds no draws. Post outline: +1 prepass (~+1× opaque geometry) and +1 full-screen pass (~0.2–0.5 ms). Inverted hull: +1 draw per outlined mesh, no prepass.
- **Risks:** post outlines can't be per-object ([bevy_outline_post_process](https://docs.rs/bevy_outline_post_process)); hull gaps on hard-edged low-poly meshes; crates are version-stale; thickness varies with distance.

### B. Flat pastel + baked / screen-space AO (Animal Crossing-like softness)
- **References:** Animal Crossing: New Horizons — CEDEC talk reported simplified, gameplay-prioritised detail ([GoNintendo](https://gonintendo.com/stories/368281-animal-crossing-new-horizons-dev-team-talks-about-series-innovat)); fans describe a plasticine feel ([Bell Tree thread](https://www.belltreeforums.com/threads/a-hot-take-on-the-nh-art-style.476780)). Rendering specifics are thin and secondary; I could not confirm Nintendo's techniques.
- **Bevy work:** mostly stock `StandardMaterial` with high roughness and pastel base colours, strong ambient fill, soft shadows; `ScreenSpaceAmbientOcclusion` (depth+normal prepass; TAA to denoise) and/or `ContactShadows`; AO baked into vertex colours or lightmaps in the DCC tool; optional irradiance volume; mild bloom, soft tonemapper, tinted fog.
- **Expected cost (estimate):** lowest. No extra draws except the prepass (~+1× geometry depth/normal) plus SSAO/TAA full-screen passes (~0.3–1 ms at 1080p; Custom slice_count scales it). Baked AO is free at runtime.
- **Risks:** SSAO/MSAA/TAA interplay; SSAO on custom materials unconfirmed; flat colour looks bland without good palette and AO authoring (art-dependent); Bevy lightmap workflow is heavy.

### C. Gradient painterly (storybook / Ghibli-like)
- **References:** hand-painted gradient-lit games. I found **no sourced technical breakdown**, so reference mapping is unsupported; gather art references manually. Technique background: [Wikipedia: Cel shading](https://en.wikipedia.org/wiki/Cel_shading) and the [extended material example](https://bevy.org/examples/shaders/extended-material/) for the Bevy hook.
- **Bevy work:** `ExtendedMaterial` mapping wrapped diffuse lighting through a 1D colour-gradient LUT (warm light / cool shadow hue shift), hand-painted low-frequency textures, vertex-colour tint, gradient fog, bloom; optional full-screen paper/brush noise or Kuwahara-style filter.
- **Expected cost (estimate):** LUT sample per fragment is negligible, no extra draws. Kuwahara filter: one full-screen pass, ~0.5–2 ms at 1080p depending on kernel radius.
- **Risks:** biggest art-pipeline dependency; post filters shimmer in motion; WGSL→WESL porting churn in 0.20.

### D. Clay / plasticine
- **References:** the plasticine description of AC:NH ([Bell Tree thread](https://www.belltreeforums.com/threads/a-hot-take-on-the-nh-art-style.476780)); Digital Foundry's AC:NH analysis exists ([Nintendo Life summary](https://www.nintendolife.com/news/2020/03/video_digital_foundry_delivers_its_verdict_on_animal_crossing_new_horizons)) but I saw only its intro.
- **Bevy work:** `StandardMaterial` with fake subsurface (wrapped diffuse + fresnel rim in `ExtendedMaterial`), tiling fingerprint/noise normal map, bevelled meshes, SSAO + contact shadows, depth of field, grain; irradiance volume for soft bounce ([source](https://docs.rs/crate/bevy_light/0.19.0-rc.2/source/src/probe.rs)). Solari path tracing (0.20 headline, [Byteiota](https://byteiota.com/bevy-0-20-solari-macos-wesl-shaders/)) would give true soft GI but is hardware-gated and far too costly for this target.
- **Expected cost (estimate):** SSAO + contact-shadow raymarch + DOF ≈ 3 extra full-screen passes plus prepass (~0.7–2 ms at 1080p); normal-map sampling negligible.
- **Risks:** depends on modelling/texture authoring; fake SSS can look greasy; stacked screen-space effects add cost and noise.

## Recommendation: prototype B, A and C

1. **B — Flat pastel + AO (first).** Lowest cost and risk, uses stock, documented Bevy features, delivers "soft, cute" directly, and is the baseline for comparing the others.
2. **A — Toon ramp + outlines, with a softened ramp.** Best-understood technique family and the clearest cartoon read; existing crates give porting starts. Try both outline methods and choose on cost and quality.
3. **C — Gradient painterly.** Most visually distinct from A and B, mostly a runtime-cheap material/LUT change; tests early whether gradient-mapped light feels softer than ramps. Keep the Kuwahara filter optional.

**Not first: D (clay).** It overlaps B plus extra screen-space passes, so it costs the most for a look largely reachable by B with a fresnel rim and bevelled meshes. Fold D's cheap parts into B.

## Open items for the prototypes
- Confirm 0.20 API names (WESL import syntax, prepass components, `ExtendedMaterial`) from the official post and docs.
- Measure real frame time (Bevy diagnostics / GPU timestamps) on target hardware and replace the estimates above.
- Check SSAO and contact shadows against `ExtendedMaterial` meshes.
