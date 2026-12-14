"""Definition files: defs/models/setup.toml, one defs/models/<model>.toml per model, the test places
(defs/places.toml) and the development sites (defs/site_list.toml)."""
import os
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
MODELS = os.path.join(ROOT, "defs", "models")
SETUP = "setup"


def load(path):
    with open(path, "rb") as f:
        return tomllib.load(f)


def setup():
    return load(os.path.join(MODELS, SETUP + ".toml"))


def names():
    """every model file in defs/models, by name, in name order"""
    return sorted(f[:-5] for f in os.listdir(MODELS) if f.endswith(".toml") and f[:-5] != SETUP)


def model(name):
    p = os.path.join(MODELS, name + ".toml")
    if not os.path.exists(p):
        raise SystemExit(f"no model {name!r}: defs/models has {names()}")
    m = load(p)
    m["name"] = name
    # a shared feature list (defs/models/features/<set>.toml), then the model's own features
    for fs in m.get("feature_sets", []):
        m["feature"] = load(os.path.join(MODELS, "features", fs + ".toml"))["feature"] + m.get("feature", [])
    return m


def path(rel):
    """a path from a def, relative to the repository"""
    return rel if os.path.isabs(rel) else os.path.join(ROOT, rel)


def places():
    return load(os.path.join(ROOT, "defs", "places.toml"))["place"]


def sites():
    return load(os.path.join(ROOT, "defs", "site_list.toml"))["site"]


def models_dir():
    d = path(setup()["models_dir"])
    os.makedirs(d, exist_ok=True)
    return d


def data_dir(*parts):
    d = os.path.join(path(setup()["data_dir"]), *parts)
    os.makedirs(d, exist_ok=True)
    return d
