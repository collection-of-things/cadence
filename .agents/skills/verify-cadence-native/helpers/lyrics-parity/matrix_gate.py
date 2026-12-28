"""Pack Electron curves or replay them against the native mock test binary."""
import argparse
import json
import lzma
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
FIXTURES = HERE.parents[4] / 'native/app/tests/fixtures/lyrics-parity/matrix'
SIZES = ('720x480', '1280x800', '1920x1200')


def cells():
    names = subprocess.check_output(['node', '-p', "JSON.stringify(require('./trace.cjs').CASES)"], cwd=HERE)
    for case in json.loads(names):
        for mode in ('panel', 'now'):
            for size in SIZES:
                yield case, mode, size


def curves(path):
    # Store each series separately so constant regions compress across frames.
    frames = json.loads(path.read_bytes())['frames']
    result = {}
    for i, frame in enumerate(frames):
        for group, ids in [('lines', 'i'), ('words', 'lw'), ('glyphs', 'lwk'), ('msg', ''), ('credit', '')]:
            items = frame[group] if ids else [frame[group]] if frame[group] else []
            for item in items:
                key = '/'.join([group, *(str(item[k]) for k in ids)])
                series = result.setdefault(key, {})
                def emit(field, value):
                    series.setdefault(field, [None] * len(frames))[i] = value
                for field in ('a', 's', 't', 'fl', 'fr'):
                    if field in item:
                        emit(field, item[field])
                for field in ('cx', 'cy', 'top', 'bottom', 'left', 'right', 'peak', 'r', 'g', 'b'):
                    # A region without a detectable bounding box has no
                    # centroid or core colour. Zero is not its screen position.
                    missing = item['m']['top'] is None and field != 'peak'
                    emit(field, None if missing else item['m'][field])
                for field in ('gl', 'sh'):
                    for j, sample in enumerate(item.get(field, [])):
                        emit(field + str(j), sample)
    return len(frames), result


def check(expected, actual):
    n, reference = expected
    count, native = actual
    if n != count:
        raise ValueError('frame count mismatch')
    failures = {}
    for key in reference.keys() | native.keys():
        a, b = reference.get(key, {}), native.get(key, {})
        for field in a.keys() | b.keys():
            if field in ('cx', 'cy', 'r', 'g', 'b'):
                # Old fixtures used zero as the missing-value sentinel. Keep
                # the presence failure on the bounds and compare peak always.
                for series in (a, b):
                    if field in series:
                        series[field] = [v if top is not None else None
                                         for v, top in zip(series[field], series['top'])]
            # Profile samples and peak intensity use the same 0..255 scale as RGB.
            limit = 0.5 if field in ('cx','cy','top','bottom','left','right') else 1 if field in ('fl','fr') else 3
            for i, (x, y) in enumerate(zip(a.get(field, [None]*n), b.get(field, [None]*n))):
                if x == y:
                    continue
                categorical = x is None or y is None or field in ('t','s','a') or (field in ('fl','fr') and min(x,y) < 0)
                error = float('inf') if categorical else abs(x-y)
                if error > limit and (field not in failures or error > failures[field][0]):
                    failures[field] = (error, key, i, x, y)
    return failures


def main():
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--pack', nargs='+', type=Path, help='capture roots, latest last')
    mode.add_argument('--replay', type=Path, help='native mock test executable')
    mode.add_argument('--check', nargs='+', type=Path, help='already captured native results')
    args = parser.parse_args()
    failures = 0
    if args.pack:
        FIXTURES.mkdir(parents=True, exist_ok=True)
    for case, mode, size in cells():
        cell = f'{case}-{mode}-{size}'
        fixture = FIXTURES / (cell + '.xz')
        if args.pack or args.check:
            app = 'electron' if args.pack else 'native'
            paths = [root / f'{app}-{cell}' / 'metrics.json' for root in args.pack or args.check]
            source = next((p for p in reversed(paths) if p.exists()), None)
            if not source:
                raise FileNotFoundError(cell)
            values = curves(source)
            if args.pack:
                fixture.write_bytes(lzma.compress(json.dumps(values, separators=(',', ':')).encode(), preset=3))
                continue
        else:
            if shutil.disk_usage('/').free < 6 * 1024**3:
                raise RuntimeError('less than 6 GiB free')
            with tempfile.TemporaryDirectory() as tmp:
                trace = Path(tmp) / 'trace.json'
                subprocess.run(['node', HERE / 'make-trace.cjs', case, trace], check=True)
                env = dict(os.environ, PARITY_TRACE=str(trace), PARITY_OUT=tmp, PARITY_MODE=mode,
                           PARITY_SIZE=size, PARITY_FRAMES='none')
                subprocess.run([args.replay, '--ignored', '--exact', 'lyrics_parity::capture_parity_case'],
                               check=True, env=env, stdout=subprocess.DEVNULL)
                values = curves(Path(tmp) / 'metrics.json')
        errors = check(json.loads(lzma.decompress(fixture.read_bytes())), values)
        if errors:
            print(cell, errors, flush=True)
            failures += 1
    if failures:
        raise SystemExit(f'{failures} cells outside the parity limits')


if __name__ == '__main__':
    main()
