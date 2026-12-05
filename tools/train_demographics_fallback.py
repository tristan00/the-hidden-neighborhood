import concurrent.futures
import json
import math
import os
import sys
from pathlib import Path
from urllib.parse import quote

import numpy as np
import pyarrow.parquet as pq
from shapely.geometry import box
from shapely.strtree import STRtree
from sklearn.ensemble import HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from env_cache import ClimateStore
from holdout_guard import is_train_clean
from ml_common import (
    DRIVABLE_HW,
    EU_CC,
    MAJOR_HW,
    eval_doc,
    export_gbdt,
    get_json as _get_json,
    load_overture_polys,
    load_overture_roads,
    local_proj,
)

EXP_DIR = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "expanded"
MODELS = ROOT / "crates" / "area_describer" / "models"
DEMO_CACHE = EXP_DIR / "demographics_ground_truth.json"
METRICS_OUT = ROOT / "tmp" / "metrics_demographics_fallback.json"

FEATS = [
    "bld_per_km2", "bld_area_med", "bld_area_p25", "bld_area_p75", "bld_area_p90", "bld_area_std",
    "bld_small_share", "bld_large_share", "bld_cover_ratio",
    "attached_share", "road_km_per_km2", "major_road_share",
    "abs_lat", "is_us", "is_eu", "is_au",
    "clim_mean_temp", "clim_min_temp", "clim_precip_yr", "clim_arid",
]


def get_json(url, headers=None):
    return _get_json(url, headers=headers, tries=2, timeout=15, delay=0.3)


def _num(d, k):
    v = d.get(k)
    if v is None:
        return None
    try:
        x = float(v)
        return x if math.isfinite(x) else None
    except (TypeError, ValueError):
        return None


def _norm5(raw):
    s = sum(max(0.0, v) for v in raw)
    if s <= 0.0:
        return None
    p = [max(0.0, v) / s for v in raw]
    mean = p[0] + 2.0 * p[1] + 3.0 * p[2] + 4.0 * p[3] + 5.4 * p[4]
    return p[0], mean


def _median_from_bins(bins):
    tot = sum(max(0.0, c) for c, _ in bins)
    if tot <= 0.0:
        return None
    acc = 0.0
    for c, yr in bins:
        acc += max(0.0, c)
        if acc >= tot * 0.5:
            return float(yr)
    return None


def fetch_us_acs(lat, lon):
    tw = get_json(
        f"https://tigerweb.geo.census.gov/arcgis/rest/services/TIGERweb/Tracts_Blocks/MapServer/0/query"
        f"?geometry={lon:.6f},{lat:.6f}&geometryType=esriGeometryPoint&inSR=4326&spatialRel=esriSpatialRelIntersects"
        f"&outFields=GEOID&returnGeometry=false&f=json"
    )
    feats = (tw or {}).get("features") or []
    geoid = ((feats[0].get("attributes") or {}).get("GEOID")) if feats else None
    if not geoid or len(str(geoid)) != 11:
        return None

    def esri(service, fields):
        u = (
            f"https://services.arcgis.com/P3ePLMYs2RVChkJx/arcgis/rest/services/{service}/FeatureServer/2/query"
            f"?where=GEOID%3D'{quote(str(geoid))}'&outFields={quote(fields)}&returnGeometry=false&f=json"
        )
        v = get_json(u)
        fs = (v or {}).get("features") or []
        return fs[0].get("attributes") if fs else None

    hh = esri("ACS_Household_Size_Boundaries", "B25009_001E,B25009_002E,B25009_003E,B25009_004E,B25009_005E,B25009_006E,B25009_007E,B25009_008E,B25009_009E,B25009_011E,B25009_012E,B25009_013E,B25009_014E,B25009_015E,B25009_016E,B25009_017E")
    if not hh:
        return None
    g = lambda k: _num(hh, k) or 0.0
    raw = [
        g("B25009_003E") + g("B25009_011E"),
        g("B25009_004E") + g("B25009_012E"),
        g("B25009_005E") + g("B25009_013E"),
        g("B25009_006E") + g("B25009_014E"),
        g("B25009_007E") + g("B25009_008E") + g("B25009_009E") + g("B25009_015E") + g("B25009_016E") + g("B25009_017E"),
    ]
    res = _norm5(raw)
    if res is None:
        return None
    p1, mean_size = res
    tot_hh = _num(hh, "B25009_001E")
    own_hh = _num(hh, "B25009_002E")
    owner_share = max(0.0, min(1.0, own_hh / tot_hh)) if (own_hh is not None and tot_hh and tot_hh > 0.0) else None
    veh = esri("ACS_Vehicle_Availability_Boundaries", "B08201_001E,B08201_002E,B08201_004E,B08201_005E,B08201_006E")
    no_car = second_car = None
    if veh and (_num(veh, "B08201_001E") or 0.0) > 0.0:
        tot = _num(veh, "B08201_001E")
        zero = _num(veh, "B08201_002E") or 0.0
        two_p = (_num(veh, "B08201_004E") or 0.0) + (_num(veh, "B08201_005E") or 0.0) + (_num(veh, "B08201_006E") or 0.0)
        no_car = max(0.0, min(0.95, zero / tot))
        second_car = max(0.0, min(0.95, two_p / max(1.0, tot - zero)))
    hi = esri("ACS_Highlights_Population_Housing_Basics_Boundaries", "B01001_calc_pctLT18E,B01001_calc_pctGE65E")
    children = senior = None
    if hi:
        p18 = _num(hi, "B01001_calc_pctLT18E")
        p65 = _num(hi, "B01001_calc_pctGE65E")
        if p18 is not None:
            children = max(0.01, min(0.80, (p18 / 100.0) * mean_size / 1.85))
        if p65 is not None:
            senior = max(0.02, min(0.85, (p65 / 100.0) * mean_size / 1.4))
    yr = esri("ACS_Housing_Units_by_Year_Built_Boundaries", "B25034_002E,B25034_003E,B25034_004E,B25034_005E,B25034_006E,B25034_007E,B25034_008E,B25034_009E,B25034_010E,B25034_011E")
    med_yr = None
    if yr:
        bins = [
            (_num(yr, "B25034_011E") or 0.0, 1935), (_num(yr, "B25034_010E") or 0.0, 1945),
            (_num(yr, "B25034_009E") or 0.0, 1955), (_num(yr, "B25034_008E") or 0.0, 1965),
            (_num(yr, "B25034_007E") or 0.0, 1975), (_num(yr, "B25034_006E") or 0.0, 1985),
            (_num(yr, "B25034_005E") or 0.0, 1995), (_num(yr, "B25034_004E") or 0.0, 2005),
            (_num(yr, "B25034_003E") or 0.0, 2015), (_num(yr, "B25034_002E") or 0.0, 2022),
        ]
        med_yr = _median_from_bins(bins)
    return {
        "zone": f"US_{geoid}", "mean_size": mean_size, "p1_share": p1,
        "children": children, "senior": senior, "no_car": no_car, "second_car": second_car,
        "owner_share": owner_share, "single_family_share": None, "median_year_built": med_yr,
    }


def fetch_nl_cbs(lat, lon):
    dlat, dlon = 0.0025, 0.004
    url = (
        f"https://service.pdok.nl/cbs/wijkenbuurten/2024/wfs/v1_0?service=WFS&version=2.0.0&request=GetFeature"
        f"&typeNames=wijkenbuurten:buurten&outputFormat=application/json&srsName=EPSG:4326"
        f"&bbox={lat - dlat:.6f},{lon - dlon:.6f},{lat + dlat:.6f},{lon + dlon:.6f},urn:ogc:def:crs:EPSG::4326&count=5"
    )
    v = get_json(url)
    feats = (v or {}).get("features") or []
    if not feats:
        return None
    props = max((f.get("properties") or {} for f in feats), key=lambda p: _num(p, "aantalHuishoudens") or -1.0)
    valid = lambda k: v if (v := _num(props, k)) is not None and v > -99990.0 and v >= 0.0 else None
    ms = valid("gemiddeldeHuishoudsgrootte")
    if ms is None or ms < 1.0:
        return None
    p1 = valid("percentageEenpersoonshuishoudens")
    p1 = max(0.05, min(0.90, p1 / 100.0)) if p1 is not None else None
    ch = valid("percentageHuishoudensMetKinderen")
    ch = max(0.01, min(0.80, ch / 100.0)) if ch is not None else None
    se = valid("percentagePersonen65JaarEnOuder")
    se = max(0.02, min(0.85, (se / 100.0) * ms / 1.35)) if se is not None else None
    cars = valid("personenautosPerHuishouden")
    no_car = second_car = None
    if cars is not None:
        nc = max(0.04, min(0.90, math.exp(-cars)))
        sc = max(0.02, min(0.85, max(0.0, 1.0 - (1.0 + cars) * math.exp(-cars)) / max(0.05, 1.0 - nc)))
        no_car, second_car = nc, sc
    own = valid("percentageKoopwoningen")
    own = max(0.0, min(1.0, own / 100.0)) if own is not None else None
    sf = valid("percentageEengezinswoning")
    sf = max(0.0, min(1.0, sf / 100.0)) if sf is not None else None
    return {
        "zone": f"NL_{props.get('buurtcode', props.get('buurtnaam', ''))}",
        "mean_size": ms, "p1_share": p1, "children": ch, "senior": se,
        "no_car": no_car, "second_car": second_car, "owner_share": own,
        "single_family_share": sf, "median_year_built": None,
    }


def fetch_uk_nomis(lat, lon):
    pc = get_json(f"https://api.postcodes.io/postcodes?lon={lon:.6f}&lat={lat:.6f}&limit=1")
    res = (pc or {}).get("result") or []
    codes = (res[0].get("codes") or {}) if res else {}
    lsoa = codes.get("lsoa21") or codes.get("lsoa")
    if not lsoa:
        return None

    def nomis(dataset, dim):
        v = get_json(f"https://www.nomisweb.co.uk/api/v01/dataset/{dataset}.data.json?geography={quote(lsoa)}&measures=20100")
        out = {}
        for o in (v or {}).get("obs") or []:
            try:
                out[int(o[dim]["value"])] = max(0.0, float(o["obs_value"]["value"]))
            except Exception:
                pass
        return out

    hh = nomis("NM_2037_1", "c2021_hhsize_10")
    raw = [hh.get(2, 0.0), hh.get(3, 0.0), hh.get(4, 0.0), hh.get(5, 0.0), hh.get(6, 0.0) + hh.get(7, 0.0) + hh.get(8, 0.0) + hh.get(9, 0.0)]
    res5 = _norm5(raw)
    if res5 is None:
        return None
    p1, mean_size = res5
    cars = nomis("NM_2063_1", "c2021_cars_5")
    no_car = second_car = None
    if cars.get(0, 0.0) > 0.0:
        tot = cars[0]
        zero = cars.get(1, 0.0)
        two_p = cars.get(3, 0.0) + cars.get(4, 0.0)
        no_car = max(0.0, min(0.95, zero / tot))
        second_car = max(0.0, min(0.95, two_p / max(1.0, tot - zero)))
    comp = nomis("NM_2023_1", "c2021_hhcomp_15")
    children = senior = None
    if comp.get(0, 0.0) > 0.0:
        tot = comp[0]
        kids = comp.get(5, 0.0) + comp.get(8, 0.0) + comp.get(10, 0.0) + comp.get(13, 0.0)
        olds = comp.get(1, 0.0) + comp.get(3, 0.0)
        children = max(0.01, min(0.80, kids / tot))
        senior = max(0.02, min(0.85, olds / tot))
    return {
        "zone": f"GB_{lsoa}", "mean_size": mean_size, "p1_share": p1,
        "children": children, "senior": senior, "no_car": no_car, "second_car": second_car,
        "owner_share": None, "single_family_share": None, "median_year_built": None,
    }


def fetch_de_zensus(lat, lon):
    dlat, dlon = 0.0025, 0.004
    url = (
        f"https://services2.arcgis.com/jUpNdisbWqRpMo35/arcgis/rest/services/Zensus2022_grid_final/FeatureServer/0/query"
        f"?where=1%3D1&geometry={lon - dlon:.6f}%2C{lat - dlat:.6f}%2C{lon + dlon:.6f}%2C{lat + dlat:.6f}"
        f"&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects"
        f"&outFields=Einwohner,Unter18,a65undaelter,DurchschnHHGroesse,Eigentuemerquote,Vor1919,a1919bis1948,a1949bis1978,a1979bis1990,a1991bis2000,a2001bis2010,a2011bis2019,a2020undspaeter"
        f"&returnGeometry=false&resultRecordCount=100&f=json"
    )
    v = get_json(url)
    feats = (v or {}).get("features") or []
    pop = u18 = o65 = hh_w = hh_s = own_w = own_s = 0.0
    era_keys = [("Vor1919", 1905), ("a1919bis1948", 1934), ("a1949bis1978", 1964), ("a1979bis1990", 1985),
                ("a1991bis2000", 1995), ("a2001bis2010", 2005), ("a2011bis2019", 2015), ("a2020undspaeter", 2021)]
    era_c = [0.0] * len(era_keys)
    for f in feats:
        a = f.get("attributes") or {}
        p = max(0.0, _num(a, "Einwohner") or 0.0)
        pop += p
        u18 += max(0.0, _num(a, "Unter18") or 0.0)
        o65 += max(0.0, _num(a, "a65undaelter") or 0.0)
        wt = max(1.0, p)
        h = _num(a, "DurchschnHHGroesse")
        if h is not None and 1.0 <= h <= 8.0:
            hh_s += h * wt
            hh_w += wt
        o = _num(a, "Eigentuemerquote")
        if o is not None and 0.0 <= o <= 100.0:
            own_s += o * wt
            own_w += wt
        for k_i, (ek, _) in enumerate(era_keys):
            era_c[k_i] += max(0.0, _num(a, ek) or 0.0)
    if hh_w <= 0.0:
        return None
    ms = hh_s / hh_w
    ch = max(0.01, min(0.80, (u18 / pop) * ms / 1.7)) if pop > 0.0 else None
    se = max(0.02, min(0.85, (o65 / pop) * ms / 1.35)) if pop > 0.0 else None
    own = max(0.0, min(1.0, (own_s / own_w) / 100.0)) if own_w > 0.0 else None
    med_yr = _median_from_bins([(era_c[i], yr) for i, (_, yr) in enumerate(era_keys)])
    return {
        "zone": f"DE_{lat:.3f}_{lon:.3f}", "mean_size": ms, "p1_share": None,
        "children": ch, "senior": se, "no_car": None, "second_car": None,
        "owner_share": own, "single_family_share": None, "median_year_built": med_yr,
    }


def fetch_fr_insee(lat, lon):
    c = get_json(f"https://geo.api.gouv.fr/communes?lat={lat:.6f}&lon={lon:.6f}&fields=code,nom")
    if not isinstance(c, list) or not c:
        return None
    code = c[0].get("code")
    if not code:
        return None

    def insee(dataset, query):
        v = get_json(f"https://api.insee.fr/melodi/data/{dataset}?{query}&maxResult=250", headers={"Accept": "application/json"})
        obs = (v or {}).get("observations") or []
        rows = []
        for o in obs:
            dims = o.get("dimensions") or {}
            yr = str(dims.get("TIME_PERIOD") or "")
            val = ((o.get("measures") or {}).get("OBS_VALUE_NIVEAU") or {}).get("value")
            if val is not None:
                rows.append((yr, dims, float(val)))
        if not rows:
            return []
        latest = max(r[0] for r in rows)
        return [(d, val) for yr, d, val in rows if yr == latest]

    log = insee("DS_RP_LOGEMENT_PRINC", f"GEO=COM-{code}&OCS=DW_MAIN&BUILD_END=_T&NRG_SRC=_T&NOR=_T&L_STAY=_T&CARPARK=_T")
    if not log:
        return None
    find_log = lambda m, cars, tdw, tsh: next((v for d, v in log if d.get("RP_MEASURE") == m and d.get("CARS") == cars and d.get("TDW") == tdw and d.get("TSH") == tsh), None)
    hh = find_log("DWELLINGS", "_T", "_T", "_T")
    pop = find_log("DWELLINGS_POPSIZE", "_T", "_T", "_T")
    if not hh or not pop or hh <= 0.0 or pop <= 0.0:
        return None
    ms = max(1.0, min(6.0, pop / hh))
    c0 = find_log("DWELLINGS", "C0", "_T", "_T")
    cg1 = find_log("DWELLINGS", "C_GE1", "_T", "_T")
    cg2 = find_log("DWELLINGS", "C_GE2", "_T", "_T")
    no_car = max(0.0, min(0.95, c0 / hh)) if c0 is not None else None
    second_car = max(0.0, min(0.95, cg2 / cg1)) if (cg2 is not None and cg1 and cg1 > 0.0) else None
    sf = find_log("DWELLINGS", "_T", "1", "_T")
    sf = max(0.0, min(1.0, sf / hh)) if sf is not None else None
    own = find_log("DWELLINGS", "_T", "_T", "100")
    own = max(0.0, min(1.0, own / hh)) if own is not None else None
    men = insee("DS_RP_MENAGES_COMP", f"GEO=COM-{code}&OCS=DW_MAIN&PCS=_T&RP_MEASURE=DWELLINGS")
    find_tph = lambda tph: next((v for d, v in men if d.get("TPH") == tph), None)
    p1v = find_tph("11")
    p1 = max(0.05, min(0.90, p1v / hh)) if p1v is not None else None
    k1, k2 = find_tph("MF21"), find_tph("MF222")
    ch = max(0.01, min(0.85, (k1 + k2) / hh)) if (k1 is not None and k2 is not None) else None
    ages = insee("DS_RP_MENAGES_PRINC", f"GEO=COM-{code}&CIVIL_STATUS=_T&COUPLE=_T&OCS=_T&NOC=_T&RP_MEASURE=POP")
    find_age = lambda a: next((v for d, v in ages if d.get("AGE") == a), None)
    a1, a2, atot = find_age("Y65T79"), find_age("Y_GE80"), find_age("Y_GE15")
    se = max(0.02, min(0.85, ((a1 + a2) / atot) * ms / 1.35)) if (a1 is not None and a2 is not None and atot and atot > 0.0) else None
    return {
        "zone": f"FR_{code}", "mean_size": ms, "p1_share": p1, "children": ch, "senior": se,
        "no_car": no_car, "second_car": second_car, "owner_share": own,
        "single_family_share": sf, "median_year_built": None,
    }


def fetch_au_abs(lat, lon):
    g = get_json(
        f"https://geo.abs.gov.au/arcgis/rest/services/ASGS2021/SA2/MapServer/0/query"
        f"?geometry={lon:.6f},{lat:.6f}&geometryType=esriGeometryPoint&inSR=4326&spatialRel=esriSpatialRelIntersects"
        f"&outFields=sa2_code_2021,state_code_2021&returnGeometry=false&f=json"
    )
    feats = (g or {}).get("features") or []
    attrs = (feats[0].get("attributes") or {}) if feats else {}
    sa2 = attrs.get("sa2_code_2021")
    state = attrs.get("state_code_2021")
    if not sa2 or not state:
        return None

    def sdmx(flow, key):
        v = get_json(
            f"https://data.api.abs.gov.au/rest/data/ABS,{flow}/{key}?dimensionAtObservation=AllDimensions",
            headers={"Accept": "application/vnd.sdmx.data+json;version=1.0"},
        )
        dims = (((v or {}).get("data") or {}).get("structure") or {}).get("dimensions", {}).get("observation") or []
        dsets = ((v or {}).get("data") or {}).get("dataSets") or []
        obs = (dsets[0].get("observations") or {}) if dsets else {}
        out = {}
        for k, arr in obs.items():
            if not arr or arr[0] is None:
                continue
            parts = k.split(":")
            try:
                codes = tuple(dims[i]["values"][int(parts[i])]["id"] for i in range(len(parts)))
                out[codes] = float(arr[0])
            except Exception:
                pass
        return out

    g35 = sdmx("C21_G35_SA2", f"..{sa2}.SA2.{state}")
    nprd = lambda code: next((v for c, v in g35.items() if len(c) >= 2 and c[0] == code and c[1] == "_T"), 0.0)
    res5 = _norm5([nprd("1"), nprd("2"), nprd("3"), nprd("4"), nprd("5") + nprd("6")])
    if res5 is None:
        return None
    p1, ms = res5
    g02 = sdmx("C21_G02_SA2", f".{sa2}.SA2.{state}")
    ms2 = next((v for c, v in g02.items() if c and c[0] == "8" and 1.0 <= v <= 8.0), None)
    if ms2 is not None:
        ms = ms2
    g34 = sdmx("C21_G34_SA2", f"..{sa2}.SA2.{state}")
    gv = lambda m, k, s: next((v for c, v in m.items() if len(c) >= 2 and c[0] == k and c[1] == s), 0.0)
    tot = max(gv(g34, "V_T", "D"), sum(gv(g34, str(i), "D") for i in range(5)))
    no_car = second_car = None
    if tot > 0.0:
        zero = gv(g34, "0", "D")
        two_p = gv(g34, "2", "D") + gv(g34, "3", "D") + gv(g34, "4", "D")
        no_car = max(0.0, min(0.95, zero / tot))
        second_car = max(0.0, min(0.95, two_p / max(1.0, tot - zero)))
    g37 = sdmx("C21_G37_SA2", f"..{sa2}.SA2.{state}")
    t37 = gv(g37, "_T", "_T")
    own = max(0.0, min(1.0, (gv(g37, "1", "_T") + gv(g37, "2", "_T")) / t37)) if t37 > 0.0 else None
    g36 = sdmx("C21_G36_SA2", f"..{sa2}.SA2.{state}")
    t36 = gv(g36, "OCC", "D")
    sf = max(0.0, min(1.0, gv(g36, "11", "D") / t36)) if t36 > 0.0 else None
    g01 = sdmx("C21_G01_SA2", f"..{sa2}.SA2.{state}")
    g01v = lambda k: next((v for c, v in g01.items() if len(c) >= 2 and c[0] == "3" and c[1] == k), 0.0)
    p_tot = g01v("P_1")
    ch = se = None
    if p_tot > 0.0:
        ch = max(0.01, min(0.80, ((g01v("0_4") + g01v("5_14")) / p_tot) * ms / 1.6))
        se = max(0.02, min(0.85, ((g01v("65_74") + g01v("75_84") + g01v("GE85")) / p_tot) * ms / 1.4))
    return {
        "zone": f"AU_{sa2}", "mean_size": ms, "p1_share": p1, "children": ch, "senior": se,
        "no_car": no_car, "second_car": second_car, "owner_share": own,
        "single_family_share": sf, "median_year_built": None,
    }


def fetch_demo(cc, lat, lon):
    if cc == "US":
        return fetch_us_acs(lat, lon)
    if cc == "NL":
        return fetch_nl_cbs(lat, lon)
    if cc == "GB":
        return fetch_uk_nomis(lat, lon)
    if cc == "DE":
        return fetch_de_zensus(lat, lon)
    if cc == "FR":
        return fetch_fr_insee(lat, lon)
    if cc == "AU":
        return fetch_au_abs(lat, lon)
    return None


def square_features(polys, roads_sub, sq_area_m2, lat, lon, cc, clim):
    if len(polys) < 12:
        return None
    areas = np.array([p.area for p in polys], float)
    btree = STRtree(polys)
    attached = 0
    for i, p in enumerate(polys):
        for j in btree.query(p.buffer(0.5)):
            if j != i and p.distance(polys[j]) < 0.5:
                attached += 1
                break
    sq_km2 = sq_area_m2 / 1e6
    tot_r = sum(r[0].length for r in roads_sub)
    maj_r = sum(r[0].length for r in roads_sub if r[1])
    c = clim.get(lat, lon)
    cvec = [float(c["mean_temp_c"]), float(c["min_temp_c"]), float(c["precip_mm_yr"]), 1.0 if c["arid"] else 0.0] if c else [math.nan] * 4
    return np.array([
        len(polys) / sq_km2,
        float(np.median(areas)),
        float(np.percentile(areas, 25)),
        float(np.percentile(areas, 75)),
        float(np.percentile(areas, 90)),
        float(np.std(areas)),
        float(np.mean(areas < 130.0)),
        float(np.mean(areas >= 350.0)),
        float(areas.sum() / sq_area_m2),
        attached / len(polys),
        (tot_r / 1000.0) / sq_km2,
        maj_r / max(tot_r, 1.0),
        abs(float(lat)),
        1.0 if cc == "US" else 0.0,
        1.0 if cc in EU_CC else 0.0,
        1.0 if cc == "AU" else 0.0,
        *cvec,
    ], float)


def build_squares():
    clim = ClimateStore()
    bdir = EXP_DIR / "overture_b"
    rdir = EXP_DIR / "overture_r"
    covered_cc = {"US", "NL", "GB", "DE", "FR", "AU"}
    squares = []
    for pf in sorted(bdir.glob("*.parquet")):
        tb = pq.read_table(pf, columns=["cc", "split", "lat", "lon"])
        if tb.num_rows < 100:
            continue
        cid = pf.stem
        cc = tb["cc"][0].as_py()
        if cc not in covered_cc:
            continue
        sp = tb["split"][0].as_py()
        lat0 = float(tb["lat"][0].as_py())
        lon0 = float(tb["lon"][0].as_py())
        if sp == "train" and not is_train_clean(lat0, lon0):
            continue
        kx, ky, to_xy = local_proj(lat0, lon0)
        polys = load_overture_polys(pf, to_xy, min_area=35.0, max_area=25000.0, fix=True)
        if len(polys) < 40:
            continue
        roads = [(ln, cls in MAJOR_HW) for ln, cls in load_overture_roads(rdir / pf.name, to_xy)]
        btree = STRtree(polys)
        rtree = STRtree([r[0] for r in roads]) if roads else None
        xs = [p.centroid.x for p in polys]
        ys = [p.centroid.y for p in polys]
        x0, x1 = np.percentile(xs, 12), np.percentile(xs, 88)
        y0, y1 = np.percentile(ys, 12), np.percentile(ys, 88)
        n_grid = 2 if cc in ("FR", "DE") else 3
        gx = np.linspace(x0, x1, n_grid) if x1 - x0 >= 700.0 else [0.5 * (x0 + x1)]
        gy = np.linspace(y0, y1, n_grid) if y1 - y0 >= 700.0 else [0.5 * (y0 + y1)]
        for ix, cx in enumerate(gx):
            for iy, cy in enumerate(gy):
                la = lat0 + cy / ky
                lo = lon0 + cx / kx
                if sp == "train" and not is_train_clean(la, lo):
                    continue
                win = box(cx - 300.0, cy - 300.0, cx + 300.0, cy + 300.0)
                sub_p = [polys[j] for j in btree.query(win) if win.contains(polys[j].centroid)]
                sub_r = [(roads[j][0].intersection(win), roads[j][1]) for j in rtree.query(win) if roads[j][0].intersects(win)] if rtree is not None else []
                sub_r = [(g, m) for g, m in sub_r if not g.is_empty]
                x = square_features(sub_p, sub_r, 600.0 * 600.0, la, lo, cc, clim)
                if x is not None:
                    squares.append({"id": f"{cid}_{ix}_{iy}", "site": cid, "cc": cc, "split": sp, "lat": la, "lon": lo, "X": x})
    return squares


def main():
    do_export = "--export" in sys.argv
    squares = build_squares()
    cache = json.loads(DEMO_CACHE.read_text(encoding="utf-8")) if DEMO_CACHE.exists() else {}
    todo = [s for s in squares if s["id"] not in cache]
    if todo:
        print(f"fetching open small-area census for {len(todo)} squares across {len(set(s['site'] for s in todo))} cities...", flush=True)
        with concurrent.futures.ThreadPoolExecutor(max_workers=12) as ex:
            futs = {ex.submit(fetch_demo, s["cc"], s["lat"], s["lon"]): s["id"] for s in todo}
            done = 0
            for f in concurrent.futures.as_completed(futs):
                sid = futs[f]
                cache[sid] = f.result()
                done += 1
                if done % 30 == 0:
                    print(f"  census {done}/{len(todo)}", flush=True)
                    DEMO_CACHE.write_text(json.dumps(cache, separators=(",", ":")), encoding="utf-8")
        DEMO_CACHE.write_text(json.dumps(cache, separators=(",", ":")), encoding="utf-8")

    rows = []
    seen_zones = set()
    for s in squares:
        d = cache.get(s["id"])
        if not d:
            continue
        zkey = (s["site"], d.get("zone"))
        if s["cc"] == "FR" and zkey in seen_zones:
            continue
        seen_zones.add(zkey)
        rows.append({**s, "demo": d})

    Xall = np.stack([r["X"] for r in rows])
    nan_rate = float(np.isnan(Xall).mean())
    print(f"demographics rows={len(rows)} (train={sum(1 for r in rows if r['split']=='train')} sites={len(set(r['site'] for r in rows if r['split']=='train'))}, test={sum(1 for r in rows if r['split']=='test')} sites={len(set(r['site'] for r in rows if r['split']=='test'))}), nan_rate={nan_rate:.4%}", flush=True)

    targets = [
        ("mean_size", 1.2, 4.5, 4, 25.0, 40, None),
        ("p1_share", 0.08, 0.80, 4, 25.0, 40, None),
        ("children", 0.04, 0.65, 4, 25.0, 40, "morph"),
        ("senior", 0.05, 0.65, 8, 8.0, 60, "m+geo"),
        ("no_car", 0.02, 0.85, 8, 8.0, 60, None),
        ("second_car", 0.02, 0.85, 8, 8.0, 60, None),
        ("owner_share", 0.05, 0.95, 8, 8.0, 60, None),
        ("single_family_share", 0.02, 0.98, 4, 25.0, 40, None),
        ("median_year_built", 1880.0, 2022.0, 4, 25.0, 40, None),
    ]
    cc_labels = {
        "US": "US Census ACS 5-yr",
        "GB": "UK ONS 2021 Nomis",
        "NL": "NL CBS 2024 WFS",
        "FR": "FR INSEE Melodi",
        "AU": "AU ABS 2021 SA2",
        "DE": "DE Zensus 2022",
    }
    loaded_cc = sorted(set(r["cc"] for r in rows))
    src_label = " + ".join(cc_labels[c] for c in loaded_cc if c in cc_labels) + " + Overture + NASA POWER"
    bundle = {}
    metrics = {
        "source": src_label,
        "countries_loaded": {c: sum(1 for r in rows if r["cc"] == c) for c in loaded_cc},
        "total_squares": len(rows),
        "train_squares": sum(1 for r in rows if r["split"] == "train"),
        "test_squares": sum(1 for r in rows if r["split"] == "test"),
        "feature_nan_rate": nan_rate,
        "targets": {},
    }
    for key, lo, hi, ml, l2, mi, fmode in targets:
        tr = [r for r in rows if r["split"] == "train" and r["demo"].get(key) is not None]
        te = [r for r in rows if r["split"] == "test" and r["demo"].get(key) is not None]
        if len(tr) < 20 or len(te) < 5:
            continue
        if fmode == "morph":
            allow = [j for j, f in enumerate(FEATS) if not f.startswith("clim_") and f != "abs_lat"]
        elif fmode == "m+geo":
            allow = [j for j, f in enumerate(FEATS) if not f.startswith("clim_")]
        else:
            allow = list(range(len(FEATS)))
        Xtr0 = np.stack([r["X"][allow] for r in tr])
        ytr0 = np.array([float(r["demo"][key]) for r in tr], float)
        clim_pos = [k for k, j in enumerate(allow) if FEATS[j].startswith("clim_")]
        if clim_pos:
            Xd = Xtr0.copy()
            Xd[:, clim_pos] = np.nan
            Xtr = np.vstack([Xtr0, Xd])
            ytr = np.concatenate([ytr0, ytr0])
            sw = np.concatenate([np.ones(len(Xtr0), float), np.full(len(Xd), 0.2, float)])
        else:
            Xtr, ytr, sw = Xtr0, ytr0, None
        Xte = np.stack([r["X"][allow] for r in te])
        yte = np.array([float(r["demo"][key]) for r in te], float)
        cols = [k for k in range(Xtr.shape[1]) if len(np.unique(Xtr[np.isfinite(Xtr[:, k]), k])) >= 2]
        used_feats = [FEATS[allow[k]] for k in cols]
        m = HistGradientBoostingRegressor(loss="absolute_error", max_iter=mi, learning_rate=0.04, max_leaf_nodes=ml, min_samples_leaf=14, l2_regularization=l2, random_state=0).fit(Xtr[:, cols], ytr, sample_weight=sw)
        pred = np.clip(m.predict(Xte[:, cols]), lo, hi)
        med = float(np.median(ytr0))
        mae = float(np.mean(np.abs(pred - yte)))
        bmae = float(np.mean(np.abs(med - yte)))
        beats = mae < bmae
        t_cc = sorted(set(r["cc"] for r in tr + te))
        print(f"  {key:20s}: train={len(tr):3d} test={len(te):2d} MAE={mae:.4f} vs median={bmae:.4f} exported={beats} cc={t_cc}", flush=True)
        metrics["targets"][key] = {
            "train_n": len(tr), "test_n": len(te), "countries": t_cc,
            "mae": round(mae, 4), "baseline_mae": round(bmae, 4), "exported": beats,
        }
        if beats:
            doc = export_gbdt(m, used_feats)
            chk = float(np.abs(eval_doc(doc, Xte[:40, cols])[:, 0] - m.predict(Xte[:40, cols])).max())
            assert chk < 1e-6, chk
            bundle[key] = doc

    METRICS_OUT.parent.mkdir(parents=True, exist_ok=True)
    METRICS_OUT.write_text(json.dumps(metrics, indent=2), encoding="utf-8")
    if do_export:
        out_p = MODELS / "demographics_fallback.json"
        out_p.write_text(json.dumps(bundle, separators=(",", ":")), encoding="utf-8")
        print(f"exported {out_p.name}: {len(bundle)} models, {out_p.stat().st_size // 1024} KB", flush=True)


if __name__ == "__main__":
    main()
