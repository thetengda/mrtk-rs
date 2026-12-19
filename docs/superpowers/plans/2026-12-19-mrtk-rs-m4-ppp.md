# M4: PPP engine — implementation plan

Goal: PPP kinematic GPS L1+L2 (iono-est, ztd-est) matching upstream mrtk_ppp.c numerically, validated golden-style vs C reference on ECJ02+COD dataset; then PPP-AR with OSB.

## Status snapshot (see ledger for detail)
- Skeleton done and committed: peph interpolation, transmission-time chain, relativity, iteration+validation structure
- Epoch-1 converges to 8cm residuals; multi-epoch stability broken

## Tasks
1. trop model fidelity: port prectrop/sbstropcorr decomposition (hydrostatic zenith + wet mapping partials dtdx) — replace crude total-ztd mapping; H coefficient must be wet mapping function
2. Debug epoch-2+ instability: iter1 transient blowup (vmax 4900 mid-iteration) — inspect rejection/iteration interplay; compare upstream per-iteration behavior via trace
3. Golden validation: full 119-epoch series vs tests/reference/ppp_reference_c.pos within dm after convergence (C converges slowly too — compare like-for-like per epoch)
4. corr_meas completeness: phase windup, satellite PCO via ANTEX (needs atx parsing — check if upstream reference run benefits), solid earth tides option
5. PPP-AR: OSB application in corr_meas, integer fixing on wide-lane/narrow-lane per upstream ppp_ar.c
6. Multi-GNSS extension: Galileo/BDS clocks+inter-system bias states (NC dimension)

## Status update 2026-12-19 (autonomous session 5 closing)

DONE: end-to-end PPP stable 119/119 epochs, mean3d 3.7m vs C reference. Full fidelity architecture: outlier-exclusion iteration loop, sticky per-satellite rejection, udiono steering, GF slip, outage reset, GAP_RESION, precise-orbit SPP seeding infrastructure (pntpos_ext in mrtk-spp).

OPEN — noise parity (mine 1.98m vs C 0.069m epoch-to-epoch): exhausted hypotheses documented in ledger.md lines 38-47. Next concrete angles in priority order:
1. Build upstream mrtk with instrumented trace printing per-measurement H rows + post-update x/P dump, compare row-by-row at one epoch (the only untested layer: filter numerics inside the single update)
2. PPP-AR OSB application (corr_meas cbias/pbias path) — breadth item, enables integer fixing
3. Multi-GNSS extension (sys frequencies, EFACT factors already in varerr)

Verification infrastructure: /home/ubuntu/pppwork/ has all data; tests/reference/ppp_reference_c.pos is the golden; PPP_DUMP_AT/PPP_DEBUG/PPP_DEBUG_V env instrumentation in driver.

## PPP-AR OSB implementation notes (2026-12-19, for continuation)

INPUT: COD0MGXFIN_..._OSB.BIA exists in /home/ubuntu/pppwork — per-satellite per-signal absolute biases in ns, lines: `OSB G080 G01  C1C  start end ns  value std`. Note sat field has both svn (G080) and prn (G01) forms.

EXISTING: crates/mrtk-io/src/bias_sinex.rs parses DSB-style (code1/code2 pairs) — needs extension or verification for OSB single-code lines (check whether it already handles them — the struct has code1/code2 which fits DSB not OSB).

UPSTREAM APPLICATION (mrtk_ppp.c corr_meas, lines ~762-800):
- osb_sel_code(nav, sat, sys, code, is_phase) selects the OSB slot matching the observation code
- phase: L += nav->osb.spb[sat-1][cp]; code: P += nav->osb.scb[sat-1][cc] — sign note: OSB stored negated upstream (udsatcb/udsatpb apply *=-1 when loading), so adding yields measurement-minus-bias
- receiver OSB (rsatcb or rsyscb system fallback) added to code; unbias option gates
- NS→m conversion (×CLIGHT/1e9) — verify where upstream converts
- after biases applied, float ambiguities become integer-recoverable → ppp_amb_ILS fixes WL/NL — that's the AR engine proper (large)

INTERMEDIATE MILESTONE before full AR: apply satellite+receiver OSB to measurements and verify the float solution IMPROVES (bias-free code/phase consistency) — measurable via postfit RMS reduction vs C reference. This validates the bias pipeline before building the integer resolution engine.
