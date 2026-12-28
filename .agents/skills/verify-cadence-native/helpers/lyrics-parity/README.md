# Lyrics parity harness

Deterministic frame-by-frame comparison of Electron's word-synced lyrics with the native Rune port.
Both apps are driven from one trace (`make-trace.cjs`): virtual 60 Hz time, provider position samples,
synthetic spectrum frames, seeks/pauses/hover/wheel/reduced motion. Electron runs offscreen with a
manual rAF queue and paused/seeking animations; lyric CSS transitions are emulated from the same
`--spring-lyric` curve because Chromium leaves composited glyph masks stale when transitions are
seeked. Native runs the real headless Rune stepper (`native/app/src/lyrics_parity.rs`).

- `run_pair.sh <case> <panel|now> <WxH> [frames|none|all]` captures both apps into
  `verify-runs/native/sing-lyrics/parity-out/` and writes per-frame metrics.
- `compare.py <case> <mode> <WxH>` prints max errors per metric.
- `make-fixture.cjs` writes compact metric curves to `native/app/tests/fixtures/lyrics-parity/`.
- `regenerate-references.sh` reruns selected cases and regenerates those fixtures.
- The dev server must be reachable at `http://cadence-ui.localhost` (use `portless`).

## Matrix

Start only the mock UI with `portless cadence-ui pnpm --filter @cadence/ui dev`.
Run `bash run_matrix.sh` from this directory. It creates a fresh matrix directory,
checks free space before each pair, removes the raw captures after each comparison
and keeps a side-by-side strip (Electron left, Rune right). The 24 original cases
plus a zero-jitter control run at 720×480, 1280×800 and 1920×1200 in both views.
Set `RESUME=matrix.XXXXXX` to reuse an interrupted run, substituting its actual name.
Use `RECHECK=1` to rerun completed cells. `CASES`, `MODES` and `SIZES` accept
space-separated subsets. The three repeat checks compare complete metric files.

Pass capture directories oldest first to each of these commands. The last
available capture for each cell wins. Only pack a set after checking the strips
and determinism log. The present references are provisional.

- `python3 matrix_report.py DIR [DIR ...]` writes a CSV of maxima, SVG plots of
  line zero and the selected strips to the sibling matrix-report directory.
  Empty before rows indicate missing baselines.
- `python3 matrix_gate.py --pack DIR [DIR ...]` writes lossless XZ reference
  curves. `--check` instead compares saved native captures to those curves.
- From native, run `CARGO_INCREMENTAL=0 PARITY_MATRIX=1 cargo test --release -p cadence-native --no-default-features --features mock lyrics_parity_curves_match_electron -- --nocapture`
  to replay the full gate. This requires Python 3 and Node. It reports failures
  for every cell before exiting. The ordinary Rust-only run uses the two older
  smoke fixtures. A passing smoke run does not establish frame parity.

The strict gate uses 0.5 px for centroids and bounds, 1 px for both fill edges
and 3 levels for RGB, peak intensity and each glow/shadow sample. Presence,
text, active and sung state are compared on every frame. Peak intensity is an
ink estimate. The gate does not independently measure animation start, peak and
settling times or prove that any discrepancy comes from antialiasing.
