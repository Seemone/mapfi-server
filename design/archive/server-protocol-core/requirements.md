# Delta Requirements: v1 HTTP protocol core, config and selftest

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

## Modified (overrides baseline)

None — greenfield; no baseline requirement exists.

## Removed

None.

## Assumes (read-only baseline dependencies)

None — the frozen `INTERFACE.md`/`SPEC.md` contract is the specification, not a
baseline requirement. Out of scope and therefore not carried: mDNS discovery,
cross-OS CI, the Swift app, upload/TLS/auth, UDP probing and server-side storage.
