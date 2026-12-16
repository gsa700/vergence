#!/usr/bin/env python3
"""Where a page's time to first paint goes, Navigate against Firefox: the
document's arrival, then waiting for the stylesheets and scripts that came
before the paint, then the work after the last of them (style, layout,
scripts run). From live-navi-timing's trace and navi-timing-firefox.py's
lines, each with the "early" resources.

    navi-early.py <scenario output dir> <firefox.jsonl>
"""
import json, re, statistics, sys

d, ff = sys.argv[1], sys.argv[2]


def split(t):
    n = t.get("response") or [0, 0]
    fcp = (t.get("paint") or {}).get("first-contentful-paint")
    if not fcp:
        return None
    doc = n[1] or n[0] or 0
    early = t.get("early") or []
    block = [e for e in early if e[0] in ("link", "css", "script")]
    wait_end = max([e[2] for e in block] + [doc])
    return {
        "doc": round(doc),
        "wait": round(wait_end - doc),
        "work": round(fcp - wait_end),
        "fcp": round(fcp),
        "n": len(early),
        "nblock": len(block),
        "protos": ",".join(sorted({e[4] for e in early if e[4]})),
        "last": max(block, key=lambda e: e[2])[5] if block else "",
    }


rows = []
seen = set()
for line in open(f"{d}/web.err", errors="replace"):
    i = line.find("NAVTIMING {")
    if i < 0:
        continue
    try:
        t = json.loads(line[i + 10:])
    except ValueError:
        continue
    key = (t.get("url"), t.get("origin"))
    if key in seen:
        continue
    seen.add(key)
    s = split(t)
    if s:
        host = re.sub(r"^www\.", "", t["url"].split("/")[2])
        rows.append(("navi", host, s))
for line in open(ff):
    j = json.loads(line)
    s = split(j.get("timing") or {})
    if s:
        rows.append(("firefox", j["site"], s))

print(f"{'site':22} {'who':7} {'doc':>5} {'wait':>5} {'work':>5} {'fcp':>5} {'early':>5} {'block':>5} proto  last blocking")
for site in sorted({r[1] for r in rows}):
    for who in ("navi", "firefox"):
        for r in [r for r in rows if r[1] == site and r[0] == who]:
            s = r[2]
            print(f"{site[:22]:22} {who:7} {s['doc']:>5} {s['wait']:>5} {s['work']:>5} {s['fcp']:>5} {s['n']:>5} "
                  f"{s['nblock']:>5} {s['protos'][:6]:6} {s['last'][:60]}")
print("\nmedians (ms from navigation start):")
for who in ("navi", "firefox"):
    ss = [r[2] for r in rows if r[0] == who]
    if ss:
        m = lambda k: round(statistics.median(x[k] for x in ss))
        print(f"  {who:7} doc {m('doc'):>4}  wait {m('wait'):>4}  work {m('work'):>4}  fcp {m('fcp'):>4}  (n={len(ss)})")
