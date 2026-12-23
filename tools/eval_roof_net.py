import argparse
import os
import sys
import time
from collections import Counter
from types import SimpleNamespace
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))

from roof_model import (
    BACKBONE_NAME,
    ROOF_MATERIALS,
    ROOF_SHAPES,
    encode_crop,
    load_compact,
)
from train_roof_net import (
    DEFAULT_POOL,
    class_metrics,
    fit_temperature_ce,
    infer_logits,
    load_dataset,
    load_hold_ids,
    run_split_train,
)

DEFAULT_DATA = os.environ.get("MAPMAKER_ROOF_DATA")

COUNTRY_FOLDS = [
    {"Germany", "Austria", "Czechia"},
    {"Netherlands", "Finland", "Norway", "Switzerland", "Spain", "Portugal"},
    {"France", "Italy", "Japan"},
    {"Belgium", "United States", "Canada", "Australia", "New Zealand"},
]


def per_site_majority_acc(yt, sids):
    correct = 0
    for sid in set(sids.tolist()):
        m = sids == sid
        maj = Counter(yt[m].tolist()).most_common(1)[0][0]
        correct += int((yt[m] == maj).sum())
    return correct / max(len(yt), 1)


def expected_calibration_error(probs, yt, bins=10):
    conf = probs.max(axis=1)
    pred = probs.argmax(axis=1)
    acc = (pred == yt).astype(np.float64)
    ece = 0.0
    n = max(len(yt), 1)
    for b in range(bins):
        lo = b / bins
        hi = (b + 1) / bins
        m = (conf >= lo) & (conf < hi if b < bins - 1 else conf <= hi)
        if m.any():
            ece += (float(m.sum()) / n) * abs(float(acc[m].mean()) - float(conf[m].mean()))
    return ece


def print_conf_curve(name, probs, yt, thresholds=(0.50, 0.55, 0.60, 0.65, 0.70, 0.72, 0.75, 0.80)):
    conf = probs.max(axis=1)
    pred = probs.argmax(axis=1)
    corr = pred == yt
    print(f"confidence curve ({name}, n={len(yt)}):")
    for th in thresholds:
        m = conf >= th
        cov = float(m.mean())
        prec = float(corr[m].mean()) if m.any() else 0.0
        print(f"  conf >= {th:.2f}: cov={cov:.4f} ({int(m.sum()):5d}/{len(yt)}) prec={prec:.4f}")


def assign_country_folds(countries):
    fold_ids = np.full(len(countries), -1, dtype=np.int64)
    for fi, cset in enumerate(COUNTRY_FOLDS):
        for i, c in enumerate(countries):
            if c in cset:
                fold_ids[i] = fi
    for i, f in enumerate(fold_ids):
        if f < 0:
            fold_ids[i] = abs(hash(str(countries[i]))) % len(COUNTRY_FOLDS)
    return fold_ids


def assign_material_site_folds(ds, n_folds=4):
    idx_m = np.nonzero(ds["y_m"] >= 0)[0]
    sids_m = sorted(set(ds["sids"][idx_m].tolist()))
    site_rows = []
    for sid in sids_m:
        m = (ds["sids"] == sid) & (ds["y_m"] >= 0)
        ys = ds["y_m"][m]
        dom = Counter(ys.tolist()).most_common(1)[0][0]
        site_rows.append((dom, len(ys), sid))
    site_rows.sort(key=lambda t: (t[0], -t[1], t[2]))
    site_fold = {}
    for k, (_, _, sid) in enumerate(site_rows):
        site_fold[sid] = k % n_folds
    return np.array([site_fold.get(s, -1) for s in ds["sids"]], dtype=np.int64)


def run_cv(ds, args, dev):
    n = len(ds["sids"])
    fold_ids = assign_country_folds(ds["countries"])
    oof_sl = np.zeros((n, len(ROOF_SHAPES)), dtype=np.float32)
    oof_ml = np.zeros((n, len(ROOF_MATERIALS)), dtype=np.float32)
    oof_soll = np.zeros(n, dtype=np.float32)
    oof_stemp = np.ones(n, dtype=np.float32)
    fold_temps = []

    print("=== STRICT COUNTRY-GROUPED 4-FOLD CV ===")
    for fi in range(4):
        va_idx = np.nonzero(fold_ids == fi)[0]
        tr_idx = np.nonzero(fold_ids != fi)[0]
        if len(va_idx) == 0 or len(tr_idx) == 0:
            continue
        va_countries = sorted(set(ds["countries"][va_idx].tolist()))
        t0 = time.perf_counter()
        model, sl_v, ml_v, soll_v, st, mt, solt = run_split_train(ds, tr_idx, va_idx, args, dev, seed=args.seed + fi)
        if not args.tta:
            vx_l, vf_l = [], []
            for idx in va_idx:
                x, f = encode_crop(ds["crops"][idx], ds["masks"][idx], ds["feats"][idx])
                vx_l.append(x.astype(np.float16))
                vf_l.append(f)
            vx_t = torch.from_numpy(np.stack(vx_l))
            vf_t = torch.from_numpy(np.stack(vf_l))
            sl_v, ml_v, soll_v = infer_logits(model, vx_t, vf_t, dev, tta=False)
        oof_sl[va_idx] = sl_v
        oof_ml[va_idx] = ml_v
        oof_soll[va_idx] = soll_v
        oof_stemp[va_idx] = st
        fold_temps.append((st, mt, solt))

        ys_v = ds["y_s"][va_idx]
        sm = ys_v >= 0
        if sm.any():
            sp = torch.softmax(torch.from_numpy(sl_v[sm]) / st, dim=-1).numpy()
            yt, yp = ys_v[sm], sp.argmax(1)
            acc = float((yt == yp).mean())
            maj = Counter(yt.tolist()).most_common(1)[0][0]
            gmaj = float((yt == maj).mean())
            smaj = per_site_majority_acc(yt, ds["sids"][va_idx][sm])
            cm, mf1 = class_metrics(yt, yp, ROOF_SHAPES)
            pyra_r = cm["pyramidal"][1]
            print(
                f"fold {fi} {va_countries} ({time.perf_counter() - t0:.1f}s): "
                f"n={len(yt)} acc={acc:.4f} gmaj={gmaj:.4f} smaj={smaj:.4f} mf1={mf1:.4f} pyra_R={pyra_r:.3f} T={st:.3f}"
            )

    sm = ds["y_s"] >= 0
    yt = ds["y_s"][sm]
    sids_s = ds["sids"][sm]
    auth_s = ds["auth_s"][sm]
    scaled_sl = oof_sl[sm] / oof_stemp[sm, None]
    sp_oof = torch.softmax(torch.from_numpy(scaled_sl), dim=-1).numpy()
    yp = sp_oof.argmax(1)
    acc = float((yt == yp).mean())
    gmaj = float((yt == Counter(yt.tolist()).most_common(1)[0][0]).mean())
    smaj = per_site_majority_acc(yt, sids_s)
    cm, mf1 = class_metrics(yt, yp, ROOF_SHAPES)
    ece = expected_calibration_error(sp_oof, yt)
    print(f"\nOOF SHAPE ALL (n={len(yt)}): acc={acc:.4f} vs global_maj={gmaj:.4f} vs site_maj={smaj:.4f} mf1={mf1:.4f} ECE={ece:.4f}")
    for k, (p, r, f1, sup) in cm.items():
        print(f"  {k:12s} n={sup:5d} P={p:.3f} R={r:.3f} F1={f1:.3f}")
    print_conf_curve("shape all OOF", sp_oof, yt)

    if auth_s.any():
        yt_a = yt[auth_s]
        sp_a = sp_oof[auth_s]
        yp_a = sp_a.argmax(1)
        acc_a = float((yt_a == yp_a).mean())
        gmaj_a = float((yt_a == Counter(yt_a.tolist()).most_common(1)[0][0]).mean())
        smaj_a = per_site_majority_acc(yt_a, sids_s[auth_s])
        ece_a = expected_calibration_error(sp_a, yt_a)
        print(f"\nOOF SHAPE AUTHORITATIVE (n={len(yt_a)}): acc={acc_a:.4f} vs global_maj={gmaj_a:.4f} vs site_maj={smaj_a:.4f} ECE={ece_a:.4f}")
        print_conf_curve("shape auth OOF", sp_a, yt_a)

    solm = (ds["y_sol"] >= 0) & sm
    if solm.any():
        ysol = ds["y_sol"][solm]
        solp = 1.0 / (1.0 + np.exp(-oof_soll[solm]))
        sol_pred = (solp >= 0.5).astype(np.int64)
        tp = int(((ysol == 1) & (sol_pred == 1)).sum())
        fp = int(((ysol == 0) & (sol_pred == 1)).sum())
        fn = int(((ysol == 1) & (sol_pred == 0)).sum())
        sp_s = tp / max(tp + fp, 1)
        sr_s = tp / max(tp + fn, 1)
        sf1_s = 2 * sp_s * sr_s / max(sp_s + sr_s, 1e-8)
        print(f"\nOOF SOLAR (n={len(ysol)}, pos={int(ysol.sum())}): P={sp_s:.3f} R={sr_s:.3f} F1={sf1_s:.3f}")

    print("\n=== SITE-GROUPED 4-FOLD MATERIAL CV ===")
    m_folds = assign_material_site_folds(ds, n_folds=4)
    has_m = (m_folds >= 0) & (ds["y_m"] >= 0)
    m_oof_l = np.zeros((n, len(ROOF_MATERIALS)), dtype=np.float32)
    m_oof_t = np.ones(n, dtype=np.float32)
    m_eval = np.zeros(n, dtype=bool)
    for fi in range(4):
        va_idx = np.nonzero(has_m & (m_folds == fi))[0]
        tr_idx = np.nonzero(has_m & (m_folds != fi))[0]
        if len(va_idx) == 0 or len(tr_idx) == 0:
            continue
        model, _, ml_v, _, _, mt, _ = run_split_train(ds, tr_idx, va_idx, args, dev, seed=args.seed + 10 + fi)
        if not args.tta:
            vx_l, vf_l = [], []
            for idx in va_idx:
                x, f = encode_crop(ds["crops"][idx], ds["masks"][idx], ds["feats"][idx])
                vx_l.append(x.astype(np.float16))
                vf_l.append(f)
            _, ml_v, _ = infer_logits(model, torch.from_numpy(np.stack(vx_l)), torch.from_numpy(np.stack(vf_l)), dev, tta=False)
        m_oof_l[va_idx] = ml_v
        m_oof_t[va_idx] = mt
        m_eval[va_idx] = True
    if m_eval.any():
        ym = ds["y_m"][m_eval]
        mp_oof = torch.softmax(torch.from_numpy(m_oof_l[m_eval] / m_oof_t[m_eval, None]), dim=-1).numpy()
        mp_pred = mp_oof.argmax(1)
        m_acc = float((ym == mp_pred).mean())
        m_gmaj = float((ym == Counter(ym.tolist()).most_common(1)[0][0]).mean())
        m_smaj = per_site_majority_acc(ym, ds["sids"][m_eval])
        m_cm, m_mf1 = class_metrics(ym, mp_pred, ROOF_MATERIALS)
        m_ece = expected_calibration_error(mp_oof, ym)
        print(f"OOF MATERIAL (n={len(ym)}): acc={m_acc:.4f} vs global_maj={m_gmaj:.4f} vs site_maj={m_smaj:.4f} mf1={m_mf1:.4f} ECE={m_ece:.4f}")
        for k, (p, r, f1, sup) in m_cm.items():
            print(f"  {k:12s} n={sup:5d} P={p:.3f} R={r:.3f} F1={f1:.3f}")
        print_conf_curve("material OOF", mp_oof, ym)
        assert m_acc > m_gmaj, f"OOF material acc {m_acc:.4f} <= global majority {m_gmaj:.4f}"

    assert acc > gmaj, f"OOF shape acc {acc:.4f} <= global majority {gmaj:.4f}"
    assert acc > smaj, f"OOF shape acc {acc:.4f} <= site majority {smaj:.4f}"
    assert cm["pyramidal"][1] > 0.0, "pyramidal recall collapsed to 0"


def eval_checkpoint(ds, ckpt_path, dev, tta=False):
    p = Path(ckpt_path)
    if not p.is_file():
        raise SystemExit(f"checkpoint not found: {p}")
    model, ckpt = load_compact(str(p), dev)
    st_t = max(float(ckpt.get("shape_temp", 1.0)), 1e-3)
    mt_t = max(float(ckpt.get("mat_temp", 1.0)), 1e-3)
    sol_t = max(float(ckpt.get("solar_temp", 1.0)), 1e-3)
    xs, fs = [], []
    for i in range(len(ds["sids"])):
        x, f = encode_crop(ds["crops"][i], ds["masks"][i], ds["feats"][i])
        xs.append(x.astype(np.float16))
        fs.append(f)
    sl, ml, soll = infer_logits(model, torch.from_numpy(np.stack(xs)), torch.from_numpy(np.stack(fs)), dev, tta=tta)
    sm = ds["y_s"] >= 0
    if sm.any():
        sp = torch.softmax(torch.from_numpy(sl[sm]) / st_t, dim=-1).numpy()
        yt = ds["y_s"][sm]
        yp = sp.argmax(1)
        acc = float((yt == yp).mean())
        smaj = per_site_majority_acc(yt, ds["sids"][sm])
        print(f"CKPT SHAPE ({'TTA' if tta else '1x'}, n={len(yt)}): acc={acc:.4f} vs site_maj={smaj:.4f} ECE={expected_calibration_error(sp, yt):.4f}")
        print_conf_curve("ckpt shape all", sp, yt)
        am = sm & ds["auth_s"]
        if am.any():
            sp_a = torch.softmax(torch.from_numpy(sl[am]) / st_t, dim=-1).numpy()
            yt_a = ds["y_s"][am]
            print_conf_curve("ckpt shape auth", sp_a, yt_a)
    mm = ds["y_m"] >= 0
    if mm.any():
        mp = torch.softmax(torch.from_numpy(ml[mm]) / mt_t, dim=-1).numpy()
        ym = ds["y_m"][mm]
        m_acc = float((ym == mp.argmax(1)).mean())
        m_smaj = per_site_majority_acc(ym, ds["sids"][mm])
        print(f"CKPT MATERIAL ({'TTA' if tta else '1x'}, n={len(ym)}): acc={m_acc:.4f} vs site_maj={m_smaj:.4f} ECE={expected_calibration_error(mp, ym):.4f}")
        print_conf_curve("ckpt material", mp, ym)
    solm = ds["y_sol"] >= 0
    if solm.any():
        ysol = ds["y_sol"][solm]
        solp = 1.0 / (1.0 + np.exp(-soll[solm] / sol_t))
        print(f"CKPT SOLAR (n={len(ysol)}, pos={int(ysol.sum())}):")
        for th in (0.75, 0.80, 0.85, 0.90, 0.95):
            pred = solp >= th
            tp = int(((ysol == 1) & pred).sum())
            fp = int(((ysol == 0) & pred).sum())
            print(f"  sol >= {th:.2f}: pred={int(pred.sum()):3d} tp={tp} fp={fp} prec={tp / max(tp + fp, 1):.4f}")


def check_checkpoint(ckpt_path, dev):
    p = Path(ckpt_path)
    if not p.is_file():
        return
    sz = p.stat().st_size
    assert sz <= 4_194_304, f"Checkpoint exceeds 4 MiB cap: {sz} bytes"
    model, ckpt = load_compact(str(p), dev)
    print(
        f"\ncheckpoint {p}: {sz} bytes, backbone={ckpt.get('backbone')}, "
        f"shape_temp={ckpt.get('shape_temp')}, mat_temp={ckpt.get('mat_temp')}, solar_temp={ckpt.get('solar_temp')}"
    )
    del model


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", default=DEFAULT_DATA)
    ap.add_argument("--pool", default=DEFAULT_POOL)
    ap.add_argument("--cache", default=None)
    ap.add_argument("--ckpt", default="assets/models/roof_net.pt")
    ap.add_argument("--backbone", default=BACKBONE_NAME)
    ap.add_argument("--epochs", type=int, default=26)
    ap.add_argument("--batch", type=int, default=64)
    ap.add_argument("--lr", type=float, default=3e-4)
    ap.add_argument("--wd", type=float, default=5e-2)
    ap.add_argument("--seed", type=int, default=42)
    ap.add_argument("--tta", action="store_true", default=False)
    ap.add_argument("--ckpt-only", action="store_true", default=False)
    args = ap.parse_args()

    if not args.data:
        raise SystemExit("pass --data or set MAPMAKER_ROOF_DATA")
    dev = "cuda" if torch.cuda.is_available() else "cpu"
    cache_path = args.cache or str(Path(args.data) / "cache_roof_v7.npz")
    ds = load_dataset(args.data, pool_path=args.pool, cache_path=cache_path)
    hold_ids = load_hold_ids()
    for sid in set(ds["sids"].tolist()):
        assert sid not in hold_ids, f"FORBIDDEN HOLDOUT SITE: {sid}"
    print(f"CV dataset: {len(ds['sids'])} samples across {len(set(ds['sids'].tolist()))} sites")
    if args.ckpt_only:
        eval_checkpoint(ds, args.ckpt, dev, tta=args.tta)
    else:
        run_cv(ds, args, dev)
        check_checkpoint(args.ckpt, dev)


if __name__ == "__main__":
    main()
