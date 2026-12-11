# Selftest report format and missing-header behaviour

## Status
Proposed

## Context
`INTERFACE.md` §10 requires `mapfi-server selftest` to print a JSON conformance
report but leaves the schema open, and §3 permits either a development-build 200
or a production-build 426 for a request missing `X-Mapfi-Protocol`. This delta
ships one binary with no build profile, so both need one deterministic behaviour
that selftest can assert <!-- env: ENV-001 -->.

## Decision
Selftest prints one object with `protocol` ([[F-SRV-protocol]]), a top-level `ok`
and a `checks` array, and exits `0` only when `ok` is true; the field table is in
`specifications.md#selftest-json-report`. A request missing `X-Mapfi-Protocol` is
answered `426 unsupported_version`; a present but unsupported value is answered
the same way.

## Consequences
- Positive: one report schema and one missing-header behaviour to test on every
  OS, so the conformance check is unambiguous.
- Negative: the contract's dev-build allowance is not exercised here;
  non-normative: a future dev-only build would need its own scope item and test
  row under RQ-SRV-004.
