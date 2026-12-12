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
