# upstream replay infrastructure (historical golden generation)

This directory preserves older upstream-replay outputs and probe artifacts used during the PPP-RTK/VRS campaigns. Treat it as historical evidence, not as an automatically valid oracle for the current compatibility anchor (`develop @ b9bf8206`): several files predate the current baseline-discipline rules and do not all carry complete provenance.

The original regeneration flow was approximately:

```sh
tar xzf <mrtklib-checkout>/tests/data/claslib/claslib_testdata.tar.gz -C upstream_replay
cd upstream_replay
cp 0627239Q.bnx* 2019239Q.l6* clas_grid.* igs14_L5copy.atx isb.tbl l2csft.tbl work/
cd work
<mrtklib-checkout>/build/mrtk run -s -p 18951 -r 2 -o conf.toml   # about 6 min at x10
```

At the time, `work/rtkrcv_201908271600.stat` was copied to `golden_239Q.stat`. For 157U, stream paths were replaced with `0627157U.bnx` and `2025157U_ch1.l6`, producing `golden_157U.stat`.

Before reusing these files as upstream oracles, record or regenerate provenance: upstream commit, exact command, host, date, input hashes, and whether the result is deterministic post-processing or wall-clock realtime replay. New work should prefer the provenance-locked oracle layout under `crates/*/tests/data/` described in `COVERAGE.md`.
