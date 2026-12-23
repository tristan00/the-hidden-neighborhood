import argparse
import datetime
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUT = ROOT / "out" / "wave4_coverage.json"
TOP_UNCOVERED = 30
DEFAULT_VERIFY_PACKAGES = [
    "map",
    "sources_core",
    "sources_raster",
    "sources_points",
    "sources",
    "observe",
    "observe_buildings",
    "observe_streets",
    "observe_lots",
    "observe_land",
    "concepts",
    "fill",
    "game",
    "sim",
    "verify",
    "cli",
]


def run(cmd):
    proc = subprocess.run(cmd, cwd=ROOT, text=True, capture_output=True, encoding="utf-8", errors="replace")
    if proc.returncode != 0:
        sys.stderr.write(proc.stdout)
        sys.stderr.write(proc.stderr)
        raise SystemExit(proc.returncode)
    return proc


def rel_path(raw_path):
    p = Path(raw_path)
    try:
        return p.resolve().relative_to(ROOT.resolve()).as_posix()
    except Exception:
        return p.as_posix()


def crate_of(rel):
    parts = rel.split("/")
    if len(parts) >= 2 and parts[0] == "crates":
        return parts[1]
    return "other"


def pct(covered, count):
    if count <= 0:
        return 100.0
    return round(100.0 * covered / count, 2)


def metric_dict(summary, key):
    m = summary.get(key, {})
    count = int(m.get("count", 0))
    covered = int(m.get("covered", 0))
    return {
        "count": count,
        "covered": covered,
        "uncovered": max(0, count - covered),
        "percent": round(float(m.get("percent", 0.0)), 2),
    }


def uncovered_functions(data, limit):
    out = []
    for fn in data.get("functions", []):
        name = fn.get("name", "")
        filenames = fn.get("filenames", [])
        regions = [r for r in fn.get("regions", []) if r[5] == 0]
        if fn.get("count", 0) != 0 or not filenames or not regions:
            continue
        rel = rel_path(filenames[0])
        if "::tests::" in name or "/tests/" in rel or rel.startswith("tests/"):
            continue
        start = min(r[0] for r in regions)
        end = max(r[2] for r in regions)
        out.append({"function": name, "file": rel, "line": start, "lines": end - start + 1})
    out.sort(key=lambda x: (-x["lines"], x["file"], x["line"]))
    return out[:limit]


def summarize_llvm_cov(raw, scope):
    data = raw.get("data", [{}])[0]
    raw_totals = data.get("totals", {})
    totals = {k: metric_dict(raw_totals, k) for k in ("regions", "lines", "functions", "branches")}

    by_crate_acc = {}
    files = []
    zero_coverage_files = []

    for f in data.get("files", []):
        rel = rel_path(f.get("filename", ""))
        summary = f.get("summary", {})
        regions = metric_dict(summary, "regions")
        lines = metric_dict(summary, "lines")
        functions = metric_dict(summary, "functions")
        branches = metric_dict(summary, "branches")
        crate = crate_of(rel)

        acc = by_crate_acc.setdefault(
            crate,
            {
                "files": 0,
                "zero_coverage_files": 0,
                "regions_count": 0,
                "regions_covered": 0,
                "lines_count": 0,
                "lines_covered": 0,
                "functions_count": 0,
                "functions_covered": 0,
                "branches_count": 0,
                "branches_covered": 0,
            },
        )
        acc["files"] += 1
        acc["regions_count"] += regions["count"]
        acc["regions_covered"] += regions["covered"]
        acc["lines_count"] += lines["count"]
        acc["lines_covered"] += lines["covered"]
        acc["functions_count"] += functions["count"]
        acc["functions_covered"] += functions["covered"]
        acc["branches_count"] += branches["count"]
        acc["branches_covered"] += branches["covered"]
        if regions["count"] > 0 and regions["covered"] == 0:
            acc["zero_coverage_files"] += 1
            zero_coverage_files.append(rel)

        files.append(
            {
                "file": rel,
                "crate": crate,
                "regions": regions,
                "lines": lines,
                "functions": functions,
                "branches": branches,
            }
        )

    by_crate = {}
    for crate, acc in sorted(by_crate_acc.items()):
        by_crate[crate] = {
            "files": acc["files"],
            "zero_coverage_files": acc["zero_coverage_files"],
            "regions": {
                "count": acc["regions_count"],
                "covered": acc["regions_covered"],
                "uncovered": max(0, acc["regions_count"] - acc["regions_covered"]),
                "percent": pct(acc["regions_covered"], acc["regions_count"]),
            },
            "lines": {
                "count": acc["lines_count"],
                "covered": acc["lines_covered"],
                "uncovered": max(0, acc["lines_count"] - acc["lines_covered"]),
                "percent": pct(acc["lines_covered"], acc["lines_count"]),
            },
            "functions": {
                "count": acc["functions_count"],
                "covered": acc["functions_covered"],
                "uncovered": max(0, acc["functions_count"] - acc["functions_covered"]),
                "percent": pct(acc["functions_covered"], acc["functions_count"]),
            },
            "branches": {
                "count": acc["branches_count"],
                "covered": acc["branches_covered"],
                "uncovered": max(0, acc["branches_count"] - acc["branches_covered"]),
                "percent": pct(acc["branches_covered"], acc["branches_count"]),
            },
        }

    files.sort(key=lambda item: item["file"])
    zero_coverage_files.sort()
    lowest = sorted(
        [x for x in files if x["regions"]["count"] > 0],
        key=lambda item: (item["regions"]["percent"], -item["regions"]["uncovered"], item["file"]),
    )[:15]

    return {
        "generated_at_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "scope": scope,
        "totals": totals,
        "by_crate": by_crate,
        "zero_coverage_files": zero_coverage_files,
        "uncovered_functions": uncovered_functions(data, TOP_UNCOVERED),
        "lowest_coverage_files": [
            {
                "file": x["file"],
                "regions_percent": x["regions"]["percent"],
                "regions_uncovered": x["regions"]["uncovered"],
                "lines_percent": x["lines"]["percent"],
            }
            for x in lowest
        ],
        "files": files,
    }


def main():
    parser = argparse.ArgumentParser(prog="coverage.py")
    parser.add_argument("-p", "--package", action="append", dest="packages", default=[])
    parser.add_argument("--workspace", action="store_true")
    parser.add_argument("--verify-suites", action="store_true")
    parser.add_argument("--site", action="append", dest="sites", default=[])
    parser.add_argument("--regime", default=None)
    parser.add_argument("--out", default=str(DEFAULT_OUT))
    parser.add_argument("--raw-json", default=None)
    parser.add_argument("--no-clean", action="store_true")
    args = parser.parse_args()

    out_path = Path(args.out)
    if not out_path.is_absolute():
        out_path = ROOT / out_path
    out_path.parent.mkdir(parents=True, exist_ok=True)

    raw_path = Path(args.raw_json) if args.raw_json else out_path.with_suffix(".raw.json")
    if not raw_path.is_absolute():
        raw_path = ROOT / raw_path
    raw_path.parent.mkdir(parents=True, exist_ok=True)

    if not args.no_clean:
        run(["cargo", "llvm-cov", "clean", "--workspace"])

    packages = list(args.packages)
    if not args.workspace and not packages:
        packages = list(DEFAULT_VERIFY_PACKAGES) if args.verify_suites else ["map"]

    test_cmd = ["cargo", "llvm-cov", "--no-report"]
    if args.workspace:
        test_cmd.append("--workspace")
    else:
        for pkg in packages:
            test_cmd.extend(["-p", pkg])
    run(test_cmd)

    verify_runs = []
    if args.verify_suites:
        for site_id in args.sites:
            for sub in ("stage1", "verify"):
                cmd = ["cargo", "llvm-cov", "--no-report", "run", "-p", "cli", "--bin", "mapmaker", "--", sub, "--site", site_id]
                if args.regime:
                    cmd.extend(["--regime", args.regime])
                run(cmd)
                verify_runs.append(f"{sub}:{site_id}")

    run(["cargo", "llvm-cov", "report", "--json", "--output-path", str(raw_path)])
    raw_cov = json.loads(raw_path.read_text(encoding="utf-8"))
    scope = {
        "workspace": bool(args.workspace),
        "packages": packages,
        "verify_runs": verify_runs,
    }
    report = summarize_llvm_cov(raw_cov, scope)
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    if not args.raw_json and raw_path.exists():
        raw_path.unlink()

    t = report["totals"]
    print(
        f"coverage -> {out_path} | regions {t['regions']['covered']}/{t['regions']['count']} ({t['regions']['percent']}%) | lines {t['lines']['covered']}/{t['lines']['count']} ({t['lines']['percent']}%) | functions {t['functions']['covered']}/{t['functions']['count']} ({t['functions']['percent']}%)"
    )
    print(f"top {len(report['uncovered_functions'])} largest 0%-hit non-test functions:")
    for x in report["uncovered_functions"]:
        print(f"  {x['lines']:>4} lines  {x['file']}:{x['line']}  {x['function']}")


if __name__ == "__main__":
    main()
