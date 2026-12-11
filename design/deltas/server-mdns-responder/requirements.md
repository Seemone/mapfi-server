# Delta Requirements: In-process pure-Rust mDNS responder

The trunk already holds the `server-protocol-core` Rust server, which this
delta extends <!-- env: ENV-004 -->. The frozen normative baseline is
`INTERFACE.md` v1.1.0 §2, §8, §10, §11 and §15; there is no baseline requirement
to modify. The host has a Rust 1.85 toolchain with coverage prerequisites
<!-- env: ENV-005 -->; other Tier-1 targets are assumed
<!-- env: ENV-006 -->. Config and stable `server_id` are supplied by
that sibling's `RQ-SRV-001`.

## Added

- **RQ-SRV-010** The in-process responder publishes PTR, SRV, TXT, A and AAAA
  records for its own instance under [[F-SMR-service-type]] in [[F-SMR-domain]]
  with TTL [[F-SMR-ttl]] and the cache-flush bits of `INTERFACE.md` §2.3 (PTR
  false; SRV, TXT, A and AAAA true). TXT strings appear in exactly
  [[F-SMR-txt-order]] order — [[F-SMR-txt-v]], `id` equal to the persisted
  `server_id` ([[F-SMR-id-hex]] lowercase hex characters), [[F-SMR-txt-proto]]
  and an optional UTF-8 `name` of [[F-SMR-name-min]]–[[F-SMR-instance-max]]
  bytes with no control characters, omitted when empty — total size under
  [[F-SMR-txt-max]] bytes, with no key outside that order emitted
  {#F-SMR-txt-contract}. The `server_id` is validated by the
  `server-protocol-core` loader of `RQ-SRV-001`, which rejects a supplied value
  that is not [[F-SMR-id-hex]] lowercase hex at startup, so the builder only
  receives a conforming value; TXT `name` is independent of the instance name
  {#F-SMR-identity-source}. The DNS instance name follows `INTERFACE.md`
  §2.1/§2.4: `MapFi-` followed by the host label, with a non-empty configured
  `name` overriding it; the host label is this host's name read through a
  cross-platform crate, lowercased and sanitised to one DNS label: each character
  outside `[a-z0-9-]` becomes `-`, runs of `-` are collapsed and leading or
  trailing `-` trimmed, the result is truncated on a character boundary to at
  most [[F-SMR-instance-max]] bytes, and an empty result becomes `mapfi-server`
  — so the instance name is `MapFi-` followed by that lowercase label and the
  SRV target, A owner and AAAA owner carry the same lowercase label with the
  `.local.` suffix {#F-SMR-host-label}. Instance names are printable UTF-8 with control
  characters stripped and truncated on a UTF-8 character boundary to at most
  [[F-SMR-instance-max]] bytes; a base that sanitises to empty becomes
  `MapFi-server`, a configured TXT `name` that is left empty, still carries a
  control character, or exceeds [[F-SMR-instance-max]] bytes is omitted, and
  before a conflict suffix is appended the
  base is re-truncated so base plus suffix stays within
  [[F-SMR-instance-max]] bytes {#F-SMR-instance-sanitize}. SRV carries priority
  [[F-SMR-srv-priority]], weight [[F-SMR-srv-weight]] and the port the HTTP
  listener actually bound; AAAA carries no zone or scope index on the wire and
  no record is published for a name the server does not own
  {#F-SMR-owned-records}. The responder joins both query groups
  [[F-SMR-v4-group]] and [[F-SMR-v6-group]] on every eligible interface and
  answers PTR, SRV, TXT, A and AAAA queries for the names it owns, matching
  names case-insensitively and answering no query for any other name (ANY
  optional). A QU-unset query is answered with a multicast reply carrying the
  matching owned records to [[F-SMR-v4-group]] or [[F-SMR-v6-group]] on the
  interface the query arrived on; when the QU bit is set the reply is unicast to
  the query source address and port {#F-SMR-qu-unicast}. On each interface,
  link-local, loopback and APIPA ([[F-SMR-apipa]]*) addresses are omitted unless
  that interface offers no address of a preferred class, and a record is never
  announced on an interface from which its address is not reachable
  {#F-SMR-address-filter}.
  - **Tags**: `mdns`, `records`, `wire`
  - **Falsifier**: a responder that orders TXT by insertion, hardcodes the SRV
    port or answers a query for a name it does not own passes a "records
    present" test but breaks the golden contract — ruled out by `T-txt-order`,
    `T-srv-port`, `T-record-shapes` and `T-query-multicast`.

- **RQ-SRV-011** Before announcing, the responder probes the chosen instance
  name [[F-SMR-probe-count]] times [[F-SMR-probe-gap]] ms apart; a conflicting
  claim appends `-2`, `-3`, … and re-probes, trying up to
  [[F-SMR-conflict-attempts]] candidate names (the base, then `-2` … `-10`)
  with [[F-SMR-probe-count]] probes each, and exhaustion logs a clear error and
  continues in HTTP-only mode
  for the rest of the run, without a further name probe
  {#F-SMR-conflict-fallback}. It sends [[F-SMR-announce-count]] unsolicited
  announcements [[F-SMR-announce-gap]] s apart, refreshes every
  [[F-SMR-refresh]] s and immediately after an interface/IP change, and on
  clean shutdown sends a goodbye with all owned records at TTL
  [[F-SMR-goodbye-ttl]] on every interface it announced on
  {#F-SMR-lifecycle}. Interface enumeration uses a cross-platform API and never
  reads `/proc/net/*`, hand-rolls ioctls or puts OS-specific APIs in shared
  code. All discovery work stays in-process; no OS utility, native
  Bonjour/Avahi service or privilege escalation is used on the default path
  {#F-SMR-in-process}. Clocks and interface/IP changes are injected so the
  lifecycle is tested without sleeping or a real network peer.
  - **Tags**: `mdns`, `lifecycle`, `portability`
  - **Falsifier**: a responder that announces once and never refreshes or
    sends a goodbye passes an "announced" test but breaks the lifecycle — ruled
    out by `T-announce-refresh`, `T-interface-change` and `T-goodbye`.

- **RQ-SRV-012** Multicast availability is decided at runtime by one capability
  observation, not by compile-time OS checks [[F-SMR-runtime-detect]]: the
  process binds a UDP socket on [[F-SMR-mdns-port]] with `SO_REUSEADDR` on every
  platform and `SO_REUSEPORT` on Unix so it
  coexists with a live listener, joins [[F-SMR-v4-group]] and [[F-SMR-v6-group]]
  on each eligible interface, and sends one datagram through a joined group with
  multicast loopback enabled and receives its own looped-back copy under a
  socket timeout of [[F-SMR-socket-timeout]], so a
  successful observation needs no external peer and a receive timeout is the
  only receive-failure case. If the bind, join, send or receive fails, multicast is
  unavailable: the server stays up serving HTTP, logs a clear diagnostic and
  reports the degraded mode through the `discovery` check of the
  `mapfi-server selftest` JSON report owned by `server-protocol-core`
  (`RQ-SRV-005`); the HTTP endpoints and the report's top-level verdict are
  otherwise retained, and a degraded mode is a passing check
  {#F-SMR-selftest-discovery}. The same report gains a `txt` check that verifies
  the TXT strings of `RQ-SRV-010` against the golden order without a socket,
  delivering `INTERFACE.md` §10's selftest TXT check {#F-SMR-selftest-txt}.
  Exiting, refusing to start or dropping the HTTP listener on an unusable
  multicast path is not an allowed outcome; starting the responder never fails
  the server — a failure to spawn its thread is logged and HTTP service
  continues — and while degraded the observation is
  retried at each [[F-SMR-refresh]] tick and a success leaves the degraded state
  {#F-SMR-bind-fallback}. `selftest` keeps `RQ-SRV-005`'s "needs no mDNS
  responder, no UDP 5353 bind and no OS utility" true in this delta: it does run
  this observation, but a failed bind is a passing degraded check rather than a
  failure, and the TXT construction `RQ-SRV-005` defers is delivered by the `txt`
  check above.
  - **Tags**: `fallback`, `diagnostics`, `selftest`
  - **Falsifier**: a server that exits when multicast is unusable, or a selftest
    with no distinct `discovery` entry, or one reporting `active` while the
    capability observation failed, passes an HTTP-only test but hides the
    degradation — ruled out by `T-bind-failure`, `T-selftest-degraded` and
    `T-selftest-active`.

## Modified (overrides baseline)

None — this delta only adds; no baseline requirement exists.

## Removed

None.

## Assumes

- `RQ-SRV-001` — config and stable `server_id` from `server-protocol-core`,
  relied on read-only.
- `RQ-SRV-005` — the `mapfi-server selftest` report schema and top-level verdict
  rule owned by `server-protocol-core`, relied on read-only.

## Read-only dependency (roadmap sibling)

- `RQ-SRV-001` — config and stable `server_id` from the `server-protocol-core`
  roadmap member, a read-only dependency: the config path and precedence, the
  persisted `server_id` used for TXT `id` (a supplied value that is not 32
  lowercase hex is rejected at startup, gated by that delta's
  `T-cfg-bad-value`), the configured `name`, and the host name. The bound TCP
  port advertised in SRV is read from the HTTP listener in `src/cli.rs::serve`,
  not from `RQ-SRV-001`.
- `RQ-SRV-005` — the `mapfi-server selftest` report schema owned by
  `server-protocol-core`: this delta adds `discovery` and `txt` entries of its
  existing `name`/`ok`/`detail` shape and keeps the top-level verdict rule
  intact.
