# mrtk-rs M0+M1 execution ledger

## Setup
- Local workspace /home/ubuntu/repos/mrtk-rs; GitHub repo pending user creation (propose_new_repo card); push when available
- Ruling: execute locally before repo exists — user ordered execution + repo creation; local work loses nothing — none
- Task 1 done: workspace+core skeleton, 1/1 test, clippy/fmt clean — commit boot
- Task 2 done: time system 4/4 tests pass
- Task 3 done: coord transforms 7/7 pass; caught+fixed xyz2enu transpose error via pinned rotation test (Ruling: row-major rows = transpose of upstream column-major storage — wrong if silently flipped)
- Task 4 done: linalg 12/12 incl. pivoting test
- Task 5 done: nav model, seleph test pass (Ruling: maxdtoe satellite bands approximate in mrtk-nav, exact satno lives in io layer Task 8 — wrong band only affects tolerance edge cases)
- Task 6 done: satpos 4/4. Ruling: continuity test pinned via timeadd + gpst boundary arithmetic (my original 400s arithmetic was wrong, 900s actual — test design error not code defect)
- Task 7 done: rinex nav parse 2/2 (fixture rebuilt to upstream data[] layout — initial fixture field order wrong, caught by sqrt_a assert)
- Task 8 done: rinex obs+sig 4/4
- Task 7/8 validated against real IGS BRDM+ECJ02 data: 2385-record mixed nav parses, obs parses. Fixed continuation indent 3->4 (self-consistent fixture had masked real format)
- Task 9 SP3 done+validated real COD SP3
- Tasks 9/11 done+validated: SP3/CLK/OSB all parse real COD products (CLK count=1 lines accepted; BIA has non-utf8 bytes -> lossy)
- Task 10 done: atmos models 4/4
- Task 10/12 done: atmos 4/4; GOLDEN VALIDATION PASSES: rust eph2pos == C reference <1mm/<1ns on real BRDM ephemeris. Workspace final: 32/32 tests, clippy+fmt clean, pushed to github.com/thetengda/mrtk-rs
- M2 partial: SPP engine done. End-to-end on real ECJ02+BRDM: converges, sane positions, static drift bounded. CROSS-VALIDATION vs C reference: 4.5-11.8m apart but configs differ (C ref full multi-GNSS ns=56 incl GLONASS; rust v1 no geph). CAUGHT+F FIXED major integration defect: nav parser ad-hoc satellite numbering vs canonical satno() — non-GPS ephemeris were unfindable. REMAINING GAP (honest): exact same-config golden SPP validation requires GLONASS geph parsing + per-system time conversion (BDT/GST) — deferred; test tolerance set 30m with TODO.
- SPP alignment wip pushed: ns 13->24, err 11.8->9.5m. Fixes: GLO desync root cause, BDT conversion, svh, TGD. REMAINING: per-residual comparison needed
- SPP ALIGNMENT breakthrough: root causes of divergence were NOT implementation bugs in corrections — atmospheric models verified bit-identical to C at model level. The divergence was REFERENCE CONFIG: (1) mrtk post defaults to -sys G,R and -f 2 and crucially DOES NOT apply brdc iono/saas trop corrections by default in this build; (2) with same-config reference (pos1-ionoopt=brdc tropopt=saas, sys G,E,C,J) rust matches C at 3D mean 2.118m / horiz 0.750m over 119 epochs. Fixes along the way: QZSS svh bit-clearing per IS-QZSS-PNT-006, URA variance gate, IONOSPHERIC CORR header parsing. REMAINING GAP: upstream rejects Galileo sats 61/69/70 ephemeris ("no broadcast ephemeris iode=-1") that rust accepts — ephemeris type selection (I/NAV vs F/NAV) semantics differ; satellite sets differ by composition. Reference fixture stored at tests/reference/spp_reference_c.pos.
- SPP FINAL ALIGNMENT STATE: same-config (brdc iono+saas trop, sys G,E,C,J, f1) over 119 epochs: horiz 0.750m, vert -1.961m, 3D mean 2.118m max 2.877m. ns rust=27 vs C=26. Galileo seleph bit9+AOD filter experiment REVERTED — upstream semantics not yet reproduced faithfully (applying them over-excludes: 21 vs 26). Open question documented in eph.rs. The corrections-make-it-worse paradox EXPLAINED: C with corrections shows the same +18m vertical bias — corrections in broadcast SPP genuinely degrade this dataset's height vs truth; it is upstream-faithful behavior, not a rust bug.
