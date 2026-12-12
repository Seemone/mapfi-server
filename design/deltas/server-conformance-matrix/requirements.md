# Delta Requirements: Golden vectors, contract tests and cross-OS CI matrix

## Added

- **RQ-SRV-020** The conformance suite asserts the frozen payload vectors of `./INTERFACE.md` §15.1 at or above `min_bytes` through the binary and the sub-`min_bytes` 16-byte vector at generator level (`src/protocol.rs::test_T_download_exact_unit_golden_payloads`), the canonical hello/error JSON of §15.2, and covers the server-side contract cases of §15.3: T-01…T-15 and T-19 plus the server halves of T-16, T-20 and T-24; T-17, T-18 and T-21…T-23 stay app-side {#F-SCM-server-case-scope}. Wiring cases drive the real `mapfi-server` binary over real sockets; pure fixture and payload helpers are unit-tested without sockets. No endpoint, TXT record or wire value changes: the contract stays at protocol `1` {#F-SCM-contract-version}. The server accepts at most four concurrent downloads and answers a fifth with `503 busy` {#F-SCM-download-cap}. This delta adds one `all_ok` field to the existing selftest report owned by the protocol-core member (`src/cli.rs`, RQ-SRV-005), computed by `all_ok(checks: &[SelftestCheck], discovery: Option<&SelftestCheck>) -> bool`: it restates the report-level `ok` predicate — true exactly when every `checks[].ok` is true with the `discovery` entry present and ok — and exists so that predicate can be exercised on a synthetic `checks` vector, including the absent-`discovery` case no real report emits; the top-level `ok`, its RQ-SRV-005 meaning and its exit status are unchanged, and no second report is created {#F-SCM-all-ok}.
  - **Tags**: `guide:conformance`, `protocol-1`, `testing`
  - **Falsifier**: A suite that unit-tests the generator in-process without starting the binary passes golden checks but misses the real-socket status and cap cases — ruled out by test row `T-wiring-binary`.

- **RQ-SRV-021** The CI matrix builds, unit-tests and smoke-tests Linux x86_64 glibc, Linux x86_64 musl, Linux aarch64, macOS x86_64, macOS aarch64 and Windows x86_64 from one unmodified source tree and contract {#F-SCM-tier1-targets}. <!-- env: ENV-010 --> FreeBSD, NetBSD and OpenBSD are best effort: their jobs may fail without blocking the matrix, and a Tier-2 host without multicast falls back to HTTP-only — the binary stays up serving HTTP with `discovery` degraded — asserted by `T-ci-tier2`'s restricted start on the same mechanism as `T-ci-restricted-host` {#F-SCM-tier2-policy}. A host where UDP 5353 cannot bind is a supported restricted-multicast case: the binary stays up serving HTTP and selftest reports degraded {#F-SCM-restricted-host}. Rust developer gates run green on the same fixture as the contract suite, with coverage clearing the rule's overall and per-file floors and no separate permissive fixture. <!-- env: ENV-009 -->
  - **Tags**: `guide:ci`, `portability`, `full-lane`
  - **Falsifier**: A matrix that adds a per-OS fork, skips the musl and Windows smoke jobs, or reads a fallback diagnostic without asserting HTTP-only operation still passes a Linux-only golden run — ruled out by `T-ci-tier1` and `T-ci-restricted-host`. <!-- env: ENV-008 -->

- **RQ-SRV-022** After a full endpoints-and-selftest run, the config file, stdout and stderr, and disk hold no measurement or client data and no new files beyond the stable server id; the binary writes no log file {#F-SCM-no-client-data}. First-run Windows documentation names UDP 5353 and the advertised TCP port and gives a user-level allow path needing no privilege escalation, elevated prompt or admin-only install step {#F-SCM-windows-first-run}; the Windows smoke job certifies that path without creating a firewall rule. <!-- env: ENV-010 -->
  - **Tags**: `guide:windows-first-run`, `data-safety`
  - **Falsifier**: A binary that writes the downloaded payload hash into a debug log passes the contract cases but fails the post-run scan — ruled out by test row `T-no-data-logs`. <!-- env: ENV-008 -->

## Modified (overrides baseline)

None.

## Removed

None.

## Relied-on requirements (read-only)

Companion to `footprint.assumes`; these ids land with the earlier roadmap members and are read-only here.

- `RQ-SRV-001` — relied upon unchanged (CLI flags and config precedence the fixture drives).
- `RQ-SRV-002` — relied upon unchanged. <!-- env: ENV-008 -->
- `RQ-SRV-003` — relied upon unchanged. <!-- env: ENV-008 -->
- `RQ-SRV-004` — relied upon unchanged. <!-- env: ENV-008 -->
- `RQ-SRV-005` — relied upon unchanged; this delta only adds the `all_ok` field to its report (`src/cli.rs`, owned by `server-protocol-core`).
- `RQ-SRV-010` — relied upon unchanged. <!-- env: ENV-008 -->
- `RQ-SRV-012` — relied upon unchanged. <!-- env: ENV-008 -->
