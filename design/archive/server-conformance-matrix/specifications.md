# Delta Specifications: Golden vectors, contract tests and cross-OS CI matrix

## Conformance suite (server-conformance-matrix)

- One shared golden fixture module, `tests/common/golden.rs` <!-- planned-artifact --> declared through `tests/common/mod.rs` <!-- planned-artifact -->, is the single copy this delta maintains of the vectors and canonical JSON asserted by RQ-SRV-020; both `tests/golden_vectors.rs` and `tests/contract_matrix.rs` reach it with `mod common;`. Its values are transcribed from `./INTERFACE.md` §15.1/§15.2 and gated by `T-golden-provenance`, because this binary-only package has no lib target for `tests/` to import and integration-test files cannot import each other; the protocol-core member keeps its own `payload` unit-test digests (RQ-SRV-002/003). The baseline `tests/conformance.rs` and `tests/selftest_discovery.rs` stay authoritative for the cases they already assert; `tests/contract_matrix.rs` adds only the cases they do not cover (RQ-SRV-020).
- Integration tests obtain the binary path from Cargo's test harness, start it on an ephemeral listener and drive HTTP/1.1 requests over a real socket for every case in [[F-SCM-server-case-scope]] that concerns wiring (RQ-SRV-020). The selftest case invokes `mapfi-server selftest` as a CLI and parses its JSON, asserting the added `all_ok` field from [[F-SCM-all-ok]] rather than writing a second report (RQ-SRV-020).
- Pure helpers (fixture expansion, byte and JSON comparison) are unit-tested in `#[cfg(test)] mod tests` without sockets or clocks and gated by `T-helper-units`; the expansion helper maps a compact fixture entry (expected opening bytes, payload length and full-body hash) to the comparison form without generating payload bytes, so no assertion reimplements the generator under test (RQ-SRV-020).
- Concurrency cases open parallel connections and compare the observed outcome with [[F-SCM-download-cap]] (RQ-SRV-020).
- The harness starts the binary with `--port 0` and reads the bound `ip:port` from the startup line (RQ-SRV-001); it asserts the hello listener and the SRV record both advertise that address (`./INTERFACE.md` §2.5, §11; RQ-SRV-020).
- The degraded case is CI-only: `T-ci-restricted-host` binds UDP 5353 without `SO_REUSEADDR`/`SO_REUSEPORT` before the binary starts, so the binary's own bind fails, and asserts the HTTP path and the selftest `discovery` entry; the local observer binds 5353 only with the reuse options, never exclusively ([[F-SCM-restricted-host]], RQ-SRV-020). T-discovery-cases reads TXT/SRV/A/AAAA by joining the mDNS group on UDP 5353 and parsing the responder's responses with the capture helper in `tests/contract_matrix.rs` <!-- planned-artifact -->; it imports no responder code (RQ-SRV-020).

## Cross-OS CI matrix (server-conformance-matrix)

- A single workflow defines the Tier-1 job matrix from [[F-SCM-tier1-targets]] and a best-effort job set from [[F-SCM-tier2-policy]]; jobs share the same fixture module and invoke the same case filters (RQ-SRV-021). <!-- env: ENV-010 -->
- Every Tier-1 job runs the rule's gates, the golden fixtures and one real-socket smoke case, then asserts [[F-SCM-all-ok]] (RQ-SRV-021). Each job provides the `timeout 300s` wrapper rather than assuming it: the macOS jobs install coreutils (Homebrew's `gtimeout`, the rule's substitution when `timeout` is absent) and the coverage job installs the `llvm-tools-preview` component or exports `LLVM_COV`/`LLVM_PROFDATA`; the Windows jobs run under Git Bash (`shell: bash`) and bound each gate with the job's `timeout-minutes`. `fail-fast` is off, and a Tier-2 failure cannot fail the run (RQ-SRV-021).
- The restricted-host job binds UDP 5353 on `0.0.0.0` without `SO_REUSEADDR`/`SO_REUSEPORT` before the binary starts, so the binary's reuse-enabled bind fails and `discovery` reports degraded; it and the Windows smoke job assert [[F-SCM-restricted-host]] and [[F-SCM-windows-first-run]] respectively, the Windows job using loopback HTTP and the CLI selftest and creating no firewall rule (RQ-SRV-021). <!-- env: ENV-010 -->
- Coverage is produced by the rule's coverage gate over the same fixture run; no second, smaller test set feeds it (RQ-SRV-021). <!-- env: ENV-009 -->

## First-run and no-data verification (server-conformance-matrix)

- The user-facing guide is `docs/windows-first-run.md` <!-- planned-artifact -->; its operator-facing counterpart is `operational-guides/windows-first-run.md` <!-- planned-artifact -->. The procedure states the [[F-SCM-windows-first-run]] path and points at the Windows smoke row for evidence (RQ-SRV-022).
- The no-data tests snapshot the config directory, the run's stdout and stderr, and an isolated temporary working directory before a full endpoints-plus-selftest run and diff afterwards, allowing only the stable id and asserting [[F-SCM-no-client-data]] (RQ-SRV-022). The binary writes no log file, and because the run's working directory is that temp directory, build and coverage artefacts stay out of the comparison (RQ-SRV-022).

## Cross-cutting concerns (server-conformance-matrix)

- Portability: no test helper shells out to an OS discovery utility and no path is hardcoded; the CI job exports the coverage backend variables the rule's platform facts require (RQ-SRV-021).
- Logging: test output carries no payload or client identity; diagnostics come from the binary's existing degraded path (RQ-SRV-020, RQ-SRV-022).
- Lane: full — the matrix spans independent verification surfaces and consumes two upstream members (RQ-SRV-021).

## New surface

- `tests/common/golden.rs` <!-- planned-artifact -->, declared through `tests/common/mod.rs` <!-- planned-artifact --> — shared golden fixture module: the §15.1 payload values and the §15.2 hello/error JSON transcribed from `./INTERFACE.md`.
- `golden_payload_cases() -> &'static [(&'static str, usize, &'static str)]` (opening-bytes hex, payload length, full-body hash) and `golden_hello_error() -> (&'static str, &'static str)` — the fixture entry points of the shared golden fixture module.
- `tests/golden_vectors.rs` <!-- planned-artifact --> — golden assertions over the shared fixture module.
- `tests/contract_matrix.rs` <!-- planned-artifact --> — server-side contract cases driven through the real binary.
- `contract_matrix`, `selftest_verdict` — case runners.
- `tests/no_client_data.rs` <!-- planned-artifact --> — post-run config/stdout/stderr/disk scan.
- `no_client_data_after_full_run` — scan entry point.
- `.github/workflows/ci.yml` <!-- planned-artifact --> — Tier-1, Tier-2, restricted-host and Windows jobs.
- `docs/windows-first-run.md` <!-- planned-artifact --> — user-facing first-run guide.
- `all_ok` — the field added to the protocol-core selftest JSON report, restating its report-level `ok` predicate.
