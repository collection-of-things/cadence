#!/usr/bin/env bash
# Runs account-free checks, including isolated Electron smoke when tools exist.
# Smoke may SKIP without failing the script; inspect output before claiming E2E.
# Flow selection/evidence: .agents/skills/verify-cadence/SKILL.md.
# Harness selftest and authenticated Apple Music are separate opt-in checks.
set -uo pipefail
cd "$(dirname "$0")/.."
fail=0
step() { echo; echo "=== $* ==="; }
step "pnpm install (frozen)" && timeout 300 pnpm install --prefer-offline --frozen-lockfile || fail=1
step "typecheck" && timeout 300 pnpm -r typecheck || fail=1
step "build" && timeout 300 pnpm -r build || fail=1
step "unit tests" && timeout 300 pnpm -r test || fail=1
# The result depends only on these files, so an unchanged set that passed here
# is not checked again. FORCE_SPECS=1 checks it anyway.
specs_key() {
  { echo apps/desktop/scripts/check-specs.mjs
    echo apps/desktop/node_modules/tla-ts/package.json
    # The checker leaves its own *_TTrace_* files beside the specs.
    find apps/desktop/spec/tla \( -name '*.tla' -o -name '*.cfg' \) ! -name '*_TTrace_*' | LC_ALL=C sort
  } | while IFS= read -r f; do echo "$f $(git hash-object "$f")"; done | git hash-object --stdin
}
specs_passed=node_modules/.cache/cadence-specs-passed
step "tla+ specs (model check + mutants)" && {
  key=$(specs_key)
  if [ -z "${FORCE_SPECS:-}" ] && [ "$(cat "$specs_passed" 2>/dev/null)" = "$key" ]; then
    echo "SKIP — unchanged since they last passed here (FORCE_SPECS=1 to run)"
  else
    timeout 600 node apps/desktop/scripts/check-specs.mjs &&
    timeout 900 node apps/desktop/scripts/check-specs.mjs --mutants &&
    mkdir -p "$(dirname "$specs_passed")" && echo "$key" > "$specs_passed"
  fi
} || fail=1
step "cargo build" && timeout 600 cargo build --manifest-path services/audio/Cargo.toml || fail=1
step "cargo test" && timeout 600 cargo test --manifest-path services/audio/Cargo.toml || fail=1
step "loom ring model" && timeout 600 cargo run --manifest-path services/audio/loom-check/Cargo.toml --release || fail=1
step "audio fixtures + headless playback probe" && \
  timeout 300 bash scripts/gen-fixtures.sh && \
  timeout 300 bash scripts/probe-audio.sh || fail=1
step "e2e smoke (real app, private PipeWire tap)" && \
  if command -v Xvfb >/dev/null 2>&1 && command -v pactl >/dev/null 2>&1 \
     && command -v pw-dump >/dev/null 2>&1 && command -v wireplumber >/dev/null 2>&1; then
    timeout 420 .agents/skills/verify-cadence/helpers/cadence-verify run smoke || fail=1
  else
    # The e2e skill needs a private X display + PipeWire session stack +
    # the Electron binary — present on dev machines, absent on CI
    # runners. Skip loudly rather than fake-pass.
    echo "SKIP — Xvfb/pactl/pw-dump/wireplumber absent (run locally for e2e)"
  fi
echo
if [ "$fail" -eq 0 ]; then echo "VERIFY: PASS"; else echo "VERIFY: FAIL"; exit 1; fi
