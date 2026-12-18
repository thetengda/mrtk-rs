# mrtk-rs

A faithful Rust evolution of MRTKLIB/RTKLIB GNSS positioning algorithms: SPP, RTK, PPP and PPP-AR.

Core numeric algorithms are fidelity ports of [MRTKLIB](https://github.com/h-shiono/MRTKLIB) (`develop @ b9bf8206`), validated numerically against the C reference implementation. MRTKLIB descends from RTKLIB (T. Takasu), MALIB (JAXA), MADOCALIB, CLASLIB and RTKLIB demo5; upstream copyright lines are retained in ported modules per the BSD 2-Clause license.

Licensed under either of MIT or Apache-2.0 at your option.

**Status: early development — workspace skeleton and data layer (M0/M1). Positioning engines land in M2–M4.**
