"""Check synthesis.tsv: every row's outcome is `here <crate>/<module>`, `build <crate>/<module>` or
`rejected <reason>`; every `here` module exists, and a concept module is in defs/pipeline.toml.
Prints what is left to build per crate. With --done, fails while any row is still `build`.

    python tools/synthesis_check.py [--done]
"""
import csv
import pathlib
import re
import sys
from collections import Counter

ROOT = pathlib.Path(__file__).resolve().parent.parent


def candidates(path):
    crate, _, module = path.partition('/')
    if crate == 'tools':
        yield ROOT / 'tools' / module
        yield ROOT / 'tools' / (module + '.py')
        return
    if crate == 'sources' and module == 'manifests':
        yield ROOT / 'sources'
    src = ROOT / 'crates' / crate
    for base in (src / 'src', src / 'src' / 'concepts', src / 'tests'):
        yield base / (module + '.rs')
        yield base / module / 'mod.rs'
        yield base / module
    yield ROOT / 'sources' / (module + '.json')


def main():
    done = '--done' in sys.argv
    pipeline = (ROOT / 'defs' / 'pipeline.toml').read_text(encoding='utf-8')
    staged = set(re.findall(r'"([a-z_0-9]+)"', pipeline))
    rows = list(csv.DictReader(open(ROOT / 'synthesis.tsv', encoding='utf-8'), delimiter='\t'))
    bad, left, here = [], Counter(), 0
    for r in rows:
        kind, _, rest = r['outcome'].partition(' ')
        target = rest.split()[0] if rest.split() else ''
        if kind == 'rejected' and rest.strip():
            continue
        if kind not in ('here', 'build') or '/' not in target:
            bad.append(f"{r['id']}: outcome must be here/build <crate>/<module> or rejected <reason>: {r['outcome']!r}")
            continue
        if kind == 'build':
            left[target.split('/')[0]] += 1
            continue
        found = next((p for p in candidates(target) if p.exists()), None)
        if found is None:
            bad.append(f"{r['id']}: here {target}: no such module")
        elif (found.parent.name == 'concepts' or (found.parent.name == 'src' and found.parent.parent.name.startswith('observe_'))) \
                and found.suffix == '.rs' and found.stem not in staged:
            bad.append(f"{r['id']}: here {target}: concept not in defs/pipeline.toml")
        else:
            here += 1
    for b in bad:
        print(b)
    print(f'{len(rows)} rows: {here} here, {sum(left.values())} to build, '
          f'{sum(1 for r in rows if r["outcome"].startswith("rejected"))} rejected, {len(bad)} wrong')
    for crate, n in left.most_common():
        print(f'  build {crate}: {n}')
    sys.exit(1 if bad or (done and left) else 0)


if __name__ == '__main__':
    main()
