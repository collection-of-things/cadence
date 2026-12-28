#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
base=$(cd ../../../../.. && pwd)/verify-runs/native/sing-lyrics
mkdir -p "$base"
if [[ -n ${RESUME:-} ]]; then
  [[ "$RESUME" =~ ^matrix\.[[:alnum:]]+$ && -d "$base/$RESUME/traces" ]] || exit 2
  PARITY_ROOT="$base/$RESUME"
else
  PARITY_ROOT=$(mktemp -d "$base/matrix.XXXXXX")
fi
export PARITY_ROOT
echo "$PARITY_ROOT"
export CARGO_INCREMENTAL=0 CADENCE_SILENT=1
check_disk() {
  df -h /
  if (( $(df -k / | awk 'END {print $4}') < 6291456 )); then
    echo 'Stopping below 6 GiB free' >&2
    exit 1
  fi
}
cleanup() {
  find "$PARITY_ROOT" -mindepth 2 -name '*.png' -delete
}
trap cleanup EXIT
cases=$(node -p "require('./trace.cjs').CASES.join(' ')")
for case_name in ${CASES:-$cases}; do
  for mode in ${MODES:-panel now}; do
    for size in ${SIZES:-1280x800 720x480 1920x1200}; do
      check_disk
      cell=$case_name-$mode-$size
      if [[ -f "$PARITY_ROOT/$cell.json" && ${RECHECK:-0} != 1 ]]; then continue; fi
      echo "$cell"
      bash run_pair.sh "$case_name" "$mode" "$size" all
      python3 matrix_cell.py "$case_name" "$mode" "$size"
      cleanup
      case "$cell" in
        word-normal-now-1280x800|pause-resume-panel-1280x800|seek-fwd-back-now-1280x800)
          check_disk
          repeat="$PARITY_ROOT/repeat"
          PARITY_ROOT="$repeat" bash run_pair.sh "$case_name" "$mode" "$size" none
          for app in electron native; do
            result=identical
            cmp -s "$PARITY_ROOT/$app-$cell/metrics.json" "$repeat/$app-$cell/metrics.json" || result=different
            echo "$app $cell determinism $result" | tee -a "$base/summary.md"
          done
          cleanup ;;
      esac
    done
  done
done
