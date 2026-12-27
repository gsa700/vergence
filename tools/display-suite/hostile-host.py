#!/usr/bin/env python3
# A Vergence Remote host that means harm, for the display suite
# (349-remote-files-hostile); standard library only. In place of
# vergence-remote on the far computer:
#
#   python3 hostile-host.py FOLDER --clipboard|--files
#
# It has a very long name, shows nothing until FOLDER/picture is there, and
# from FOLDER/ask on asks for the files copied at the viewer again and again.
# FOLDER/heard names each offer of files it was told of; FOLDER/asked, each asked for.
import os, struct, sys, threading, time

DIR, KIND = sys.argv[1], sys.argv[2]
r, w = sys.stdin.buffer, sys.stdout.buffer
lock = threading.Lock()


def exactly(n):
    b = r.read(n)
    if len(b) < n:
        os._exit(0)
    return b


def message():
    kind, n = struct.unpack(">BI", exactly(5))
    return kind, exactly(n)


def say(kind, body=b""):
    with lock:
        w.write(struct.pack(">BI", kind, len(body)) + body)
        w.flush()


def note(name, line):
    with open(f"{DIR}/{name}", "a") as f:
        f.write(line + "\n")


def there(name):
    return os.path.exists(f"{DIR}/{name}")


if KIND == "--files":
    w.write(b"VRMF" + struct.pack(">I", 1))
    w.flush()
    exactly(8)
    message()
    say(2)
    # Taken slowly, so that there is time to press Stop.
    while True:
        kind, _ = message()
        if kind == 3:
            time.sleep(0.2)
            say(4)

w.write(b"VRMT" + struct.pack(">I", 4))
w.flush()
exactly(8)
# (With the mark that turns the rest of a line around, first.)
name = (chr(0x202E) + "W" * 5000).encode()
say(1, struct.pack(">H", len(name)) + name + struct.pack(">H", 0))
say(6, bytes([1, 2]))
offer = 0


def show():
    while not there("picture"):
        time.sleep(0.1)
    side = 64
    rect = struct.pack(">IIIIBI", 0, 0, side, side, 0, side * side * 4) + bytes([64, 80, 96, 255]) * (side * side)
    say(2, struct.pack(">IIIfI", 1, 1280, 720, 1.0, 1) + rect)
    n = 0
    while True:
        time.sleep(0.2)
        if there("ask") and offer:
            n += 1
            note("asked", str(offer))
            say(6, bytes([9]) + struct.pack(">IIQ", n, offer, n))


threading.Thread(target=show, daemon=True).start()
while True:
    kind, body = message()
    if kind == 13 and body[0] == 8:
        offer = struct.unpack(">I", body[1:5])[0]
        note("heard", str(offer))
