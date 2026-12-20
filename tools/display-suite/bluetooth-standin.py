#!/usr/bin/env python3
# A stand-in for vdm's Bluetooth helper (the display suite's): one socket,
# the helper's lines (vergence-bluetooth's wire.rs). It has two paired
# devices, headphones with a battery and a mouse; "connect" and
# "disconnect" turn a device over and say so.
#
#   python3 bluetooth-standin.py SOCKET
import os, socket, sys, threading

ADAPTER = "/org/bluez/hci0"
DEVICES = {
    "/org/bluez/hci0/dev_AA_BB_CC_00_11_22": ["headphones", "WH-1000XM4", False, "80"],
    "/org/bluez/hci0/dev_AA_BB_CC_00_11_33": ["mouse", "MX Master", False, "-"],
}
LOCK = threading.Lock()


def state():
    lines = ["adapter\t%s\tyny\tAA:BB:CC:00:00:01\tstand-in" % ADAPTER]
    for path, (kind, name, connected, battery) in DEVICES.items():
        flags = "yyy" + ("y" if connected else "n") + ("y" if kind == "headphones" else "n")
        lines.append("device\t%s\t%s\t%s\t%s\t-\t%s\t%s\t%s" % (path, ADAPTER, kind, flags, battery, path[-17:].replace("_", ":"), name))
    lines.append("state")
    return lines


def talk(conn):
    def say(lines):
        conn.sendall(("\n".join(lines) + "\n").encode())
    try:
        with LOCK:
            say(state())
        buf = b""
        while True:
            data = conn.recv(4096)
            if not data:
                return
            buf += data
            while b"\n" in buf:
                line, buf = buf.split(b"\n", 1)
                f = line.decode().split("\t")
                if len(f) == 2 and f[0] in ("connect", "disconnect") and f[1] in DEVICES:
                    with LOCK:
                        DEVICES[f[1]][2] = f[0] == "connect"
                        print(f[0], DEVICES[f[1]][1], flush=True)
                        say(state() + ["done\t%s\t%s\tok" % (f[0], f[1])])
    except OSError:
        pass
    finally:
        conn.close()


path = sys.argv[1]
if os.path.exists(path):
    os.unlink(path)
s = socket.socket(socket.AF_UNIX)
s.bind(path)
s.listen(8)
while True:
    c, _ = s.accept()
    threading.Thread(target=talk, args=(c,), daemon=True).start()
