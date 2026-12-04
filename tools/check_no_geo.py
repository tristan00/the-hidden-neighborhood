import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
CRATES = ["mapgen", "sim", "client"]

ALLOW_FILES = {
    "crates/mapgen/src/interior_model.rs",
    "crates/client/src/menu/mod.rs",
    "crates/client/src/menu/state.rs",
    "crates/client/src/sandbox/hud.rs",
}

PATTERNS: list[tuple[str, re.Pattern[str]]] = [
    ("geo_fn", re.compile(r"\b(country_at|region_code|sim::map::country|sim::map::land|america\(|streets::wide\(|fn\s+wide\()\b")),
    ("land_enum", re.compile(r"\b(enum\s+Land|Land::(Us|Gb|Nl|De|Fr))\b")),
    ("map_geo_field", re.compile(r"\b(m|map|self\.m|self\.map)\.(country|region)\b")),
    ("country_match", re.compile(r'"(US|CA|GB|IE|NL|BE|DE|AT|CH|FR|AU|NZ|ES|IT|PT|PL|CZ)"\s*\|\s*"(US|CA|GB|IE|NL|BE|DE|AT|CH|FR|AU|NZ|ES|IT|PT|PL|CZ)"')),
    ("region_lit", re.compile(r'"(na_east|na_west|uk_ireland|europe_central|au_east|au_south)"')),
    ("regional_priors", re.compile(r"regional_priors\.json|households\.ron|vernacular\.json")),
]


def scan() -> list[tuple[str, int, str, str]]:
    hits: list[tuple[str, int, str, str]] = []
    for crate in CRATES:
        src = ROOT / "crates" / crate / "src"
        for f in sorted(src.rglob("*.rs")):
            rel = f.relative_to(ROOT).as_posix()
            if rel in ALLOW_FILES or f.name == "tests.rs":
                continue
            lines = f.read_text(encoding="utf-8", errors="ignore").splitlines()
            for idx, line in enumerate(lines, 1):
                if "#[cfg(test)]" in line:
                    break
                for name, pat in PATTERNS:
                    if pat.search(line):
                        hits.append((rel, idx, name, line.strip()))
                        break
    return hits


if __name__ == "__main__":
    hits = scan()
    by_file: dict[str, int] = {}
    for rel, _, _, _ in hits:
        by_file[rel] = by_file.get(rel, 0) + 1
    print(f"geography-boundary violations: {len(hits)} lines across {len(by_file)} files")
    for rel, cnt in sorted(by_file.items(), key=lambda x: (-x[1], x[0])):
        print(f"  {cnt:3d}  {rel}")
    if "--strict" in sys.argv and hits:
        sys.exit(1)
