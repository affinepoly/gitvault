#!/usr/bin/env python3
"""Static server for the built app (web/dist) with the /api proxy to gitvault-server.

    npm run build && python3 web/dev_server.py [--port 5173] [--upstream http://127.0.0.1:8080]

Serves `web/dist` when it exists (the Vite build output), otherwise `web/`
(which then only works through `npm run dev`, since the sources need Vite).
`--root DIR` overrides the directory.

`/api/repositories/1` is forwarded as `/repositories/1`. Standard library only.
"""
import argparse
import http.server
import os
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
DIST = os.path.join(HERE, "dist")
ROOT = DIST if os.path.isfile(os.path.join(DIST, "index.html")) else HERE
FORWARD_REQ = ("Authorization", "Accept", "If-None-Match", "Content-Type", "X-GitVault-Api-Version")
DROP_RESP = {"transfer-encoding", "connection", "content-encoding", "content-length"}


class Handler(http.server.SimpleHTTPRequestHandler):
    upstream = "http://127.0.0.1:8080"
    root = ROOT

    def __init__(self, *a, **kw):
        super().__init__(*a, directory=self.root, **kw)

    def do_GET(self):
        if self.path.startswith("/api/"):
            return self.proxy()
        return super().do_GET()

    def do_HEAD(self):
        if self.path.startswith("/api/"):
            return self.proxy()
        return super().do_HEAD()

    def proxy(self):
        url = self.upstream + self.path[len("/api"):]
        req = urllib.request.Request(url, method=self.command)
        for h in FORWARD_REQ:
            if self.headers.get(h):
                req.add_header(h, self.headers[h])
        try:
            resp = urllib.request.urlopen(req, timeout=30)
        except urllib.error.HTTPError as e:
            resp = e
        except (urllib.error.URLError, OSError) as e:
            body = ('{"message":"Dev proxy could not reach %s: %s","status":"502"}'
                    % (self.upstream, str(e).replace('"', "'"))).encode()
            self.send_response(502)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        body = resp.read()
        self.send_response(resp.status if hasattr(resp, "status") else resp.code)
        for k, v in resp.headers.items():
            if k.lower() not in DROP_RESP:
                self.send_header(k, v)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--port", type=int, default=5173)
    p.add_argument("--host", default="127.0.0.1")
    p.add_argument("--upstream", default=os.environ.get("GITVAULT_UPSTREAM", "http://127.0.0.1:8080"))
    p.add_argument("--root", default=ROOT, help="directory to serve (default: dist/ if built)")
    a = p.parse_args()
    Handler.root = os.path.abspath(a.root)
    Handler.upstream = a.upstream.rstrip("/")
    srv = http.server.ThreadingHTTPServer((a.host, a.port), Handler)
    print(f"GitVault web on http://{a.host}:{a.port}  serving {Handler.root}  (proxy /api -> {Handler.upstream})")
    if Handler.root != DIST:
        print("note: dist/ not built; run `npm run build` (or use `npm run dev`)")
    srv.serve_forever()


if __name__ == "__main__":
    main()
