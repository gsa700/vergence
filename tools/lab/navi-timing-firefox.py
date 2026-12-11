#!/usr/bin/env python3
"""Lab tool: the same sites as live-navi-timing,
in Firefox (headless, a fresh profile, driven over Marionette), each loaded
twice: a first visit, then a return visit. Prints one JSON line per load:
the moment it was asked (epoch s), when the load was done, and the page's own
Navigation and Paint Timing, as the Navigate trace has them.

    navi-timing-firefox.py <out.jsonl> site...
    navi-timing-firefox.py --bench bench.html
"""
import json, os, shutil, socket, subprocess, sys, tempfile, time

TIMING = """var n=performance.getEntriesByType('navigation')[0]||{};var p={};
performance.getEntriesByType('paint').forEach(function(e){p[e.name]=e.startTime;});
return JSON.stringify({url:location.href,origin:performance.timeOrigin,dns:[n.domainLookupStart,n.domainLookupEnd],
connect:[n.connectStart,n.secureConnectionStart,n.connectEnd],request:n.requestStart,response:[n.responseStart,n.responseEnd],
dom:[n.domInteractive,n.domContentLoadedEventEnd],load:n.loadEventEnd,paint:p,protocol:n.nextHopProtocol,size:n.transferSize,
early:(function(){var f=0;performance.getEntriesByType('paint').forEach(function(e){if(e.name=='first-contentful-paint')f=e.startTime;});return performance.getEntriesByType('resource').filter(function(r){return f&&r.responseEnd<=f+20;}).map(function(r){return [r.initiatorType,Math.round(r.startTime),Math.round(r.responseEnd),r.transferSize||0,r.nextHopProtocol||'',r.name.slice(0,90)];});})(),resources:performance.getEntriesByType('resource').length});"""


class Marionette:
    def __init__(self, port):
        for _ in range(100):
            try:
                self.s = socket.create_connection(("127.0.0.1", port))
                break
            except OSError:
                time.sleep(0.2)
        self.buf = b""
        self.read()  # the greeting
        self.n = 0

    def read(self):
        while b":" not in self.buf:
            self.buf += self.s.recv(65536)
        size, rest = self.buf.split(b":", 1)
        size = int(size)
        while len(rest) < size:
            rest += self.s.recv(65536)
        self.buf = rest[size:]
        return json.loads(rest[:size])

    def ask(self, name, params):
        self.n += 1
        body = json.dumps([0, self.n, name, params]).encode()
        self.s.sendall(str(len(body)).encode() + b":" + body)
        while True:
            m = self.read()
            if m[0] == 1 and m[1] == self.n:
                if m[2]:
                    raise RuntimeError(m[2])
                return m[3]


def main():
    out, sites = sys.argv[1], sys.argv[2:]
    profile = tempfile.mkdtemp(prefix="navi-ff-")
    port = 2829
    with open(os.path.join(profile, "user.js"), "w") as f:
        f.write(f'user_pref("marionette.port", {port});\n')
        f.write('user_pref("browser.shell.checkDefaultBrowser", false);\n')
        f.write('user_pref("datareporting.policy.dataSubmissionEnabled", false);\n')
        f.write('user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);\n')
    ff = subprocess.Popen(["firefox", "--headless", "--marionette", "--no-remote", "--profile", profile],
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        m = Marionette(port)
        m.ask("WebDriver:NewSession", {"capabilities": {"alwaysMatch": {"pageLoadStrategy": "none"}}})
        m.ask("WebDriver:Navigate", {"url": "about:blank"})
        if out == "--bench":
            # The benchmark page (sites[0], a file), its result in the title.
            m.ask("WebDriver:Navigate", {"url": "file://" + os.path.abspath(sites[0])})
            for _ in range(600):
                title = m.ask("WebDriver:GetTitle", {})["value"]
                if title.startswith("BENCH"):
                    break
                time.sleep(0.2)
            print("firefox", title)
            return
        with open(out, "w") as o:
            for visit in ("first", "again"):
                for site in sites:
                    asked = time.time()
                    error = None
                    try:
                        # Returns at once ("none"): the load is waited for here, 30 s at most,
                        # as the Navigate run waits for WebKit's load finished.
                        m.ask("WebDriver:Navigate", {"url": "https://" + site})
                        state = ""
                        # As the Navigate run: its timing is read 8 s after committing.
                        while time.time() - asked < 9:
                            got = m.ask("WebDriver:ExecuteScript",
                                        {"script": "return location.host + ' ' + document.readyState", "args": []})["value"]
                            host, _, state = got.partition(" ")
                            # The new page's, not the one before it still answering.
                            if host.endswith(site) and state == "complete":
                                break
                            state = ""
                            time.sleep(0.05)
                        if state != "complete":
                            time.sleep(max(0.0, 9 - (time.time() - asked)))
                    except RuntimeError as e:
                        error = str(e)
                    done = time.time()
                    try:
                        t = json.loads(m.ask("WebDriver:ExecuteScript", {"script": TIMING, "args": []})["value"])
                    except Exception as e:
                        t = {"error": str(e)}
                    o.write(json.dumps({"visit": visit, "site": site, "asked": asked, "done": done,
                                        "error": error, "timing": t}) + "\n")
                    o.flush()
                    time.sleep(1)
    finally:
        ff.terminate()
        try:
            ff.wait(10)
        except subprocess.TimeoutExpired:
            ff.kill()
        shutil.rmtree(profile, ignore_errors=True)


main()
