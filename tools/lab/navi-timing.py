#!/usr/bin/env python3
"""Lab tool: lines up live-navi-timing's Navigate
trace with navi-timing-firefox.py's Firefox loads, step by step, in ms from
the moment each page was asked for.

    navi-timing.py <scenario output dir> <firefox.jsonl>
"""
import json, os, re, statistics, sys

d, ff_path = sys.argv[1], sys.argv[2]
marks = [l.split() for l in open(os.path.join(d, "marks.txt")) if l.strip()]
events = []
for line in open(os.path.join(d, "web.err"), errors="replace"):
    m = re.match(r"vergence-web (\d+\.\d+): (.*)", line)
    if m:
        events.append((float(m.group(1)), m.group(2)))
timings = []
for line in open(os.path.join(d, "web.err"), errors="replace"):
    i = line.find("NAVTIMING {")
    if i >= 0:
        try:
            timings.append(json.loads(line[i + 10:].strip()))
        except ValueError:
            pass


def page_steps(t):
    """The page's own timing as ms after its navigation started."""
    if not t or "origin" not in t:
        return {}
    def ms(v):
        return round(v) if isinstance(v, (int, float)) and v > 0 else None
    return {
        "origin": t["origin"] / 1000.0,
        "dns": ms((t["dns"][1] or 0) - (t["dns"][0] or 0)) if t.get("dns") else None,
        "connect": ms((t["connect"][2] or 0) - (t["connect"][0] or 0)) if t.get("connect") else None,
        "ttfb": ms(t["response"][0]) if t.get("response") else None,
        "fcp": ms(t.get("paint", {}).get("first-contentful-paint")),
        "dcl": ms(t["dom"][1]) if t.get("dom") else None,
        "load": ms(t.get("load")),
        "proto": t.get("protocol"),
        "url": t.get("url"),
    }


rows = []
for k, (visit, site, at) in enumerate(marks):
    at = float(at)
    end = float(marks[k + 1][2]) if k + 1 < len(marks) else float("inf")
    mine = [(t, e) for t, e in events if at <= t < end]
    def first(pred, after=at):
        for t, e in mine:
            if t >= after and pred(e):
                return t
        return None
    req = first(lambda e: e.startswith("request") and site.split(".")[0] in e)
    started = first(lambda e: e.startswith("load started"))
    committed = first(lambda e: e.startswith("load committed"))
    frame = first(lambda e: e.startswith("render_buffer"), committed or at) if committed else None
    shown = first(lambda e: e.startswith("frame_done"), frame or at) if frame else None
    finished = first(lambda e: e.startswith("load finished"))
    old_frames = sum(1 for t, e in mine if e.startswith("render_buffer") and (committed is None or t < committed))
    ms = lambda t: None if t is None else round((t - at) * 1000)
    rows.append({"who": "navi", "visit": visit, "site": site, "request": ms(req), "start": ms(started),
                 "commit": ms(committed), "frame": ms(frame), "shown": ms(shown), "finished": ms(finished),
                 "old_frames": old_frames, "at": at})

# The page timings in the order the pages finished.
by_site = {}
for t in timings:
    by_site.setdefault(re.sub(r"^www\.", "", t.get("url", "").split("/")[2] if "//" in t.get("url", "") else ""), []).append(t)
for r in rows:
    host = r["site"]
    cands = [t for h, ts in by_site.items() for t in ts if h.endswith(host)]
    cands = [t for t in cands if t["origin"] / 1000.0 >= r["at"] - 1]
    # This navigation's (the earliest after asking); of its reports, the fullest.
    if cands:
        first_origin = min(t["origin"] for t in cands)
        same = [t for t in cands if t["origin"] == first_origin]
        p = page_steps(max(same, key=lambda t: (t.get("load") or 0, t.get("resources") or 0)))
    else:
        p = {}
    r["page"] = p
    r["nav_start"] = round((p["origin"] - r["at"]) * 1000) if p else None

for line in open(ff_path):
    j = json.loads(line)
    p = page_steps(j.get("timing"))
    rows.append({"who": "firefox", "visit": j["visit"], "site": j["site"], "page": p,
                 "nav_start": round((p["origin"] - j["asked"]) * 1000) if p else None,
                 "finished": round((j["done"] - j["asked"]) * 1000), "error": j.get("error")})


def cell(v):
    return "-" if v is None else str(v)


def plus(a, b):
    return None if a is None or b is None else a + b


print(f"{'site':18} {'visit':5} {'who':7} {'navStart':>8} {'dns':>5} {'conn':>5} {'ttfb':>5} {'commit':>6} "
      f"{'frame':>6} {'shown':>6} {'fcp':>6} {'load':>6} {'done':>6} {'old':>4} proto")
for site in dict.fromkeys(r["site"] for r in rows):
    for visit in ("first", "again"):
        for who in ("navi", "firefox"):
            for r in [r for r in rows if r["site"] == site and r["visit"] == visit and r["who"] == who]:
                p = r["page"]
                ns = r["nav_start"]
                print(f"{site:18} {visit:5} {who:7} {cell(ns):>8} {cell(p.get('dns')):>5} {cell(p.get('connect')):>5} "
                      f"{cell(plus(ns, p.get('ttfb'))):>6} {cell(r.get('commit')):>6} {cell(r.get('frame')):>6} "
                      f"{cell(r.get('shown')):>6} {cell(plus(ns, p.get('fcp'))):>6} {cell(plus(ns, p.get('load'))):>6} "
                      f"{cell(r.get('finished')):>6} {cell(r.get('old_frames')):>4} {p.get('proto') or ''}")


def med(key, who, visit, f=lambda r, k: r.get(k)):
    vals = [f(r, key) for r in rows if r["who"] == who and r["visit"] == visit]
    vals = [v for v in vals if v is not None]
    return round(statistics.median(vals)) if vals else None


print("\nmedians, ms from asking:")
for visit in ("first", "again"):
    for who in ("navi", "firefox"):
        page = lambda r, k: plus(r.get("nav_start"), r["page"].get(k)) if k != "nav_start" else r.get("nav_start")
        print(f"  {visit:5} {who:7} navStart {cell(med('nav_start', who, visit, page)):>5}  "
              f"ttfb {cell(med('ttfb', who, visit, page)):>5}  fcp {cell(med('fcp', who, visit, page)):>5}  "
              f"shown {cell(med('shown', who, visit)):>5}  load {cell(med('load', who, visit, page)):>5}  "
              f"done {cell(med('finished', who, visit)):>5}")
