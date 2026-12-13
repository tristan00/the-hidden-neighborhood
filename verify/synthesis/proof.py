# Tool-level proof of coverage: from each reader's own transcript, collect the line numbers that Read results
# actually returned for each file, and compare with the file's real length.
import json, os, re, sys
S = 'C:/Users/trist/AppData/Local/Temp/claude/s/292049254075/scratchpad/synth'
T = 'C:/Users/trist/AppData/Local/Temp/claude/7d55cecbce246a37/6c193426-1387-4120-aaf3-4dec4a99376c/tasks'
ids = {'V13mapgen-1':'a0fe00ee93f7d2a09','V13mapgen-2':'aea1e9ec4a92f825e','V13desc-1':'abd957e17c2b7285e',
 'V13client-1':'a129aee6580906864','V13client-2':'a42100817458b3878','V13client-3':'a285c3f7d94b1e0bb',
 'V13client-4':'a83c2b728afe78830','V13sim-1':'a6dbac4da53c70e59','V13sim-2':'aef773667fcd6a649',
 'ORIGonly-1':'a2ff335871315d5a3','ORIGonly-2':'a2a06a2f3e0d3eb7b','ORIGtools-1':'aa12a2cc82618c8f3',
 'ORIGtools-2':'aaa02459f22e4f903','CURRENT-1':'a94f9cb08ee95044d','CURRENT-2':'ac90478cee1f02115',
 'LATE-1':'a23af1c21a73a6439','LATE-2':'ac31591546964dba5','LATE-3':'ab2e363f01df75f13'}
num = re.compile(r'^\s*(\d+)\t', re.M)
norm = lambda p: p.replace('\\', '/').lower()
grand_want = grand_got = 0
for name, aid in ids.items():
    fn = f'C:/Users/trist/.claude/projects/D--urban-life/6c193426-1387-4120-aaf3-4dec4a99376c/subagents/agent-{aid}.jsonl'
    if not os.path.exists(fn): print(name, 'NO TRANSCRIPT'); continue
    pend = {}; seen = {}
    for line in open(fn, encoding='utf-8', errors='replace'):
        try: d = json.loads(line)
        except Exception: continue
        c = (d.get('message') or {}).get('content')
        if not isinstance(c, list): continue
        for b in c:
            if b.get('type') == 'tool_use' and b.get('name') == 'Read':
                pend[b['id']] = norm(b['input'].get('file_path', ''))
            elif b.get('type') == 'tool_result' and b.get('tool_use_id') in pend:
                t = b.get('content'); t = t if isinstance(t, str) else ' '.join(x.get('text', '') for x in t if isinstance(x, dict))
                seen.setdefault(pend[b['tool_use_id']], set()).update(int(m) for m in num.findall(t))
    if name.startswith('LATE'):
        p = norm(f'{S}/{name}.edits.txt'); n = sum(1 for _ in open(f'{S}/{name}.edits.txt', encoding='utf-8'))
        got = len(seen.get(p, set()) & set(range(1, n + 1)))
        print(f'{name}: edit log {got}/{n} lines returned by Read ({100*got/n:.1f}%)'); grand_want += n; grand_got += got; continue
    rows = [l.rstrip('\n').split('\t') for l in open(f'{S}/{name}.files.txt', encoding='utf-8')]
    base = rows[0][0].replace('# base: ', '').strip(); rows = rows[1:]
    want = got = 0; bad = []
    for n, p in rows:
        n = int(n); full = norm(os.path.join(base, p))
        g = len(seen.get(full, set()) & set(range(1, n + 1)))
        want += n; got += g
        if g < n: bad.append(f'{p} {g}/{n}')
    grand_want += want; grand_got += got
    print(f'{name}: {got}/{want} lines returned by Read ({100*got/want:.1f}%); files short: {len(bad)}')
    for b in bad[:8]: print('    ', b)
print(f'TOTAL {grand_got}/{grand_want} ({100*grand_got/grand_want:.2f}%)')
