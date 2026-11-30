from shapely.strtree import STRtree

HEADS = {
    "roof": ["gable", "hip", "flat", "gambrel", "saltbox", "shed", "mansard"],
    "style": ["colonial", "ranch", "cape", "raised_ranch", "split", "contemporary", "conventional", "townhouse", "multi_family", "bungalow"],
    "wall": ["siding", "brick", "stucco", "stone"],
    "cover": ["asphalt", "tar", "wood", "slate", "metal", "tile"],
    "dormer": ["none", "dormers"],
    "storeys": ["1", "1.5", "2", "3"],
}
KEYS = {"ct": ("cover", lambda p: p["CateTitle"] == "building"), "fairfax": ("imp", lambda p: p["IMPERVIOUS_TYPE"] == "Building"), "cape": ("bld", lambda p: True)}


def first(text, pairs):
    t = (text or "").lower()
    return next((v for k, v in pairs if k in t), None)


def attributes(s, r):
    if s.labels == "ct":
        roof = first(r.get("roof_structure_description"), [("gambrel", "gambrel"), ("mansard", "mansard"), ("salt", "saltbox"), ("gable/hip", None), ("gable or hip", None), ("gable", "gable"), ("hip", "hip"), ("flat", "flat"), ("shed", "shed")])
        style, walls, cover = r.get("style_desc"), r.get("ext_wall1_description"), r.get("roof_cover_description")
        st = r.get("stories")
        dormer = None
    elif s.labels == "fairfax":
        roof, style, walls, cover = None, r.get("STYLE_DESC"), r.get("EXTWALL_DESC"), r.get("USER13_DESC")
        st = (style or "").split(" ")[0] + (".5" if "1/2" in (style or "") else "")
        dormer = "dormers" if r.get("USER7_DESC") else "none"
    else:
        roof, style, walls, cover, st, dormer = None, r.get("STYLE"), None, None, r.get("STORIES"), None
    try:
        st = float(st)
        st = "1" if st < 1.3 else "1.5" if st < 1.8 else "2" if st < 2.6 else "3"
    except (TypeError, ValueError):
        st = None
    return {
        "roof": roof,
        "style": first(style, [("raised ranch", "raised_ranch"), ("split", "split"), ("bi-level", "split"), ("ranch", "ranch"), ("cape", "cape"), ("colonial", "colonial"), ("contemp", "contemporary"), ("modern", "contemporary"),
                               ("townh", "townhouse"), ("condo", "townhouse"), ("family", "multi_family"), ("bungalow", "bungalow"), ("convention", "conventional"), ("old style", "conventional")]),
        "wall": first(walls, [("brick", "brick"), ("stucco", "stucco"), ("stone", "stone"), ("vinyl", "siding"), ("clap", "siding"), ("wood", "siding"), ("alum", "siding"), ("shin", "siding"), ("frame", "siding"), ("cedar", "siding")]),
        "cover": first(cover, [("slate", "slate"), ("metal", "metal"), ("tile", "tile"), ("tar", "tar"), ("t&g", "tar"), ("rubber", "tar"), ("wood", "wood"), ("shake", "wood"), ("asph", "asphalt"), ("arch", "asphalt"), ("shingle", "asphalt"), ("compos", "asphalt")]),
        "dormer": dormer,
        "storeys": st,
    }


def homes(s, z, clean):
    if not z.get("record") or s.labels not in KEYS:
        return
    key, keep = KEYS[s.labels]
    bld = [g if g.is_valid else clean(g) for g, p in z[key] if keep(p)]
    bld = [g for g in bld if g is not None and not g.is_empty]
    tree = STRtree(bld)
    for g, r in z["record"]:
        g = g if g.is_valid else g.buffer(0)
        own = [bld[i] for i in tree.query(g) if bld[i].centroid.within(g) and bld[i].area >= 45]
        if not own or len(own) > 3:
            continue
        b = max(own, key=lambda q: q.area)
        a = attributes(s, r)
        if b.area <= 700 and any(a.values()):
            yield b, [HEADS[k].index(a[k]) if a[k] in HEADS[k] else -1 for k in HEADS]
