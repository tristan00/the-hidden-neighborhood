"""Scores on held-out sites, each reported on its own (composite scores were banned, 12-07):
per class pixel IoU / precision / recall, per class objects matched one-to-one at an IoU threshold,
marks within a tolerance, and for lot partitions panoptic quality, boundary F1 and inside IoU."""
import numpy as np
from scipy import ndimage


def popcount(a):
    a = a.astype(np.uint64)
    n = np.zeros(a.shape, np.uint8)
    while a.any():
        n += (a & np.uint64(1)).astype(np.uint8)
        a = a >> np.uint64(1)
    return n


class Counts:
    """additive counts, so scores can be summed over sites before dividing"""

    def __init__(self):
        self.c = {}

    def add(self, key, **kv):
        d = self.c.setdefault(key, {})
        for k, v in kv.items():
            d[k] = d.get(k, 0) + int(v)

    def ratio(self, key, num, den):
        d = self.c.get(key, {})
        return d.get(num, 0) / d[den] if d.get(den) else None


def objects(mask, truth, iou):
    """one-to-one matches of connected components at IoU >= iou: (matched, found, true)"""
    a, na = ndimage.label(mask)
    b, nb = ndimage.label(truth)
    if na == 0 or nb == 0:
        return 0, na, nb
    both = (a > 0) & (b > 0)
    pairs, inter = np.unique(np.stack([a[both], b[both]]), axis=1, return_counts=True)
    sa = np.bincount(a.ravel(), minlength=na + 1)
    sb = np.bincount(b.ravel(), minlength=nb + 1)
    cand = sorted(((i / (sa[p] + sb[q] - i), p, q) for (p, q), i in zip(pairs.T, inter)), reverse=True)
    used_a, used_b, m = set(), set(), 0
    for v, p, q in cand:
        if v < iou:
            break
        if p not in used_a and q not in used_b:
            used_a.add(p)
            used_b.add(q)
            m += 1
    return m, na, nb


def classes(counts, pred, allowed, names, match_iou):
    """pred: class index per pixel; allowed: label bitmask (pixels with exactly one bit are scored)"""
    one = popcount(allowed) == 1
    for i, n in enumerate(names):
        bit = np.uint32(1 << i)
        t = one & ((allowed & bit) != 0)
        p = one & (pred == i)
        counts.add(n, tp=(t & p).sum(), fp=(p & ~t).sum(), fn=(t & ~p).sum())
        m, nf, nt = objects(p, t, match_iou)
        counts.add(n, obj_match=m, obj_found=nf, obj_true=nt)


def marks(counts, prob, target, known, names, thr, tol):
    st = ndimage.generate_binary_structure(2, 1)
    for k, n in enumerate(names):
        kn = known[k] > 0
        p = (prob[k] >= thr) & kn
        t = (target[k] > 0) & kn
        near_t = ndimage.binary_dilation(t, st, iterations=tol) if tol else t
        near_p = ndimage.binary_dilation(p, st, iterations=tol) if tol else p
        counts.add("mark:" + n, p_ok=(p & near_t).sum(), p_all=p.sum(), t_ok=(t & near_p).sum(), t_all=t.sum())


def boundary(ids):
    e = np.zeros(ids.shape, bool)
    d = ids[1:, :] != ids[:-1, :]
    e[1:, :] |= d
    e[:-1, :] |= d
    d = ids[:, 1:] != ids[:, :-1]
    e[:, 1:] |= d
    e[:, :-1] |= d
    return e


def partition(counts, found, lot, void, tol, match_iou, key="lots"):
    ok = void == 0
    f = np.where(ok, found, 0)
    t = np.where(ok, lot, 0)
    m, nf, nt = objects_ids(f, t, match_iou)
    # IoU sums kept in thousandths so counts stay integers
    counts.add(key, pq_match=m, pq_found=nf, pq_true=nt, pq_iou=round(1000 * pq_iou_sum(f, t, match_iou)))
    eb, tb = boundary(f) & ok, boundary(t) & ok
    st = ndimage.generate_binary_structure(2, 1)
    counts.add(key, b_p_ok=(eb & ndimage.binary_dilation(tb, st, iterations=tol)).sum(), b_p_all=eb.sum(),
               b_t_ok=(tb & ndimage.binary_dilation(eb, st, iterations=tol)).sum(), b_t_all=tb.sum())
    counts.add(key, in_i=((f > 0) & (t > 0)).sum(), in_u=((f > 0) | (t > 0)).sum())


def _pairs(f, t):
    both = (f > 0) & (t > 0)
    if not both.any():
        return []
    pairs, inter = np.unique(np.stack([f[both], t[both]]), axis=1, return_counts=True)
    sa = np.bincount(f.ravel())
    sb = np.bincount(t.ravel())
    return sorted(((i / (sa[p] + sb[q] - i), p, q) for (p, q), i in zip(pairs.T, inter)), reverse=True)


def objects_ids(f, t, iou):
    """matches between two labelled id rasters at IoU > iou (unique by construction above 0.5)"""
    m = sum(1 for v, _, _ in _pairs(f, t) if v > iou)
    return m, len(np.unique(f[f > 0])), len(np.unique(t[t > 0]))


def pq_iou_sum(f, t, iou):
    return sum(v for v, _, _ in _pairs(f, t) if v > iou)


def report(counts):
    """the scores, by class: each a plain ratio or None where nothing was there to score"""
    out = {}
    for k, d in counts.c.items():
        r = {}
        if "tp" in d:
            tp, fp, fn = d["tp"], d["fp"], d["fn"]
            r.update(iou=tp / (tp + fp + fn) if tp + fp + fn else None, precision=tp / (tp + fp) if tp + fp else None,
                     recall=tp / (tp + fn) if tp + fn else None, pixels_true=tp + fn)
            r.update(obj_precision=d["obj_match"] / d["obj_found"] if d["obj_found"] else None,
                     obj_recall=d["obj_match"] / d["obj_true"] if d["obj_true"] else None, objects_true=d["obj_true"])
        if "p_all" in d:
            r.update(precision=d["p_ok"] / d["p_all"] if d["p_all"] else None, recall=d["t_ok"] / d["t_all"] if d["t_all"] else None, pixels_true=d["t_all"])
        if "pq_match" in d:
            m, nf, nt = d["pq_match"], d["pq_found"], d["pq_true"]
            sq = d["pq_iou"] / 1000 / m if m else None
            rq = m / (0.5 * nf + 0.5 * nt) if nf + nt else None
            r.update(lots_true=nt, lots_found=nf, matched=m, segmentation_quality=sq, recognition_quality=rq,
                     boundary_precision=d["b_p_ok"] / d["b_p_all"] if d["b_p_all"] else None,
                     boundary_recall=d["b_t_ok"] / d["b_t_all"] if d["b_t_all"] else None,
                     inside_iou=d["in_i"] / d["in_u"] if d["in_u"] else None)
            # panoptic quality is by definition SQ x RQ (Kirillov et al. 2019): a standard metric
            r["panoptic_quality"] = sq * rq if sq is not None and rq is not None else None
        out[k] = r
    return out
