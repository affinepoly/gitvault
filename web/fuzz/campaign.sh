#!/usr/bin/env bash
# A full fuzz campaign: each mode on a fresh isolated instance, then one merged report.
#
#   web/fuzz/campaign.sh [tag]
#
# Env: SEEDS_<MODE> (seed ranges), STEPS (default 30), MIN_BUDGET (replays per failure, default 12),
# plus everything instance.sh and run.ts read. Output: $FUZZ_OUT/<tag>-<mode>/ and $FUZZ_OUT/<tag>-merged/.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
WEB="$(cd "$HERE/.." && pwd)"
OUT="${FUZZ_OUT:-/work/.build-cache/uifuzz}"
TAG="${1:-c$(date +%m%d%H%M)}"
STEPS="${STEPS:-30}"
MIN_BUDGET="${MIN_BUDGET:-12}"
declare -A SEEDS=(
  [monkey]="${SEEDS_MONKEY:-1-60}"
  [input]="${SEEDS_INPUT:-1-50}"
  [url]="${SEEDS_URL:-1-60}"
  [api]="${SEEDS_API:-1-60}"
  [danger]="${SEEDS_DANGER:-1-8}"
)
MODES="${MODES:-monkey input url api danger}"
trap '"$HERE/instance.sh" stop' EXIT
dirs=()
for mode in $MODES; do
  run="$TAG-$mode"
  "$HERE/instance.sh" start "$run"
  (cd "$WEB" && FUZZ_TOKEN_FILE="$OUT/token-$run" node fuzz/run.ts --modes "$mode" --seeds "${SEEDS[$mode]}" \
    --steps "$STEPS" --min-budget "$MIN_BUDGET" --out "$OUT/$run") 2>&1 | tee "$OUT/$run.log" | grep -vE '^        [0-9]+\.' || true
  "$HERE/instance.sh" stop
  dirs+=("$OUT/$run")
done
(cd "$WEB" && node fuzz/run.ts --out "$OUT/$TAG-merged" --merge "${dirs[@]}")
