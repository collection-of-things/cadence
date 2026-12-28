"""Summarize one cell and retain only its worst frame, cropped to the scroller."""
import json
import sys
from pathlib import Path
from PIL import Image
import compare

case, mode, size = sys.argv[1:]
cell = '-'.join(sys.argv[1:])
root = Path(compare.PAR)
maxes, counts = compare.main()
def severity(key):
    limit = 1 if key in ('word.fl', 'word.fr') else 0.5 if key.endswith(('.cx', '.cy', '.top', '.bottom')) else 3
    return maxes[key][0] / limit
worst = max(maxes, key=severity, default=None)
frame = maxes[worst][1][0] if worst else 0
crops = []
for app in ('electron', 'native'):
    folder = root / f'{app}-{cell}'
    rect = json.loads((folder / 'meta.json').read_text())['scroller']
    with Image.open(folder / f'f{frame:04}.png') as image:
        x, y, w, h = rect or (0, 0, *image.size)
        crop = image.crop((x, y, x+w, y+h)).convert('RGB')
        crop.thumbnail((420, 480))
        crops.append(crop)
strip = Image.new('RGB', (sum(c.width for c in crops), max(c.height for c in crops)))
strip.paste(crops[0])
strip.paste(crops[1], (crops[0].width, 0))
strip.save(root / f'{cell}-f{frame:04}.png')
(root / f'{cell}.json').write_text(json.dumps(dict(maxes=maxes, counts=counts)))
with (root.parent / 'summary.md').open('a') as out:
    print(f'\n### {root.name} / {cell} / frame {frame}', file=out)
    print(' '.join(f'{key}={v:.3f}' for key,(v,_) in sorted(maxes.items())), file=out)
    print(' '.join(f'{k}={v}' for k,v in counts.items() if v), file=out)
