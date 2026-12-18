# mrtk-rs M2 Implementation Plan — SPP engine

**Goal:** iterative least-squares single point positioning matching MRTKLIB `pntpos` numerically, validated end-to-end on real IGS data against the C reference.

**Scope:** broadcast-ephemeris SPP only (no SBAS/SSR), GPS+GLO+GAL+CMP multi-system with per-system clock offset states, iono (Klobuchar) + trop (Saastamoinen) corrections, elevation weighting, iterative convergence, DOP output. RAIM/velocity/Doppler deferred.

**Key fidelity sources (mrtk_spp.c / mrtk_eph.c / mrtk_coords.c):** satposs transmission-time chain, geodist sagnac, satazel, rescode H/v assembly incl. rank-deficiency constraints (var 0.01), LSQ normal equations in estpos, varerr elevation model.

**Tasks:**
1. coord extras: geodist/satazel/dops (golden-pinned)
2. ephclk + transmission-time satposs chain in mrtk-nav
3. prange with TGD correction + varerr
4. rescode residual/H assembly + estpos LSQ iteration
5. pntpos driver: epoch loop over real ECJ02 data, compare vs C reference positions (golden fixture per epoch, tolerance 1e-6 m)
