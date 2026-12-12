# Requirements: v1 HTTP protocol core, config and selftest

Greenfield: the repository's only server code is the `mapfi-server` crate this
delta's ROUND-00 creates, with no prior implementation to re-derive behaviour
from <!-- env: ENV-001 -->. The host provides a Rust 1.85 toolchain with the
rule's coverage prerequisites <!-- env: ENV-002 -->. `INTERFACE.md` v1.1.0 §3–§7,
§10, §11 and §15 and `SPEC.md` M1 are the frozen source of the wire literals
below; no trunk requirement exists to modify.

## Added

- **RQ-SRV-001** All configuration lives in one optional-key TOML file at
  `[[F-SRV-config-path]]`, or at `$MAPFI_CONFIG` when that variable is set; the
  file is created on first run with mode `[[F-SRV-config-mode]]` where the OS
  supports it, resolved through a cross-platform directories API and never a
  hardcoded path. Keys are `port` (default `[[F-SRV-default-port]]`; `0` requests
  an OS-assigned ephemeral port), `server_id`, `name` (default: the host name
  with control characters stripped, truncated to 63 bytes and replaced by
  `mapfi-server` when that yields nothing; config override wins) and `nic_mbps`
  (`0` omits the field from `hello`). `server_id` is generated once on first run
  as 32 lowercase hex characters, persisted, and never changed automatically;
  deleting the config creates a new identity. The first-run file holds only the
  generated `server_id`; CLI-flag and environment values are never written back,
  so a supplied `server_id` applies to that run only. A supplied `server_id` that does not match
  `^[0-9a-f]{32}$`, a `name` outside 1–63 characters or a `nic_mbps` outside
  0–100000 is rejected, and a value any layer supplies that does not parse or
  falls outside its key's range is a startup error: a typed error, one short
  ASCII message on stderr and a non-zero exit, never a panic and never a silent
  fallback to the default. Precedence is CLI flags → environment
  (`[[F-SRV-config-env]]`) → config file → defaults
  {#F-SRV-config-precedence}. `serve` accepts only the long options
  `--config PATH`, `--port N`, `--name TEXT`, `--server-id ID` and
  `--nic-mbps N`, each mapping onto those config keys in parse order.
  `--help`/`-h` prints usage and exits `0`; a bare `mapfi-server` with no
  subcommand prints usage and exits non-zero; `selftest` accepts only
  `--config` and always listens on port `0`. `serve` binds every IPv4 interface
  (`0.0.0.0`) on the configured port (IPv6 reachability is deferred to the
  discovery delta) and the selftest listener binds `0.0.0.0` the same way on
  port `0`; a started `serve` writes one startup line to stderr carrying the
  bound `ip:port`. Neither the config file nor any log line contains
  client data, credentials or measurement results, and a download byte count is
  never logged together with a client identity {#F-SRV-no-client-data}.
  - **Option behaviour**: a missing value is a usage error (non-zero exit, one short ASCII line on stderr); an empty value sets nothing; a space-separated and an `=`-separated value are both accepted; a repeated option: last wins; an unknown option is a usage error, exit non-zero; `--help` prints usage and exits `0`.
  - **Tags**: `config`, `data-safety`, `portability`
  - **Falsifier**: one that silently falls back to a default on an unparseable
    value passes a "starts up" test but breaks boundary validation — ruled out
    by `T-cfg-bad-value`.

- **RQ-SRV-002** `GET /v1/hello` answers `200` with `Content-Type:
  [[F-SRV-content-type-json]]`, `Cache-Control: no-store`, a `Content-Length`
  equal to the bytes it actually emits, and `[[F-SRV-header]]`. Its JSON carries
  `protocol` `[[F-SRV-protocol]]`, the persisted `server_id`, `name`, capabilities
  `[[F-SRV-capabilities]]` sorted lexicographically with `upload` never
  advertised {#F-SRV-capabilities-sorted}, `limits` with `min_bytes`
  `[[F-SRV-min-bytes]]`, `max_bytes` `[[F-SRV-max-bytes]]`, `default_bytes`
  `[[F-SRV-default-bytes]]` and `warmup_bytes` `[[F-SRV-warmup-bytes]]`,
  informational `nic_mbps`, and `server_time_ms`. `GET /v1/ping` answers `200`
  with `ok: true` and a `server_time_ms` non-decreasing across responses from one
  process {#F-SRV-time-monotonic}, with no deliberate delay, sleep or buffering.
  Keep-alive is supported and a `HEAD` on a known path returns the GET
  response's status `200` and headers with a zero-length body.
  - **Tags**: `http`, `api`, `wire`
  - **Falsifier**: a hello that emits capabilities in declaration order passes a
    "capabilities present" test but breaks the sorted contract — ruled out by
    test row `T-hello-fields`.

- **RQ-SRV-003** `GET /v1/download?bytes=N` parses `N` left-to-right: absent →
  `[[F-SRV-default-bytes]]`; present more than once → `400`; value must match
  `[[F-SRV-bytes-regex]]` (every matching value fits `u64`) or → `400`;
  otherwise clamp into
  `[[F-SRV-min-bytes]]`–`[[F-SRV-max-bytes]]`, never rejecting an in-regex value
  that fits `u64` {#F-SRV-clamp-not-reject}; query keys other than `bytes` are
  ignored. A `200` response carries `Content-Type: application/octet-stream`,
  `Content-Length: N`, `Cache-Control: no-store` and `[[F-SRV-header]]`, with a
  body of exactly `N` bytes from the xorshift64* generator (seed `[[F-SRV-seed]]`,
  multiplier `[[F-SRV-mul]]`, little-endian emission, 64-bit wrapping shifts and
  multiply, truncated to `N`) reseeded per request {#F-SRV-payload-reset}; the
  response has no `Content-Encoding`, no chunked transfer and no compression
  {#F-SRV-no-encoding}. The full-body SHA-256 for `N` = `[[F-SRV-golden-small-n]]`,
  `[[F-SRV-min-bytes]]` and `[[F-SRV-default-bytes]]` equals
  `[[F-SRV-golden-small]]`, `[[F-SRV-golden-1k]]` and `[[F-SRV-golden-8m]]`
  respectively. At most `[[F-SRV-max-downloads]]` downloads run concurrently
  (excess → `503 busy`); at least `[[F-SRV-max-client-conns]]` simultaneous
  connections from one client are supported at 1 probe/s/client without
  throttling. SIGINT and SIGTERM (Ctrl+C on Windows via the `ctrlc` crate)
  drain in-flight requests for at most [[F-SRV-shutdown-drain]] and then close
  the listener; the mDNS-goodbye half of INTERFACE.md §10 P-8 waits on the
  responder. Read-header, idle keep-alive, shutdown-drain and response-write
  values carried to the HTTP builder are `[[F-SRV-read-header-timeout]]`,
  `[[F-SRV-keepalive-timeout]]`, `[[F-SRV-shutdown-drain]]` and
  `[[F-SRV-write-timeout]]` seconds respectively; a response write exceeding the
  last closes the connection and releases its download slot, and no `N` is
  logged with a client identity.
  - **Tags**: `http`, `download`, `determinism`
  - **Falsifier**: a generator seeded once per connection passes a single-request
    golden test but fails a second request on the same connection — ruled out by
    test row `T-download-reset`.

- **RQ-SRV-004** Every non-2xx response uses the envelope
  `{"error":{"code":…,"message":…,"protocol":[[F-SRV-protocol]]}}` with
  `Content-Type: [[F-SRV-content-type-json]]`, and every response echoes
  `[[F-SRV-header]]`, including errors {#F-SRV-version-echo}. Status/code pairs
  are `400 bad_request`, `404 not_found`,
  `[[F-SRV-status-method-not-allowed]] method_not_allowed` (with `Allow: GET`),
  `413 payload_too_large` reserved and never emitted, `426 unsupported_version`,
  `500 internal` and `503 busy`. A request missing `X-Mapfi-Protocol`, or
  carrying a present but unsupported value, is answered `426` by this binary;
  the contract's development-build allowance is not exercised. `message` is a
  short ASCII string with no file paths, stack traces, IPs or client data
  {#F-SRV-error-message}. An unknown path and a trailing slash → `404`; a known
  path with a non-GET method other than `HEAD` →
  `[[F-SRV-status-method-not-allowed]]`; `HEAD` is answered as RQ-SRV-002 states;
  duplicate or malformed `bytes` → `400`; other query keys are ignored.
  - **Tags**: `http`, `error-model`, `versioning`
  - **Falsifier**: an error path that omits the echoed protocol header passes a
    status-code test but breaks version echo — ruled out by test row
    `T-error-echo`.

- **RQ-SRV-005** `mapfi-server selftest` starts a listener on an OS-assigned
  ephemeral port (config port `0`; normal default `[[F-SRV-default-port]]`), calls
  its own `hello`, `ping` and `download` endpoints over that listener, checks
  status codes, headers, byte counts and the payload digests
  `[[F-SRV-golden-1k]]` (the minimum body) and `[[F-SRV-golden-8m]]` (the
  default body), and prints a JSON conformance
  report to stdout. The report's top-level `ok` boolean is true only when every
  check passes, and the process exits `0` when `ok` is true and non-zero
  otherwise. The report schema is defined in `specifications.md`. The command
  needs no mDNS responder, no UDP 5353 bind and no OS utility; TXT construction
  is deferred to the sibling `server-mdns-responder` delta.
  - **Tags**: `cli`, `selftest`, `conformance`
  - **Falsifier**: a selftest that prints `ok: true` without running checks
    passes a "report parses" test but hides failures — ruled out by test row
    `T-selftest-fail`.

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

- **RQ-SRV-020** The conformance suite asserts the frozen payload vectors of `./INTERFACE.md` §15.1 at or above `min_bytes` through the binary and the sub-`min_bytes` 16-byte vector at generator level (`src/protocol.rs::test_T_download_exact_unit_golden_payloads`), the canonical hello/error JSON of §15.2, and covers the server-side contract cases of §15.3: T-01…T-15 and T-19 plus the server halves of T-16, T-20 and T-24; T-17, T-18 and T-21…T-23 stay app-side {#F-SCM-server-case-scope}. Wiring cases drive the real `mapfi-server` binary over real sockets; pure fixture and payload helpers are unit-tested without sockets. No endpoint, TXT record or wire value changes: the contract stays at protocol `1` {#F-SCM-contract-version}. The server accepts at most four concurrent downloads and answers a fifth with `503 busy` {#F-SCM-download-cap}. This delta adds one `all_ok` field to the existing selftest report owned by the protocol-core member (`src/cli.rs`, RQ-SRV-005), computed by `all_ok(checks: &[SelftestCheck], discovery: Option<&SelftestCheck>) -> bool`: it restates the report-level `ok` predicate — true exactly when every `checks[].ok` is true with the `discovery` entry present and ok — and exists so that predicate can be exercised on a synthetic `checks` vector, including the absent-`discovery` case no real report emits; the top-level `ok`, its RQ-SRV-005 meaning and its exit status are unchanged, and no second report is created {#F-SCM-all-ok}.
  - **Tags**: `guide:conformance`, `protocol-1`, `testing`
  - **Falsifier**: A suite that unit-tests the generator in-process without starting the binary passes golden checks but misses the real-socket status and cap cases — ruled out by test row `T-wiring-binary`.


- **RQ-SRV-021** The CI matrix builds, unit-tests and smoke-tests Linux x86_64 glibc, Linux x86_64 musl, Linux aarch64, macOS x86_64, macOS aarch64 and Windows x86_64 from one unmodified source tree and contract {#F-SCM-tier1-targets}. <!-- env: ENV-010 --> FreeBSD, NetBSD and OpenBSD are best effort: their jobs may fail without blocking the matrix, and a Tier-2 host without multicast falls back to HTTP-only — the binary stays up serving HTTP with `discovery` degraded — asserted by `T-ci-tier2`'s restricted start on the same mechanism as `T-ci-restricted-host` {#F-SCM-tier2-policy}. A host where UDP 5353 cannot bind is a supported restricted-multicast case: the binary stays up serving HTTP and selftest reports degraded {#F-SCM-restricted-host}. Rust developer gates run green on the same fixture as the contract suite, with coverage clearing the rule's overall and per-file floors and no separate permissive fixture. <!-- env: ENV-009 -->
  - **Tags**: `guide:ci`, `portability`, `full-lane`
  - **Falsifier**: A matrix that adds a per-OS fork, skips the musl and Windows smoke jobs, or reads a fallback diagnostic without asserting HTTP-only operation still passes a Linux-only golden run — ruled out by `T-ci-tier1` and `T-ci-restricted-host`. <!-- env: ENV-008 -->


- **RQ-SRV-022** After a full endpoints-and-selftest run, the config file, stdout and stderr, and disk hold no measurement or client data and no new files beyond the stable server id; the binary writes no log file {#F-SCM-no-client-data}. First-run Windows documentation names UDP 5353 and the advertised TCP port and gives a user-level allow path needing no privilege escalation, elevated prompt or admin-only install step {#F-SCM-windows-first-run}; the Windows smoke job certifies that path without creating a firewall rule. <!-- env: ENV-010 -->
  - **Tags**: `guide:windows-first-run`, `data-safety`
  - **Falsifier**: A binary that writes the downloaded payload hash into a debug log passes the contract cases but fails the post-run scan — ruled out by test row `T-no-data-logs`. <!-- env: ENV-008 -->

