# mrtk-rs

A faithful Rust evolution of MRTKLIB/RTKLIB GNSS positioning algorithms: SPP, RTK, PPP and PPP-AR.

Core numeric algorithms are fidelity ports of [MRTKLIB](https://github.com/h-shiono/MRTKLIB), numerically checked against the C reference implementation. The active compatibility anchor is `develop @ b9bf8206` (the 448-test upstream matrix); newer upstream `develop` changes are tracked as roll-forward work rather than silently mixed into the baseline. MRTKLIB descends from RTKLIB (T. Takasu), MALIB (JAXA), MADOCALIB, CLASLIB and RTKLIB demo5. The upstream BSD 2-Clause copyright notice, conditions, and disclaimer are retained in `LICENSE-MRTKLIB`; see `NOTICE` for how upstream-ported and original Rust portions are attributed.

Original Rust implementation work is licensed under either of MIT or Apache-2.0 at your option; ported upstream portions remain subject to the BSD 2-Clause terms in `LICENSE-MRTKLIB`.

**Status: active fidelity port.** Implemented areas include the data/products layer, SPP, RTK, PPP/PPP-AR, substantial PPP-RTK/VRS consumption lanes, post-processing drivers, receiver/protocol fragments, realtime rtksvr replay lanes, `l6extract`, and a first raw-to-RINEX `convert` slice. This is not yet a complete MRTKLIB replacement: application subcommands beyond `post`/`l6extract`/`convert`, the rest of the conversion matrix, SSR generation, several correction/data products, full raw/RTCM/network coverage, and parts of the upstream test matrix remain unaligned. See `COVERAGE.md` for the authoritative gap matrix and `ledger.md` for evidence and exceptions.
