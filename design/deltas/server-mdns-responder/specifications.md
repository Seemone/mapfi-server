# Delta Specifications: In-process pure-Rust mDNS responder

<!-- A pinned delta's specifications own mechanism and cite RQ-… for behaviour. -->

## System context

One process hosts both the HTTP listener and the in-process mDNS responder. The
frozen contract is `INTERFACE.md` v1.1.0 §2, §8, §10, §11 and §15; config and
the persisted identity are owned by the roadmap sibling `server-protocol-core`
(`RQ-SRV-001`, a read-only dependency). This delta adds record construction, the
probe/announce/refresh/goodbye lifecycle, interface enumeration and the
HTTP-only fallback; the HTTP endpoints, the Swift side, cross-OS CI and native
adapters stay out of scope. The trunk has no prior implementation
<!-- env: ENV-001 -->. Behaviour and literals are owned by `RQ-SRV-010` through
`RQ-SRV-012` and cited by id here.

## Component design

| Module | Responsibility | Calls |
|---|---|---|
| `src/discovery.rs` <!-- planned-artifact --> | responder state machine, runtime multicast capability, QU reply path | `records::build_txt`, `records::build_records`, `net::bind_multicast`, `net::eligible_interfaces` |
| `src/discovery/records.rs` <!-- planned-artifact --> | pure TXT and record builders, address eligibility | `net::eligible_interfaces` |
| `src/discovery/net.rs` <!-- planned-artifact --> | portable interface enumeration, multicast bind, unicast reply | `if-addrs`, `socket2` |
| `src/cli.rs` <!-- external-ref --> (planned-modified; owned by `server-protocol-core`) | selftest report gains one `discovery` check entry | `discovery::degraded_status` |

Data flow: the config identity (`RQ-SRV-001`) feeds `build_txt` and the instance
name; the HTTP listener's bound port is injected into SRV (`RQ-SRV-010`); the
eligible addresses are computed per interface before any multicast send. The
TXT builder takes no socket, so the no-socket test of `RQ-SRV-010` needs no
network.

## Record construction mechanism

For `RQ-SRV-010`, `build_txt` emits the strings in [[F-SMR-txt-order]] and
omits the optional value at its first empty field; it never appends an unknown
key ([[F-SMR-txt-contract]]). The `id` is the config `server_id` of
`RQ-SRV-001` and the instance name comes from that same identity, while the TXT
`name` is the configured display name ([[F-SMR-identity-source]]).
`build_records` yields PTR with cache-flush false and SRV/TXT/A/AAAA with
cache-flush true at [[F-SMR-ttl]], SRV priority [[F-SMR-srv-priority]] and
weight [[F-SMR-srv-weight]], AAAA with no scope index, and no name outside the
owned set ([[F-SMR-owned-records]]). Instance sanitisation strips control
characters and truncates to [[F-SMR-instance-max]]
([[F-SMR-instance-sanitize]]). A QU query copies its source address and port
into a unicast send for that query only ([[F-SMR-qu-unicast]]);
[[F-SMR-address-filter]] is applied per interface before any send.

## Lifecycle mechanism

For `RQ-SRV-011`, the state machine is:

| State | Entered when | Leaves on |
|---|---|---|
| Probing | config loaded | probes complete with no conflicting claim |
| Announcing | name accepted, or interface/IP change | announcements sent |
| Serving | announcements sent | refresh deadline, interface/IP change, bind loss or shutdown |
| Degraded | bind failure or conflict exhaustion | a retry succeeds |
| Goodbye | clean shutdown | goodbye sent on every announced interface |
| Stopped | goodbye and drain complete | — |

The clock and interface events are injected. Startup announcements are
[[F-SMR-announce-count]] in number and [[F-SMR-announce-gap]] apart, periodic
refresh is [[F-SMR-refresh]], and shutdown records carry TTL
[[F-SMR-goodbye-ttl]] ([[F-SMR-lifecycle]]). No test sleeps or asserts wall-clock
time.

## Degraded discovery and selftest integration

This settles roadmap ruling RL-002. `server-protocol-core` owns
`mapfi-server selftest` and its JSON report; this delta extends the report built
by `src/cli.rs` <!-- external-ref --> with one `discovery` check entry rather than producing a second
report or a new subcommand. The entry's schema is:

| Field | Type | Meaning |
|---|---|---|
| `name` | string | fixed value `discovery` |
| `ok` | boolean | true when capability was determined and the mode matches the bind result; a degraded mode is still a passing check |
| `mode` | string | `active` or `degraded` |
| `reason` | string | short diagnostic when degraded, empty otherwise |

The top-level `ok` and exit status keep the `server-protocol-core` rule: they
remain true/0 in supported degraded mode because `INTERFACE.md` §2.7 calls that
mode supported, not an M1 failure ([[F-SMR-selftest-discovery]], `RQ-SRV-012`).
The `reason` is a short ASCII diagnostic with no file path or client data.

## Portability, logging and quality

Interface enumeration and multicast sockets use portable crates; shared code
has no OS-specific path, `/proc` access, hand-rolled ioctl or shell-out
(`RQ-SRV-011`, [[F-SMR-in-process]]). Multicast capability comes from a runtime
observation, not a compile-time OS check (`RQ-SRV-012`,
[[F-SMR-runtime-detect]]). Logs are structured: INFO for lifecycle transitions
and ERROR for bind failure or conflict exhaustion, with no payloads or client
identities. Other Tier-1 targets are assumed <!-- env: ENV-003 -->. The
`rust-developer` gates are green: clippy `-D warnings`, rustfmt, cargo check,
tests and the rule's coverage floors, gated by `T-gates` <!-- env: ENV-002 -->.

## New surface

- `src/discovery.rs` <!-- planned-artifact --> — new responder module.
- `src/discovery/records.rs` <!-- planned-artifact --> — new TXT/record module.
- `src/discovery/net.rs` <!-- planned-artifact --> — new interface/multicast module.
- `build_txt`, `build_records`, `eligible_addresses`, `bind_multicast`,
  `eligible_interfaces`, `degraded_status`, `run_responder`,
  `MdnsResponder::announce`, `MdnsResponder::shutdown` — new public names.
- `discovery` — new check entry in the existing `mapfi-server selftest` report;
  no new CLI option or subcommand is introduced.

## Calls made on your behalf

- Call made on your behalf: the degraded `discovery` check is a passing check
  that reports `mode: degraded`; the top-level `ok` stays true because
  `INTERFACE.md` §2.7 calls degraded mode supported, not a failure.
  `T-selftest-degraded` asserts both fields.
- Call made on your behalf: requirement IDs were aligned to the three
  footprint entries `RQ-SRV-010`/`011`/`012` because the greenfield fold needs
  a matching requirement block for each add; SMR remains the fact prefix.
  A fourth requirement is not added.
- Call made on your behalf: the fallback trigger stays the intent's bind
  failure, plus the intent's own conflict-exhaustion clause; the broader
  restricted-multicast trigger noted in the roadmap coherence record is not
  added because the intent's footprint is the whole scope.
- Call made on your behalf: RL-002 is resolved by extending
  `server-protocol-core`'s selftest report, not by adding a second report.

## Notes

Tests are stated once, in `implementation.md`'s Testing Plan; the sections above
reference rows by id only.
