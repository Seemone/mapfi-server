# Intent Routes: v1 HTTP protocol core, config and selftest

Route ids are `<item>.<k>`. Sources are the frozen contract (`INTERFACE.md` v1.1.0,
`SPEC.md` M1) or the intent. `carried_by` names a requirement of this delta;
`gated_by` names a row of `implementation.md`'s Testing Plan. No prior server
implementation exists, so no trunk requirement carries any route
<!-- env: ENV-001 -->.

## O1

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O1.1 | `GET /v1/hello` response surface | INTERFACE.md §4.1, §15.2 | 200 with the four headers, sorted capabilities, exact limits, persisted `server_id`, `nic_mbps` omitted at 0 | RQ-SRV-002 | T-hello-fields, T-hello-content-length |
| O1.2 | `GET /v1/ping` response | INTERFACE.md §4.2, §6.1 | 200 with `ok: true`, non-decreasing `server_time_ms`, no deliberate delay | RQ-SRV-002 | T-ping |
| O1.3 | `bytes` parsing paths | INTERFACE.md §4.3 steps 1–6 | absent → default; duplicate → 400; regex mismatch → 400; clamp; other query keys ignored | RQ-SRV-003 | T-download-default, T-download-clamp, T-download-reject, T-download-dup |
| O1.4 | Download response byte rules | INTERFACE.md §4.3, §4.3.1 | exactly N body bytes, `Content-Length: N`, octet-stream, no encoding or chunking | RQ-SRV-003 | T-download-exact, T-download-headers |
| O1.5 | Method and path dispatch | INTERFACE.md §3.1 | unknown path and trailing slash → 404; wrong method other than `HEAD` → 405 with `Allow: GET`; `HEAD` → 200 with GET headers, no body | RQ-SRV-004 | T-method-path, T-head |
| O1.6 | Keep-alive and connection caps | INTERFACE.md §3 | one persistent connection; 2 client connections; 4 concurrent downloads, 5th → 503 | RQ-SRV-003 | T-keepalive, T-download-caps, T-client-conns |

## O2

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O2.1 | Config path resolution | INTERFACE.md §11, P-5 | `$MAPFI_CONFIG` else `dirs::config_dir()/mapfi/config.toml`; no hardcoded path | RQ-SRV-001 | T-cfg-path |
| O2.2 | Precedence chain | INTERFACE.md §11 | CLI flags (`--config`, `--port`, `--name`, `--server-id`, `--nic-mbps`, in space- or `=`-separated form) > environment > config file > defaults for every key | RQ-SRV-001 | T-cfg-precedence, T-cli-surface |
| O2.3 | Stable identity lifecycle | INTERFACE.md §11, P-7 | generated once, persisted, never auto-changed; deleting config creates a new identity | RQ-SRV-001 | T-cfg-stable-id |
| O2.4 | Remaining config keys | INTERFACE.md §11, §4.1 | port 0 → ephemeral; `name` override wins; `nic_mbps` 0 omits the hello field | RQ-SRV-001 | T-cfg-fields |
| O2.5 | Client-data exclusion | INTERFACE.md §11, §4.3, intent C3 | config and logs carry no client or measurement data; N never logged with an identity | RQ-SRV-001 | T-cfg-no-client-data |
| O2.6 | Config file creation mode | INTERFACE.md §11 | first-run file created 0600 where supported | RQ-SRV-001 | T-cfg-mode |

## O3

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O3.1 | Payload stream and golden vectors | INTERFACE.md §4.3.1, §15.1 | seed/multiplier/little-endian/64-bit wrap, reseeded per request, truncated to N; three golden digests | RQ-SRV-003 | T-download-exact, T-download-reset |
| O3.2 | Clamp rather than reject | INTERFACE.md §4.3 step 5 | in-regex decimal values below min or above max clamp to the bound | RQ-SRV-003 | T-download-clamp |
| O3.3 | Malformed `bytes` rejection | INTERFACE.md §4.3 steps 2–4 | regex mismatch and duplicate `bytes` → 400 | RQ-SRV-003 | T-download-reject, T-download-dup |
| O3.4 | Error envelope on every non-2xx | INTERFACE.md §5 | 400/404/405/426/500/503 all use the envelope; message short ASCII, no path/IP/client data | RQ-SRV-004 | T-error-envelope, T-error-message |
| O3.5 | Version echo on every response | INTERFACE.md §3, §7 | `X-Mapfi-Protocol: 1` echoed on success and on every error | RQ-SRV-004 | T-error-echo |

## O4

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O4.1 | Ephemeral listener and endpoint exercise | INTERFACE.md §10 | port 0 listener; selftest calls its own hello, ping and download over it | RQ-SRV-005 | T-selftest-json |
| O4.2 | Conformance verification | INTERFACE.md §10, §15.1 | checks status codes, headers, byte counts and payload hash | RQ-SRV-005 | T-selftest-json |
| O4.3 | JSON report and exit status | INTERFACE.md §10, §15.4 | prints JSON with a top-level ok flag; exit 0 only when all checks pass | RQ-SRV-005 | T-selftest-json, T-selftest-fail |
| O4.4 | TXT construction without a socket | INTERFACE.md §10 | EXCLUDED: mDNS discovery is out of scope in the intent and TXT construction is owned by the sibling `server-mdns-responder` delta; no requirement or row is owed | - | - |

## D1

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| D1.1 | Rust 1.85 toolchain gates | intent D1, rule `rust-developer` | round-00 skeleton green on cargo/clippy/rustfmt/check/test/llvm-cov with the rule's LLVM environment | RQ-SRV-005 | T-gates |

## D2

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| D2.1 | Independent requirement areas | intent D2 | each outcome area carries its own requirement and gating rows, not one undifferentiated change | RQ-SRV-001, RQ-SRV-002, RQ-SRV-003, RQ-SRV-004, RQ-SRV-005 | T-hello-fields, T-selftest-json |

## D3

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| D3.1 | Wire literals from INTERFACE.md only | intent D3 | every status, header, field and digest traced to §3–§7/§15; no Python predecessor re-derived | RQ-SRV-002, RQ-SRV-003, RQ-SRV-004 | T-download-exact |

## C1

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C1.1 | Portable implementation | INTERFACE.md §10 P-1–P-12 | directories-based config path, in-process HTTP, no OS utility, daemon, hardcoded path or privileged install; P-8 clean shutdown drains up to 2 s and closes the listener | RQ-SRV-001 | T-cfg-path, T-shutdown-signal |
| C1.2 | Wire scope limited to three GETs | INTERFACE.md §3–§7 | upload, TLS, auth and UDP probing stay deferred | RQ-SRV-004 | T-method-path |

## C2

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C2.1 | Developer gates green with coverage floors | intent C2, rule `rust-developer` | clippy `-D warnings`, rustfmt, cargo check, tests green; >=80% overall and >=70% per-file coverage | RQ-SRV-005 | T-gates |

## C3

| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C3.1 | Config holds no client data | INTERFACE.md §11, intent C3 | config contains only port, server_id, name and nic_mbps | RQ-SRV-001 | T-cfg-no-client-data |
| C3.2 | No measurement logging | INTERFACE.md §4.3, intent C3 | no byte count paired with client identity and no sample data in logs | RQ-SRV-003 | T-download-no-logging |
