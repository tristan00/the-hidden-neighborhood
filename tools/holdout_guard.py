import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT / "tools") not in sys.path:
    sys.path.insert(0, str(ROOT / "tools"))
from pick_test_places import TEST_PLACES

FORBIDDEN = [(lat, lon, name) for name, _, lat, lon, _ in TEST_PLACES] + [
    (37.27897, -121.97914, "user_campbell_600"),
    (37.28706, -121.94488, "user_campbell_200"),
    (37.67192, -121.75556, "user_livermore_400"),
]

EVAL_SITES = [
    (42.4440, -71.2280, "lexington_us"),
    (52.0870, 5.2400, "zeist_nl"),
    (47.4950, 8.7470, "winterthur_ch"),
    (51.7020, 8.7550, "paderborn_de"),
    (43.6100, 1.4950, "balma_fr"),
    (41.6850, -69.9650, "cc_chatham"),
    (38.7300, -77.0600, "fx_forthunt"),
    (41.3650, -72.9250, "ct_hamden"),
    (47.6050, -122.0350, "kc_sammamish"),
    (51.0300, 4.4750, "be_mechelen"),
    (30.2250, -97.8400, "us_austin"),
    (40.7250, -73.8600, "us_nyc_rego"),
]


def haversine_km(lat1, lon1, lat2, lon2):
    p1, p2 = math.radians(lat1), math.radians(lat2)
    dp, dl = math.radians(lat2 - lat1), math.radians(lon2 - lon1)
    a = math.sin(dp / 2) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(dl / 2) ** 2
    return 2.0 * 6371.0 * math.asin(math.sqrt(min(1.0, a)))


def is_train_clean(lat, lon, min_forbidden_km=10.0, min_eval_km=5.0):
    if lat is None or lon is None or not (math.isfinite(lat) and math.isfinite(lon)):
        return False
    for flat, flon, _ in FORBIDDEN:
        if haversine_km(lat, lon, flat, flon) < min_forbidden_km:
            return False
    if min_eval_km > 0.0:
        for elat, elon, _ in EVAL_SITES:
            if haversine_km(lat, lon, elat, elon) < min_eval_km:
                return False
    return True
