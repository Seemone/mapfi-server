# Delta Specifications: Golden vectors, contract tests and cross-OS CI matrix

## Conformance suite (server-conformance-matrix)

- One shared golden fixture module at `tests/common/golden.rs` <!-- planned-artifact --> is the single source for the vectors and canonical JSON asserted by RQ-SRV-020; both `tests/golden_vectors.rs` and `tests/contract_matrix.rs` include it. It reuses the payload golden values the protocol-core member writes for RO-1 (RQ-SRV-002/003) rather than retranscribing them, and adds only the canonical hello/error JSON goldens: this is the reuse branch of RL-001, and the protocol-core member keeps its payload unit tests.
- Integration tests obtain the binary path from Cargo's test harness, start it on an ephemeral listener and drive HTTP/1.1 requests over a real socket for every case in [[F-SCM-server-case-scope]] that concerns wiring (RQ-SRV-020). The selftest case invokes `mapfi-server selftest` as a CLI and parses its JSON, asserting the added verdict from [[F-SCM-all-ok]] rather than writing a second report (RQ-SRV-020).
- Pure helpers (fixture expansion, byte and JSON comparison) are unit-tested in `#[cfg(test)] mod tests` without sockets or clocks and gated by `T-helper-units`; the expansion helper maps a compact fixture entry (expected opening bytes, payload length and full-body hash) to the comparison form without generating payload bytes, so no assertion reimplements the generator under test (RQ-SRV-020).
- Concurrency cases open parallel connections and compare the observed outcome with [[F-SCM-download-cap]] (RQ-SRV-020).
- The harness picks a free TCP port and passes it to the binary as `MAPFI_PORT`; it asserts the hello listener and the SRV record both advertise that port (`./INTERFACE.md` §2.5, §11; RQ-SRV-020).
- The degraded case forces the multicast bind failure described in [[F-SCM-restricted-host]] and asserts the HTTP path and the selftest `discovery` entry. T-discovery-cases reads TXT/SRV/A/AAAA by joining the mDNS group on UDP 5353 and parsing the responder's responses with the capture helper in `tests/contract_matrix.rs` <!-- planned-artifact -->; it imports no responder code (RQ-SRV-020).

## Cross-OS CI matrix (server-conformance-matrix)

- A single workflow defines the Tier-1 job matrix from [[F-SCM-tier1-targets]] and a best-effort job set from [[F-SCM-tier2-policy]]; jobs share the same fixture module and invoke the same case filters (RQ-SRV-021). <!-- env: ENV-010 -->
- Every Tier-1 job runs the rule's gates, the golden fixtures and one real-socket smoke case, then asserts [[F-SCM-all-ok]] (RQ-SRV-021). The gate commands' `timeout 300s` wrapper is substituted per OS: `gtimeout` on macOS and GNU `timeout` on the Windows jobs, which run under Git Bash (`shell: bash`). `fail-fast` is off, and a Tier-2 failure cannot fail the run (RQ-SRV-021).
- The restricted-host job and the Windows smoke job assert [[F-SCM-restricted-host]] and [[F-SCM-windows-first-run]] respectively; the Windows job uses loopback HTTP and the CLI selftest and creates no firewall rule (RQ-SRV-021). <!-- env: ENV-010 -->
- Coverage is produced by the rule's coverage gate over the same fixture run; no second, smaller test set feeds it (RQ-SRV-021). <!-- env: ENV-009 -->

## First-run and no-data verification (server-conformance-matrix)

- The user-facing guide is `docs/windows-first-run.md` <!-- planned-artifact -->; its operator-facing counterpart is `operational-guides/windows-first-run.md` <!-- planned-artifact -->. The procedure states the [[F-SCM-windows-first-run]] path and points at the Windows smoke row for evidence (RQ-SRV-022).
- The no-data tests snapshot the config directory, log sink and working directory before a full endpoints-plus-selftest run and diff afterwards, allowing only the stable id and asserting [[F-SCM-no-client-data]] (RQ-SRV-022).

## Cross-cutting concerns (server-conformance-matrix)

- Portability: no test helper shells out to an OS discovery utility and no path is hardcoded; the CI job exports the coverage backend variables the rule's platform facts require (RQ-SRV-021).
- Logging: test output carries no payload or client identity; diagnostics come from the binary's existing degraded path (RQ-SRV-020, RQ-SRV-022).
- Lane: full — the matrix spans independent verification surfaces and consumes two upstream members (RQ-SRV-021).

## New surface

- `tests/common/golden.rs` <!-- planned-artifact --> — shared golden fixture module: the §15.1 payload values reused from the protocol-core member and the §15.2 hello/error JSON.
- `tests/golden_vectors.rs` <!-- planned-artifact --> — golden assertions over the shared fixture module.
- `golden_payload_cases`, `golden_hello_error` — fixture assertion entry points.
- `tests/contract_matrix.rs` <!-- planned-artifact --> — server-side contract cases driven through the real binary.
- `contract_matrix`, `selftest_verdict` — case runners.
- `tests/no_client_data.rs` <!-- planned-artifact --> — post-run config/log/disk scan.
- `no_client_data_after_full_run` — scan entry point.
- `.github/workflows/ci.yml` <!-- planned-artifact --> — Tier-1, Tier-2, restricted-host and Windows jobs.
- `docs/windows-first-run.md` <!-- planned-artifact --> — user-facing first-run guide.
- `all_ok` — verdict field added to the protocol-core selftest JSON report.
