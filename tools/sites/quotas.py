"""Defs checks and the unit x type quota table (largest remainder, rounded jointly by a min-cost flow)."""
import math

from .common import D, TYPES, MACROS, UNITS


def check_defs():
    tot = sum(u["count"] for u in UNITS)
    if tot != D["run"]["total_sites"]:
        raise SystemExit(f"unit counts sum to {tot}, not {D['run']['total_sites']}")
    for m in MACROS:
        mu = [u for u in UNITS if u["macro"] == m]
        ms = sum(u["count"] for u in mu)
        ts = sum(D["macro"][m]["types"][t] for t in TYPES)
        if ms != ts:
            raise SystemExit(f"macro {m}: units sum to {ms}, types to {ts}")
        if set(D["macro"][m]["types"]) != set(TYPES):
            raise SystemExit(f"macro {m}: type list differs from [types]")


def min_cost_flow(n, edges, s, t, need):
    """Successive shortest paths (Bellman-Ford); edges: list of [u, v, cap, cost]. Deterministic."""
    g = [[] for _ in range(n)]
    E = []
    for u, v, cap, cost in edges:
        g[u].append(len(E)); E.append([u, v, cap, cost])
        g[v].append(len(E)); E.append([v, u, 0, -cost])
    flow = 0
    while flow < need:
        dist = [math.inf] * n
        prev = [-1] * n
        dist[s] = 0
        for _ in range(n):
            changed = False
            for i, (u, v, cap, cost) in enumerate(E):
                if cap > 0 and dist[u] + cost < dist[v] - 1e-12:
                    dist[v] = dist[u] + cost
                    prev[v] = i
                    changed = True
            if not changed:
                break
        if dist[t] == math.inf:
            raise SystemExit("quota rounding: no feasible assignment")
        v = t
        while v != s:
            i = prev[v]
            E[i][2] -= 1
            E[i ^ 1][2] += 1
            v = E[i][0]
        flow += 1
    return E


def quotas():
    """Each macro region's type counts spread over its units in proportion to unit counts. The floors are kept;
    the leftover units of each row and column go to the cells with the largest fractional remainders, chosen
    jointly (a min-cost flow) so both every unit's total and every type's total are met exactly."""
    q = {}
    for m in MACROS:
        mu = [u for u in UNITS if u["macro"] == m]
        M = sum(u["count"] for u in mu)
        T = D["macro"][m]["types"]
        exact = {(u["id"], t): u["count"] * T[t] / M for u in mu for t in TYPES}
        base = {k: math.floor(v + 1e-9) for k, v in exact.items()}
        frac = {k: exact[k] - base[k] for k in exact}
        rdef = {u["id"]: u["count"] - sum(base[(u["id"], t)] for t in TYPES) for u in mu}
        cdef = {t: T[t] - sum(base[(u["id"], t)] for u in mu) for t in TYPES}
        need = sum(rdef.values())
        nu, nt = len(mu), len(TYPES)
        S, K = 0, 1 + nu + nt
        edges = []
        for i, u in enumerate(mu):
            if rdef[u["id"]]:
                edges.append([S, 1 + i, rdef[u["id"]], 0.0])
        cell_edge = {}
        for i, u in enumerate(mu):
            for j, t in enumerate(TYPES):
                if frac[(u["id"], t)] > 1e-9:
                    cell_edge[(u["id"], t)] = len(edges)
                    edges.append([1 + i, 1 + nu + j, 1, -frac[(u["id"], t)]])
        for j, t in enumerate(TYPES):
            if cdef[t]:
                edges.append([1 + nu + j, K, cdef[t], 0.0])
        E = min_cost_flow(K + 1, edges, S, K, need) if need else []
        for k in base:
            add = 0
            if k in cell_edge:
                add = 1 - E[2 * cell_edge[k]][2]
            q[k] = base[k] + add
        for u in mu:
            assert sum(q[(u["id"], t)] for t in TYPES) == u["count"]
        for t in TYPES:
            assert sum(q[(u["id"], t)] for u in mu) == T[t]
    return q


def print_table(counts, title, ref=None):
    short = [D["types"][t]["short"] for t in TYPES]
    print(f"\n{title}")
    hdr = f"{'unit':<8}" + "".join(f"{s:>7}" for s in short) + f"{'total':>7}"
    print(hdr)
    for m in MACROS:
        tot_t = {t: 0 for t in TYPES}
        for u in [u for u in UNITS if u["macro"] == m]:
            row = [counts.get((u["id"], t), 0) for t in TYPES]
            for t, c in zip(TYPES, row):
                tot_t[t] += c
            mark = ""
            if ref is not None:
                bad = [t for t in TYPES if counts.get((u["id"], t), 0) != ref.get((u["id"], t), 0)]
                mark = "  <- differs: " + ",".join(D["types"][t]["short"] for t in bad) if bad else ""
            print(f"{u['id']:<8}" + "".join(f"{c:>7}" for c in row) + f"{sum(row):>7}{mark}")
        print(f"{'=' + m[:7]:<8}" + "".join(f"{tot_t[t]:>7}" for t in TYPES) + f"{sum(tot_t.values()):>7}")


def step_quotas(args):
    check_defs()
    q = quotas()
    print_table(q, "quotas (unit x type)")
