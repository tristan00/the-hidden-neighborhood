import json
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import holdout_guard

SEEDS: list[tuple[str, str, str, str, float, float]] = [
    ("na_burlington_vt", "na", "suburban", "cold", 44.4685, -73.2088),
    ("na_boise_id", "na", "suburban", "arid", 43.6212, -116.2145),
    ("na_savannah_ga", "na", "row", "temperate", 32.0672, -81.0954),
    ("na_tucson_az", "na", "suburban", "arid", 32.2384, -110.9462),
    ("na_desmoines_ia", "na", "suburban", "cold", 41.5912, -93.6485),
    ("na_halifax_ns", "na", "row", "cold", 44.6428, -63.5912),
    ("na_calgary_ab", "na", "suburban", "cold", 51.0314, -114.0885),
    ("na_ottawa_on", "na", "suburban", "cold", 45.3982, -75.6914),
    ("na_neworleans_la", "na", "dense", "tropical", 29.9614, -90.0682),
    ("na_pittsburgh_pa", "na", "row", "temperate", 40.4518, -79.9312),
    ("na_omaha_ne", "na", "suburban", "cold", 41.2642, -95.9814),
    ("na_spokane_wa", "na", "suburban", "temperate", 47.6485, -117.4112),
    ("na_raleigh_nc", "na", "suburban", "temperate", 35.7924, -78.6518),
    ("na_madison_wi", "na", "suburban", "cold", 43.0812, -89.3645),
    ("na_albuquerque_nm", "na", "suburban", "arid", 35.0845, -106.6185),
    ("na_santafe_nm", "na", "rural", "arid", 35.6782, -105.9485),
    ("na_quebeccity_qc", "na", "row", "cold", 46.8085, -71.2245),
    ("na_winnipeg_mb", "na", "suburban", "cold", 49.8785, -97.1524),
    ("na_charleston_sc", "na", "dense", "temperate", 32.7885, -79.9382),
    ("na_eugene_or", "na", "suburban", "temperate", 44.0412, -123.0842),
    ("euwn_bristol_gb", "eu_west_north", "row", "temperate", 51.4648, -2.5985),
    ("euwn_edinburgh_gb", "eu_west_north", "dense", "temperate", 55.9412, -3.2045),
    ("euwn_cork_ie", "eu_west_north", "row", "temperate", 51.8942, -8.4812),
    ("euwn_ghent_be", "eu_west_north", "row", "temperate", 51.0462, 3.7185),
    ("euwn_groningen_nl", "eu_west_north", "row", "temperate", 53.2145, 6.5582),
    ("euwn_aarhus_dk", "eu_west_north", "dense", "cold", 56.1612, 10.2045),
    ("euwn_gothenburg_se", "eu_west_north", "suburban", "cold", 57.6942, 11.9812),
    ("euwn_bergen_no", "eu_west_north", "row", "cold", 60.3885, 5.3312),
    ("euwn_tampere_fi", "eu_west_north", "suburban", "cold", 61.4942, 23.7512),
    ("euwn_nantes_fr", "eu_west_north", "row", "temperate", 47.2245, -1.5612),
    ("euwn_strasbourg_fr", "eu_west_north", "dense", "temperate", 48.5885, 7.7612),
    ("euwn_freiburg_de", "eu_west_north", "suburban", "temperate", 47.9885, 7.8412),
    ("euwn_bremen_de", "eu_west_north", "row", "temperate", 53.0842, 8.8212),
    ("euwn_graz_at", "eu_west_north", "suburban", "temperate", 47.0685, 15.4485),
    ("euwn_basel_ch", "eu_west_north", "row", "temperate", 47.5485, 7.5812),
    ("euwn_leeds_gb", "eu_west_north", "row", "temperate", 53.8185, -1.5642),
    ("euwn_cardiff_gb", "eu_west_north", "row", "temperate", 51.4912, -3.1885),
    ("euwn_lyon_fr", "eu_west_north", "dense", "temperate", 45.7512, 4.8512),
    ("euwn_maastricht_nl", "eu_west_north", "row", "temperate", 50.8485, 5.6912),
    ("euwn_reykjavik_is", "eu_west_north", "suburban", "cold", 64.1385, -21.9212),
    ("euse_krakow_pl", "eu_south_east", "dense", "cold", 50.0542, 19.9512),
    ("euse_brno_cz", "eu_south_east", "row", "temperate", 49.2045, 16.5985),
    ("euse_budapest_hu", "eu_south_east", "dense", "temperate", 47.5085, 19.0712),
    ("euse_ljubljana_si", "eu_south_east", "suburban", "temperate", 46.0585, 14.5185),
    ("euse_zagreb_hr", "eu_south_east", "suburban", "temperate", 45.8045, 15.9612),
    ("euse_cluj_ro", "eu_south_east", "suburban", "temperate", 46.7685, 23.5812),
    ("euse_plovdiv_bg", "eu_south_east", "dense", "temperate", 42.1445, 24.7412),
    ("euse_thessaloniki_gr", "eu_south_east", "dense", "arid", 40.6285, 22.9545),
    ("euse_bologna_it", "eu_south_east", "dense", "temperate", 44.4985, 11.3512),
    ("euse_palermo_it", "eu_south_east", "dense", "arid", 38.1245, 13.3542),
    ("euse_valencia_es", "eu_south_east", "dense", "arid", 39.4642, -0.3685),
    ("euse_seville_es", "eu_south_east", "row", "arid", 37.3845, -5.9812),
    ("euse_porto_pt", "eu_south_east", "row", "temperate", 41.1585, -8.6185),
    ("euse_coimbra_pt", "eu_south_east", "suburban", "temperate", 40.2112, -8.4212),
    ("euse_tallinn_ee", "eu_south_east", "suburban", "cold", 59.4245, 24.7385),
    ("euse_vilnius_lt", "eu_south_east", "suburban", "cold", 54.6885, 25.2712),
    ("euse_belgrade_rs", "eu_south_east", "dense", "temperate", 44.8045, 20.4712),
    ("euse_gdansk_pl", "eu_south_east", "suburban", "cold", 54.3785, 18.6112),
    ("euse_verona_it", "eu_south_east", "row", "temperate", 45.4345, 10.9885),
    ("euse_bilbao_es", "eu_south_east", "dense", "temperate", 43.2612, -2.9345),
    ("ea_kyoto_jp", "east_asia", "row", "temperate", 35.0245, 135.7585),
    ("ea_sapporo_jp", "east_asia", "suburban", "cold", 43.0542, 141.3385),
    ("ea_fukuoka_jp", "east_asia", "dense", "temperate", 33.5845, 130.3912),
    ("ea_kanazawa_jp", "east_asia", "row", "temperate", 36.5645, 136.6542),
    ("ea_nagoya_jp", "east_asia", "suburban", "temperate", 35.1645, 136.9312),
    ("ea_sendai_jp", "east_asia", "suburban", "temperate", 38.2685, 140.8612),
    ("ea_hiroshima_jp", "east_asia", "dense", "temperate", 34.3885, 132.4612),
    ("ea_busan_kr", "east_asia", "dense", "temperate", 35.1645, 129.0642),
    ("ea_daegu_kr", "east_asia", "dense", "temperate", 35.8645, 128.5912),
    ("ea_jeonju_kr", "east_asia", "row", "temperate", 35.8212, 127.1485),
    ("ea_suwon_kr", "east_asia", "suburban", "temperate", 37.2745, 127.0185),
    ("ea_taipei_tw", "east_asia", "dense", "tropical", 25.0285, 121.5412),
    ("ea_tainan_tw", "east_asia", "row", "tropical", 22.9945, 120.2085),
    ("ea_taichung_tw", "east_asia", "dense", "tropical", 24.1512, 120.6642),
    ("ea_kaohsiung_tw", "east_asia", "dense", "tropical", 22.6312, 120.3045),
    ("ea_hongkong_hk", "east_asia", "dense", "tropical", 22.3312, 114.1785),
    ("ea_matsuyama_jp", "east_asia", "suburban", "temperate", 33.8385, 132.7685),
    ("ea_naha_jp", "east_asia", "dense", "tropical", 26.2185, 127.6845),
    ("ea_gwangju_kr", "east_asia", "suburban", "temperate", 35.1545, 126.9112),
    ("ea_hualien_tw", "east_asia", "suburban", "tropical", 23.9812, 121.6045),
    ("ssea_chiangmai_th", "south_se_asia", "suburban", "tropical", 18.7912, 98.9845),
    ("ssea_bangkok_th", "south_se_asia", "dense", "tropical", 13.7312, 100.5685),
    ("ssea_penang_my", "south_se_asia", "row", "tropical", 5.4185, 100.3312),
    ("ssea_kualalumpur_my", "south_se_asia", "suburban", "tropical", 3.1345, 101.6685),
    ("ssea_singapore_sg", "south_se_asia", "dense", "tropical", 1.3145, 103.8985),
    ("ssea_hanoi_vn", "south_se_asia", "dense", "tropical", 21.0212, 105.8445),
    ("ssea_danang_vn", "south_se_asia", "row", "tropical", 16.0585, 108.2185),
    ("ssea_cebu_ph", "south_se_asia", "dense", "tropical", 10.3145, 123.8945),
    ("ssea_iloilo_ph", "south_se_asia", "suburban", "tropical", 10.7012, 122.5645),
    ("ssea_yogyakarta_id", "south_se_asia", "dense", "tropical", -7.7912, 110.3712),
    ("ssea_bandung_id", "south_se_asia", "dense", "tropical", -6.9085, 107.6145),
    ("ssea_denpasar_id", "south_se_asia", "suburban", "tropical", -8.6645, 115.2212),
    ("ssea_bengaluru_in", "south_se_asia", "dense", "tropical", 12.9785, 77.6412),
    ("ssea_pune_in", "south_se_asia", "dense", "tropical", 18.5145, 73.8412),
    ("ssea_kochi_in", "south_se_asia", "suburban", "tropical", 9.9685, 76.2885),
    ("ssea_jaipur_in", "south_se_asia", "dense", "arid", 26.9045, 75.8045),
    ("ssea_chandigarh_in", "south_se_asia", "suburban", "arid", 30.7345, 76.7845),
    ("ssea_colombo_lk", "south_se_asia", "suburban", "tropical", 6.9045, 79.8685),
    ("ssea_kathmandu_np", "south_se_asia", "dense", "temperate", 27.7112, 85.3185),
    ("ssea_phnompenh_kh", "south_se_asia", "dense", "tropical", 11.5585, 104.9212),
    ("latam_guadalajara_mx", "latin_america", "row", "arid", 20.6745, -103.3685),
    ("latam_oaxaca_mx", "latin_america", "row", "arid", 17.0645, -96.7212),
    ("latam_merida_mx", "latin_america", "row", "tropical", 20.9745, -89.6212),
    ("latam_queretaro_mx", "latin_america", "suburban", "arid", 20.5912, -100.3912),
    ("latam_medellin_co", "latin_america", "dense", "tropical", 6.2445, -75.5912),
    ("latam_bogota_co", "latin_america", "dense", "temperate", 4.6485, -74.0645),
    ("latam_quito_ec", "latin_america", "dense", "temperate", -0.1945, -78.4945),
    ("latam_lima_pe", "latin_america", "dense", "arid", -12.1185, -77.0312),
    ("latam_arequipa_pe", "latin_america", "row", "arid", -16.3945, -71.5345),
    ("latam_santiago_cl", "latin_america", "row", "arid", -33.4385, -70.6185),
    ("latam_valdivia_cl", "latin_america", "suburban", "temperate", -39.8185, -73.2412),
    ("latam_cordoba_ar", "latin_america", "row", "temperate", -31.4185, -64.1845),
    ("latam_mendoza_ar", "latin_america", "suburban", "arid", -32.8912, -68.8445),
    ("latam_montevideo_uy", "latin_america", "row", "temperate", -34.9045, -56.1612),
    ("latam_curitiba_br", "latin_america", "suburban", "temperate", -25.4312, -49.2785),
    ("latam_florianopolis_br", "latin_america", "suburban", "tropical", -27.5945, -48.5445),
    ("latam_belohorizonte_br", "latin_america", "dense", "tropical", -19.9312, -43.9385),
    ("latam_recife_br", "latin_america", "dense", "tropical", -8.0445, -34.8945),
    ("latam_sanjose_cr", "latin_america", "suburban", "tropical", 9.9345, -84.0645),
    ("latam_panama_pa", "latin_america", "suburban", "tropical", 8.9845, -79.5245),
    ("oc_brisbane_au", "oceania", "suburban", "tropical", -27.4545, 153.0145),
    ("oc_bendigo_au", "oceania", "suburban", "arid", -36.7585, 144.2785),
    ("oc_perth_au", "oceania", "suburban", "arid", -31.9445, 115.8645),
    ("oc_hobart_au", "oceania", "suburban", "temperate", -42.8885, 147.3245),
    ("oc_canberra_au", "oceania", "suburban", "temperate", -35.2745, 149.1245),
    ("oc_newcastle_au", "oceania", "suburban", "temperate", -32.9285, 151.7685),
    ("oc_geelong_au", "oceania", "suburban", "temperate", -38.1512, 144.3545),
    ("oc_cairns_au", "oceania", "suburban", "tropical", -16.9212, 145.7685),
    ("oc_darwin_au", "oceania", "suburban", "tropical", -12.4545, 130.8412),
    ("oc_fremantle_au", "oceania", "row", "arid", -32.0545, 115.7512),
    ("oc_auckland_nz", "oceania", "suburban", "temperate", -36.8645, 174.7545),
    ("oc_wellington_nz", "oceania", "row", "temperate", -41.2985, 174.7785),
    ("oc_christchurch_nz", "oceania", "suburban", "temperate", -43.5245, 172.6245),
    ("oc_dunedin_nz", "oceania", "suburban", "cold", -45.8685, 170.5045),
    ("oc_nelson_nz", "oceania", "suburban", "temperate", -41.2745, 173.2845),
    ("oc_hamilton_nz", "oceania", "suburban", "temperate", -37.7885, 175.2785),
    ("oc_launceston_au", "oceania", "suburban", "temperate", -41.4385, 147.1445),
    ("oc_toowoomba_au", "oceania", "rural", "temperate", -27.5612, 151.9545),
    ("oc_ballarat_au", "oceania", "suburban", "temperate", -37.5612, 143.8545),
    ("oc_napier_nz", "oceania", "suburban", "temperate", -39.4912, 176.9145),
    ("afme_capetown_za", "africa_mena", "suburban", "arid", -33.9385, 18.4145),
    ("afme_durban_za", "africa_mena", "suburban", "tropical", -29.8445, 31.0145),
    ("afme_pretoria_za", "africa_mena", "suburban", "temperate", -25.7512, 28.2212),
    ("afme_windhoek_na", "africa_mena", "suburban", "arid", -22.5645, 17.0845),
    ("afme_gaborone_bw", "africa_mena", "suburban", "arid", -24.6545, 25.9145),
    ("afme_nairobi_ke", "africa_mena", "suburban", "temperate", -1.2845, 36.7945),
    ("afme_kigali_rw", "africa_mena", "suburban", "tropical", -1.9485, 30.0845),
    ("afme_accra_gh", "africa_mena", "dense", "tropical", 5.5645, -0.1845),
    ("afme_dakar_sn", "africa_mena", "dense", "arid", 14.6945, -17.4545),
    ("afme_rabat_ma", "africa_mena", "dense", "arid", 34.0145, -6.8345),
    ("afme_marrakech_ma", "africa_mena", "dense", "arid", 31.6345, -8.0045),
    ("afme_tunis_tn", "africa_mena", "dense", "arid", 36.8045, 10.1745),
    ("afme_alexandria_eg", "africa_mena", "dense", "arid", 31.2145, 29.9345),
    ("afme_amman_jo", "africa_mena", "dense", "arid", 31.9545, 35.9145),
    ("afme_muscat_om", "africa_mena", "suburban", "arid", 23.5945, 58.4145),
    ("afme_izmir_tr", "africa_mena", "dense", "arid", 38.4245, 27.1445),
    ("afme_antalya_tr", "africa_mena", "dense", "arid", 36.8845, 30.7045),
    ("afme_tbilisi_ge", "africa_mena", "dense", "temperate", 41.7045, 44.7945),
    ("afme_yerevan_am", "africa_mena", "dense", "arid", 40.1845, 44.5145),
    ("afme_telaviv_il", "africa_mena", "dense", "arid", 32.0745, 34.7745),
]


def build_corpus(size_m: float = 250.0, min_holdout_km: float = 10.0) -> list[dict[str, Any]]:
    by_region: dict[str, list[tuple[str, str, str, str, float, float]]] = {}
    blocked = [x for x in holdout_guard.FORBIDDEN if not x[2].startswith("area_")] + holdout_guard.EVAL_SITES
    for row in SEEDS:
        sid, region, form, climate, lat, lon = row
        for flat, flon, name in blocked:
            d = holdout_guard.haversine_km(lat, lon, flat, flon)
            if d < min_holdout_km:
                raise ValueError(f"corpus site {sid} is {d:.2f} km from holdout/eval {name}")
        by_region.setdefault(region, []).append(row)

    out: list[dict[str, Any]] = []
    for region, rows in sorted(by_region.items()):
        for idx, (sid, _, form, climate, lat, lon) in enumerate(rows):
            split = "benchmark" if idx % 10 in (0, 3, 7) else "discovery"
            out.append(
                {
                    "id": sid,
                    "region": region,
                    "group": region,
                    "form": form,
                    "climate": climate,
                    "split": split,
                    "lat": lat,
                    "lon": lon,
                    "size_m": size_m,
                }
            )
    return out


def save_corpus(path: str | Path, size_m: float = 250.0) -> list[dict[str, Any]]:
    rows = build_corpus(size_m=size_m)
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(rows, indent=2), encoding="utf-8")
    return rows


if __name__ == "__main__":
    out = ROOT / "tools" / "visual_eval" / "corpus.json"
    rows = save_corpus(out)
    n_b = sum(1 for r in rows if r["split"] == "benchmark")
    print(f"wrote {out}: {len(rows)} sites ({len(rows) - n_b} discovery, {n_b} locked benchmark)")
