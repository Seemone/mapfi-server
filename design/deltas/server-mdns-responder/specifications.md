# Delta Specifications: In-process pure-Rust mDNS responder

<!-- A pinned delta's specifications own mechanism and cite RQ-… for behaviour. -->

## Discovery system context

One process hosts both the HTTP listener and the in-process mDNS responder.
`src/cli.rs::serve` installs its signal handler first (the existing
`install_shutdown` watch channel, fed by `ctrlc` and the Unix SIGTERM stream),
binds the HTTP listener, reads the actual bound port, then calls
`run_responder(bound_port, identity)`; when that channel fires it calls
`MdnsResponder::shutdown`, waits for the goodbye, and only then lets
`http::serve` drain. `run_responder` returns `Err` only when the responder
thread cannot be spawned: `serve` logs that error and keeps serving HTTP, and
every multicast failure is folded into the returned responder's Degraded state
instead of into `Err`. The
frozen contract is `INTERFACE.md` v1.1.0 §2, §8, §10, §11 and §15; config and
the persisted identity are owned by the roadmap sibling `server-protocol-core`
(`RQ-SRV-001`, a read-only dependency). This delta adds record construction, the
probe/announce/refresh/goodbye lifecycle, interface enumeration and the
HTTP-only fallback; the HTTP endpoints, the Swift side, cross-OS CI and native
adapters stay out of scope. The trunk already holds the `server-protocol-core`
implementation this delta extends <!-- env: ENV-004 -->. Behaviour and literals
are owned by `RQ-SRV-010` through `RQ-SRV-012` and cited by id here.

## Discovery component design

| Module | Responsibility | Calls |
|---|---|---|
| `src/discovery.rs` <!-- planned-artifact --> | responder state machine, runtime multicast capability, query reply path | `records::build_txt`, `records::build_records`, `net::bind_multicast`, `net::eligible_interfaces`, `hostname` |
| `src/discovery/records.rs` <!-- planned-artifact --> | pure TXT and record builders, address policy | `net::eligible_interfaces` |
| `src/discovery/net.rs` <!-- planned-artifact --> | portable interface enumeration, multicast bind, multicast and unicast send | `if-addrs`, `socket2` |
| `src/cli.rs` <!-- external-ref --> (planned-modified; owned by `server-protocol-core`) | serve integration (HTTP bind, responder start/shutdown) and selftest report | `run_responder`, `MdnsResponder::shutdown`, `build_selftest_report`, `discovery::degraded_status` |

Data flow: the config identity (`RQ-SRV-001`) feeds `build_txt` and the host
label; the HTTP listener's bound port is injected into SRV (`RQ-SRV-010`);
`build_records` consumes `build_txt`'s strings with the accepted instance name,
host label, bound port and each interface's eligible addresses, which are
computed per interface before any multicast send.
`records::eligible_addresses` applies the address policy of
[[F-SMR-address-filter]] to each interface of the `net::eligible_interfaces()`
enumeration —
policy in `records.rs`, enumeration in `net.rs` — rather than duplicating the
enumeration. The TXT builder takes no socket, so the no-socket test of
`RQ-SRV-010` needs no network.

## Record construction mechanism

For `RQ-SRV-010`, `build_txt` emits the strings in [[F-SMR-txt-order]] from the
`Identity` and the sanitised display name, and omits the optional value at its
first empty field; it never appends an unknown
key ([[F-SMR-txt-contract]]). The `id` is the config `server_id` of
`RQ-SRV-001`, which the loader has already validated as [[F-SMR-id-hex]]
lowercase hex; the TXT `name` is the configured display name
([[F-SMR-identity-source]]). The DNS instance name is `MapFi-` followed by the
lowercase host label, or the non-empty configured `name` verbatim; `hostname`
applies the [[F-SMR-host-label]] reduction and the lowercase label names the SRV
target and the A/AAAA owner with a `.local.` suffix.
`build_records` yields PTR with cache-flush false and SRV/TXT/A/AAAA with
cache-flush true at [[F-SMR-ttl]], SRV priority [[F-SMR-srv-priority]] and
weight [[F-SMR-srv-weight]], AAAA with no scope index, and no name outside the
owned set ([[F-SMR-owned-records]]). Instance sanitisation strips control
characters, truncates on a character boundary to [[F-SMR-instance-max]] bytes
with its empty, over-long-`name` and suffix re-truncation rules
([[F-SMR-instance-sanitize]]). Queries are matched case-insensitively against
the owned names for PTR/SRV/TXT/A/AAAA, other names are not answered, a
QU-unset query is answered multicast to [[F-SMR-v4-group]] or
[[F-SMR-v6-group]] on its arrival interface, and a QU query copies its source
address and port into a unicast send for that query only
([[F-SMR-qu-unicast]]); [[F-SMR-address-filter]] is applied per interface
before any send.

## Lifecycle mechanism

For `RQ-SRV-011`, the startup order is: config loaded, then the `RQ-SRV-012`
capability observation, then name probing, so an observation failure enters
Degraded before any name probe. The responder thread owns the tick loop: it
re-enumerates `net::eligible_interfaces` at each [[F-SMR-refresh]] tick and
compares each interface's eligible-address set with the previous tick, and any
difference — an interface appearing or disappearing, an address added or removed
— is the interface/IP change event that triggers the immediate announcement
without waiting for the periodic deadline (`T-interface-change`). The state
machine is:

| State | Entered when | Leaves on |
|---|---|---|
| Probing | the capability observation succeeds and no name has been accepted yet | probes complete with no conflicting claim |
| Announcing | name accepted, interface/IP change, or a Degraded retry succeeding after the name was accepted | announcements sent |
| Serving | announcements sent | refresh deadline, interface/IP change or shutdown |
| Degraded | the startup capability observation fails, or a retry while Degraded fails | a retry succeeds — to Probing if no name has been accepted yet, otherwise to Announcing — or shutdown |
| HTTP-only | conflict probing exhausted | shutdown (terminal for the run) |
| Goodbye | clean shutdown | goodbye sent on every announced interface |
| Stopped | goodbye and drain complete | — |

The clock and the interface enumeration are injected. Startup announcements are
[[F-SMR-announce-count]] in number and [[F-SMR-announce-gap]] apart, periodic
refresh is [[F-SMR-refresh]], and shutdown records carry TTL
[[F-SMR-goodbye-ttl]] ([[F-SMR-lifecycle]]). While Degraded the responder retries
the capability observation at each [[F-SMR-refresh]] tick for as long as the
process serves; a successful retry re-enters Probing when the instance name has
not yet been probed and Announcing only once it has, so a name is always probed
before it is announced. A clean shutdown
leaves Degraded or HTTP-only for Goodbye with no records to withdraw. Conflict
exhaustion is a terminal HTTP-only state for the run, not the multicast Degraded
state, so the `discovery` entry of `RQ-SRV-012` reflects only multicast
capability. No test sleeps or asserts wall-clock time.

## Degraded discovery and selftest integration

This settles roadmap ruling RL-002. `server-protocol-core` owns
`mapfi-server selftest` and its JSON report; this delta extends the report built
by `src/cli.rs` <!-- external-ref --> with `discovery` and `txt` check entries of
the report's existing `name`/`ok`/`detail` shape (`RQ-SRV-005`) rather than
producing a second report or a new subcommand. The entries use the schema:

| Field | Type | Meaning |
|---|---|---|
| `name` | string | stable entry id: `discovery` or `txt` |
| `ok` | boolean | result of that check; a degraded mode is still a passing check |
| `detail` | string | empty on success; for `discovery` the short diagnostic `degraded: <reason>` when degraded |

The `discovery` mode comes from the runtime capability observation of
`RQ-SRV-012` — `observe_multicast() -> MulticastStatus`, the bind, group-join,
send and receive probe, run with `SO_REUSEADDR` on every platform plus
`SO_REUSEPORT` on Unix (the macOS `mDNSResponder` holds 5353 with
`SO_REUSEPORT`, so `SO_REUSEADDR` alone fails) so it does not contend with a
live listener; it sends to a joined group
with multicast loopback enabled and receives its own looped-back copy under a
socket timeout of [[F-SMR-socket-timeout]], so it
needs no external peer and a receive timeout is its only receive failure. The
`Observations` struct of `src/cli.rs` gains that `MulticastStatus` field, and
`degraded_status(multicast_ok: bool, reason: &str)` turns it into the
entry, with `ok` true for every completed observation, active or degraded. The
top-level `ok` and exit status keep the `server-protocol-core` rule: they remain
true/0 in supported degraded mode because `INTERFACE.md` §2.7 calls that mode
supported, not an M1 failure
([[F-SMR-selftest-discovery]], `RQ-SRV-012`, `RQ-SRV-005`). The `detail` is a
short ASCII diagnostic with no file path or client data. The `txt` entry
delivers `INTERFACE.md` §10's selftest TXT check against the golden order
([[F-SMR-selftest-txt]]).

## Portability, logging and quality

Interface enumeration and multicast sockets use portable crates; shared code
has no OS-specific path, `/proc` access, hand-rolled ioctl or shell-out
(`RQ-SRV-011`, [[F-SMR-in-process]]). Multicast capability comes from a runtime
observation, not a compile-time OS check (`RQ-SRV-012`,
[[F-SMR-runtime-detect]]). Diagnostics are plain stderr lines, the crate
carrying no logging dependency: `info:`-prefixed for lifecycle transitions and
`error:`-prefixed for a bind failure or conflict exhaustion, with no payloads or
client identities. Other Tier-1 targets are assumed <!-- env: ENV-006 -->. The
`rust-developer` gates are green: clippy `-D warnings`, rustfmt, cargo check,
tests and the rule's coverage floors, gated by `T-gates` <!-- env: ENV-005 -->.
The responder runs on a dedicated OS thread with blocking `socket2` sockets,
never on the HTTP `tokio` runtime; every blocking send and receive sets an
explicit socket timeout so the responder thread cannot stall HTTP, and the
ordered handoff is HTTP bind, then `run_responder`, then
`MdnsResponder::shutdown`.

## New surface

- `src/discovery.rs` <!-- planned-artifact --> — new responder module.
- `src/discovery/records.rs` <!-- planned-artifact --> — new TXT/record module.
- `src/discovery/net.rs` <!-- planned-artifact --> — new interface/multicast module.
- `src/main.rs` <!-- external-ref --> (planned-modified) — the hand-written
  module tree gains one `mod discovery;` line.
- `Cargo.toml` / `Cargo.lock` <!-- external-ref --> (planned-modified) — adds
  `if-addrs` and a direct `socket2` dependency at the versions `cargo add`
  resolves (`gethostname` and `ctrlc` are already dependencies), with the
  lockfile regenerated once before the `--locked` gates.
- `Interface` (`net.rs`) — one enumerated interface with its addresses; the unit
  of the address policy and of per-interface egress.
- `Identity` (`records.rs`) — the read-only `RQ-SRV-001` config identity
  (`server_id` and the configured `name`); it supplies both values, so `Config`
  is not a responder parameter.
  `hostname() -> String` (`discovery.rs`, reading this host's name through the
  `gethostname` crate and applying the [[F-SMR-host-label]] reduction);
  `build_txt(identity: &Identity, name: Option<&str>) -> Vec<String>` and
  `build_records(txt: &[String], instance: &str, host_label: &str, port: u16,
  addresses: &[IpAddr]) -> Vec<Record>` (`records.rs`), where `name` is the
  sanitised display name to emit or `None` when omitted and `Record` is an owned
  record (owner name, type, class, TTL, cache-flush bit and RDATA) that the
  responder encodes to the wire;
  `eligible_addresses(&Interface) -> Vec<IpAddr>` (`records.rs`, applying the
  address policy to one enumerated interface).
- `bind_multicast(port: u16) -> io::Result<MulticastSockets>` and
  `eligible_interfaces() -> Vec<Interface>` (`net.rs`). `bind_multicast` sets
  `SO_REUSEADDR` on every platform and `SO_REUSEPORT` on Unix (socket2
  `set_reuse_port`) and enables multicast loopback; `MulticastSockets` holds the
  bound per-family UDP sockets, their joined groups, their
  [[F-SMR-socket-timeout]] receive timeout and the interface each socket is
  bound to, its `recv` returns `Received { bytes, from, interface }` taken from
  the packet info (`IP_PKTINFO` / `IPV6_RECVPKTINFO`), and its
  `send_to_group(&self, iface: &Interface, packet: &[u8])` selects the egress
  interface per send — the mechanism [[F-SMR-qu-unicast]] and
  [[F-SMR-address-filter]] require of `RQ-SRV-010`.
- `observe_multicast() -> MulticastStatus { ok: bool, reason: String }`
  (`discovery.rs`) — the `RQ-SRV-012` bind/join/send/receive observation, run
  under the [[F-SMR-socket-timeout]] timeout;
  `degraded_status(multicast_ok: bool, reason: &str)` (`discovery.rs`, returning
  the `discovery` entry); `run_responder(bound_port: u16, identity: Identity)
  -> io::Result<MdnsResponder>`, which builds the TXT strings with `build_txt`,
  retains the instance name, the TXT strings and the bound port, and spawns the
  responder thread that drives its own refresh and interface-change ticks;
  `MdnsResponder::announce(&mut self) -> io::Result<()>`, sending those retained
  values on every startup, refresh or interface-change announcement; and
  `MdnsResponder::shutdown(&mut self)` (`discovery.rs` and `cli.rs`).
- `cli::Observations` gains a `discovery: MulticastStatus` field, so
  `build_selftest_report` keeps its existing signature; it appends the
  `discovery` entry (`degraded_status` of that field) and the `txt` entry
  (`build_txt` against the golden order) after the existing ten.
- `discovery` and `txt` — new check entries in the existing `mapfi-server
  selftest` report, using its `name`/`ok`/`detail` schema; no new CLI option or
  subcommand is introduced.

## Discovery calls made on your behalf

- Call made on your behalf: a degraded `discovery` check is a passing check
  whose `detail` begins `degraded:`; the top-level `ok` stays true because
  `INTERFACE.md` §2.7 calls degraded mode supported, not a failure.
  `T-selftest-degraded` asserts the entry and the verdict intact.
- Call made on your behalf: requirement IDs were aligned to the three
  footprint entries `RQ-SRV-010`/`011`/`012` because the add-only fold needs
  a matching requirement block for each add; SMR remains the fact prefix.
  A fourth requirement is not added.
- Call made on your behalf: the intent's "same persisted identity" for the DNS
  instance name is read as the persisted host identity, so the name follows
  `INTERFACE.md` §2.1/§2.4 (`MapFi-<hostname>`, config `name` override) and is
  stable across restarts rather than derived from `server_id`; the frozen
  contract stays authoritative.
- Call made on your behalf: degraded mode is triggered by any failed runtime
  multicast observation (bind, group join, send or receive), delivering the
  roadmap intent's restricted-host fallback; the member Outcome's bind-failure
  sentence is the bind case of that rule, not a narrower limit.
- Call made on your behalf: RL-002 is resolved by extending
  `server-protocol-core`'s selftest report, not by adding a second report.

## Discovery notes

Tests are stated once, in `implementation.md`'s Testing Plan; the sections above
reference rows by id only.
