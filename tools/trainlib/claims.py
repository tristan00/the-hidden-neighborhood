"""Matching claims against a model file's rules.

A rule is a table: `kind` (a claim kind, '|' alternatives), any attribute name with a value pattern
('|' alternatives, '*' for present, '!' prefix for absent or not matching), and optionally `source`
(id prefixes, '|' alternatives). Example: {kind = "barrier", type = "fence|wall"}.
"""

RESERVED = {"kind", "source", "width_m", "radius_m", "draw"}


def _value_matches(pattern, v):
    neg = pattern.startswith("!")
    p = pattern[1:] if neg else pattern
    if p == "*":
        hit = v is not None and v != ""
    else:
        hit = v is not None and str(v).lower() in {a.lower() for a in p.split("|")}
    return hit != neg


def matches(rule, c):
    if c.get("attrs_only"):
        return False
    if "kind" in rule and c["kind"] not in rule["kind"].split("|"):
        return False
    if "source" in rule and not any(c["source"].startswith(s) for s in rule["source"].split("|")):
        return False
    a = c["attrs"]
    return all(_value_matches(str(p), a.get(k)) for k, p in rule.items() if k not in RESERVED)


def select(rules, claims):
    """claims matching any rule, each with the rule it matched first"""
    out = []
    for c in claims:
        for r in rules:
            if matches(r, c):
                out.append((c, r))
                break
    return out
