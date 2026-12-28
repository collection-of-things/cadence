#!/usr/bin/env python3
"""Builds the parity summary table, SVG motion-curve plots and foreground comparison strips."""
import json, os, glob, math
from PIL import Image, ImageChops

ROOT = '/Users/xdd/.t3/worktrees/cadence/t3-f1bdede0-2702e41dc769b3e2'
OUT = f'{ROOT}/verify-runs/native/sing-lyrics'
PAR = f'{OUT}/parity-out'
PLOTS = f'{OUT}/plots'
STRIPS = f'{OUT}/strips'
os.makedirs(PLOTS, exist_ok=True)
os.makedirs(STRIPS, exist_ok=True)

KEYS = ['cy','cx','peak','r','g','b','sharp','scale','fillRight','glowLum','shadowLum']

def load(kind, case, mode, size):
    p = f'{PAR}/{kind}-{case}-{mode}-{size}/metrics.json'
    return json.load(open(p)) if os.path.exists(p) else None

def dirs():
    out = set()
    for d in os.listdir(PAR):
        parts = d.split('-')
        if parts[0] not in ('electron','native'): continue
        # name-case-mode-size; case has hyphens; size last; mode second last
        size = parts[-1]; mode = parts[-2]
        if size != '1280x800' or mode not in ('panel','now'): continue
        case = '-'.join(parts[1:-2])
        out.add((case, mode, size))
    return sorted(out)

def svg_plot(path, frames, series, title):
    W,H = 900, 260; pad=36
    vals = [v for s in series for v in s[1] if v is not None]
    if not vals: return
    lo, hi = min(vals), max(vals)
    if hi - lo < 1e-6: hi = lo + 1
    def x(f): return pad + (W-2*pad) * (f / max(1, len(frames)-1))
    def y(v): return H-pad - (H-2*pad) * ((v-lo)/(hi-lo))
    colors = ['#e05a4f', '#3b82f6']
    lines = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}"><rect width="100%" height="100%" fill="#111318"/>']
    lines.append(f'<text x="{pad}" y="20" fill="#ddd" font-family="sans-serif" font-size="13">{title}</text>')
    lines.append(f'<text x="{pad}" y="{H-8}" fill="#888" font-family="sans-serif" font-size="10">frame 0..{len(frames)-1}  range {lo:.2f}..{hi:.2f}</text>')
    for (name, values), color in zip(series, colors):
        pts = ' '.join(f'{x(i):.1f},{y(v):.1f}' for i,v in enumerate(values) if v is not None)
        lines.append(f'<polyline fill="none" stroke="{color}" stroke-width="1.6" points="{pts}"/>')
        lines.append(f'<text x="{pad+len(lines)%5*90}" y="{pad+10}" fill="{color}" font-family="sans-serif" font-size="10">{name}</text>')
    lines.append('</svg>')
    open(path,'w').write('\n'.join(lines))

rows = []
for case, mode, size in dirs():
    e = load('electron', case, mode, size); n = load('native', case, mode, size)
    if not e or not n or len(e['frames']) != len(n['frames']): continue
    mx = {k:0.0 for k in KEYS}
    band_cy = 0.0; active_mis = 0; band_mis = 0; ambiguous = 0; active_count = 0
    for f,(a,b) in enumerate(zip(e['frames'], n['frames'])):
        A,B = a.get('active'), b.get('active')
        if bool(A) != bool(B): active_mis += 1
        elif A and B:
            active_count += 1
            if abs(A['cy']-B['cy']) > 5.0:
                ambiguous += 1
            else:
                for k in KEYS: mx[k] = max(mx[k], abs(A[k]-B[k]))
        if len(a['bands']) != len(b['bands']): band_mis += 1
        else:
            for x,y in zip(a['bands'], b['bands']): band_cy = max(band_cy, abs(x['cy']-y['cy']))
    rows.append((case, mode, len(e['frames']), band_cy, band_mis, active_mis, ambiguous, active_count, mx))
    # curves plot
    ef, nf = e['frames'], n['frames']
    def ser(key):
        return ([ (f['active'] or {}).get(key) for f in ef ], [ (f['active'] or {}).get(key) for f in nf ])
    for key in ['cy','fillRight','scale','glowLum','sharp']:
        ev, nv = ser(key)
        svg_plot(f'{PLOTS}/{case}-{mode}-{key}.svg', ef, [('electron', ev), ('native', nv)], f'{case} {mode}: {key}')
    # foreground strips from saved PNGs
    edir = f'{PAR}/electron-{case}-{mode}-{size}'; ndir = f'{PAR}/native-{case}-{mode}-{size}'
    frames = sorted(set(os.path.basename(p) for p in glob.glob(f'{edir}/f*.png')) & set(os.path.basename(p) for p in glob.glob(f'{ndir}/f*.png')))
    if frames:
        tiles = []
        rect = e['rect']
        x0,y0,w,h = int(round(rect['x'])), int(round(rect['y'])), int(round(rect['w'])), int(round(rect['h']))
        def alpha_img(frame_path, bg_path):
            im = Image.open(frame_path).convert('RGB').crop((x0,y0,x0+w,y0+h))
            bg = Image.open(bg_path).convert('RGB').crop((x0,y0,x0+w,y0+h))
            out = Image.new('RGB',(w,h))
            pi, pb, po = im.load(), bg.load(), out.load()
            for yy in range(h):
                for xx in range(w):
                    r,g,b = pi[xx,yy]; br,bg_,bb = pb[xx,yy]
                    l = 0.2126*r+0.7152*g+0.0722*b; bl = 0.2126*br+0.7152*bg_+0.0722*bb
                    d = l-bl
                    a = max(0.0, min(1.0, (d/255.0) if d>=0 else (d/255.0)))
                    # white ink over black: normalized alpha 0..1
                    aa = max(0.0, min(1.0, (d*255.0/max(8, 255-bl if d>=0 else bl))/255.0)) if d>=0 else 0.0
                    v = int(round(aa*255))
                    po[xx,yy] = (v,v,v)
            return out
        for fn in frames:
            ea = alpha_img(f'{edir}/{fn}', f'{edir}/bg.png')
            na = alpha_img(f'{ndir}/{fn}', f'{ndir}/bg.png')
            tile = Image.new('RGB',(w*2+4,h),(30,30,36)); tile.paste(ea,(0,0)); tile.paste(na,(w+4,0)); tiles.append(tile)
        strip = Image.new('RGB',(tiles[0].width, tiles[0].height*len(tiles)+4*(len(tiles)-1)),(30,30,36))
        for i,t in enumerate(tiles): strip.paste(t,(0,i*(t.height+4)))
        strip.save(f'{STRIPS}/{case}-{mode}.png')

with open(f'{OUT}/summary.md','w') as fh:
    fh.write('| Case | Mode | Frames | Matched-band max cy px | Band count mismatch | Active presence mismatch | Handoff ambiguous frames | Max active cy px | Max fill front px | Max peak | Max sharp | Max glowLum | Max shadowLum |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n')
    for case,mode,nf,bcy,bmis,amis,amb,ac,mx in rows:
        fh.write(f'| {case} | {mode} | {nf} | {bcy:.2f} | {bmis} | {amis} | {amb} | {mx["cy"]:.2f} | {mx["fillRight"]:.0f} | {mx["peak"]:.1f} | {mx["sharp"]:.2f} | {mx["glowLum"]:.2f} | {mx["shadowLum"]:.2f} |\n')
print('cases', len(rows), 'summary written')
