#!/usr/bin/env python3
"""compare a harness .pos run against upstream golden stat $POS rows.
usage: cmp_upstream.py <pos-file> <157U|239Q>"""
import sys, statistics, math

def load_up(ds):
    if ds == '239Q':
        f = '/home/ubuntu/repos/mrtk-rs/upstream_replay/golden_239Q.stat'
    else:
        f = '/home/ubuntu/repos/mrtk-rs/upstream_replay/work157/rtkrcv_202506062000.stat'
    up = {}
    for l in open(f):
        if l.startswith('$POS'):
            p = l.strip().split(',')
            t = 315964800 + int(p[1]) * 604800 + float(p[2])
            up[t] = (int(p[3]), float(p[4]), float(p[5]), float(p[6]))
    return up

def main(posf, ds):
    up = load_up(ds)
    mine = []
    for l in open(posf):
        p = l.split()
        mine.append((float(p[0]), int(p[4]), float(p[1]), float(p[2]), float(p[3])))
    fx = [r for r in mine if r[1] == 1]
    common = [r for r in fx if r[0] in up and up[r[0]][0] == 1]
    print('rows %d fixed %d (%.1f%%) first-fix +%ds' % (
        len(mine), len(fx), 100.0 * len(fx) / max(1, len(mine)),
        fx[0][0] - mine[0][0] if fx else -1))
    uf = [t for t in sorted(up) if up[t][0] == 1]
    if uf:
        print('upstream first-type1 epoch %d (count %d)' % (uf[0], len(uf)))
    print('common-fixed %d' % len(common))
    if not common:
        return
    d = [((r[2]-up[r[0]][1])**2 + (r[3]-up[r[0]][2])**2 + (r[4]-up[r[0]][3])**2)**0.5 for r in common]
    ds_sorted = sorted(d)
    print('dist median %.3f mean %.3f n%d' % (ds_sorted[len(ds)//2], sum(d)/len(d), len(d)))
    tail = common[-400:]
    if tail:
        dt = sorted(((r[2]-up[r[0]][1])**2 + (r[3]-up[r[0]][2])**2 + (r[4]-up[r[0]][3])**2)**0.5 for r in tail)
        print('terminal-400 median %.3f' % dt[len(dt)//2])
        xs = [up[r[0]][1] for r in tail]; ys = [up[r[0]][2] for r in tail]; zs = [up[r[0]][3] for r in tail]
        x0, y0, z0 = sum(xs)/len(xs), sum(ys)/len(ys), sum(zs)/len(zs)
        lat = math.atan2(z0, math.hypot(x0, y0)); lon = math.atan2(y0, x0)
        sl, cl, so, co = math.sin(lat), math.cos(lat), math.sin(lon), math.cos(lon)
        es, ns, us = [], [], []
        for r in tail:
            u = up[r[0]]
            dx, dy, dz = r[2]-u[1], r[3]-u[2], r[4]-u[3]
            es.append(-so*dx+co*dy); ns.append(-sl*co*dx-sl*so*dy+cl*dz); us.append(cl*co*dx+cl*so*dy+sl*dz)
        print('terminal E %+.3f N %+.3f U %+.3f' % (statistics.median(es), statistics.median(ns), statistics.median(us)))

if __name__ == '__main__':
    main(sys.argv[1] if len(sys.argv) > 1 else '/tmp/ppprtk_full.pos', sys.argv[2] if len(sys.argv) > 2 else '157U')
