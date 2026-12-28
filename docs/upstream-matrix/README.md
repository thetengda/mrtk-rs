# Upstream b9bf test matrix

Compatibility anchor: MRTKLIB `develop @ b9bf8206` — 448 ctest entries, 114 `utest_*`.

Files:

- `b9bf-ctest-N.txt`: clean numbered `ctest -N` inventory captured from a fresh upstream b9bf CMake configure on 2026-12-28.
- `b9bf-matrix.csv`: canonical row-level reproduction ledger. One row per upstream ctest entry.

## Status semantics

`row_status` is intentionally strict:

- `pass`: the upstream official semantic equivalent is executable from this repository and the linked evidence passes.
- `partial`: substantial lane evidence exists, but the row is not fully reproduced, is manual-only, depends on ignored/external data, or is not byte/semantic equivalent at the required precision.
- `missing`: the behavior or harness is absent, or the row is known to fail.
- `not_applicable`: upstream-only fixture/setup/cleanup/checker-harness infrastructure with no independent Rust reproduction target.
- `unaudited`: no row-level audit has been recorded. This is the default and must not be read as pass or fail.

`family_status` is only the coarse inherited state summarized in `COVERAGE.md`; it is context, not row-level evidence. A row may be promoted only when `evidence` names a committed test/oracle, a reproducible command, or a ledger entry with the upstream comparator and result.

## Update rules

1. Never delete or reorder the 448 upstream rows except when the compatibility anchor changes.
2. Do not silently mix post-b9bf upstream tests into this matrix; those belong in roll-forward tracking.
3. Do not claim byte equality when the evidence is an official tolerance checker or near-byte equality; record the exact comparator in `notes`.
4. Rows depending on external datasets or `#[ignore]` tests may be at most `partial` unless CI or a documented reproducible command executes them.
5. Manual evidence must include date, upstream commit, command, comparator, and result in `ledger.md` or a committed provenance file before it is linked here.

The initial 2026-12-28 import is conservative: behavior rows are `unaudited` until their existing evidence is mapped row by row. This avoids converting family-level progress into unproven row-level claims.
