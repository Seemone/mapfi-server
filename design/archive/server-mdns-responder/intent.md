# In-process pure-Rust mDNS responder
<!-- intent: confirmed 2026-12-11 sha256:558fd7abc9fd5fe3 -->

## Problem

INTERFACE.md §2 requires zero-config discovery via Bonjour, and §10 forbids any OS daemon, utility or admin step. A responder must live inside the server process and work on every Rust-supported OS that provides UDP multicast.

## Outcome

- The server publishes PTR, SRV, TXT, A and AAAA records for its own instance with the exact TXT order, TTLs, cache-flush bits and per-interface address rules of INTERFACE.md §2.
- Name probing, conflict suffixes, two startup announcements, 60 s refresh, immediate refresh on interface/IP change and a goodbye packet on clean shutdown all work in-process.
- When UDP 5353 cannot be bound, the server stays up in HTTP-only mode with a clear diagnostic, and this degraded state is visible in selftest.
- No OS utility, native Bonjour/Avahi service or privilege escalation is involved in the default path.

## Baseline and rules

Greenfield against the current trunk; normative baseline is `INTERFACE.md` §2 and §10. Rule: `rust-developer`. The global `CLAUDE.md` instructions apply to every session.

## Footprint

**Adds or changes:** the in-process mDNS responder, record construction and TXT ordering, probing/announce/refresh/goodbye lifecycle, interface enumeration and the HTTP-only fallback.
**Relies on:** config and stable `server_id` from the protocol-core member — TXT `id` and the instance name must come from the same persisted identity; the contract's DNS record shapes.
**Out of scope:** the HTTP endpoints themselves, the Swift `NWBrowser` side, cross-OS CI, native Bonjour/Avahi adapters (feature flags only, never required).

## Constraints and quality

No cross-interface spoofing; link-local, loopback and APIPA addresses omitted unless they are the only usable ones; SRV advertises the actual bound port; QU queries answered unicast. Multicast availability is detected at runtime, not by compile-time OS checks. Rust developer gates must be green, including tests for TXT construction without a socket and for degraded startup.

## Priority and lane

Priority high. Full lane: a new subsystem with a large contract surface and no existing implementation to modify.

## Decisions

- Pure-Rust in-process responder is the default — native Bonjour/Avahi adapters rejected: INTERFACE.md §10 forbids OS daemons and privileged installs · accepted
- HTTP-only fallback on bind failure — crashing or refusing to start rejected: manual discovery must keep working · accepted
- Full lane — light lane rejected: discovery lifecycle and record rules are several independent behaviours · accepted

## Open questions

None.

## Amendments
