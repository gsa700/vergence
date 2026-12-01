"""Starts a player as its child and speaks for it to Now Playing, as the web
service does for WebKit's players: the server takes SetArt and SetApp from a
player's own process or its parent only.

    python3 np-parent.py FIFO RESULTS command...

Each line read from FIFO ("SetArt name address file", "SetApp name entry")
is called on org.vergence.NowPlaying over a D-Bus connection of this process;
"ok" or "error <text>" is appended to RESULTS. The child is ended with it.
A raw client (the suite needs no D-Bus module): AUTH EXTERNAL, Hello, calls.
"""
import os
import signal
import socket
import struct
import subprocess
import sys


def pad(b, n):
    return b + b"\0" * (-len(b) % n)


def string(s, sig=False):
    raw = s.encode()
    return (struct.pack("<B", len(raw)) if sig else struct.pack("<I", len(raw))) + raw + b"\0"


class Bus:
    def __init__(self):
        addr = os.environ["DBUS_SESSION_BUS_ADDRESS"]
        path = dict(kv.split("=", 1) for kv in addr.split(":", 1)[1].split(",") if "=" in kv)["path"]
        self.s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.s.connect(path)
        self.s.sendall(b"\0AUTH EXTERNAL " + str(os.getuid()).encode().hex().encode() + b"\r\n")
        if not self.s.recv(256).startswith(b"OK"):
            raise SystemExit("np-parent: not let on the bus")
        self.s.sendall(b"BEGIN\r\n")
        self.serial = 0
        self.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", [])

    def read(self, n):
        b = b""
        while len(b) < n:
            more = self.s.recv(n - len(b))
            if not more:
                raise SystemExit("np-parent: the bus went away")
            b += more
        return b

    def call(self, dest, path, iface, member, args):
        self.serial += 1
        body = b""
        for a in args:
            body = pad(body, 4) + string(a)
        fields = b""
        for code, sig, val in [(1, "o", path), (2, "s", iface), (3, "s", member), (6, "s", dest),
                               (8, "g", "s" * len(args))]:
            if sig == "g" and not args:
                continue
            fields = pad(fields, 8) + struct.pack("<B", code) + string(sig, True) + string(val, sig == "g")
        head = struct.pack("<cBBBII", b"l", 1, 0, 1, len(body), self.serial) + struct.pack("<I", len(fields)) + fields
        self.s.sendall(pad(head, 8) + body)
        while True:
            fixed = self.read(16)
            body_len, _, fields_len = struct.unpack("<III", fixed[4:16])
            rest = self.read(len(pad(b"\0" * (16 + fields_len), 8)) - 16 + body_len)
            kind = fixed[1]
            hdr, body = rest[:fields_len], rest[len(rest) - body_len:]
            reply_to = None
            i = 0
            while i < len(hdr):
                i += -i % 8
                code = hdr[i]
                slen = hdr[i + 1]
                sig = hdr[i + 2:i + 2 + slen].decode()
                i += 3 + slen
                if sig == "u":
                    i += -i % 4
                    val = struct.unpack("<I", hdr[i:i + 4])[0]
                    i += 4
                elif sig == "g":
                    n = hdr[i]
                    i += 2 + n
                    val = None
                else:
                    i += -i % 4
                    n = struct.unpack("<I", hdr[i:i + 4])[0]
                    i += 4 + n + 1
                    val = None
                if code == 5:
                    reply_to = val
            if reply_to != self.serial or kind not in (2, 3):
                continue
            if kind == 2:
                return "ok"
            text = ""
            if len(body) >= 4:
                n = struct.unpack("<I", body[:4])[0]
                text = body[4:4 + n].decode(errors="replace")
            return "error " + text


def main():
    fifo, results, cmd = sys.argv[1], sys.argv[2], sys.argv[3:]
    child = subprocess.Popen(cmd)
    signal.signal(signal.SIGTERM, lambda *_: (child.terminate(), sys.exit(0)))
    # Gone with the player (never left waiting on the fifo).
    import threading
    threading.Thread(target=lambda: (child.wait(), os._exit(0)), daemon=True).start()
    bus = Bus()
    try:
        while True:
            with open(fifo) as f:
                for line in f:
                    words = line.split()
                    if len(words) < 2:
                        continue
                    r = bus.call("org.vergence.NowPlaying", "/org/vergence/NowPlaying", "org.vergence.NowPlaying",
                                 words[0], words[1:])
                    with open(results, "a") as out:
                        out.write(r + "\n")
    finally:
        child.terminate()


main()
