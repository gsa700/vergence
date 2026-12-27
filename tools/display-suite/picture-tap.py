#!/usr/bin/env python3
"""picture-tap.py LOG COMMAND...: runs a vergence-remote and passes on what
goes in and out, noting in LOG when each frame leaves ("F time number bytes")
and when it is acknowledged ("A time number"): on one clock, how long a
picture takes there and back.
picture-tap.py --sum LOG FROM TO: that, summed up for the time between."""
import os, subprocess, sys, threading, time

def total(log, a, b):
    out, took, sizes, seen = {}, [], 0, []
    for line in open(log):
        p = line.split()
        t, n = float(p[1]), int(p[2])
        if p[0] == "F":
            out[n] = (t, int(p[3]))
        elif n in out:
            sent, size = out.pop(n)
            if a <= t <= b:
                took.append((t - sent) * 1000); sizes += size; seen.append(t)
    took.sort()
    if len(took) < 2:
        return "0 0 0 0 0"
    gap = max(y - x for x, y in zip([a] + seen, seen + [b]))
    at = lambda q: took[min(len(took) - 1, int(len(took) * q))]
    return "%.0f %.0f %.0f %.0f %.1f" % (len(took) / (b - a), at(.5), at(.95), gap * 1000, sizes * 8e-6 / (b - a))

if sys.argv[1] == "--sum":
    print(total(sys.argv[2], float(sys.argv[3]), float(sys.argv[4])))
    sys.exit()
log = open(sys.argv[1], "w", buffering=1)
p = subprocess.Popen(sys.argv[2:], stdin=subprocess.PIPE, stdout=subprocess.PIPE)

def exactly(fd, n):
    b = b""
    while len(b) < n:
        d = os.read(fd, n - len(b))
        if not d:
            raise EOFError
        b += d
    return b

def put(fd, b):
    v = memoryview(b)
    while v:
        v = v[os.write(fd, v):]

def leg(src, dst, kind, letter):
    try:
        put(dst, exactly(src, 8))
        while True:
            head = exactly(src, 5)
            t, n = time.time(), int.from_bytes(head[1:], "big")
            body = exactly(src, n)
            if head[0] == kind:
                log.write("%s %.4f %d %d\n" % (letter, t, int.from_bytes(body[:4], "big"), n))
            put(dst, head + body)
    except (EOFError, OSError):
        pass
    try:
        os.close(dst)
    except OSError:
        pass

up = threading.Thread(target=leg, args=(0, p.stdin.fileno(), 3, "A"), daemon=True)
up.start()
leg(p.stdout.fileno(), 1, 2, "F")
p.terminate()
p.wait()
