# Delta Requirements: In-process pure-Rust mDNS responder

Greenfield: the trunk has no Rust source tree or server implementation to
re-derive from <!-- env: ENV-001 -->. The frozen normative baseline is
`INTERFACE.md` v1.1.0 §2, §8, §10, §11 and §15; there is no baseline requirement
to modify. The host has a Rust 1.85 toolchain with coverage prerequisites
<!-- env: ENV-002 -->; other Tier-1 targets are assumed
<!-- env: ENV-003 -->. Config and stable `server_id` are supplied by
the roadmap sibling `server-protocol-core` (`RQ-SRV-001`).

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
  {#F-SMR-txt-contract}. The TXT `id` and the DNS instance name derive from the
  same persisted identity of `RQ-SRV-001`, while TXT `name` is independent of
  the instance name {#F-SMR-identity-source}. SRV carries priority
  [[F-SMR-srv-priority]], weight [[F-SMR-srv-weight]] and the port the HTTP
  listener actually bound; AAAA carries no zone or scope index on the wire and
  no record is published for a name the server does not own
  {#F-SMR-owned-records}. Instance names are printable UTF-8, stripped of
  control characters and truncated to [[F-SMR-instance-max]] bytes
  {#F-SMR-instance-sanitize}. When a query's QU bit is set the reply is unicast
  to the query source address and port {#F-SMR-qu-unicast}. Link-local,
  loopback and APIPA ([[F-SMR-apipa]]*) addresses are omitted unless they are
  the only usable addresses, and a record is never announced on an interface
  from which its address is not reachable {#F-SMR-address-filter}.
  - **Tags**: `mdns`, `records`, `wire`
  - **Falsifier**: a responder that orders TXT by insertion or hardcodes the
    SRV port passes a "records present" test but breaks the golden contract —
    ruled out by `T-txt-order`, `T-srv-port` and `T-record-shapes`.

- **RQ-SRV-011** Before announcing, the responder probes the chosen instance
  name [[F-SMR-probe-count]] times [[F-SMR-probe-gap]] ms apart; a conflicting
  claim appends `-2`, `-3`, … and re-probes up to [[F-SMR-conflict-attempts]]
  attempts, and exhaustion logs a clear error and continues in HTTP-only mode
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

- **RQ-SRV-012** Multicast availability is decided at runtime, not by
  compile-time OS checks [[F-SMR-runtime-detect]]. If UDP [[F-SMR-mdns-port]]
  cannot be bound, the server stays up serving HTTP, logs a clear diagnostic
  and reports the same degraded state in the `mapfi-server selftest` JSON
  report owned by `server-protocol-core` through an added `discovery` check
  entry; the HTTP endpoints and the report's top-level verdict are otherwise
  retained {#F-SMR-selftest-discovery}. Exiting, refusing to start or dropping
  the HTTP listener on a bind failure is not an allowed outcome
  {#F-SMR-bind-fallback}.
  - **Tags**: `fallback`, `diagnostics`, `selftest`
  - **Falsifier**: a server that exits when [[F-SMR-mdns-port]] is occupied, or
    a selftest that still reports all-ok with discovery down, passes an
    HTTP-only test but hides the degradation — ruled out by `T-bind-failure`
    and `T-selftest-degraded`.

## Modified (overrides baseline)

None — greenfield; no baseline requirement exists.

## Removed

None.

## Read-only dependency (roadmap sibling)

- `RQ-SRV-001` — config and stable `server_id` from the `server-protocol-core`
  roadmap member, a read-only dependency: the config path and precedence, the
  persisted `server_id` used for TXT `id`, the configured `name`, and the
  actual bound TCP port advertised in SRV.
