#!/usr/bin/env python3
"""Compares one Electron/native pair and prints max per-metric errors."""
import json, sys, os

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))))
PAR = os.path.join(ROOT, 'verify-runs/native/sing-lyrics/parity-out')


PAR = os.getenv('PARITY_ROOT', PAR)

def r2(v):
    return round(v, 2)


def main():
    case, mode, size = sys.argv[1], sys.argv[2], sys.argv[3]
    E = json.load(open(f'{PAR}/electron-{case}-{mode}-{size}/metrics.json'))
    N = json.load(open(f'{PAR}/native-{case}-{mode}-{size}/metrics.json'))
    ef, nf = E['frames'], N['frames']
    maxes = {}
    counts = {'activeMismatch': 0, 'linePresence': 0, 'lineMissing': 0, 'glyphMissing': 0, 'wordMissing': 0, 'msgMismatch': 0, 'creditMismatch': 0, 'inkPresence': 0}

    def upd(key, d, info):
        if key not in maxes or d > maxes[key][0]:
            maxes[key] = (d, info)

    if len(ef) != len(nf):
        print(f'{case} {mode} {size}: frame count {len(ef)} != {len(nf)}')
        raise ValueError('incomplete capture')
    for f, (e, n) in enumerate(zip(ef, nf)):
        el = {l['i']: l for l in e['lines']}
        nl = {l['i']: l for l in n['lines']}
        ea = [i for i, l in el.items() if l['a']]
        na = [i for i, l in nl.items() if l['a']]
        if ea != na:
            counts['activeMismatch'] += 1
        for i in set(el) | set(nl):
            if i not in el or i not in nl:
                counts['lineMissing'] += 1
                continue
            a, b = el[i], nl[i]
            if (a['m']['top'] is None) != (b['m']['top'] is None):
                counts['inkPresence'] += 1
                continue
            for k in ['cy', 'cx', 'peak', 'r', 'g', 'b', 'sharp', 'top', 'bottom']:
                va, vb = a['m'][k], b['m'][k]
                if va is None or vb is None:
                    continue
                upd('line.' + k, abs(va - vb), (f, i, va, vb))
            for j in range(4):
                upd('line.rect' + str(j), abs(a['r'][j] - b['r'][j]), (f, i, a['r'][j], b['r'][j]))
        eg = {(g['l'], g['w'], g['k']): g for g in e['glyphs']}
        ng = {(g['l'], g['w'], g['k']): g for g in n['glyphs']}
        for key in set(eg) | set(ng):
            if key not in eg or key not in ng:
                counts['glyphMissing'] += 1
                continue
            a, b = eg[key], ng[key]
            if a['t'] != b['t']:
                upd('glyph.text', 1.0, (f, key, a['t'], b['t']))
            if (a['m']['top'] is None) != (b['m']['top'] is None):
                counts['inkPresence'] += 1
                continue
            for k in ['cy', 'cx', 'peak', 'r', 'g', 'b', 'top', 'bottom']:
                va, vb = a['m'][k], b['m'][k]
                if va is None or vb is None:
                    continue
                upd('glyph.' + k, abs(va - vb), (f, key, va, vb))
            for j in range(4):
                upd('glyph.rect' + str(j), abs(a['r'][j] - b['r'][j]), (f, key, a['r'][j], b['r'][j]))
        ew = {(w['l'], w['w']): w for w in e['words']}
        nw = {(w['l'], w['w']): w for w in n['words']}
        for key in set(ew) | set(nw):
            if key not in ew or key not in nw:
                counts['wordMissing'] += 1
                continue
            a, b = ew[key], nw[key]
            if a['t'] != b['t']:
                upd('word.text', 1.0, (f, key, a['t'], b['t']))
            if (a['m']['top'] is None) != (b['m']['top'] is None):
                counts['inkPresence'] += 1
                continue
            for k in ['cy', 'cx', 'peak', 'r', 'g', 'b', 'top', 'bottom']:
                va, vb = a['m'][k], b['m'][k]
                if va is None or vb is None:
                    continue
                upd('word.' + k, abs(va - vb), (f, key, va, vb))
            for j in range(4):
                upd('word.rect' + str(j), abs(a['r'][j] - b['r'][j]), (f, key, a['r'][j], b['r'][j]))
            if (a['fl'] >= 0) != (b['fl'] >= 0):
                counts['inkPresence'] += 1
            else:
                if a['fl'] >= 0:
                    upd('word.fl', abs(a['fl'] - b['fl']), (f, key, a['fl'], b['fl']))
                    upd('word.fr', abs(a['fr'] - b['fr']), (f, key, a['fr'], b['fr']))
                    upd('word.fw', abs(a['fw'] - b['fw']), (f, key, a['fw'], b['fw']))
            upd('word.glL', abs(a['glL'] - b['glL']), (f, key, a['glL'], b['glL']))
            upd('word.shL', abs(a['shL'] - b['shL']), (f, key, a['shL'], b['shL']))
            for j in range(min(len(a['gl']), len(b['gl']))):
                upd('word.gl', abs(a['gl'][j] - b['gl'][j]), (f, key, j, a['gl'][j], b['gl'][j]))
                upd('word.sh', abs(a['sh'][j] - b['sh'][j]), (f, key, j, a['sh'][j], b['sh'][j]))
        for box in ['msg', 'credit']:
            a, b = e.get(box), n.get(box)
            if bool(a) != bool(b):
                counts[box + 'Mismatch'] += 1
            elif a and b:
                if a['t'].strip() != b['t'].strip():
                    counts[box + 'Mismatch'] += 1
                if (a['m']['top'] is None) != (b['m']['top'] is None):
                    counts['inkPresence'] += 1
                else:
                    for k in ['cy', 'cx', 'peak', 'top', 'bottom']:
                        va, vb = a['m'][k], b['m'][k]
                        if va is None or vb is None:
                            continue
                        upd(f'{box}.{k}', abs(va - vb), (f, va, vb))
    print(f'{case:18} {mode:5} {size:9} frames={len(ef):3} ' + ' '.join(f'{k}={v}' for k, v in counts.items() if v))
    keys = ['line.cy', 'line.top', 'line.bottom', 'line.rect1', 'line.peak', 'line.r', 'glyph.cy', 'glyph.top', 'glyph.bottom', 'glyph.rect1', 'glyph.peak',
            'word.cy', 'word.top', 'word.rect1', 'word.peak', 'word.r', 'word.fl', 'word.fr', 'word.glL', 'word.gl', 'word.shL', 'word.sh', 'msg.cy', 'credit.cy']
    print('  ' + ' '.join(f'{k}={r2(maxes[k][0])}' for k in keys if k in maxes))
    worst = sorted(maxes.items(), key=lambda kv: -kv[1][0])[:8]
    for k, (v, info) in worst:
        print(f'   {k:12} {r2(v):8} {info}')
    return maxes, counts


if __name__ == '__main__':
    main()
