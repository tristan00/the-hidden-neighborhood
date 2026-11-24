"""From class probabilities to lot instances, and the scores of a predicted area against its parcel labels.

Instances: pixels that are lot (P(not a lot) < 0.5) and not boundary (P(boundary) < t) are cores; each 4-connected
core is a lot, and the lot and boundary pixels around it go to the nearest core.

Scores (all on the whole area, ignore pixels and a 10 m border left out):
  pixel     lot_iou (lot vs not), boundary_iou, miou (3 classes, argmax)
  boundary  bf1_1m / bf1_2m: F1 of lot-line pixels within 1 m / 2 m of a true one (both directions)
  task      shared_f1_1m: the same for lines between two lots only (where back and side fences stand)
            area_err: median |predicted - true| / true lot area over matched lots
            merged / split: share of true lots fused with a neighbour / cut in pieces
  instance  pq, sq, rq (panoptic quality: matched at IoU > 0.5), recall_75 (true lots found at IoU > 0.75)
  blend     lot_score = mean(pq, bf1_1m, shared_f1_1m)
"""

import cv2
import numpy as np
from scipy.ndimage import distance_transform_edt

from common import RES

BORDER = int(10 / RES)


def instances(prob, t_boundary=0.5, min_px=int(20 / RES / RES)):
    """prob: (3, H, W) float32 (not lot, lot, boundary), or (4, H, W) with a predicted distance to the nearest lot line
    in metres as the 4th channel. Without it, cores are lot pixels with boundary probability under `t_boundary`. Returns int32 instance ids (0 = no lot)."""
    lot = prob[0] < 0.5
    if prob.shape[0] == 4:
        # Watershed on the predicted distance, from its peaks at least `t_boundary` metres high: a lot's own width
        # decides where it splits, so 5 m row-house lots and 30 m suburban lots both come apart.
        from scipy.ndimage import gaussian_filter, label as nd_label
        from skimage.morphology import h_maxima
        from skimage.segmentation import watershed

        d = gaussian_filter(prob[3].astype(np.float32), 1.0)
        mk, _ = nd_label(h_maxima(d, t_boundary) & lot)
        return watershed(-d, mk, mask=lot).astype(np.int32)
    else:
        core = (lot & (prob[2] < t_boundary) & (prob[1] >= prob[2])).astype(np.uint8)
    n, lab, stats, _ = cv2.connectedComponentsWithStats(core, connectivity=4)
    small = stats[:, cv2.CC_STAT_AREA] < min_px
    small[0] = False
    lab[small[lab]] = 0
    if lab.max() == 0:
        return np.zeros_like(lab, np.int32)
    idx = distance_transform_edt(lab == 0, return_distances=False, return_indices=True)
    full = lab[tuple(idx)]
    full[~lot] = 0
    return full.astype(np.int32)


def _edges(lab, between_only=False):
    e = np.zeros(lab.shape, bool)
    for ax in (0, 1):
        a = lab[:-1] if ax == 0 else lab[:, :-1]
        b = lab[1:] if ax == 0 else lab[:, 1:]
        d = a != b
        if between_only:
            d &= (a > 0) & (b > 0)
        if ax == 0:
            e[:-1] |= d
            e[1:] |= d
        else:
            e[:, :-1] |= d
            e[:, 1:] |= d
    return e


def _bf1(pred_e, gt_e, valid, tols):
    pe, ge = pred_e & valid, gt_e & valid
    if not pe.any() or not ge.any():
        return {t: 0.0 for t in tols}
    dg = distance_transform_edt(~gt_e)
    dp = distance_transform_edt(~pred_e)
    out = {}
    for t in tols:
        tp = t / RES
        p = float(np.mean(dg[pe] <= tp))
        r = float(np.mean(dp[ge] <= tp))
        out[t] = 2 * p * r / (p + r) if p + r else 0.0
    return out


def score(prob, cls, gt_lot, t_boundary=0.5):
    H, W = cls.shape
    valid = cls != 255
    valid[:BORDER] = valid[-BORDER:] = False
    valid[:, :BORDER] = valid[:, -BORDER:] = False
    pred = instances(prob, t_boundary)
    am = prob[:3].argmax(0)
    s = {}
    gl = (cls == 1) | (cls == 2)
    pl = prob[0] < 0.5
    v = valid
    s["lot_iou"] = float((gl & pl & v).sum() / max(1, ((gl | pl) & v).sum()))
    ious = []
    for k in range(3):
        g, p = (cls == k) & v, (am == k) & v
        ious.append((g & p).sum() / max(1, (g | p).sum()))
    s["boundary_iou"] = float(ious[2])
    s["miou"] = float(np.mean(ious))
    b = _bf1(_edges(pred), _edges(gt_lot), valid, (1.0, 2.0))
    s["bf1_1m"], s["bf1_2m"] = b[1.0], b[2.0]
    s["shared_f1_1m"] = _bf1(_edges(pred, True), _edges(gt_lot, True), valid, (1.0,))[1.0]

    # Instance matching on the contingency table of (true lot, predicted lot) pixel counts.
    vm = valid
    g, p = gt_lot[vm].astype(np.int64), pred[vm].astype(np.int64)
    ga = np.bincount(g)
    pa = np.bincount(p)
    key = g * (int(p.max()) + 1) + p
    uk, cnt = np.unique(key, return_counts=True)
    gi, pi = uk // (int(p.max()) + 1), uk % (int(p.max()) + 1)
    both = (gi > 0) & (pi > 0)
    gi, pi, cnt = gi[both], pi[both], cnt[both]
    iou = cnt / (ga[gi] + pa[pi] - cnt)
    m = iou > 0.5
    tp = int(m.sum())
    # True lots: those with most of their pixels in the valid area. Predicted lots: those not mostly on ignore.
    full_g = np.bincount(gt_lot.ravel().astype(np.int64), minlength=len(ga))
    g_ids = np.nonzero((ga[: len(full_g)] > 0) & (ga >= 0.5 * full_g[: len(ga)]))[0]
    g_ids = g_ids[g_ids > 0]
    full_p = np.bincount(pred.ravel().astype(np.int64), minlength=len(pa))
    p_ids = np.nonzero((pa > 0) & (pa >= 0.5 * full_p[: len(pa)]))[0]
    p_ids = p_ids[p_ids > 0]
    n_g, n_p = len(g_ids), len(p_ids)
    fn, fp = max(0, n_g - tp), max(0, n_p - tp)
    s["sq"] = float(iou[m].mean()) if tp else 0.0
    s["rq"] = tp / max(1e-9, tp + 0.5 * fp + 0.5 * fn)
    s["pq"] = s["sq"] * s["rq"]
    s["recall_75"] = float(np.isin(gi[iou > 0.75], g_ids).sum() / max(1, n_g))
    s["area_err"] = float(np.median(np.abs(pa[pi[m]] - ga[gi[m]]) / ga[gi[m]])) if tp else 1.0
    # Merged: a true lot whose best predicted lot also holds most of another true lot. Split: a true lot whose best
    # predicted lot covers under half of it while two or more cover a quarter each.
    share_g = cnt / ga[gi]
    order = np.lexsort((-share_g, gi))
    gi_s, pi_s, sh_s = gi[order], pi[order], share_g[order]
    first = np.r_[True, gi_s[1:] != gi_s[:-1]][: len(gi_s)]
    best_p = dict(zip(gi_s[first], pi_s[first]))
    holds = np.bincount(pi[share_g > 0.5], minlength=len(pa))
    merged = sum(1 for gk in g_ids if gk in best_p and holds[best_p[gk]] >= 2)
    quarter = np.bincount(gi[share_g >= 0.25], minlength=len(ga))
    best_share = dict(zip(gi_s[first], sh_s[first]))
    split = sum(1 for gk in g_ids if best_share.get(gk, 0) < 0.5 and quarter[gk] >= 2)
    s["merged"] = merged / max(1, n_g)
    s["split"] = split / max(1, n_g)
    s["true_lots"], s["pred_lots"] = n_g, n_p
    s["lot_score"] = float(np.mean([s["pq"], s["bf1_1m"], s["shared_f1_1m"]]))
    return s, pred
