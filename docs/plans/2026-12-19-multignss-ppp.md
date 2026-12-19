# Multi-GNSS PPP breadth milestone — execution plan

## Context

SPP (mm-level single-system, 8cm multi-GNSS), RTK (6mm), PPP float (noise median 0.021m,
steady-state 7.6cm vs upstream OSB reference) all aligned. utest parity 22/33. The PPP
engine is currently GPS-only dual-frequency; upstream runs the full constellation with
nx=674 states. sigplan landed (slot tables, code priorities, sigcfg) — the structural
prerequisite. This milestone extends PPP to all systems + frequencies per upstream.

## Upstream reference points (mrtklib develop)

- state layout: `NR = NP+NC+NT+NI+N3+N4`, `NB = NF*MAXSAT`, per-system clock states
  (NSYS+1 incl BDS2/BDS3 split), per-system 3rd/4th-freq receiver biases
- EFACT measurement weighting per system (GLO 1.5, SBS 3.0) — DONE in ppp_varerr
- GLONASS: FDMA per-satellite frequency in measurement model + glo ifb states
  (VAR_GLO_IFB), code-phase bias handling
- slot resolution via `mrtk_sigplan_resolve` — currently identity but keyed by plan
- frequency count from `opt.nf` with NF(opt) macro semantics

## Execution order

1. **NFREQ widening audit** — my obs struct is NFREQ=3 fixed (upstream too: NEXOBS=0).
   PPP_NFREQ=4 upstream uses up to 4 frequencies for PPP — but with NFREQ=3 storage the
   practical ceiling is 3. verify upstream actually resolves slot 3+ for PPP (E6 etc.)
   or whether NF=2/3 covers everything in practice. record in ledger.
2. **multi-system clock states** — extend NC handling: audit vs upstream IC() layout.
3. **GLO in PPP** — FDMA frequencies in varerr/measurement + ifb states
4. **multi-frequency** — 3rd frequency bias states N3/N4
5. golden benchmark: upstream multi-GNSS PPP reference on the ECJ02 dataset extended
   to full constellation, epoch-by-epoch parity harness (existing infrastructure)

## Verification

- existing: PPP_DEBUG_V layer tracing, C-trace ground truth extraction
- new: upstream multi-GNSS reference via mrtk post with full navsys
- acceptance: epoch noise/accuracy parity within the same envelope as the GPS-only lane

## Deferred explicitly

- CLAS/PPP-RTK engines, VRS — later milestones
- RINEX4 cnav parsing (t_rinex4) — parallel parser breadth item
- TOML options system — needed for the CLI milestone

## Completion status (2026-12-19)

All 5 items landed. Multi-GNSS PPP parity vs upstream navsys=31 reference: 119/119 epochs,
mean3d 0.297m / median 0.198m steady-state — locked in golden_ppp_series multi-lane block.
Key structural findings recorded in ledger: upstream EST-mode effectively uses only GPS+GLO
on this dataset (slot-2 2nd-bands can't init iono states); my chain reproduces this through
the same gate. GPS-only lane regression-free (0.076m unchanged). Open fidelity gaps:
GLO chain trace-level verification, cold-start epoch0, 0.297-vs-0.076 gap instrumentation deep-dive.
