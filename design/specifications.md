# Specifications: v1 HTTP protocol core, config and selftest

<!-- A pinned delta's specifications own mechanism and cite RQ-… for behaviour. -->

## System context

One self-contained binary is the v1 LAN probe endpoint (RQ-SRV-002, RQ-SRV-003,
RQ-SRV-005). It is built on `tokio` with the `hyper` HTTP stack (`INTERFACE.md`
§10 P-4 permits that family) and binds the IPv4 wildcard on its configured
port, so a phone on the same LAN reaches it (RQ-SRV-001). The frozen wire contract
is `INTERFACE.md` v1.1.0 §3–§7, §10, §11 and §15 plus `SPEC.md` M1; this delta
implements the HTTP core, config and selftest, leaving the mDNS responder, the
Swift app, upload/TLS/auth, UDP probing and server-side storage to other work.
No prior server implementation exists to re-derive from <!-- env: ENV-001 -->.
Behaviour and literals are owned by `RQ-SRV-001`–`RQ-SRV-005` and cited by id
here rather than restated.

## Component design

| Module | Responsibility | Calls |
|---|---|---|
| `src/main.rs` <!-- planned-artifact --> | process entry; `serve` and `selftest` subcommands | `config::load_config`, `cli::serve`, `cli::selftest` |
| `src/config.rs` <!-- planned-artifact --> | path resolution, precedence, first-run identity | `dirs::config_dir` |
| `src/protocol.rs` <!-- planned-artifact --> | wire structs, `parse_bytes`, `payload`, error-code mapping | none |
| `src/service.rs` <!-- planned-artifact --> | `ProbeService` implementation and monotonic time source | `protocol::payload` |
| `src/http.rs` <!-- planned-artifact --> | handlers, dispatch, download concurrency gate, `Timeouts` carrier | `service::ProbeService`, `Timeouts` |
| `src/cli.rs` <!-- planned-artifact --> | listener lifecycle, selftest orchestration, report building | `http::router`, `protocol` checks |

Data flow: resolved config → service state → handler → response. The download
handler receives `N` but no client identity, so no log line can pair a byte count
with one (RQ-SRV-001, RQ-SRV-003).

## Wire mechanism

For `RQ-SRV-003`, `parse_bytes` applies these steps in order, with bounds
referenced from facts rather than restated:

1. absent → [[F-SRV-default-bytes]];
2. more than one occurrence → `bad_request`;
3. match [[F-SRV-bytes-regex]] (every matching value fits `u64`), otherwise
   `bad_request`;
4. clamp into [[F-SRV-min-bytes]]–[[F-SRV-max-bytes]] per
   [[F-SRV-clamp-not-reject]];
5. ignore other query keys.

The left-to-right order of these steps is gated by `T-parse-order`.

For the same requirement, `payload` advances a `u64` state by `state ^= state >>
12`, `state ^= state << 25`, `state ^= state >> 27` (all wrapping), multiplies by
[[F-SRV-mul]] wrapping, appends 8 little-endian bytes per step, truncates to
`N`, and resets state to [[F-SRV-seed]] per request ([[F-SRV-payload-reset]]).
The app-side warm-up clamp is [[F-SRV-warmup-min]]–[[F-SRV-warmup-max]]; this
server emits only [[F-SRV-warmup-bytes]]. The `http` gate admits at most
[[F-SRV-max-downloads]] downloads and answers `503` beyond it (RQ-SRV-003).
`pub struct Timeouts` carries one `Duration` each for `read_header`, `keepalive`,
`shutdown_drain` and `response_write`: its `Default` is built from
[[F-SRV-read-header-timeout]], [[F-SRV-keepalive-timeout]],
[[F-SRV-shutdown-drain]] and [[F-SRV-write-timeout]] and is passed to the HTTP
builder; the download handler applies `response_write` to each body write and,
on expiry, drops the response and releases its download slot (RQ-SRV-003).
`T-timeouts-config` reads the struct, with no test that sleeps to observe them.
`cli::serve` installs a `ctrlc` handler that stops accepting, drains in-flight
requests for at most [[F-SRV-shutdown-drain]] and closes the listener
(RQ-SRV-003), gated by `T-shutdown-signal`.

## Error and version mechanism

`ErrorCode::as_str` and `http_status` implement the pairs named in RQ-SRV-004;
the router answers `426` for an absent or unsupported `X-Mapfi-Protocol` before
dispatch (RQ-SRV-004). `http` wraps every non-2xx through one `ErrorResponse`
constructor so a handler
cannot bypass [[F-SRV-version-echo]] by writing its own body. `message` comes
from a closed string table, not from error chains, satisfying
[[F-SRV-error-message]]; dispatch of unknown paths, trailing slashes, wrong
methods and HEAD is centralised at the router (RQ-SRV-004).

## Selftest JSON report

The command prints one JSON object to stdout; the field table below is the
report schema owned by this delta (`INTERFACE.md` §10 requires only a JSON
report and §15.4 an all-ok signal).

| Field | Type | Meaning |
|---|---|---|
| `protocol` | integer | the protocol version of [[F-SRV-protocol]] |
| `ok` | boolean | true only when every `checks[].ok` is true |
| `checks` | array | one entry per conformance check actually executed |
| `checks[].name` | string | stable id: `hello.status`, `hello.headers`, `hello.fields`, `ping.status`, `ping.fields`, `download.status`, `download.headers`, `download.length`, `download.hash`, `download.hash-1k` |
| `checks[].ok` | boolean | result of that check |
| `checks[].detail` | string | short observation on failure, empty on success |

`download.hash` checks the default body ([[F-SRV-default-bytes]]) against
[[F-SRV-golden-8m]] and `download.hash-1k` the minimum body
([[F-SRV-min-bytes]]) against [[F-SRV-golden-1k]].
`build_selftest_report` takes the expected digest table as a parameter, so a
unit test can supply a wrong entry; the command passes the golden table.

A failed check still prints the full object; the exit status is `0` exactly when
`ok` is true (RQ-SRV-005).

## Portability and quality attributes

Configuration is resolved through a cross-platform directories API (RQ-SRV-001);
the HTTP stack is portable and there is no OS utility, daemon, hardcoded path or
privileged install. Other Tier-1 targets are assumed, not probed on this host
<!-- env: ENV-003 -->. The `rust-developer` gates are green on the round-00
skeleton: clippy `-D warnings`, rustfmt, cargo check, tests and the coverage
floors of intent constraint C2, gated by `T-gates` <!-- env: ENV-002 -->. No test
uses sleep, wall-clock assertions or a real external service.

## New surface

- `mapfi-server` — binary produced by the crate.
- `mapfi-server selftest` — CLI subcommand that prints the report (RQ-SRV-005).
- `--config PATH`: sets the config-file path, overriding `$MAPFI_CONFIG` (RQ-SRV-001).
- `--port N`: sets `port`, overriding `MAPFI_PORT` (RQ-SRV-001).
- `--name TEXT`: sets `name`, overriding `MAPFI_NAME` (RQ-SRV-001).
- `--server-id ID`: sets `server_id`, overriding `MAPFI_SERVER_ID` (RQ-SRV-001).
- `--nic-mbps N`: sets `nic_mbps`, overriding `MAPFI_NIC_MBPS` (RQ-SRV-001).
- Value form: every flag above accepts both a space-separated and an `=`-separated value (RQ-SRV-001).
- `./Cargo.toml` <!-- planned-artifact --> — crate manifest with edition 2021 and
  rust-version 1.85; serves RQ-SRV-001 through RQ-SRV-005.
- `./Cargo.lock` <!-- planned-artifact --> — committed lockfile for the locked
  gates; serves the coverage promise of intent constraint C2.
- `src/main.rs` <!-- planned-artifact -->, `src/config.rs` <!-- planned-artifact -->,
  `src/protocol.rs` <!-- planned-artifact -->, `src/service.rs` <!-- planned-artifact -->,
  `src/http.rs` <!-- planned-artifact -->, `src/cli.rs` <!-- planned-artifact --> —
  new source files.
- `load_config`, `Config`, `parse_bytes`, `payload`, `HelloResponse`, `Limits`,
  `PingResponse`, `ErrorCode`, `ApiErrorBody`, `ErrorResponse`, `ProbeService`,
  `Timeouts`, `build_selftest_report` — new public names.

## Calls made on your behalf

- Call made on your behalf: a missing `X-Mapfi-Protocol` header, or a present but
  unsupported value, is answered `426` by this binary. The contract allows a
  development-build success response, but no build profile is in scope and one
  settled behaviour is needed for the conformance report; the choice follows
  RQ-SRV-004.
- Call made on your behalf: TXT construction is not implemented or checked by
  selftest. `INTERFACE.md` §10 names that check, but mDNS discovery is out of
  scope in the intent and TXT construction is owned by the sibling
  `server-mdns-responder` delta (`intent-routes.md` O4.4, a non-normative scope
  note under RQ-SRV-005).

## Notes

Tests are stated once, in `implementation.md`'s Testing Plan; the sections above
reference rows by id only.

## New surface: v1 HTTP protocol core, config and selftest (`server-protocol-core`)

<!-- generated by the fold: the delta wrote no specification for these names. Refine in place. -->

- `.gitignore` (RQ-SRV-001, RQ-SRV-002, RQ-SRV-003, RQ-SRV-004, RQ-SRV-005)
- CLI option `--help` (RQ-SRV-001, RQ-SRV-002, RQ-SRV-003, RQ-SRV-004, RQ-SRV-005); missing/empty value, `=` form, unknown options and `--help` are decided by the requirements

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

## New surface: server-mdns-responder {#server-mdns-responder-new-surface}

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

## New surface: In-process pure-Rust mDNS responder (`server-mdns-responder`)

<!-- generated by the fold: the delta wrote no specification for these names. Refine in place. -->

- `src/cli.rs`  (planned-modified; owned by `server-protocol-core`)` defines `run_responder`, `build_selftest_report`, `degraded_status` (RQ-SRV-010, RQ-SRV-011, RQ-SRV-012)
- `src/main.rs`  (planned-modified)` defines `main` (RQ-SRV-010, RQ-SRV-011, RQ-SRV-012)
- `Cargo.toml`  (planned-modified)` (RQ-SRV-010, RQ-SRV-011, RQ-SRV-012)
- `Cargo.lock`  (planned-modified)` (RQ-SRV-010, RQ-SRV-011, RQ-SRV-012)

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

## New surface: server-conformance-matrix {#server-conformance-matrix-new-surface}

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
