EXTERIOR_LABELS: list[str] = [
    "house",
    "apartment building",
    "storefront",
    "warehouse",
    "pitched roof",
    "flat roof",
    "driveway",
    "parking lot",
    "parked car",
    "sidewalk",
    "footpath",
    "crosswalk",
    "street tree",
    "hedge",
    "fence",
    "stone wall",
    "utility pole",
    "street light",
    "traffic sign",
    "lawn",
    "porch",
    "window",
    "front door",
    "garage door",
    "balcony",
    "chimney",
]

INTERIOR_LABELS: list[str] = [
    "bed",
    "sofa",
    "dining table",
    "chair",
    "kitchen counter",
    "stove",
    "sink",
    "toilet",
    "bathtub",
    "door",
    "window",
    "stairs",
    "cabinet",
    "rug",
]

EXTERIOR_ZERO_SHOT: dict[str, list[str]] = {
    "roof_material": [
        "clay tile roof",
        "asphalt shingle roof",
        "slate roof",
        "metal roof",
        "flat bitumen roof",
    ],
    "wall_material": [
        "red brick wall",
        "stucco plaster wall",
        "wood siding wall",
        "stone wall",
        "concrete wall",
    ],
    "density": [
        "dense urban street with multi-storey buildings",
        "attached rowhouses or terraces",
        "suburban detached houses with yards",
        "rural road with sparse buildings",
    ],
}

STREETCLIP_VIBE_GROUPS: dict[str, list[str]] = {
    "place_vibe": [
        "historic European city center street",
        "modern commercial downtown street",
        "affluent leafy suburban neighborhood",
        "modest working class residential street",
        "suburban shopping mall and surface parking lot",
        "industrial warehouse and logistics district",
        "urban park with grass and trees",
        "nature trail and rural countryside road",
    ],
    "surface_feel": [
        "weathered detailed real-world architecture with rich texture",
        "plain flat untextured modern facades",
    ],
    "enclosure": [
        "narrow enclosed street flanked closely by buildings",
        "wide open car-oriented road with deep setbacks",
        "open green landscape with sparse buildings",
    ],
}

INTERIOR_ZERO_SHOT: dict[str, list[str]] = {
    "room_type": [
        "living room interior",
        "kitchen interior",
        "bedroom interior",
        "bathroom interior",
        "hallway interior",
    ],
    "visual_quality": [
        "coherent realistic room interior",
        "broken 3d render with clipping or floating furniture",
    ],
}

INTERIOR_STYLE_PROMPTS: dict[str, list[str]] = {
    "interior_style": [
        "modern contemporary interior design",
        "traditional classic home interior",
        "scandinavian minimalist interior design",
        "industrial loft interior design",
        "rustic farmhouse interior design",
        "mid-century modern interior design",
        "plain basic unfurnished 3d room",
    ],
}

STREET_DIFF_PROMPT = (
    "Image 1 is a real street-level photograph. Image 2 is a 3D map render from the same location and camera direction. "
    "Be strict and honest: if objects in Image 2 are unrecognizable, distorted, missing, or floating, report them. "
    "Return ONLY valid JSON with keys: "
    "\"differences\" (list of 3-8 concrete visual differences covering buildings, heights/storeys, roof shape/material, wall material/colour, windows/doors/garage doors, road/sidewalk/curb/markings, trees/vegetation, fences/walls, signage/storefronts/street furniture), "
    "\"incoherent\" (list of anything physically impossible, floating, clipping, or unrecognizable in Image 2), "
    "\"defect_tags\" (list of snake_case tags from: wrong_roof_shape, wrong_roof_material, wrong_wall_material, wrong_building_scale, wrong_window_size, missing_garage_door, missing_building, extra_building, missing_sidewalk, wrong_road_width, missing_trees, wrong_vegetation, missing_fence_or_wall, extra_fence_or_wall, floating_object, terrain_clipping, unrecognizable_render, wrong_camera_alignment, lighting_mismatch), "
    "\"geometry_score\" (1-5 integer), \"appearance_score\" (1-5 integer), \"overall_score\" (1-5 integer)."
)

AERIAL_DIFF_PROMPT = (
    "Image 1 is a real top-down aerial/satellite image. Image 2 is a 3D top-down render of the same area. "
    "Return ONLY valid JSON with keys: "
    "\"differences\" (list of 3-8 concrete mismatches in building footprints, roofs, roads, driveways, sidewalks, tree cover, yards, enclosures), "
    "\"incoherent\" (list of rendering glitches, missing geometry, or artifacts in Image 2), "
    "\"defect_tags\" (list of snake_case tags from: missing_building, extra_building, wrong_roof_shape, wrong_roof_colour, missing_driveway, wrong_road_layout, missing_trees, wrong_ground_cover, enclosure_mismatch, unrecognizable_render), "
    "\"footprint_score\" (1-5 integer), \"ground_cover_score\" (1-5 integer), \"overall_score\" (1-5 integer)."
)

INTERIOR_COHERENCE_PROMPT = (
    "This image is a 3D render of a generated house interior (room view or floorplan). "
    "Inspect it critically as a human reviewer. Return ONLY valid JSON with keys: "
    "\"room_guess\" (string), "
    "\"issues\" (list of anything out of place, clipping through walls/floors, floating, blocking doors/stairs, missing essential fixtures, impossible proportions, or unrecognizable), "
    "\"defect_tags\" (list of snake_case tags from: wall_clipping, floating_furniture, blocked_door, broken_stairs, missing_essential_fixture, wrong_room_proportions, outdoor_leak, unrecognizable_furniture, lighting_broken, empty_room), "
    "\"coherence_score\" (1-5 integer), \"realism_score\" (1-5 integer)."
)

VLM_TASKS_PAIR_STREET = [
    {"name": "street_diff", "prompt": STREET_DIFF_PROMPT, "mode": "pair", "schema_keys": ["differences", "incoherent", "defect_tags", "overall_score"]},
]

VLM_TASKS_PAIR_AERIAL = [
    {"name": "aerial_diff", "prompt": AERIAL_DIFF_PROMPT, "mode": "pair", "schema_keys": ["differences", "incoherent", "defect_tags", "overall_score"]},
]

BUILDING_COHERENCE_PROMPT = (
    "These images show (1) an exterior render of a building, (2) its 2D floorplan, and (3) one or two interior room renders purportedly from inside that exact building. "
    "Judge strictly whether they plausibly belong to the SAME building (storeys, overall footprint/proportions, window placement/size, entry/garage layout, ceiling height). "
    "Return ONLY valid JSON with keys: "
    "\"likely_same_building\" (boolean), "
    "\"same_building_score\" (1-5 integer), "
    "\"mismatches\" (list of concrete inside-outside inconsistencies, or empty list if consistent), "
    "\"defect_tags\" (list of snake_case tags from: storey_mismatch, footprint_mismatch, window_mismatch, door_garage_mismatch, ceiling_mismatch, room_scale_mismatch, impossible_layout)."
)

VLM_TASKS_BUILDING_COHERENCE = [
    {"name": "building_coherence", "prompt": BUILDING_COHERENCE_PROMPT, "mode": "multi", "schema_keys": ["likely_same_building", "same_building_score", "mismatches"]},
]

VLM_TASKS_INTERIOR = [
    {"name": "interior_coherence", "prompt": INTERIOR_COHERENCE_PROMPT, "mode": "single", "schema_keys": ["room_guess", "issues", "defect_tags", "coherence_score"]},
]
