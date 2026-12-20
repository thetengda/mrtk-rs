#!/bin/bash
# canonical PPP-RTK benchmark on the 2025157U dataset, scored against the
# upstream golden (upstream_replay/golden_157U.stat). usage: scripts/bench_157u.sh [extra env assignments]
set -e
cd "$(dirname "$0")/.."
cargo build -q --release -p mrtk-ppprtk --example ppprtk_full
env "$@" DATA_DIR=crates/mrtk-ppprtk/tests OBS_FILE=2025157U_ch1.obs L6_FILE=2025157U_ch1.l6 NAV_FILE=0627157U.nav timeout 270 ./target/release/examples/ppprtk_full 2>/dev/null | grep 'epochs run'
python3 - <<'PYEOF'
import statistics, os
up={}
stat=os.path.expanduser('~/repos/mrtk-rs/upstream_replay/golden_157U.stat')
if not os.path.exists(stat):
    print('upstream 157U golden missing'); raise SystemExit
week=None
for l in open(stat):
    if l.startswith('$POS'):
        p=l.split(',')
        week=int(float(p[1]))
        break
for l in open(stat):
    if l.startswith('$POS'):
        p=l.split(',')
        up[315964800+week*604800+float(p[2])]=(float(p[4]),float(p[5]),float(p[6]))
mine={}
for l in open('/tmp/ppprtk_full.pos'):
    p=l.split()
    if len(p)<5: continue
    mine[float(p[0])]=(float(p[1]),float(p[2]),float(p[3]),int(float(p[4])))
common=sorted(set(up)&set(mine))
if not common:
    print('no common epochs'); raise SystemExit
ds=[((mine[t][0]-up[t][0])**2+(mine[t][1]-up[t][1])**2+(mine[t][2]-up[t][2])**2)**0.5 for t in common]
fxd=[d for t,d in zip(common,ds) if mine[t][3]==1]
print('median',round(statistics.median(ds),3),'p90',round(sorted(ds)[int(len(ds)*0.9)],2),
      'fixed',len(fxd),'fixed-median',round(statistics.median(fxd),3) if fxd else '-')
PYEOF
