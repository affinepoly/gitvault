#!/usr/bin/env python3
"""Static server for the built app (web/dist) with the /api proxy to gitvault-server.

    npm run build && python3 web/dev_server.py [--port 5173] [--upstream http://127.0.0.1:8080]

Serves `web/dist` when it exists (the Vite build output), otherwise `web/`
(which then only works through `npm run dev`, since the sources need Vite).
`--root DIR` overrides the directory.

`/api/repositories/1` is forwarded as `/repositories/1` (GET, HEAD, POST, PUT,
PATCH and DELETE, with the request body), with the session cookie and CSRF
header of web sign-in (`/api/session`, `/api/login/oauth/authorize`, ...); the
client address goes along as `X-Client-IP`. `/avatars/*` (GET, HEAD) is forwarded
unchanged: on an IP or localhost base the API renders avatar URLs as
`{web base}/avatars/u/{id}`. Standard library only.

Git smart HTTP and Git LFS (`/{owner}/{repo}.git/info/refs`,
`.../git-upload-pack`, `.../git-receive-pack`, `.../info/lfs/...`, `.git`
optional; see `is_git_path`) are forwarded unchanged and streamed both ways:
request bodies (with a Content-Length or chunked, as git sends large pushes)
and responses are relayed in chunks, never held whole, and bodies are not
rewritten. These paths never fall back to index.html.

`--public-base URL` (repeatable, or `GITVAULT_PUBLIC_BASE`, comma-separated):
the origin(s) gitvault-server puts in absolute URLs (its GITVAULT_API_BASE and
GITVAULT_WEB_BASE). In proxied JSON/text bodies and in `Link` and `Location`
headers they are rewritten to the origin the browser used (its `Host` header),
so the app works through a port forward such as socat or `ssh -L` without
restarting the server. URLs of other schemes on the same authority
(`git://172.17.0.5:8137/dev/hello.git`, `ssh://git@172.17.0.5:8137/...`) get the
browser's host and port too (see `rewrite_origins`).

Single sign-on (gitvault-web-sso) steps the browser takes outside the app are forwarded
unchanged too (see `is_sso_path`): the form post that starts a sign-in
(`/orgs/{org}/saml/initiate`, `/enterprises/{id}/saml/initiate`, `.../oidc/initiate`), the
identity provider's post back (`.../saml/consume`, `/auth/oidc/callback`) and the SP metadata
(`.../saml/metadata`). Their redirects and HTML pages go to the browser as they are; the SSO
pages themselves (`/orgs/{org}/sso`) are app routes.

Static files are gzip-compressed when the client accepts it (compressed once
and kept in memory), hashed files under /assets/ are cached for a year,
index.html is always revalidated, and connections are kept alive.

The app uses browser-history routing with the legacy web paths
(`/dev/hello/pull/3`): a GET for a path that is not a file, not proxied and not
under /assets/, and that has no file extension or accepts text/html, is answered
with index.html (`Cache-Control: no-cache`), so deep links and reloads work.
"""
import argparse
import email.utils
import gzip
import http.client
import http.server
import os
import re
import threading
import urllib.error
import urllib.parse
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
DIST = os.path.join(HERE, "dist")
ROOT = DIST if os.path.isfile(os.path.join(DIST, "index.html")) else HERE
# Cookie, Scoped-CSRF-Token and Sec-Fetch-Site carry the browser session and its CSRF checks
# (web sign-in); Set-Cookie answers pass back unchanged.
FORWARD_REQ = ("Authorization", "Accept", "If-None-Match", "Content-Type", "X-GitVault-Api-Version",
               "Cookie", "Scoped-CSRF-Token", "Sec-Fetch-Site", "User-Agent")
PROXIED = ("/api/", "/avatars/")
DROP_RESP = {"transfer-encoding", "connection", "content-encoding", "content-length", "server", "date"}
MAX_BODY = 64 * 1024 * 1024  # request bodies forwarded to the API
COMPRESSIBLE = {".js", ".css", ".html", ".svg", ".json", ".map", ".txt", ".webmanifest"}
REWRITE_HEADERS = {"link", "location"}
SAFE_HOST = re.compile(r"^[A-Za-z0-9.-]+(:[0-9]{1,5})?$|^\[[0-9A-Fa-f:.]+\](:[0-9]{1,5})?$")
GIT_PATH = re.compile(
    r"^/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/(?:info/refs|git-upload-pack|git-receive-pack|info/lfs(?:/[^?#]*)?)$")
GIT_FORWARD_REQ = ("Authorization", "Accept", "Accept-Encoding", "Content-Type", "Content-Encoding",
                   "Git-Protocol", "User-Agent")
SSO_PATH = re.compile(
    r"^/(?:(?:orgs|enterprises)/[^/?#]+/(?:saml/(?:initiate|consume|metadata)|oidc/initiate)|auth/oidc/callback)$")
HOP_BY_HOP = {"connection", "keep-alive", "transfer-encoding", "te", "trailer", "upgrade",
              "proxy-authorization", "proxy-authenticate", "content-length"}
GIT_TIMEOUT = 600  # seconds without progress before a git request is given up
GIT_CHUNK = 64 * 1024
_gz_cache = {}  # (path, mtime_ns, size) -> gzip bytes
_gz_lock = threading.Lock()


# git://, ssh:// (optionally with a user) and scp-style `git@host:port:path` prefixes.
OTHER_SCHEMES = r"(?:(?:git|ssh|git\+ssh|ssh\+git)://(?:[A-Za-z0-9._~%-]+@)?|(?<![A-Za-z0-9._~%/@-])[A-Za-z0-9._-]+@)"


def origin_patterns(bases):
    """Regex source matching any public base origin, and one for the same authorities under
    git:// and ssh:// (capturing the scheme and user part). Longest first, and never followed by
    more port digits, so "http://h:8137" is not cut out of "http://h:81370"."""
    bases = sorted({origin_of(b.strip()) for b in bases if b.strip()}, key=len, reverse=True)
    if not bases:
        return "(?!)", "(?!)"
    http_pat = "(?:%s)(?![0-9])" % "|".join(re.escape(b) for b in bases)
    hosts = sorted({b.split("://", 1)[1] for b in bases}, key=len, reverse=True)
    other_pat = "(%s)(?:%s)(?![0-9])" % (OTHER_SCHEMES, "|".join(re.escape(h) for h in hosts))
    return http_pat, other_pat


def rewrite_origins(text, bases, origin):
    """Rewrite the public origins in `text` to the browser's `origin` (str in, str out).

    >>> b = ["http://172.17.0.5:8137"]
    >>> rewrite_origins('{"html_url":"http://172.17.0.5:8137/dev/hello"}', b, "http://127.0.0.1:9137")
    '{"html_url":"http://127.0.0.1:9137/dev/hello"}'
    >>> rewrite_origins('"git_url":"git://172.17.0.5:8137/dev/hello.git"', b, "http://127.0.0.1:9137")
    '"git_url":"git://127.0.0.1:9137/dev/hello.git"'
    >>> rewrite_origins('ssh://git@172.17.0.5:8137/dev/hello.git', b, "http://127.0.0.1:9137")
    'ssh://git@127.0.0.1:9137/dev/hello.git'
    >>> rewrite_origins('"ssh_url":"git@172.17.0.5:8137:dev/hello.git"', b, "http://127.0.0.1:9137")
    '"ssh_url":"git@127.0.0.1:9137:dev/hello.git"'
    >>> rewrite_origins('git://172.17.0.5:81370/x http://172.17.0.5:81370/x git://172.17.0.6:8137/x', b, "http://h:1")
    'git://172.17.0.5:81370/x http://172.17.0.5:81370/x git://172.17.0.6:8137/x'
    """
    http_pat, other_pat = origin_patterns(bases)
    authority = origin.split("://", 1)[1]
    text = re.sub(http_pat, lambda m: origin, text)
    return re.sub(other_pat, lambda m: m.group(1) + authority, text)


def is_git_path(path):
    """Whether `path` (query allowed) is git smart HTTP or Git LFS, forwarded to the backend.

    >>> is_git_path("/dev/hello.git/info/refs?service=git-upload-pack")
    True
    >>> is_git_path("/dev/hello/git-receive-pack")
    True
    >>> is_git_path("/dev/hello.git/info/lfs/objects/batch")
    True
    >>> is_git_path("/dev/hello/pull/3")
    False
    >>> is_git_path("/dev/hello/info/refs/x")
    False
    >>> is_git_path("/api/info/refs")
    False
    """
    path = path.split("?", 1)[0].split("#", 1)[0]
    return bool(GIT_PATH.match(path)) and not path.startswith(PROXIED)


def is_sso_path(path):
    """Whether `path` (query allowed) is a single sign-on step forwarded unchanged to the backend.

    >>> is_sso_path("/orgs/acme/saml/consume")
    True
    >>> is_sso_path("/enterprises/7/oidc/initiate")
    True
    >>> is_sso_path("/auth/oidc/callback?x=1")
    True
    >>> is_sso_path("/orgs/acme/saml/metadata")
    True
    >>> is_sso_path("/orgs/acme/sso")
    False
    >>> is_sso_path("/orgs/acme/saml/recover")
    False
    >>> is_sso_path("/orgs/a/b/saml/consume")
    False
    """
    return bool(SSO_PATH.match(path.split("?", 1)[0].split("#", 1)[0]))


def read_chunked(rfile):
    r"""Yields the data of a chunked request body from `rfile`.

    >>> import io
    >>> b"".join(read_chunked(io.BytesIO(b"3\r\nabc\r\n2;x=1\r\nde\r\n0\r\n\r\n")))
    b'abcde'
    """
    while True:
        line = rfile.readline(1024)
        if not line:
            raise ValueError("truncated chunked body")
        size = int(line.split(b";", 1)[0].strip(), 16)
        if size == 0:
            while rfile.readline(1024) not in (b"\r\n", b"\n", b""):
                pass  # trailers
            return
        while size:
            data = rfile.read(min(size, GIT_CHUNK))
            if not data:
                raise ValueError("truncated chunked body")
            size -= len(data)
            yield data
        rfile.readline(4)


def read_exact(rfile, length):
    """Yields `length` bytes of `rfile` in chunks.

    >>> import io
    >>> list(read_exact(io.BytesIO(b"abcdef"), 4))
    [b'abcd']
    """
    while length:
        data = rfile.read(min(length, GIT_CHUNK))
        if not data:
            raise ValueError("truncated body")
        length -= len(data)
        yield data


def spa_fallback(path, accept, is_file):
    """Whether a GET for `path` should get index.html (an app route, not a file).

    >>> spa_fallback("/dev/hello/pull/3", "*/*", False)
    True
    >>> spa_fallback("/dev/hello/blob/main/README.md", "text/html,*/*", False)
    True
    >>> spa_fallback("/missing.js", "*/*", False)
    False
    >>> spa_fallback("/assets/app-1.js", "text/html", False)
    False
    >>> spa_fallback("/api/user", "text/html", False)
    False
    >>> spa_fallback("/favicon.svg", "*/*", True)
    False
    >>> spa_fallback("/dev/hello.git/info/refs", "text/html", False)
    False
    """
    path = path.split("?", 1)[0].split("#", 1)[0]
    if is_file or path.startswith(PROXIED) or path.startswith("/assets/") or is_git_path(path) or is_sso_path(path):
        return False
    last = path.rsplit("/", 1)[-1]
    return "." not in last or "text/html" in (accept or "")


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    """Hands 3xx answers to the browser instead of following them, as a real reverse proxy does.

    The API answers a renamed repository's old name with 301 to the repository's new location;
    following it here would turn that into a 200 for the old name.
    """

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


_opener = urllib.request.build_opener(_NoRedirect)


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
    public_bases = ()  # origins such as "http://172.17.0.5:8137"
    base_re = re.compile(r"(?!)")  # matches a public base not followed by more port digits
    base_re_bytes = re.compile(rb"(?!)")
    other_re_bytes = re.compile(rb"(?!)")  # git:// and ssh:// URLs on a public base's authority
    protocol_version = "HTTP/1.1"  # keep-alive; every response sets Content-Length

    def __init__(self, *a, **kw):
        super().__init__(*a, directory=self.root, **kw)

    def route_to_index(self):
        """App routes (see spa_fallback) are served as /index.html."""
        fs = self.translate_path(self.path)
        exists = os.path.isfile(fs) or os.path.isfile(os.path.join(fs, "index.html"))
        if spa_fallback(self.path, self.headers.get("Accept", ""), exists):
            self.path = "/index.html"

    def do_GET(self):
        if is_git_path(self.path):
            return self.proxy_git()
        if self.path.startswith(PROXIED) or is_sso_path(self.path):
            return self.proxy()
        self.route_to_index()
        if self.serve_static():
            return
        return super().do_GET()

    def end_headers(self):
        # Caching for responses produced by SimpleHTTPRequestHandler itself.
        if not self.path.startswith(PROXIED) and not is_sso_path(self.path) and not getattr(self, "_cache_sent", False):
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
        if is_git_path(self.path):
            return self.proxy_git()
        if self.path.startswith(PROXIED):
            return self.proxy()
        self.route_to_index()
        return super().do_HEAD()

    def _write(self):
        if is_git_path(self.path):
            return self.proxy_git()
        if self.path.startswith("/api/") or is_sso_path(self.path):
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
        # The browser's address, for sign-in limits (gitvault-server reads it only with
        # GITVAULT_TRUST_CLIENT_IP_HEADER=true); a client-sent value is never forwarded.
        req.add_header("X-Client-IP", self.client_address[0])
        try:
            resp = _opener.open(req, timeout=30)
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
        origin = self.browser_origin()
        ctype = (resp.headers.get("Content-Type") or "").lower()
        if origin and ("json" in ctype or ctype.startswith("text/")):
            body = self.base_re_bytes.sub(origin.encode(), body)
            authority = origin.split("://", 1)[1].encode()
            body = self.other_re_bytes.sub(lambda m: m.group(1) + authority, body)
        self.send_response(resp.status if hasattr(resp, "status") else resp.code)
        for k, v in resp.headers.items():
            if k.lower() in DROP_RESP:
                continue
            if origin and k.lower() in REWRITE_HEADERS:
                v = self.base_re.sub(origin, v)
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)


    def proxy_git(self):
        """Forwards a git or LFS request unchanged, streaming both bodies."""
        self._cache_sent = True  # the backend sets its own caching headers
        up = urllib.parse.urlsplit(self.upstream)
        conn_cls = http.client.HTTPSConnection if up.scheme == "https" else http.client.HTTPConnection
        conn = conn_cls(up.hostname, up.port, timeout=GIT_TIMEOUT)
        headers = {h: self.headers[h] for h in GIT_FORWARD_REQ if self.headers.get(h)}
        chunked = "chunked" in (self.headers.get("Transfer-Encoding") or "").lower()
        length = self.headers.get("Content-Length")
        body = None
        if chunked:
            body = read_chunked(self.rfile)
        elif length:
            if not length.isdigit():
                self.send_error(400)
                return
            headers["Content-Length"] = length
            body = read_exact(self.rfile, int(length))
        try:
            conn.request(self.command, self.path, body=body, headers=headers, encode_chunked=chunked)
            resp = conn.getresponse()
        except (OSError, ValueError, http.client.HTTPException) as e:
            conn.close()
            self.close_connection = True
            msg = ("Dev proxy could not reach %s: %s\n" % (self.upstream, e)).encode()
            self.send_response(502)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Content-Length", str(len(msg)))
            self.end_headers()
            self.wfile.write(msg)
            return
        try:
            self.send_response(resp.status)
            for k, v in resp.getheaders():
                if k.lower() not in HOP_BY_HOP and k.lower() not in ("server", "date"):
                    self.send_header(k, v)
            no_body = self.command == "HEAD" or resp.status in (204, 304)
            known = resp.getheader("Content-Length")
            if no_body:
                self.send_header("Content-Length", known or "0")
            elif known is not None:
                self.send_header("Content-Length", known)
            else:
                self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            if no_body:
                return
            while True:
                data = resp.read1(GIT_CHUNK)
                if not data:
                    break
                if known is None:
                    self.wfile.write(b"%x\r\n%s\r\n" % (len(data), data))
                else:
                    self.wfile.write(data)
            if known is None:
                self.wfile.write(b"0\r\n\r\n")
        except (OSError, http.client.HTTPException):
            self.close_connection = True
        finally:
            conn.close()

    def browser_origin(self):
        """The origin the browser used, when it differs from a public base; else None."""
        host = self.headers.get("Host", "")
        if not self.public_bases or not SAFE_HOST.match(host):
            return None
        proto = self.headers.get("X-Forwarded-Proto", "http").lower()
        origin = ("https" if proto == "https" else "http") + "://" + host
        return None if origin in self.public_bases else origin


def origin_of(url):
    """`http://h:1/api` -> `http://h:1`."""
    scheme, _, rest = url.partition("://")
    return scheme + "://" + rest.split("/", 1)[0] if rest else url.rstrip("/")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--port", type=int, default=5173)
    p.add_argument("--host", default="127.0.0.1")
    p.add_argument("--upstream", default=os.environ.get("GITVAULT_UPSTREAM", "http://127.0.0.1:8080"))
    p.add_argument("--root", default=ROOT, help="directory to serve (default: dist/ if built)")
    p.add_argument("--public-base", action="append", default=[],
                   help="origin gitvault-server renders in absolute URLs; rewritten to the browser's origin")
    a = p.parse_args()
    Handler.root = os.path.abspath(a.root)
    Handler.upstream = a.upstream.rstrip("/")
    bases = a.public_base + [b for b in os.environ.get("GITVAULT_PUBLIC_BASE", "").split(",") if b]
    # Longest first, so "http://h:8137" is not cut out of "http://h:81370".
    Handler.public_bases = tuple(sorted({origin_of(b.strip()) for b in bases}, key=len, reverse=True))
    if Handler.public_bases:
        http_pat, other_pat = origin_patterns(Handler.public_bases)
        Handler.base_re = re.compile(http_pat)
        Handler.base_re_bytes = re.compile(http_pat.encode())
        Handler.other_re_bytes = re.compile(other_pat.encode())
    srv = http.server.ThreadingHTTPServer((a.host, a.port), Handler)
    print(f"GitVault web on http://{a.host}:{a.port}  serving {Handler.root}  (proxy /api, /avatars, git and LFS -> {Handler.upstream})")
    if Handler.root != DIST:
        print("note: dist/ not built; run `npm run build` (or use `npm run dev`)")
    srv.serve_forever()


if __name__ == "__main__":
    main()
