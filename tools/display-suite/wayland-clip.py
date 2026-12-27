#!/usr/bin/env python3
# A Wayland window that copies and pastes files, for the display suite
# (338-remote-clipboard); standard library only. As vergence-ui's example clip:
#
#   python3 wayland-clip.py FOLDER
#
# t, i: FOLDER/copy.txt or copy.png is copied; v, p: pasted to
# FOLDER/pasted.txt or pasted.png. FOLDER/kinds names what is on the clipboard.
# f: copied files themselves asked for, to FOLDER/pasted.files; o: copy.txt is
# offered as such files from another computer (neither is a program's to do).
import array, os, socket, struct, sys, threading

DIR = sys.argv[1]
W, H = 360, 240
TEXT, PNG = "text/plain;charset=utf-8", "image/png"
name = os.environ["WAYLAND_DISPLAY"]
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect(name if name.startswith("/") else os.path.join(os.environ["XDG_RUNTIME_DIR"], name))
held, fds = b"", []


def send(obj, op, body=b"", fd=None):
    msg = struct.pack("=II", obj, (8 + len(body)) << 16 | op) + body
    s.sendmsg([msg], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))] if fd is not None else [])


def text(t):
    b = t.encode() + b"\0"
    return struct.pack("=I", len(b)) + b + b"\0" * (-len(b) % 4)


def string(body):
    n = struct.unpack("=I", body[:4])[0]
    return body[4 : 4 + n - 1].decode()


def events():
    global held
    data, extra, _, _ = s.recvmsg(65536, socket.CMSG_SPACE(4 * 28))
    if not data:
        sys.exit(0)
    for level, kind, d in extra:
        if kind == socket.SCM_RIGHTS:
            fds.extend(array.array("i", d[: len(d) // 4 * 4]))
    held += data
    while len(held) >= 8:
        obj, word = struct.unpack("=II", held[:8])
        n = word >> 16
        if len(held) < n:
            return
        body, held = held[8:n], held[n:]
        yield obj, word & 0xFFFF, body


def put(path, data):
    with open(path + ".part", "wb") as f:
        f.write(data)
    os.rename(path + ".part", path)


REGISTRY, SYNC, COMPOSITOR, SHM, WM, SEAT, MANAGER, DEVICE, KEYS, SURFACE, XDG, TOP, POOL, BUFFER = range(2, 16)
last = BUFFER
send(1, 1, struct.pack("=I", REGISTRY))
send(1, 0, struct.pack("=I", SYNC))
names, done = {}, False
while not done:
    for obj, op, body in events():
        if obj == REGISTRY and op == 0:
            names[string(body[4:])] = struct.unpack("=I", body[:4])[0]
        elif obj == SYNC:
            done = True
for what, new in (
    ("wl_compositor", COMPOSITOR),
    ("wl_shm", SHM),
    ("xdg_wm_base", WM),
    ("wl_seat", SEAT),
    ("wl_data_device_manager", MANAGER),
):
    send(REGISTRY, 0, struct.pack("=I", names[what]) + text(what) + struct.pack("=II", 1, new))
send(MANAGER, 1, struct.pack("=II", DEVICE, SEAT))
send(SEAT, 1, struct.pack("=I", KEYS))
send(COMPOSITOR, 0, struct.pack("=I", SURFACE))
send(WM, 2, struct.pack("=II", XDG, SURFACE))
send(XDG, 1, struct.pack("=I", TOP))
send(TOP, 2, text("wayland-clip"))
send(TOP, 3, text("wayland-clip"))
send(SURFACE, 6)
fd = os.memfd_create("clip")
os.write(fd, b"\x60" * (W * H * 4))
send(SHM, 0, struct.pack("=Ii", POOL, W * H * 4), fd)
send(POOL, 0, struct.pack("=IiiiiI", BUFFER, 0, W, H, W * 4, 1))
offers, selection, sources = {}, None, {}


def copy(serial, kinds, path):
    global last
    last += 1
    sources[last] = path
    send(MANAGER, 0, struct.pack("=I", last))
    for k in kinds:
        send(last, 0, text(k))
    send(DEVICE, 1, struct.pack("=II", last, serial))


def paste(kind, path):
    if selection is None:
        return put(path, b"")
    r, w = os.pipe()
    send(selection, 1, text(kind), w)
    os.close(w)

    def read():
        with os.fdopen(r, "rb") as f:
            put(path, f.read())

    threading.Thread(target=read, daemon=True).start()


def give(fd, path):
    try:
        with os.fdopen(fd, "wb") as f, open(path, "rb") as g:
            f.write(g.read())
    except BrokenPipeError:
        pass


while True:
    for obj, op, body in events():
        if obj == 1 and op == 0:
            sys.exit("protocol error: %r" % body)
        elif obj == WM:
            send(WM, 3, body)
        elif obj == TOP and op == 1:
            sys.exit(0)
        elif obj == XDG:
            send(XDG, 4, body)
            send(SURFACE, 1, struct.pack("=Iii", BUFFER, 0, 0))
            send(SURFACE, 2, struct.pack("=iiii", 0, 0, W, H))
            send(SURFACE, 6)
        elif obj == DEVICE and op == 0:
            offers[struct.unpack("=I", body)[0]] = []
        elif obj == DEVICE and op == 5:
            selection = struct.unpack("=I", body)[0] or None
            put(DIR + "/kinds", "\n".join(offers.get(selection, []) + [""]).encode())
        elif obj in offers and op == 0:
            offers[obj].append(string(body))
        elif obj in sources and op == 1:
            threading.Thread(target=give, args=(fds.pop(0), sources[obj]), daemon=True).start()
        elif obj == KEYS and op == 0:
            os.close(fds.pop(0))
        elif obj == KEYS and op == 3:
            serial, _, code, down = struct.unpack("=IIII", body)
            if down != 1:
                continue
            if code == 20:
                copy(serial, [TEXT, "text/plain"], DIR + "/copy.txt")
            elif code == 23:
                copy(serial, [PNG], DIR + "/copy.png")
            elif code == 24:
                own = ["x-vergence-copy/elsewhere", "x-vergence-files/1", "x-vergence-files/list"]
                copy(serial, [TEXT, "text/plain"] + own, DIR + "/copy.txt")
            elif code == 33:
                paste("x-vergence-files/1", DIR + "/pasted.files")
            elif code == 47:
                paste(TEXT, DIR + "/pasted.txt")
            elif code == 25:
                paste(PNG, DIR + "/pasted.png")
