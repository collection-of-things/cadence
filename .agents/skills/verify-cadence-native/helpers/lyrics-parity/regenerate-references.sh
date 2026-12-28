#!/bin/bash
# Regenerates Electron reference runs and checked-in native regression fixtures.
# Usage: [SIZE=1280x800] [MODES="panel now"] [FIXCASES="word-normal ..."] ./regenerate-references.sh
set -e
ROOT=$(cd "$(dirname "$0")/../../../../.." && pwd)
H="$ROOT/.agents/skills/verify-cadence-native/helpers/lyrics-parity"
FIX="$ROOT/native/app/tests/fixtures/lyrics-parity"
SIZE=${SIZE:-1280x800}
MODES=${MODES:-"panel now"}
FIXCASES=${FIXCASES:-"word-normal"}
mkdir -p "$FIX"
for c in $FIXCASES; do
  for m in $MODES; do
    "$H/run_pair.sh" "$c" "$m" "$SIZE" none
    node "$H/make-fixture.cjs" "$c" "$m" "$SIZE" "$FIX/$c-$m.json"
  done
done
