#!/usr/bin/env python3
# A Wayland window that never asks who draws its frame (no xdg-decoration),
# for the display suite. Standard library only: speaks the protocol itself.
#
#   python3 plain-window.py rounded   its picture see-through at the corners
#   python3 plain-window.py solid     a picture without transparency
#   python3 plain-window.py follows   takes each size it is asked for; SIGUSR1
#                                     asks to be maximized, SIGUSR2 not to be
#   python3 plain-window.py filled    as follows, asking to be maximized before
#                                     its first picture
#   python3 plain-window.py large     as follows, 1920x1044, asking to be
#                                     maximized right after its first picture
#   python3 plain-window.py asks      a see-through margin of 30 round a light
#                                     rounded picture; SIGUSR1 opens a dialog
#                                     that blocks it
import array, mmap, os, signal, socket, struct, sys

W, H, R = 400, 300, 12
rounded = sys.argv[1] == "rounded"
filled = sys.argv[1] == "filled"
large = sys.argv[1] == "large"
follows = sys.argv[1] == "follows" or filled or large
if large:
    W, H = 1920, 1044
asks = sys.argv[1] == "asks"
M = 30 if asks else 0

name = os.environ["WAYLAND_DISPLAY"]
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect(name if name.startswith("/") else os.path.join(os.environ["XDG_RUNTIME_DIR"], name))


def send(obj, op, body=b"", fd=None):
    msg = struct.pack("=II", obj, (8 + len(body)) << 16 | op) + body
    extra = [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))] if fd is not None else []
    s.sendmsg([msg], extra)


def text(t):
    b = t.encode() + b"\0"
    return struct.pack("=I", len(b)) + b + b"\0" * (-len(b) % 4)


held = b""


def events():
    global held
    data = s.recv(65536)
    if not data:
        sys.exit(0)
    held += data
    while len(held) >= 8:
        obj, word = struct.unpack("=II", held[:8])
        n = word >> 16
        if len(held) < n:
            return
        yield obj, word & 0xFFFF, held[8:n]
        held = held[n:]


REGISTRY, SYNC, COMPOSITOR, SHM, WM, SURFACE, XDG, TOPLEVEL, POOL, BUFFER = range(2, 12)
send(1, 1, struct.pack("=I", REGISTRY))
send(1, 0, struct.pack("=I", SYNC))
names, done = {}, False
while not done:
    for obj, op, body in events():
        if obj == REGISTRY and op == 0:
            n = struct.unpack("=I", body[4:8])[0]
            names[body[8:8 + n - 1].decode()] = struct.unpack("=I", body[:4])[0]
        elif obj == SYNC:
            done = True
for what, new in (("wl_compositor", COMPOSITOR), ("wl_shm", SHM), ("xdg_wm_base", WM)):
    send(REGISTRY, 0, struct.pack("=I", names[what]) + text(what) + struct.pack("=II", 1, new))
send(COMPOSITOR, 0, struct.pack("=I", SURFACE))
send(WM, 2, struct.pack("=II", XDG, SURFACE))
send(XDG, 1, struct.pack("=I", TOPLEVEL))
send(TOPLEVEL, 2, text("plain-" + sys.argv[1]))
send(TOPLEVEL, 3, text("plain-window"))
if filled:
    send(TOPLEVEL, 9)
send(SURFACE, 6)


def alpha(x, y):
    """Nothing outside the corners' circles."""
    cx, cy = min(max(x, M + R), W - 1 - M - R), min(max(y, M + R), H - 1 - M - R)
    return 255 if (x - cx) ** 2 + (y - cy) ** 2 <= R * R else 0


fd = os.memfd_create("plain-window")
os.ftruncate(fd, W * H * 4)
m = mmap.mmap(fd, W * H * 4)
for y in range(H):
    for x in range(W):
        a = alpha(x, y) if rounded or asks else 255
        c = (200 if asks else 40) * a // 255
        m[(y * W + x) * 4:(y * W + x) * 4 + 4] = bytes((c, c, c, a))
send(SHM, 0, struct.pack("=Ii", POOL, W * H * 4), fd)
# Format 0 has an alpha channel, 1 has none.
send(POOL, 0, struct.pack("=IiiiiI", BUFFER, 0, W, H, W * 4, 0 if rounded or asks else 1))
if asks:
    send(XDG, 3, struct.pack("=iiii", M, M, W - 2 * M, H - 2 * M))

last = BUFFER


def picture(w, h):
    """A new gray picture of this size: its buffer."""
    global last
    pool, last = last + 1, last + 2
    fd = os.memfd_create("plain-window")
    os.write(fd, b"\x60" * (w * h * 4))
    send(SHM, 0, struct.pack("=Ii", pool, w * h * 4), fd)
    send(pool, 0, struct.pack("=IiiiiI", last, 0, w, h, w * 4, 1))
    send(pool, 1)
    os.close(fd)
    return last


dialog = {}


def ask(*_):
    """A dialog of the window's that blocks it (xdg-dialog)."""
    global last
    surface, xdg, top, wm, modal = range(last + 1, last + 6)
    last += 5
    send(COMPOSITOR, 0, struct.pack("=I", surface))
    send(WM, 2, struct.pack("=II", xdg, surface))
    send(xdg, 1, struct.pack("=I", top))
    send(top, 1, struct.pack("=I", TOPLEVEL))
    send(top, 2, text("plain-dialog"))
    send(REGISTRY, 0, struct.pack("=I", names["xdg_wm_dialog_v1"]) + text("xdg_wm_dialog_v1") + struct.pack("=II", 1, wm))
    send(wm, 1, struct.pack("=II", modal, top))
    send(modal, 1)
    send(surface, 6)
    dialog[xdg] = surface


if asks:
    signal.signal(signal.SIGUSR1, ask)
if follows:
    signal.signal(signal.SIGUSR1, lambda *_: send(TOPLEVEL, 9))
    signal.signal(signal.SIGUSR2, lambda *_: send(TOPLEVEL, 10))
shown = BUFFER
while True:
    for obj, op, body in events():
        if obj == 1 and op == 0:
            sys.exit("protocol error: %r" % body)
        elif obj == WM:
            send(WM, 3, body)
        elif obj == TOPLEVEL and op == 0:
            w, h = struct.unpack("=ii", body[:8])
            print("asked for %dx%d" % (w, h), flush=True)
            if follows and w > 0 and h > 0 and (w, h) != (W, H):
                W, H = w, h
                shown = picture(W, H)
        elif obj == TOPLEVEL and op == 1:
            sys.exit(0)
        elif obj in dialog:
            send(obj, 4, body)
            send(dialog[obj], 1, struct.pack("=Iii", picture(100, 60), 0, 0))
            send(dialog[obj], 2, struct.pack("=iiii", 0, 0, 100, 60))
            send(dialog[obj], 6)
        elif obj == XDG:
            send(XDG, 4, body)
            send(SURFACE, 1, struct.pack("=Iii", shown, 0, 0))
            send(SURFACE, 2, struct.pack("=iiii", 0, 0, W, H))
            send(SURFACE, 6)
            if large:
                large = False
                send(TOPLEVEL, 9)
