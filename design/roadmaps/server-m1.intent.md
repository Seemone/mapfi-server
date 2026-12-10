# Roadmap server-m1
<!-- intent: confirmed 2026-12-10 sha256:e1d49139f0b233f4 -->

## Problem

The MapFi measurement server does not exist yet. SPEC.md M1 requires one self-contained Rust binary that serves the frozen v1 wire contract on every Tier-1 OS with no OS daemon, utility install or privileged step. Both apps are built against INTERFACE.md v1.1.0, so the server side needs a coherent set of independent, rebasable deltas before implementation starts.

## Outcome

- RO-1: The v1 protocol core is implemented and green: stable config and `server_id`, `/v1/hello`, `/v1/ping`, `/v1/download` with the deterministic xorshift64* payload, byte clamping, version echo and the full error envelope, proven by `cargo test` and `mapfi-server selftest`.
- RO-2: Discovery is in-process and portable: a pure-Rust mDNS responder publishes PTR/SRV/TXT/A/AAAA in contract order, probes names, announces, refreshes and sends goodbye, and degrades to HTTP-only with a clear diagnostic when UDP 5353 cannot be bound.
- RO-3: The unchanged binary passes the conformance matrix: golden payload hashes and the server-side T-01…T-24 cases, Tier-1 build plus smoke (Linux glibc/musl x86_64 + aarch64, macOS, Windows x86_64), Tier-2 best effort, and no client data persisted or logged.

## Baseline and rules

Greenfield server repo at its current head; normative baseline is `INTERFACE.md` v1.1.0 and `SPEC.md` M1. Rule: `rust-developer` (Rust stable 1.85, clippy/rustfmt/llvm-cov). Standards: global `CLAUDE.md` and the repo READMEs.

## Footprint

**Adds or changes:** the Rust server binary, config and stable identity, HTTP handlers, in-process mDNS responder, selftest, golden/contract tests and the cross-OS CI matrix.
**Relies on:** the frozen v1 contract (TXT order, endpoints, error codes, measurement semantics and payload vectors) and the Rust developer rule's gates.
**Out of scope:** the Swift app, WiFi measurement logic, link/heatmap/floor features, `/v1/upload`, TLS, authentication, UDP probing, server-side storage and Internet calls.

## Constraints and quality

INTERFACE.md §10 portability rules bind every delta: no OS utility or daemon, no hardcoded paths, no OS-specific APIs in shared code, runtime multicast detection, and HTTP-only fallback on restricted hosts. The rust-developer gates (clippy `-D warnings`, rustfmt, `cargo check`, tests, >=80% overall / >=70% per-file coverage) run on every member. No measurement or client data in logs or config.

## Priority and lane

Priority high. Full lane. Round pool 12 for the member deltas.

## Decisions

- Server scope is M1 only; all app-side milestones are separate work — a server roadmap covering the app was rejected: the request names the server component · stated
- Rust stable 1.85 with cargo, clippy, rustfmt and cargo-llvm-cov — another toolchain or coverage backend rejected: the rule was smoke-tested on these · accepted
- Three deltas with a 12-round pool (~4 each) — one monolithic delta rejected: protocol, discovery and portability have independent footprints · accepted

## Open questions

None.

## Amendments
