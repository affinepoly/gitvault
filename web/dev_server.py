#!/usr/bin/env python3
"""Static server for the built app (web/dist) with the /api proxy to gitvault-server.

    npm run build && python3 web/dev_server.py [--port 5173] [--upstream http://127.0.0.1:8080]

Serves `web/dist` when it exists (the Vite build output), otherwise `web/`
(which then only works through `npm run dev`, since the sources need Vite).
`--root DIR` overrides the directory.

`/api/repositories/1` is forwarded as `/repositories/1` (GET, HEAD, POST, PUT,
PATCH and DELETE, with the request body). `/avatars/*` (GET, HEAD) is forwarded
unchanged: on an IP or localhost base the API renders avatar URLs as
`{web base}/avatars/u/{id}`. Standard library only.

Static files are gzip-compressed when the client accepts it (compressed once
and kept in memory), hashed files under /assets/ are cached for a year,
index.html is always revalidated, and connections are kept alive.
"""
import argparse
import email.utils
import gzip
import http.server
import os
import threading
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
DIST = os.path.join(HERE, "dist")
ROOT = DIST if os.path.isfile(os.path.join(DIST, "index.html")) else HERE
FORWARD_REQ = ("Authorization", "Accept", "If-None-Match", "Content-Type", "X-GitVault-Api-Version")
PROXIED = ("/api/", "/avatars/")
DROP_RESP = {"transfer-encoding", "connection", "content-encoding", "content-length"}
MAX_BODY = 64 * 1024 * 1024  # request bodies forwarded to the API
COMPRESSIBLE = {".js", ".css", ".html", ".svg", ".json", ".map", ".txt", ".webmanifest"}
_gz_cache = {}  # (path, mtime_ns, size) -> gzip bytes
_gz_lock = threading.Lock()


def _gzipped(path, st):
    key = (path, st.st_mtime_ns, st.st_size)
    with _gz_lock:
        hit = _gz_cache.get(key)
    if hit is None:
        with open(path, "rb") as f:
            hit = gzip.compress(f.read(), compresslevel=6)
        with _gz_lock:
            _gz_cache[key] = hit
    return hit


class Handler(http.server.SimpleHTTPRequestHandler):
    upstream = "http://127.0.0.1:8080"
    root = ROOT
    protocol_version = "HTTP/1.1"  # keep-alive; every response sets Content-Length

    def __init__(self, *a, **kw):
        super().__init__(*a, directory=self.root, **kw)

    def do_GET(self):
        if self.path.startswith(PROXIED):
            return self.proxy()
        if self.serve_static():
            return
        return super().do_GET()

    def end_headers(self):
        # Caching for responses produced by SimpleHTTPRequestHandler itself.
        if not self.path.startswith(PROXIED) and not getattr(self, "_cache_sent", False):
            self.send_header("Cache-Control", self.cache_policy())
        super().end_headers()

    def cache_policy(self):
        path = self.path.split("?", 1)[0]
        if path.startswith("/assets/"):
            return "public, max-age=31536000, immutable"  # file names carry a content hash
        return "no-cache"

    def serve_static(self):
        """Serve a compressible file gzip-encoded; False lets the default handler run."""
        if "gzip" not in self.headers.get("Accept-Encoding", ""):
            return False
        path = self.translate_path(self.path)
        if os.path.isdir(path):
            path = os.path.join(path, "index.html")
        if os.path.splitext(path)[1].lower() not in COMPRESSIBLE or not os.path.isfile(path):
            return False
        st = os.stat(path)
        etag = '"%x-%x"' % (st.st_mtime_ns, st.st_size)
        if self.headers.get("If-None-Match") == etag:
            self.send_response(304)
            self.send_header("ETag", etag)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return True
        body = _gzipped(path, st)
        self.send_response(200)
        self.send_header("Content-Type", self.guess_type(path))
        self.send_header("Content-Encoding", "gzip")
        self.send_header("Vary", "Accept-Encoding")
        self.send_header("ETag", etag)
        self.send_header("Last-Modified", email.utils.formatdate(st.st_mtime, usegmt=True))
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
        return True

    def do_HEAD(self):
        if self.path.startswith(PROXIED):
            return self.proxy()
        return super().do_HEAD()

    def _write(self):
        if self.path.startswith("/api/"):
            return self.proxy()
        self.send_error(405)

    do_POST = do_PUT = do_PATCH = do_DELETE = _write

    def proxy(self):
        path = self.path[len("/api"):] if self.path.startswith("/api/") else self.path
        url = self.upstream + path
        length = int(self.headers.get("Content-Length") or 0)
        if length > MAX_BODY:
            self.send_error(413)
            return
        data = self.rfile.read(length) if length else None
        req = urllib.request.Request(url, data=data, method=self.command)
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
    print(f"GitVault web on http://{a.host}:{a.port}  serving {Handler.root}  (proxy /api, /avatars -> {Handler.upstream})")
    if Handler.root != DIST:
        print("note: dist/ not built; run `npm run build` (or use `npm run dev`)")
    srv.serve_forever()


if __name__ == "__main__":
    main()
