import collections
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DESC = ROOT / "target" / "release" / "area_describer.exe"
MAPGEN = ROOT / "target" / "release" / "mapgen.exe"

KIND_TO_PROP = {
    "street_light": "Streetlamp",
    "hydrant": "Hydrant",
    "utility_pole": "UtilityPole",
    "stop_sign": "StopSign",
    "give_way": "GiveWaySign",
    "traffic_signals": "TrafficLight",
    "speed_limit": "SpeedLimitSign",
    "speed_zone": "SpeedZoneSign",
    "street_name_sign": "StreetSign",
    "post_box": "PostBox",
    "bench": "Bench",
    "drain": "Drain",
}


def prop_name(fk):
    return KIND_TO_PROP.get(fk, "Fixture(" + "".join(w.capitalize() for w in fk.split("_")) + ")")


def check(name, lat, lon, size=400):
    data = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data")
    cache = data / "cache"
    with tempfile.TemporaryDirectory() as d:
        out = Path(d) / f"{name}.json"
        r = subprocess.run([str(DESC), str(lat), str(lon), str(size), str(out), "--cache", str(cache)], capture_output=True, text=True)
        if r.returncode != 0:
            print(f"{name}: area_describer failed: {r.stderr[-300:]}")
            return
        area = json.loads(out.read_text(encoding="utf-8"))
        fixtures = collections.Counter(f["kind"] for f in area.get("fixtures", []))
        barriers = collections.Counter(b["kind"] for b in area.get("barriers", []))
        for p in area.get("properties", []):
            for b in p.get("yard", {}).get("barriers", []):
                barriers[b["kind"]] += 1
        trees_area = len(area.get("trees", [])) + sum(len(p.get("yard", {}).get("trees", [])) for p in area.get("properties", []))
        kerbs_area = len(area.get("kerbs", []))
        water_area = len(area.get("watercourses", []))
        mp = subprocess.run([str(MAPGEN), "props", str(out)], capture_output=True, text=True, check=True)
        props = collections.Counter(line.split()[0] for line in mp.stdout.splitlines() if line.strip())
        au = subprocess.run([str(MAPGEN), "audit", str(out)], capture_output=True, text=True)
        print(f"\n=== {name} ({lat}, {lon}, {size}m) ===", flush=True)
        print("known.fixtures:", area.get("known", {}).get("fixtures", []), "public_trees:", area.get("known", {}).get("public_trees"), flush=True)
        print(f"kerbs: {kerbs_area}  watercourses: {water_area}  retaining_walls: {barriers.get('retaining_wall', 0)}  trees(area/map): {trees_area}/{props.get('Tree', 0)}", flush=True)
        for fk, n in sorted(fixtures.items()):
            pk = prop_name(fk)
            print(f"  {fk:18s} area={n:4d}  map={props.get(pk, 0):4d}", flush=True)
        tail = [l for l in (au.stdout + "\n" + au.stderr).splitlines() if l.strip()][-4:]
        print("mapgen audit exit:", au.returncode, " | ".join(tail), flush=True)


if __name__ == "__main__":
    places = [
        ("takoma_park_md", 38.9822, -77.0051, 400),
        ("dublin_oh", 40.1168, -83.1272, 400),
        ("seattle_wa", 47.6245, -122.3377, 400),
    ]
    for p in places:
        check(*p)
