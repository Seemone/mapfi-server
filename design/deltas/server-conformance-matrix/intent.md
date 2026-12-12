# Golden vectors, contract tests and cross-OS CI matrix
<!-- intent: confirmed 2026-12-11 sha256:ffec2e4a1bcc6165 -->

## Problem

M1 exits only when the same unmodified binary builds, advertises and passes `mapfi-server selftest` on every Tier-1 target, and when golden payload hashes and the server-side contract cases pass byte-for-byte. Nothing in the greenfield repo proves that yet.

## Outcome

- Golden vectors for the payload generator and the canonical hello/error JSON are implemented as tests and pass on every Tier-1 OS.
- The server-side cases of the T-01…T-24 matrix are covered, including clamped/duplicate bytes, 404/405/426/503, concurrent-download cap, warm-up then measured download and degraded discovery.
- The suite asserts that a full run of the endpoints and selftest writes no measurement or client data to config, logs or disk.
- A CI matrix builds and smoke-tests Linux glibc and musl x86_64, Linux aarch64, macOS and Windows x86_64; Tier-2 targets are best effort and a restricted-multicast host still satisfies the HTTP-only rule.
- First-run Windows firewall documentation exists and requires no privilege escalation or admin-only install step.

## Baseline and rules

Greenfield against the current trunk; normative baseline is `INTERFACE.md` §10, §15 and the M1 exit checklist in `SPEC.md`. Rule: `rust-developer`. The global `CLAUDE.md` instructions apply to every session.

## Footprint

**Adds or changes:** golden-vector and contract test suites, the all-ok verdict added to the protocol-core selftest report, the CI workflow and the cross-OS verification matrix, and firewall/first-run documentation.
**Relies on:** the HTTP handlers and selftest from the protocol-core member; the responder and its degraded mode from the mDNS member — conformance exercises both.
**Out of scope:** the app-side M1 spikes and Swift tests, adding new endpoints or changing the wire protocol, adding client-data persistence and Internet calls.

## Constraints and quality

No protocol change is allowed to make a test pass: the contract is frozen at protocol 1. Tests must run against the real binary and real sockets where the case is about wiring; unit tests cover pure logic. Rust developer gates must be green, with coverage from the same fixture.

## Priority and lane

Priority high. Full lane: verification spans independent platforms and depends on both earlier members.

## Decisions

- Same binary and contract on every target — per-OS forks or relaxed wire checks rejected: the portability contract requires one binary · accepted
- Tier-2 best effort — blocking on every BSD rejected: the contract matrix marks them best effort · accepted
- Full lane — light lane rejected: several independent verification surfaces and two upstream members to consume · accepted

## Open questions

None.

## Amendments
