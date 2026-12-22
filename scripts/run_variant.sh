#!/bin/bash
# variant measurement orchestration — sequential, race-free.
# usage: run_variant.sh <name> <env-assignments...>
# runs ppprtk_full with the given env, copies pos/stat/nmea artifacts to
# ~/.cache/mrtk-rs-variants/<name>.* — survives /tmp wipes.
set -u
name=$1; shift
outdir=$HOME/.cache/mrtk-rs-variants
mkdir -p "$outdir"
cd $HOME/repos/mrtk-rs
rm -f /tmp/ppprtk_full.pos /tmp/ppprtk_full.stat
env DATA_DIR=$HOME/.cache/mrtk-rs-data "$@" timeout 1500 ./target/release/examples/ppprtk_full >/dev/null 2>"$outdir/$name.err"
rc=$?
[ -f /tmp/ppprtk_full.pos ] && cp /tmp/ppprtk_full.pos "$outdir/$name.pos"
[ -f /tmp/ppprtk_full.stat ] && cp /tmp/ppprtk_full.stat "$outdir/$name.stat"
[ -f "$outdir/$name.pos" ] && python3 scripts/pos2nmea.py "$outdir/$name.pos" "$outdir/$name.nmea" 2>/dev/null
echo "$name exit=$rc pos=$(wc -l < "$outdir/$name.pos" 2>/dev/null || echo 0) fixed=$(awk '$5==1' "$outdir/$name.pos" 2>/dev/null | wc -l)"
