# A Wayland program may fill the screen only when it is the one the person is
# in: from the background it could pass for the lock screen. Asked before its
# window is drawn, and later; then from the front, which is granted. The
# program is a small one in python3, which speaks the protocol itself.
scenario() {
    WAYLAND=on
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    cat >"$OUT/program.py" <<'PY'
import array, os, select, socket, struct, sys, tempfile
say = lambda *a: print(*a, flush=True)
s = socket.socket(socket.AF_UNIX)
s.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))
def send(obj, op, data=b"", fd=None):
    anc = [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))] if fd is not None else []
    s.sendmsg([struct.pack("<II", obj, (len(data) + 8) << 16 | op) + data], anc)
u = lambda *n: struct.pack("<%dI" % len(n), *n)
def text(t):
    t = t.encode() + b"\0"
    return u(len(t)) + t + b"\0" * (-len(t) % 4)
send(1, 1, u(2))                      # the registry: 2
send(1, 0, u(3))                      # a sync: 3
COMP, SHM, WM, SURF, XS, TOP = 4, 5, 6, 7, 8, 9
next_id, got, buf = 10, {}, b""
def draw(w, h):
    global next_id
    f = tempfile.TemporaryFile()
    f.write(b"\x40\x60\x90\xff" * (w * h)); f.flush()
    pool, next_id = next_id, next_id + 1
    send(SHM, 0, u(pool, w * h * 4), f.fileno())
    b, next_id = next_id, next_id + 1
    send(pool, 0, u(b, 0, w, h, w * 4, 1))
    send(SURF, 1, u(b, 0, 0)); send(SURF, 2, u(0, 0, w, h)); send(SURF, 6)
size, full = (0, 0), False
while True:
    if select.select([s], [], [], 0.2)[0]:
        d = s.recv(65536)
        if not d: break
        buf += d
    while len(buf) >= 8:
        obj, x = struct.unpack("<II", buf[:8]); n, op = x >> 16, x & 0xffff
        if len(buf) < n: break
        b, buf = buf[8:n], buf[n:]
        if obj == 2 and op == 0:
            name, l = struct.unpack("<II", b[:8]); got[b[8:8 + l - 1].decode()] = name
        elif obj == 3:
            for what, i, v in (("wl_compositor", COMP, 4), ("wl_shm", SHM, 1), ("xdg_wm_base", WM, 1)):
                send(2, 0, u(got[what]) + text(what) + u(v, i))
            send(COMP, 0, u(SURF)); send(WM, 2, u(XS, SURF)); send(XS, 1, u(TOP))
            send(TOP, 2, text("Behind")); send(TOP, 3, text("behind"))
            if "early" in sys.argv: send(TOP, 11, u(0))
            send(SURF, 6)
        elif obj == WM: send(WM, 3, b)
        elif obj == TOP and op == 0:
            w, h, l = struct.unpack("<iiI", b[:12])
            size, full = (w, h), 2 in struct.unpack("<%dI" % (l // 4), b[12:12 + l])
            say("configure", w, h, "full" if full else "window")
        elif obj == XS:
            send(XS, 4, b); draw(*(size if all(size) else (400, 300)))
        elif obj == 1 and op == 0: say("error", b); sys.exit(1)
    if os.path.exists(sys.argv[1]):
        os.remove(sys.argv[1]); say("asks"); send(TOP, 11, u(0))
PY
    headless "1280x800 300x188@60" || { check 0 "headless session"; return; }
    last() { grep '^configure' "$OUT/$1.txt" | tail -1; }
    vctl spawn "$TARGET/vergence-settings" >/dev/null
    wait_for 10 win_up vergence-settings
    start() { # start <name> [early]: as a program of another terminal would, not from the dock
        sh -c "WAYLAND_DISPLAY=$(ls "$HEADLESS/run" | grep -E '^wayland-[0-9]+$' | head -1) XDG_RUNTIME_DIR=$HEADLESS/run exec python3 -I '$OUT/program.py' '$OUT/$1.ask' ${2:-}" >"$OUT/$1.txt" 2>&1 &
        pid=$!
        wait_for 8 win_up behind; sleep 1
    }
    start early early
    echo "  .. asked before it was drawn: $(last early)" >&2
    check "$(yes_if "last early | grep -q window")" "asked before it is drawn, from behind: a window"
    shot MEM-1 early >/dev/null
    kill $pid; wait $pid 2>/dev/null; sleep 1
    start later
    touch "$OUT/later.ask"; sleep 1
    check "$(yes_if "grep -q asks '$OUT/later.txt' && last later | grep -q window")" "asked later, from behind: refused, and answered"
    shot MEM-1 later >/dev/null
    vctl focus "$(win_index Behind)" >/dev/null; sleep 0.5
    touch "$OUT/later.ask"; sleep 1
    echo "  .. from the front: $(last later)" >&2
    check "$(yes_if "last later | grep -q '1280 800 full'")" "the one with the keyboard: the whole screen"
    shot MEM-1 front >/dev/null
    kill $pid; wait $pid 2>/dev/null
}
