# v1 HTTP protocol core, config and selftest
<!-- intent: confirmed 2026-12-11 sha256:b724ec7ead8675c5 -->

## Problem

The server repo is greenfield: no binary, no config, no HTTP service. M1 needs the frozen v1 wire contract implemented by one self-contained Rust process before the app can probe it or the discovery layer can advertise it.

## Outcome

- One binary serves `/v1/hello`, `/v1/ping` and `/v1/download` with the exact statuses, headers, JSON fields and byte rules of INTERFACE.md §3–§4.
- A stable `server_id` and all config live in a cross-platform config directory with the documented precedence; no client data is stored or logged.
- The deterministic xorshift64* payload matches the golden vectors, byte parsing clamps and rejects as specified, and every error response carries the envelope and echoed protocol header.
- `mapfi-server selftest` starts an ephemeral listener, exercises the endpoints and prints the JSON conformance report.

## Baseline and rules

Greenfield against the current trunk; normative baseline is the repo's `INTERFACE.md` v1.1.0 and `SPEC.md` M1. Rule: `rust-developer` (Rust stable 1.85, clippy/rustfmt/llvm-cov). The global `CLAUDE.md` instructions apply to every session.

## Footprint

**Adds or changes:** config and stable identity; hello/ping/download handlers; deterministic payload and byte parsing; error model and version echo; selftest command and its JSON report format.
**Relies on:** nothing in trunk yet — this is a greenfield delta; it relies on the frozen contract as its specification, not as a baseline requirement.
**Out of scope:** mDNS discovery, cross-OS CI, the Swift app, upload/TLS/auth, UDP probing and server-side storage.

## Constraints and quality

INTERFACE.md §3–§7 bind the wire behaviour; §10 portability rules bind the implementation (no OS utility, daemon, hardcoded path or privileged install). Rust developer gates must be green: clippy `-D warnings`, rustfmt, `cargo check`, tests, >=80% overall and >=70% per-file coverage. No measurement or client data in config or logs.

## Priority and lane

Priority high. Full lane: a greenfield subsystem with several independent requirements and no existing baseline to lean on.

## Decisions

- Rust stable 1.85 with cargo, clippy, rustfmt and cargo-llvm-cov — another toolchain rejected: the developer rule was smoke-tested on these · accepted
- Full lane — a single-round light lane rejected: multiple independent requirements in a greenfield subsystem · accepted
- `INTERFACE.md` is the sole wire source of truth — re-deriving behaviour from the old Python server rejected: no such code exists in this repo · accepted

## Open questions

None.

## Amendments
