# Stylised 3D neighbourhood rendering, camera and overhead planning view

The neighbourhood is rendered in a distinctive stylised night-diorama look, with an eye-level camera and a knowledge-only overhead planning view.

## Spec

Client renders any MapData with the identity in VISION: extruded buildings with roofs and lit windows, roads, kerbs, yards, fences, trees, bins and props, streetlamps; day/night cycle with moonlight and warm windows; procedural low-poly models for every species, humans and pets with simple animation. Third-person camera at animal eye height that makes the world feel big. An overhead planning view toggle showing the map as a hand-drawn blueprint with only what the player knows (last-seen markers, unknown areas fogged), never selectable units. HUD shell: clock, needs bars, alert indicator. Hold 60 fps on a 600 m map on a mid-range GPU.

## Acceptance

- The client shows the test map (and any MapData) with day and night distinctly lit
- The overhead view toggles and shows knowledge, not live truth
- Screenshots of street level, night and overhead view are committed under docs/screens
- Frame time stays under 16 ms on the test map
