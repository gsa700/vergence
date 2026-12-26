#!/usr/bin/env python3
"""slow-link.py MBIT MS COMMAND...: a command's input and output as over a
network link of MBIT megabits a second and MS milliseconds there and back.
For this command only: nothing of the machine's network is touched."""
import os
import queue
import subprocess
import sys
import threading
import time

mbit=float(sys.argv[1]); one=float(sys.argv[2])/2000
p=subprocess.Popen(sys.argv[3:],stdin=subprocess.PIPE,stdout=subprocess.PIPE)
def link(src,dst,close):
    q=queue.Queue()
    def rd():
        free=time.monotonic()
        while True:
            try: d=os.read(src,16384)
            except OSError: d=b''
            if not d: q.put((time.monotonic()+one,b'')); return
            free=max(free,time.monotonic())+len(d)*8/(mbit*1e6)
            w=free-time.monotonic()
            if w>0: time.sleep(w)          # the link's rate: holds the writer back
            q.put((free+one,d))
    threading.Thread(target=rd,daemon=True).start()
    while True:
        t,d=q.get(); w=t-time.monotonic()
        if w>0: time.sleep(w)
        if not d: break
        try:
            while d: d=d[os.write(dst,d):]
        except OSError: break
    close()
t=threading.Thread(target=link,args=(0,p.stdin.fileno(),p.stdin.close),daemon=True); t.start()
link(p.stdout.fileno(),1,lambda:None)
p.wait()
