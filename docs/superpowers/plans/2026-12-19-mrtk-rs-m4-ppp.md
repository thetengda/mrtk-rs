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
