# Environment-variable gate inventory

Snapshot: 2026-12-28, generated from `crates/*/src/**/*.rs` with `env::var`/`env::var_os` string literals. This is a registry, not approval: any row in `behavior/config-gap` can make results depend on invisible process state and therefore violates reproducible upstream-parity evidence if reachable in a production path.

## Classification policy

- **behavior/config-gap**: changes positioning, correction selection, filter state, measurement inclusion, seed input, or numeric model behavior. These must be removed, made test-only, or converted to explicit configuration with oracle evidence.

- **diagnostic/output**: only prints or writes diagnostic data. It should still be migrated to the trace/logging surface, but it does not itself change positioning results.

- **diagnostic/state**: only mutates diagnostic bookkeeping not used by the solver.

- **test/fixture**: test-only data discovery inside source test code.

Inventory totals: **97 unique variables**, **23 behavior/config-gap**, **73 diagnostic**, **1 test/fixture**.

## Behavior/config-gap rows

| variable | behavior | default/env effect | required disposition | first use | occurrences |
|---|---|---|---|---|---:|
| `BIAS_EXACT` | correction selection | set: require exact signal-bias match; unset: same-frequency fallback may apply a bias across signal types. | Replace with explicit receiver/signal correction policy after deciding whether fallback is upstream-intended for mixed-signal receivers. | `crates/mrtk-clas/src/osrutil.rs:102` | 1 |
| `MIN_AR_T` | AR experiment gate | set: suppress PPP-RTK ambiguity resolution before absolute GPS time. | Keep experiment-only or delete; comments already say blanket time gating is not acceptable as default. | `crates/mrtk-ppprtk/src/engine.rs:1691` | 1 |
| `NO_F2` | frequency ablation | set: omit third frequency-slot measurements from PPP-RTK DD residuals. | Move to test harness or delete. | `crates/mrtk-ppprtk/src/ddres.rs:191` | 1 |
| `NO_HOLD` | AR hold ablation | set: disable holdamb pseudo-measurement pinning after fixes. | Move to test harness or delete. | `crates/mrtk-ppprtk/src/engine.rs:2223` | 1 |
| `NO_L2` | frequency ablation | set: omit second frequency-slot measurements from PPP-RTK DD residuals. | Move to test harness or delete. | `crates/mrtk-ppprtk/src/ddres.rs:196` | 1 |
| `NO_QZS` | constellation ablation | set: drop QZSS from RTK satellite selection. | Move to test harness or delete; not an upstream configuration surface. | `crates/mrtk-rtk/src/rtk.rs:2767` | 1 |
| `NO_VINTAGE` | correction aging experiment | set: disable the artificial non-realtime trop/SSR vintage shift. | Remove process-global behavior; realtime already has a separate path. | `crates/mrtk-clas/src/bank.rs:613` | 1 |
| `PPP_MULTI` | filter experiment | set N: apply N extra re-linearized filter updates within each PPP epoch. | Move behind a compile-time/test-only experiment harness or delete. | `crates/mrtk-ppp/src/ppp.rs:1793` | 1 |
| `PPP_NOAR` | PPP-AR ablation | set: skip ppp_ar and force float/PPP output path. | Move to test harness; useful for float-vs-float oracle lanes but not production config. | `crates/mrtk-ppp/src/ppp.rs:1908` | 1 |
| `PPP_NOOSB` | OSB ablation | set: skip OSB correction application. | Move to test harness or explicit correction config; required only for specialized comparison lanes. | `crates/mrtk-ppp/src/ppp.rs:712` | 1 |
| `PPP_NOREJ` | postfit rejection ablation | set: disable upstream postfit rejection/redo path. | Move to test harness or delete. | `crates/mrtk-ppp/src/ppp.rs:2796` | 1 |
| `PPP_NOSLIPGATE` | ionosphere steering ablation | set: disable the slip gate on GF ionosphere steering. | Move to test harness or delete after upstream parity evidence is registered. | `crates/mrtk-ppp/src/ppp.rs:1037` | 1 |
| `PPP_NOSTEER` | ionosphere steering ablation | set: disable steering of ionosphere state by GF change. | Move to test harness or delete. | `crates/mrtk-ppp/src/ppp.rs:1054` | 1 |
| `PPP_NO_ECLIPSE` | eclipse exclusion ablation | set: bypass configured eclipse satellite exclusion. | Move to test harness or delete; configured behavior already exists. | `crates/mrtk-ppp/src/ppp.rs:1640` | 1 |
| `PPP_PHW` | phase-windup force | set: force phase-windup model even when option is off. | Remove or convert to explicit config override. | `crates/mrtk-ppp/src/ppp.rs:2527` | 1 |
| `PPP_SEEDFILE` | external seed injection | set: read position/clock seeds from a file and use them instead of the normal PPP seed path. | Test-only injection; move out of production postpos or gate behind an explicit test API. | `crates/mrtk-post/src/postpos.rs:2133` | 2 |
| `PPP_TIDES` | tide correction force | set: force tide displacement even when option is off. | Remove or convert to explicit config override. | `crates/mrtk-ppp/src/ppp.rs:1683` | 1 |
| `PRNPOS_H` | process-noise override | set: horizontal static-position process noise; unset means zero in this lane. | Replace with upstream stats/config fields, not env. | `crates/mrtk-ppprtk/src/udstate.rs:238` | 1 |
| `PRNPOS_V` | process-noise override | set: vertical static-position process noise; unset means zero in this lane. | Replace with upstream stats/config fields, not env. | `crates/mrtk-ppprtk/src/udstate.rs:242` | 1 |
| `REFGATE` | reference-satellite gate | set: re-enable upstream reference qualification gate currently default-off. | Resolve udbias reset-path audit, then make upstream behavior unconditional or explicit config. | `crates/mrtk-ppprtk/src/ddres.rs:221` | 1 |
| `SMALL_VAR` | initial-variance experiment | set: use initial position variance 1.0 instead of VAR_POS. | Move to experiment harness or delete. | `crates/mrtk-ppprtk/src/udstate.rs:49` | 1 |
| `TROP_SHIFT` | correction aging experiment | set N: change artificial non-realtime correction aging shift from default 45 s. | Remove process-global behavior; encode any needed post-processing age policy explicitly. | `crates/mrtk-clas/src/bank.rs:616` | 1 |
| `TWO_PASS` | filter experiment | set: apply a second measurement update approximation in the same epoch. | Delete or replace with faithful upstream SND reassembly; comments say it is an approximation. | `crates/mrtk-ppprtk/src/engine.rs:1454` | 1 |

## Diagnostic and test-only rows

| variable | class | observed effect | first use | occurrences |
|---|---|---|---|---:|
| `ARBDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-rtk/src/rtk.rs:3224` | 1 |
| `AR_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1663` | 4 |
| `AR_T0` | diagnostic/output | selects or narrows diagnostic output windows/rows; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1659` | 2 |
| `BANKDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/corrmeas.rs:97` | 1 |
| `BIASDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/corrmeas.rs:113` | 1 |
| `BIASRESET_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/udstate.rs:568` | 1 |
| `BTRK_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:2254` | 1 |
| `CHAIN_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/bank.rs:641` | 1 |
| `CHANDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-rcv/src/binex.rs:1491` | 1 |
| `CHI0_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/filter.rs:636` | 1 |
| `CHI_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:2185` | 1 |
| `DECDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/ssr.rs:281` | 2 |
| `DISP_DEBUG` | diagnostic/state | increments otherwise solver-unused decode attempt counters when enabled | `crates/mrtk-clas/src/dispatch.rs:526` | 1 |
| `GATEDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/ddres.rs:226` | 1 |
| `GRIDTOW_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/dispatch.rs:790` | 2 |
| `HOLD_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:2214` | 2 |
| `HOME` | test/fixture | test-only cache/data path discovery; not used by production positioning | `crates/mrtk-stream/src/replay.rs:136` | 1 |
| `IBX_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1575` | 1 |
| `IONDUMP` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:2275` | 1 |
| `LEFTOVER_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/dispatch.rs:469` | 1 |
| `LOCKDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:775` | 7 |
| `LOCK_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1544` | 1 |
| `MASKRAW_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/decode.rs:236` | 1 |
| `MCSSR_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-rcv/src/mcssr.rs:861` | 2 |
| `NV_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-rtk/src/rtk.rs:2259` | 2 |
| `PAIRDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/resamb.rs:157` | 1 |
| `POSTDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-post/src/postpos.rs:2828` | 3 |
| `PPP_AR_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ar.rs:206` | 8 |
| `PPP_CMP_AT` | diagnostic/output | selects or narrows diagnostic output windows/rows; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:2656` | 1 |
| `PPP_CMP_TIME` | diagnostic/output | selects or narrows diagnostic output windows/rows; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:2660` | 1 |
| `PPP_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:1308` | 3 |
| `PPP_DEBUG_V` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:2638` | 4 |
| `PPP_DUMP_AT` | diagnostic/output | selects or narrows diagnostic output windows/rows; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:1723` | 1 |
| `PPP_DUMP_FILTER` | diagnostic/output | selects or narrows diagnostic output windows/rows; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:1721` | 1 |
| `PPP_ELMINDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:2485` | 1 |
| `PPP_ELV` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:1818` | 1 |
| `PPP_FAIL` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:1716` | 3 |
| `PPP_LLIDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:1324` | 1 |
| `PPP_OSBDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:2620` | 1 |
| `PPP_PDUMP` | diagnostic/output | appends state diagnostics to hardcoded `/tmp/rsstates.txt` when enabled | `crates/mrtk-ppp/src/ppp.rs:1851` | 1 |
| `PPP_PROBE` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:898` | 7 |
| `PPP_RESDUMP` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:2732` | 1 |
| `PPP_ROWS` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:1648` | 2 |
| `PPP_ROWSAT` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:2844` | 1 |
| `PPP_SEEDDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-post/src/postpos.rs:2359` | 1 |
| `PPP_STATE` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:1890` | 1 |
| `PPP_STD` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:1886` | 1 |
| `PPP_TAGDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppp/src/ppp.rs:2717` | 1 |
| `QBDUMP` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1855` | 1 |
| `QB_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/resamb.rs:327` | 1 |
| `RESID_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1382` | 1 |
| `RESP_DUMP` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1387` | 1 |
| `ROUNDY_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1782` | 1 |
| `ROUNDY_SAT` | diagnostic/output | selects or narrows diagnostic output windows/rows; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1838` | 1 |
| `ROUNDY_SYS` | diagnostic/output | selects or narrows diagnostic output windows/rows; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1805` | 1 |
| `RTK_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-rtk/src/rtk.rs:2900` | 1 |
| `RTK_DEBUG_SELSAT` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-rtk/src/rtk.rs:2873` | 1 |
| `SEQ_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/dispatch.rs:488` | 2 |
| `SIGDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/ssr.rs:442` | 1 |
| `SMODEDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/corrmeas.rs:106` | 1 |
| `SPP_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-spp/src/spp.rs:320` | 1 |
| `SPP_DROP` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-spp/src/spp.rs:650` | 1 |
| `ST6END_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/dispatch.rs:672` | 1 |
| `ST8GATE_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/atmos.rs:120` | 2 |
| `ST8_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/atmos.rs:168` | 2 |
| `STAGE` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1877` | 3 |
| `STECWHY_DEBUG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-clas/src/interp.rs:37` | 2 |
| `TRACEAR` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1921` | 1 |
| `UBDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/udstate.rs:465` | 1 |
| `VDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/ddres.rs:316` | 1 |
| `VDBG2` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/ddres.rs:319` | 1 |
| `VDUMP` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:1401` | 1 |
| `XIBDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-ppprtk/src/engine.rs:781` | 1 |
| `ZDDBG` | diagnostic/output | enables stderr diagnostic printing; no solver-branch effect observed | `crates/mrtk-rtk/src/rtk.rs:742` | 1 |

## Immediate conclusions

1. The highest-risk rows are `TROP_SHIFT`/`NO_VINTAGE` and `REFGATE`: they affect default correction/filter behavior rather than merely enabling an explicit ablation.

2. `PPP_SEEDFILE` is the only external-file behavioral injection found in production post-processing.

3. `PPP_TIDES` and `PPP_PHW` can silently override configured model options; they should not remain env-controlled.

4. This audit did not remove any gate. Cleanup must be accompanied by the workspace test/clippy/fmt gate and oracle evidence for any behavior that is retained.
