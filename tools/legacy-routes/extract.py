#!/usr/bin/env python3
"""Extract Sinatra route definitions from the legacy Ruby API (static scan, never runs Ruby).

Usage: python3 tools/legacy-routes/extract.py /work/decoded > tools/legacy-routes/legacy_routes.tsv

Scans every *.rb under <root>/app/api and emits one TSV row per (verb, pattern):
    VERB<TAB>KIND<TAB>PATTERN<TAB>SOURCE
KIND is `path` (Sinatra string pattern, verbatim) or `regex` (%r body verbatim,
followed by `/flags` only if the literal had trailing flags, e.g. `foo.*/i`).

Recognised forms (one statement per line, at any indentation):
    get "/a", "/b", opts... do        (get post put patch delete head options)
    get %r{/a/(\\d+)}, opts... do
    verbs :patch, :post, "/a", opts... do      (Api::App.verbs helper)
    route "GET", :put, "/a", opts... do        (Sinatra / MultiRoute style)
Skipped: comment lines, =begin/=end blocks, heredoc bodies, and patterns with
`#{}` interpolation (programmatic routes; reported on stderr).
"""
import os
import re
import sys

VERBS = ("get", "post", "put", "patch", "delete", "head", "options")
STMT_RE = re.compile(r"^\s*(get|post|put|patch|delete|head|options|verbs|route)\s+(?=[\"'%:])")
HEREDOC_RE = re.compile(r"<<[~-]?([\"'`]?)([A-Z_][A-Z0-9_]*)\1")
SYM_RE = re.compile(r":([a-z_]+)\b")
COMMA_RE = re.compile(r"\s*,\s*")
PAIRS = {"{": "}", "(": ")", "[": "]", "<": ">"}


def parse_literal(s, i):
    """Parse one Ruby literal at s[i]. Returns (kind, text, interpolated, end) or None."""
    c = s[i] if i < len(s) else ""
    if c in ("\"", "'"):
        j, interp = i + 1, False
        while j < len(s) and s[j] != c:
            if s[j] == "\\":
                j += 1
            elif c == '"' and s.startswith("#{", j):
                interp = True
            j += 1
        return None if j >= len(s) else ("str", s[i + 1:j], interp, j + 1)
    if s.startswith("%r", i) and i + 2 < len(s):
        open_ = s[i + 2]
        close = PAIRS.get(open_, open_)
        j, depth = i + 3, 1
        while j < len(s):
            if s[j] == "\\":
                j += 2
                continue
            if s[j] == close:
                depth -= 1
                if depth == 0:
                    break
            elif s[j] == open_:  # only reachable for bracket-style delimiters
                depth += 1
            j += 1
        if j >= len(s):
            return None
        body, j = s[i + 3:j], j + 1
        flags = re.match(r"[imxounse]*", s[j:]).group(0)
        return "regex", body + ("/" + flags if flags else ""), "#{" in body, j + len(flags)
    m = SYM_RE.match(s, i)
    return ("sym", m.group(1), False, m.end()) if m else None


def parse_args(s, i):
    """Parse a comma-separated run of leading literals; stop at the first non-literal."""
    out = []
    while (lit := parse_literal(s, i)) is not None:
        out.append(lit[:3])
        m = COMMA_RE.match(s, lit[3])
        if not m:
            break
        i = m.end()
    return out


def routes_in_line(line):
    """Return (rows, problem) where rows is [(VERB, KIND, PATTERN)]."""
    m = STMT_RE.match(line)
    if not m:
        return [], None
    stmt, args = m.group(1), parse_args(line, m.end())
    if stmt in VERBS:
        verbs, pats = [stmt], args
    else:  # verbs / route: leading verb symbols or verb strings, then patterns
        k = 0
        while k < len(args) and args[k][0] != "regex" and args[k][1].lower() in VERBS:
            k += 1
        verbs, pats = [a[1] for a in args[:k]], args[k:]
    if not verbs or not pats or any(p[0] == "sym" for p in pats):
        return [], "unparsed"
    if any(p[2] for p in pats):
        return [], "interpolated"
    kinds = {"str": "path", "regex": "regex"}
    return [(v.upper(), kinds[p[0]], p[1]) for v in verbs for p in pats], None


def scan_file(path, rel):
    rows, heredoc, in_doc = [], None, False
    with open(path, encoding="utf-8", errors="replace") as f:
        for n, line in enumerate(f, 1):
            line = line.rstrip("\n")
            if heredoc:
                if line.strip() == heredoc:
                    heredoc = None
                continue
            if in_doc or line.startswith("=begin"):
                in_doc = not line.startswith("=end")
                continue
            if line.lstrip().startswith("#"):
                continue
            found, problem = routes_in_line(line)
            rows += [r + (f"{rel}:{n}",) for r in found]
            if problem:
                print(f"warning: {problem} route at {rel}:{n}: {line.strip()}", file=sys.stderr)
            h = HEREDOC_RE.search(line)
            if h and not found:
                heredoc = h.group(2)
    return rows


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    root = sys.argv[1]
    files = []
    for d, _, names in os.walk(os.path.join(root, "app", "api")):
        files += [os.path.join(d, x) for x in names if x.endswith(".rb")]
    print("#VERB\tKIND\tPATTERN\tSOURCE")
    for rel in sorted(os.path.relpath(p, root).replace(os.sep, "/") for p in files):
        for row in scan_file(os.path.join(root, rel), rel):
            print("\t".join(row))


if __name__ == "__main__":
    main()
