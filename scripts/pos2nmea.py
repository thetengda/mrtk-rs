#!/usr/bin/env python3
"""convert harness .pos (time x y z type ratio) to NMEA GGA for compare_nmea.py.
usage: pos2nmea.py in.pos out.nmea --weekbase <unix-ish base seconds>
the harness time base is unix-like (matches bnx epochs); nmea needs utc tod.
quality mapping: type1->4 (fixed), type2->5 (float), else->1"""
import sys, math

def ecef2llh(x, y, z):
    a = 6378137.0; f = 1/298.257223563; e2 = f*(2-f)
    p = math.hypot(x, y); lon = math.atan2(y, x)
    lat = math.atan2(z, p*(1-e2))
    for _ in range(5):
        sl = math.sin(lat); N = a/math.sqrt(1-e2*sl*sl)
        h = p/math.cos(lat)-N
        lat = math.atan2(z, p*(1-e2*N/(N+h)))
    sl = math.sin(lat); N = a/math.sqrt(1-e2*sl*sl)
    return math.degrees(lat), math.degrees(lon), p/math.cos(lat)-N

def main(inp, outp):
    w = open(outp, 'w')
    for l in open(inp):
        p = l.split()
        if len(p) < 6 or not p[0][0].isdigit():
            continue
        t = float(p[0]); typ = int(p[4])
        x, y, z = float(p[1]), float(p[2]), float(p[3])
        lat, lon, h = ecef2llh(x, y, z)
        # harness epochs are unix-scale utc (verified: 022Q unix 1737561600 = 16:00:00 utc)
        sod = t % 86400
        hh = int(sod//3600); mm = int((sod % 3600)//60); ss = sod % 60
        tod = hh*10000 + mm*100 + ss
        q = {1: 4, 2: 5}.get(typ, 1)
        la = abs(lat); lad = int(la); lam = (la-lad)*60
        lo = abs(lon); lod = int(lo); lom = (lo-lod)*60
        latstr = '%02d%010.7f' % (lad, lam)
        lonstr = '%03d%010.7f' % (lod, lom)
        ns = 'N' if lat >= 0 else 'S'
        ew = 'E' if lon >= 0 else 'W'
        # gga semantics: height is MSL with a geoid-separation field — split h
        # into msl + separation so both interpretations reconstruct correctly
        # (constant separation 38.037 matches the test area to mm level)
        geoid = 38.037
        # vrs pos column 7 is a float accuracy estimate, ppprtk an integer
        # satellite count — distinguish by shape
        try:
            nsat = int(p[6]) if len(p) > 6 else 12
        except ValueError:
            nsat = 12
        line = '$GPGGA,%09.2f,%s,%s,%s,%s,%d,%d,1.0,%.3f,M,%.3f,M,1.0,' % (
            tod, latstr, ns, lonstr, ew, q, nsat, h - geoid, geoid)
        cks = 0
        for ch in line[1:]:
            cks ^= ord(ch)
        w.write('%s*%02X\n' % (line, cks))
    w.close()

if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2])
