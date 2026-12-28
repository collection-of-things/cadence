#!/bin/bash
# Usage: run_pair.sh <case> <panel|now> <WxH> [frames|none|all]
set -eo pipefail
ROOT=$(cd "$(dirname "$0")/../../../../.." && pwd)
H=$ROOT/.agents/skills/verify-cadence-native/helpers/lyrics-parity
CASE=$1; MODE=$2; SIZE=$3; FRAMES=${4:-none}
OUT=${PARITY_ROOT:-$ROOT/verify-runs/native/sing-lyrics/parity-out}
mkdir -p "$OUT/traces"
TRACE="$OUT/traces/$CASE.json"
[ -f "$TRACE" ] || node "$H/make-trace.cjs" "$CASE" "$TRACE"
EOUT="$OUT/electron-$CASE-$MODE-$SIZE"
NOUT="$OUT/native-$CASE-$MODE-$SIZE"
if [[ "$FRAMES" == all ]]; then
  FRAMES=$(node -e 'console.log(require(process.argv[1]).frames.map((_,i)=>i).join(","))' "$TRACE")
fi
unset ELECTRON_RUN_AS_NODE
export CADENCE_MOCK_URL=${CADENCE_MOCK_URL:-http://cadence-ui.localhost/?cadence_mock=demo}
timeout 300 "$ROOT/apps/desktop/node_modules/electron/dist/Electron.app/Contents/MacOS/Electron" "$H/run-electron.cjs" "$CASE" "$MODE" "$SIZE" "$EOUT" "$FRAMES"
(cd "$ROOT/native" && PARITY_TRACE="$TRACE" PARITY_OUT="$NOUT" PARITY_MODE="$MODE" PARITY_SIZE="$SIZE" PARITY_FRAMES="$FRAMES" CARGO_INCREMENTAL=0 cargo test --release -p cadence-native --no-default-features --features mock capture_parity_case -- --ignored --nocapture)
