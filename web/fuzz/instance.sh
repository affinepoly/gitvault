#!/usr/bin/env bash
# Start / stop an isolated GitVault instance for the UI fuzzer (see README.md).
#
#   web/fuzz/instance.sh start <run>   # fresh repos dir + seed token per run
#   web/fuzz/instance.sh stop
#
# Env: FUZZ_OUT (default /work/.build-cache/uifuzz), FUZZ_SERVER_BIN, FUZZ_API_PORT (8095),
# FUZZ_WEB_PORT (8196), FUZZ_DIST (default web/dist). The token is written to
# $FUZZ_OUT/token-<run> (mode 600) and never printed. Never point this at the shared dev ports.
set -euo pipefail
OUT="${FUZZ_OUT:-/work/.build-cache/uifuzz}"
BIN="${FUZZ_SERVER_BIN:-/work/.build-cache/run/gitvault-server.bin}"
API_PORT="${FUZZ_API_PORT:-8095}"
WEB_PORT="${FUZZ_WEB_PORT:-8196}"
WEB_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST="${FUZZ_DIST:-$WEB_DIR/dist}"
mkdir -p "$OUT"

stop() {
  for f in "$OUT/server.pid" "$OUT/web.pid"; do
    if [[ -f "$f" ]]; then
      kill "$(cat "$f")" 2>/dev/null || true
      rm -f "$f"
    fi
  done
}

case "${1:-}" in
  start)
    run="${2:?run id}"
    stop
    repos="$OUT/repos-$run"
    token="$OUT/token-$run"
    rm -rf "$repos"
    rm -f "$token"
    mkdir -p "$repos"
    (
      cd "$WEB_DIR/.."
      export GITVAULT_BIND="127.0.0.1:$API_PORT"
      export GITVAULT_API_BASE="http://127.0.0.1:$WEB_PORT/api"
      export GITVAULT_WEB_BASE="http://127.0.0.1:$WEB_PORT"
      export GITVAULT_GIT_ROOT="$repos"
      export GITVAULT_DEV_SEED_TOKEN_FILE="$token"
      export GITVAULT_ALLOW_EPHEMERAL_WRITES=1
      nohup "$BIN" >"$OUT/server-$run.log" 2>&1 &
      echo $! >"$OUT/server.pid"
    )
    nohup python3 "$WEB_DIR/dev_server.py" --host 127.0.0.1 --port "$WEB_PORT" \
      --upstream "http://127.0.0.1:$API_PORT" --root "$DIST" \
      --public-base "http://127.0.0.1:$WEB_PORT" >"$OUT/web-$run.log" 2>&1 &
    echo $! >"$OUT/web.pid"
    for _ in $(seq 1 150); do
      if [[ -s "$token" ]] && curl -fs -o /dev/null "http://127.0.0.1:$WEB_PORT/" \
        && curl -s -o /dev/null "http://127.0.0.1:$API_PORT/"; then
        break
      fi
      sleep 0.2
    done
    chmod 600 "$token" 2>/dev/null || true
    [[ -s "$token" ]] || { echo "server did not write the token; see $OUT/server-$run.log" >&2; exit 1; }
    echo "instance $run up: http://127.0.0.1:$WEB_PORT (token file $token)"
    ;;
  stop) stop ;;
  *) echo "usage: $0 start <run> | stop" >&2; exit 2 ;;
esac
