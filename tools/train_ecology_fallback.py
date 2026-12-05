import concurrent.futures
import json
import math
import os
import sys
from pathlib import Path

import numpy as np
import pyarrow.parquet as pq
from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from env_cache import ClimateStore, ECOLOGY_CACHE, WILDLIFE_KEYS, fetch_gbif_ecology
from holdout_guard import haversine_km, is_train_clean
from ml_common import eval_doc, export_gbdt

EXP_DIR = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "expanded"
MODELS = ROOT / "crates" / "area_describer" / "models"
METRICS_OUT = ROOT / "tmp" / "metrics_ecology_fallback.json"

FEATS = [
    "lat", "lon", "abs_lat", "sin_lon", "cos_lon", "south_hemi",
    "is_na", "is_eu", "is_au_nz", "is_jp",
    "clim_mean_temp", "clim_min_temp", "clim_max_temp", "clim_temp_range",
    "clim_precip_yr", "clim_humidity", "clim_frost_mo", "clim_arid",
]

TOP_GENERA = [
    "acer", "quercus", "pinus", "betula", "platanus",
    "prunus", "fraxinus", "tilia", "eucalyptus", "cupressus",
]

EXTRA_SITES = [
    ("us_anchorage", 61.218, -149.900), ("us_fairbanks", 64.838, -147.716), ("us_honolulu", 21.307, -157.858),
    ("us_spokane", 47.659, -117.426), ("us_eugene", 44.052, -123.087), ("us_boise", 43.615, -116.202),
    ("us_reno", 39.530, -119.814), ("us_bakersfield", 35.373, -119.019), ("us_santa_barbara", 34.421, -119.698),
    ("us_flagstaff", 35.198, -111.651), ("us_albuquerque", 35.084, -106.650), ("us_el_paso", 31.762, -106.485),
    ("us_san_antonio", 29.424, -98.494), ("us_lubbock", 33.578, -101.855), ("us_oklahoma_city", 35.468, -97.516),
    ("us_wichita", 37.687, -97.330), ("us_omaha", 41.257, -95.935), ("us_des_moines", 41.587, -93.625),
    ("us_fargo", 46.877, -96.790), ("us_duluth", 46.787, -92.100), ("us_madison", 43.073, -89.401),
    ("us_milwaukee", 43.039, -87.907), ("us_grand_rapids", 42.963, -85.668), ("us_detroit", 42.331, -83.046),
    ("us_cleveland", 41.499, -81.694), ("us_cincinnati", 39.103, -84.512), ("us_louisville", 38.253, -85.759),
    ("us_nashville", 36.163, -86.782), ("us_memphis", 35.150, -90.049), ("us_st_louis", 38.627, -90.199),
    ("us_kansas_city", 39.100, -94.579), ("us_little_rock", 34.746, -92.290), ("us_new_orleans", 29.951, -90.072),
    ("us_birmingham", 33.521, -86.803), ("us_savannah", 32.081, -81.091), ("us_jacksonville", 30.332, -81.656),
    ("us_orlando", 28.538, -81.379), ("us_naples_fl", 26.142, -81.795), ("us_charleston_sc", 32.777, -79.931),
    ("us_charlotte", 35.227, -80.843), ("us_richmond", 37.541, -77.436), ("us_norfolk", 36.851, -76.286),
    ("us_baltimore", 39.290, -76.612), ("us_albany", 42.653, -73.756), ("us_buffalo", 42.886, -78.878),
    ("us_syracuse", 43.048, -76.147), ("us_burlington", 44.476, -73.212), ("us_portland_me", 43.659, -70.257),
    ("us_providence", 41.824, -71.413), ("us_hartford", 41.766, -72.673), ("us_helena", 46.590, -112.039),
    ("us_billings", 45.783, -108.501), ("us_cheyenne", 41.140, -104.820), ("us_rapid_city", 44.081, -103.231),
    ("us_sioux_falls", 43.550, -96.731), ("us_bismarck", 46.808, -100.784), ("us_knoxville", 35.961, -83.921),
    ("us_asheville", 35.595, -82.551), ("us_tallahassee", 30.438, -84.281), ("us_mobile", 30.695, -88.040),
    ("us_corpus_christi", 27.801, -97.396), ("us_brownson_tx", 25.902, -97.497), ("us_yuma", 32.693, -114.628),
    ("us_redding", 40.587, -122.392), ("us_medford", 42.327, -122.876), ("us_bellingham", 48.752, -122.479),
    ("ca_vancouver", 49.283, -123.121), ("ca_victoria", 48.428, -123.366), ("ca_kelowna", 49.888, -119.496),
    ("ca_calgary", 51.045, -114.072), ("ca_edmonton", 53.546, -113.494), ("ca_saskatoon", 52.133, -106.670),
    ("ca_regina", 50.445, -104.619), ("ca_winnipeg", 49.895, -97.138), ("ca_thunder_bay", 48.381, -89.248),
    ("ca_sudbury", 46.492, -80.993), ("ca_ottawa", 45.422, -75.697), ("ca_kingston", 44.231, -76.486),
    ("ca_quebec", 46.814, -71.208), ("ca_sherbrooke", 45.404, -71.893), ("ca_moncton", 46.088, -64.778),
    ("ca_halifax", 44.649, -63.575), ("ca_st_johns", 47.562, -52.713), ("ca_hamilton", 43.256, -79.871),
    ("uk_glasgow", 55.864, -4.252), ("uk_aberdeen", 57.150, -2.094), ("uk_inverness", 57.478, -4.225),
    ("uk_newcastle", 54.978, -1.618), ("uk_leeds", 53.801, -1.549), ("uk_sheffield", 53.381, -1.470),
    ("uk_liverpool", 53.408, -2.992), ("uk_birmingham", 52.486, -1.890), ("uk_nottingham", 52.955, -1.158),
    ("uk_norwich", 52.631, 1.297), ("uk_cambridge", 52.205, 0.122), ("uk_oxford", 51.752, -1.258),
    ("uk_cardiff", 51.482, -3.179), ("uk_exeter", 50.718, -3.534), ("uk_plymouth", 50.376, -4.143),
    ("uk_southampton", 50.910, -1.404), ("uk_brighton", 50.823, -0.137), ("uk_belfast", 54.597, -5.930),
    ("ie_dublin", 53.350, -6.260), ("ie_cork", 51.898, -8.476), ("ie_galway", 53.271, -9.057),
    ("fr_bordeaux", 44.838, -0.579), ("fr_montpellier", 43.611, 3.877), ("fr_nice", 43.710, 7.262),
    ("fr_grenoble", 45.189, 5.725), ("fr_dijon", 47.322, 5.041), ("fr_reims", 49.258, 4.032),
    ("fr_rouen", 49.443, 1.099), ("fr_brest", 48.390, -4.486), ("fr_clermont", 45.777, 3.087),
    ("fr_limoges", 45.834, 1.261), ("fr_perpignan", 42.689, 2.895), ("fr_bayonne", 43.493, -1.475),
    ("de_bremen", 53.079, 8.802), ("de_hannover", 52.376, 9.732), ("de_leipzig", 51.340, 12.375),
    ("de_dresden", 51.050, 13.737), ("de_nuremberg", 49.452, 11.077), ("de_freiburg", 47.999, 7.842),
    ("de_augsburg", 48.371, 10.898), ("de_kiel", 54.323, 10.123), ("de_rostock", 54.092, 12.100),
    ("de_erfurt", 50.985, 11.030), ("de_mannheim", 49.488, 8.466), ("de_aachen", 50.775, 6.084),
    ("nl_groningen", 53.219, 6.567), ("nl_eindhoven", 51.442, 5.470), ("nl_maastricht", 50.851, 5.691),
    ("nl_zwolle", 52.517, 6.083), ("nl_arnhem", 51.985, 5.899),
    ("be_bruges", 51.209, 3.225), ("be_liege", 50.633, 5.570), ("be_namur", 50.467, 4.872),
    ("ch_lausanne", 46.520, 6.632), ("ch_lugano", 46.004, 8.951), ("ch_lucerne", 47.050, 8.309),
    ("ch_st_gallen", 47.425, 9.377), ("at_graz", 47.071, 15.439), ("at_linz", 48.307, 14.286),
    ("at_salzburg", 47.809, 13.055), ("at_innsbruck", 47.269, 11.404),
    ("es_barcelona", 41.387, 2.169), ("es_seville", 37.389, -5.984), ("es_malaga", 36.721, -4.421),
    ("es_bilbao", 43.263, -2.935), ("es_zaragoza", 41.649, -0.889), ("es_palma", 39.570, 2.650),
    ("es_murcia", 37.992, -1.131), ("es_vigo", 42.241, -8.721), ("pt_lisbon", 38.722, -9.139),
    ("pt_porto", 41.158, -8.629), ("pt_faro", 37.019, -7.930),
    ("it_turin", 45.070, 7.687), ("it_venice", 45.441, 12.316), ("it_genoa", 44.406, 8.946),
    ("it_florence", 43.770, 11.256), ("it_rome", 41.903, 12.496), ("it_naples", 40.852, 14.268),
    ("it_palermo", 38.116, 13.362), ("it_bari", 41.117, 16.872), ("it_catania", 37.508, 15.083),
    ("dk_copenhagen", 55.676, 12.568), ("dk_aarhus", 56.163, 10.204), ("dk_odense", 55.404, 10.402),
    ("se_gothenburg", 57.709, 11.975), ("se_malmo", 55.605, 13.004), ("se_uppsala", 59.859, 17.639),
    ("se_umea", 63.826, 20.263), ("no_oslo", 59.914, 10.752), ("no_bergen", 60.391, 5.322),
    ("no_trondheim", 63.431, 10.395), ("no_stavanger", 58.970, 5.733),
    ("fi_tampere", 61.498, 23.761), ("fi_turku", 60.452, 22.267), ("fi_oulu", 65.012, 25.465),
    ("pl_gdansk", 54.352, 18.647), ("pl_wroclaw", 51.108, 17.039), ("pl_poznan", 52.406, 16.925),
    ("cz_prague", 50.076, 14.438), ("cz_brno", 49.195, 16.607),
    ("au_brisbane", -27.470, 153.025), ("au_gold_coast", -28.017, 153.400), ("au_cairns", -16.920, 145.771),
    ("au_townsville", -19.259, 146.817), ("au_darwin", -12.463, 130.846), ("au_perth", -31.952, 115.861),
    ("au_bunbury", -33.327, 115.640), ("au_adelaide", -34.929, 138.601), ("au_hobart", -42.882, 147.327),
    ("au_launceston", -41.433, 147.144), ("au_canberra", -35.281, 149.130), ("au_newcastle", -32.928, 151.782),
    ("au_wollongong", -34.428, 150.893), ("au_geelong", -38.149, 144.362), ("au_ballarat", -37.562, 143.850),
    ("au_bendigo", -36.757, 144.279), ("au_toowoomba", -27.560, 151.954), ("au_sunshine_coast", -26.650, 153.067),
    ("au_alice_springs", -23.698, 133.881), ("au_albany", -35.027, 117.884), ("au_coffs_harbour", -30.296, 153.114),
    ("au_port_macquarie", -31.433, 152.900), ("au_mackay", -21.141, 149.186), ("au_rockhampton", -23.379, 150.510),
    ("nz_wellington", -41.287, 174.776), ("nz_christchurch", -43.532, 172.636), ("nz_dunedin", -45.879, 170.503),
    ("nz_hamilton", -37.787, 175.279), ("nz_tauranga", -37.688, 176.165), ("nz_napier", -39.493, 176.912),
    ("nz_nelson", -41.271, 173.284), ("nz_queenstown", -45.031, 168.663), ("nz_whangarei", -35.727, 174.317),
    ("nz_palmerston_north", -40.352, 175.608), ("nz_invercargill", -46.413, 168.354),
    ("jp_sapporo", 43.062, 141.354), ("jp_sendai", 38.268, 140.869), ("jp_nagoya", 35.181, 136.906),
    ("jp_kyoto", 35.012, 135.768), ("jp_hiroshima", 34.385, 132.455), ("jp_fukuoka", 33.590, 130.402),
    ("jp_kagoshima", 31.597, 130.557), ("jp_naha", 26.212, 127.681), ("jp_kanazawa", 36.561, 136.656),
    ("jp_niigata", 37.916, 139.036), ("jp_matsuyama", 33.839, 132.766), ("jp_nagano", 36.648, 138.194),
]

TEST_IDS = {
    "us_austin", "us_tampa", "us_portland", "us_minneapolis", "us_philadelphia",
    "us_san_antonio", "us_cleveland", "us_nashville", "us_orlando", "us_albuquerque", "us_spokane",
    "ca_calgary", "ca_ottawa", "ca_halifax",
    "uk_bristol", "uk_edinburgh", "uk_leeds", "uk_birmingham", "ie_cork",
    "fr_nantes", "fr_bordeaux", "fr_nice",
    "de_munich", "de_leipzig", "de_freiburg",
    "nl_groningen", "nl_eindhoven", "be_liege", "ch_lausanne", "at_graz",
    "es_seville", "es_barcelona", "pt_lisbon", "it_florence", "it_naples",
    "dk_aarhus", "se_gothenburg", "no_bergen", "fi_tampere", "pl_wroclaw",
    "au_melbourne", "au_perth", "au_brisbane", "au_hobart", "au_cairns", "au_canberra",
    "nz_wellington", "nz_christchurch", "nz_tauranga",
    "jp_sapporo", "jp_fukuoka", "jp_nagoya",
}


def region_flags(lat, lon):
    is_na = 1.0 if (15.0 <= lat <= 72.0 and -168.0 <= lon <= -50.0) else 0.0
    is_eu = 1.0 if (35.0 <= lat <= 71.0 and -11.0 <= lon <= 32.0) else 0.0
    is_au_nz = 1.0 if (-48.0 <= lat <= -10.0 and 110.0 <= lon <= 180.0) else 0.0
    is_jp = 1.0 if (24.0 <= lat <= 46.0 and 122.0 <= lon <= 146.0) else 0.0
    return is_na, is_eu, is_au_nz, is_jp


def feat_row(lat, lon, clim):
    is_na, is_eu, is_au_nz, is_jp = region_flags(lat, lon)
    rad_lon = math.radians(lon)
    if clim is None:
        cvec = [math.nan] * 8
    else:
        cvec = [
            float(clim["mean_temp_c"]),
            float(clim["min_temp_c"]),
            float(clim["max_temp_c"]),
            float(clim["max_temp_c"]) - float(clim["min_temp_c"]),
            float(clim["precip_mm_yr"]),
            float(clim["humidity_pct"]),
            float(clim["frost_months"]),
            1.0 if clim["arid"] else 0.0,
        ]
    return np.array([
        float(lat), float(lon), abs(float(lat)), math.sin(rad_lon), math.cos(rad_lon),
        1.0 if lat < 0.0 else 0.0,
        is_na, is_eu, is_au_nz, is_jp,
        *cvec,
    ], float)


def gather_sites():
    sites = {}
    for pf in sorted((EXP_DIR / "overture_b").glob("*.parquet")):
        tb = pq.read_table(pf, columns=["lat", "lon", "split"])
        if tb.num_rows == 0:
            continue
        sid = pf.stem
        lat = float(tb["lat"][0].as_py())
        lon = float(tb["lon"][0].as_py())
        sp = "test" if (tb["split"][0].as_py() == "test" or sid in TEST_IDS) else "train"
        sites[sid] = (lat, lon, sp)
    for sid, lat, lon in EXTRA_SITES:
        if sid not in sites:
            sp = "test" if sid in TEST_IDS else "train"
            sites[sid] = (lat, lon, sp)
    test_pts = [(lat, lon) for lat, lon, sp in sites.values() if sp == "test"]
    clean = {}
    dropped_guard = 0
    dropped_near_test = 0
    for sid, (lat, lon, sp) in sorted(sites.items()):
        if sp == "train":
            if not is_train_clean(lat, lon):
                dropped_guard += 1
                continue
            if any(haversine_km(lat, lon, tl, tlo) < 50.0 for tl, tlo in test_pts):
                dropped_near_test += 1
                continue
        clean[sid] = (lat, lon, sp)
    print(f"ecology sites: total={len(clean)} (train={sum(1 for v in clean.values() if v[2]=='train')}, test={sum(1 for v in clean.values() if v[2]=='test')}, dropped_guard={dropped_guard}, dropped_near_test={dropped_near_test})", flush=True)
    return clean


def load_or_fetch_ecology(sites):
    cache = json.loads(ECOLOGY_CACHE.read_text(encoding="utf-8")) if ECOLOGY_CACHE.exists() else {}
    todo = {sid: (lat, lon) for sid, (lat, lon, _) in sites.items() if sid not in cache}
    if todo:
        print(f"fetching GBIF ecology for {len(todo)} sites...", flush=True)
        with concurrent.futures.ThreadPoolExecutor(max_workers=6) as ex:
            futs = {ex.submit(fetch_gbif_ecology, lat, lon): sid for sid, (lat, lon) in todo.items()}
            done = 0
            for f in concurrent.futures.as_completed(futs):
                sid = futs[f]
                res = f.result()
                if res is not None:
                    cache[sid] = res
                done += 1
                if done % 50 == 0:
                    print(f"  gbif {done}/{len(todo)}", flush=True)
        ECOLOGY_CACHE.parent.mkdir(parents=True, exist_ok=True)
        ECOLOGY_CACHE.write_text(json.dumps(cache, separators=(",", ":")), encoding="utf-8")
    return cache


def augment_climate_drop(X, y):
    Xd = X.copy()
    Xd[:, 10:] = np.nan
    return np.vstack([X, Xd]), np.concatenate([y, y])


def main():
    do_export = "--export" in sys.argv
    sites = gather_sites()
    clim = ClimateStore()
    clim.ensure_points([(lat, lon) for lat, lon, _ in sites.values()], workers=6)
    eco = load_or_fetch_ecology(sites)

    rows = []
    for sid, (lat, lon, sp) in sorted(sites.items()):
        rec = eco.get(sid)
        if rec is None:
            continue
        c = clim.get(lat, lon)
        rows.append({"id": sid, "split": sp, "X": feat_row(lat, lon, c), "eco": rec})

    Xall = np.stack([r["X"] for r in rows])
    nan_rate = float(np.isnan(Xall).mean())
    print(f"ecology dataset rows={len(rows)}, feature_nan_rate={nan_rate:.4%}", flush=True)

    bundle = {}
    metrics = {
        "source": "GBIF occurrence facets + NASA POWER Climatology",
        "total_sites": len(rows),
        "train_sites": sum(1 for r in rows if r["split"] == "train"),
        "test_sites": sum(1 for r in rows if r["split"] == "test"),
        "feature_nan_rate": nan_rate,
        "targets": {},
    }

    for key, filt, extract in [
        ("palm_share", lambda e: e["plants_total"] >= 200 and e["total_trees"] >= 10, lambda e: float(e["palm_share"])),
        ("evergreen_share", lambda e: e["plants_total"] >= 200 and e["evergreen_share"] is not None, lambda e: float(e["evergreen_share"])),
    ]:
        tr = [r for r in rows if r["split"] == "train" and filt(r["eco"])]
        te = [r for r in rows if r["split"] == "test" and filt(r["eco"])]
        Xtr0 = np.stack([r["X"] for r in tr])
        ytr0 = np.array([extract(r["eco"]) for r in tr], float)
        Xtr, ytr = augment_climate_drop(Xtr0, ytr0)
        Xte = np.stack([r["X"] for r in te])
        yte = np.array([extract(r["eco"]) for r in te], float)
        m = HistGradientBoostingRegressor(max_iter=120, learning_rate=0.05, max_leaf_nodes=15, min_samples_leaf=8, l2_regularization=2.0, random_state=0).fit(Xtr, ytr)
        pred = np.clip(m.predict(Xte), 0.0, 0.65 if key == "palm_share" else 1.0)
        med = float(np.median(ytr0))
        mae = float(np.mean(np.abs(pred - yte)))
        bmae = float(np.mean(np.abs(med - yte)))
        print(f"  {key:18s}: train={len(tr):3d} test={len(te):2d} MAE={mae:.4f} vs median={bmae:.4f}", flush=True)
        metrics["targets"][key] = {"train_n": len(tr), "test_n": len(te), "mae": round(mae, 4), "baseline_mae": round(bmae, 4)}
        doc = export_gbdt(m, FEATS, sig=5)
        chk = float(np.abs(eval_doc(doc, Xte[:50])[:, 0] - m.predict(Xte[:50])).max())
        assert chk < 1e-3, chk
        bundle[key] = doc

    for _, sp_name in WILDLIFE_KEYS:
        tr = [r for r in rows if r["split"] == "train" and r["eco"]["mammals_total"] >= 50]
        te = [r for r in rows if r["split"] == "test" and r["eco"]["mammals_total"] >= 50]
        Xtr0 = np.stack([r["X"] for r in tr])
        ytr0 = np.array([1 if r["eco"]["wildlife"].get(sp_name, 0) >= 2 else 0 for r in tr], int)
        Xtr, ytr = augment_climate_drop(Xtr0, ytr0)
        Xte = np.stack([r["X"] for r in te])
        yte = np.array([1 if r["eco"]["wildlife"].get(sp_name, 0) >= 2 else 0 for r in te], int)
        if len(np.unique(ytr0)) < 2:
            continue
        m = HistGradientBoostingClassifier(max_iter=100, learning_rate=0.05, max_leaf_nodes=15, min_samples_leaf=8, l2_regularization=2.0, random_state=0).fit(Xtr, ytr)
        pred = m.predict(Xte)
        acc = float(np.mean(pred == yte))
        maj = 1 if ytr0.mean() >= 0.5 else 0
        bacc = float(np.mean(yte == maj))
        print(f"  wildlife.{sp_name:22s}: train={len(tr):3d}(pos={int(ytr0.sum()):3d}) test={len(te):2d} acc={acc:.1%} vs maj={bacc:.1%}", flush=True)
        metrics["targets"][f"wildlife.{sp_name}"] = {"train_n": len(tr), "test_n": len(te), "acc": round(acc, 4), "baseline_acc": round(bacc, 4)}
        doc = export_gbdt(m, FEATS, m.classes_, sig=5)
        chk = float(np.abs(eval_doc(doc, Xte[:50]) - m._raw_predict(Xte[:50])).max())
        assert chk < 1e-3, chk
        bundle[f"wildlife_{sp_name}"] = doc

    for gname in TOP_GENERA:
        tr = [r for r in rows if r["split"] == "train" and r["eco"]["total_trees"] >= 20]
        te = [r for r in rows if r["split"] == "test" and r["eco"]["total_trees"] >= 20]
        Xtr0 = np.stack([r["X"] for r in tr])
        ytr0 = np.array([r["eco"]["genera"].get(gname, 0) / max(1, r["eco"]["total_trees"]) for r in tr], float)
        Xtr, ytr = augment_climate_drop(Xtr0, ytr0)
        Xte = np.stack([r["X"] for r in te])
        yte = np.array([r["eco"]["genera"].get(gname, 0) / max(1, r["eco"]["total_trees"]) for r in te], float)
        m = HistGradientBoostingRegressor(max_iter=90, learning_rate=0.05, max_leaf_nodes=15, min_samples_leaf=8, l2_regularization=2.5, random_state=0).fit(Xtr, ytr)
        pred = np.clip(m.predict(Xte), 0.0, 1.0)
        mae = float(np.mean(np.abs(pred - yte)))
        bmae = float(np.mean(np.abs(float(np.median(ytr0)) - yte)))
        metrics["targets"][f"genus.{gname}"] = {"train_n": len(tr), "test_n": len(te), "mae": round(mae, 4), "baseline_mae": round(bmae, 4)}
        doc = export_gbdt(m, FEATS, sig=5)
        bundle[f"genus_{gname}"] = doc

    METRICS_OUT.parent.mkdir(parents=True, exist_ok=True)
    METRICS_OUT.write_text(json.dumps(metrics, indent=2), encoding="utf-8")
    if do_export:
        out_p = MODELS / "ecology_fallback.json"
        out_p.write_text(json.dumps(bundle, separators=(",", ":")), encoding="utf-8")
        print(f"exported {out_p.name}: {len(bundle)} models, {out_p.stat().st_size // 1024} KB", flush=True)


if __name__ == "__main__":
    main()
