"""Write comparable maxima, evidence strips and centroid plots from ordered capture runs."""
import csv
import json
from pathlib import Path
import shutil
import sys
from matrix_gate import cells

roots = [Path(p).resolve() for p in sys.argv[1:]]
out = roots[0].parent / 'matrix-report'
out.mkdir(exist_ok=True)
rows = []
for case, mode, size in cells():
    name = f'{case}-{mode}-{size}'
    sources = [root for root in roots if (root / (name + '.json')).exists()]
    root = sources[-1]
    earliest = sources[0]
    before = earliest / (name + '.before')
    if not before.exists() and len(sources) > 1:
        before = earliest / (name + '.json')
    for phase, path in [('before', before), ('after', root / (name + '.json'))]:
        record = dict(case=case, view=mode, size=size, phase=phase)
        if path.exists():
            data = json.loads(path.read_bytes())
            record.update({k: round(v[0], 3) for k, v in data['maxes'].items()})
            record.update(data['counts'])
        rows.append(record)
    for strip in root.glob(name + '-f*.png'):
        shutil.copyfile(strip, out / strip.name)
    # Show the centroid of the first line while it is visible in each renderer.
    paths = []
    for app, colour in [('electron', '#006daa'), ('native', '#cf4e24')]:
        frames = json.loads((root / f'{app}-{name}' / 'metrics.json').read_bytes())['frames']
        points = []
        start = True
        for i, frame in enumerate(frames):
            line = next((l for l in frame['lines'] if l['i'] == 0 and l['m']['top'] is not None), None)
            if line is None:
                start = True
                continue
            x = 20 + 760*i/(len(frames)-1)
            y = 55 + 300*line['m']['cy']/int(size.split('x')[1])
            points.append(f'{"M" if start else "L"}{x:.2f},{y:.2f}')
            start = False
        paths.append(f'<path stroke="{colour}" fill="none" stroke-width="1.5" d="{" ".join(points)}"/>')
    (out / (name + '.svg')).write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="800" height="380">'
        '<rect width="100%" height="100%" fill="white"/>'
        f'<text x="20" y="20">{name} · line 0 vertical centroid · frames 0–{len(frames)-1}</text>'
        '<text x="20" y="42" fill="#006daa">Electron</text><text x="100" y="42" fill="#cf4e24">Rune</text>'
        + ''.join(paths) + '</svg>')
with (out / 'errors.csv').open('w', newline='') as file:
    keys = ['case','view','size','phase']
    writer = csv.DictWriter(file, fieldnames=keys + sorted(set().union(*rows) - set(keys)))
    writer.writeheader()
    writer.writerows(rows)
